//! Find and keyboard copy mode share a frozen view of the selected pane.
//! Host output continues in the original widget beneath it.
mod index;
mod motion;
pub mod preview;
mod surface;
use crate::{
    commands::{Action, bindings},
    controls::*,
    state::{Panel, Ui},
};
pub use index::{Match, Transcript};
use mpx::{
    tui::copy::{CopyOutcome, CopyState, SelectionKind},
    vt::Grid,
};
use nsh_core::{
    keymap::{OverFocused, When},
    prelude::*,
};
use std::ops::Range;

#[derive(Default)]
pub(crate) struct Saved {
    pub query: String,
    cursor: Option<(usize, usize)>,
    pub advance: bool,
}

#[derive(Clone, Copy)]
struct Review {
    ui: Ui,
    grid: Stored<Grid>,
    position: Signal<CopyState>,
    extent: Signal<(u16, u16)>,
    searching: Signal<bool>,
    query: Signal<String>,
    index: Stored<Option<Transcript>>,
    hits: Stored<Vec<Range<u32>>>,
    hit: Signal<Option<Match>>,
    counter: Signal<(usize, usize)>,
    reverse: Signal<bool>,
    repeat: Signal<usize>,
    pending: Signal<Option<motion::Find>>,
    previous: Stored<Option<(motion::Find, char)>>,
    origin: Stored<Option<(usize, usize)>>,
    before_search: Stored<Option<CopyState>>,
}

impl Review {
    fn search(self, query: &str) {
        let hits = if query.is_empty() {
            Vec::new()
        } else {
            if self.index.with(|v| v.is_none()) {
                self.index
                    .replace(Some(self.grid.with(|g| Transcript::new(g))));
            }
            self.index
                .with(|i| i.as_ref().map(|t| t.search(query)).unwrap_or_default())
        };
        let count = hits.len();
        self.hits.replace(hits);
        if !query.is_empty() || self.ui.panel.get_untracked() == Panel::Find {
            self.ui.last_search.with(|s| s.query = query.to_owned());
        }
        let at = self
            .origin
            .with(|origin| self.near((*origin)?, self.reverse.get_untracked()));
        self.jump(at.unwrap_or(count.saturating_sub(1)));
    }

    fn near(self, point: (usize, usize), reverse: bool) -> Option<usize> {
        self.index.with(|t| {
            self.grid.with(|g| {
                self.hits
                    .with(|hits| t.as_ref()?.next(g, hits, point, reverse))
            })
        })
    }

    fn point(self) -> (usize, usize) {
        let position = self.position.get_untracked();
        (
            position.cursor_x,
            self.grid.with(|g| position.cursor_abs_y(g)),
        )
    }

    fn jump(self, n: usize) {
        let count = self.hits.with(|v| v.len());
        self.counter.set((n, count));
        let found = self.hits.with(|v| {
            let range = v.get(n)?;
            self.grid
                .with(|g| self.index.with(|i| i.as_ref()?.locate(g, range)))
        });
        self.hit.set(found);
        if let Some(Match { start: (x, y), .. }) = found {
            self.ui
                .last_search
                .with(|s| s.cursor = Some((x, self.grid.with(|g| g.row_at(y)))));
            let rows = usize::from(self.extent.get_untracked().1);
            let history = self.grid.with(|g| g.history_len());
            self.position.update(|cs| {
                cs.scroll_to_match(x, y, history + cs.hidden_rows, rows);
            });
        }
    }

    fn step(self, forward: bool) {
        let (at, count) = self.counter.get_untracked();
        if count == 0 {
            return;
        }
        let from = if self.hit.get_untracked().is_none() {
            self.near(self.point(), !forward)
        } else {
            None
        };
        let n = self.repeat.get_untracked().max(1);
        self.repeat.set(0);
        let by = n - usize::from(from.is_some());
        let start = from.unwrap_or(at);
        self.jump(if forward {
            (start + by) % count
        } else {
            (start + count - by % count) % count
        });
    }

    fn search_prompt(self, reverse: bool) {
        self.before_search
            .replace(Some(self.position.get_untracked()));
        self.origin.replace(Some(self.point()));
        self.query.set(String::new());
        self.reverse.set(reverse);
        self.searching.set(true);
    }

    fn submit(self) {
        if self.ui.panel.get_untracked() == Panel::Find {
            self.step(!self.reverse.get_untracked());
        } else {
            self.searching.set(false);
        }
    }

    fn copy_line(self) {
        let Some(hit) = self.hit.get_untracked() else {
            return;
        };
        if let Some(line) = self
            .index
            .with(|i| Some(i.as_ref()?.line(hit.start.1)?.to_string()))
        {
            self.ui.copy(line);
            self.ui.dismiss();
        }
    }

    // Review owns the keyboard while open. Resolve the same remappings as
    // the workspace without letting other desktop shortcuts into a field.
    fn shortcut(self, action: Action, run: impl Fn() + Copy + 'static) {
        let Some(binding) = bindings().iter().find(|b| b.action == action) else {
            return;
        };
        let overrides = self.ui.overrides.get_untracked();
        if !apple_keys() && action == Action::FindNext && !overrides.custom(binding.name) {
            // Outside Find, Ctrl-G belongs to the shell.
            bind("ctrl+g", run);
        } else {
            for key in binding.keys(&overrides) {
                bind(key, run);
            }
        }
    }

