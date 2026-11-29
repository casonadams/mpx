//! The escape sequences the TUI writes to the terminal it runs in.
use std::io::{self, Write};

use crate::vt::Color;

/// SGR 0: every attribute and colour back to the terminal's default.
pub const RESET: &[u8] = b"\x1b[0m";
pub const BOLD: &[u8] = b"\x1b[1m";
pub const DIM: &[u8] = b"\x1b[2m";
pub const ITALIC: &[u8] = b"\x1b[3m";
pub const UNDERLINE: &[u8] = b"\x1b[4m";
pub const REVERSE: &[u8] = b"\x1b[7m";
pub const HIDE_CURSOR: &[u8] = b"\x1b[?25l";
pub const SHOW_CURSOR: &[u8] = b"\x1b[?25h";

/// Which colour an SGR colour parameter sets; the value is the SGR base of its 30-37 or 40-47 range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layer {
    Foreground = 30,
    Background = 40,
}

/// CUP: moves the cursor to the zero-based cell (`x`, `y`).
pub fn move_to<W: Write>(out: &mut W, x: u16, y: u16) -> io::Result<()> {
    write!(out, "\x1b[{};{}H", u32::from(y) + 1, u32::from(x) + 1)
}

/// Writes `runs` of text from (`x`, `y`), each in its own foreground colour, on `bg` or the
/// terminal's default background, then resets every attribute.
pub fn paint_runs<W: Write>(
    out: &mut W,
    (x, y): (u16, u16),
    bg: Option<Color>,
    runs: &[(Color, &str)],
) -> io::Result<()> {
    move_to(out, x, y)?;
    if let Some(bg) = bg {
        set_color(out, bg, Layer::Background)?;
    }
    for (color, text) in runs {
        set_color(out, *color, Layer::Foreground)?;
        out.write_all(text.as_bytes())?;
    }
    out.write_all(RESET)
}

/// One SGR sequence that sets `color` on `layer`, leaving every other attribute as it is.
pub fn set_color<W: Write>(out: &mut W, color: Color, layer: Layer) -> io::Result<()> {
    out.write_all(b"\x1b[")?;
    write_color_param(out, color, layer)?;
    out.write_all(b"m")
}

/// The SGR parameters that select `color` on `layer`: 30-37 and 90-97 (40-47 and 100-107) for
/// the named colours, `38;5;n` (`48;5;n`) for indexed ones and `38;2;r;g;b` (`48;2;...`) for RGB.
pub fn write_color_param<W: Write>(out: &mut W, color: Color, layer: Layer) -> io::Result<()> {
    let base = layer as u8;
    match color {
        Color::Indexed(i) => write!(out, "{};5;{i}", base + 8),
        Color::Rgb(r, g, b) => write!(out, "{};2;{r};{g};{b}", base + 8),
        named => {
            let slot = named.named_slot().unwrap_or_default();
            let code = if slot < 8 {
                base + slot
            } else {
                base + 60 + slot - 8
            };
            write!(out, "{code}")
        }
    }
}
