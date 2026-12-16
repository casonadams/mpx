//! One NSH terminal and subscription per keyed pane. Layout edits can
//! move a pane without interrupting its input or discarding its history.
use super::{Focused, Handles, Panel, Placement, Ui, WorkspaceDialog, depth};
use crate::{controls::*, emulator, pointer::Metrics};
use mpx::{
    keys::{MouseEvent, MouseEventKind, MouseTracking, TermModes, terminal_data},
    rex::{
        Error,
        workspace::{Command, Edit, FocusReport, Frame, Output},
    },
    vt::CursorShape,
};
use nsh_base::{Terminal, TerminalApi, TerminalEvent, terminal};
use nsh_core::{
    geometry::{Bounds, Points},
    prelude::*,
};
use std::time::Duration;

type Cursor = (CursorShape, Option<[u8; 3]>);

#[derive(Clone, Copy)]
struct TerminalPane {
    ui: Ui,
    at: ReadSignal<Placement>,
    reference: ComponentRef<Terminal>,
    model: Stored<emulator::Model>,
    title: Signal<String>,
    layout: Signal<Metrics>,
    modes: Signal<TermModes>,
    cursor: Signal<Cursor>,
    failed: Signal<bool>,
}

pub(super) fn pane(ui: Ui, at: ReadSignal<Placement>, handles: Handles) -> impl IntoElement {
    let pending = emulator::Pending::default();
    let mounted = TerminalPane {
        ui,
        at,
        reference: component_ref(),
        model: stored(pending.model.clone()),
        title: signal(String::new()),
        layout: signal(Metrics::default()),
        modes: signal(TermModes::default()),
        cursor: signal((CursorShape::Default, None)),
        failed: signal(false),
    };
    provide_context(emulator::factory(pending.clone()));
    mounted.listen(pending);
    mounted.observe();
    mounted.render(handles)
}

impl TerminalPane {
    fn alive(self) -> bool {
        self.ui.connected()
            && !self.failed.get()
            && self.at.with(|p| p.generation) == self.ui.generation.get()
    }

    fn focused(self) -> bool {
        self.at.with(|p| p.pane.focused)
    }

    fn focus(self) {
        if self.alive() && !self.focused() {
            self.at
                .with_untracked(|p| self.ui.submit(Edit::FocusPane(&p.pane.item.id)));
        }
    }

    fn tracking(self) -> bool {
        !self.ui.local_mouse.get()
            && self.modes.get().mouse_tracking != MouseTracking::None
            && self.alive()
    }

    fn pointer(self, e: MouseEvent) {
        if self.ui.panel.get_untracked() != Panel::None || !untracked(|| self.tracking()) {
            return;
        }
        if matches!(e.kind, MouseEventKind::Down(_)) {
            self.focus();
            if let Some(api) = self.reference.api::<TerminalApi>() {
                api.focus()
            }
        }
        let cmd = self.at.with_untracked(|p| {
            Command::pointer(&p.session, &p.pane.item.id, &self.modes.get_untracked(), e)
        });
        if let Some(cmd) = cmd {
            self.ui.try_send(|s| s.send(cmd))
        }
    }

    fn input(self, data: &str) {
        if self.ui.panel.get_untracked() != Panel::None || !untracked(|| self.alive()) {
            return;
        }
        self.focus();
        let text = terminal_data(data, &self.modes.get_untracked());
        if !text.is_empty() {
            self.at.with_untracked(|p| {
                self.ui
                    .try_send(|s| s.input(&p.session, &p.pane.item.id, &text))
            });
        }
    }

    fn listen(self, pending: emulator::Pending) {
        let Some(sender) = self.ui.sender.get_untracked() else {
            return;
        };
        let output = self
            .at
            .with_untracked(|p| sender.watch(&p.session, &p.pane.item.id));
        spawn(async move {
            let result = match output {
                Ok(mut out) => self.pump(&mut out, pending).await,
                Err(e) => Err(e),
            };
            if let Err(e) = result
                && untracked(|| self.alive())
            {
                self.ui.error.set(e.to_string());
            }
            self.failed.set(true);
        });
    }

