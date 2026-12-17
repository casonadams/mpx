use super::*;
use crate::theme::import::Saved;
mod editor;

fn swatch(ui: Ui, theme: Theme, name: &'static str) -> impl IntoElement {
    let palette = move || theme.palette(false);
    let selected = move || ui.settings.with(|s| s.variant(!theme.light()) == theme);
    let mut colors = view().flex_row().gap(px(4.));
    for slot in 1..7 {
        colors = colors.child(
            view()
                .w(px(13.))
                .h(px(7.))
                .rounded(px(2.))
                .bg(move || rgb(palette().ansi[slot])),
        );
    }
    view()
        .flex_1()
        .px(px(12.))
        .py(px(9.))
        .gap(px(7.))
        .bg(move || rgb(palette().base))
        .rounded(px(8.))
        .border_2()
        .border_color(move || ink(if selected() { ACCENT } else { LINE }))
        .cursor_pointer()
        .hover(|s| s.opacity(0.87))
        .on_press(move || change(ui, |s| s.select(theme)))
        .child(
            view()
                .flex_row()
                .items_center()
                .child(
                    text(name)
                        .flex_1()
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || rgb(palette().text)),
                )
                .child(when(selected, move || {
                    text("✓")
                        .text_size(px(13.))
                        .text_color(move || rgb(palette().accent))
                })),
        )
        .child(colors)
}

pub(super) fn scheme(ui: Ui) -> View {
    choices(
        "Appearance",
        [
            (None, "System"),
            (Some(false), "Light"),
            (Some(true), "Dark"),
        ],
        move || {
            ui.settings
                .with(|s| (s.theme != Theme::System).then_some(!s.theme.light()))
        },
        move |dark| {
            change(ui, |s| {
                s.theme = dark.map_or(Theme::System, |d| s.variant(d))
            })
        },
    )
}

fn card(theme: &Saved) -> View {
    let p = &theme.palette;
    let mut colors = view().flex_row().gap(px(3.));
    for n in 0..8 {
        let c = p
            .slot(n)
            .unwrap_or(theme.theme().palette(false).ansi[n as usize]);
        colors = colors.child(view().h(px(7.)).w(px(14.)).bg(rgb(c)).rounded(px(2.)));
    }
    view()
        .flex_1()
        .min_w(px(0.))
        .p(px(9.))
        .rounded(px(7.))
        .gap(px(5.))
        .bg(rgb(p.background))
        .child(
            text(theme.name.clone())
                .text_color(rgb(p.foreground))
                .text_size(px(13.))
                .number_of_lines(1),
        )
        .child(colors)
}

enum Update<'a> {
    Import,
    Edit(&'a Saved),
    Remove,
}

fn store(ui: Ui, theme: Saved, operation: Update<'_>) -> Result<(), String> {
    let mut library = ui.themes.get_untracked();
    let (choice, forget) = match operation {
        Update::Import => (Some(library.add(theme)?), None),
        Update::Edit(old) => {
            let changed_mode = theme.id != 0 && old.theme() != theme.theme();
            (
                Some(library.edit(old, theme)?),
                changed_mode.then(|| old.theme()),
            )
        }
        Update::Remove => {
            library.custom.retain(|t| t.id != theme.id);
            (None, Some(theme.theme()))
        }
    };
    ui.options
        .with(|o| crate::preferences::save(&o.font_path.with_file_name("themes.json"), &library))
        .map_err(|e| format!("Could not save themes ({e})"))?;
    ui.themes.set(library);
    change(ui, |s| {
        if let Some(previous) = forget {
            if s.variants.dark == previous {
                s.variants.dark = Theme::Graphite;
            }
            if s.variants.light == previous {
                s.variants.light = Theme::Paper;
            }
            if s.theme == previous {
                s.theme = s.variant(!previous.light());
            }
        }
        if let Some(choice) = choice {
            s.select(choice);
        }
    });
    Ok(())
}

