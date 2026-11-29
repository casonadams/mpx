use std::io::{self, Write};

use crate::tui::ansi::{Layer, write_color_param};
use crate::vt::{CellStyle, Color, LinkId, Underline};

/// One SGR sequence that fully specifies `style`, starting from a reset so no attribute leaks.
pub fn write_sgr<W: Write>(out: &mut W, style: &CellStyle) -> io::Result<()> {
    out.write_all(b"\x1b[0")?;
    if style.bold {
        out.write_all(b";1")?;
    }
    if style.faint {
        out.write_all(b";2")?;
    }
    if style.italic {
        out.write_all(b";3")?;
    }
    for (on, code) in [
        (style.blink, &b";5"[..]),
        (style.conceal, b";8"),
        (style.strike, b";9"),
    ] {
        if on {
            out.write_all(code)?;
        }
    }
    match style.underline {
        Underline::None => {}
        Underline::Single => out.write_all(b";4")?,
        Underline::Double => out.write_all(b";4:2")?,
        Underline::Curly => out.write_all(b";4:3")?,
        Underline::Dotted => out.write_all(b";4:4")?,
        Underline::Dashed => out.write_all(b";4:5")?,
    }
    if style.reverse {
        out.write_all(b";7")?;
    }
    for (color, layer) in [(style.fg, Layer::Foreground), (style.bg, Layer::Background)] {
        if let Some(color) = color {
            out.write_all(b";")?;
            write_color_param(out, color, layer)?;
        }
    }
    if let Some(color) = style.underline_color {
        write_underline_color(out, color)?;
    }
    out.write_all(b"m")
}

/// OSC 8: starts the hyperlink `link`, or ends the current one when `None`.
pub(super) fn write_link<W: Write>(out: &mut W, link: Option<LinkId>) -> io::Result<()> {
    match link {
        Some(id) => id.with_body(|body| write!(out, "\x1b]8;{body}\x1b\\")),
        None => out.write_all(b"\x1b]8;;\x1b\\"),
    }
}

/// An underline colour, in the colon forms terminals read as SGR 58 (`58:5:n`, `58:2::r:g:b`).
fn write_underline_color<W: Write>(out: &mut W, color: Color) -> io::Result<()> {
    match color {
        Color::Rgb(r, g, b) => write!(out, ";58:2::{r}:{g}:{b}"),
        Color::Indexed(i) => write!(out, ";58:5:{i}"),
        named => write!(out, ";58:5:{}", named.named_slot().unwrap_or_default()),
    }
}
