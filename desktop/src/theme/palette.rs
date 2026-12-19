//! Derive window colors once when a palette changes. The terminal keeps
//! the original values, even when an icon needs more contrast than a cell.
use super::{Palette, TerminalColors, Theme, import::luminance};

fn mix(a: u32, b: u32, percent: u32) -> u32 {
    let channel = |n: u32| {
        let x = (a >> n) & 255;
        let y = (b >> n) & 255;
        ((x * (100 - percent) + y * percent + 50) / 100) << n
    };
    channel(16) | channel(8) | channel(0)
}

fn contrast(a: u32, b: u32) -> f64 {
    let a = luminance(a) + 0.05;
    let b = luminance(b) + 0.05;
    a.max(b) / a.min(b)
}

impl TerminalColors {
    pub fn interface(&self, tint: bool) -> Palette {
        if !tint {
            return *Theme::System.palette(!self.theme.light());
        }
        let fallback = *self.theme.palette(false);
        let Some(custom) = &self.custom else {
            return fallback;
        };
        let ansi = std::array::from_fn(|i| custom.slot(i as u8).unwrap_or(fallback.ansi[i]));
        Palette::matching(custom.background, custom.foreground, custom.selection, ansi)
    }
}

impl Palette {
    pub(super) fn matching(
        base: u32,
        foreground: u32,
        selection: Option<u32>,
        ansi: [u32; 16],
    ) -> Self {
        // For a mid-tone background the terminal foreground may have very
        // little contrast. Keep the exact base and shade surfaces away from
        // the readable end of the scale when shading toward it would fail.
        let ink = if luminance(base) > 0.18 { 0 } else { 0xffffff };
        let surface = |toward, amount| {
            let shade = mix(base, toward, amount);
            if contrast(ink, shade) >= 4.5 {
                shade
            } else {
                mix(base, ink ^ 0xffffff, amount)
            }
        };
        let sidebar = surface(foreground, 5);
        let raised = surface(foreground, 9);
        let hover = surface(foreground, 13);
        // Some terminal selections reverse foreground and background.
        // Tabs keep a single text color in both states.
        let active = selection
            .filter(|&s| {
                (1.12..=1.8).contains(&contrast(base, s))
                    && contrast(foreground, s) >= 4.5
                    && contrast(ink, s) >= 4.5
            })
            .unwrap_or_else(|| surface(ansi[4], 24));
        let surfaces = [base, sidebar, raised, hover, active];
        let readable = |color| {
            (0..20)
                .map(|i| mix(color, ink, i * 5))
                .find(|&c| surfaces.iter().all(|&bg| contrast(c, bg) >= 4.5))
                .unwrap_or(ink)
        };
        let text = readable(foreground);
        let ansi = ansi.map(readable);
        Self {
            base,
            sidebar,
            raised,
            active,
            hover,
            line: mix(base, text, 23),
            text,
            muted: readable(mix(base, text, 70)),
            accent: ansi[4],
            danger: ansi[1],
            warning: ansi[3],
            ansi,
        }
    }
}

/// A shell can supply its own defaults with OSC 10 and 11, or the server
/// can supply them in a snapshot. A single colored cell, cursor or palette
/// edit is not a request to change the appearance of the whole window.
#[derive(Clone, Copy, Default, PartialEq)]
pub(crate) struct PaneColors {
    pub background: Option<u32>,
    foreground: Option<u32>,
    slots: [Option<u32>; 16],
}

impl PaneColors {
    pub fn read(screen: &mpx::vt::VtScreen) -> Self {
        use mpx::vt::{CellStyle, Color};
        let Some(overrides) = screen.color_overrides() else {
            return Self::default();
        };
        let value = |color| match color {
            Some(Color::Rgb(r, g, b)) => Some(u32::from_be_bytes([0, r, g, b])),
            _ => None,
        };
        let defaults = overrides.style(CellStyle::default());
        let mut result = Self {
            foreground: value(defaults.fg),
            background: value(defaults.bg),
            ..Self::default()
        };
        if result.foreground.is_some() && result.background.is_some() {
            for (i, pair) in result.slots.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                let slot = (2 * i) as u8;
                let colors = overrides.style(CellStyle {
                    fg: Some(Color::Indexed(slot)),
                    bg: Some(Color::Indexed(slot + 1)),
                    ..CellStyle::default()
                });
                pair[0] = value(colors.fg);
                pair[1] = value(colors.bg);
            }
        }
        result
    }

    pub fn palette(&self) -> Option<Palette> {
        let (bg, fg) = (self.background?, self.foreground?);
        if contrast(bg, fg) < 2. {
            return None;
        }
        let fallback = Theme::System.palette(luminance(bg) < luminance(fg));
        let ansi = std::array::from_fn(|i| self.slots[i].unwrap_or(fallback.ansi[i]));
        Some(Palette::matching(bg, fg, None, ansi))
    }
}
