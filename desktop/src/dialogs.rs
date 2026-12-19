use crate::{
    controls::*,
    palette,
    state::{Panel, Ui},
};
use mpx::rex::{
    Error,
    hosts::{Profile, Profiles},
    workspace::{Dialog, LayoutAction, UndoTime},
};
use nsh_base::input;
use nsh_core::prelude::*;
mod browser;
mod paths;
pub(crate) use paths::RecentPaths;
mod upload;

pub fn dialogs(ui: Ui) -> impl IntoElement {
    // A process report or a divider drag must not tear down active key
    // registrations while a keystroke is on its way from the platform.
    let keyboard = computed(move || {
        let prefix = ui.shortcut.get();
        ui.board.with(|board| {
            let keys = if ui.connected() {
                board.shortcuts.keys(&prefix)
            } else {
                Default::default()
            };
            (keys, board.panes.len() > 1)
        })
    });
    dynamic(move || {
        let which = ui.panel.get();
        if matches!(which, Panel::CopyMode | Panel::Find) {
            return view().absolute().into_element();
        }
        if which == Panel::None {
            let (keys, many) = keyboard.get();
            palette::configured(ui, keys, many);
            return view().absolute().into_element();
        }
        on_key_with(
            "escape",
            KeyOptions {
                when: nsh_core::keymap::When::Always,
                ..Default::default()
            },
            move |_| {
                if ui.recording.get_untracked().is_some() {
                    ui.recording.set(None)
                } else {
                    ui.dismiss()
                }
            },
        );
        let palette = matches!(
            which,
            Panel::Palette
                | Panel::ThemePicker
                | Panel::Jump
                | Panel::Switch
                | Panel::OnHost
                | Panel::Links
                | Panel::QuickLook
                | Panel::Organize(LayoutAction::MoveTab | LayoutAction::MovePane)
                | Panel::Sessions
        );
        let mut wrapper = view().absolute().inset_0();
        let content = if palette {
            let available = signal(0.);
            if which == Panel::ThemePicker {
                // Also available when there is no connected terminal.
                wrapper =
                    wrapper.on_layout(move |b: &Bounds<Points>| available.set(b.size.height.0));
            }
            palette::palette(ui, available.read_only()).into_element()
        } else if which == Panel::Question {
            crate::question::dialog(ui).into_element()
        } else if which == Panel::Preview {
            crate::review::preview::dialog(ui).into_element()
        } else if which == Panel::Link {
            link(ui).into_element()
        } else if which == Panel::Font {
            crate::font::dialog(ui).into_element()
        } else if let Panel::Settings(page) = which {
            crate::theme::dialog(ui, page).into_element()
        } else if which == Panel::Phone {
            crate::phone::dialog(ui).into_element()
        } else if which == Panel::Activity {
            crate::shell::activity::list(ui).into_element()
        } else if which == Panel::Upload {
            upload::dialog(ui).into_element()
        } else if matches!(which, Panel::Directory | Panel::Insert) {
            paths::dialog(ui, which == Panel::Directory).into_element()
        } else if which == Panel::Diagnostics {
            diagnostics(ui).into_element()
        } else {
            form(ui, which).into_element()
        };
        let picker = matches!(which, Panel::Switch | Panel::Sessions);
        let activity = which == Panel::Activity;
        if activity {
            wrapper = wrapper
                .items_end()
                .pt(px(crate::shell::TOOLBAR_HEIGHT))
                .pr(move || {
                    px(if ui.surface_size.get().0 < 460. {
                        8.
                    } else {
                        nsh_core::element::desktop::title_bar().right.0 + 58.
                    })
                });
        } else if picker {
            // The session selector follows the toolbar, including on the
            // right. Keep a narrow window usable when tabs run across the top.
            use crate::theme::Layout;
            wrapper = wrapper
                .pt(px(crate::shell::TOOLBAR_HEIGHT))
                .pb(px(8.))
                .pr(px(8.));
            wrapper = match untracked(|| ui.side()) {
                Layout::Right => wrapper.items_end(),
                side => wrapper.items_start().pl(move || {
                    let width = ui.surface_size.get().0;
                    px(if side == Layout::Top && width >= 460. {
                        nsh_core::element::desktop::title_bar().left.0 + 38.
                    } else {
                        8.
                    })
                }),
            };
        } else {
            wrapper = wrapper.justify_center().items_center();
        }
        wrapper
            .child(
                view()
                    .absolute()
                    .inset_0()
                    .bg(rgba(if picker || activity {
                        0x00000001
                    } else {
                        0x00000065
                    }))
                    .on_press(move || ui.dismiss()),
            )
            .child(
                view()
                    .bg(paint(RAISED))
                    .rounded(px(13.))
                    .shadow_lg()
                    .border_1()
                    .border_color(paint(LINE))
                    .w(px(if matches!(which, Panel::Settings(_)) {
                        704.
                    } else if picker {
                        306.
                    } else if palette {
                        520.
                    } else {
                        426.
                    }))
                    .max_h(relative(if picker { 1. } else { 0.92 }))
                    .max_w(relative(if picker { 1. } else { 0.92 }))
                    .overflow_hidden()
                    .child(content),
            )
            .into_element()
    })
}

