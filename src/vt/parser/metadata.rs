//! Terminal metadata that clients can save or replay. No OSC working
//! directory, palette, or URI is interpreted as a local action.
use super::{Charsets, VtScreen};
use std::collections::BTreeMap;

pub(crate) struct Metadata {
    pub modes: u64,
    pub pwd: String,
    pub palette: BTreeMap<u8, [u8; 3]>,
    /// OSC 10 foreground, OSC 11 background and OSC 12 cursor.
    pub colors: [Option<[u8; 3]>; 3],
    pub protected: bool,
    pub saved_protected: bool,
}

impl Default for Metadata {
    fn default() -> Self {
        Self {
            modes: super::flags::DEFAULT_MODES,
            pwd: String::new(),
            palette: BTreeMap::new(),
            colors: [None; 3],
            protected: false,
            saved_protected: false,
        }
    }
}

impl Metadata {
    pub(super) fn update(&mut self, params: &[&[u8]]) {
        let color = |raw: &[u8]| {
            let (r, g, b) = crate::style::color::parse_color_spec(std::str::from_utf8(raw).ok()?)?;
            Some([r, g, b])
        };
        let index = |raw: &[u8]| std::str::from_utf8(raw).ok()?.parse::<u8>().ok();
        match params {
            [b"7", rest @ ..] => {
                let value = super::osc::join_osc(rest);
                if value.len() <= 4096 && !value.contains(char::is_control) {
                    self.pwd = value;
                }
            }
            [b"4", pairs @ ..] => {
                for pair in pairs.as_chunks::<2>().0 {
                    if let (Some(i), Some(rgb)) = (index(pair[0]), color(pair[1])) {
                        self.palette.insert(i, rgb);
                    }
                }
            }
            [b"104"] | [b"104", b""] => self.palette.clear(),
            [b"104", items @ ..] => {
                for slot in items.iter().filter_map(|s| index(s)) {
                    self.palette.remove(&slot);
                }
            }
            [code @ (b"10" | b"11" | b"12"), value, ..] => {
                if let Some(rgb) = color(value) {
                    self.colors[usize::from(code[1] - b'0')] = Some(rgb)
                }
            }
            [code @ (b"110" | b"111" | b"112"), ..] => {
                self.colors[usize::from(code[2] - b'0')] = None
            }
            _ => (),
        }
    }
}

impl VtScreen {
    pub(crate) fn metadata(&self) -> &Metadata {
        &self.handler.metadata
    }
    pub(crate) fn metadata_mut(&mut self) -> &mut Metadata {
        &mut self.handler.metadata
    }
    pub(crate) fn dec_graphics(&self, saved: bool) -> (bool, bool, bool) {
        if saved {
            self.handler.saved_charsets.unwrap_or_default()
        } else {
            self.handler.charsets
        }
        .graphics()
    }
    pub(crate) fn restore_graphics(&mut self, saved: bool, g0: bool, g1: bool, shift: bool) {
        let mut sets = Charsets::default();
        if g0 {
            sets.designate(b"(", b'0');
        }
        if g1 {
            sets.designate(b")", b'0');
        }
        sets.shift_g1(shift);
        if saved {
            self.handler.saved_charsets = Some(sets)
        } else {
            self.handler.charsets = sets
        }
    }
}
