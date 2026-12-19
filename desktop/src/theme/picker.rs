//! A picker is a snapshot. Only selecting a file adds its colors to the
//! device library. Browsing and dismissing never write a preference.
use super::{Theme, change, dialog, import::Saved};
use crate::{
    controls::*,
    state::{Panel, Ui},
};
use nsh_core::prelude::*;
use std::{fs, path::Path, rc::Rc};

#[derive(Clone, PartialEq)]
pub(crate) struct Entry {
    pub name: String,
    pub(super) theme: Theme,
    pub(super) custom: Option<Rc<Saved>>,
}

pub(super) fn preview() -> Signal<Option<Rc<Entry>>> {
    nsh_core::element::global()
}

// Keep the preview out of saved settings and the library. Only the active
// picker owns it, even if a second window opens a picker before this closes.
pub(crate) fn preview_selection(highlight: impl Fn() -> Option<Entry> + 'static) {
    let window = nsh_core::element::desktop::current_window();
    let active = computed(move || {
        if window.state().is_none_or(|s| s.focused) {
            highlight()
        } else {
            None
        }
    });
    let preview = preview();
    effect(move || {
        if let Some(entry) = active.get() {
            let entry = Rc::new(entry);
            preview.set(Some(entry.clone()));
            cleanup(move || {
                if preview.with_untracked(|p| p.as_ref().is_some_and(|e| Rc::ptr_eq(e, &entry))) {
                    preview.set(None);
                }
            });
        }
    });
}

impl Entry {
    fn custom(saved: Saved) -> Self {
        Self {
            name: saved.name.clone(),
            theme: saved.theme(),
            custom: Some(Rc::new(saved)),
        }
    }

    fn selected(&self, ui: Ui) -> bool {
        ui.settings.with_untracked(|s| s.theme == self.theme)
    }

    pub fn source(&self) -> &'static str {
        match &self.custom {
            Some(saved) if saved.id == 0 => "File",
            Some(_) => "Custom",
            None => "Built-in",
        }
    }

    pub fn apply(&self, ui: Ui) {
        if let Some(saved) = &self.custom {
            if saved.id == 0 {
                if let Err(message) = dialog::install(ui, saved) {
                    ui.error.set(message);
                }
                return;
            }
            if !ui.themes.with_untracked(|l| l.custom.contains(saved)) {
                ui.error
                    .set("This theme changed. Reopen the theme picker.".into());
                return;
            }
        }
        change(ui, |s| s.select(self.theme));
    }

    pub fn preview(&self, ui: Ui) -> View {
        let theme = if self.theme == Theme::System {
            ui.settings
                .with_untracked(|s| s.variant(nsh_core::element::dark()))
        } else {
            self.theme
        };
        let base = theme.palette(false);
        let system = (self.theme == Theme::System)
            .then(|| ui.themes.with_untracked(|l| l.get(theme).cloned()))
            .flatten();
        let custom = self.custom.as_ref().map(|s| &s.palette).or(system.as_ref());
        let background = custom.map_or(base.base, |p| p.background);
        let foreground = custom.map_or_else(
            || match theme {
                Theme::Walh(theme) => theme.foreground(),
                _ => base.text,
            },
            |p| p.foreground,
        );
        let mut swatch = view()
            .flex_row()
            .items_center()
            .gap(px(4.))
            .px(px(8.))
            .h(px(24.))
            .rounded(px(5.))
            .bg(rgb(background))
            .child(text("Aa").text_color(rgb(foreground)).text_size(px(12.)));
        for i in 1..=6 {
            let color = custom
                .and_then(|p| p.slot(i))
                .unwrap_or_else(|| match theme {
                    Theme::Walh(theme) => theme.slot(i),
                    _ => base.ansi[i as usize],
                });
            swatch = swatch.child(view().w(px(9.)).h(px(9.)).rounded(px(3.)).bg(rgb(color)));
        }
        let selected = self.selected(ui);
        view()
            .flex_row()
            .items_center()
            .gap(px(7.))
            .child(
                text(if selected { "✓" } else { "" })
                    .w(px(14.))
                    .text_color(paint(ACCENT)),
            )
            .child(swatch)
    }
}

