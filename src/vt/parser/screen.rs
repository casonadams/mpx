use std::borrow::Cow;

use vte::Parser;

use super::VtHandler;
use crate::keys::TermModes;
use crate::vt::grid::{Cell, Grid};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Alert {
    Bell,
    Notify(String),
}

pub struct VtScreen {
    parser: Parser,
    palette_input: Vec<u8>,
    pub(super) handler: VtHandler,
}

impl VtScreen {
    /// A peer display can restrict which OSC 8 destinations reach its
    /// cells before any untrusted identifier is interned.
    pub(crate) fn resolve_hyperlinks_with(
        &mut self,
        resolve: fn(&str) -> Option<crate::vt::LinkId>,
    ) {
        self.handler.hyperlink = resolve;
    }

    pub fn listen_reports(&mut self) {
        self.handler.reports.get_or_insert_default();
    }

    pub fn take_reports(&mut self) -> Vec<super::Report> {
        self.handler
            .reports
            .as_mut()
            .map(std::mem::take)
            .unwrap_or_default()
    }

    pub fn new(cols: usize, rows: usize) -> Self {
        Self {
            parser: Parser::new(),
            palette_input: Vec::new(),
            handler: VtHandler::new(cols, rows),
        }
    }

    /// A screen that keeps no scrollback: what a live pane shows. Scrollback lives in the pane's
    /// retained output and is rebuilt from it on demand, so floods cost no history work.
    pub fn live(cols: usize, rows: usize) -> Self {
        let mut screen = Self::new(cols, rows);
        screen.grid_mut().set_history_limit(0);
        screen
    }

    /// The grid a pane has after it resizes from `from` to `to` (cols, rows), rebuilt from its raw
    /// log. `before` is the log up to the resize and `after` what was written since. `before` replays
    /// at the old size with its scrollback and the grid resizes as `Grid::resize` does, so rows that
    /// a grow pulls back from history come back on top; `after` is then fed at the new size, as the
    /// live pane took it. A width change replays both at the new width instead, since the lines
    /// reflow, unless the alternate screen is up at the resize: terminals keep an app's rows as it
    /// drew them, and the app redraws from those. The grid keeps at most `history` lines of
    /// scrollback (0 for a live pane, the scrollback limit for a pane in copy mode).
    pub fn resized_grid(
        before: &[u8],
        after: &[u8],
        from: (usize, usize),
        to: (usize, usize),
        history: usize,
    ) -> Grid {
        let replay = |at: (usize, usize)| {
            let mut screen = Self::new(at.0, at.1);
            let replay_limit = screen.grid().history_limit.max(history);
            screen.grid_mut().set_history_limit(replay_limit);
            screen.feed(before);
            screen
        };
        let mut screen = replay(if from.0 == to.0 { from } else { to });
        if from.0 != to.0 && screen.grid().alternate_screen() {
            screen = replay(from);
        }
        screen.grid_mut().resize(to.0, to.1);
        screen.feed(after);
        let _ = screen.take_responses();
        let _ = screen.take_passthroughs();
        screen.grid_mut().set_history_limit(history);
        let VtScreen { handler, .. } = screen;
        handler.grid
    }

    /// Resizes the screen to `to` (cols, rows) where that gives what `resized_grid` would rebuild
    /// from the log, without replaying it: no line reflows (the width is kept, or the alternate
    /// screen is up, whose rows never reflow), and every row a grow brings in comes from this grid
    /// (its own scrollback, or blank in the alternate screen, which keeps none). Returns false,
    /// leaving the screen as it is, when only a replay can.
    pub fn resize_in_place(&mut self, (cols, rows): (usize, usize)) -> bool {
        let grid = self.grid();
        let alternate = grid.alternate_screen();
        let rows_known = rows <= grid.rows || alternate || grid.history_limit > 0;
        if (cols != grid.cols && !alternate) || !rows_known {
            return false;
        }
        self.grid_mut().resize(cols, rows);
        true
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        // If plain lines in this packet scroll completely off screen,
        // send them straight to history without painting every cell.
        let bytes = if bytes.len() >= 512 {
            self.skip_covered_lines(bytes)
        } else {
            bytes
        };
        self.advance(bytes);
    }