    async fn pump(self, out: &mut Output, pending: emulator::Pending) -> Result<(), Error> {
        // The host may supply a checkpoint before NSH mounts the widget.
        while let Some(first) = out.recv().await {
            let api = loop {
                if !untracked(|| self.alive()) {
                    return Ok(());
                }
                if let Some(api) = self.reference.api::<TerminalApi>() {
                    break api;
                }
                timer(Duration::from_millis(4)).await;
            };
            let full = batch_output(&mut pending.frames.borrow_mut(), first?, out);
            // A single widget invalidation feeds all queued frames in order.
            api.write_bytes(&[]);
            let (modes, cursor) = {
                let view = pending.model.borrow();
                let screen = view.screen();
                (
                    screen.modes(),
                    (screen.grid().cursor_shape, screen.cursor_color()),
                )
            };
            self.modes.set(modes);
            self.cursor.set(cursor);
            if full? {
                timer(Duration::from_millis(2)).await;
            }
        }
        Ok(())
    }

    fn observe(self) {
        effect(move || self.report_size());
        effect(move || self.restore_focus());
        effect(move || self.publish_focus());
        let report = stored(FocusReport::default());
        effect(move || self.report_focus(report));
    }

    // A font or display scale change can affect cell pixels without
    // changing the number of rows or columns reported by the widget.
    fn report_size(self) {
        let Metrics {
            cells: (cols, rows),
            cell: (w, h),
        } = self.layout.get();
        if cols == 0 || rows == 0 || !untracked(|| self.alive()) {
            return;
        }
        let ratio = pixel_ratio();
        let cell = Some(((w * ratio).round() as u16, (h * ratio).round() as u16));
        self.at.with_untracked(|p| {
            self.ui
                .try_send(|s| s.size_with_cell(&p.session, &p.pane.item.id, cols, rows, cell))
        });
    }

    // A cancelled or failed host switch leaves the old pane mounted.
    // Return keyboard focus when the control that was clicked disappears.
    fn restore_focus(self) {
        let should_focus = move || {
            self.focused()
                && self.alive()
                && self.ui.panel.get() == Panel::None
                && self.ui.pending.get().is_empty()
                && self.layout.get().cells != (0, 0)
        };
        if should_focus() {
            // Wait for the input to join the native view tree.
            set_timeout(Duration::from_millis(16), move || {
                if untracked(should_focus)
                    && let Some(api) = self.reference.api::<TerminalApi>()
                {
                    api.focus()
                }
            });
        }
    }

    fn publish_focus(self) {
        if self.focused() {
            self.ui.dimensions.set(self.layout.get().cells);
            self.ui
                .focused_terminal
                .replace(Some(self.at.with_untracked(|p| Focused {
                    id: p.pane.item.id.clone(),
                    generation: p.generation,
                    model: self.model.with(|m| std::rc::Rc::downgrade(m)),
                })));
        }
    }

