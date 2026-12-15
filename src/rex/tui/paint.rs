use super::{App, Mode, Phase, Prompt, Surface};
use crate::{
    layout::Rect,
    tui::{
        Compositor,
        canvas::Canvas,
        copy::CopyState,
        render::{PaneColors, RenderPaneContext},
    },
    vt::{Cell, CellStyle, Color, CursorShape, grid::char_width},
};
use std::io;

const DARK: Color = Color::Rgb(22, 27, 31);
const ACCENT: Color = Color::Rgb(109, 224, 190);
const LIGHT: Color = Color::Rgb(220, 226, 231);
const SOFT: Color = Color::Rgb(151, 167, 178);
const SELECT: Color = Color::Rgb(34, 68, 65);

fn style(fg: Color, bg: Color, bold: bool) -> CellStyle {
    CellStyle {
        fg: Some(fg),
        bg: Some(bg),
        bold,
        ..Default::default()
    }
}

fn row(
    canvas: &mut Canvas,
    out: &mut Vec<u8>,
    y: u16,
    width: u16,
    text: &str,
    style: CellStyle,
) -> io::Result<()> {
    let mut cells = vec![
        Cell {
            style,
            ..Default::default()
        };
        width as usize
    ];
    let mut at = 0;
    for c in text.chars() {
        let Some(n @ (1 | 2)) = char_width(c) else {
            continue;
        };
        if at + n > cells.len() {
            break;
        }
        cells[at].c = c;
        if n == 2 {
            cells[at + 1].c = '\0'
        }
        at += n;
    }
    canvas.put_row(out, 0, y, &cells)
}

type Caret = (Rect, usize, usize, CursorShape);

impl Surface {
    fn paint(
        &mut self,
        canvas: &mut Canvas,
        out: &mut Vec<u8>,
        colors: &PaneColors,
        dimmed: bool,
        copy: Option<&CopyState>,
    ) -> io::Result<()> {
        let r = self.rect;
        let first = self.terminal.viewport().first;
        let grid = self.terminal.screen.grid();
        let selection = copy.and_then(|c| c.selection_range(grid));
        let cache = copy.is_none()
            && usize::from(r.width) <= grid.cols
            && usize::from(r.height) <= grid.rows;
        if cache {
            self.terminal.screen.grid_mut().stamp_rows();
        }
        let grid = self.terminal.screen.grid();
        let mut ctx = RenderPaneContext::from_config(
            colors,
            r,
            grid,
            selection.as_ref(),
            copy.map_or(0, |c| c.scroll_offset),
            None,
            dimmed,
        );
        ctx.overrides = self.terminal.screen.color_overrides();

        Compositor::draw_pane_rows(canvas, out, ctx, cache, usize::from(first))
    }

    fn caret(&self, copy: Option<&CopyState>, live: bool) -> Option<Caret> {
        let r = self.rect;
        if let Some(copy) = copy {
            return Some((
                r,
                copy.cursor_x.min(usize::from(r.width - 1)),
                copy.cursor_y.min(usize::from(r.height - 1)),
                CursorShape::SteadyBlock,
            ));
        }
        let grid = self.terminal.screen.grid();
        if !live || self.stopped || !grid.cursor.visible {
            return None;
        }
        let (x, y) = self
            .terminal
            .viewport()
            .cursor(grid.cursor.x as u16, grid.cursor.y as u16)?;
        Some((r, x.into(), y.into(), grid.cursor_shape))
    }
}

