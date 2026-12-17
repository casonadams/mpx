use super::*;

pub(super) fn toolbar(ui: Ui, horizontal: bool) -> impl IntoElement {
    let behavior = move || ui.interface().toolbar;
    let always = move || behavior() == Visibility::Always;
    let hovered = signal(false);
    let shown = move || {
        always() || ui.peek_toolbar.get() != 0 || (behavior() == Visibility::Hover && hovered.get())
    };
    // Revealing a hidden toolbar never takes rows away from a running PTY.
    view()
        .h(move || px(if always() { 44. } else { 0. }))
        .relative()
        .z_index(2048)
        .child(
            view()
                .absolute()
                .left(px(0.))
                .top(px(0.))
                .right(px(0.))
                .h(move || {
                    px(if shown() {
                        44.
                    } else if behavior() == Visibility::Hover {
                        5.
                    } else {
                        0.
                    })
                })
                .on_mouse_enter(move |_: &MouseEvent| hovered.set(true))
                .on_mouse_leave(move |_: &MouseEvent| hovered.set(false))
                .child(when(shown, move || bar(ui, horizontal))),
        )
}

fn bar(ui: Ui, horizontal: bool) -> impl IntoElement {
    let width = signal(0.);
    let full = move || !horizontal || width.get() >= 610.;
    let controls = move || {
        view()
            .flex_row()
            .items_center()
            .gap(px(2.))
            .child(when(full, move || {
                action("Activity", "Toggle activity", move || ui.toggle_activity())
            }))
            .child(action("Command", "Command palette", move || {
                ui.open(Panel::Palette)
            }))
            .child(action("Plus", "New tab", move || ui.new_tab()))
    };
    let mut row = view()
        .on_layout(move |b: &Bounds<Points>| width.set(b.size.width.0))
        .h(px(44.))
        .flex_row()
        .gap(px(5.))
        .items_center()
        .window_drag(true)
        // A toolbar revealed over the terminal needs an opaque surface.
        .bg(move || {
            ink(SIDEBAR).alpha(if ui.interface().toolbar == Visibility::Always {
                0.
            } else {
                1.
            })
        })
        .pl(move || px(desktop::title_bar().left.0 + 7.))
        .pr(move || px(desktop::title_bar().right.0 + 7.))
        .child(action("Sidebar", "Toggle sidebar", move || {
            ui.toggle_sidebar()
        }));
    if horizontal {
        row = row
            .child(session(ui))
            .child(tabs::strip(ui))
            .child(when(
                move || width.get() >= 900.,
                move || view().pl(px(8.)).child(dimensions(ui)),
            ))
            .child(when(full, move || {
                action("Settings", "Settings", move || {
                    ui.open(Panel::Settings(crate::theme::Page::Interface))
                })
            }));
    } else {
        row = row.child(view().flex_1());
    }
    row.child(controls())
}

fn session(ui: Ui) -> impl IntoElement {
    view()
        .max_w(px(174.))
        .min_w(px(76.))
        .h(px(36.))
        .flex_row()
        .items_center()
        .gap(px(7.))
        .px(px(9.))
        .rounded(px(12.))
        .label("Change session")
        .cursor_pointer()
        .hover(|s| s.bg(paint(HOVER)))
        .on_press(move || ui.open(Panel::Switch))
        .child(dynamic(move || {
            if ui.host.get() == "Local" {
                icon("Computer", MUTED, 16.).into_element()
            } else {
                icon("Host", MUTED, 16.).into_element()
            }
        }))
        .child(
            view()
                .min_w(px(0.))
                .max_w(px(110.))
                .child(
                    text(move || {
                        ui.board.with(|b| {
                            b.selected()
                                .map_or_else(|| "Sessions".into(), |s| s.label.clone())
                        })
                    })
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(paint(TEXT))
                    .text_size(px(13.))
                    .number_of_lines(1),
                )
                .child(
                    text(move || ui.host.get())
                        .text_size(px(11.))
                        .text_color(paint(MUTED))
                        .number_of_lines(1),
                ),
        )
        .child(icon("Down", MUTED, 12.))
}