fn entries(ui: Ui) -> Vec<Entry> {
    use Theme::*;
    let builtins = [
        (System, "System"),
        (Graphite, "Graphite"),
        (Midnight, "Midnight"),
        (Dusk, "Dusk"),
        (Contrast, "High contrast"),
        (TomorrowDark, "Tomorrow Dark"),
        (TomorrowLight, "Tomorrow Light"),
        (Paper, "Paper"),
        (Daylight, "Daylight"),
    ];
    let mut entries = builtins
        .into_iter()
        .map(|(theme, name)| Entry {
            name: name.into(),
            theme,
            custom: None,
        })
        .collect::<Vec<_>>();
    entries.extend(super::walh::THEMES.iter().copied().map(|theme| Entry {
        name: theme.name().into(),
        theme: Theme::Walh(theme),
        custom: None,
    }));
    ui.themes
        .with_untracked(|l| entries.extend(l.custom.iter().cloned().map(Entry::custom)));
    entries
}

// Files come exclusively from the injected mpx themes directory. No
// symlinks, nested directories, shell expansion, or theme includes.
fn files(dir: &Path) -> Vec<Saved> {
    if !dir.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        return Vec::new();
    }
    let Ok(reader) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths = reader
        .flatten()
        .filter(|file| file.file_type().is_ok_and(|t| t.is_file()))
        .map(|file| file.path())
        .filter(|p| {
            p.file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|s| !s.starts_with('.'))
        })
        .filter(|p| {
            p.extension().is_none_or(|ext| {
                ["ghostty", "itermcolors", "toml", "theme"]
                    .iter()
                    .any(|e| ext.eq_ignore_ascii_case(e))
            })
        })
        .collect::<Vec<_>>();
    paths.sort();
    paths
        .into_iter()
        .take(256)
        .filter_map(|p| Saved::read(&p).ok())
        .flatten()
        .collect()
}

pub(crate) fn load(ui: Ui, checking: Signal<bool>) -> Signal<Vec<Entry>> {
    let panel = ui.panel.get_untracked();
    if !matches!(panel, Panel::ThemePicker | Panel::Palette) {
        return signal(Vec::new());
    }
    let mut rows = entries(ui);
    if panel != Panel::ThemePicker {
        return signal(rows);
    }
    let Some(directory) = ui.options.with(|o| o.theme_dir.clone()) else {
        rows.sort_by_key(|entry| !entry.selected(ui));
        return signal(rows);
    };
    let list = signal(Vec::new());
    checking.set(true);
    // Publish the rows together. A file appearing late should never
    // displace a keyboard selection or hide the user's own themes.
    spawn(async move {
        if let Ok(found) = crate::state::runtime()
            .spawn_blocking(move || files(&directory))
            .await
        {
            for file in found {
                if !rows.iter().any(|row| {
                    row.custom
                        .as_ref()
                        .is_some_and(|s| s.palette == file.palette)
                }) {
                    rows.push(Entry::custom(file));
                }
            }
        }
        rows.sort_by_key(|entry| {
            if entry.selected(ui) {
                0
            } else if entry.theme == Theme::System {
                1
            } else if entry.custom.is_some() {
                2
            } else {
                3
            }
        });
        list.set(rows);
        checking.set(false);
    });
    list
}

pub(crate) fn footer(ui: Ui) -> View {
    let compact = signal(false);
    view()
        .on_layout(move |b: &Bounds<Points>| compact.set(b.size.width.0 < 480.))
        .flex_row()
        .items_center()
        .gap(px(8.))
        .pt(px(9.))
        .border_t_1()
        .border_color(paint(LINE))
        .child(when(
            move || !compact.get(),
            move || {
                text("↑↓ Preview   ↵ Apply   Esc Cancel")
                    .flex_1()
                    .text_color(paint(MUTED))
                    .text_size(px(12.))
            },
        ))
        .child(button("Import theme…", false, move || {
            crate::commands::Action::ImportTheme.run(ui);
        }))
        .child(button("Manage themes…", false, move || {
            ui.open(Panel::Settings(super::Page::Themes));
        }))
}