    /// vte dispatches at most 16 fields. Stop exactly where it recognized
    /// a longer OSC 4 and recover the remaining pairs from the input. Keep
    /// only a possible unfinished palette command across packet boundaries.
    fn advance(&mut self, mut bytes: &[u8]) {
        if self.handler.theme.is_none()
            || (self.palette_input.is_empty()
                && !bytes.ends_with(b"\x1b")
                && memchr::memchr(b']', bytes).is_none())
        {
            self.parser.advance(&mut self.handler, bytes);
            // Ignore a truncated command which already exceeded the limit.
            self.handler.long_palette = None;
            return;
        }
        while !bytes.is_empty() {
            let n = self
                .parser
                .advance_until_terminated(&mut self.handler, bytes);
            let (part, rest) = bytes.split_at(n);
            bytes = rest;
            let end = self.handler.long_palette.take();
            let input = &part[..n - usize::from(end.is_some())];
            let cmd = &mut self.palette_input;
            const PREFIX: &[u8] = b"\x1b]4;";
            let tail = match memchr::memrchr(b'\x1b', input) {
                Some(pos) => {
                    cmd.clear();
                    &input[pos..]
                }
                None if cmd.is_empty() => continue,
                None => input,
            };
            let needed = PREFIX.get(cmd.len()..).unwrap_or_default();
            if cmd.len() + tail.len() > 16 * 1024
                || !tail.starts_with(needed) && !needed.starts_with(tail)
                || memchr::memchr3(b'\x07', b'\x18', b'\x1a', tail).is_some()
            {
                cmd.clear();
            } else {
                cmd.extend_from_slice(tail);
            }
            if let Some(bell) = end {
                if cmd.starts_with(PREFIX) {
                    let params: Vec<_> = cmd[2..].split(|&b| b == b';').take(513).collect();
                    self.handler.color_osc(&params, bell);
                }
                cmd.clear();
                if !bell {
                    cmd.push(b'\x1b');
                }
            }
        }
    }

