//! Allow names outside the primary picker. Symbol and CJK families often
//! lack a complete, fixed-width ASCII alphabet.
use super::*;

pub(crate) fn editor(ui: Ui) -> impl IntoElement {
    let expanded = signal(false);
    let name = signal(String::new());
    let message = signal(String::new());
    let add = move || {
        let mut font = ui.font.get_untracked();
        let value = name.get_untracked().trim().to_string();
        if value.is_empty() || !valid(&value) {
            message.set("Enter a font family name.".into());
        } else if value.eq_ignore_ascii_case(&font.family)
            || font
                .fallbacks
                .iter()
                .any(|f| f.eq_ignore_ascii_case(&value))
        {
            message.set("That font is already in the list.".into());
        } else if font.fallbacks.len() < MAX_FALLBACKS {
            font.fallbacks.push(value);
            font.apply(ui);
            name.set(String::new());
            message.set(String::new());
        }
    };
    let toggle = button("Fallback fonts", false, move || {
        expanded.update(|on| *on = !*on)
    });
    let summary = text(move || ui.font.with(|f| f.fallbacks.join(", ")))
        .flex_1()
        .text_size(px(12.))
        .number_of_lines(1)
        .text_color(paint(MUTED));
    view()
        .gap(px(6.))
        .child(view().flex_row().items_center().gap(px(8.)).child(toggle).child(summary))
        .child(when(
            move || expanded.get(),
            move || {
                let hint = "Enter up to four installed family names. Missing characters use the first available match.";
                view()
                    .gap(px(5.))
                    .child(text(hint).text_size(px(12.)).text_color(paint(MUTED)))
                    .child(dynamic(move || list(ui, message)))
                    .child(when(
                        move || ui.font.with(|f| f.fallbacks.len() < MAX_FALLBACKS),
                        move || {
                            view()
                                .flex_row()
                                .gap(px(8.))
                                .items_center()
                                .child(view().flex_1().min_w(px(0.)).child(field("Font family", name, false, add)))
                                .child(button("Add font", false, add))
                        },
                    ))
                    .child(when(
                        move || !message.get().is_empty(),
                        move || text(move || message.get()).text_color(paint(MUTED)).text_size(px(12.)),
                    ))
            },
        ))
}

fn list(ui: Ui, message: Signal<String>) -> View {
    let mut rows = view().gap(px(3.));
    for (i, family) in ui
        .font
        .with(|f| f.fallbacks.clone())
        .into_iter()
        .enumerate()
    {
        let label = text(family.clone())
            .flex_1()
            .number_of_lines(1)
            .text_color(paint(TEXT))
            .text_size(px(13.));
        let edit = move |remove| {
            let mut font = ui.font.get_untracked();
            if font.fallbacks.get(i) != Some(&family) {
                return;
            }
            if remove {
                font.fallbacks.remove(i);
            } else if i > 0 {
                font.fallbacks.swap(i - 1, i);
            }
            font.apply(ui);
            message.set(String::new());
        };
        let mut row = view().flex_row().items_center().child(label);
        if i > 0 {
            let promote = edit.clone();
            row = row.child(action("Up", "Move font up", move || promote(false)));
        }
        rows = rows.child(row.child(action("Minus", "Remove fallback", move || edit(true))));
    }
    rows
}
