use super::*;

pub(super) fn section(title: &'static str) -> View {
    view()
        .gap(px(6.))
        .child(
            text(title)
                .text_size(px(12.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(paint(MUTED)),
        )
        .child(view().h(px(1.)).bg(paint(LINE)))
}

pub(super) fn hint(message: &'static str) -> impl IntoElement {
    text(message).text_size(px(12.)).text_color(paint(MUTED))
}

pub(super) fn row(name: &'static str) -> View {
    view()
        .flex_row()
        .items_center()
        .min_h(px(32.))
        .gap(px(4.))
        .px(px(4.))
        .child(
            text(name)
                .flex_1()
                .min_w(px(0.))
                .text_size(px(13.))
                .text_color(paint(TEXT)),
        )
}

pub(crate) fn switch(
    name: &'static str,
    enabled: impl Fn() -> bool + Copy + 'static,
    press: impl Fn() + 'static,
) -> View {
    row(name)
        .rounded(px(6.))
        .cursor_pointer()
        .hover(|s| s.bg(paint(HOVER)))
        .on_press(press)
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

pub(super) fn toggle(ui: Ui, name: &'static str, field: fn(&mut Settings) -> &mut bool) -> View {
    switch(
        name,
        move || *field(&mut ui.settings.get()),
        move || {
            change(ui, |s| {
                let enabled = field(s);
                *enabled = !*enabled;
            })
        },
    )
}

pub(super) fn segment<T: Copy + PartialEq + 'static, const N: usize>(
    ui: Ui,
    name: &'static str,
    values: [(T, &'static str); N],
    field: fn(&mut Settings) -> &mut T,
) -> View {
    choices(
        name,
        values,
        move || *field(&mut ui.settings.get()),
        move |value| change(ui, |s| *field(s) = value),
    )
}

pub(super) fn choices<T: Copy + PartialEq + 'static, const N: usize>(
    name: &'static str,
    values: [(T, &'static str); N],
    current: impl Fn() -> T + Copy + 'static,
    apply: impl Fn(T) + Copy + 'static,
) -> View {
    let mut choices = view().flex_row().p(px(2.)).rounded(px(7.)).bg(paint(BASE));
    for (value, label) in values {
        let selected = move || current() == value;
        choices = choices.child(
            view()
                .px(px(9.))
                .min_h(px(25.))
                .justify_center()
                .rounded(px(5.))
                .bg(move || ink(if selected() { ACTIVE } else { BASE }))
                .label(format!("{name} · {label}"))
                .cursor_pointer()
                .hover(|s| s.opacity(0.78))
                .on_press(move || apply(value))
                .child(
                    text(label)
                        .text_size(px(12.))
                        .text_color(move || ink(if selected() { ACCENT } else { TEXT })),
                ),
        );
    }
    row(name).child(choices)
}

pub(super) fn step(
    ui: Ui,
    name: &'static str,
    unit: &'static str,
    range: (u8, u8, u8),
    field: fn(&mut Settings) -> &mut u8,
) -> View {
    counter(
        name,
        unit,
        range,
        move || *field(&mut ui.settings.get()),
        move |new| change(ui, |s| *field(s) = new),
    )
}

pub(super) fn counter(
    name: &'static str,
    unit: &'static str,
    range: (u8, u8, u8),
    value: impl Fn() -> u8 + Copy + 'static,
    set: impl Fn(u8) + Copy + 'static,
) -> View {
    let (low, high, step) = range;
    let adjust = move |raise| {
        let current = value().clamp(low, high);
        let updated = if raise {
            current.saturating_add(step)
        } else {
            current.saturating_sub(step)
        };
        set(updated.clamp(low, high))
    };
    stepper(
        name,
        move || format!("{}{unit}", value().clamp(low, high)),
        adjust,
    )
}

pub(super) fn stepper(
    name: &'static str,
    display: impl Fn() -> String + 'static,
    adjust: impl Fn(bool) + Copy + 'static,
) -> View {
    let button = move |icon_name, desc, up| {
        view()
            .w(px(27.))
            .h(px(26.))
            .rounded(px(6.))
            .label(format!("{desc} {name}"))
            .bg(paint(BASE))
            .cursor_pointer()
            .hover(|s| s.bg(paint(HOVER)))
            .items_center()
            .justify_center()
            .on_press(move || adjust(up))
            .child(icon(icon_name, TEXT, 15.))
    };
    row(name)
        .child(button("Minus", "Decrease", false))
        .child(
            view()
                .w(px(59.))
                .items_center()
                .child(text(display).text_size(px(12.)).text_color(paint(TEXT))),
        )
        .child(button("Plus", "Increase", true))
}
