//! A layer can span several panes. Preview its outer boundary, preserving
//! terminal dimensions until the user finishes the drag.
use super::{Placement, Ui};
use crate::controls::{ACCENT, HOVER, MUTED, icon, paint};
use mpx::rex::workspace::{Edit, Layer};
use nsh_core::{Cursor, PointerEvents, prelude::*};

#[derive(Clone, Copy)]
pub(super) struct Handles {
    extent: ReadSignal<(f32, f32)>,
    preview: Signal<Option<[f32; 4]>>,
}

impl Handles {
    pub(super) fn new(extent: ReadSignal<(f32, f32)>) -> Self {
        Self {
            extent,
            preview: signal(None),
        }
    }

    pub(super) fn outline(self) -> impl IntoElement {
        let at = move |i| Length::from(relative(self.preview.get().map_or(0., |r| r[i])));
        when(
            move || self.preview.get().is_some(),
            move || {
                view()
                    .absolute()
                    .pointer_events(PointerEvents::None)
                    .z_index(1024)
                    .left(move || at(0))
                    .top(move || at(1))
                    .w(move || at(2))
                    .h(move || at(3))
                    .rounded(px(6.))
                    .border_2()
                    .border_color(paint(ACCENT))
            },
        )
    }

    pub(super) fn grip(
        self,
        ui: Ui,
        current: ReadSignal<Placement>,
        resize: bool,
    ) -> impl IntoElement {
        let layer = move || {
            current.with(|p| {
                let i = p.pane.layer?;
                ui.board.with(|b| {
                    let layer = b.layers.get(i)?;
                    if layer.zoomed || layer.minimized {
                        return None;
                    }
                    if resize {
                        let [x, y, w, h] = p.pane.rect;
                        let [a, b, c, d] = layer.rect;
                        // A split layer has just one bottom-right corner.
                        if ((x + w) - (a + c)).abs() > 0.0001 || ((y + h) - (b + d)).abs() > 0.0001
                        {
                            return None;
                        }
                    }
                    Some(layer.clone())
                })
            })
        };
        when(
            move || layer().is_some(),
            move || {
                let start = stored(None::<(Layer, (f32, f32))>);
                let moved = move |e: &ResponderEvent| {
                    let (from, (width, height)) = start.with(|v| v.clone())?;
                    if !untracked(|| ui.connected())
                        || untracked(layer).as_ref() != Some(&from)
                        || self.extent.get_untracked() != (width, height)
                        || width <= 0.
                        || height <= 0.
                    {
                        return None;
                    }
                    let by = e.gesture.delta;
                    let rect = from.drag([by.x.0 / width, by.y.0 / height], resize);
                    (rect != from.rect).then_some((from.id, rect))
                };
                let control = if resize {
                    view()
                        .absolute()
                        .right(px(3.))
                        .bottom(px(3.))
                        .w(px(16.))
                        .h(px(16.))
                        .cursor(Cursor::NwseResize)
                        .label("Resize floating layer")
                        .child(icon("Resize", MUTED, 15.))
                } else {
                    view()
                        .w(px(22.))
                        .h(px(25.))
                        .cursor(Cursor::Grab)
                        .label("Move floating layer")
                        .child(icon("Move", MUTED, 16.))
                };
                control
                    .items_center()
                    .justify_center()
                    .rounded(px(4.))
                    .hover(|s| s.bg(paint(HOVER)))
                    .claim_touches(TouchClaim::on_start())
                    .keep_touches(true)
                    .on_responder_grant(move |_: &ResponderEvent| {
                        start.replace(untracked(layer).map(|l| (l, self.extent.get_untracked())));
                    })
                    .on_responder_move(move |e: &ResponderEvent| {
                        self.preview.set(moved(e).map(|(_, r)| r));
                    })
                    .on_responder_release(move |e: &ResponderEvent| {
                        self.preview.set(None);
                        if let Some((id, rect)) = moved(e) {
                            ui.submit(Edit::Bounds(&id, rect));
                        }
                        start.replace(None);
                    })
                    .on_responder_terminate(move |_: &ResponderEvent| {
                        self.preview.set(None);
                        start.replace(None);
                    })
            },
        )
    }
}

/// Keep minimized layers available without mounting a terminal or
/// changing the size of the tiled layout under them.
pub(super) fn minimized(ui: Ui) -> impl IntoElement {
    use crate::controls::{LINE, RAISED, TEXT};
    use crate::theme::Corner::*;
    let minimized = computed(move || {
        ui.board.with(|b| {
            b.layers
                .iter()
                .filter(|l| l.minimized)
                .cloned()
                .collect::<Vec<_>>()
        })
    });
    when(
        move || !minimized.with(Vec::is_empty),
        move || {
            dynamic(move || {
                let corner = ui.settings.with(|s| s.interface.minimized);
                let row = view().absolute().z_index(1025).h(px(30.)).w(move || {
                    px((minimized.with(Vec::len) as f32 * 135.)
                        .min((ui.surface_size.get().0 - 20.).max(0.)))
                });
                let row = match corner {
                    TopLeft | BottomLeft => row.left(px(10.)),
                    TopRight | BottomRight => row.right(px(10.)),
                };
                let row = match corner {
                    TopLeft | TopRight => row.top(px(9.)),
                    BottomLeft | BottomRight => row.bottom(px(9.)),
                };
                row.child(scroll().horizontal().flex_1().child(
                    view().flex_row().gap(px(5.)).child(each(
                        move || minimized.get(),
                        |l: &Layer| l.id.clone(),
                        move |layer, _| {
                            view()
                                .h(px(30.))
                                .w(px(130.))
                                .rounded(px(9.))
                                .bg(paint(RAISED))
                                .label(move || format!("Restore {}", layer.get().label))
                                .flex_row()
                                .items_center()
                                .gap(px(6.))
                                .px(px(9.))
                                .border_1()
                                .border_color(paint(LINE))
                                .hover(|s| s.bg(paint(HOVER)))
                                .cursor_pointer()
                                .child(icon("Restore", ACCENT, 14.))
                                .child(
                                    text(move || layer.get().label)
                                        .flex_1()
                                        .text_color(paint(TEXT))
                                        .text_size(px(12.))
                                        .number_of_lines(1),
                                )
                                .on_press(move || {
                                    let id = layer.get_untracked().id;
                                    if ui.board.with_untracked(|b| {
                                        b.layers.iter().any(|l| l.id == id && l.minimized)
                                    }) {
                                        ui.submit(Edit::Restore(&id))
                                    }
                                })
                        },
                    )),
                ))
            })
        },
    )
}
