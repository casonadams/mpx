mod layer;
mod notice;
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
    anchor: Signal<Option<usize>>,
    restart: Signal<u64>,
    id: String,
    generation: u64,
    model: std::rc::Weak<std::cell::RefCell<mpx::rex::workspace::TerminalView>>,
}

impl Focused {
    fn model(&self, ui: Ui) -> Option<crate::emulator::Model> {
        if ui.generation.get_untracked() != self.generation
            || ui.block().as_deref() != Some(self.id.as_str())
            || !ui.connected()
        {
            return None;
        }
        self.model.upgrade()
    }

    pub fn links(&self, ui: Ui) -> Option<String> {
        Some(self.model(ui)?.borrow().link_history())
    }

    pub fn previews(&self, ui: Ui) -> Option<String> {
        let model = self.model(ui)?;
        let terminal = model.borrow();
        let viewport = terminal.viewport();
        let grid = terminal.screen().grid();
        let live = grid.history_len() + usize::from(viewport.first);
        let top = self
            .anchor
            .get_untracked()
            .map_or(live, |row| grid.abs_at(row).unwrap_or(0).min(live));
        let local = ui.board.with_untracked(|b| b.local_listener.is_some());
        Some(
            crate::review::preview::targets(grid, top, viewport.rows, viewport.cols, local)
                .join("\n"),
        )
    }

    pub fn paste(&self, ui: Ui, text: &str) -> Option<String> {
        let model = self.model(ui)?;
        let modes = model.borrow().screen().modes();
        let data = mpx::keys::terminal_paste(text, &modes);
        self.anchor.set(None);
        String::from_utf8(data).ok()
    }

    pub fn resume(&self, ui: Ui) {
        if self.model(ui).is_some() {
            self.anchor.set(None);
        }
    }

    pub fn scroll(&self, ui: Ui, step: Scroll) {
        let Some(model) = self.model(ui) else { return };
        let terminal = model.borrow();
        let viewport = terminal.viewport();
        let grid = terminal.screen().grid();
        let bottom = grid.history_len() + usize::from(viewport.first);
        let height = viewport.lines - bottom;
        let old = self.anchor.get_untracked();
        let top = old.map_or(bottom, |row| grid.abs_at(row).unwrap_or(0));
        let position = match step {
            Scroll::Top => 0,
            Scroll::Bottom => bottom,
            Scroll::Page(false) => top.saturating_sub(height),
            Scroll::Page(true) => top + height,
            Scroll::Prompt(forward) => {
                let mut marks = grid.shell_marks(mpx::vt::grid::ShellMark::Prompt);
                if forward {
                    marks.find(|&row| row > top).unwrap_or(bottom)
                } else {
                    marks.filter(|&row| row < top).last().unwrap_or(top)
                }
            }
        };
        let anchor = (position < bottom).then(|| grid.row_at(position));
        drop(terminal);
        self.anchor.set(anchor);
        // A native trackpad scroll can leave the bottom-aligned list
        // above its end. Reset its position for explicit boundary keys.
        if matches!(step, Scroll::Bottom | Scroll::Top) {
            self.restart.update(|n| *n += 1);
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Scroll {
    Page(bool),
    Top,
    Bottom,
    Prompt(bool),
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
    let extent = ui.surface_size;
    let handles = Handles::new(extent.read_only());
    view()
        .on_layout(move |b: &Bounds<Points>| extent.set((b.size.width.0, b.size.height.0)))
        .flex_1()
        .min_h(px(0.))
        .relative()
        .overflow_hidden()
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
        .child(layer::minimized(ui))
        .child(notice::overlay(ui))
        .child(when(
            move || ui.shortcut.with(|s| s.active()) && ui.settings.with(|s| s.terminal.hints),
            move || key_hint(ui),
        ))
        .child(when(
            move || ui.board.with(|b| b.panes.is_empty()),
            move || empty(ui),
        ))
}

fn key_hint(ui: Ui) -> impl IntoElement {
    view()
        .absolute()
        .z_index(1026)
        .top(px(9.))
        .left(px(12.))
        .max_w(relative(0.9))
        .bg(paint(RAISED))
        .px(px(11.))
        .py(px(6.))
        .rounded(px(7.))
        .border_1()
        .border_color(paint(LINE))
        .pointer_events(nsh_core::PointerEvents::None)
        .child(
            text(move || {
                let chord = ui.shortcut.get();
                let choices = ui.board.with(|b| b.shortcuts.keys(&chord));
                let keys = choices.into_iter().take(12).collect::<Vec<_>>().join("   ");
                format!("{}   →   {keys}", chord.label())
            })
            .number_of_lines(1)
            .text_color(paint(TEXT))
            .text_size(px(12.)),
        )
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
                    "No open tabs".into()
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
                    "Restore a floating terminal or choose one in the command palette."
                } else if has_session() {
                    "Create a tab in this session."
                } else {
                    "Choose a session or start a new one."
                }
            })
            .text_color(paint(MUTED))
            .text_size(px(14.)),
        )
        .child(when(
            move || !ui.pending.get().is_empty(),
            move || button("Cancel connection", false, move || ui.cancel_connection()),
        ))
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
                            button("New tab", true, move || ui.new_tab()).into_element()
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