impl App {
    /// The host terminal receives incremental cells, never a remote control string.
    pub fn frame(&mut self) -> io::Result<Vec<u8>> {
        let mut out = Vec::new();
        let (width, height) = (self.width, self.height);
        let last = height.saturating_sub(1);
        self.canvas.begin(width, height, []);
        Compositor::begin_sync(&mut out)?;
        let mut cursor = None;
        let online = self.online();
        match &self.mode {
            Mode::Picker | Mode::Links(_) | Mode::Palette(_) => self.paint_picker(&mut out)?,
            Mode::Question => self.paint_question(&mut out)?,
            Mode::Help => self.paint_help(&mut out)?,
            _ => cursor = self.paint_panes(&mut out, online)?,
        }
        self.paint_drag(&mut out)?;
        let status = self.status();
        let normal = self.notice.is_empty() && online && !self.focus_stopped();
        row(
            &mut self.canvas,
            &mut out,
            last,
            width,
            &status,
            style(
                DARK,
                if normal {
                    ACCENT
                } else {
                    Color::Rgb(255, 185, 117)
                },
                true,
            ),
        )?;
        self.canvas.finish(&mut out)?;
        let (r, x, y, shape) = cursor.map(|(r, x, y, s)| (r, x, y, Some(s))).unwrap_or((
            Rect::default(),
            0,
            0,
            None::<CursorShape>,
        ));
        Compositor::position_cursor(&mut out, r, x, y, shape)?;
        Compositor::end_sync(&mut out)?;
        Ok(out)
    }

    fn paint_panes(&mut self, out: &mut Vec<u8>, online: bool) -> io::Result<Option<Caret>> {
        if self.board.panes.iter().all(|p| p.layer.is_some()) {
            self.paint_background(out)?;
        }
        let mut cursor: Option<Caret> = None;
        for pane in &self.board.panes {
            let Some(p) = self.panes.get_mut(&pane.item.id) else {
                continue;
            };
            let r = p.rect;
            if r.area() == 0 {
                continue;
            }
            if pane.layer.is_some()
                && cursor
                    .is_some_and(|(rect, x, y, _)| r.contains(rect.x + x as u16, rect.y + y as u16))
            {
                cursor = None;
            }
            let copy = (pane.focused && self.mode == Mode::Copy).then_some(&self.copy);
            p.paint(&mut self.canvas, out, &self.colors, !pane.focused, copy)?;
            if pane.focused {
                cursor = p.caret(copy, online && self.mode == Mode::Normal);
            }
            Self::edges(
                &mut self.canvas,
                out,
                r,
                self.width,
                self.height.saturating_sub(1),
                pane.focused,
            )?;
        }
        Ok(cursor)
    }

    fn paint_background(&mut self, out: &mut Vec<u8>) -> io::Result<()> {
        let (width, last) = (self.width, self.height.saturating_sub(1));
        for y in 0..last {
            let text = if !self.panes.is_empty() || y != last / 2 {
                ""
            } else if self.board.layers.iter().any(|l| l.minimized) {
                "  All panes minimized. Use the prefix then :restore."
            } else {
                "  No windows. Use the prefix then c to open one or s for sessions."
            };
            row(
                &mut self.canvas,
                out,
                y,
                width,
                text,
                style(SOFT, DARK, false),
            )?;
        }

        Ok(())
    }

    fn edges(
        canvas: &mut Canvas,
        out: &mut Vec<u8>,
        r: Rect,
        width: u16,
        last: u16,
        focused: bool,
    ) -> io::Result<()> {
        let divider = style(if focused { ACCENT } else { SOFT }, DARK, false);
        if r.x + r.width < width {
            for y in r.y..r.y + r.height {
                canvas.put(
                    out,
                    r.x + r.width,
                    y,
                    Cell {
                        c: '│',
                        style: divider,
                        ..Default::default()
                    },
                )?
            }
        }
        if r.y + r.height < last {
            let n = (r.width + 1).min(width - r.x) as usize;
            let cells = vec![
                Cell {
                    c: '─',
                    style: divider,
                    ..Default::default()
                };
                n
            ];
            canvas.put_row(out, r.x, r.y + r.height, &cells)?;
        }

        Ok(())
    }

