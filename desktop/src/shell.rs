//! Keep the pane surface mounted while the user moves the toolbar.
//! Only the lightweight views on either side are replaced.
pub(crate) mod activity;
mod sidebar;
mod tabs;
mod toolbar;

use crate::{
    controls::*,
    panes,
    state::{Panel, Ui},
    theme::{Layout, Visibility},
};
use mpx::rex::workspace::{Dialog, Item};
use nsh_core::{element::desktop, prelude::*};
use sidebar::sidebar;
use toolbar::toolbar;

pub(crate) const TOOLBAR_HEIGHT: f32 = 38.;

pub fn shell(ui: Ui) -> impl IntoElement {
    chrome(ui);
    let wide = move || ui.side();
    let edge = move |side| when(move || wide() == side, move || sidebar(ui, side));
    let swipe = stored(crate::pointer::Swipe::default());
    view()
        .test_id(if ui.quick {
            "quick-surface"
        } else {
            "workspace-surface"
        })
        .flex_1()
        .on_wheel(move |event: &WheelEvent| swipe.with(|state| state.handle(ui, event)))
        // Leave a stronger tint under small sidebar labels than under
        // the terminal. The system material can be nearly white or black.
        .bg(move || ink(SIDEBAR).alpha(1. - ui.interface().transparency() * 0.4))
        .text_color(paint(TEXT))
        .text_size(px(13.))
        .child(
            view()
                .flex_1()
                .flex_row()
                .min_h(px(0.))
                .child(edge(Layout::Left))
                .child(
                    view()
                        .flex_1()
                        .min_w(px(0.))
                        .min_h(px(0.))
                        .relative()
                        .child(when(
                            move || wide() == Layout::Top,
                            move || toolbar(ui, true),
                        ))
                        .child(when(
                            move || !ui.error.get().is_empty(),
                            move || error_banner(ui),
                        ))
                        .child(when(
                            move || {
                                !ui.pending.get().is_empty()
                                    && ui.board.with(|b| !b.panes.is_empty())
                            },
                            move || connecting(ui),
                        ))
                        .child(
                            view()
                                .flex_1()
                                .min_h(px(0.))
                                .p(move || px(if ui.interface().compact { 0. } else { 4. }))
                                .child(panes::surface(ui)),
                        ),
                )
                .child(edge(Layout::Right)),
        )
}

fn chrome(ui: Ui) {
    use nsh_core::desktop::{TitleBarOptions, TitleBarStyle, WindowAttributes};
    let window = desktop::current_window();
    let custom = computed(move || {
        apple_keys() && ui.side() != Layout::Right && ui.interface().toolbar == Visibility::Always
    });
    let glass = computed(move || ui.interface().glass);
    let title = computed(move || {
        ui.board.with(|b| match b.selected() {
            Some(session) => format!("{} — {} — mpx", session.label, ui.host.get()),
            None => "mpx".into(),
        })
    });
    effect(move || {
        let mut attrs = WindowAttributes::default();
        attrs.title = Some(title.get());
        if apple_keys() {
            use nsh_core::desktop::Backdrop;
            attrs.backdrop = Some(if glass.get() {
                Backdrop::Sidebar
            } else {
                Backdrop::None
            });
        }
        let mut bar = TitleBarOptions::default();
        if custom.get() {
            bar.style = TitleBarStyle::Hidden;
            bar.height = Some(px(TOOLBAR_HEIGHT));
        }
        attrs.title_bar = Some(bar);
        window.set(attrs);
    });
}

fn dimensions(ui: Ui) -> impl IntoElement {
    text(move || {
        let (cols, rows) = ui.dimensions.get();
        if !ui.settings.with(|s| s.interface.show_dimensions)
            || ui.board.with(|b| b.panes.is_empty())
            || cols == 0
        {
            String::new()
        } else {
            format!("{cols} × {rows}")
        }
    })
    .text_size(px(11.))
    .text_color(paint(MUTED))
    .number_of_lines(1)
}

fn connecting(ui: Ui) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .gap(px(10.))
        .px(px(12.))
        .py(px(5.))
        .bg(paint(RAISED))
        .child(
            text(move || format!("Connecting to {}…", ui.pending.get()))
                .text_color(paint(MUTED))
                .flex_1(),
        )
        .child(action("Close", "Cancel connection", move || {
            ui.cancel_connection()
        }))
}

fn error_banner(ui: Ui) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .gap(px(10.))
        .px(px(12.))
        .py(px(5.))
        .bg(paint(RAISED))
        .child(
            text(move || ui.error.get())
                .text_size(px(13.))
                .text_color(paint(DANGER))
                .flex_1(),
        )
        .child(when(
            move || !ui.connected() && !ui.host.get().is_empty(),
            move || {
                button("Reconnect", false, move || {
                    ui.connect(ui.host.get_untracked(), true)
                })
            },
        ))
        .child(action("Close", "Dismiss error", move || {
            ui.error.set(String::new())
        }))
}
