use super::*;
use crate::navigation::Jump;
use mpx::rex::workspace::LayoutAction;
use nsh_core::element::desktop::MenuItem;

pub(super) fn strip(ui: Ui) -> impl IntoElement {
    let available = signal(0.);
    let width = computed(move || {
        let count = ui.board.with(|b| b.windows.len()).max(1) as f32;
        let settings = ui.settings.with(|s| s.interface);
        let icons = if settings.numbered_tabs {
            1
        } else {
            settings.strip_icons.min(5)
        };
        let extra = f32::from(icons.saturating_sub(1)) * 21.;
        if settings.fill_tabs {
            return ((available.get() + 4.) / count - 4.)
                .floor()
                .max(140. + extra);
        }
        // Reserve room for the selected tab's menu and each gap. After
        // the labels reach a useful minimum the strip scrolls horizontally.
        ((available.get() - 34.) / count - 4.)
            .floor()
            .clamp(106. + extra, 140. + extra)
    });
    scroll()
        .horizontal()
        .on_layout(move |bounds: &Bounds<Points>| available.set(bounds.size.width.0))
        .flex_1()
        .min_w(px(0.))
        .child(
            view()
                .flex_row()
                .items_center()
                .h(px(TOOLBAR_HEIGHT - 2.))
                .gap(px(4.))
                .child(tabs(ui, List::Strip(width))),
        )
}

impl Ui {
    /// A title is presentation only. Keep the host's explicit names, and
    /// continue using its stable IDs for switching, closing and renaming.
    pub fn tab_title(self, pane: &str, title: String) {
        self.board.with_untracked(|b| {
            if !b.active.is_empty()
                && b.focused().is_some_and(|p| p.item.id == pane)
                && !self.tab_titles.with_untracked(|titles| {
                    titles
                        .get(&b.active)
                        .is_some_and(|(id, label)| id == pane && *label == title)
                })
            {
                self.tab_titles.update(|titles| {
                    titles.insert(b.active.clone(), (pane.to_owned(), title));
                });
            }
        });
    }

    pub fn display_tab(self, item: &Item) -> Item {
        let mut tab = item.clone();
        if item.label == item.id
            || item
                .label
                .strip_prefix("Window ")
                .is_some_and(|suffix| suffix.len() == 8 && item.id.ends_with(suffix))
        {
            tab.label = self
                .tab_titles
                .with(|titles| titles.get(&item.id).map(|(_, label)| label.clone()))
                .filter(|title| !title.trim().is_empty())
                .unwrap_or_else(|| "Shell".into());
        }
        tab
    }

    pub(super) fn matching_tabs(
        self,
        b: &mpx::rex::workspace::Board,
        sid: &str,
        filter: &str,
    ) -> Vec<(usize, Item)> {
        let (tabs, panes) = b.tabs(sid);
        let session = b
            .sessions
            .iter()
            .find(|s| s.id == sid)
            .map_or("", |s| s.label.as_str());
        let all = filter.is_empty() || session.to_lowercase().contains(filter);
        let includes = |name: &str| name.to_lowercase().contains(filter);
        let related: std::collections::HashSet<_> = panes
            .iter()
            .filter(|p| !all && includes(&p.item.label))
            .map(|p| &p.window)
            .collect();
        tabs.iter()
            .enumerate()
            .map(|(i, t)| {
                (
                    i,
                    if sid == b.identity.session {
                        self.display_tab(t)
                    } else {
                        t.clone()
                    },
                )
            })
            .filter(|(_, t)| all || includes(&t.label) || related.contains(&t.id))
            .collect()
    }
}

type Session = Option<ReadSignal<Item>>;

#[derive(Clone, Copy)]
pub(super) enum List {
    Strip(Memo<f32>),
    Sidebar(ReadSignal<Item>),
}

impl List {
    fn session(self) -> Session {
        match self {
            Self::Strip(_) => None,
            Self::Sidebar(item) => Some(item),
        }
    }
}
fn sid(ui: Ui, entry: Session) -> String {
    entry.map_or_else(
        || ui.board.with(|b| b.identity.session.clone()),
        |s| s.get().id,
    )
}

pub(super) fn tabs(ui: Ui, list: List) -> impl IntoElement {
    let session = list.session();
    each(
        move || {
            let filter = if session.is_none() {
                String::new()
            } else {
                ui.sidebar_filter.get().to_lowercase()
            };
            let id = sid(ui, session);
            ui.board.with(|b| ui.matching_tabs(b, &id, &filter))
        },
        |entry: &(usize, Item)| entry.1.id.clone(),
        move |entry, _| tab(ui, entry, list),
    )
}

