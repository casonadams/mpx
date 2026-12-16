use super::{Cursor, Settings, Theme, change};
use crate::{controls::*, state::Ui};
use nsh_core::{element::dark, prelude::*};

fn swatch(ui: Ui, theme: Theme, name: &'static str) -> impl IntoElement {
    let palette = move || theme.palette(dark());
    let selected = move || ui.settings.with(|s| s.theme == theme);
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
        .on_press(move || change(ui, |s| s.theme = theme))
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

fn toggle(ui: Ui, name: &'static str, field: fn(&mut Settings) -> &mut bool) -> impl IntoElement {
    let enabled = move || *field(&mut ui.settings.get());
    view()
        .flex_row()
        .items_center()
        .px(px(8.))
        .h(px(34.))
        .rounded(px(6.))
        .cursor_pointer()
        .hover(|s| s.bg(paint(HOVER)))
        .on_press(move || {
            change(ui, |s| {
                let value = field(s);
                *value = !*value;
            })
        })
        .child(
            text(name)
                .flex_1()
                .text_size(px(13.))
                .text_color(paint(TEXT)),
        )
        .child(
            view()
                .flex_row()
                .w(px(32.))
                .h(px(18.))
                .rounded(px(9.))
                .p(px(3.))
                .bg(move || ink(if enabled() { ACCENT } else { MUTED }))
                .child(
                    view()
                        .w(px(12.))
                        .h(px(12.))
                        .rounded(px(6.))
                        .bg(paint(BASE))
                        .ml(move || px(if enabled() { 14. } else { 0. })),
                ),
        )
}

fn cursors(ui: Ui) -> impl IntoElement {
    let mut row = view().flex_row().items_center().gap(px(4.)).child(
        text("Cursor")
            .flex_1()
            .text_color(paint(TEXT))
            .text_size(px(13.)),
    );
    for (shape, name) in [
        (Cursor::Block, "Block"),
        (Cursor::Bar, "Bar"),
        (Cursor::Underline, "Underline"),
    ] {
        let selected = move || ui.settings.with(|s| s.cursor == shape);
        row = row.child(
            view()
                .px(px(10.))
                .h(px(28.))
                .justify_center()
                .rounded(px(5.))
                .bg(move || ink(if selected() { ACTIVE } else { BASE }))
                .cursor_pointer()
                .hover(|s| s.opacity(0.84))
                .on_press(move || change(ui, |s| s.cursor = shape))
                .child(
                    text(name)
                        .text_size(px(12.))
                        .text_color(move || ink(if selected() { ACCENT } else { TEXT })),
                ),
        );
    }
    row
}

pub(crate) fn dialog(ui: Ui) -> impl IntoElement {
    use Theme::*;
    let mut grid = view().gap(px(8.));
    for [(a, first), (b, second)] in [
        [(System, "System"), (Graphite, "Graphite")],
        [(Paper, "Paper"), (Midnight, "Midnight")],
        [(Dusk, "Dusk"), (Contrast, "High contrast")],
    ] {
        grid = grid.child(
            view()
                .flex_row()
                .gap(px(8.))
                .child(swatch(ui, a, first))
                .child(swatch(ui, b, second)),
        );
    }
    view()
        .p(px(18.))
        .gap(px(13.))
        .child(
            text("Themes & panes")
                .text_size(px(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(paint(TEXT)),
        )
        .child(grid)
        .child(cursors(ui))
        .child(
            view()
                .child(toggle(ui, "Balance panes on split and close", |s| {
                    &mut s.auto_balance
                }))
                .child(toggle(ui, "Focus follows mouse", |s| {
                    &mut s.focus_follows_mouse
                }))
                .child(toggle(ui, "Dim inactive panes", |s| &mut s.dim_inactive)),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(10.))
                .child(
                    text("Applies to all hosts on this device")
                        .flex_1()
                        .text_size(px(12.))
                        .text_color(paint(MUTED)),
                )
                .child(button("Done", true, move || ui.dismiss())),
        )
}
