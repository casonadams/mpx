//! The wire uses zero-based cells, independent of the program's selected
//! mouse format. A wheel delta describes scrolling content down or right.
use super::{Error, Gesture, Result, Value};
use crate::keys::{
    KeyModifiers, MouseButton, MouseEventKind as Kind, MouseFormat, MouseTracking, TermModes,
    encode_mouse_with_cell,
};

fn modifiers(p: &Value) -> KeyModifiers {
    let mut mods = KeyModifiers::NONE;
    for s in p["mods"]
        .as_str()
        .unwrap_or_default()
        .split(['+', ',', ' ', '|'])
    {
        mods |= match s {
            "ctrl" | "control" => KeyModifiers::CONTROL,
            "alt" | "option" => KeyModifiers::ALT,
            "shift" => KeyModifiers::SHIFT,
            _ => KeyModifiers::NONE,
        };
    }
    mods
}

fn wheel_kind(p: &Value) -> Result<Option<Kind>> {
    let delta = |k: &str| {
        if p[k].is_null() {
            Ok(0.)
        } else {
            p[k].as_f64()
                .ok_or_else(|| Error::bad("invalid wheel delta"))
        }
    };
    let (x, y) = (delta("delta_x")?, delta("delta_y")?);
    Ok(if x.abs() > y.abs() {
        Some(if x < 0. {
            Kind::ScrollLeft
        } else {
            Kind::ScrollRight
        })
    } else if y != 0. {
        Some(if y < 0. {
            Kind::ScrollUp
        } else {
            Kind::ScrollDown
        })
    } else {
        None
    })
}

fn mouse_kind(p: &Value, fmt: MouseFormat) -> Result<Option<Kind>> {
    if !p["button"].is_null() && !p["button"].is_string() {
        return Err(Error::bad("invalid mouse button"));
    }
    let button = match p["button"].as_str() {
        Some("left") => Some(MouseButton::Left),
        Some("right") => Some(MouseButton::Right),
        Some("middle") => Some(MouseButton::Middle),
        _ => None,
    };
    Ok(match p["action"].as_str() {
        Some("press") => button.map(Kind::Down),
        Some("release") if !matches!(fmt, MouseFormat::Sgr | MouseFormat::SgrPixels) => {
            Some(Kind::Up(button.unwrap_or(MouseButton::Left)))
        }
        Some("release") => button.map(Kind::Up),
        Some("motion") => Some(button.map_or(Kind::Moved, Kind::Drag)),
        None if p["action"].is_null() => None,
        _ => return Err(Error::bad("invalid mouse action")),
    })
}

fn point(p: &Value) -> Result<(i64, i64)> {
    let pos = |k: &str| {
        if p[k].is_null() {
            Ok(0)
        } else {
            p[k].as_i64()
                .ok_or_else(|| Error::bad("invalid mouse coordinate"))
        }
    };
    Ok((pos("x")?, pos("y")?))
}

pub fn mouse(p: &Value, wheel: bool, modes: &TermModes) -> Result<Option<Vec<u8>>> {
    mouse_in(
        p,
        wheel,
        modes,
        (u16::MAX, u16::MAX),
        super::super::DEFAULT_CELL,
    )
}

pub fn mouse_in(
    p: &Value,
    wheel: bool,
    modes: &TermModes,
    size: (u16, u16),
    cell: (u16, u16),
) -> Result<Option<Vec<u8>>> {
    if !p.is_object() || (!p["mods"].is_null() && !p["mods"].is_string()) {
        return Err(Error::bad("invalid mouse event"));
    }
    let kind = if wheel {
        wheel_kind(p)?
    } else {
        mouse_kind(p, modes.mouse_format)?
    };
    let (mut x, mut y) = point(p)?;
    let Some(kind) = kind else { return Ok(None) };
    let (cols, rows) = (i64::from(size.0), i64::from(size.1));
    if cols == 0 || rows == 0 {
        return Ok(None);
    }
    if matches!(kind, Kind::Up(_)) {
        // Release a drag even outside the pane. Cell reports stay in the
        // grid, while a pixel report retains the actual signed position.
        if modes.mouse_format != MouseFormat::SgrPixels {
            x = x.clamp(0, cols - 1);
            y = y.clamp(0, rows - 1);
        }
    } else if !(0..cols).contains(&x) || !(0..rows).contains(&y) {
        return Ok(None);
    }
    if modes.mouse_format == MouseFormat::X10 && (x >= 223 || y >= 223) {
        return Ok(None);
    }
    Ok(encode_mouse_with_cell(
        modes,
        kind,
        x.saturating_add(1),
        y.saturating_add(1),
        modifiers(p),
        cell,
    ))
}

impl Gesture {
    /// A Shift-click starts client-side selection for the left button
    /// on this block. Other clients, other buttons and motion reporting
    /// are independent. Forget the override on a tracking or block change.
    pub fn route(&mut self, block: &str, p: &Value, modes: &TermModes) -> Result<PointerRoute> {
        if self.block != block {
            *self = Self::default();
            self.block = block.into();
        }
        if modes.mouse_tracking == MouseTracking::None {
            self.local_left = false;
            self.motion = None;
            return Ok(PointerRoute::Select);
        }
        if p["button"] == "left" && p["action"] != "motion" {
            self.local_left |= modifiers(p).contains(KeyModifiers::SHIFT);
            if self.local_left {
                return Ok(PointerRoute::Select);
            }
        }
        let at = Some(point(p)?);
        if at == self.motion && p["action"] == "motion" {
            return Ok(PointerRoute::Skip);
        }
        self.motion = at;
        Ok(PointerRoute::Send)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerRoute {
    Select,
    Send,
    Skip,
}