    fn report_focus(self, report: Stored<FocusReport>) {
        if !self.alive() {
            return;
        }
        let requested = self.modes.get().focus_events;
        let active = requested
            && self.focused()
            && self.ui.panel.get() == Panel::None
            && nsh_core::element::desktop::window_state().is_none_or(|w| w.focused);
        if let Some(command) = self
            .at
            .with(|p| report.with(|r| r.update(&p.session, &p.pane.item.id, requested, active)))
        {
            self.ui.try_send(|s| s.send(command));
        }
    }
}
/// NSH places the cursor over the glyph. Let text show through a block
/// while keeping a thin insertion bar legible on both kinds of background.
fn cursor_style(
    style: nsh_core::element::StyleRefinement,
    cursor: Memo<Cursor>,
    focused: impl Fn() -> bool + 'static,
    cell: (f32, f32),
) -> nsh_core::element::StyleRefinement {
    use mpx::vt::CursorShape::*;
    style
        .w(move || {
            let bar = matches!(cursor.get().0, BlinkingBar | SteadyBar);
            px(if bar { 2. } else { cell.0 })
        })
        .top(move || {
            let line = matches!(cursor.get().0, BlinkingUnderline | SteadyUnderline);
            px(if line { cell.1 - 2. } else { 0. })
        })
        .bg(move || {
            let (shape, ink) = cursor.get();
            let alpha = match shape {
                _ if !focused() => 0.28,
                BlinkingBar | SteadyBar | BlinkingUnderline | SteadyUnderline => 1.,
                _ => 0.63,
            };
            let color = ink.map_or_else(
                || ACCENT(crate::theme::current()),
                |[r, g, b]| u32::from_be_bytes([0, r, g, b]),
            );
            rgb(color).alpha(alpha)
        })
}

/// Limit one UI turn. Deliver every frame preceding a transport error.
fn batch_output(
    batch: &mut Vec<Frame>,
    mut frame: Frame,
    output: &mut Output,
) -> Result<bool, Error> {
    const BUDGET: usize = 128 * 1024;
    let mut used = 0;
    loop {
        used += match &frame {
            Frame::Bytes(bytes) => bytes.len().max(1),
            Frame::Snapshot(_) => BUDGET,
            Frame::Resize(_) => 16,
            Frame::Theme(_) => 16 * 1024,
        };
        batch.push(frame);
        if used >= BUDGET {
            return Ok(true);
        }
        let Ok(next) = output.try_recv() else {
            return Ok(false);
        };
        frame = next?;
    }
}

impl TerminalPane {
    fn caption(self) -> String {
        let label = self.at.with(|p| p.pane.item.label.clone());
        if label == "shell" && !self.title.get().is_empty() {
            self.title.get()
        } else {
            label
        }
    }

    fn heading(self, handles: Handles) -> impl IntoElement {
        let ui = self.ui;
        let label = view()
            .flex_row()
            .items_center()
            .gap(px(7.))
            .flex_1()
            .on_press(move || self.focus())
            .child(when(
                move || self.at.with(|p| p.pane.layer.is_none()),
                || icon("Terminal", MUTED, 14.),
            ))
            .child(
                text(move || self.caption())
                    .text_color(move || ink(if self.focused() { TEXT } else { MUTED }))
                    .text_size(px(12.))
                    .number_of_lines(1),
            );
        view()
            .flex_row()
            .items_center()
            .bg(move || ink(if self.focused() { ACTIVE } else { SIDEBAR }))
            .h(px(31.))
            .px(px(7.))
            .gap(px(6.))
            .child(handles.grip(ui, self.at, false))
            .child(label)
            .child(when(
                move || !self.alive(),
                move || {
                    button("Reconnect", false, move || {
                        ui.connect(ui.host.get_untracked(), true)
                    })
                },
            ))
            .child(when(
                move || self.focused(),
                move || {
                    view()
                        .flex_row()
                        .child(action("Edit", "Rename pane", move || {
                            ui.open(Panel::Ask(WorkspaceDialog::RenamePane))
                        }))
                        .child(action("Zoom", "Toggle zoom", move || ui.zoom()))
                        .child(action("Close", "Close pane", move || {
                            ui.open(Panel::Ask(WorkspaceDialog::ClosePane))
                        }))
                },
            ))
    }

