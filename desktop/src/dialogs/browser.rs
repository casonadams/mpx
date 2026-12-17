//! A host path is never interpreted on the viewer. Directory reads use
//! the same ordered control connection and target as the path dialog.
use super::*;
use mpx::rex::workspace::Command;
use serde_json::Value;

#[derive(Clone, PartialEq)]
struct Entry {
    name: String,
    file: bool,
}

#[derive(Clone, PartialEq)]
struct Folder {
    path: String,
    entries: Vec<Entry>,
    more: bool,
}

impl Folder {
    fn parse(data: Value, files: bool) -> Result<Self, &'static str> {
        match data["status"].as_str() {
            Some("ok") => (),
            Some("missing") => return Err("Folder not found on this host."),
            Some("denied") => return Err("Permission denied on this host."),
            Some("not_dir") => return Err("Choose a folder to browse."),
            _ => return Err("The host could not list this folder."),
        }
        let path = data["path"]
            .as_str()
            .filter(|s| displayable_path(s) && s.starts_with('/'))
            .ok_or("The host did not return an absolute path.")?;
        let rows = data["entries"]
            .as_array()
            .ok_or("Invalid folder listing.")?;
        let mut entries = rows
            .iter()
            .take(250)
            .filter_map(|item| {
                let name = item["name"].as_str()?;
                let file = item["file"].as_bool().unwrap_or(false);
                (displayable_path(name)
                    && !matches!(name, "." | "..")
                    && !name.contains('/')
                    && (files || !file)
                    && path.len() + name.len() < 4096)
                    .then(|| Entry {
                        name: name.into(),
                        file,
                    })
            })
            .collect::<Vec<_>>();
        entries.sort_by_cached_key(|e| (e.file, e.name.to_lowercase()));
        Ok(Self {
            path: path.into(),
            entries,
            more: data["truncated"] == true || rows.len() > 250,
        })
    }
}

#[derive(Clone, Copy)]
pub(super) struct Browser {
    ui: Ui,
    root: Owner,
    files: bool,
    error: Signal<String>,
    pub(super) loading: Signal<bool>,
    folder: Signal<Option<Folder>>,
    cursor: Signal<Option<usize>>,
}

impl Browser {
    pub(super) fn new(ui: Ui, files: bool, error: Signal<String>) -> Self {
        Self {
            ui,
            root: Owner::current(),
            files,
            error,
            loading: signal(false),
            folder: signal(None),
            cursor: signal(None),
        }
    }

    pub(super) fn browse(self) {
        self.load(self.ui.draft.get_untracked());
    }

    pub(super) fn active(self) -> bool {
        self.loading.get() || self.folder.with(Option::is_some)
    }

    fn load(self, path: String) {
        if self.loading.get_untracked() {
            return;
        }
        if !path.is_empty() && !displayable_path(&path) {
            self.error.set("Enter a valid path on this host.".into());
            return;
        }
        let ui = self.ui;
        let Some(block) = ui.block() else { return };
        let (reply, rx) = tokio::sync::oneshot::channel();
        ui.try_send(|tx| {
            tx.send(Command::ListDirectory {
                session: ui.session(),
                block,
                path,
                files: self.files,
                reply,
            })
        });
        let draft = ui.draft.get_untracked();
        self.error.set(String::new());
        self.cursor.set(None);
        self.loading.set(true);
        self.root.run(move || {
            spawn(async move {
                let result = rx.await;
                self.loading.set(false);
                // Never overwrite input typed while waiting for an SSH host.
                if ui.draft.get_untracked() != draft {
                    return;
                }
                let folder = match result {
                    Ok(Ok(data)) => Folder::parse(data, self.files),
                    Ok(Err(_)) => {
                        Err("This host could not list the folder. Enter a path manually.")
                    }
                    Err(_) => Err("The folder lookup was cancelled."),
                };
                match folder {
                    Ok(folder) => {
                        ui.draft.set(folder.path.clone());
                        self.folder.set(Some(folder));
                    }
                    Err(e) => self.error.set(e.into()),
                }
            });
        });
    }