fn tab(ui: Ui, entry: ReadSignal<(usize, Item)>, list: List) -> impl IntoElement {
    let session = list.session();
    let horizontal = session.is_none();
    let current = move || ui.board.with(|b| sid(ui, session) == b.identity.session);
    let active = move || current() && ui.board.with(|b| entry.with(|(_, t)| b.active == t.id));
    let icons = computed(move || {
        let settings = ui.settings.with(|s| s.interface);
        let limit = if horizontal {
            settings.strip_icons.min(5)
        } else {
            settings.sidebar_icons.min(3)
        };
        if settings.numbered_tabs || limit == 0 {
            return Vec::new();
        }
        entry.with(|(_, tab)| {
            let id = sid(ui, session);
            let mut names: Vec<_> = ui.board.with(|b| {
                b.tabs(&id)
                    .1
                    .iter()
                    .filter(|p| p.window == tab.id)
                    .take(usize::from(limit))
                    .map(|p| p.item.label.clone())
                    .collect()
            });
            if names.is_empty() {
                names.push(tab.label.clone());
            }
            names
        })
    });
    let row_ref = element_ref();
    let selected = computed(move || {
        active().then(|| {
            let extent = match list {
                List::Strip(width) => width.get(),
                List::Sidebar(_) => ui.settings.with(|s| f32::from(s.interface.sidebar_size)),
            };
            (entry.get().0, extent, ui.surface_size.get())
        })
    });
    effect(move || {
        if selected.get().is_some() {
            let mut options = nsh_core::RevealOptions::default();
            options.vertical = nsh_core::ScrollAlignment::Nearest;
            options.animated = false;
            row_ref.reveal(options);
        }
    });
    let size = move || {
        px(if horizontal {
            13.
        } else {
            ui.settings
                .with(|s| s.interface.sidebar_size.clamp(10, 20) as f32)
        })
    };
    let mut row = view()
        .element_ref(&row_ref)
        .label(move || format!("Tab · {}", entry.get().1.label))
        .on_context_menu(move |event: &ContextMenuEvent| {
            let target = Jump {
                session: untracked(|| sid(ui, session)),
                tab: entry.get_untracked().1.id,
                pane: None,
            };
            tab_menu(ui, target, Some(event));
        })
        .flex_row()
        .items_center()
        .h(move || px(if horizontal { 30. } else { size().0 + 20. }))
        .rounded(px(if horizontal { 12. } else { 9. }))
        .border_1()
        .border_color(move || {
            if active() {
                ink(LINE)
            } else {
                ink(SIDEBAR).alpha(0.)
            }
        })
        .bg(move || {
            if active() {
                ink(RAISED).alpha(if ui.interface().glass { 0.35 } else { 1. })
            } else {
                ink(SIDEBAR).alpha(0.)
            }
        })
        .hover(|s| s.bg(paint(HOVER)))
        // The material sits under the selected tab, never on its text or
        // controls. Older systems use the same shape with a regular blur.
        .child(when(
            move || active() && ui.interface().glass,
            move || {
                view()
                    .absolute()
                    .inset_0()
                    .rounded(px(if horizontal { 12. } else { 9. }))
                    .pointer_events(nsh_core::PointerEvents::None)
                    .backdrop_blur(px(10.))
                    .glass_effect(nsh_core::GlassEffect::Regular)
                    // Native glass can be light even over a dark custom
                    // theme. Tint the content side to keep both labels legible.
                    .child(
                        view()
                            .absolute()
                            .inset_0()
                            .rounded(px(if horizontal { 12. } else { 9. }))
                            .bg(|| ink(RAISED).alpha(0.88)),
                    )
            },
        ));
    if let List::Strip(width) = list {
        row = row.w(move || {
            let menu = active() && !ui.settings.with(|s| s.interface.fill_tabs);
            px(width.get() + if menu { 34. } else { 0. })
        });
    }
    row.child(
        view()
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .pl(px(9.))
            .pr(px(6.))
            .gap(px(8.))
            .items_center()
            .flex_row()
            .cursor_pointer()
            .on_press(move || {
                ui.jump(Jump {
                    session: untracked(|| sid(ui, session)),
                    tab: entry.get_untracked().1.id,
                    pane: None,
                });
            })
            .child(dynamic(move || {
                if ui.settings.with(|s| s.interface.numbered_tabs) {
                    view()
                        .w(px(19.))
                        .h(px(19.))
                        .rounded(px(5.))
                        .items_center()
                        .justify_center()
                        .bg(move || ink(if active() { ACTIVE } else { BASE }))
                        .child(
                            text(move || (entry.get().0 + 1).to_string())
                                .text_size(px(11.))
                                .text_color(paint(TEXT)),
                        )
                        .into_element()
                } else {
                    let settings = ui.settings.with(|s| s.interface);
                    let mut group = view().flex_row().gap(px(2.));
                    let names = icons.get();
                    if names.is_empty() {
                        group = group.absolute();
                    }
                    for name in names {
                        group = group.child(
                            view()
                                .label(format!("Tab icon · {name}"))
                                .tooltip(text(name.clone()))
                                .child(program(&name, true, active(), settings)),
                        );
                    }
                    group.into_element()
                }
            }))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(5.))
                    .min_w(px(0.))
                    .flex_1()
                    .overflow_hidden()
                    .child(
                        text(move || entry.get().1.label)
                            .text_size(size)
                            .flex_shrink(0.1)
                            .number_of_lines(1)
                            .text_color(move || ink(if active() { TEXT } else { MUTED })),
                    )
                    .child(crate::controls::directory(ui, true, move || {
                        if horizontal || ui.board.with(|b| b.identity.session != sid(ui, session)) {
                            return None;
                        }
                        entry.with(|(_, tab)| {
                            ui.tab_titles
                                .with(|titles| titles.get(&tab.id).map(|(pane, _)| pane.clone()))
                        })
                    })),
            )
            .child(when(
                move || entry.with(|(_, t)| ui.mark_in(&sid(ui, session), &t.id, false)),
                move || {
                    view()
                        .label("Unread tab")
                        .w(px(7.))
                        .h(px(7.))
                        .rounded(px(4.))
                        .bg(paint(ACCENT))
                },
            ))
            .child(when(
                move || entry.with(|(_, t)| ui.mark_in(&sid(ui, session), &t.id, true)),
                move || view().label("Muted tab").child(icon("Mute", MUTED, 13.)),
            ))
            .child(when(current, move || activity::badge(ui, entry))),
    )
    .child(when(active, move || {
        action("More", "Tab actions", move || {
            tab_menu(
                ui,
                Jump {
                    session: ui.session(),
                    tab: entry.get_untracked().1.id,
                    pane: None,
                },
                None,
            )
        })
    }))
}

