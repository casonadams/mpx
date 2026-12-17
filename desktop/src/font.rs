//! Terminal typography is local to the desktop, including for SSH panes.
use crate::{controls::*, dialogs::field, preferences, state::Ui};
use nsh_core::prelude::*;
use serde::{Deserialize, Serialize};
use std::path::Path;

const DEFAULT: &str = "System monospace";
const SIZES: std::ops::RangeInclusive<u16> = 9..=32;
const MAX_FALLBACKS: usize = 4;

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Font {
    family: String,
    pub size: u16,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    fallbacks: Vec<String>,
}

impl Default for Font {
    fn default() -> Self {
        Self {
            family: String::new(),
            size: 14,
            fallbacks: Vec::new(),
        }
    }
}

fn valid(name: &str) -> bool {
    name.len() <= 256 && name.trim() == name && !name.contains(char::is_control)
}

impl Font {
    pub fn description(&self) -> String {
        format!("{} · {} pt", label(&self.family), self.size)
    }

    pub fn read(path: &Path) -> Self {
        let mut saved = preferences::read::<Self>(path)
            .filter(|font| SIZES.contains(&font.size) && valid(&font.family))
            .unwrap_or_default();
        saved.fallbacks.retain(|f| valid(f) && !f.is_empty());
        saved.fallbacks.truncate(MAX_FALLBACKS);
        saved
    }

    pub fn stack(&self) -> SharedString {
        // Each user-supplied family is one literal, even if it contains
        // punctuation. Keep the primary face first for grid measurement.
        let quote = |name: &str| format!("\"{}\"", name.replace('\\', "\\\\").replace('"', "\\\""));
        let mut stack = if self.family.is_empty() {
            nsh_base::theme()
                .font_mono
                .clone()
                .map_or_else(|| "monospace".into(), |f| f.to_string())
        } else {
            quote(&self.family)
        };
        for family in &self.fallbacks {
            if *family != self.family {
                stack.push_str(", ");
                stack.push_str(&quote(family));
            }
        }
        if !self.family.is_empty() {
            stack.push_str(", monospace");
        }
        stack.into()
    }

    fn adjust(&mut self, delta: i16) {
        self.size = self
            .size
            .saturating_add_signed(delta)
            .clamp(*SIZES.start(), *SIZES.end());
    }

    fn apply(self, ui: Ui) {
        if let Err(err) = ui
            .options
            .with(|opts| preferences::save(&opts.font_path, &self))
        {
            ui.error.set(format!(
                "Font changed for this run only. Could not save it ({err})."
            ));
        }
        ui.font.set(self);
    }
}

pub fn resize(ui: Ui, delta: i16) {
    let mut font = ui.font.get_untracked();
    font.adjust(delta);
    font.apply(ui);
}

pub fn reset_size(ui: Ui) {
    let mut font = ui.font.get_untracked();
    font.size = Font::default().size;
    font.apply(ui);
}

mod fallback;
pub(crate) use fallback::editor as fallbacks;

// The fixed-pitch flag misses Monaco, Courier and some Nerd Fonts.
// Check the advances used by a terminal instead, in unscaled font units.
fn fixed_width(data: &[u8], index: u32) -> bool {
    use skrifa::prelude::*;
    let Ok(face) = FontRef::from_index(data, index) else {
        return false;
    };
    let map = face.charmap();
    let metrics = face.glyph_metrics(Size::unscaled(), LocationRef::default());
    let width = |c: char| metrics.advance_width(map.map(c)?);
    let Some(cell) = width('0') else { return false };
    cell > 0. && (' '..='~').all(|c| width(c) == Some(cell))
}

/// Run only when the picker opens, off the UI thread.
pub fn installed() -> Vec<String> {
    let mut db = fontdb::Database::new();
    db.load_system_fonts();
    db.faces()
        .filter(|face| face.style == fontdb::Style::Normal)
        .filter(|face| db.with_face_data(face.id, fixed_width) == Some(true))
        .filter_map(|face| Some(face.families.first()?.0.clone()))
        .collect()
}

fn label(name: &str) -> &str {
    if name.is_empty() { DEFAULT } else { name }
}

fn search_key(name: &str) -> String {
    name.split_whitespace().collect::<String>().to_lowercase()
}

