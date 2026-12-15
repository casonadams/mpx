use super::csi::{modifier_param, raw_field};
use super::{KeyCode, KeyEventKind, KeyModifiers};
use std::fmt::Write;

/// Kitty keyboard protocol flags, as the program sets them.
pub(super) const KITTY_DISAMBIGUATE: u8 = 0b1;
pub(super) const KITTY_EVENTS: u8 = 0b10;
pub(super) const KITTY_ALTERNATES: u8 = 0b100;
pub(super) const KITTY_ALL_KEYS: u8 = 0b1000;
pub(super) const KITTY_TEXT: u8 = 0b1_0000;

/// The kitty event type field of a key event under `flags`: press is implied (0), repeat 2,
/// release 3. Zero when the flags do not report event types.
pub(super) fn reported_event(kind: KeyEventKind, flags: u8) -> u8 {
    if flags & KITTY_EVENTS == 0 {
        return 0;
    }
    match kind {
        KeyEventKind::Press => 0,
        KeyEventKind::Repeat => 2,
        KeyEventKind::Release => 3,
    }
}

/// The kitty protocol encoding of a key under `flags`, or `None` when the legacy encoding applies.
/// `Some(vec![])` is a release the flags do not report (text keys and Enter, Tab and Backspace
/// releases need report-all-keys).
pub(super) fn kitty_key(
    code: KeyCode,
    mods: KeyModifiers,
    kind: KeyEventKind,
    flags: u8,
) -> Option<Vec<u8>> {
    if flags & (KITTY_DISAMBIGUATE | KITTY_EVENTS | KITTY_ALL_KEYS) == 0 {
        return None;
    }
    let all = flags & KITTY_ALL_KEYS != 0;
    let event = reported_event(kind, flags);
    let (code, mods) = match code {
        KeyCode::BackTab if all => (KeyCode::Tab, mods | KeyModifiers::SHIFT),
        other => (other, mods),
    };
    if kind == KeyEventKind::Release && !all && is_legacy_text(code, mods) {
        return Some(Vec::new());
    }
    if !reports_csi_u(code, mods, flags, event) {
        return None;
    }
    Some(csi_u_fields(code, mods, flags, event).encode())
}

/// Printable characters without Ctrl or Alt, and Enter, Tab and Backspace: the keys whose press
/// is typed text or a legacy control byte.
pub(super) fn is_legacy_text(code: KeyCode, mods: KeyModifiers) -> bool {
    let ctrl_or_alt = mods.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
    (matches!(code, KeyCode::Char(_)) && !ctrl_or_alt)
        || matches!(code, KeyCode::Enter | KeyCode::Tab | KeyCode::Backspace)
}

/// Whether `flags` make this key a CSI u sequence rather than its legacy encoding.
fn reports_csi_u(code: KeyCode, mods: KeyModifiers, flags: u8, event: u8) -> bool {
    let ctrl_or_alt = mods.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
    let any_mod = mods.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SHIFT);
    let disambiguate = flags & KITTY_DISAMBIGUATE != 0;
    if flags & KITTY_ALL_KEYS != 0
        && matches!(
            code,
            KeyCode::Char(_) | KeyCode::Enter | KeyCode::Tab | KeyCode::Backspace | KeyCode::Esc
        )
    {
        return true;
    }
    match code {
        KeyCode::Esc => disambiguate || event != 0,
        KeyCode::Char(_) => ctrl_or_alt && (disambiguate || event != 0),
        KeyCode::Enter | KeyCode::Backspace => disambiguate && any_mod,
        KeyCode::Tab => disambiguate && ctrl_or_alt,
        _ => false,
    }
}

/// The fields of a CSI u sequence: key code, shifted code, modifiers, event type and text.
struct CsiU {
    key: u32,
    shifted: Option<u32>,
    mods: KeyModifiers,
    event: u8,
    text: Option<char>,
}

impl CsiU {
    fn plain(key: u32, mods: KeyModifiers, event: u8) -> Self {
        Self {
            key,
            shifted: None,
            mods,
            event,
            text: None,
        }
    }

    fn encode(&self) -> Vec<u8> {
        encode_u(
            self.key,
            self.shifted,
            None,
            modifier_param(self.mods),
            self.event,
            self.text.into_iter(),
        )
    }
}

/// Both physical events and key names use the same CSI u fields.
/// Only a physical report can carry the alternate layout and several
/// committed characters in one keystroke.
pub(super) fn encode_u(
    key: u32,
    shifted: Option<u32>,
    base: Option<u32>,
    param: u8,
    event: u8,
    mut text: impl Iterator<Item = char>,
) -> Vec<u8> {
    let mut out = format!("\x1b[{key}");
    if let Some(c) = shifted {
        let _ = write!(out, ":{c}");
    }
    if let Some(c) = base {
        if shifted.is_none() {
            out.push(':');
        }
        let _ = write!(out, ":{c}");
    }
    let first = text.next();
    let field = raw_field(param, event);
    if field.is_some() || first.is_some() {
        out.push(';');
        out.extend(field);
    }
    if let Some(c) = first {
        let _ = write!(out, ";{}", u32::from(c));
        for rest in text {
            let _ = write!(out, ":{}", u32::from(rest));
        }
    }
    out.push('u');
    out.into_bytes()
}

fn csi_u_fields(code: KeyCode, mods: KeyModifiers, flags: u8, event: u8) -> CsiU {
    match code {
        KeyCode::Char(c) => char_fields(c, mods, flags, event),
        KeyCode::Enter => CsiU::plain(13, mods, event),
        KeyCode::Tab => CsiU::plain(9, mods, event),
        KeyCode::Backspace => CsiU::plain(127, mods, event),
        _ => CsiU::plain(27, mods, event),
    }
}

/// A character key: its lowercase code point, the shifted code point under the alternate-keys
/// flag, and its associated text under the text flag.
fn char_fields(c: char, mods: KeyModifiers, flags: u8, event: u8) -> CsiU {
    let upper = c.is_ascii_uppercase();
    let ctrl_or_alt = mods.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
    let mods = if upper {
        mods | KeyModifiers::SHIFT
    } else {
        mods
    };
    let all = flags & KITTY_ALL_KEYS != 0;
    let shifted = (upper && flags & KITTY_ALTERNATES != 0).then_some(u32::from(c));
    let text = (all && flags & KITTY_TEXT != 0 && !ctrl_or_alt && event != 3).then_some(c);
    CsiU {
        key: u32::from(c.to_ascii_lowercase()),
        shifted,
        mods,
        event,
        text,
    }
}
