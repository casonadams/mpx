//! A transparent hit area is mounted only while the program asks for
//! mouse reports. Otherwise NSH owns selection, copy and scrollback.
use mpx::keys::{KeyModifiers, MouseButton, MouseEvent as Report, MouseEventKind as Kind};
use mpx::rex::workspace::{PointerGrid, Wheel};
use nsh_core::{
    geometry::{Bounds, Point, Points},
    keymap::Modifiers,
    prelude::*,
};

pub fn line_height(size: u16) -> f32 {
    f32::from(size) + 5.
}

/// Mirror NSH Terminal's measurement and keep the result with the grid
/// from this layout pass, including while a replacement widget mounts.
pub fn cell_size(family: &str, size: u16) -> (f32, f32) {
    let f = f32::from(size);
    let families = nsh_core::css_font_families(family);
    let css = format!(
        "{f}px {}",
        if families.is_empty() {
            "monospace"
        } else {
            &families
        }
    );
    let cw = measure_text(&css, "0000000000") / 10.;
    (cw.0, line_height(size))
}

#[derive(Clone, Copy, PartialEq, Default)]
pub struct Metrics {
    pub cells: (u32, u32),
    pub cell: (f32, f32),
}

pub fn overlay(
    layout: Signal<Metrics>,
    model: Stored<crate::emulator::Model>,
    send: impl Fn(Report) + Copy + 'static,
) -> impl IntoElement {
    let height = signal(0.);
    let wheel = stored(Wheel::default());
    let last = stored(None::<Report>);
    let pressed = stored(false);
    let metrics = computed(move || {
        let Metrics {
            cells,
            cell: (width, line_height),
        } = layout.get();
        PointerGrid {
            cells,
            cell_width: width,
            line_height,
            height: height.get(),
        }
    });
    let report = move |point: Point<Points>, kind: Kind, m: Modifiers| {
        let Some((column, row)) = metrics.get_untracked().position(point.x.0, point.y.0) else {
            return;
        };
        let view = model.with(|m| m.borrow().viewport());
        let (column, row) = if let Some(pos) = view.point(column, row) {
            pos
        } else if matches!(
            kind,
            Kind::Up(MouseButton::Left) | Kind::Drag(MouseButton::Left)
        ) {
            // The terminal can be smaller than the pane while a phone
            // owns its size. Finish drags at the actual terminal's edge.
            let Some(pos) = view.point(
                column.min(view.cols.saturating_sub(1)),
                row.min(view.rows.saturating_sub(1)),
            ) else {
                return;
            };
            pos
        } else {
            return;
        };
        if kind == Kind::Down(MouseButton::Left) {
            pressed.replace(true);
        }
        let mut modifiers = KeyModifiers::NONE;
        if m.shift {
            modifiers |= KeyModifiers::SHIFT
        }
        if m.alt {
            modifiers |= KeyModifiers::ALT
        }
        if m.ctrl {
            modifiers |= KeyModifiers::CONTROL
        }
        let e = Report {
            kind,
            column,
            row,
            modifiers,
        };
        if last.replace(Some(e)) == Some(e) && matches!(kind, Kind::Moved | Kind::Drag(_)) {
            return;
        }
        send(e)
    };
    let release = move |p: &MouseEvent| {
        if pressed.replace(false) {
            report(p.position, Kind::Up(MouseButton::Left), p.modifiers);
        }
    };
    view()
        .absolute()
        .inset_0()
        .focusable(false)
        .label("Terminal mouse input")
        .on_layout(move |b: &Bounds<Points>| height.set(b.size.height.0))
        .on_press_down(move |p: &PressEvent| {
            report(p.position, Kind::Down(MouseButton::Left), p.modifiers)
        })
        // NSH ends its press gesture as soon as a drag is recognized.
        // Only the button release (or leaving this pane) ends our drag.
        .on_mouse_leave(release)
        .on_mouse_up(move |p: &MouseEvent| {
            use nsh_core::prelude::MouseButton as Button;
            match p.button {
                Some(Button::Left) => release(p),
                Some(Button::Middle) => {
                    report(p.position, Kind::Down(MouseButton::Middle), p.modifiers);
                    report(p.position, Kind::Up(MouseButton::Middle), p.modifiers);
                }
                _ => (),
            }
        })
        .on_mouse_move(move |p: &MouseEvent| {
            let kind = if pressed.get() {
                Kind::Drag(MouseButton::Left)
            } else {
                Kind::Moved
            };
            report(p.position, kind, p.modifiers)
        })
        .on_context_menu(move |p: &ContextMenuEvent| {
            if p.pointer_type.is_some() {
                report(p.position, Kind::Down(MouseButton::Right), p.modifiers);
                report(p.position, Kind::Up(MouseButton::Right), p.modifiers)
            }
        })
        .on_wheel(move |p: &WheelEvent| {
            let lh = metrics.get_untracked().line_height;
            let dy = p.delta.points(px(lh)).y.0 / lh;
            let n = wheel.with(|w| w.scroll(dy));
            let kind = if n > 0 {
                Kind::ScrollUp
            } else {
                Kind::ScrollDown
            };
            for _ in 0..n.unsigned_abs() {
                report(p.position, kind, p.modifiers)
            }
        })
}