    fn pick(self, index: usize) {
        let Some((path, file)) = self.folder.with_untracked(|folder| {
            let f = folder.as_ref()?;
            let entry = f.entries.get(index)?;
            Some((
                format!("{}/{}", f.path.trim_end_matches('/'), entry.name),
                entry.file,
            ))
        }) else {
            return;
        };
        if file {
            self.folder.set(None);
            self.cursor.set(None);
            self.ui.draft.set(path);
        } else {
            self.load(path);
        }
    }

    pub(super) fn consume_return(self) -> bool {
        if self.loading.get_untracked() {
            return true;
        }
        if let Some(index) = self.cursor.get_untracked() {
            self.pick(index);
            return true;
        }
        false
    }

    pub(super) fn view(self) -> impl IntoElement {
        dynamic(move || {
            if self.loading.get() {
                return text("Reading folder…")
                    .text_size(px(13.))
                    .text_color(paint(MUTED))
                    .into_element();
            }
            let Some(folder) = self.folder.get().filter(|f| self.ui.draft.get() == f.path) else {
                self.cursor.set(None);
                return view().absolute().into_element();
            };
            let parent = folder
                .path
                .trim_end_matches('/')
                .rsplit_once('/')
                .map_or("", |pair| pair.0);
            let up = if parent.is_empty() {
                "/".into()
            } else {
                parent.to_owned()
            };
            let count = folder.entries.len();
            let list = element_ref();
            for (key, by) in list_keys(self.ui.settings.with_untracked(|s| s.interface.vim_lists)) {
                on_key_with(
                    key,
                    KeyOptions {
                        when: nsh_core::keymap::When::Always,
                        repeat: true,
                        ..Default::default()
                    },
                    move |_| {
                        if count == 0 {
                            return;
                        }
                        let index = self
                            .cursor
                            .get_untracked()
                            .map_or(if by > 0 { 0 } else { count - 1 }, |i| {
                                i.saturating_add_signed(by).min(count - 1)
                            });
                        self.cursor.set(Some(index));
                        list.scroll_to_offset(px(index.saturating_sub(2) as f32 * 30.), false);
                    },
                );
            }
            let mut rows = view();
            for (index, entry) in folder.entries.into_iter().enumerate() {
                rows = rows.child(
                    view()
                        .h(px(30.))
                        .px(px(8.))
                        .gap(px(7.))
                        .rounded(px(6.))
                        .flex_row()
                        .items_center()
                        .cursor_pointer()
                        .hover(|s| s.bg(paint(HOVER)))
                        .bg(move || {
                            ink(if self.cursor.get() == Some(index) {
                                ACTIVE
                            } else {
                                RAISED
                            })
                        })
                        .on_press(move || self.pick(index))
                        .child(icon(
                            if entry.file { "File" } else { "Folder" },
                            if entry.file { MUTED } else { ACCENT },
                            15.,
                        ))
                        .child(
                            text(entry.name)
                                .text_color(paint(TEXT))
                                .text_size(px(13.))
                                .flex_1()
                                .number_of_lines(1),
                        )
                        .child(when(move || !entry.file, || icon("Right", MUTED, 12.))),
                );
            }
            view()
                .gap(px(6.))
                .min_h(px(0.))
                .child(
                    view()
                        .flex_row()
                        .gap(px(8.))
                        .items_center()
                        .child(
                            button("Parent", false, move || self.load(up.clone()))
                                .disabled(folder.path == "/"),
                        )
                        .child(button("Home", false, move || self.load("~".into())))
                        .child(view().flex_1())
                        .child(
                            text(if folder.more {
                                "Partial listing"
                            } else if count == 0 {
                                "Empty folder"
                            } else {
                                "↑ ↓    Return"
                            })
                            .text_color(paint(MUTED))
                            .text_size(px(12.)),
                        ),
                )
                .child(
                    scroll()
                        .element_ref(&list)
                        .max_h(px(180.))
                        .min_h(px(0.))
                        .child(rows),
                )
                .into_element()
        })
    }
}