    fn paint_drag(&mut self, out: &mut Vec<u8>) -> io::Result<()> {
        let (width, last) = (self.width, self.height.saturating_sub(1));
        if let Some((divider, ratio)) = &self.drag {
            let [x, y, w, h] = divider.line(*ratio);
            let area = super::region([x, y, w, h], width, last);
            let cell = Cell {
                c: if divider.horizontal { '│' } else { '─' },
                style: style(ACCENT, DARK, true),
                ..Default::default()
            };
            if divider.horizontal {
                for row in area.y..area.y + area.height {
                    self.canvas.put(out, area.x.saturating_sub(1), row, cell)?;
                }
            } else {
                self.canvas.put_row(
                    out,
                    area.x,
                    area.y.saturating_sub(1),
                    &vec![cell; area.width as usize],
                )?;
            }
        }

        Ok(())
    }

    fn focus_stopped(&self) -> bool {
        self.board
            .focused()
            .and_then(|p| self.panes.get(&p.item.id))
            .is_some_and(|p| p.stopped)
    }

    fn status(&self) -> String {
        if !self.notice.is_empty() {
            return format!(" {} │ {}", self.current, self.notice);
        }
        if self.online()
            && self.shortcut.active()
            && matches!(self.mode, Mode::Normal | Mode::Prefix)
        {
            return format!(
                " {} │ {} …  Esc cancel",
                self.current,
                self.shortcut.label()
            );
        }
        match &self.mode {
            Mode::Question => {
                let Some((question, _)) = self.question.as_ref() else {
                    return String::new();
                };
                let p = &question.prompt;
                let submit = if p.confirm.is_empty() {
                    "submit"
                } else {
                    &p.confirm
                };
                let toggle = if p.multiple { "  Tab toggle" } else { "" };
                format!(" Enter {submit}{toggle}  Ctrl-u clear  Esc cancel")
            }
            Mode::Expired => " Selection changed. Press Esc to return.".into(),
            Mode::Palette(_) => " Type to search  ↑↓ move  Enter choose  Esc back".into(),
            Mode::Links(_) | Mode::Picker if self.searching => format!(" /{}▏", self.filter),
            Mode::Links(_) => " j/k move  / search  y or Enter copy destination  q back".into(),
            Mode::Picker => {
                " j/k move  / search  Enter open  n new  a add  e edit  x forget  r refresh  q back"
                    .into()
            }
            Mode::Prefix => format!(
                " {} │ c window  % \" split  o pane  z zoom  s sessions  [ copy  ? help  d detach",
                self.current
            ),
            Mode::Help => " Esc or q to return".into(),
            Mode::Prompt(prompt) => self.prompt_status(prompt),
            Mode::Copy => self.copy_status(),
            Mode::Normal
                if self
                    .peer(&self.current)
                    .is_some_and(|p| p.phase == Phase::Connecting) =>
            {
                format!(" {} │ Reconnecting…  s sessions  q detach", self.current)
            }
            Mode::Normal if !self.online() => format!(
                " {} disconnected │ r reconnect  s sessions  q detach",
                self.current
            ),
            Mode::Normal if self.focus_stopped() => format!(
                " {} │ Waiting for terminal · {} r reconnect",
                self.current,
                self.prefix.display()
            ),
            Mode::Normal => self.windows_status(),
        }
    }

    fn prompt_status(&self, prompt: &Prompt) -> String {
        let label = match prompt {
            Prompt::Create(host) => format!("New session on {host}"),
            Prompt::Workspace(form) if form.dialog.confirm() => {
                return format!(
                    " {} “{}” on {}? (y/n)",
                    form.dialog.title(),
                    form.name,
                    self.current
                );
            }
            Prompt::Workspace(form) => form.dialog.title().into(),
            Prompt::Address(_) => "Host label = user@host[:port]".into(),
            Prompt::Command => ":".into(),
            Prompt::Forget(host) => return format!(" Forget {host} on this device? (y/n)"),
        };
        format!(" {label}  {}▏", self.text)
    }

