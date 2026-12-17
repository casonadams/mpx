//! Rex's desktop motions use the terminal grid and mpx's selection model.
//! In particular, w/b are word motions here, and Ctrl-U/D move half pages.
use super::*;
use mpx::command::{CopyAction, CopyWhat, Motion};
use mpx::tui::copy::apply_action;

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Find {
    forward: bool,
    to: bool,
}

const MOVES: &[(&str, Motion)] = {
    use Motion::*;
    &[
        ("h left", Left),
        ("l right", Right),
        ("j down", Down),
        ("k up", Up),
        ("w", NextWord { big: false }),
        ("b", PreviousWord { big: false }),
        ("e", NextWordEnd { big: false }),
        ("shift+w", NextWord { big: true }),
        ("shift+b", PreviousWord { big: true }),
        ("shift+e", NextWordEnd { big: true }),
        ("home", LineStart),
        ("shift+6", BackToIndentation),
        ("shift+4 end", LineEnd),
        ("shift+h", TopLine),
        ("shift+m", MiddleLine),
        ("shift+l", BottomLine),
        ("ctrl+u", HalfPageUp),
        ("ctrl+d", HalfPageDown),
        ("ctrl+b pageup", PageUp),
        ("ctrl+f pagedown", PageDown),
        ("ctrl+y", ScrollUp),
        ("ctrl+e", ScrollDown),
        ("g", HistoryTop),
        ("shift+g", HistoryBottom),
    ]
};
const EXTEND: &[(&str, Motion)] = {
    use Motion::*;
    &[
        ("shift+left", Left),
        ("shift+right", Right),
        ("shift+up", Up),
        ("shift+down", Down),
        ("alt+shift+left", PreviousWord { big: false }),
        ("alt+shift+right", NextWord { big: false }),
        ("shift+home shift+cmd+left", LineStart),
        ("shift+end shift+cmd+right", LineEnd),
        ("shift+pageup", PageUp),
        ("shift+pagedown", PageDown),
        ("shift+cmd+up", HistoryTop),
        ("shift+cmd+down", HistoryBottom),
    ]
};

fn paragraph(g: &Grid, cs: &CopyState, forward: bool) -> usize {
    let mut y = cs.cursor_abs_y(g);
    let end = g.history_len() + g.rows;
    // The current line counts. From the last line of a paragraph the
    // adjacent blank is already a boundary. From a blank, skip the gap.
    let mut in_text = g.line_text(y).is_some_and(|s| !s.is_empty());
    while let Some(next) = y
        .checked_add_signed(if forward { 1 } else { -1 })
        .filter(|&i| i < end)
    {
        y = next;
        let blank = g.line_text(y).is_none_or(|s| s.is_empty());
        if blank && in_text {
            break;
        }
        in_text |= !blank;
    }
    y
}

fn motion(g: &Grid, s: &mut CopyState, action: Motion, rows: u16) {
    let apply = |cs: &mut CopyState| {
        apply_action(
            cs,
            &CopyAction::Move {
                motion: action,
                cancel_at_bottom: false,
            },
            Some(g),
            (g.cols as u16, rows),
        );
    };
    apply(s);
    if g.line_cell(s.cursor_abs_y(g), s.cursor_x)
        .is_some_and(|c| c.is_wide_spacer())
    {
        if matches!(action, Motion::Right) && s.cursor_x + 1 < g.cols {
            apply(s)
        } else {
            s.cursor_x = s.cursor_x.saturating_sub(1);
        }
    }
}

impl Review {
    fn count(self) -> usize {
        let n = self.repeat.get_untracked();
        self.repeat.set(0);
        n.max(1)
    }

    pub(super) fn execute(self, action: CopyAction) {
        let mut cs = self.position.get_untracked();
        let result = self.grid.with(|g| {
            apply_action(
                &mut cs,
                &action,
                Some(g),
                (g.cols as u16, self.extent.get_untracked().1),
            )
        });
        self.position.set(cs);
        self.repeat.set(0);
        self.hit.set(None);
        match result {
            CopyOutcome::Exit => self.ui.dismiss(),
            CopyOutcome::Yank(text) => {
                self.ui.copy(text);
                self.ui.dismiss();
            }
            _ => (),
        }
    }

    pub(super) fn yank(self, end: bool) {
        self.execute(CopyAction::Copy {
            what: if end {
                CopyWhat::EndOfLine
            } else {
                CopyWhat::SelectionOrLine
            },
            cancel: true,
            clear: true,
            pipe: None,
        });
    }

