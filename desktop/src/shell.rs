use crate::{
    controls::*,
    panes,
    state::{Panel, Ui},
};
use mpx::rex::workspace::Dialog as WorkspaceDialog;
use mpx::rex::{
    hosts::Profile,
    workspace::{Command, Edit, Item},
};
use nsh_core::prelude::*;

pub fn shell(ui: Ui) -> impl IntoElement {
    view()
        .flex_1()
        .bg(paint(BASE))
        .text_color(paint(TEXT))
        .text_size(px(13.))
        .child(
            view()
                .flex_1()
                .flex_row()
                .min_h(px(0.))
                .child(when(move || ui.sidebar.get(), move || sidebar(ui)))
                .child(
                    view()
                        .flex_1()
                        .min_w(px(0.))
                        .child(tab_bar(ui))
                        .child(when(
                            move || !ui.error.get().is_empty(),
                            move || error_banner(ui),
                        ))
                        .child(
                            view()
                                .flex_1()
                                .min_h(px(0.))
                                .px(px(5.))
                                .pt(px(4.))
                                .pb(px(3.))
                                .child(panes::surface(ui)),
                        ),
                ),
        )
        .child(status(ui))
}

fn heading(label: &'static str) -> impl IntoElement {
    text(label)
        .text_size(px(11.))
        .text_color(paint(MUTED))
        .font_weight(FontWeight::SEMIBOLD)
}

fn sidebar(ui: Ui) -> impl IntoElement {
    let command = if cfg!(target_os = "macos") {
        "⌘ K"
    } else {
        "Ctrl ⇧ P"
    };
    view()
        .w(px(222.))
        .bg(paint(SIDEBAR))
        .border_r_1()
        .border_color(paint(LINE))
        .child(
            view()
                .h(px(48.))
                .flex_row()
                .items_center()
                .px(px(15.))
                .gap(px(9.))
                .child(
                    view()
                        .w(px(26.))
                        .h(px(26.))
                        .items_center()
                        .justify_center()
                        .rounded(px(7.))
                        .bg(paint(ACCENT))
                        .child(icon("Terminal", BASE, 21.)),
                )
                .child(
                    text("mpx")
                        .font_weight(FontWeight::BOLD)
                        .text_color(paint(TEXT))
                        .text_size(px(19.))
                        .flex_1(),
                )
                .child(action("Sidebar", "Hide sidebar", move || {
                    ui.toggle_sidebar()
                })),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(7.))
                .h(px(33.))
                .mx(px(11.))
                .px(px(9.))
                .rounded(px(7.))
                .border_1()
                .border_color(paint(LINE))
                .bg(paint(RAISED))
                .hover(|s| s.bg(paint(HOVER)))
                .cursor_pointer()
                .on_press(move || ui.open(Panel::Palette))
                .child(icon("Search", MUTED, 16.))
                .child(
                    text("Quick switch")
                        .flex_1()
                        .text_size(px(13.))
                        .text_color(paint(MUTED)),
                )
                .child(text(command).text_color(paint(MUTED)).text_size(px(11.))),
        )
        .child(
            scroll().flex_1().min_h(px(0.)).child(
                view()
                    .px(px(10.))
                    .py(px(14.))
                    .gap(px(3.))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .pl(px(7.))
                            .child(view().flex_1().child(heading("HOSTS")))
                            .child(action("Search", "Find sessions on all hosts", move || {
                                ui.open(Panel::Sessions)
                            }))
                            .child(action("Plus", "Add SSH host", move || {
                                ui.open(Panel::AddHost)
                            })),
                    )
                    .child(host_row(ui, "Local".into(), true))
                    .child(each(
                        move || {
                            ui.profiles
                                .with(|p| p.available().cloned().collect::<Vec<_>>())
                        },
                        |p: &Profile| p.label.clone(),
                        move |entry, _| host_row(ui, entry.get_untracked().label, false),
                    ))
                    .child(view().h(px(1.)).mx(px(6.)).my(px(12.)).bg(paint(LINE)))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .pl(px(7.))
                            .child(view().flex_1().child(heading("SESSIONS")))
                            .child(action("Refresh", "Refresh sessions", move || {
                                if ui.connected() {
                                    ui.try_send(|s| s.send(Command::Refresh))
                                } else {
                                    ui.connect(ui.host.get_untracked(), true)
                                }
                            }))
                            .child(when(
                                move || ui.connected(),
                                move || {
                                    action("Plus", "Create session", move || {
                                        ui.open(Panel::Ask(WorkspaceDialog::NewSession))
                                    })
                                },
                            )),
                    )
                    .child(each(
                        move || ui.board.with(|b| b.sessions.clone()),
                        |s: &Item| s.id.clone(),
                        move |entry, _| session_row(ui, entry),
                    ))
                    .child(when(
                        move || ui.board.with(|b| b.sessions.is_empty()),
                        move || {
                            view().px(px(8.)).py(px(8.)).child(
                                text("No sessions")
                                    .text_color(paint(MUTED))
                                    .text_size(px(13.)),
                            )
                        },
                    )),
            ),
        )
        .child(view().mx(px(11.)).h(px(1.)).bg(paint(LINE)))
        .child(sidebar_action(ui, "Font", "Terminal font", Panel::Font))
        .child(sidebar_action(
            ui,
            "Theme",
            "Themes & panes",
            Panel::Appearance,
        ))
        .child(sidebar_action(ui, "Phone", "Connect phone", Panel::Phone))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .h(px(35.))
                .m(px(11.))
                .rounded(px(7.))
                .bg(paint(ACTIVE))
                .cursor_pointer()
                .hover(|s| s.opacity(0.8))
                .on_press(move || {
                    if ui.connected() {
                        ui.open(Panel::Ask(WorkspaceDialog::NewSession))
                    } else {
                        ui.open(Panel::AddHost)
                    }
                })
                .child(icon("Plus", ACCENT, 16.))
                .child(
                    text(move || {
                        if ui.connected() {
                            "New session"
                        } else {
                            "Add host"
                        }
                    })
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(paint(ACCENT))
                    .text_size(px(13.)),
                ),
        )
}