    fn copy_status(&self) -> String {
        if let Some(search) = &self.copy.search_prompt {
            let sigil = match search.direction {
                crate::command::SearchDirection::Up => '?',
                crate::command::SearchDirection::Down => '/',
            };
            let mut text = search.prompt.text();
            let i = text
                .char_indices()
                .nth(search.prompt.cursor())
                .map_or(text.len(), |(i, _)| i);
            text.insert(i, '▏');
            return format!(" {sigil}{text}");
        }
        let keys = match self.mode_keys {
            super::ModeKeys::Vi => "hjkl  g/G  / search  n/N  v/V select  y copy  q back",
            super::ModeKeys::Emacs => "arrows  C-s search  C-Space select  C-w copy  C-g back",
        };
        format!(
            " {} │ scrollback +{}  {keys}",
            self.current, self.copy.scroll_offset
        )
    }

    fn windows_status(&self) -> String {
        let prefix = self.prefix.display();
        let session = self.board.selected().map_or("-", |s| s.label.as_str());
        let mut s = format!(" {} / {session} │", self.current);
        for (i, w) in self.board.windows.iter().enumerate() {
            let marker = if w.id != self.board.active {
                ""
            } else if self.board.zoomed {
                "*Z"
            } else {
                "*"
            };
            s.push_str(&format!(" {}:{}{marker} ", i + 1, w.label));
        }
        if !self.board.activity.is_empty() {
            s.push_str("│ ");
            s.push_str(&self.board.activity);
            s.push(' ');
        }
        s.push_str(&format!("│ {prefix} ?"));
        s
    }

    fn paint_question(&mut self, out: &mut Vec<u8>) -> io::Result<()> {
        let Some((q, draft)) = &self.question else {
            return Ok(());
        };
        let height = self.height.saturating_sub(1) as usize;
        let count = height.saturating_sub(2);
        let start = draft
            .cursor
            .saturating_sub(count / 2)
            .min(draft.len().saturating_sub(count));
        let mut text = draft.text.as_str();
        // Show the end of the editable value even on a narrow terminal.
        let mut room = self.width.saturating_sub(4) as usize;
        for (i, c) in text.char_indices().rev() {
            let width = char_width(c).unwrap_or(0);
            if width > room {
                text = &text[i + c.len_utf8()..];
                break;
            }
            room -= width
        }
        for i in 0..height {
            let (line, colors) = match i {
                0 => (
                    format!(" {}  /  {}  ·  {}", self.current, q.action, q.prompt.title),
                    style(ACCENT, DARK, true),
                ),
                1 if draft.text.is_empty() => (
                    format!("  ▏{}", q.prompt.placeholder),
                    style(SOFT, DARK, false),
                ),
                1 => (format!("  {text}▏"), style(LIGHT, DARK, true)),
                _ => {
                    let index = start + i - 2;
                    let selected = index == draft.cursor && index < draft.len();
                    let line = draft.row(index).map_or_else(String::new, |s| {
                        format!(" {} {s}", if selected { "›" } else { " " })
                    });
                    (
                        line,
                        style(LIGHT, if selected { SELECT } else { DARK }, selected),
                    )
                }
            };
            row(&mut self.canvas, out, i as u16, self.width, &line, colors)?;
        }
        Ok(())
    }