fn diagnostics(ui: Ui) -> impl IntoElement {
    // A deliberately small report that can be shared without session
    // labels, endpoints, terminal text, account names or private paths.
    let report = ui.board.with_untracked(|b| {
        let state = if !ui.connected() {
            "Disconnected"
        } else if b.local_listener.is_some() {
            "Connected locally"
        } else {
            "Connected"
        };
        let (cols, rows) = ui.dimensions.get_untracked();
        format!(
            "mpx GUI {}\n{}  ·  {}\n{state}\n{} sessions  ·  {} tabs  ·  {} visible panes\nFocused terminal  {cols} × {rows}",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH,
            b.sessions.len(),
            b.windows.len(),
            b.panes.len()
        )
    });
    let copied = signal(false);
    view()
        .p(px(21.))
        .gap(px(15.))
        .child(
            text("Diagnostics")
                .text_size(px(17.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(paint(TEXT)),
        )
        .child(
            text(report.clone())
                .text_color(paint(TEXT))
                .text_size(px(13.)),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(8.))
                .child(when(
                    move || copied.get(),
                    || text("Copied").text_color(paint(ACCENT)).text_size(px(12.)),
                ))
                .child(view().flex_1())
                .child(button("Copy report", false, move || {
                    ui.copy(report.clone());
                    copied.set(true);
                }))
                .child(button("Done", true, move || ui.dismiss())),
        )
}

// The action must be a deliberate button press. In particular, Enter
// typed for a terminal program can never approve an incoming request.
fn link(ui: Ui) -> impl IntoElement {
    let origin = ui.host.get_untracked();
    let (destination, file) = ui.link.with(|v| {
        v.as_ref()
            .map(|r| {
                (
                    r.link.destination().to_owned(),
                    r.link.file_source().is_some(),
                )
            })
            .unwrap_or_default()
    });
    let accept = move || {
        if ui.panel.get_untracked() != Panel::Link {
            return;
        }
        let request = ui.link.replace(None);
        ui.dismiss();
        if let Some(r) = request.filter(|r| r.active()) {
            // The host reports the outcome after this dialog has gone.
            // Own the reply in the application, across modal teardown.
            ui.root.run(move || {
                if r.link.file_source().is_some() {
                    save(ui, r);
                    return;
                }
                let opening = open_url(r.link.url().to_owned());
                spawn(async move {
                    let ok = opening.await;
                    r.respond(ok);
                    if !ok {
                        ui.error.set("Could not open the link".into());
                    }
                });
            });
        }
    };
    let destination = destination
        .as_bytes()
        .chunks(34)
        .map(String::from_utf8_lossy)
        .collect::<Vec<_>>()
        .join("\n");
    view()
        .p(px(21.))
        .gap(px(13.))
        .child(
            text(if file {
                "Save a copy of this file?"
            } else {
                "Open external link?"
            })
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(paint(TEXT))
            .text_size(px(18.)),
        )
        .child(
            text(if file {
                format!("Download from {origin} into a new file on this device. Up to 64 MiB.")
            } else {
                format!("This link from {origin} will open on this device.")
            })
            .text_color(paint(MUTED))
            .text_size(px(14.)),
        )
        .child(
            text(destination)
                .text_color(paint(ACCENT))
                .text_size(px(15.))
                .font_weight(FontWeight::SEMIBOLD),
        )
        .child(
            view()
                .flex_row()
                .gap(px(10.))
                .child(view().flex_1())
                .child(button("Decline", false, move || ui.dismiss()))
                .child(button(
                    if file { "Save a copy…" } else { "Open link" },
                    true,
                    accept,
                )),
        )
}

fn save(ui: Ui, request: mpx::rex::workspace::OpenLink) {
    let generation = ui.generation.get_untracked();
    // The host controls the source. Only this device controls the
    // destination, including the suggested name and extension.
    let dialog = nsh_core::file_dialog::SaveDialog::new()
        .file_name("Download")
        .title("Save a new copy");
    ui.native_save.set(true);
    let saving = pick_save_path(dialog);
    spawn(async move {
        let choice = saving.await;
        ui.native_save.set(false);
        if ui.generation.get_untracked() != generation {
            return;
        }
        let error = match choice {
            Ok(None) => return,
            Ok(Some(path)) => match request.save(path).await {
                Ok(()) => return,
                Err(e) => format!("Could not save file · {}", e.message),
            },
            Err(_) => "Could not open the Save dialog".into(),
        };
        if ui.generation.get_untracked() == generation {
            ui.error.set(
                error
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(240)
                    .collect(),
            );
        }
    });
}

fn reopen_limit(time: UndoTime, group: bool) -> &'static str {
    use UndoTime::*;
    match (time, group) {
        (Off, _) => "Undo Close is off. Closing is permanent.",
        (Fifteen, _) => "Reopen within 15 seconds while connected.",
        (Thirty, _) => "Reopen within 30 seconds while connected.",
        (Minute, true) => "Reopen each separately within a minute.",
        (Minute, false) => "Reopen it within a minute while connected to keep its processes.",
    }
}