fn importer(ui: Ui, draft: Signal<Option<Saved>>) -> View {
    let preview = signal(None::<Saved>);
    let error = signal(String::new());
    let busy = signal(false);
    let pick = move || {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        preview.set(None);
        error.set(String::new());
        let file = nsh_core::element::pick_paths(
            nsh_core::file_dialog::OpenDialog::files()
                .title("Import theme")
                .button_label("Preview"),
        );
        spawn(async move {
            let result = match file.await {
                Ok(Some(paths)) => {
                    if let Some(path) = paths.into_iter().next() {
                        crate::state::runtime()
                            .spawn_blocking(move || Saved::read(&path))
                            .await
                            .map_err(|e| e.to_string())
                            .and_then(|r| r)
                            .map(Some)
                    } else {
                        Ok(None)
                    }
                }
                Ok(None) => Ok(None),
                Err(message) => Err(message),
            };
            match result {
                Ok(theme) => preview.set(theme),
                Err(message) => error.set(message),
            }
            busy.set(false);
        });
    };
    if ui.import_theme.replace(false) {
        pick();
    }
    let confirm = signal(None::<u32>);
    section("Custom themes")
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .child(
                    button("New theme…", false, move || {
                        draft.set(Some(crate::theme::terminal_colors(Saved::from_current)));
                    })
                    .disabled(move || busy.get()),
                )
                .child(button("Import theme…", false, pick).disabled(move || busy.get()))
                .child(hint("Ghostty or iTerm colors")),
        )
        .child(when(
            move || !error.get().is_empty(),
            move || {
                text(move || error.get())
                    .text_size(px(12.))
                    .text_color(paint(DANGER))
            },
        ))
        .child(dynamic(move || {
            let Some(theme) = preview.get() else {
                return view();
            };
            view()
                .gap(px(7.))
                .child(view().flex_row().child(card(&theme)))
                .child(
                    view()
                        .flex_row()
                        .gap(px(5.))
                        .child(button("Apply theme", true, move || {
                            match store(ui, theme.clone(), Update::Import) {
                                Ok(()) => preview.set(None),
                                Err(e) => error.set(e),
                            }
                        }))
                        .child(button("Cancel import", false, move || preview.set(None))),
                )
        }))
        .child(each(
            move || ui.themes.with(|l| l.custom.clone()),
            |s: &Saved| s.id,
            move |entry, _| {
                let id = entry.get_untracked().id;
                view()
                    .flex_row()
                    .gap(px(6.))
                    .items_center()
                    .child(dynamic(move || {
                        let saved = entry.get();
                        card(&saved)
                            .on_press(move || change(ui, |s| s.select(saved.theme())))
                            .cursor_pointer()
                    }))
                    .child(when(
                        move || {
                            let choice = entry.with(Saved::theme);
                            ui.settings.with(|s| s.variant(!choice.light()) == choice)
                        },
                        move || icon("Check", ACCENT, 16.),
                    ))
                    .child(when(
                        move || confirm.get() != Some(id),
                        move || {
                            view()
                                .flex_row()
                                .child(action("Edit", "Edit theme", move || {
                                    draft.set(Some(entry.get_untracked()))
                                }))
                                .child(action("Close", "Remove theme", move || {
                                    confirm.set(Some(id))
                                }))
                        },
                    ))
                    .child(when(
                        move || confirm.get() == Some(id),
                        move || {
                            view()
                                .flex_row()
                                .gap(px(4.))
                                .child(button("Remove", false, move || {
                                    if let Err(e) = store(ui, entry.get_untracked(), Update::Remove)
                                    {
                                        error.set(e);
                                    }
                                    confirm.set(None);
                                }))
                                .child(button("Keep", false, move || confirm.set(None)))
                        },
                    ))
            },
        ))
}

pub(super) fn themes(ui: Ui) -> View {
    let draft = signal(None::<Saved>);
    view().child(dynamic(move || match draft.get() {
        Some(original) => editor::customize(ui, original, draft),
        None => library(ui, draft),
    }))
}

fn library(ui: Ui, draft: Signal<Option<Saved>>) -> View {
    use Theme::*;
    view()
        .gap(px(12.))
        .child(scheme(ui))
        .child(hint(
            "Pick a theme to preview it. System follows your light and dark choices.",
        ))
        .child(importer(ui, draft))
        .child(
            section("Light mode")
                .child(
                    view()
                        .flex_row()
                        .gap(px(8.))
                        .child(swatch(ui, Paper, "Paper"))
                        .child(swatch(ui, Daylight, "Daylight")),
                )
                .child(toggle(ui, "Use extended light palette", |s| {
                    &mut s.variants.extend_light
                })),
        )
        .child(
            section("Dark mode")
                .child(
                    view()
                        .flex_row()
                        .gap(px(8.))
                        .child(swatch(ui, Graphite, "Graphite"))
                        .child(swatch(ui, Midnight, "Midnight")),
                )
                .child(
                    view()
                        .flex_row()
                        .gap(px(8.))
                        .child(swatch(ui, Dusk, "Dusk"))
                        .child(swatch(ui, Contrast, "High contrast")),
                )
                .child(toggle(ui, "Use extended dark palette", |s| {
                    &mut s.variants.extend_dark
                })),
        )
        .child(toggle(ui, "Tint interface with theme", |s| {
            &mut s.interface.tint
        }))
}