fn sidebar_action(
    ui: Ui,
    symbol: &'static str,
    title: &'static str,
    panel: Panel,
) -> impl IntoElement {
    view()
        .mx(px(11.))
        .mt(px(4.))
        .h(px(32.))
        .px(px(8.))
        .gap(px(9.))
        .flex_row()
        .items_center()
        .rounded(px(6.))
        .hover(|s| s.bg(paint(HOVER)))
        .cursor_pointer()
        .on_press(move || ui.open(panel))
        .child(icon(symbol, MUTED, 16.))
        .child(text(title).text_size(px(13.)).text_color(paint(TEXT)))
}

fn host_row(ui: Ui, label: String, local: bool) -> impl IntoElement {
    let label = signal(label);
    let selected = move || ui.host.get() == label.get();
    let color = move || {
        if ui.pending.get() == label.get() {
            WARNING
        } else if selected() && ui.connected() {
            ACCENT
        } else {
            MUTED
        }
    };
    view()
        .flex_row()
        .items_center()
        .h(px(34.))
        .gap(px(4.))
        .rounded(px(6.))
        .bg(move || ink(if selected() { RAISED } else { SIDEBAR }))
        .hover(|s| s.bg(paint(HOVER)))
        .child(
            view()
                .pl(px(8.))
                .flex_row()
                .gap(px(9.))
                .items_center()
                .flex_1()
                .h_full()
                .cursor_pointer()
                .on_press(move || ui.connect(label.get_untracked(), false))
                .child(icon(if local { "Computer" } else { "Host" }, MUTED, 16.))
                .child(
                    text(move || label.get())
                        .text_size(px(13.))
                        .text_color(paint(TEXT))
                        .number_of_lines(1)
                        .flex_1(),
                )
                .child(
                    view()
                        .w(px(7.))
                        .h(px(7.))
                        .rounded(px(4.))
                        .mr(px(9.))
                        .bg(move || ink(color())),
                ),
        )
        .child(when(
            move || !local && ui.profiles.with(|p| p.is_saved(&label.get())),
            move || {
                action("Edit", "Edit SSH host", move || {
                    ui.edit(label.get_untracked())
                })
            },
        ))
}

fn session_row(ui: Ui, entry: ReadSignal<Item>) -> impl IntoElement {
    let active = move || {
        ui.board
            .with(|b| entry.with(|v| b.identity.session == v.id))
    };
    view()
        .flex_row()
        .h(px(35.))
        .rounded(px(6.))
        .items_center()
        .bg(move || ink(if active() { ACTIVE } else { SIDEBAR }))
        .hover(|s| s.bg(paint(HOVER)))
        .child(
            view()
                .flex_1()
                .flex_row()
                .gap(px(8.))
                .px(px(8.))
                .h_full()
                .items_center()
                .cursor_pointer()
                .on_press(move || ui.select(entry.get_untracked().id))
                .child(icon("Terminal", MUTED, 16.))
                .child(
                    text(move || entry.get().label)
                        .flex_1()
                        .text_size(px(13.))
                        .number_of_lines(1)
                        .text_color(move || ink(if active() { ACCENT } else { TEXT })),
                ),
        )
        .child(when(active, move || {
            action("Edit", "Rename session", move || {
                ui.open(Panel::Ask(WorkspaceDialog::RenameSession))
            })
        }))
}