fn families(
    vim: bool,
    rows: Memo<Vec<String>>,
    preview: Signal<Font>,
    list: ElementRef,
    query: Signal<String>,
    loading: Signal<bool>,
) -> impl IntoElement {
    let index = move |choices: &[String]| {
        preview.with_untracked(|f| choices.iter().position(|name| *name == f.family))
    };
    let choose = move |i: usize| {
        if let Some(family) = rows.with_untracked(|v| v.get(i).cloned()) {
            preview.update(|f| f.family = family);
        }
    };
    let reveal = move |i: usize| {
        list.scroll_to_offset(px(i.saturating_sub(2) as f32 * 34.), false);
    };
    effect(move || {
        let selected = rows.with(|v| index(v));
        if selected.is_none() && !query.get().is_empty() {
            choose(0);
        }
        reveal(selected.unwrap_or_default());
    });
    for (key, delta) in list_keys(vim) {
        on_key_with(
            key,
            KeyOptions {
                when: nsh_core::keymap::When::Always,
                repeat: true,
                ..Default::default()
            },
            move |_| {
                let next = rows.with_untracked(|v| {
                    index(v)
                        .unwrap_or_default()
                        .saturating_add_signed(delta)
                        .min(v.len().saturating_sub(1))
                });
                choose(next);
                reveal(next);
            },
        );
    }
    virtual_list(
        move || rows.with(Vec::len),
        move |pos| {
            let name = move || rows.with(|v| v.get(pos.index()).cloned().unwrap_or_default());
            let selected = move || preview.with(|f| f.family == name());
            view()
                .h(px(34.))
                .flex_row()
                .items_center()
                .rounded(px(6.))
                .px(px(10.))
                .bg(move || ink(if selected() { ACTIVE } else { RAISED }))
                .hover(|s| s.bg(paint(HOVER)))
                .cursor_pointer()
                .on_press(move || choose(pos.index()))
                .child(
                    text(move || label(&name()).to_owned())
                        .flex_1()
                        .number_of_lines(1)
                        .text_color(move || ink(if selected() { ACCENT } else { TEXT }))
                        .text_size(px(14.)),
                )
                .child(when(selected, || icon("Check", ACCENT, 16.)))
        },
    )
    .h(px(136.))
    .estimated_item_size(px(34.))
    .element_ref(&list)
    .empty(
        text(move || {
            if loading.get() {
                "Looking for fonts…"
            } else {
                "No matching fonts"
            }
        })
        .text_color(paint(MUTED))
        .text_size(px(13.)),
    )
}

fn sample(
    preview: Signal<Font>,
    names: Signal<Vec<String>>,
    loading: Signal<bool>,
) -> impl IntoElement {
    view()
        .gap(px(12.))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(8.))
                .child(
                    text(move || {
                        preview.with(|f| {
                            if !loading.get() && !names.with(|v| v.contains(&f.family)) {
                                format!("{} (unavailable)", f.family)
                            } else {
                                label(&f.family).to_owned()
                            }
                        })
                    })
                    .flex_1()
                    .number_of_lines(1)
                    .text_size(px(13.))
                    .text_color(paint(MUTED)),
                )
                .child(action("Minus", "Decrease font size", move || {
                    preview.update(|f| f.adjust(-1))
                }))
                .child(
                    text(move || format!("{} pt", preview.with(|f| f.size)))
                        .text_color(paint(TEXT))
                        .text_size(px(14.)),
                )
                .child(action("Plus", "Increase font size", move || {
                    preview.update(|f| f.adjust(1))
                })),
        )
        .child(
            view()
                .bg(paint(BASE))
                .rounded(px(7.))
                .h(px(64.))
                .items_center()
                .justify_center()
                .child(
                    text("AaBb  0O  1lI  {}")
                        .font_family(move || preview.with(Font::stack))
                        .text_size(move || Length::from(px(preview.with(|f| f.size as f32))))
                        .number_of_lines(1)
                        .text_color(paint(TEXT)),
                ),
        )
}

pub fn dialog(ui: Ui) -> impl IntoElement {
    let preview = signal(ui.font.get_untracked());
    let query = signal(String::new());
    let names = signal(vec![String::new()]);
    let loading = signal(true);
    let scan = ui.options.with(|opts| opts.font_families);
    spawn(async move {
        let mut fonts = blocking(scan).await.unwrap_or_default();
        fonts.retain(|s| valid(s) && !s.is_empty() && !s.starts_with('.'));
        fonts.sort_by_cached_key(|s| s.to_lowercase());
        fonts.dedup();
        fonts.insert(0, String::new());
        names.set(fonts);
        loading.set(false);
    });
    let rows = computed(move || {
        let search = query.with(|q| search_key(q));
        names.with(|all| {
            all.iter()
                .filter(|s| search_key(label(s)).contains(&search))
                .cloned()
                .collect::<Vec<_>>()
        })
    });
    let list = element_ref();
    let apply = move || {
        if !rows.with_untracked(Vec::is_empty) {
            preview.get_untracked().apply(ui);
            ui.dismiss();
        }
    };
    view()
        .p(px(20.))
        .gap(px(12.))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    text("Terminal font")
                        .text_size(px(18.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(paint(TEXT)),
                )
                .child(action("Close", "Close font picker", move || ui.dismiss())),
        )
        .child(field("Search monospaced fonts", query, true, apply))
        .child(families(
            ui.settings.with_untracked(|s| s.interface.vim_lists),
            rows,
            preview,
            list,
            query,
            loading,
        ))
        .child(sample(preview, names, loading))
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(8.))
                .child(button("Reset", false, move || {
                    preview.set(Font::default());
                    query.set(String::new());
                    list.scroll_to_offset(px(0.), false);
                }))
                .child(view().flex_1())
                .child(button("Cancel", false, move || ui.dismiss()))
                .child(button("Apply", true, apply).disabled(move || rows.with(Vec::is_empty))),
        )
}
