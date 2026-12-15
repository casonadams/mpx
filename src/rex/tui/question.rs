use super::{Action, App, Mode};
use crate::keys::{KeyCode as K, KeyEvent, KeyModifiers as Mods};
use crate::rex::workspace::{Answers, Question};

impl App {
    pub(super) fn present(&mut self, label: &str, question: Question) {
        // A remote prompt must not take over a local search or form.
        if self.current != label || self.mode != Mode::Normal || !question.active() {
            return;
        }
        let draft = Answers::new(question.prompt.clone());
        self.question = Some((question, draft));
        self.held.clear();
        self.drag = None;
        self.mode = Mode::Question;
    }

    pub(super) fn close_question(&mut self) {
        if self.question.take().is_some() {
            self.mode = Mode::Expired;
        }
    }

    pub(super) fn question_key(&mut self, key: KeyEvent) -> Action {
        let Some((question, draft)) = &mut self.question else {
            return Action::None;
        };
        let ctrl = key.modifiers.contains(Mods::CONTROL);
        if !question.active() {
            self.close_question();
        } else if key.code == K::Esc || ctrl && key.code == K::Char('c') {
            self.question.take().unwrap().0.cancel();
            self.mode = Mode::Normal;
        } else {
            match key.code {
                K::Enter => {
                    if let Some(value) = draft.selection() {
                        let (question, _) = self.question.take().unwrap();
                        if let Err(e) = question.respond(value) {
                            self.notice = e.message
                        }
                        self.mode = Mode::Normal;
                    }
                }
                K::Up => draft.step(-1),
                K::Down => draft.step(1),
                K::PageUp => {
                    draft.step(-isize::try_from(self.height.saturating_sub(3)).unwrap_or(1))
                }
                K::PageDown => {
                    draft.step(isize::try_from(self.height.saturating_sub(3)).unwrap_or(1))
                }
                K::Tab | K::Char(' ') if draft.prompt.multiple => draft.toggle(),
                K::Char('u') if ctrl => draft.edit(String::new()),
                K::Backspace => {
                    let mut value = std::mem::take(&mut draft.text);
                    value.pop();
                    draft.edit(value);
                }
                K::Char(c) if !c.is_control() && !ctrl => {
                    let mut value = std::mem::take(&mut draft.text);
                    value.push(c);
                    draft.edit(value);
                }
                _ => (),
            }
        }
        if self.board.identity.session.is_empty() && self.mode == Mode::Normal {
            self.mode = Mode::Picker;
        }
        Action::None
    }
}