fn tab_menu(ui: Ui, target: Jump, at: Option<&ContextMenuEvent>) {
    if !ui.connected() || ui.panel.get_untracked() != Panel::None {
        return;
    }
    let generation = ui.generation.get_untracked();
    let current = ui.session() == target.session;
    let selected = current && ui.board.with_untracked(|b| b.active == target.tab);
    let muted = untracked(|| ui.marked(&target.tab, true));
    let unread = untracked(|| ui.marked(&target.tab, false));
    let item = |name: &str, func: fn(Ui, &Jump)| {
        let target = target.clone();
        MenuItem::new(name).on_select(move || {
            if ui.generation.get_untracked() == generation
                && ui.connected()
                && ui.board.with_untracked(|b| {
                    (!current || b.identity.session == target.session)
                        && (!selected || b.active == target.tab)
                        && b.tabs(&target.session).0.iter().any(|t| t.id == target.tab)
                })
                && ui.panel.get_untracked() == Panel::None
            {
                func(ui, &target)
            }
        })
    };
    let mut menu = Vec::new();
    if !selected {
        menu.push(item("Show tab", |ui, target| ui.jump(target.clone())));
    }
    menu.push(item("Copy tab ID", |ui, target| {
        ui.copy(target.tab.clone())
    }));
    if !current {
        return popup(menu, at);
    }
    menu.extend([
        item("New tab", |ui, _| ui.new_tab()),
        MenuItem::separator(),
        item(
            if muted { "Unmute tab" } else { "Mute tab" },
            |ui, target| ui.mark_tab(target.tab.clone(), true),
        ),
        item(
            if unread {
                "Mark tab read"
            } else {
                "Mark tab unread"
            },
            |ui, target| ui.mark_tab(target.tab.clone(), false),
        ),
        item("Rename tab…", |ui, target| {
            ui.tab_dialog(Dialog::RenameWindow, &target.tab)
        }),
    ]);
    if selected {
        menu.extend([
            item("Move tab backward", |ui, _| {
                crate::commands::Action::MoveTab(false).run(ui)
            }),
            item("Move tab forward", |ui, _| {
                crate::commands::Action::MoveTab(true).run(ui)
            }),
        ]);
        if ui.app.is_some() {
            menu.push(item("Move tab to new window…", |ui, _| {
                ui.open(Panel::Organize(LayoutAction::MoveTabToWindow))
            }));
        }
        if ui
            .board
            .with_untracked(|b| LayoutAction::MoveTab.available(b))
        {
            menu.push(item("Move tab to session…", |ui, _| {
                ui.open(Panel::Organize(LayoutAction::MoveTab))
            }));
        }
        if ui
            .board
            .with_untracked(|b| LayoutAction::CloseOtherTabs.available(b))
        {
            menu.push(item("Close other tabs…", |ui, _| {
                ui.open(Panel::Organize(LayoutAction::CloseOtherTabs))
            }));
        }
    }
    menu.extend([
        MenuItem::separator(),
        item("Close tab…", |ui, target| {
            ui.tab_dialog(Dialog::CloseWindow, &target.tab)
        }),
    ]);
    popup(menu, at);
}
