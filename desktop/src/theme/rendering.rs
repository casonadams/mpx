//! Device-only terminal rendering. Map an explicitly requested color once
//! per style run and keep application semantics such as conceal intact.
use super::{Palette, TerminalColors, Theme, import::luminance};
use mpx::vt::{CellStyle, Color, VtScreen};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fill {
    #[default]
    Off,
    Auto,
    Always,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rendering {
    pub bold: bool,
    pub italic: bool,
    pub bright_bold: bool,
    pub contrast: bool,
    pub palette_only: bool,
}

impl Default for Rendering {
    fn default() -> Self {
        Self {
            bold: true,
            italic: true,
            bright_bold: false,
            contrast: false,
            palette_only: false,
        }
    }
}

fn distance(a: u32, b: u32) -> i32 {
    let [_, r, g, b] =
        std::array::from_fn(|i| i32::from(a.to_be_bytes()[i]) - i32::from(b.to_be_bytes()[i]));
    2 * r * r + 4 * g * g + b * b
}

fn adequate(one: u32, two: u32) -> bool {
    let a = luminance(one) + 0.05;
    let b = luminance(two) + 0.05;
    a.max(b) >= 3. * a.min(b)
}

pub(crate) fn readable(text: u32, bg: u32) -> u32 {
    if adequate(text, bg) {
        text
    } else if luminance(bg) > 0.18 {
        0
    } else {
        0xffffff
    }
}

fn indexed(index: u8) -> u32 {
    let ramp = [0, 95, 135, 175, 215, 255];
    if index >= 232 {
        return u32::from(index - 232) * 0x0a0a0a + 0x080808;
    }
    let n = usize::from(index.saturating_sub(16));
    u32::from_be_bytes([0, ramp[n / 36], ramp[n / 6 % 6], ramp[n % 6]])
}

impl TerminalColors {
    /// Imported palettes only define terminal colors. Tint the nearby UI
    /// surfaces without giving a theme control over text legibility.
    pub fn interface(&self, tint: bool) -> Palette {
        if !tint {
            return *Theme::System.palette(!self.theme.light());
        }
        let base = *self.theme.palette(false);
        let Some(p) = self.custom.as_ref() else {
            return base;
        };
        let contrast = |one, two| {
            let a = luminance(one) + 0.05;
            let b = luminance(two) + 0.05;
            a.max(b) >= 4.5 * a.min(b)
        };
        let mut colors = base;
        for strength in (1..=4).rev() {
            let mix = |color: u32| {
                let channel = |shift: u32| {
                    let (x, y) = ((color >> shift) & 255, (p.background >> shift) & 255);
                    ((x * (16 - strength) + y * strength) / 16) << shift
                };
                channel(16) | channel(8) | channel(0)
            };
            let candidate = Palette {
                base: mix(base.base),
                raised: mix(base.raised),
                sidebar: mix(base.sidebar),
                active: mix(base.active),
                line: mix(base.line),
                hover: mix(base.hover),
                ..base
            };
            if contrast(candidate.text, candidate.base)
                && contrast(candidate.muted, candidate.sidebar)
                && contrast(candidate.danger, candidate.raised)
                && contrast(candidate.warning, candidate.raised)
                && contrast(candidate.accent, candidate.active)
                && contrast(candidate.accent, candidate.base)
            {
                colors = candidate;
                break;
            }
        }
        if let Some(accent) = p.slot(4)
            && contrast(accent, colors.base)
            && contrast(accent, colors.active)
        {
            colors.accent = accent;
        }
        for (slot, color) in colors.ansi.iter_mut().enumerate() {
            if let Some(custom) = p.slot(slot as u8)
                && contrast(custom, colors.sidebar)
                && contrast(custom, colors.raised)
            {
                *color = custom;
            }
        }
        colors
    }

    pub fn resolve(&self, color: Color) -> u32 {
        match color {
            Color::Rgb(r, g, b) => u32::from_be_bytes([0, r, g, b]),
            Color::Indexed(n) => self.slot(n).unwrap_or_else(|| indexed(n)),
            c => self
                .slot(c.named_slot().unwrap_or(7))
                .unwrap_or(self.foreground()),
        }
    }

    pub fn foreground(&self) -> u32 {
        self.custom
            .as_ref()
            .map_or_else(|| self.theme.palette(false).text, |p| p.foreground)
    }

    fn closest(&self, fg: u32, bg: u32) -> u32 {
        (0..16)
            .filter_map(|i| self.slot(i))
            .filter(|&c| adequate(c, bg))
            .min_by_key(|&color| distance(fg, color))
            .unwrap_or_else(|| readable(self.foreground(), bg))
    }

    pub fn text(&self, cell: CellStyle) -> Option<Color> {
        let opts = self.rendering;
        let original = cell.fg.map(|c| match c {
            Color::Indexed(n @ 0..=7) if cell.bold && opts.bright_bold => Color::Indexed(n + 8),
            named if cell.bold && opts.bright_bold => named
                .named_slot()
                .filter(|&n| n < 8)
                .map_or(c, |n| Color::Indexed(n + 8)),
            c => c,
        });
        if cell.conceal || !(opts.contrast || opts.palette_only) {
            return original;
        }
        let fg = original.map_or_else(|| self.foreground(), |c| self.resolve(c));
        let bg = cell
            .bg
            .map_or_else(|| self.background(), |c| self.resolve(c));
        if fg == bg {
            return original;
        }
        let map =
            opts.palette_only && matches!(original, Some(Color::Rgb(..) | Color::Indexed(16..)));
        if !map && adequate(fg, bg) {
            return original;
        }
        let [_, r, g, b] = self.closest(fg, bg).to_be_bytes();
        Some(Color::Rgb(r, g, b))
    }

    /// Use the color shared by the left and right edges. A single
    /// selected row or a status bar must not recolor the entire frame.
    pub fn padding(&self, screen: &VtScreen, mode: Fill) -> Option<u32> {
        let grid = screen.grid();
        if mode == Fill::Off || mode == Fill::Auto && !grid.alternate_screen() {
            return None;
        }
        let overrides = screen.color_overrides();
        let edge = |x, y| {
            let style = grid.line_cell(grid.history_len() + y, x)?.style;
            let style = overrides.map_or(style, |o| o.style(style));
            if style.reverse { style.fg } else { style.bg }
        };
        let mut colors = Vec::with_capacity(6);
        for row in [grid.rows / 4, grid.rows / 2, grid.rows * 3 / 4] {
            for col in [0, grid.cols.saturating_sub(1)] {
                if let Some(c) = edge(col, row) {
                    colors.push(self.resolve(c));
                }
            }
        }
        colors
            .iter()
            .copied()
            .find(|c| colors.iter().filter(|v| *v == c).count() >= 4)
    }
}
