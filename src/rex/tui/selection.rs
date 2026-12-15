//! Copy only what the local viewer sees, using the same key tables,
//! search and selection logic as a native attach.
use super::{Action, App, Frame, Mode, TerminalView};
use crate::{
    keys::{KeyEvent, MouseButton, MouseEvent, MouseEventKind as Mouse},
    tui::copy::{CopyOutcome, CopyState, SelectionKind, apply_bound_key},
};

fn begin(terminal: &TerminalView, wrap_search: bool) -> CopyState {
    let grid = terminal.screen().grid();
    let viewport = terminal.viewport();
    let mut copy = CopyState {
        wrap_search,
        hidden_rows: usize::from(viewport.first),
        ..CopyState::default()
    };
    copy.click(
        grid.cursor
            .x
            .min(usize::from(viewport.cols.saturating_sub(1))),
        grid.cursor.y.saturating_sub(copy.hidden_rows),
        Some(grid),
    );
    copy
}

pub(super) fn resized(copy: &mut CopyState, terminal: &TerminalView, hist: usize, reflowed: bool) {
    let old_top = hist + copy.hidden_rows;
    let viewport = terminal.viewport();
    copy.hidden_rows = usize::from(viewport.first);
    copy.resized(old_top, terminal.screen().grid(), reflowed);
    copy.cursor_x = copy
        .cursor_x
        .min(usize::from(viewport.cols.saturating_sub(1)));
}

pub(super) fn update(
    copy: &mut CopyState,
    terminal: &mut TerminalView,
    frame: Frame,
    selecting: &mut Option<(usize, usize)>,
) {
    let grid = terminal.screen().grid();
    let (hist, cols, rows, before) = (
        grid.history_len(),
        grid.cols,
        grid.rows,
        grid.rows_scrolled_off(),
    );
    let alternate = grid.alternate_screen();
    let reset = matches!(frame, Frame::Snapshot(_));
    terminal.apply(frame);
    let grid = terminal.screen().grid();
    let reset = reset || grid.alternate_screen() != alternate || grid.history_len() < hist;
    if reset || grid.cols != cols || grid.rows != rows {
        *selecting = None;
        resized(copy, terminal, hist, reset || grid.cols != cols);
        return;
    }
    let scrolled = grid.rows_scrolled_off().saturating_sub(before);
    copy.scroll_offset = copy
        .scroll_offset
        .saturating_add(scrolled)
        .min(copy.history(grid));
    let evicted = hist
        .saturating_add(scrolled)
        .saturating_sub(grid.history_len());
    if evicted > copy.anchor_abs_y {
        *selecting = None;
        copy.mode = SelectionKind::None;
    }
    copy.anchor_abs_y = copy.anchor_abs_y.saturating_sub(evicted);
}

impl App {
    pub(super) fn yank(&mut self, text: String) -> Action {
        // Deliberate local selection is the only writer of the paste
        // buffer. Neither OSC 52 nor another peer can populate it.
        if text.len() <= super::super::workspace::INPUT_LIMIT {
            self.last_copy.clone_from(&text);
        } else {
            self.last_copy.clear();
            self.notice = "Selection too large for prefix ]".into();
        }
        Action::Yank(text)
    }
    pub(super) fn enter_copy(&mut self) {
        if let Some(p) = self
            .board
            .focused()
            .and_then(|b| self.panes.get(&b.item.id))
        {
            self.copy = begin(&p.terminal, self.wrap_search);
            self.mode = Mode::Copy;
        }
    }

    pub(super) fn scroll(&mut self, key: KeyEvent) -> Action {
        let Some(p) = self
            .board
            .focused()
            .and_then(|b| self.panes.get(&b.item.id))
        else {
            self.mode = Mode::Normal;
            return Action::None;
        };
        let grid = p.terminal.screen().grid();
        let action = self.tables.copy_action(self.mode_keys, &key);
        let dims = (
            p.rect.width.min(grid.cols as u16).max(1),
            p.rect.height.min(grid.rows as u16).max(1),
        );
        let outcome = apply_bound_key(&mut self.copy, &key, action.as_ref(), Some(grid), dims);
        match outcome {
            CopyOutcome::Stay => (),
            CopyOutcome::Exit => self.mode = Mode::Normal,
            CopyOutcome::Copy(text) => return self.yank(text),
            CopyOutcome::Yank(text) => {
                self.mode = Mode::Normal;
                return self.yank(text);
            }
            CopyOutcome::SearchFailed(pattern) => self.notice = format!("No match for {pattern}"),
            CopyOutcome::Pipe { .. } => {
                self.notice = "Piping a selection is disabled in shared workspaces".into()
            }
        }
        Action::None
    }

    pub(super) fn copy_mouse(&mut self, m: MouseEvent) {
        let Some(p) = self
            .board
            .focused()
            .and_then(|b| self.panes.get(&b.item.id))
        else {
            return;
        };
        let grid = p.terminal.screen().grid();
        match m.kind {
            Mouse::Down(MouseButton::Left) => {
                let x = usize::from(m.column - p.rect.x);
                let y = usize::from(m.row - p.rect.y);
                if x >= grid.cols || y >= grid.rows {
                    return;
                }
                self.selecting = Some((x, y));
                if self.mode == Mode::Copy {
                    self.copy.click(x, y, Some(grid));
                }
            }
            Mouse::ScrollUp => {
                if self.mode != Mode::Copy {
                    if grid.history_len() == 0 && p.terminal.viewport().first == 0 {
                        return;
                    }
                    self.copy = begin(&p.terminal, self.wrap_search);
                    self.copy.wheel_exit = true;
                    self.mode = Mode::Copy;
                }
                self.copy.wheel_up(self.copy.history(grid));
            }
            Mouse::ScrollDown
                if self.mode == Mode::Copy && self.copy.wheel_down() && self.copy.wheel_exit =>
            {
                self.mode = Mode::Normal;
            }
            _ => (),
        }
    }

    pub(super) fn extend_selection(&mut self, m: MouseEvent) -> Action {
        let Some((x, y)) = self.selecting.take() else {
            return Action::None;
        };
        let Some(p) = self
            .board
            .focused()
            .and_then(|b| self.panes.get(&b.item.id))
        else {
            return Action::None;
        };
        let grid = p.terminal.screen().grid();
        let col = usize::from(
            m.column
                .saturating_sub(p.rect.x)
                .min(p.rect.width.saturating_sub(1)),
        )
        .min(grid.cols.saturating_sub(1));
        let row = usize::from(
            m.row
                .saturating_sub(p.rect.y)
                .min(p.rect.height.saturating_sub(1)),
        )
        .min(grid.rows.saturating_sub(1));
        if (x, y) == (col, row)
            && matches!(m.kind, Mouse::Up(_))
            && self.copy.mode == SelectionKind::None
        {
            return Action::None;
        }
        if self.mode != Mode::Copy {
            if (x, y) == (col, row) {
                self.selecting = Some((x, y));
                return Action::None;
            }
            self.copy = begin(&p.terminal, self.wrap_search);
            self.copy.click(x, y, Some(grid));
            self.mode = Mode::Copy;
        }
        self.copy.drag_to(col, row);
        if matches!(m.kind, Mouse::Up(_)) {
            self.mode = Mode::Normal;
            if !self.copy.is_empty_selection(grid) {
                return self.yank(self.copy.yank_text(grid));
            }
        } else {
            self.selecting = Some((x, y))
        }
        Action::None
    }
}
