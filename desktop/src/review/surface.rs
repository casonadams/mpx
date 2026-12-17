//! A read-only NSH terminal. The snapshot never reports a size to the
//! host, and its keyboard sink has no route to the live terminal.
use super::*;
use nsh_base::{
    TerminalColor, TerminalCursor, TerminalEmulator, TerminalEmulatorEvent,
    TerminalEmulatorFactory, TerminalLine, TerminalRun, TerminalSize, terminal,
};

fn rgb_color(color: u32) -> TerminalColor {
    let [_, r, g, b] = color.to_be_bytes();
    TerminalColor::Rgb(r, g, b)
}

impl Review {
    fn first_column(self, cs: &CopyState) -> usize {
        let w = self.extent.get().0.max(1) as usize;
        cs.cursor_x.saturating_add(1).saturating_sub(w)
    }

    fn fit(self, cols: u16, rows: u16) {
        let size = self
            .grid
            .with(|g| (cols.max(1), rows.clamp(1, g.rows as u16)));
        if self.extent.get_untracked() == size {
            return;
        }
        self.extent.set(size);
        let mut s = self.position.get_untracked();
        self.grid.with(|g| {
            let y = s.cursor_abs_y(g);
            s.hidden_rows = g.rows.saturating_sub(usize::from(size.1));
            let hist = g.history_len() + s.hidden_rows;
            s.scroll_to_match(s.cursor_x, y, hist, usize::from(size.1));
        });
        self.position.set(s);
    }
}

impl TerminalEmulator for Review {
    fn feed(&mut self, _: &[u8]) {}
    fn resize(&mut self, _: TerminalSize) {}
    fn line_count(&self) -> usize {
        self.extent.get().1.into()
    }
    fn line(&self, index: usize) -> TerminalLine {
        let s = self.position.get();
        let start = self.first_column(&s);
        let width = self.extent.get().0 as usize;
        let hit = self.hit.get();
        self.grid.with(|g| {
            let y = (g.history_len() + s.hidden_rows).saturating_sub(s.scroll_offset) + index;
            let Some(cells) = g.line_cells(y) else {
                return TerminalLine::default();
            };
            let selection = s.selection_range(g);
            crate::theme::terminal_colors(|palette| {
                let mut runs: Vec<TerminalRun> = Vec::new();
                let p = crate::theme::current();
                for (x, cell) in cells.iter().enumerate().skip(start).take(width) {
                    if cell.is_wide_spacer() {
                        continue;
                    }
                    let mut style = crate::emulator::style(cell.style, palette);
                    let matched = hit.is_some_and(|h| {
                        (y, x) >= (h.start.1, h.start.0) && (y, x) <= (h.end.1, h.end.0)
                    });
                    if matched || selection.as_ref().is_some_and(|sel| sel.contains_abs(x, y)) {
                        style.inverse = false;
                        style.dim = false;
                        let background = if matched {
                            p.warning
                        } else {
                            palette
                                .custom
                                .as_ref()
                                .and_then(|t| t.selection)
                                .unwrap_or(p.accent)
                        };
                        style.bg = Some(rgb_color(background));
                        style.fg = Some(rgb_color(crate::theme::readable(p.base, background)));
                    }
                    if runs.last().is_none_or(|r| r.style != style) {
                        runs.push(TerminalRun::new(String::new(), style));
                    }
                    if let Some(run) = runs.last_mut() {
                        cell.push_text(&mut run.text);
                    }
                }
                TerminalLine::new(runs)
            })
        })
    }
    fn cursor(&self) -> Option<TerminalCursor> {
        if self.searching.get() {
            return None;
        }
        let s = self.position.get();
        let mut cursor = TerminalCursor::default();
        cursor.col = s.cursor_x.saturating_sub(self.first_column(&s)) as u16;
        cursor.row = s.cursor_y as u16;
        Some(cursor)
    }
    fn take_events(&mut self) -> Vec<TerminalEmulatorEvent> {
        Vec::new()
    }
}

pub(super) fn screen(review: Review) -> impl IntoElement {
    provide_context(TerminalEmulatorFactory::new(move |_, _| Box::new(review)));
    let font = review.ui.font.get_untracked();
    let height = review
        .ui
        .settings
        .with_untracked(|s| crate::pointer::line_height(font.size, s.terminal.extra_leading));
    terminal()
        .flex_1()
        .min_h(px(0.))
        .scrollback(0)
        .font_family(font.stack())
        .font_size(px(f32::from(font.size)))
        .line_height(px(height))
        .on_resize(move |event: &nsh_base::TerminalEvent| {
            if let nsh_base::TerminalEvent::Resize(w, h) = event {
                review.fit(*w as u16, *h as u16);
            }
        })
        .cursor_style(|s| s.bg(move || ink(ACCENT).alpha(0.55)))
}
