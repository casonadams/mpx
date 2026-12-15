use super::{Action, App, Mode, Prompt};
use crate::keys::{KeyCode as K, KeyEvent, KeyModifiers as Mods};
use crate::rex::workspace::{
    Dialog,
    palette::{Action as Selection, Entry},
};

impl App {
    pub(super) fn palette(&mut self) -> Action {
        self.filter.clear();
        self.last_resize = None;
        self.update_palette();
        Action::None
    }

    // A repaint or a newly created window must never change what Enter
    // will invoke. Refresh the list only when the user edits the query.
    pub(super) fn update_palette(&mut self) {
        self.mode = Mode::Palette(self.board.palette(&self.filter).into());
        self.index = 0;
    }

    pub(super) fn palette_key(&mut self, key: KeyEvent, rows: &[Entry]) -> Action {
        match key.code {
            K::Enter => {
                let Some(row) = rows.get(self.index) else {
                    return Action::None;
                };
                self.mode = Mode::Normal;
                if !self.online() {
                    self.notice = "Reconnect to run commands".into();
                    return Action::None;
                }
                return match row.action {
                    Selection::Dialog(which) => self.dialog(which),
                    Selection::Links => self.links(),
                    Selection::Find => {
                        self.enter_copy();
                        self.copy.search_prompt = Some(crate::tui::copy::SearchPrompt::new(
                            crate::command::SearchDirection::Down,
                        ));
                        Action::None
                    }
                    Selection::Run(op) => match op.command(&self.board, &row.target) {
                        Ok(command) => Action::Send(self.current.clone(), command),
                        Err(err) => {
                            self.notice = err.to_string();
                            Action::None
                        }
                    },
                };
            }
            K::Char('u') if key.modifiers.contains(Mods::CONTROL) => self.filter.clear(),
            K::Char(c) if !key.modifiers.intersects(!Mods::SHIFT) && !c.is_control() => {
                if self.filter.len() < 1024 {
                    self.filter.push(c);
                }
            }
            K::Backspace => {
                self.filter.pop();
            }
            _ => return self.navigate(key, rows.len()),
        }
        self.update_palette();
        Action::None
    }

    pub(super) fn dialog(&mut self, which: Dialog) -> Action {
        match which.bind(&self.board) {
            Ok(form) => {
                self.text = form.name.clone();
                self.mode = Mode::Prompt(Prompt::Workspace(form.into()));
            }
            Err(e) => self.notice = e.to_string(),
        }
        Action::None
    }
}