fn form(ui: Ui, panel: Panel) -> impl IntoElement {
    use Panel::*;
    let (label, hint, submit) = match panel {
        AddHost => ("Add SSH host", "Host label", "Add host"),
        EditHost => ("Edit SSH host", "Host label", "Save changes"),
        Organize(LayoutAction::CloseOtherPanes) => ("Close other panes?", "", "Close other panes"),
        Organize(LayoutAction::CloseOtherTabs) => ("Close other tabs?", "", "Close other tabs"),
        Organize(LayoutAction::MoveTabToWindow) => ("Move tab to new window?", "", "Move tab"),
        Ask(d) => {
            let (hint, action) = match d {
                Dialog::NewSession => ("Session name", "Create session"),
                Dialog::NewWindow => ("Tab name", "Create tab"),
                Dialog::RenameSession => ("Session name", "Rename"),
                Dialog::RenameWindow => ("Tab name", "Rename"),
                Dialog::RenamePane => ("Pane name", "Rename"),
                _ => ("", d.title()),
            };
            let title = match d {
                Dialog::NewWindow => "New tab",
                Dialog::RenameWindow => "Rename tab",
                Dialog::CloseWindow => "Close tab",
                _ => d.title(),
            };
            (
                title,
                hint,
                if d == Dialog::CloseWindow {
                    title
                } else {
                    action
                },
            )
        }
        ForgetHost => ("Forget SSH host?", "", "Forget host"),
        _ => unreachable!(),
    };
    let failure = signal(String::new());
    let host = matches!(panel, AddHost | EditHost);
    let confirmation = hint.is_empty();
    let destructive = confirmation && panel != Organize(LayoutAction::MoveTabToWindow);
    let interface = ui.settings.with_untracked(|s| s.interface);
    let undo = interface.undo_time;
    let last = ui.board.with_untracked(|b| {
        (interface.close_session
            && b.windows.len() == 1
            && !b.active.is_empty()
            && (panel == Ask(Dialog::CloseWindow)
                || panel == Ask(Dialog::ClosePane) && !b.has_siblings()))
        .then(|| stored((b.active.clone(), b.revision)))
    });
    let label = if matches!(panel, Ask(d) if d.confirm()) {
        format!("{label}?")
    } else {
        label.to_owned()
    };
    let save = move || {
        if ui.panel.get_untracked() != panel {
            return;
        }
        match commit(ui, panel, undo, last) {
            Err(message) => failure.set(message),
            Ok(()) => ui.dismiss(),
        }
    };
    let target = ui.draft.get_untracked();
    view()
        .p(px(21.))
        .gap(px(13.))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(text(label).font_weight(FontWeight::SEMIBOLD).text_color(paint(TEXT)).text_size(px(18.)))
                .child(action("Close", "Cancel", move || ui.dismiss())),
        )
        .child(when(
            move || confirmation,
            move || {
                let detail = if panel == ForgetHost {
                    format!("Remove “{target}” from this device? Its sessions will keep running.")
                } else if let Organize(action) = panel {
                    ui.layout_selection.with(|selection| {
                        let Some(s) = selection else { return "Selection expired.".to_string() };
                        if action == LayoutAction::MoveTabToWindow {
                            return format!("Move “{}” into its own session on {} so each window can select tabs independently. Its programs will keep running.", s.source().label, ui.host.get_untracked());
                        }
                        let kind = if action == LayoutAction::CloseOtherPanes { "panes in this tab" } else { "tabs in this session" };
                        format!("Keep “{}” and close the other {} on {} ({} to close, including hidden terminals). {}", s.source().label, kind, ui.host.get_untracked(), s.targets().len(), reopen_limit(undo, true))
                    })
                } else if last.is_some() {
                    format!("Closing “{target}” also closes its session on {}. {}", ui.host.get_untracked(), reopen_limit(undo, false))
                } else {
                    format!("Close “{target}” on {}? {}", ui.host.get_untracked(), reopen_limit(undo, false))
                };
                text(detail).text_color(paint(TEXT)).text_size(px(14.))
            },
        ))
        .child(when(
            move || panel == Ask(Dialog::NewSession),
            move || text(format!("Create on {}", ui.host.get_untracked())).text_size(px(13.)).text_color(paint(MUTED)),
        ))
        .child(when(move || !confirmation, move || field(hint, ui.draft, true, save)))
        .child(when(
            move || host,
            move || {
                view().gap(px(10.)).child(field("user@host or SSH alias", ui.address, false, save)).child(
                    text("Uses your existing SSH keys and known hosts. Separate alternate endpoints with commas.")
                        .text_size(px(12.))
                        .text_color(paint(MUTED)),
                )
            },
        ))
        .child(when(
            move || !failure.get().is_empty(),
            move || text(move || failure.get()).text_size(px(13.)).text_color(paint(DANGER)),
        ))
        .child(
            view()
                .mt(px(5.))
                .flex_row()
                .items_center()
                .gap(px(9.))
                .child(when(
                    move || panel == EditHost,
                    move || {
                        button("Forget", false, move || {
                            ui.draft.set(ui.editing.get_untracked());
                            ui.panel.set(ForgetHost)
                        })
                    },
                ))
                .child(view().flex_1())
                .child(button("Cancel", false, move || ui.dismiss()))
                .child(if destructive {
                    view()
                        .h(px(34.))
                        .px(px(14.))
                        .rounded(px(7.))
                        .justify_center()
                        .bg(paint(DANGER))
                        .label(format!("Confirm {}", submit.to_lowercase()))
                        .hover(|s| s.opacity(0.9))
                        .cursor_pointer()
                        .on_press(save)
                        .child(text(submit).font_weight(FontWeight::SEMIBOLD).text_color(paint(BASE)).text_size(px(13.)))
                        .into_element()
                } else {
                    button(submit, true, save).into_element()
                }),
        )
}