    fn skip_covered_lines<'a>(&mut self, bytes: &'a [u8]) -> &'a [u8] {
        let rows = self.handler.grid.rows;
        // Reads often split CRLF, or start with the CR of a line whose text
        // was in the previous packet. Include those delimiters in the part
        // parsed by vte, through the first nonempty line in this packet.
        let Some(first) = bytes.iter().position(|b| !matches!(b, b'\n' | b'\r')) else {
            return bytes;
        };
        // On a screen with scrollback, keep parsing until a newline
        // scrolls in a fresh bottom row, even on the first packet.
        let grid = &self.handler.grid;
        let prefix_rows = if grid.history_limit > 0 {
            grid.scroll_bottom.saturating_sub(grid.cursor.y)
        } else {
            0
        };
        let Some(lf) = memchr::memchr_iter(b'\n', &bytes[first..]).nth(prefix_rows) else {
            return bytes;
        };
        let start = first + lf + 1;
        let rest = &bytes[start..];
        let Some(end) = memchr::memrchr_iter(b'\n', rest).nth(rows).map(|i| i + 1) else {
            return bytes;
        };
        // A packet might start in the middle of an escape, a DCS/OSC
        // string or UTF-8. Let vte parse the first line. Only printing
        // followed by plain text proves we are back in ground state.
        if !bytes[first..start - 1]
            .iter()
            .all(|b| matches!(*b, b'\r' | b'\n' | b' '..=b'~'))
        {
            return bytes;
        }
        self.handler.printed = false;
        self.advance(&bytes[..start]);
        let grid = &self.handler.grid;
        if !self.handler.printed
            || grid.cursor.x != 0
            || self.handler.charsets != Default::default()
            || !grid.can_skip_lines()
        {
            return rest;
        }
        let mut count = 0;
        let mut last = None;
        let mut len = 0;
        // Every skipped line starts at column zero and fits on one row.
        // The trailing screenful must be free of control sequences too.
        for (i, &b) in rest.iter().enumerate() {
            match b {
                b' '..=b'~' => {
                    len += 1;
                    if i < end {
                        last = Some(b as char);
                    }
                }
                // A bare CR may overwrite characters in this row.
                b'\r' if i >= end || rest[i + 1] == b'\n' => len = 0,
                b'\n' if i > 0 && rest[i - 1] == b'\r' => {
                    if i < end {
                        count += 1
                    }
                }
                _ => return rest,
            }
            if len > grid.cols {
                return rest;
            }
        }
        self.handler.grid.skip_lines(count, &rest[..end]);
        if last.is_some() {
            self.handler.last_char = last
        }
        &rest[end..]
    }

    pub fn take_responses(&mut self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.handler.responses)
    }

    pub fn snapshot(&self) -> String {
        self.handler.grid.render_plain()
    }

    pub fn grid(&self) -> &Grid {
        &self.handler.grid
    }

    /// The printable character a subsequent REP command would repeat.
    pub fn last_printed(&self) -> Option<char> {
        self.handler.last_char
    }

    pub(crate) fn restore_metadata(&mut self, title: String, last: Option<char>) {
        self.handler.title = (!title.is_empty()).then_some(title);
        self.handler.last_char = last;
    }

    pub fn grid_mut(&mut self) -> &mut Grid {
        &mut self.handler.grid
    }

    /// Input modes the program requested (DECCKM, bracketed paste, focus events).
    pub fn modes(&self) -> TermModes {
        self.handler.modes
    }

    /// Takes on input modes set before the output this screen was fed, which it could not see.
    pub fn set_modes(&mut self, modes: TermModes) {
        self.handler.modes = modes;
    }

    /// Whether the program has begun a synchronized update (DEC 2026) that it has not ended.
    pub fn sync_output(&self) -> bool {
        self.handler.sync_output
    }

    /// Latest OSC 0/2 window title.
    pub fn title(&self) -> Option<&str> {
        self.handler.title.as_deref()
    }

    /// Drains BEL and OSC 9 / OSC 777 notifications received since the last call.
    pub fn take_alerts(&mut self) -> Vec<Alert> {
        std::mem::take(&mut self.handler.alerts)
    }

    /// Drains passthrough sequences (DCS tmux, OSC 4/10/11/12/52) received since the last call.
    pub fn take_passthroughs(&mut self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.handler.passthroughs)
    }

    /// Latest background color set via OSC 11.
    pub fn bg_color(&self) -> Option<&str> {
        self.handler.bg_color.as_deref()
    }

    /// Scrollback history plus the visible screen as plain text, trailing blank lines trimmed;
    /// `tail` keeps only the last N lines.
    pub fn scrollback_text(&self, tail: Option<usize>) -> String {
        self.scrollback_text_over(&self.handler.grid, tail)
    }

    /// `scrollback_text` with the visible rows of `screen`: a live pane's screen, which took every
    /// resize where it happened, under the history this screen rebuilt.
    pub fn scrollback_text_over(&self, screen: &Grid, tail: Option<usize>) -> String {
        if tail == Some(0) {
            return String::new();
        }
        let grid = &self.handler.grid;
        let all_rows = grid
            .history
            .iter()
            .map(|row| Cow::Owned(row.to_cells(0)))
            .chain(screen.screen_lines().map(Cow::Borrowed));

        let non_blank_from_end = all_rows.rev().skip_while(|row| is_blank_row(row));

        let rows: Vec<Cow<'_, [Cell]>> = match tail {
            Some(n) => non_blank_from_end.take(n).collect(),
            None => non_blank_from_end.collect(),
        };

        let lines: Vec<String> = rows.iter().rev().map(|row| row_text(row)).collect();
        lines.join("\n")
    }
}

fn is_blank_row(row: &[Cell]) -> bool {
    row.iter().all(|cell| cell.c.is_whitespace())
}

fn row_text(row: &[Cell]) -> String {
    let mut text = String::with_capacity(row.len());
    for cell in row {
        cell.push_text(&mut text);
    }
    text.truncate(text.trim_end().len());
    text
}