    fn paint_picker(&mut self, out: &mut Vec<u8>) -> io::Result<()> {
        let title = if matches!(self.mode, Mode::Palette(_)) {
            format!(" {}   /   Command palette   {}▏", self.current, self.filter)
        } else if matches!(self.mode, Mode::Links(_)) {
            format!(" {}   /   Terminal links   {}", self.current, self.filter)
        } else if self.filter.is_empty() {
            " mpx   /   Hosts and sessions".into()
        } else {
            format!(" mpx   /   {}", self.filter)
        };
        row(
            &mut self.canvas,
            out,
            0,
            self.width,
            &title,
            style(ACCENT, DARK, true),
        )?;
        let (choices, links, commands) = match &self.mode {
            Mode::Palette(items) => (Vec::new(), Vec::new(), items.as_ref()),
            Mode::Links(history) => (
                Vec::new(),
                crate::tui::copy::matching_lines(history, &self.filter),
                &[][..],
            ),
            _ => (self.choices(), Vec::new(), &[][..]),
        };
        let count = choices.len() + links.len() + commands.len();
        self.index = self.index.min(count.saturating_sub(1));
        let rows = self.height.saturating_sub(2) as usize;
        let start = self
            .index
            .saturating_sub(rows / 2)
            .min(count.saturating_sub(rows));
        for i in 0..rows {
            let selected = i + start == self.index;
            let sign = if selected { "›" } else { " " };
            let mut color = SOFT;
            let line = if let Some(entry) = commands.get(start + i) {
                color = LIGHT;
                format!(" {sign}  {:<8}  {}", entry.group, entry.name)
            } else if let Some(link) = links.get(start + i) {
                color = LIGHT;
                format!(" {sign} {}", link.preview)
            } else if let Some(choice) = choices.get(start + i) {
                let peer = self.peer(&choice.peer).expect("listed peer");
                if let Some(w) = &choice.window {
                    let active = if peer.board.active == *w { " *" } else { "" };
                    format!(" {sign}       └ {}{active}", choice.label)
                } else if let Some(sid) = &choice.session {
                    color = LIGHT;
                    let active =
                        if self.current == choice.peer && self.board.identity.session == *sid {
                            "  •"
                        } else {
                            ""
                        };
                    format!(" {sign}    {}{active}", choice.label)
                } else {
                    color = ACCENT;
                    let status = match &peer.phase {
                        Phase::Idle => "idle".into(),
                        Phase::Checking => "checking…".into(),
                        Phase::Available if peer.board.sessions.is_empty() => {
                            "available · no sessions".into()
                        }
                        Phase::Available => {
                            format!("available · {} sessions", peer.board.sessions.len())
                        }
                        Phase::Connecting => "connecting…".into(),
                        Phase::Offline(msg) => format!("unavailable · {msg}"),
                        Phase::Online if peer.board.sessions.is_empty() => {
                            "connected · no sessions".into()
                        }
                        Phase::Online => {
                            format!("connected · {} sessions", peer.board.sessions.len())
                        }
                    };
                    format!(" {sign} {}   {status}", choice.peer)
                }
            } else if i == 0 {
                "   No matches".into()
            } else {
                String::new()
            };
            let bg = if selected { SELECT } else { DARK };
            row(
                &mut self.canvas,
                out,
                i as u16 + 1,
                self.width,
                &line,
                style(color, bg, selected),
            )?;
        }
        Ok(())
    }

    fn paint_help(&mut self, out: &mut Vec<u8>) -> io::Result<()> {
        let lines = [
            "mpx   /   Prefix shortcuts",
            "Ctrl-Space  Command palette       :palette",
            "s, w        Hosts, sessions and windows",
            "C           Create session",
            "c           New window            ,    Rename window",
            "%           Split right           \"    Split below",
            "Arrows      Move to pane          o    Next pane",
            "C-Arrows    Grow by one cell      H J K L    Grow by five",
            "{ }         Swap with previous or next pane",
            ":move-window -t N       Move window to position N",
            "l           Last window           t    Take size ownership",
            "n p         Next / previous       1–9  Select window",
            "z           Toggle zoom           x    Close pane",
            "u, :undo    Reopen last close (within one minute)",
            "$           Rename session        &    Close window",
            "[ / PageUp  Copy mode             ]    Paste last selection",
            ":links      Search and copy a link from this pane",
            ":           Command prompt",
            ":popup      Floating terminal     :float     Float pane",
            ":minimize   Hide layer            :restore   Show layer",
            "r           Reconnect             d    Detach",
            "While disconnected, r verifies identity before resuming.",
        ];
        for i in 0..self.height.saturating_sub(1) {
            let line = lines.get(usize::from(i)).copied().unwrap_or_default();
            row(
                &mut self.canvas,
                out,
                i,
                self.width,
                &format!("  {line}"),
                style(if i == 0 { ACCENT } else { LIGHT }, DARK, i == 0),
            )?
        }
        Ok(())
    }
}