pub fn field(
    hint: impl Into<String>,
    draft: Signal<String>,
    focus: bool,
    submit: impl Fn() + 'static,
) -> impl IntoElement {
    input()
        .auto_focus(focus)
        .value(move || draft.get())
        .placeholder(hint.into())
        .placeholder_color(paint(MUTED))
        .text_color(paint(TEXT))
        .bg(paint(BASE))
        .border_1()
        .border_color(paint(LINE))
        .rounded(px(7.))
        .h(px(40.))
        .px(px(11.))
        .text_size(px(14.))
        .on_change(move |s: &str| draft.set(s.to_owned()))
        .on_submit(move |_: &str| submit())
}

fn commit(
    ui: Ui,
    panel: Panel,
    undo: UndoTime,
    last: Option<Stored<(String, u64)>>,
) -> Result<(), String> {
    use Panel::*;
    let value = ui.draft.get_untracked().trim().to_string();
    if matches!(panel, EditHost | AddHost | ForgetHost) {
        return save_host(ui, panel, &value).map_err(|e| e.to_string());
    }
    let command = if matches!(panel, Organize(_)) {
        layout_command(ui, "")?
    } else {
        ui.form.with(|form| {
            let form = form.as_ref().ok_or("The dialog has expired.")?;
            ui.board
                .with_untracked(|b| form.submit(b, &value))
                .map_err(|e| e.message)
        })?
    };
    if panel == Organize(LayoutAction::MoveTabToWindow) {
        let mpx::rex::workspace::Command::Layout { selection, .. } = command else {
            return Err("The selected tab changed.".into());
        };
        return ui
            .app
            .ok_or("Open the desktop app to use a new window.")?
            .open_workspace(Some(crate::tray::TearOff {
                host: ui.host.get_untracked(),
                pin: ui.board.with_untracked(|b| b.identity.clone()),
                selection,
            }));
    }
    let tx = ui
        .sender
        .get_untracked()
        .ok_or_else(|| "Reconnect first.".to_string())?;
    let last = last.map(|review| review.get());
    let reviewed = last
        .as_ref()
        .map(|(tab, revision)| (tab.as_str(), *revision));
    tx.send(ui.prepare_terminal(command.closing(undo, reviewed)))
        .map_err(|e| e.to_string())
}

pub(crate) fn layout_command(
    ui: Ui,
    destination: &str,
) -> Result<mpx::rex::workspace::Command, String> {
    ui.layout_selection.with(|selection| {
        let selection = selection.as_ref().ok_or("The selection expired.")?;
        ui.board
            .with_untracked(|b| selection.submit(b, destination))
            .map_err(|e| e.message)
    })
}

fn save_host(ui: Ui, panel: Panel, label: &str) -> Result<(), Error> {
    let previous = ui.editing.get_untracked();
    let path = ui.options.with(|opts| opts.profile_path.clone());
    let mut profiles = Profiles::change(&path, |p| {
        if panel == Panel::ForgetHost {
            return p.remove(&previous);
        }
        let old = (panel == Panel::EditHost).then_some(previous.as_str());
        p.save(
            old,
            Profile::from_fields(label, &ui.address.get_untracked())?,
        )
    })?;
    profiles.account = ui.profiles.with_untracked(|p| p.account.clone());
    ui.profiles.set(profiles);
    if panel != Panel::AddHost {
        ui.forget_connection(&previous)
    }
    Ok(())
}
