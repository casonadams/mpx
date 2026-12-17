//! A local draft owns every color until Save. Preview it in the editor,
//! leaving other windows and the readability of Settings alone.
use super::*;
use crate::dialogs::field;
use nsh_base::{ColorChannel, ColorPickerEvent, color_area, color_picker, color_slider};

const LABELS: [&str; 20] = [
    "Foreground",
    "Background",
    "Cursor color",
    "Selection",
    "Black",
    "Red",
    "Green",
    "Yellow",
    "Blue",
    "Magenta",
    "Cyan",
    "White",
    "Bright black",
    "Bright red",
    "Bright green",
    "Bright yellow",
    "Bright blue",
    "Bright magenta",
    "Bright cyan",
    "Bright white",
];
type Colors = [u32; LABELS.len()];

fn colors(saved: &Saved) -> Colors {
    let p = &saved.palette;
    let defaults = saved.theme().palette(false);
    std::array::from_fn(|i| match i {
        0 => p.foreground,
        1 => p.background,
        2 => p.cursor.unwrap_or(defaults.accent),
        3 => p.selection.unwrap_or(defaults.accent),
        _ => p.slot((i - 4) as u8).unwrap_or(defaults.ansi[i - 4]),
    })
}

fn parse(value: &str) -> Option<u32> {
    let s = value.trim();
    let digits = s.strip_prefix('#').unwrap_or(s);
    if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(digits, 16).ok()
}

#[derive(Clone, Copy)]
struct Draft {
    original: Stored<Saved>,
    initial: Colors,
    slot: Signal<usize>,
    name: Signal<String>,
    fields: [Signal<String>; LABELS.len()],
    message: Signal<String>,
}

impl Draft {
    fn get(self, i: usize) -> u32 {
        self.fields[i].with(|s| parse(s)).unwrap_or(self.initial[i])
    }

    fn save(self, ui: Ui, copy: bool) -> Result<(), String> {
        let original = self.original.get();
        let mut saved = original.clone();
        saved.name = self.name.get_untracked();
        if copy {
            saved.id = 0;
            if saved.name.trim().eq_ignore_ascii_case(&original.name) {
                let stem: String = original.name.chars().take(43).collect();
                saved.name = format!("{stem} copy");
            }
        }
        // Leave omitted colors unset and preserve the imported 16–255 slots.
        for (i, field) in self.fields.iter().enumerate() {
            let Some(value) = field.with_untracked(|s| parse(s)) else {
                self.slot.set(i);
                return Err(format!("Use six hexadecimal digits for {}.", LABELS[i]));
            };
            if value == self.initial[i] {
                continue;
            }
            match i {
                0 => saved.palette.foreground = value,
                1 => saved.palette.background = value,
                2 => saved.palette.cursor = Some(value),
                3 => saved.palette.selection = Some(value),
                _ => {
                    saved.palette.colors.insert((i - 4) as u8, value);
                }
            }
        }
        store(ui, saved, Update::Edit(&original))
    }

    fn chip(self, i: usize) -> View {
        let label = LABELS[i];
        let selected = move || self.slot.get() == i;
        let chip = view()
            .flex_row()
            .items_center()
            .gap(px(5.))
            .p(px(3.))
            .rounded(px(6.))
            .border_1()
            .border_color(move || ink(if selected() { ACCENT } else { LINE }))
            .tooltip(text(label))
            .label(format!("Edit {label}"))
            .cursor_pointer()
            .hover(|s| s.bg(paint(HOVER)))
            .on_press(move || self.slot.set(i))
            .child(
                view()
                    .w(px(20.))
                    .h(px(20.))
                    .rounded(px(4.))
                    .border_1()
                    .border_color(move || ink(TEXT).alpha(0.16))
                    .bg(move || rgb(self.get(i))),
            );
        if i < 4 {
            chip.child(text(label).text_size(px(12.)).text_color(paint(TEXT)))
        } else {
            chip
        }
    }
}

fn chips(draft: Draft, label: &'static str, slots: std::ops::Range<usize>) -> View {
    slots.fold(row(label).flex_wrap(), |v, i| v.child(draft.chip(i)))
}

