use super::*;
use mpx::rex::{hosts::Profile, workspace::Command};

pub(super) fn sidebar(ui: Ui, side: Layout) -> impl IntoElement {
    use nsh_base::{HandleEdge, resize_handle};

    // Keep room for both the title bar controls and a usable terminal.
    // Preview the edge while dragging. The terminals resize just once, and
    // narrowing the window never overwrites the saved width.
    let clamp = |w: f32| {
        w.round()
            .clamp(226., (window().width.0 - 280.).clamp(226., 440.))
    };
    let width = move || clamp(ui.settings.with(|s| f32::from(s.interface.sidebar_width)));
    let right = side == Layout::Right;
    let start = stored(0.);
    let preview = signal(None::<f32>);
    let moved = move |by: &Points| clamp(start.with(|w| *w) + if right { -by.0 } else { by.0 });
    view()
        .relative()
        .w(move || px(width()))
        .min_h(px(0.))
        .child(toolbar(ui, false))
        .child(when(move || ui.filtering.get(), move || filter(ui)))
        .child(when(move || ui.activity.get(), move || activity::list(ui)))
        .child(when(
            move || !ui.activity.get(),
            move || {
                scroll().flex_1().min_h(px(0.)).child(
                    view()
                        .px(px(8.))
                        .gap(px(7.))
                        .pb(px(10.))
                        .child(host(ui, "Local".into(), true))
                        .child(each(
                            move || {
                                ui.profiles
                                    .with(|p| p.available().cloned().collect::<Vec<_>>())
                            },
                            |p: &Profile| p.label.clone(),
                            move |profile, _| host(ui, profile.get_untracked().label, false),
                        )),
                )
            },
        ))
        .child(
            view()
                .flex_row()
                .items_center()
                .px(px(7.))
                .h(px(42.))
                .gap(px(3.))
                .child(action("Settings", "Settings", move || {
                    ui.open(Panel::Settings(crate::theme::Page::Interface))
                }))
                .child(action("Font", "Terminal font", move || {
                    ui.open(Panel::Font)
                }))
                .child(action("Phone", "Connect phone", move || {
                    ui.open(Panel::Phone)
                }))
                .child(view().flex_1())
                .child(dimensions(ui))
                .child(action("AddHost", "Add SSH host", move || {
                    ui.open(Panel::AddHost)
                })),
        )
        .child(
            resize_handle()
                .edge(if right {
                    HandleEdge::Leading
                } else {
                    HandleEdge::Trailing
                })
                .accessibility_label("Resize sidebar")
                .on_drag_start(move || {
                    start.replace(untracked(width));
                })
                .on_drag_move(move |by: &Points| preview.set(Some(moved(by))))
                .on_drag_end(move |by: &Points| {
                    let new_width = moved(by);
                    preview.set(None);
                    if new_width != untracked(width) {
                        crate::theme::change(ui, |s| s.interface.sidebar_width = new_width as u16);
                    }
                }),
        )
        .child(when(
            move || preview.get().is_some(),
            move || {
                let at = move || px(preview.get().unwrap_or_else(width) - 1.);
                let line = view()
                    .absolute()
                    .z_index(2100)
                    .pointer_events(nsh_core::PointerEvents::None)
                    .top(px(0.))
                    .bottom(px(0.))
                    .w(px(2.))
                    .bg(paint(ACCENT));
                if right { line.right(at) } else { line.left(at) }
            },
        ))
}

fn filter(ui: Ui) -> impl IntoElement {
    view()
        .mx(px(8.))
        .mb(px(6.))
        .gap(px(4.))
        .items_center()
        .flex_row()
        .child(view().flex_1().min_w(px(0.)).child(crate::dialogs::field(
            "Filter tabs",
            ui.sidebar_filter,
            true,
            move || {
                let query = ui.sidebar_filter.get_untracked().to_lowercase();
                let target = ui.board.with_untracked(|b| {
                    b.sessions.iter().find_map(|s| {
                        let (_, tab) = ui.matching_tabs(b, &s.id, &query).into_iter().next()?;
                        Some(crate::navigation::Jump {
                            session: s.id.clone(),
                            tab: tab.id,
                            pane: None,
                        })
                    })
                });
                if let Some(target) = target {
                    ui.jump(target)
                }
            },
        )))
        .child(action("Close", "Clear filter", move || ui.filter(false)))
}