    fn movement(self, m: Motion, extend: bool) {
        if extend
            && self
                .position
                .with_untracked(|s| s.mode == SelectionKind::None)
        {
            let count = self.repeat.get_untracked();
            self.execute(CopyAction::BeginSelection);
            self.repeat.set(count);
        }
        self.travel(move |_, _| m);
    }

    fn travel(self, resolve: impl Fn(&Grid, &CopyState) -> Motion) {
        let count = self.count();
        let rows = self.extent.get_untracked().1;
        let mut cs = self.position.get_untracked();
        self.grid.with(|g| {
            for _ in 0..count {
                let old = (cs.cursor_x, cs.cursor_y, cs.scroll_offset);
                let action = resolve(g, &cs);
                motion(g, &mut cs, action, rows);
                if old == (cs.cursor_x, cs.cursor_y, cs.scroll_offset) {
                    break;
                }
            }
        });
        self.position.set(cs);
        self.hit.set(None);
    }

    fn digit(self, n: usize) {
        if n == 0 && self.repeat.get_untracked() == 0 {
            self.movement(Motion::LineStart, false);
        } else {
            self.repeat
                .update(|value| *value = (*value * 10 + n).min(20000));
        }
    }

    fn jump_char(self, find: Find, ch: char, repeated: bool) {
        let count = self.count();
        let mut cs = self.position.get_untracked();
        self.grid.with(|g| {
            let Some(line) = g.line_cells(cs.cursor_abs_y(g)) else {
                return;
            };
            let here = cs.cursor_x;
            let mut prior = here;
            let mut left = count;
            // t/T stop one glyph short. A repeat must pass the adjacent
            // match, and a wide glyph occupies two cells but only one stop.
            for offset in 1..line.len() {
                let x = if find.forward {
                    here + offset
                } else if let Some(x) = here.checked_sub(offset) {
                    x
                } else {
                    break;
                };
                let Some(cell) = line.get(x) else { break };
                if cell.is_wide_spacer() {
                    continue;
                }
                if cell.c == ch && !(repeated && find.to && prior == here) {
                    left -= 1;
                    if left == 0 {
                        cs.cursor_x = if find.to { prior } else { x };
                        break;
                    }
                }
                prior = x;
            }
        });
        self.position.set(cs);
        self.hit.set(None);
    }

    pub(super) fn character_field(self, find: Find) -> View {
        bind("escape", move || self.pending.set(None));
        view()
            .flex_row()
            .items_center()
            .gap(px(10.))
            .child(
                text(if find.forward {
                    "Find character"
                } else {
                    "Find previous character"
                })
                .text_color(paint(TEXT))
                .text_size(px(13.)),
            )
            .child(
                nsh_base::input()
                    .flex_1()
                    .auto_focus(true)
                    .h(px(32.))
                    .bg(paint(BASE))
                    .text_color(paint(TEXT))
                    .on_change(move |s: &str| {
                        if let Some(ch) = s.chars().next() {
                            self.pending.set(None);
                            self.previous.replace(Some((find, ch)));
                            self.jump_char(find, ch, false);
                        }
                    }),
            )
    }

    pub(super) fn register(self) {
        for (commands, extend) in [(MOVES, false), (EXTEND, true)] {
            for &(keys, action) in commands {
                for key in keys.split_whitespace() {
                    bind(key, move || self.movement(action, extend));
                }
            }
        }
        for n in 0..10 {
            bind(&n.to_string(), move || self.digit(n));
        }
        for (key, action) in [
            ("escape", CopyAction::ClearSelectionOrCancel),
            ("q", CopyAction::Cancel),
            ("v", CopyAction::ToggleSelection),
            ("shift+v", CopyAction::ToggleLineSelection),
            ("ctrl+v", CopyAction::RectangleToggle),
            ("o", CopyAction::OtherEnd),
        ] {
            bind(key, move || self.execute(action.clone()));
        }
        for (key, forward) in [("shift+[", false), ("shift+]", true)] {
            bind(key, move || {
                self.travel(|g, s| Motion::GotoLine(paragraph(g, s, forward)))
            });
        }
        for (key, forward, to) in [
            ("f", true, false),
            ("shift+f", false, false),
            ("t", true, true),
            ("shift+t", false, true),
        ] {
            bind(key, move || self.pending.set(Some(Find { forward, to })));
        }
        for (key, reverse) in [(";", false), (",", true)] {
            bind(key, move || {
                if let Some((mut find, ch)) = self.previous.with(|p| *p) {
                    find.forward ^= reverse;
                    self.jump_char(find, ch, true);
                }
            });
        }
        for key in ["y", "enter"] {
            bind(key, move || self.yank(false));
        }
        bind("shift+d", move || self.yank(true));
    }
}
