mod layer;
mod widget;
use crate::{
    controls::*,
    state::{Panel, Ui},
};
use layer::Handles;
use mpx::rex::workspace::Dialog as WorkspaceDialog;
use mpx::rex::workspace::{Divider, Edit, Pane};
use nsh_base::resize_handle;
use nsh_core::geometry::{Axis, Bounds, Points};
use nsh_core::prelude::*;
use widget::pane;

/// A native reference has no ownership of the widget. Read its local
/// scrollback and OSC 8 destinations only on an explicit user request.
pub struct Focused {
    id: String,
    generation: u64,
    model: std::rc::Weak<std::cell::RefCell<mpx::rex::workspace::TerminalView>>,
}

impl Focused {
    pub fn snapshot(&self, ui: Ui, links: bool) -> Option<String> {
        if ui.generation.get_untracked() != self.generation
            || ui.block().as_deref() != Some(self.id.as_str())
            || !ui.connected()
        {
            return None;
        }
        use mpx::vt::capture::{CaptureLine, CaptureSpec, capture_text};
        let model = self.model.upgrade()?;
        let terminal = model.borrow();
        if links {
            return Some(terminal.link_history());
        }
        let spec = CaptureSpec {
            start: Some(CaptureLine::First),
            ..Default::default()
        };
        Some(capture_text(terminal.screen().grid(), &spec))
    }
}

#[derive(Clone, PartialEq)]
struct Placement {
    generation: u64,
    session: String,
    pane: Pane,
}

// Keep split handles above their own terminals and below the next layer.
fn depth(layer: Option<usize>) -> i32 {
    layer.map_or(0, |i| 4 * (i as i32 + 1))
}

pub fn surface(ui: Ui) -> impl IntoElement {
    let extent = signal((0f32, 0f32));
    let handles = Handles::new(extent.read_only());
    view()
        .on_layout(move |b: &Bounds<Points>| extent.set((b.size.width.0, b.size.height.0)))
        .flex_1()
        .min_h(px(0.))
        .relative()
        .overflow_hidden()
        .bg(paint(BASE))
        .child(each(
            move || {
                let generation = ui.generation.get();
                ui.board.with(|board| {
                    board
                        .panes
                        .iter()
                        .map(|p| Placement {
                            generation,
                            session: board.identity.session.clone(),
                            pane: p.clone(),
                        })
                        .collect::<Vec<_>>()
                })
            },
            |t: &Placement| (t.generation, t.session.clone(), t.pane.item.id.clone()),
            move |t, _| pane(ui, t, handles),
        ))
        .child(each(
            move || ui.board.with(|b| b.dividers.clone()),
            |d: &Divider| (d.id.clone(), d.horizontal),
            move |d, _| divider(ui, d, extent.read_only()),
        ))
        .child(handles.outline())
        .child(when(
            move || ui.board.with(|b| b.panes.is_empty()),
            move || empty(ui),
        ))
}

fn divider(
    ui: Ui,
    current: ReadSignal<Divider>,
    extent: ReadSignal<(f32, f32)>,
) -> impl IntoElement {
    let horizontal = current.get_untracked().horizontal;
    let axis = if horizontal {
        Axis::Horizontal
    } else {
        Axis::Vertical
    };
    let start = signal(None::<Divider>);
    let preview = signal(None::<f32>);
    let line = move |i| {
        current.with(|d| Length::from(relative(d.line(preview.get().unwrap_or(d.ratio))[i])))
    };
    let moved = move |by: &Points| {
        let d = start.get_untracked()?;
        if current.get_untracked() != d || !untracked(|| ui.connected()) {
            return None;
        }
        let (width, height) = extent.get_untracked();
        let [x, y, ..] = d.line(d.ratio);
        Some(d.ratio_at(x + by.0 / width, y + by.0 / height))
    };
    view()
        .absolute()
        .z_index(move || current.with(|d| depth(d.layer) + 1))
        .left(move || line(0))
        .top(move || line(1))
        .w(move || line(2))
        .h(move || line(3))
        .child(
            resize_handle()
                .axis(axis)
                .accessibility_label("Resize panes")
                .on_drag_start(move || start.set(Some(current.get_untracked())))
                .on_drag_move(move |by: &Points| preview.set(moved(by)))
                .on_drag_end(move |by: &Points| {
                    if let Some(ratio) = moved(by) {
                        ui.submit(Edit::Resize(&current.get_untracked(), ratio));
                    }
                    start.set(None);
                    preview.set(None);
                }),
        )
}

fn empty(ui: Ui) -> impl IntoElement {
    let has_session = move || ui.board.with(|b| !b.identity.session.is_empty());
    let minimized = move || {
        ui.board
            .with(|b| b.layers.iter().rev().find(|l| l.minimized).cloned())
    };
    view()
        .flex_1()
        .justify_center()
        .items_center()
        .gap(px(12.))
        .child(
            view()
                .w(px(60.))
                .h(px(60.))
                .rounded(px(16.))
                .bg(paint(ACTIVE))
                .items_center()
                .justify_center()
                .child(icon("Terminal", ACCENT, 36.)),
        )
        .child(
            text(move || {
                if !ui.pending.get().is_empty() {
                    format!("Connecting to {}", ui.pending.get())
                } else if ui.host.get().is_empty() {
                    "Choose a host".into()
                } else if !ui.connected() {
                    "Disconnected".into()
                } else if minimized().is_some() {
                    "All panes minimized".into()
                } else if has_session() {
                    "No open windows".into()
                } else {
                    "Open a terminal".into()
                }
            })
            .text_color(paint(TEXT))
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(22.)),
        )
        .child(
            text(move || {
                if ui.host.get().is_empty() {
                    "Choose Local or a saved host in the sidebar."
                } else if minimized().is_some() {
                    "Restore a floating terminal or choose one in Quick switch."
                } else if has_session() {
                    "Create a window in this session."
                } else {
                    "Choose a session or start a new one."
                }
            })
            .text_color(paint(MUTED))
            .text_size(px(14.)),
        )
        .child(when(
            move || ui.pending.get().is_empty(),
            move || {
                view()
                    .flex_row()
                    .mt(px(10.))
                    .gap(px(10.))
                    .child(button("Add host", false, move || ui.open(Panel::AddHost)))
                    .child(dynamic(move || {
                        if ui.host.get().is_empty() {
                            button("Find sessions", true, move || ui.open(Panel::Sessions))
                                .into_element()
                        } else if !ui.connected() {
                            button("Reconnect", true, move || {
                                ui.connect(ui.host.get_untracked(), true)
                            })
                            .into_element()
                        } else if let Some(layer) = minimized() {
                            button("Restore terminal", true, move || {
                                ui.submit(Edit::Restore(&layer.id))
                            })
                            .into_element()
                        } else if has_session() {
                            button("New window", true, move || {
                                ui.open(Panel::Ask(WorkspaceDialog::NewWindow))
                            })
                            .into_element()
                        } else {
                            button("New session", true, move || {
                                ui.open(Panel::Ask(WorkspaceDialog::NewSession))
                            })
                            .into_element()
                        }
                    }))
            },
        ))
}