fn preview(ui: Ui, draft: Draft) -> View {
    let frozen = signal(None::<Colors>);
    let read = move |i: usize| frozen.with(|v| v.map_or_else(|| draft.get(i), |all| all[i]));
    let sample = move |s: &'static str, i: usize| {
        text(s)
            .font_family(move || ui.font.with(crate::font::Font::stack))
            .text_size(px(13.))
            .text_color(move || rgb(read(i)))
    };
    view()
        .gap(px(6.))
        .child(
            view()
                .rounded(px(7.))
                .p(px(10.))
                .border_1()
                .border_color(paint(LINE))
                .gap(px(4.))
                .bg(move || rgb(read(1)))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .child(sample("❯", 6))
                        .child(view().px(px(8.)).child(sample("git", 0)))
                        .child(
                            view()
                                .bg(move || rgb(read(3)).alpha(0.38))
                                .child(sample("status", 0)),
                        )
                        .child(view().h(px(15.)).w(px(6.)).bg(move || rgb(read(2)))),
                )
                .child(
                    view()
                        .flex_row()
                        .gap(px(8.))
                        .child(sample("On branch", 0))
                        .child(sample("main", 8))
                        .child(sample("+12", 14))
                        .child(sample("−3", 13)),
                ),
        )
        .child(switch(
            "Live preview",
            move || frozen.get().is_none(),
            move || {
                frozen.update(|v| *v = v.is_none().then(|| std::array::from_fn(|i| draft.get(i))));
            },
        ))
}

fn picker(draft: Draft) -> View {
    view().gap(px(8.)).child(dynamic(move || {
        let i = draft.slot.get();
        let value = draft.fields[i];
        view()
            .flex_row()
            .items_center()
            .gap(px(10.))
            .child(
                color_picker()
                    .flex_1()
                    .min_w(px(0.))
                    .gap(px(5.))
                    .value(move || Some(rgb(draft.get(i)).into()))
                    .on_change(move |e: &ColorPickerEvent| {
                        if let ColorPickerEvent::Change(color, _) = e {
                            let rgb = nsh_core::Color::from(*color).0 >> 8;
                            value.set(format!("#{rgb:06X}"));
                        }
                    })
                    .child(
                        color_area()
                            .h(px(70.))
                            .accessibility_label("Saturation and brightness")
                            .panel_style(|s| s.rounded(px(6.)))
                            .thumb_style(|s| {
                                s.size(px(12.))
                                    .rounded(px(6.))
                                    .border_2()
                                    .border_color(rgb(0xffffff))
                            }),
                    )
                    .child(
                        color_slider()
                            .h(px(14.))
                            .channel(ColorChannel::Hue)
                            .accessibility_label("Hue")
                            .justify_center()
                            .track_style(|s| s.h(px(14.)).rounded(px(7.)))
                            .thumb_style(|s| {
                                s.size(px(14.))
                                    .mt(px(-7.))
                                    .rounded(px(7.))
                                    .bg(rgb(0xffffff))
                                    .border_1()
                                    .border_color(paint(LINE))
                            }),
                    ),
            )
            .child(
                view()
                    .w(px(120.))
                    .gap(px(3.))
                    .child(hint(LABELS[i]))
                    .child(field("Hex color", value, false, || {}))
                    .child(button("Reset color", false, move || {
                        value.set(format!("#{:06X}", draft.initial[i]))
                    })),
            )
    }))
}

pub(super) fn customize(ui: Ui, original: Saved, editing: Signal<Option<Saved>>) -> View {
    let new = original.id == 0;
    let initial = colors(&original);
    let draft = Draft {
        initial,
        name: signal(original.name.clone()),
        original: stored(original),
        slot: signal(0),
        fields: initial.map(|value| signal(format!("#{value:06X}"))),
        message: signal(String::new()),
    };
    effect(move || {
        draft.name.with(|_| ());
        for color in draft.fields {
            color.with(|_| ());
        }
        if !draft.message.get_untracked().is_empty() {
            draft.message.set(String::new());
        }
    });
    let apply = move |copy| match draft.save(ui, copy) {
        Ok(()) => editing.set(None),
        Err(message) => draft.message.set(message),
    };
    let mut actions =
        view()
            .flex_row()
            .flex_wrap()
            .gap(px(6.))
            .child(button("Save theme", true, move || apply(false)));
    if !new {
        actions = actions.child(button("Save a copy", false, move || apply(true)));
    }
    section(if new {
        "New theme"
    } else {
        "Edit custom theme"
    })
    .child(field("Theme name", draft.name, false, || {}))
    .child(preview(ui, draft))
    .child(
        (0..4).fold(view().flex_row().flex_wrap().gap(px(4.)), |v, i| {
            v.child(draft.chip(i))
        }),
    )
    .child(chips(draft, "ANSI", 4..12))
    .child(chips(draft, "Bright", 12..20))
    .child(picker(draft))
    .child(when(
        move || !draft.message.get().is_empty(),
        move || {
            text(move || draft.message.get())
                .text_color(paint(DANGER))
                .text_size(px(12.))
        },
    ))
    .child(actions.child(button("Cancel", false, move || editing.set(None))))
}
