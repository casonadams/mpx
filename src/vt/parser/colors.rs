//! Client-supplied defaults and the program's OSC overrides have different
//! lifetimes. Keep both out of cell storage so even old rows can be recolored.
use super::{VtHandler, VtScreen};
use crate::vt::{CellStyle, Color};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};

type Rgb = [u8; 3];

#[derive(Default, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Theme {
    /// Foreground, background and cursor, in OSC 10–12 order.
    pub colors: [Option<Rgb>; 3],
    pub palette: BTreeMap<u8, Rgb>,
    pub light: bool,
}

impl Theme {
    /// The color scheme defaults to a dark background. Use the weighted
    /// brightness of the three channels when a background was provided.
    pub fn light_background(&self) -> bool {
        self.colors[1].is_some_and(|rgb| {
            let [r, g, b] = rgb.map(u32::from);
            299 * r + 587 * g + 114 * b > 128_000
        })
    }
}

/// The same initial colors are used by OSC 4 queries and VT snapshots.
pub(crate) static PALETTE: [[u8; 3]; 256] = {
    let base = [
        0x1d1f21u32,
        0xcc6666,
        0xb5bd68,
        0xf0c674,
        0x81a2be,
        0xb294bb,
        0x8abeb7,
        0xc5c8c6,
        0x666666,
        0xd54e53,
        0xb9ca4a,
        0xe7c547,
        0x7aa6da,
        0xc397d8,
        0x70c0b1,
        0xeaeaea,
    ];
    let cube = [0, 95, 135, 175, 215, 255];
    let mut table = [[0; 3]; 256];
    let mut i = 0;
    while i < table.len() {
        table[i] = match i {
            0..=15 => {
                let [_, r, g, b] = base[i].to_be_bytes();
                [r, g, b]
            }
            16..=231 => {
                let n = i - 16;
                [cube[n / 36], cube[n / 6 % 6], cube[n % 6]]
            }
            _ => [8 + 10 * (i - 232) as u8; 3],
        };
        i += 1;
    }
    table
};

#[derive(Clone, Copy)]
pub struct ColorOverrides<'a>(&'a VtHandler);

impl ColorOverrides<'_> {
    /// Resolve only the slots explicitly set by the application or client.
    /// All other cells use the viewer's own terminal defaults.
    pub fn style(self, mut cell: CellStyle) -> CellStyle {
        cell.fg = self.resolve(cell.fg, 0);
        cell.bg = self.resolve(cell.bg, 1);
        cell
    }

    fn resolve(self, color: Option<Color>, slot: usize) -> Option<Color> {
        let rgb = match color {
            None => self.0.dynamic_color(slot),
            Some(c) => match c {
                Color::Rgb(..) => return color,
                Color::Indexed(n) => self.0.palette_change(n),
                _ => self.0.palette_change(c.named_slot()?),
            },
        };
        rgb.map(|[r, g, b]| Color::Rgb(r, g, b)).or(color)
    }
}

impl VtScreen {
    pub fn theme(&self) -> Option<&Theme> {
        self.handler.theme.as_deref()
    }

    /// OSC 12 has its own override. Otherwise the cursor follows the
    /// effective foreground if the client did not specify a cursor color.
    pub fn cursor_color(&self) -> Option<Rgb> {
        self.handler.cursor_color()
    }

    pub fn color_overrides(&self) -> Option<ColorOverrides<'_>> {
        let h = &self.handler;
        let changed = |colors: &[Option<Rgb>; 3], palette: &BTreeMap<u8, Rgb>| {
            colors[0].is_some() || colors[1].is_some() || !palette.is_empty()
        };
        (changed(&h.metadata.colors, &h.metadata.palette)
            || h.theme
                .as_ref()
                .is_some_and(|t| changed(&t.colors, &t.palette)))
        .then_some(ColorOverrides(h))
    }

    /// Replace the fallback colors. A foreground process subscribed with
    /// DEC 2031 receives one notification per change between light and dark.
    pub fn set_theme(&mut self, theme: Arc<Theme>) -> Option<&'static [u8]> {
        let h = &mut self.handler;
        let changed = theme.light != h.theme.as_ref().is_some_and(|t| t.light);
        h.theme = Some(theme);
        h.grid.invalidate_colors();
        (changed && h.mode(false, 2031) == Some(true)).then(|| h.scheme_report())
    }
}

impl VtHandler {
    fn cursor_color(&self) -> Option<Rgb> {
        self.dynamic_color(2).or_else(|| self.dynamic_color(0))
    }

    fn dynamic_color(&self, i: usize) -> Option<Rgb> {
        self.metadata.colors[i].or_else(|| self.theme.as_ref()?.colors[i])
    }

    fn palette_change(&self, index: u8) -> Option<Rgb> {
        self.metadata
            .palette
            .get(&index)
            .or_else(|| self.theme.as_ref()?.palette.get(&index))
            .copied()
    }

    pub(super) fn scheme_report(&self) -> &'static [u8] {
        if self.theme.as_ref().is_some_and(|t| t.light) {
            b"\x1b[?997;2n"
        } else {
            b"\x1b[?997;1n"
        }
    }

    fn reply_color(&mut self, key: &str, [r, g, b]: Rgb, bell: bool) {
        let end = if bell { "\x07" } else { "\x1b\\" };
        self.responses.push(
            format!("\x1b]{key};rgb:{r:02x}{r:02x}/{g:02x}{g:02x}/{b:02x}{b:02x}{end}")
                .into_bytes(),
        );
    }

    /// Handle multiple queries and assignments in their original order.
    /// A shared terminal has one responder regardless of how many viewers
    /// have subscribed. The standalone TUI retains its host passthrough.
    pub(super) fn color_osc(&mut self, params: &[&[u8]], bell: bool) -> bool {
        let mut changed = false;
        match params {
            [b"4", pairs @ ..] => {
                for &[index, value] in pairs.as_chunks::<2>().0 {
                    if value != b"?" {
                        self.metadata.update(&[b"4", index, value]);
                        changed = true;
                    } else if let Ok(s) = std::str::from_utf8(index)
                        && let Ok(n) = s.parse::<u8>()
                    {
                        let rgb = self.palette_change(n).unwrap_or(PALETTE[n as usize]);
                        self.reply_color(&format!("4;{n}"), rgb, bell);
                    }
                }
            }
            [code @ (b"10" | b"11" | b"12"), values @ ..] => {
                let first = usize::from(code[1] - b'0');
                for (i, &value) in (first..3).zip(values.iter()) {
                    if value != b"?" {
                        self.metadata.update(&[&[b'1', b'0' + i as u8], value]);
                        changed = true;
                    } else if let Some(rgb) = if i == 2 {
                        self.cursor_color()
                    } else {
                        self.dynamic_color(i)
                    } {
                        self.reply_color(["10", "11", "12"][i], rgb, bell);
                    }
                }
            }
            [b"104" | b"110" | b"111" | b"112", ..] => {
                self.metadata.update(params);
                changed = true;
            }
            _ => return false,
        }
        if changed {
            self.grid.invalidate_colors();
        }
        true
    }
}
