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
    Import(&'a [Saved]),
    Edit(&'a Saved, Saved),
    Remove(Saved),
}

pub(in crate::theme) fn install(ui: Ui, saved: &Saved) -> Result<(), String> {
    store(ui, Update::Import(std::slice::from_ref(saved)))
}

fn store(ui: Ui, operation: Update<'_>) -> Result<(), String> {
    let mut library = ui.themes.get_untracked();
    let mut choices = Vec::new();
    let mut forget = None;
    match operation {
        Update::Import(preview) => {
            // Stage both variants before saving either. The library may
            // have only one free slot or already contain one of the two.
            for theme in preview {
                choices.push(library.add(theme.clone())?);
            }
        }
        Update::Edit(old, theme) => {
            if theme.id != 0 && old.theme() != theme.theme() {
                forget = Some(old.theme());
            }
            choices.push(library.edit(old, theme)?);
        }
        Update::Remove(theme) => {
            library.custom.retain(|t| t.id != theme.id);
            forget = Some(theme.theme());
        }
    }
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
        let mode = s.theme;
        for &choice in &choices {
            s.select(choice);
        }
        if choices.len() == 2 {
            s.theme = match mode {
                Theme::System => Theme::System,
                _ => s.variant(!mode.light()),
            };
        }
    });
    Ok(())
}

fn importer(ui: Ui, draft: Signal<Option<Saved>>) -> View {
    let preview = signal(None::<Vec<Saved>>);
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
                .child(hint("Ghostty, iTerm or walh TOML")),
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
            let Some(themes) = preview.get() else {
                return view();
            };
            let mut previews = view().flex_row().gap(px(6.));
            for theme in &themes {
                previews = previews.child(card(theme));
            }
            let apply = if themes.len() == 2 {
                "Apply both themes"
            } else {
                "Apply theme"
            };
            view().gap(px(7.)).child(previews).child(
                view()
                    .flex_row()
                    .gap(px(5.))
                    .child(button(apply, true, move || {
                        match store(ui, Update::Import(&themes)) {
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
                                    if let Err(e) = store(ui, Update::Remove(entry.get_untracked()))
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
        .child(button("Choose theme…", false, move || ui.open(Panel::ThemePicker)))
        .child(scheme(ui))
        .child(hint(
            "System follows your light and dark choices. The picker also lists files in the mpx themes folder.",
        ))
        .child(toggle(ui, "Tint interface with theme", |s| {
            &mut s.interface.tint
        }))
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
                .child(view().flex_row().child(swatch(ui, TomorrowLight, "Tomorrow Light")))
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
                .child(view().flex_row().child(swatch(ui, TomorrowDark, "Tomorrow Dark")))
                .child(toggle(ui, "Use extended dark palette", |s| {
                    &mut s.variants.extend_dark
                })),
        )
}
