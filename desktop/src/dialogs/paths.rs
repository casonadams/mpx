//! An explicit local picker or a path on the displayed host. Never run
//! cd, expand a path on the wrong machine or submit a shell command.
use super::*;
use mpx::rex::workspace::window;
use nsh_core::file_dialog::OpenDialog;

#[derive(Default)]
pub(crate) struct RecentPaths(Vec<(String, String, String)>);

impl RecentPaths {
    fn for_host(&self, ui: Ui) -> Vec<String> {
        let host = ui.host.get_untracked();
        ui.board.with_untracked(|b| {
            self.0
                .iter()
                .filter(|(label, id, _)| *label == host && *id == b.identity.host)
                .take(6)
                .map(|(_, _, path)| path.clone())
                .collect()
        })
    }

    fn remember(&mut self, ui: Ui, path: &str) {
        let id = ui.board.with_untracked(|b| b.identity.host.clone());
        if id.is_empty() {
            return;
        }
        let entry = (ui.host.get_untracked(), id, path.to_owned());
        self.0.retain(|other| *other != entry);
        self.0.insert(0, entry);
        self.0.truncate(64);
    }
}

fn recent(ui: Ui, browser: super::browser::Browser, directory: bool) -> impl IntoElement {
    dynamic(move || {
        if directory
            || !ui.settings.with(|s| s.terminal.recent_paths)
            || browser.active()
            || !ui.draft.with(String::is_empty)
        {
            return view().absolute().into_element();
        }
        let paths = ui.recent_paths.with(|r| r.for_host(ui));
        if paths.is_empty() {
            return view().absolute().into_element();
        }
        let mut list = view().gap(px(3.)).child(
            text("Recent paths")
                .text_size(px(12.))
                .text_color(paint(MUTED)),
        );
        for path in paths {
            let name = path.clone();
            list = list.child(
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .p(px(6.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .hover(|s| s.bg(paint(HOVER)))
                    .on_press(move || ui.draft.set(path.clone()))
                    .child(icon("File", MUTED, 15.))
                    .child(
                        text(name)
                            .text_size(px(13.))
                            .text_color(paint(TEXT))
                            .number_of_lines(1)
                            .flex_1(),
                    ),
            );
        }
        scroll()
            .min_h(px(0.))
            .flex_shrink(1.)
            .max_h(px(134.))
            .child(list)
            .into_element()
    })
}

fn choose(draft: Signal<String>, error: Signal<String>, directory: bool) {
    let picker = if directory {
        OpenDialog::folders()
    } else {
        OpenDialog::files_and_folders()
    };
    let paths = pick_paths(picker.button_label("Choose"));
    spawn(async move {
        match paths.await {
            Ok(Some(paths)) => {
                if let Some(path) = paths.first() {
                    if let Some(name) = path.to_str().filter(|s| displayable_path(s)) {
                        draft.set(name.into());
                        error.set(String::new());
                    } else {
                        error.set(
                            "Choose a path without control characters or invalid text.".into(),
                        );
                    }
                }
            }
            Ok(None) => (),
            Err(e) => error.set(e),
        }
    });
}

fn insert(ui: Ui, path: &str) -> Result<(), String> {
    let word = if path
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"/._+-".contains(&b))
    {
        path.to_string()
    } else {
        format!("'{}'", path.replace('\'', "'\\''"))
    };
    let paste = ui
        .focused_terminal
        .with(|t| t.as_ref()?.paste(ui, &word))
        .ok_or("The terminal is no longer available.")?;
    let block = ui.block().ok_or("The pane is closed.")?;
    ui.sender
        .get_untracked()
        .ok_or("The connection ended.")?
        .input(&ui.session(), &block, &paste)
        .map_err(|e| e.message)?;
    if ui.settings.with_untracked(|s| s.terminal.recent_paths) {
        ui.recent_paths.with(|r| r.remember(ui, path));
    }
    Ok(())
}

fn submit(ui: Ui, directory: bool) -> Result<(), String> {
    let path = ui.draft.get_untracked();
    if !displayable_path(&path) {
        return Err("Enter a path without control characters.".into());
    }
    if !directory {
        return insert(ui, &path);
    }
    let path_ref = std::path::Path::new(&path);
    if !path_ref.is_absolute() && !path.starts_with('/') {
        return Err("Use an absolute directory path on this host.".into());
    }
    let label = path_ref.file_name().and_then(|s| s.to_str()).unwrap_or("/");
    let mut edit = window(&label.chars().take(96).collect::<String>());
    edit["layout"]["block"]["options"]["cwd"] = path.into();
    ui.try_send(|tx| tx.call(&ui.session(), "session.new_window", edit));
    Ok(())
}

pub(super) fn dialog(ui: Ui, directory: bool) -> impl IntoElement {
    let error = signal(String::new());
    let browser = super::browser::Browser::new(ui, !directory, error);
    let target = stored((ui.generation.get_untracked(), ui.session(), ui.block()));
    let commit = move || {
        if !target.with(|t| *t == (ui.generation.get_untracked(), ui.session(), ui.block())) {
            ui.dismiss();
            return;
        }
        match submit(ui, directory) {
            Ok(()) => ui.dismiss(),
            Err(message) => error.set(message),
        }
    };
    let title = if directory {
        "Go to Directory"
    } else {
        "Insert Path"
    };
    let hint = if directory {
        "Absolute directory path"
    } else {
        "File or folder path"
    };
    let note = if directory {
        "Open a new tab in this directory."
    } else {
        "Paste a shell-quoted path without pressing Return."
    };
    let local = ui.board.with_untracked(|b| b.local_listener.is_some());
    view()
        .p(px(20.))
        .gap(px(13.))
        .child(
            text(title)
                .text_size(px(17.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(paint(TEXT)),
        )
        .child(
            text(move || {
                ui.board.with(|b| {
                    let pane = b.focused().map_or("", |p| p.item.label.as_str());
                    format!("{}  /  {pane}", ui.host.get())
                })
            })
            .text_size(px(13.))
            .text_color(paint(ACCENT))
            .number_of_lines(1),
        )
        .child(text(note).text_color(paint(MUTED)).text_size(px(13.)))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .child(view().flex_1().min_w(px(0.)).child(field(
                    hint,
                    ui.draft,
                    true,
                    move || {
                        if !browser.consume_return() {
                            commit()
                        }
                    },
                )))
                .child(
                    button("Browse", false, move || browser.browse())
                        .disabled(move || browser.loading.get()),
                ),
        )
        .child(recent(ui, browser, directory))
        .child(browser.view())
        .child(when(
            move || !error.get().is_empty(),
            move || {
                text(move || error.get())
                    .text_color(paint(DANGER))
                    .text_size(px(12.))
            },
        ))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(8.))
                .child(when(
                    move || local,
                    move || {
                        button("Choose…", false, move || {
                            choose(ui.draft, error, directory)
                        })
                    },
                ))
                .child(view().flex_1())
                .child(button("Cancel", false, move || ui.dismiss()))
                .child(
                    button(if directory { "Open tab" } else { "Insert" }, true, commit)
                        .disabled(move || browser.loading.get()),
                ),
        )
}