    fn widget(self, font: crate::font::Font) -> impl IntoElement {
        let family = font.stack();
        let cell = crate::pointer::cell_size(&family, font.size);
        let cursor = computed(move || {
            let (shape, color) = self.cursor.get();
            (self.ui.settings.with(|s| s.cursor.resolve(shape)), color)
        });
        terminal()
            .component_ref(&self.reference)
            .cursor_style(move |style| cursor_style(style, cursor, move || self.focused(), cell))
            .flex_1()
            .min_h(px(0.))
            .scrollback(emulator::SCROLLBACK)
            .font_family(family)
            .font_size(px(f32::from(font.size)))
            .line_height(px(cell.1))
            .on_data(move |data: &SharedString| self.input(data))
            .on_title_change(move |s: &SharedString| self.title.set(s.to_string()))
            .on_resize(move |event: &TerminalEvent| {
                if let TerminalEvent::Resize(cols, rows) = event {
                    self.layout.set(Metrics {
                        cells: (*cols, *rows),
                        cell,
                    });
                }
            })
    }

    fn body(self) -> impl IntoElement {
        // The terminal consumes clicks to focus its own text input. Observe
        // that focus change without intercepting selection or mouse reports.
        let body = element_ref();
        body.on_focus_in(move || {
            if self.ui.panel.get_untracked() == Panel::None && !untracked(|| self.tracking()) {
                self.focus();
            }
        });
        let height = signal(0.);
        // NSH bottom-aligns scrollback. Clip the list to whole rows so a
        // fraction of an old line can't peek out above the first live row.
        // Use the same rectangle for the program's mouse hit area.
        let insets = computed(move || {
            let line = crate::pointer::line_height(self.ui.font.with(|f| f.size));
            let h = height.get();
            let spare = if h < line { 0. } else { h % line };
            let top = (spare / 2.).floor();
            (px(top), px(spare - top))
        });
        view()
            .element_ref(&body)
            .flex_1()
            .min_h(px(0.))
            .px(px(4.))
            .on_press(move || self.focus())
            .child(
                view()
                    .flex_1()
                    .min_h(px(0.))
                    .relative()
                    .on_layout(move |b: &Bounds<Points>| height.set(b.size.height.0))
                    .child(
                        view()
                            .absolute()
                            .left(px(0.))
                            .right(px(0.))
                            .top(move || insets.get().0)
                            .bottom(move || insets.get().1)
                            .overflow_hidden()
                            // NSH measures the grid on layout. A font change alone
                            // leaves the bounds fixed, so recreate the measuring
                            // widget while the pane keeps its emulator and stream.
                            .child(dynamic(move || self.widget(self.ui.font.get())))
                            .child(when(
                                move || self.tracking(),
                                move || {
                                    crate::pointer::overlay(self.layout, self.model, move |e| {
                                        self.pointer(e)
                                    })
                                },
                            )),
                    ),
            )
    }

    fn render(self, handles: Handles) -> impl IntoElement {
        let rect = move |i| Length::from(relative(self.at.with(|p| p.pane.rect[i])));
        view()
            .absolute()
            .z_index(move || self.at.with(|p| depth(p.pane.layer)))
            .on_mouse_enter(move |e: &nsh_core::prelude::MouseEvent| {
                if e.pressed_button.is_none()
                    && self.ui.settings.with_untracked(|s| s.focus_follows_mouse)
                    && self.ui.panel.get_untracked() == Panel::None
                    && nsh_core::element::desktop::window_state().is_none_or(|w| w.focused)
                {
                    self.focus();
                }
            })
            .bg(paint(BASE))
            .left(move || rect(0))
            .top(move || rect(1))
            .w(move || rect(2))
            .h(move || rect(3))
            .p(px(2.))
            .overflow_hidden()
            .child(
                view()
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_hidden()
                    .opacity(move || {
                        if !self.focused() && self.ui.settings.with(|s| s.dim_inactive) {
                            0.70f32
                        } else {
                            1.
                        }
                    })
                    .rounded(px(6.))
                    .border_1()
                    .border_color(move || {
                        ink(if self.focused() && self.alive() {
                            ACCENT
                        } else {
                            LINE
                        })
                    })
                    .child(self.heading(handles))
                    .child(self.body()),
            )
            .child(handles.grip(self.ui, self.at, true))
    }
}
