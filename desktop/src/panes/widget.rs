//! One NSH terminal and subscription per keyed pane. Layout edits can
//! move a pane without interrupting its input or discarding its history.
use super::{Focused, Handles, Panel, Placement, Ui, WorkspaceDialog, depth};
use crate::{controls::*, emulator, pointer::Metrics};
use mpx::{
    keys::{MouseEvent, MouseEventKind, MouseTracking, TermModes, terminal_data},
    rex::{
        Error,
        workspace::{Command, Edit, FocusReport, Frame, LayoutAction, Output},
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
    padding: Signal<Option<u32>>,
    colors: Signal<crate::theme::PaneColors>,
    anchor: Signal<Option<usize>>,
    restart: Signal<u64>,
    ui: Ui,
    at: ReadSignal<Placement>,
    reference: ComponentRef<Terminal>,
    has_keyboard: Stored<bool>,
    model: Stored<emulator::Model>,
    title: Signal<String>,
    layout: Signal<Metrics>,
    modes: Signal<TermModes>,
    cursor: Signal<Cursor>,
    failed: Signal<bool>,
    width: Signal<f32>,
}

pub(super) fn pane(ui: Ui, at: ReadSignal<Placement>, handles: Handles) -> impl IntoElement {
    let pending = emulator::Pending::default();
    let mounted = TerminalPane {
        padding: signal(None),
        colors: signal(Default::default()),
        anchor: signal(None),
        restart: signal(0),
        ui,
        at,
        reference: component_ref(),
        has_keyboard: stored(false),
        model: stored(pending.model.clone()),
        title: signal(String::new()),
        layout: signal(Metrics::default()),
        modes: signal(TermModes::default()),
        cursor: signal((CursorShape::Default, None)),
        failed: signal(false),
        width: signal(0.),
    };
    provide_context(emulator::scrolling(pending.clone(), Some(mounted.anchor)));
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
        if self.ui.filtering.get_untracked() {
            self.ui.filter(false);
        }
        if self.alive() && !self.focused() {
            self.at
                .with_untracked(|p| self.ui.submit(Edit::FocusPane(&p.pane.item.id)));
        }
    }

    fn tracking(self) -> bool {
        self.anchor.get().is_none()
            && !self.ui.local_mouse.get()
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
            self.anchor.set(None);
            self.at.with_untracked(|p| {
                self.ui
                    .try_send(|s| s.input(&p.session, &p.pane.item.id, &text))
            });
        }
    }

    // NSH replaces its terminal key bindings after the native focus event.
    // A Return matched in the first frame of a split can otherwise arrive
    // after its handler has gone away, even though the text reached the pane.
    fn bind_enter(self) {
        let ui = self.ui;
        let enabled = computed(move || {
            self.focused()
                && self.alive()
                && ui.panel.get() == Panel::None
                && !ui.filtering.get()
                && !ui.shortcut.with(|state| {
                    state.active() || ui.board.with(|b| b.shortcuts.keys(state).contains("enter"))
                })
        });
        effect(move || {
            if enabled.get() {
                on_key_with(
                    "enter",
                    KeyOptions {
                        when: nsh_core::keymap::When::Always,
                        over_focused: nsh_core::keymap::OverFocused::Always,
                        repeat: true,
                        ..Default::default()
                    },
                    move |_| {
                        self.input("\r");
                        if let Some(api) = self.reference.api::<TerminalApi>() {
                            api.clear_input();
                        }
                    },
                );
            }
        });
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
            let (modes, cursor, colors) = {
                let view = pending.model.borrow();
                let screen = view.screen();
                (
                    screen.modes(),
                    (screen.grid().cursor_shape, screen.cursor_color()),
                    crate::theme::PaneColors::read(screen),
                )
            };
            self.modes.set(modes);
            self.cursor.set(cursor);
            self.colors.set(colors);
            if self
                .ui
                .settings
                .with_untracked(|s| s.interface.fill != crate::theme::Fill::Off)
            {
                untracked(|| self.sync_padding());
            }
            if full? {
                timer(Duration::from_millis(2)).await;
            }
        }
        Ok(())
    }

    fn observe(self) {
        self.bind_enter();
        effect(move || self.sync_padding());
        effect(move || self.report_size());
        effect(move || self.restore_focus());
        effect(move || self.publish_focus());
        effect(move || {
            if self.alive() && self.focused() {
                let pane = self.at.get().pane.item.id;
                let label = self.caption();
                self.ui.tab_title(&pane, label);
            }
        });
        let report = stored(FocusReport::default());
        effect(move || self.report_focus(report));
    }

    fn sync_padding(self) {
        let fill = self.ui.settings.with(|s| s.interface.fill);
        let color = self
            .model
            .with(|m| crate::theme::terminal_colors(|c| c.padding(m.borrow().screen(), fill)));
        self.padding.set(color);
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

    // The selected pane and the native text input can lose focus separately.
    // In particular, opening a window can move focus back to its root without
    // another window activation or a change to the selected pane.
    fn restore_focus(self) {
        self.restart.get();
        let window = nsh_core::element::desktop::current_window();
        let should_focus = move || {
            self.focused()
                && self.alive()
                && window.state().is_none_or(|w| w.focused)
                && self.ui.panel.get() == Panel::None
                && !self.ui.filtering.get()
                && self.ui.pending.get().is_empty()
                && self.layout.get().cells != (0, 0)
        };
        if should_focus() {
            if let Some(api) = self.reference.api::<TerminalApi>() {
                api.focus();
                if self.has_keyboard.get() {
                    return;
                }
            }
            // The API can exist before the native input accepts focus. Try
            // once more after mounting unless focus arrived or moved on.
            spawn(async move {
                nsh_core::element::next_frame().await;
                if !self.has_keyboard.get()
                    && untracked(should_focus)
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
            self.ui.pane_colors.set(self.colors.get());
            self.ui
                .focused_terminal
                .replace(Some(self.at.with_untracked(|p| Focused {
                    anchor: self.anchor,
                    restart: self.restart,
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
            && !self.ui.filtering.get()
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
    pane: TerminalPane,
    visible: Signal<bool>,
    cell: (f32, f32),
) -> nsh_core::element::StyleRefinement {
    use mpx::vt::CursorShape::*;
    let thickness = move || {
        pane.ui
            .settings
            .with(|s| s.terminal.thickness.clamp(1, 5) as f32)
    };
    style
        .rounded(move || {
            px(if pane.ui.settings.with(|s| s.terminal.rounded) {
                2.5
            } else {
                0.
            })
        })
        .w(move || {
            let bar = matches!(cursor.get().0, BlinkingBar | SteadyBar);
            px(if bar { thickness().min(cell.0) } else { cell.0 })
        })
        .top(move || {
            let line = matches!(cursor.get().0, BlinkingUnderline | SteadyUnderline);
            px(if line { cell.1 - thickness() } else { 0. })
        })
        .bg(move || {
            let (shape, ink) = cursor.get();
            let alpha = match shape {
                _ if !pane.focused() => 0.28,
                _ if !visible.get() => 0.,
                BlinkingBar | SteadyBar | BlinkingUnderline | SteadyUnderline => 1.,
                _ => 0.63,
            };
            let color = crate::theme::terminal_colors(|c| {
                ink.filter(|_| c.follow_shell).map_or_else(
                    || c.cursor(c.theme.palette(false)),
                    |[r, g, b]| u32::from_be_bytes([0, r, g, b]),
                )
            });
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
        if label.eq_ignore_ascii_case("shell") {
            let title = self.title.get();
            let generated = self.ui.settings.with(|s| s.terminal.prefer_generated);
            if !generated && !title.trim().is_empty() {
                return title;
            }
            let id = self.at.with(|p| p.pane.item.id.clone());
            if let Some(name) = self
                .ui
                .board
                .with(|b| b.foreground.get(&id).map(|f| f.name.clone()))
                .filter(|n| !n.trim().is_empty())
            {
                return name;
            }
            if !title.trim().is_empty() {
                return title;
            }
        }
        label
    }

    fn heading(self, handles: Handles) -> impl IntoElement {
        use crate::theme::Visibility;
        let mode = move || self.ui.settings.with(|s| s.interface.headers);
        let hovering = signal(false);
        let visible = move || {
            mode() == Visibility::Always
                || (mode() == Visibility::Hover && hovering.get())
                || (self.focused() && self.ui.peek_header.get() != 0)
        };
        let height = move || {
            if self.ui.interface().compact {
                28.
            } else {
                34.
            }
        };
        view()
            .relative()
            .z_index(2)
            .h(move || {
                px(if mode() == Visibility::Always {
                    height()
                } else {
                    0.
                })
            })
            .child(
                view()
                    .absolute()
                    .left(px(0.))
                    .right(px(0.))
                    .top(px(0.))
                    .h(move || {
                        px(if visible() {
                            height()
                        } else if mode() == Visibility::Hover {
                            4.
                        } else {
                            0.
                        })
                    })
                    .on_mouse_enter(move |_: &nsh_core::prelude::MouseEvent| hovering.set(true))
                    .on_mouse_leave(move |_: &nsh_core::prelude::MouseEvent| hovering.set(false))
                    .child(when(visible, move || {
                        self.header_content(handles, hovering)
                    })),
            )
    }

    fn header_content(self, handles: Handles, hovering: Signal<bool>) -> impl IntoElement {
        let ui = self.ui;
        let background = move || {
            if ui.settings.with(|s| s.interface.include_header) {
                self.padding.get()
            } else {
                None
            }
        };
        view()
            .flex_row()
            .h_full()
            .items_center()
            .bg(move || background().map_or_else(|| ink(BASE), rgb))
            .on_context_menu(move |event: &ContextMenuEvent| self.menu(Some(event)))
            .px(px(6.))
            .gap(px(3.))
            .child(handles.grip(ui, self.at, false))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .pl(px(3.))
                    .gap(px(6.))
                    .flex_1()
                    .min_w(px(0.))
                    .h_full()
                    .overflow_hidden()
                    .cursor_pointer()
                    .on_press(move || self.focus())
                    .child(when(
                        move || self.at.with(|p| p.pane.layer.is_none()),
                        move || {
                            dynamic(move || {
                                program(
                                    &self.caption(),
                                    false,
                                    self.focused(),
                                    ui.settings.with(|s| s.interface),
                                )
                            })
                        },
                    ))
                    .child(
                        text(move || self.caption())
                            .text_color(move || {
                                let color = if self.focused() { TEXT } else { MUTED };
                                background().map_or_else(
                                    || ink(color),
                                    |bg| {
                                        rgb(crate::theme::readable(
                                            color(&crate::theme::current()),
                                            bg,
                                        ))
                                    },
                                )
                            })
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(12.))
                            .flex_shrink(0.15)
                            .number_of_lines(1),
                    )
                    .child(crate::controls::directory(ui, false, move || {
                        Some(self.at.with(|p| p.pane.item.id.clone()))
                    })),
            )
            .child(when(
                move || !self.alive(),
                move || {
                    button("Reconnect", false, move || {
                        ui.connect(ui.host.get_untracked(), true)
                    })
                },
            ))
            .child(when(
                move || self.alive() && (self.focused() || hovering.get()),
                move || self.header_actions(),
            ))
    }

    fn header_actions(self) -> impl IntoElement {
        let ui = self.ui;
        let split = move |vertical| {
            self.at
                .with_untracked(|p| ui.submit(Edit::Split(&p.pane.item.id, vertical)))
        };
        view()
            .flex_row()
            .items_center()
            .child(when(
                move || self.width.get() >= 204.,
                move || {
                    view()
                        .flex_row()
                        .child(action("SplitH", "Split right", move || split(false)))
                        .child(action("SplitV", "Split below", move || split(true)))
                },
            ))
            .child(when(
                move || self.width.get() >= 292.,
                move || {
                    dynamic(move || {
                        if let Some(index) = self.at.with(|p| p.pane.layer) {
                            action("Minus", "Minimize floating pane", move || {
                                if let Some(layer) =
                                    ui.board.with_untracked(|b| b.layers.get(index).cloned())
                                {
                                    ui.submit(Edit::Minimize(&layer.id));
                                }
                            })
                            .into_element()
                        } else {
                            action("Float", "Float pane", move || {
                                self.at
                                    .with_untracked(|p| ui.submit(Edit::Float(&p.pane.item.id)))
                            })
                            .into_element()
                        }
                    })
                },
            ))
            .child(when(
                move || self.width.get() >= 147.,
                move || {
                    dynamic(move || {
                        let zoom = ui.board.with(|b| b.zoomed);
                        action(
                            if zoom { "Restore" } else { "Zoom" },
                            "Toggle zoom",
                            move || {
                                self.at
                                    .with_untracked(|p| ui.submit(Edit::Zoom(&p.pane.item.id)))
                            },
                        )
                    })
                },
            ))
            .child(action("More", "Pane actions", move || self.menu(None)))
            .child(when(
                move || self.width.get() >= 204.,
                move || {
                    action("Close", "Close pane", move || {
                        self.focus();
                        if ui.block() == Some(self.at.get_untracked().pane.item.id) {
                            ui.open(Panel::Ask(WorkspaceDialog::ClosePane))
                        }
                    })
                },
            ))
    }

    fn menu(self, at: Option<&ContextMenuEvent>) {
        use crate::commands::Action;
        use nsh_core::element::desktop::MenuItem;
        if !self.alive() || self.ui.panel.get_untracked() != Panel::None {
            return;
        }
        self.focus();
        let ui = self.ui;
        let pane = self.at.get_untracked();
        let floating = pane.pane.layer.is_some();
        let item = move |name: &str, action: Action| {
            let id = pane.pane.item.id.clone();
            MenuItem::new(name).on_select(move || {
                if ui.panel.get_untracked() == Panel::None
                    && pane.generation == ui.generation.get_untracked()
                    && ui.block() == Some(id.clone())
                {
                    action.run(ui)
                }
            })
        };
        let mut menu = vec![
            item("Split right", Action::Split("right")),
            item("Split below", Action::Split("down")),
            item("Split left", Action::Split("left")),
            item("Split above", Action::Split("up")),
            item("Split pane best fit", Action::Split("auto")),
            MenuItem::separator(),
            item("Toggle zoom", Action::Zoom),
        ];
        menu.push(if floating {
            item("Minimize floating pane", Action::Minimize(false))
        } else {
            item("Float pane", Action::Float)
        });
        if ui.board.with_untracked(|b| b.has_siblings()) {
            menu.push(item("Move pane to new tab", Action::BreakPane));
        }
        for (name, operation) in [
            ("Move pane to tab…", LayoutAction::MovePane),
            ("Close other panes…", LayoutAction::CloseOtherPanes),
        ] {
            if ui.board.with_untracked(|b| operation.available(b)) {
                menu.push(item(name, Action::Open(Panel::Organize(operation))));
            }
        }
        menu.extend([
            MenuItem::separator(),
            item("Enter Copy Mode", Action::Open(Panel::CopyMode)),
            item("Copy block ID", Action::CopyId),
            item("Insert File…", Action::Open(Panel::Upload)),
            item("Find…", Action::Open(Panel::Find)),
            item(
                "Rename pane…",
                Action::Open(Panel::Ask(WorkspaceDialog::RenamePane)),
            ),
            MenuItem::separator(),
            item(
                "Close pane…",
                Action::Open(Panel::Ask(WorkspaceDialog::ClosePane)),
            ),
        ]);
        popup(menu, at);
    }

    fn widget(self, font: crate::font::Font, leading: u8) -> impl IntoElement {
        let family = font.stack();
        let cell = crate::pointer::cell_size(&family, font.size, leading);
        let cursor = computed(move || {
            let (shape, color) = self.cursor.get();
            (
                self.ui.settings.with(|s| {
                    s.cursor.effective(
                        shape,
                        s.terminal.force_cursor,
                        s.terminal.blink != crate::theme::Blink::Off,
                    )
                }),
                color,
            )
        });
        let visible = signal(true);
        let interval = computed(move || {
            if self.alive()
                && self.focused()
                && self.ui.panel.get() == Panel::None
                && !self.ui.filtering.get()
            {
                self.ui
                    .settings
                    .with(|s| s.terminal.blink.period(cursor.get().0, s.terminal.blink_ms))
            } else {
                None
            }
        });
        effect(move || {
            visible.set(true);
            // The effect owns the timer. The old task is disposed on
            // focus, cursor or interval change, or when the pane closes.
            if let Some(period) = interval.get() {
                set_interval(period, move || visible.update(|on| *on = !*on));
            }
        });
        terminal()
            .component_ref(&self.reference)
            .cursor_style(move |style| cursor_style(style, cursor, self, visible, cell))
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

    fn input_focus(self) -> ElementRef {
        // The terminal consumes clicks to focus its own text input. Observe
        // that focus change without intercepting selection or mouse reports.
        let body = element_ref();
        body.on_focus_in(move || {
            self.has_keyboard.replace(true);
            if self.ui.panel.get_untracked() == Panel::None && !untracked(|| self.tracking()) {
                self.focus();
            }
        });
        body.on_focus_out(move || {
            self.has_keyboard.replace(false);
            // A click can move directly into another terminal. Let its
            // focus callback select that pane before trying to recover.
            nsh_core::element::after_answer(move || self.restore_focus());
        });
        body
    }

    fn body(self) -> impl IntoElement {
        let height = signal(0.);
        // NSH bottom-aligns scrollback. Clip the list to whole rows so a
        // fraction of an old line can't peek out above the first live row.
        // Use the same rectangle for the program's mouse hit area.
        let leading = computed(move || self.ui.settings.with(|s| s.terminal.extra_leading));
        let copy = computed(move || {
            self.ui.settings.with(|s| s.terminal.copy_on_select)
                && !self.tracking()
                && self.alive()
                && self.ui.panel.get() == Panel::None
        });
        let selected = stored(String::new());
        effect(move || {
            if !copy.get() {
                selected.replace(String::new());
            }
        });
        let insets = computed(move || {
            let line = crate::pointer::line_height(self.ui.font.with(|f| f.size), leading.get());
            let h = height.get();
            let spare = if h < line { 0. } else { h % line };
            let top = (spare / 2.).floor();
            (px(top), px(spare - top))
        });
        view()
            .element_ref(&self.input_focus())
            .flex_1()
            .min_h(px(0.))
            .px(move || px(self.ui.settings.with(|s| s.interface.padding_x.min(32)) as f32))
            .py(move || px(self.ui.settings.with(|s| s.interface.padding_y.min(24)) as f32))
            .opacity(move || {
                self.ui.settings.with(|s| {
                    if !self.focused() && s.dim_inactive {
                        s.interface.inactive_opacity.clamp(10, 100) as f32 / 100.
                    } else {
                        1.
                    }
                })
            })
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
                            // A selectable parent receives the list selection. Output
                            // can change that selection, so never write a clipboard
                            // until a local primary-button release in this pane.
                            .label(move || {
                                if self.focused() {
                                    "Active terminal"
                                } else {
                                    "Inactive terminal"
                                }
                            })
                            .selectable(move || copy.get())
                            .selection_color(move || {
                                Hsla::from(
                                    rgb(crate::theme::terminal_colors(|c| c.selection())
                                        .unwrap_or_else(|| crate::theme::current().accent))
                                    .alpha(0.38),
                                )
                            })
                            .on_text_selection_change(
                                move |e: &nsh_core::element::TextSelectionEvent| {
                                    if copy.get_untracked() {
                                        selected.replace(e.text.clone());
                                    }
                                },
                            )
                            .on_mouse_up(move |e: &nsh_core::prelude::MouseEvent| {
                                let text = selected.replace(String::new());
                                if copy.get_untracked()
                                    && e.button == Some(nsh_core::prelude::MouseButton::Left)
                                {
                                    self.ui.copy(text);
                                }
                            })
                            // NSH measures the grid on layout. A font change alone
                            // leaves the bounds fixed, so recreate the measuring
                            // widget while the pane keeps its emulator and stream.
                            .child(dynamic(move || {
                                self.restart.get();
                                self.widget(self.ui.font.get(), leading.get())
                            }))
                            .child(when(
                                move || self.anchor.get().is_some(),
                                move || {
                                    view()
                                        .absolute()
                                        .right(px(8.))
                                        .bottom(px(8.))
                                        .z_index(1)
                                        .child(button("Back to live", true, move || {
                                            self.anchor.set(None)
                                        }))
                                },
                            ))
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

    fn surface_color(self) -> Rgba {
        let opacity = self.ui.settings.with(|s| {
            if !self.focused() && s.dim_inactive {
                s.interface.surface_opacity.clamp(10, 100)
            } else {
                100
            }
        });
        // Floating panes cover another terminal. Keep their
        // own surface solid so the two texts never overlap.
        let floating = self.at.with(|p| p.pane.layer.is_some());
        let alpha = if floating {
            1.
        } else {
            f32::from(opacity) / 100. * (1. - self.ui.interface().transparency())
        };
        let background = self.padding.get().unwrap_or_else(|| {
            crate::theme::terminal_colors(|c| {
                if c.follow_shell
                    && let Some(bg) = self.colors.with(|p| p.background)
                {
                    return bg;
                }
                c.background()
            })
        });
        rgb(background).alpha(alpha)
    }

    fn render(self, handles: Handles) -> impl IntoElement {
        let rect = move |i| Length::from(relative(self.at.with(|p| p.pane.rect[i])));
        let pinch = stored(crate::pointer::Pinch::default());
        view()
            .absolute()
            .label(move || format!("Pane · {}", self.caption()))
            .on_file_drop(move |event: &nsh_core::element::FileDropEvent| {
                if self.alive() && self.ui.panel.get_untracked() == Panel::None {
                    if event.uris.is_empty() || !event.files.is_empty() {
                        self.ui.error.set("Drop regular files from disk.".into());
                        return;
                    }
                    self.focus();
                    if self
                        .ui
                        .block()
                        .is_some_and(|id| self.at.with_untracked(|p| p.pane.item.id == id))
                    {
                        self.ui
                            .upload_source
                            .replace(Some(crate::state::UploadSource::Drop(event.uris.clone())));
                        self.ui.open(Panel::Upload);
                    }
                }
            })
            .on_pinch(move |event: &PinchEvent| {
                if !self.alive()
                    || self.ui.panel.get_untracked() != Panel::None
                    || !self.ui.settings.with_untracked(|s| s.interface.gestures)
                {
                    return;
                }
                if let Some(enlarge) = pinch.with(|state| state.step(event)) {
                    self.at.with_untracked(|p| {
                        let zoomed = self.ui.board.with_untracked(|b| match p.pane.layer {
                            Some(i) => b.layers.get(i).is_some_and(|layer| layer.zoomed),
                            None => b.zoomed,
                        });
                        if zoomed != enlarge {
                            self.ui.submit(Edit::Zoom(&p.pane.item.id));
                        }
                    });
                }
            })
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
            .on_layout(move |b: &Bounds<Points>| self.width.set(b.size.width.0))
            .left(move || rect(0))
            .top(move || rect(1))
            .w(move || rect(2))
            .h(move || rect(3))
            .p(move || px(if self.ui.interface().compact { 1. } else { 3. }))
            .overflow_hidden()
            .child(
                view()
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_hidden()
                    .bg(move || self.surface_color())
                    .rounded(move || px(if self.ui.interface().compact { 3. } else { 9. }))
                    .border_1()
                    .transition_colors()
                    .duration(move || {
                        let style = self.ui.interface();
                        if style.fade_border {
                            style.motion.duration()
                        } else {
                            0.
                        }
                    })
                    .border_color(move || {
                        let interface = self.ui.settings.with(|s| s.interface);
                        if self.focused() && self.alive() && interface.highlight {
                            rgb(interface.border.color(&crate::theme::current()))
                                .alpha(interface.border_opacity.min(100) as f32 / 100.)
                        } else {
                            ink(LINE).alpha(0.52)
                        }
                    })
                    .child(self.heading(handles))
                    .child(self.body())
                    .child(when(
                        move || {
                            self.focused()
                                && matches!(self.ui.panel.get(), Panel::Find | Panel::CopyMode)
                        },
                        move || crate::review::overlay(self.ui, self.model),
                    )),
            )
            .child(handles.grip(self.ui, self.at, true))
    }
}