fn host(ui: Ui, name: String, local: bool) -> impl IntoElement {
    let label = signal(name);
    let selected = move || ui.host.get() == label.get();
    let connected = move || selected() && ui.connected();
    view()
        .gap(px(2.))
        .child(
            view()
                .flex_row()
                .items_center()
                .h(px(30.))
                .rounded(px(8.))
                .hover(|s| s.bg(paint(HOVER)))
                .child(
                    view()
                        .flex_1()
                        .min_w(px(0.))
                        .pl(px(9.))
                        .h_full()
                        .flex_row()
                        .gap(px(7.))
                        .items_center()
                        .cursor_pointer()
                        .on_press(move || {
                            if untracked(connected) {
                                ui.open(Panel::Switch)
                            } else {
                                ui.connect(label.get_untracked(), untracked(selected))
                            }
                        })
                        .child(icon(if local { "Computer" } else { "Host" }, MUTED, 15.))
                        .child(
                            text(move || label.get())
                                .text_color(paint(TEXT))
                                .number_of_lines(1)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_size(px(13.)),
                        )
                        .child(view().w(px(6.)).h(px(6.)).rounded(px(3.)).bg(move || {
                            if label.get() == ui.pending.get() {
                                ink(WARNING)
                            } else if connected() {
                                ink(ACCENT)
                            } else {
                                ink(MUTED).alpha(0.3)
                            }
                        })),
                )
                .child(when(
                    move || !local && ui.profiles.with(|p| p.is_saved(&label.get())),
                    move || {
                        action("Edit", "Edit SSH host", move || {
                            ui.edit(label.get_untracked())
                        })
                    },
                ))
                .child(when(connected, move || {
                    view()
                        .flex_row()
                        .child(action("Refresh", "Refresh sessions", move || {
                            ui.try_send(|s| s.send(Command::Refresh))
                        }))
                        .child(action("Plus", "New session", move || {
                            ui.open(Panel::Ask(Dialog::NewSession))
                        }))
                })),
        )
        .child(when(selected, move || {
            view()
                .gap(px(3.))
                .child(each(
                    move || ui.board.with(|b| b.sessions.clone()),
                    |s: &Item| s.id.clone(),
                    move |entry, _| session(ui, entry),
                ))
                .child(when(
                    move || ui.connected() && ui.board.with(|b| b.sessions.is_empty()),
                    || {
                        text("No sessions")
                            .text_color(paint(MUTED))
                            .text_size(px(12.))
                            .p(px(9.))
                    },
                ))
        }))
}

fn session(ui: Ui, entry: ReadSignal<Item>) -> impl IntoElement {
    let active = move || {
        ui.board
            .with(|b| entry.with(|s| s.id == b.identity.session))
    };
    let expanded = move || {
        ui.filtering.get()
            || !entry.with(|s| ui.marks.with(|marks| marks.collapsed.contains(&s.id)))
    };
    let toggle = move || ui.collapse(entry.get_untracked().id, untracked(expanded));
    view()
        .gap(px(2.))
        .child(
            view()
                .h(px(28.))
                .items_center()
                .flex_row()
                .rounded(px(6.))
                .hover(|s| s.bg(paint(HOVER)))
                .child(
                    view()
                        .pl(px(8.))
                        .pr(px(5.))
                        .h_full()
                        .justify_center()
                        .cursor_pointer()
                        .on_press(toggle)
                        .child(dynamic(move || {
                            icon(if expanded() { "Down" } else { "Right" }, MUTED, 12.)
                        })),
                )
                .child(
                    view()
                        .flex_1()
                        .h_full()
                        .min_w(px(0.))
                        .flex_row()
                        .items_center()
                        .cursor_pointer()
                        .on_press(move || {
                            if untracked(active) {
                                toggle()
                            } else {
                                ui.collapse(entry.get_untracked().id, false);
                                ui.filter(false);
                                ui.select(entry.get_untracked().id);
                            }
                        })
                        .child(
                            text(move || entry.get().label)
                                .flex_1()
                                .number_of_lines(1)
                                .text_size(move || {
                                    px(ui.settings.with(|s| {
                                        s.interface.sidebar_size.clamp(10, 20) as f32 - 1.
                                    }))
                                })
                                .text_color(paint(MUTED))
                                .font_weight(FontWeight::SEMIBOLD),
                        ),
                )
                .child(when(active, move || {
                    view()
                        .flex_row()
                        .child(action("Search", "Find a tab or pane", move || {
                            ui.open(Panel::Jump)
                        }))
                        .child(action("Edit", "Rename session", move || {
                            ui.open(Panel::Ask(Dialog::RenameSession))
                        }))
                })),
        )
        .child(when(expanded, move || {
            tabs::tabs(ui, tabs::List::Sidebar(entry))
        }))
}
