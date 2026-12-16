use crate::{
    controls::*,
    palette,
    state::{Panel, Ui},
};
use mpx::rex::{
    Error,
    hosts::{Profile, Profiles},
    workspace::Dialog,
};
use nsh_base::input;
use nsh_core::prelude::*;

pub fn dialogs(ui: Ui) -> impl IntoElement {
    dynamic(move || {
        let which = ui.panel.get();
        if which == Panel::None {
            palette::configured(ui);
            return view().absolute().into_element();
        }
        on_key_with(
            "escape",
            KeyOptions {
                when: nsh_core::keymap::When::Always,
                ..Default::default()
            },
            move |_| ui.dismiss(),
        );
        let palette = matches!(
            which,
            Panel::Palette | Panel::Find | Panel::Links | Panel::Sessions
        );
        let content = if palette {
            palette::palette(ui).into_element()
        } else if which == Panel::Question {
            crate::question::dialog(ui).into_element()
        } else if which == Panel::Link {
            link(ui).into_element()
        } else if which == Panel::Font {
            crate::font::dialog(ui).into_element()
        } else if which == Panel::Appearance {
            crate::theme::dialog(ui).into_element()
        } else if which == Panel::Phone {
            crate::phone::dialog(ui).into_element()
        } else {
            form(ui, which).into_element()
        };
        view()
            .absolute()
            .inset_0()
            .justify_center()
            .items_center()
            .child(
                view()
                    .absolute()
                    .inset_0()
                    .bg(rgba(0x00000087))
                    .on_press(move || ui.dismiss()),
            )
            .child(
                view()
                    .bg(paint(RAISED))
                    .rounded(px(13.))
                    .border_1()
                    .border_color(paint(LINE))
                    .w(px(if palette { 520. } else { 426. }))
                    .max_w(relative(0.92))
                    .overflow_hidden()
                    .child(content),
            )
            .into_element()
    })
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
    let saving = pick_save_path(dialog);
    spawn(async move {
        let choice = saving.await;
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

fn form(ui: Ui, panel: Panel) -> impl IntoElement {
    use Panel::*;
    let (label, hint, submit) = match panel {
        AddHost => ("Add SSH host", "Host label", "Add host"),
        EditHost => ("Edit SSH host", "Host label", "Save changes"),
        Ask(d) => {
            let (hint, action) = match d {
                Dialog::NewSession => ("Session name", "Create session"),
                Dialog::NewWindow => ("Window name", "Create window"),
                Dialog::RenameSession => ("Session name", "Rename"),
                Dialog::RenameWindow => ("Window name", "Rename"),
                Dialog::RenamePane => ("Pane name", "Rename"),
                _ => ("", d.title()),
            };
            (d.title(), hint, action)
        }
        ForgetHost => ("Forget SSH host?", "", "Forget host"),
        _ => unreachable!(),
    };
    let failure = signal(String::new());
    let host = matches!(panel, AddHost | EditHost);
    let destructive = hint.is_empty();
    let label = if matches!(panel, Ask(d) if d.confirm()) {
        format!("{label}?")
    } else {
        label.to_owned()
    };
    let save = move || {
        if ui.panel.get_untracked() != panel {
            return;
        }
        match commit(ui, panel) {
            Err(message) => failure.set(message),
            Ok(()) => ui.panel.set(None),
        }
    };
    let target = ui.draft.get_untracked();
    view().p(px(21.)).gap(px(13.))
        .child(view().flex_row().items_center().justify_between()
            .child(text(label).font_weight(FontWeight::SEMIBOLD).text_color(paint(TEXT)).text_size(px(18.)))
            .child(action("Close","Cancel",move ||ui.panel.set(None))))
        .child(when(move ||destructive,move ||{
            let detail=if panel==ForgetHost{
                format!("Remove “{target}” from this device? Its sessions will keep running.")
            }else{format!("Close “{target}” on {}? Reopen it within a minute while connected to keep its processes.",ui.host.get_untracked())};
            text(detail).text_color(paint(TEXT)).text_size(px(14.))
        }))
        .child(when(move ||!destructive,move ||field(hint,ui.draft,true,save)))
        .child(when(move ||host,move ||
            view().gap(px(10.))
                .child(field("user@host or SSH alias",ui.address,false,save))
                .child(text("Uses your existing SSH keys and known hosts. Separate alternate endpoints with commas.")
                    .text_size(px(12.)).text_color(paint(MUTED)))))
        .child(when(move ||!failure.get().is_empty(),move ||
            text(move ||failure.get()).text_size(px(13.)).text_color(paint(DANGER))))
        .child(view().mt(px(5.)).flex_row().items_center().gap(px(9.))
            .child(when(move ||panel==EditHost,move ||button("Forget",false,move ||{
                ui.draft.set(ui.editing.get_untracked());
                ui.panel.set(ForgetHost)
            })))
            .child(view().flex_1())
            .child(button("Cancel",false,move ||ui.panel.set(None)))
            .child(if destructive {
                view().h(px(34.)).px(px(14.)).rounded(px(7.)).justify_center()
                    .bg(paint(DANGER)).label(format!("Confirm {}",submit.to_lowercase())).hover(|s|s.opacity(0.9)).cursor_pointer().on_press(save)
                    .child(text(submit).font_weight(FontWeight::SEMIBOLD).text_color(paint(BASE)).text_size(px(13.))).into_element()
            }else{button(submit,true,save).into_element()}))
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

fn commit(ui: Ui, panel: Panel) -> Result<(), String> {
    use Panel::*;
    let value = ui.draft.get_untracked().trim().to_string();
    if matches!(panel, EditHost | AddHost | ForgetHost) {
        return save_host(ui, panel, &value).map_err(|e| e.to_string());
    }
    let command = ui.form.with(|form| {
        let form = form.as_ref().ok_or("The dialog has expired.")?;
        ui.board
            .with_untracked(|b| form.submit(b, &value))
            .map_err(|e| e.message)
    })?;
    let tx = ui
        .sender
        .get_untracked()
        .ok_or_else(|| "Reconnect first.".to_string())?;
    tx.send(command).map_err(|e| e.to_string())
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