    fn find_bar(self) -> View {
        self.shortcut(Action::FindNext, move || self.step(true));
        bind(
            if apple_keys() {
                "cmd+shift+g"
            } else {
                "ctrl+shift+g"
            },
            move || self.step(false),
        );
        bind("shift+enter", move || self.step(false));
        bind("escape", move || {
            if self.ui.panel.get_untracked() == Panel::Find {
                self.ui.dismiss();
            } else {
                if let Some(s) = self.before_search.replace(None) {
                    self.position.set(s);
                }
                self.hit.set(None);
                self.searching.set(false);
            }
        });
        view()
            .gap(px(5.))
            .flex_row()
            .items_center()
            .child(view().flex_1().min_w(px(0.)).child(crate::dialogs::field(
                "Find in scrollback",
                self.query,
                true,
                move || self.submit(),
            )))
            .child(
                text(move || {
                    let (i, n) = self.counter.get();
                    if self.query.get().is_empty() {
                        String::new()
                    } else if n == 0 {
                        "No matches".into()
                    } else {
                        format!("{} / {n}", i + 1)
                    }
                })
                .text_color(paint(MUTED))
                .text_size(px(12.)),
            )
            .child(action("Up", "Previous match", move || self.step(false)))
            .child(action("Down", "Next match", move || self.step(true)))
            .child(action("Copy", "Copy matching line", move || {
                self.copy_line()
            }))
    }

    fn copy_bar(self) -> View {
        self.register();
        bind("/", move || self.search_prompt(false));
        self.shortcut(Action::Open(Panel::Find), move || self.search_prompt(false));
        bind("shift+/", move || self.search_prompt(true));
        bind("n", move || self.step(!self.reverse.get_untracked()));
        bind("shift+n", move || self.step(self.reverse.get_untracked()));
        view()
            .flex_row()
            .items_center()
            .gap(px(10.))
            .child(
                text(move || match self.position.with(|s| s.mode) {
                    SelectionKind::None => "Copy Mode",
                    SelectionKind::Line => "Line selection",
                    SelectionKind::Character => "Character selection",
                    SelectionKind::Rectangle => "Rectangle selection",
                })
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(paint(ACCENT))
                .text_size(px(13.)),
            )
            .child(
                text(move || match self.repeat.get() {
                    0 => String::new(),
                    n => n.to_string(),
                })
                .text_color(paint(ACCENT))
                .text_size(px(12.)),
            )
            .child(
                text("hjkl  Move     v  Select     y  Copy     /  Find")
                    .text_size(px(12.))
                    .flex_1()
                    .number_of_lines(1)
                    .text_color(paint(MUTED)),
            )
            .child(action("Search", "Search history", move || {
                self.search_prompt(false)
            }))
            .child(action("Copy", "Copy selection", move || self.yank(false)))
    }
}

fn bind(key: &str, action: impl Fn() + 'static) {
    on_key_with(
        key,
        KeyOptions {
            repeat: true,
            when: When::Always,
            over_focused: OverFocused::Always,
            ..Default::default()
        },
        move |_| action(),
    );
}

pub(crate) fn overlay(ui: Ui, model: Stored<crate::emulator::Model>) -> impl IntoElement {
    let grid = model.with(|m| m.borrow().screen().grid().clone());
    let position = CopyState::enter(Some(&grid));
    let extent = signal((grid.cols as u16, grid.rows as u16));
    let find = ui.panel.get_untracked() == Panel::Find;
    let origin = ui.last_search.with(|s| {
        if !find || !std::mem::take(&mut s.advance) {
            return None;
        }
        let (x, row) = s.cursor?;
        Some((x, grid.abs_at(row)?))
    });
    let review = Review {
        origin: stored(origin),
        before_search: stored(None),
        ui,
        grid: stored(grid),
        position: signal_with(position, SignalEquals::Never),
        extent,
        searching: signal(find),
        query: signal(if find {
            ui.last_search.with(|v| v.query.clone())
        } else {
            String::new()
        }),
        index: stored(None),
        hits: stored(Vec::new()),
        hit: signal(None),
        counter: signal((0, 0)),
        reverse: signal(false),
        repeat: signal(0),
        pending: signal(None),
        previous: stored(None),
    };
    effect(move || review.search(&review.query.get()));
    view()
        .absolute()
        .inset_0()
        .z_index(1024)
        .bg(move || rgb(crate::theme::terminal_colors(|c| c.background())))
        .child(
            view()
                .px(px(6.))
                .py(px(5.))
                .items_center()
                .flex_row()
                .bg(paint(RAISED))
                .child(view().flex_1().min_w(px(0.)).child(dynamic(move || {
                    if review.searching.get() {
                        review.find_bar()
                    } else if let Some(find) = review.pending.get() {
                        review.character_field(find)
                    } else {
                        review.copy_bar()
                    }
                })))
                .child(action("Close", "Return to terminal", move || ui.dismiss())),
        )
        .child(
            view()
                .flex_1()
                .min_h(px(0.))
                .overflow_hidden()
                .px(move || {
                    px(f32::from(
                        ui.settings.with(|s| s.interface.padding_x.min(32)),
                    ))
                })
                .child(surface::screen(review)),
        )
}
