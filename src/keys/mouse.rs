use super::csi::weighted_mod_bits;
use super::{
    KeyModifiers, MouseButton, MouseEventKind as Kind, MouseFormat, MouseTracking, TermModes,
};

/// One-based pane coordinates. A native terminal may not report its cell size.
pub fn encode_mouse_event(
    modes: &TermModes,
    kind: Kind,
    col: u16,
    row: u16,
    mods: KeyModifiers,
) -> Option<Vec<u8>> {
    encode_mouse_with_cell(modes, kind, col.into(), row.into(), mods, (1, 1))
}

/// Tracking decides which actions reach the program. The encoding decides
/// how to represent buttons, releases and coordinates in those reports.
/// Signed one-based coordinates allow a pixel release outside the pane.
pub fn encode_mouse_with_cell(
    modes: &TermModes,
    kind: Kind,
    col: i64,
    row: i64,
    mods: KeyModifiers,
    cell: (u16, u16),
) -> Option<Vec<u8>> {
    let mods = match (modes.mouse_tracking, kind) {
        (MouseTracking::None, _) => return None,
        (MouseTracking::PressOnly, Kind::Down(_)) => KeyModifiers::NONE,
        (MouseTracking::PressOnly, _) => return None,
        (MouseTracking::X10, Kind::Drag(_) | Kind::Moved)
        | (MouseTracking::ButtonEvent, Kind::Moved) => return None,
        _ => mods,
    };
    match modes.mouse_format {
        MouseFormat::SgrPixels => {
            let centre = |pos: i64, side: u16| {
                // Round the cell centre to the nearest pixel, including
                // a release to the left of or above the viewport.
                let half = if pos > 0 { side.div_ceil(2) } else { side / 2 };
                pos.saturating_sub(1)
                    .saturating_mul(i64::from(side))
                    .saturating_add(i64::from(half))
            };
            Some(sgr(kind, centre(col, cell.0), centre(row, cell.1), mods))
        }
        MouseFormat::Sgr => {
            encode_sgr_mouse(kind, col.try_into().ok()?, row.try_into().ok()?, mods)
        }
        MouseFormat::X10 => {
            encode_x10_mouse(kind, col.try_into().ok()?, row.try_into().ok()?, mods)
        }
        MouseFormat::Utf8 => {
            let mut report = vec![27, b'[', b'M', 32 + code(kind, mods, false)];
            for pos in [col, row] {
                let c = char::from_u32(32 + u32::from(u16::try_from(pos).ok()?))?;
                report.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
            }
            Some(report)
        }
        MouseFormat::Urxvt => {
            let button = 32 + code(kind, mods, false);
            Some(format!("\x1b[{button};{col};{row}M").into_bytes())
        }
    }
}

pub fn encode_sgr_mouse(kind: Kind, col: u16, row: u16, mods: KeyModifiers) -> Option<Vec<u8>> {
    Some(sgr(kind, col.into(), row.into(), mods))
}

fn sgr(kind: Kind, col: i64, row: i64, mods: KeyModifiers) -> Vec<u8> {
    let btn = code(kind, mods, true);
    let suffix = if matches!(kind, Kind::Up(_)) {
        'm'
    } else {
        'M'
    };
    format!("\x1b[<{btn};{col};{row}{suffix}").into_bytes()
}

pub fn encode_x10_mouse(kind: Kind, col: u16, row: u16, mods: KeyModifiers) -> Option<Vec<u8>> {
    let btn = code(kind, mods, false);
    let col = col.clamp(1, 223) as u8;
    let row = row.clamp(1, 223) as u8;
    Some(vec![27, b'[', b'M', 32 + btn, 32 + col, 32 + row])
}

fn code(kind: Kind, mods: KeyModifiers, sgr: bool) -> u8 {
    let index = |b| match b {
        MouseButton::Left => 0,
        MouseButton::Middle => 1,
        MouseButton::Right => 2,
    };
    let button = match kind {
        Kind::Down(b) => index(b),
        Kind::Up(b) if sgr => index(b),
        Kind::Up(_) => 3,
        Kind::Drag(b) => 32 + index(b),
        Kind::Moved => 35,
        Kind::ScrollUp => 64,
        Kind::ScrollDown => 65,
        Kind::ScrollLeft => 66,
        Kind::ScrollRight => 67,
    };
    button + weighted_mod_bits(mods, 4, 8, 16)
}