fn tab_bar(ui: Ui) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .h(px(48.))
        .gap(px(3.))
        .px(px(8.))
        .bg(paint(SIDEBAR))
        .border_b_1()
        .border_color(paint(LINE))
        .child(when(
            move || !ui.sidebar.get(),
            move || action("Sidebar", "Show sidebar", move || ui.toggle_sidebar()),
        ))
        .child(
            scroll().horizontal().flex_1().min_w(px(0.)).child(
                view()
                    .flex_row()
                    .gap(px(4.))
                    .items_center()
                    .h(px(46.))
                    .child(each(
                        move || ui.board.with(|b| b.windows.clone()),
                        |w: &Item| w.id.clone(),
                        move |tab, index| {
                            let active = move || ui.board.with(|b| tab.with(|t| b.active == t.id));
                            view()
                                .h(px(33.))
                                .max_w(px(210.))
                                .items_center()
                                .flex_row()
                                .rounded(px(6.))
                                .bg(move || ink(if active() { HOVER } else { SIDEBAR }))
                                .hover(|s| s.bg(paint(RAISED)))
                                .child(
                                    view()
                                        .px(px(10.))
                                        .h_full()
                                        .gap(px(8.))
                                        .flex_row()
                                        .items_center()
                                        .cursor_pointer()
                                        .on_press(move || {
                                            ui.submit(Edit::FocusWindow(&tab.get_untracked().id))
                                        })
                                        .child(
                                            text(move || (index.get() + 1).to_string())
                                                .text_color(move || {
                                                    ink(if active() { ACCENT } else { MUTED })
                                                })
                                                .text_size(px(11.)),
                                        )
                                        .child(
                                            text(move || tab.get().label)
                                                .number_of_lines(1)
                                                .text_size(px(13.))
                                                .max_w(px(126.))
                                                .text_color(move || {
                                                    ink(if active() { TEXT } else { MUTED })
                                                }),
                                        ),
                                )
                                .child(when(active, move || {
                                    action("Close", "Close window", move || {
                                        ui.open(Panel::Ask(WorkspaceDialog::CloseWindow))
                                    })
                                }))
                        },
                    ))
                    .child(when(
                        move || ui.connected(),
                        move || {
                            action("Plus", "New window", move || {
                                ui.open(Panel::Ask(WorkspaceDialog::NewWindow))
                            })
                        },
                    )),
            ),
        )
        .child(when(
            move || ui.board.with(|b| !b.panes.is_empty()),
            move || {
                view()
                    .flex_row()
                    .gap(px(2.))
                    .child(action("SplitH", "Split right", move || ui.split(false)))
                    .child(action("SplitV", "Split below", move || ui.split(true)))
            },
        ))
        .child(action("More", "Commands", move || ui.open(Panel::Palette)))
}

fn error_banner(ui: Ui) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .gap(px(10.))
        .px(px(12.))
        .py(px(5.))
        .bg(paint(RAISED))
        .child(
            text(move || ui.error.get())
                .text_size(px(13.))
                .text_color(paint(DANGER))
                .flex_1(),
        )
        .child(when(
            move || !ui.connected() && !ui.host.get().is_empty(),
            move || {
                button("Reconnect", false, move || {
                    ui.connect(ui.host.get_untracked(), true)
                })
            },
        ))
        .child(action("Close", "Dismiss error", move || {
            ui.error.set(String::new())
        }))
}

fn status(ui: Ui) -> impl IntoElement {
    view()
        .h(px(27.))
        .bg(paint(SIDEBAR))
        .flex_row()
        .items_center()
        .px(px(13.))
        .gap(px(9.))
        .border_t_1()
        .border_color(paint(LINE))
        .child(view().w(px(7.)).h(px(7.)).rounded(px(4.)).bg(move || {
            ink(if ui.connected() {
                ACCENT
            } else if ui.host.get().is_empty() {
                MUTED
            } else {
                DANGER
            })
        }))
        .child(
            text(move || {
                if ui.host.get().is_empty() {
                    "No host".into()
                } else {
                    ui.host.get()
                }
            })
            .text_size(px(12.))
            .text_color(paint(TEXT)),
        )
        .child(
            text(move || {
                ui.board.with(|b| {
                    let mut location = b
                        .selected()
                        .map_or(String::new(), |s| format!("/  {}", s.label));
                    if !b.activity.is_empty() && ui.connected() {
                        location.push_str("     ·     ");
                        location.push_str(&b.activity);
                    }
                    location
                })
            })
            .flex_1()
            .number_of_lines(1)
            .text_size(px(12.))
            .text_color(paint(MUTED)),
        )
        .child(
            text(move || {
                if !ui.pending.get().is_empty() {
                    return format!("Connecting to {}…", ui.pending.get());
                }
                if ui.host.get().is_empty() {
                    return String::new();
                }
                if !ui.connected() {
                    return "Disconnected".into();
                }
                ui.board.with(|b| {
                    let owner = if b
                        .focused()
                        .and_then(|p| p.owner.as_ref())
                        .is_some_and(|id| *id != b.client)
                    {
                        "Size shared  ·  "
                    } else {
                        ""
                    };
                    let (cols, rows) = ui.dimensions.get();
                    if b.panes.is_empty() {
                        String::new()
                    } else {
                        format!("{owner}{}  ×  {rows}", cols)
                    }
                })
            })
            .text_size(px(12.))
            .text_color(paint(MUTED)),
        )
        .child(when(
            move || !ui.pending.get().is_empty(),
            move || action("Close", "Cancel connection", move || ui.cancel_connection()),
        ))
}
