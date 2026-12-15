//! Convert pane-relative pointer input for either front end. Coordinates
//! are zero based in the UI and Rex events, one based in terminal reports.
use super::Command;
use crate::keys::{
    KeyModifiers as Mods, MouseButton, MouseEvent, MouseEventKind as Kind, TermModes,
    encode_mouse_event,
};
use serde_json::json;

impl Command {
    pub fn pointer(session: &str, block: &str, modes: &TermModes, e: MouseEvent) -> Option<Self> {
        let bytes = encode_mouse_event(
            modes,
            e.kind,
            e.column.checked_add(1)?,
            e.row.checked_add(1)?,
            e.modifiers,
        )?;
        // Most reports, including all SGR, can be batched alongside
        // keystrokes. Legacy coordinates over 95 may contain arbitrary
        // octets. The structured Rex event keeps those out of JSON text.
        let (method, payload) = if modes.mouse_format != crate::keys::MouseFormat::SgrPixels
            && let Ok(text) = String::from_utf8(bytes)
        {
            (
                crate::rex::remote::WRITE,
                json!({"block_id":block,"args":{"data":text}}),
            )
        } else {
            let (action, button) = match e.kind {
                Kind::Down(b) => ("press", Some(b)),
                Kind::Drag(b) => ("motion", Some(b)),
                Kind::Up(b) => ("release", Some(b)),
                Kind::Moved => ("motion", None),
                Kind::ScrollUp | Kind::ScrollDown | Kind::ScrollLeft | Kind::ScrollRight => {
                    ("wheel", None)
                }
            };
            let mods = [
                (Mods::SHIFT, "shift"),
                (Mods::CONTROL, "ctrl"),
                (Mods::ALT, "alt"),
            ]
            .into_iter()
            .filter(|(flag, _)| e.modifiers.contains(*flag))
            .map(|(_, key)| key)
            .collect::<Vec<_>>()
            .join("+");
            let mut data = json!({"x":e.column,"y":e.row,"mods":mods});
            let kind = if let Some(b) = button {
                data["action"] = json!(action);
                data["button"] = json!(match b {
                    MouseButton::Left => "left",
                    MouseButton::Middle => "middle",
                    MouseButton::Right => "right",
                });
                "mouse"
            } else if e.kind == Kind::Moved {
                data["action"] = json!(action);
                data["button"] = json!("none");
                "mouse"
            } else {
                let axis = if matches!(e.kind, Kind::ScrollLeft | Kind::ScrollRight) {
                    "delta_x"
                } else {
                    "delta_y"
                };
                data[axis] = json!(if matches!(e.kind, Kind::ScrollUp | Kind::ScrollLeft) {
                    -1
                } else {
                    1
                });
                "wheel"
            };
            (
                "block.event",
                json!({"block_id":block,"event":{"type":kind,"payload":data}}),
            )
        };
        Some(Self::Request {
            session: session.into(),
            method,
            payload,
        })
    }
}

/// A native terminal presents whole rows, aligned to the bottom of the
/// viewport. Clamp drags outside the view to its nearest visible cell.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PointerGrid {
    pub cells: (u32, u32),
    pub cell_width: f32,
    pub line_height: f32,
    pub height: f32,
}

impl PointerGrid {
    pub fn position(self, x: f32, y: f32) -> Option<(u16, u16)> {
        let (cols, rows) = self.cells;
        if cols == 0
            || rows == 0
            || self.cell_width <= 0.
            || self.line_height <= 0.
            || self.height <= 0.
            || ![x, y, self.cell_width, self.line_height, self.height]
                .iter()
                .all(|p| p.is_finite())
        {
            return None;
        }
        let top = (self.height - self.line_height * rows as f32).max(0.);
        let cell = |offset: f32, count: u32| (offset.floor() as u32).min(count - 1).min(999) as u16;
        Some((
            cell(x / self.cell_width, cols),
            cell((y - top) / self.line_height, rows),
        ))
    }
}

/// Preserve high-resolution trackpad deltas instead of sending a full
/// scroll step for every fraction of a line.
#[derive(Debug, Default, Clone, Copy)]
pub struct Wheel {
    fraction: f32,
}

impl Wheel {
    pub fn scroll(&mut self, lines: f32) -> i8 {
        if !lines.is_finite() {
            return 0;
        }
        if self.fraction.signum() != lines.signum() && lines != 0. {
            self.fraction = 0.;
        }
        let delta = self.fraction + lines;
        self.fraction = delta.fract();
        delta.clamp(-8., 8.) as i8
    }
}
