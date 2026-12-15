//! Capture the visible grid and its scrollback at one pane-actor boundary.
//! Text, VT and HTML have different whitespace and attribute semantics.
use crate::vt::{
    Cell, CellStyle, Color, Grid, LinkId, Underline, VtScreen, capture::push_separate_sgr,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fmt::Write;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    #[default]
    Text,
    Vt,
    Html,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Capture {
    pub format: Format,
    pub trim: bool,
    pub unwrap: bool,
    pub extra_charsets: bool,
    pub extra_cursor: bool,
    pub extra_hyperlink: bool,
    pub extra_keyboard: bool,
    pub extra_kitty_keyboard: bool,
    pub extra_modes: bool,
    pub extra_palette: bool,
    pub extra_protection: bool,
    pub extra_pwd: bool,
    pub extra_scrolling_region: bool,
    pub extra_style: bool,
    pub extra_tabstops: bool,
}

const LIMIT: usize = 16 * 1024 * 1024;

impl Capture {
    pub fn render(&self, history: &Grid, live: &VtScreen) -> Result<String, String> {
        let grid = live.grid();
        let kept = if grid.alternate_screen() {
            0
        } else {
            history.history_len()
        };
        let mut out = String::new();
        if self.format == Format::Html {
            out.push_str("<div style=\"font-family: monospace; white-space: pre;\">");
        }
        if self.format == Format::Vt {
            self.header(&mut out, live);
        }
        if self.format == Format::Vt && self.extra_tabstops {
            out.push_str("\x1b[3g");
            for (n, stop) in grid.tab_stops().iter().enumerate() {
                if *stop && n > 0 {
                    let _ = write!(out, "\x1b[{}G\x1bH", n + 1);
                }
            }
            out.push_str("\x1b[H")
        }
        let newline = if self.format == Format::Vt {
            "\r\n"
        } else {
            "\n"
        };
        let mut end = out.len();
        for i in 0..kept + grid.rows {
            let (g, y) = if i < kept {
                (history, i)
            } else {
                (grid, grid.history_len() + i - kept)
            };
            let Some(cells) = g.line_cells(y) else {
                continue;
            };
            let join = self.unwrap && g.line_wrapped(y);
            let len = if join {
                cells.len()
            } else if self.trim && self.format == Format::Text {
                cells
                    .iter()
                    .rposition(|cell| cell.c != ' ' || cell.combining.is_some())
                    .map_or(0, |x| x + 1)
            } else {
                cells
                    .iter()
                    .rposition(|cell| cell.printed_space || *cell != Cell::default())
                    .map_or(0, |x| x + 1)
            };
            self.line(&mut out, &cells[..len])?;
            if len != 0 {
                end = out.len();
            }
            if !join && i + 1 < kept + grid.rows {
                out.push_str(newline)
            }
        }
        if self.trim || self.format != Format::Vt {
            out.truncate(end)
        }
        if self.format == Format::Html {
            out.push_str("</div>")
        }
        if self.format == Format::Vt {
            self.trailer(&mut out, live)
        }
        Ok(out)
    }

    fn line(&self, out: &mut String, cells: &[Cell]) -> Result<(), String> {
        let mut pen = Pen::default();
        let mut gap = 0;
        for cell in cells {
            if out.len() > LIMIT {
                return Err("capture exceeds 16 MiB".into());
            }
            if cell.is_wide_spacer() {
                continue;
            }
            if !cell.printed_space && *cell == Cell::default() {
                if self.format == Format::Vt {
                    gap += 1
                } else {
                    out.push(' ')
                }
                continue;
            }
            if self.format == Format::Vt && gap > 0 {
                let _ = write!(out, "\x1b[{gap}C");
                gap = 0;
            }
            if self.format != Format::Text {
                pen.change(out, self.format, cell.style);
            }
            if self.format == Format::Html {
                html_char(out, cell.c);
                if let Some(marks) = cell.combining {
                    marks.with_str(|s| s.chars().for_each(|c| html_char(out, c)));
                }
            } else {
                cell.push_text(out);
            }
        }
        pen.change(out, self.format, CellStyle::default());
        Ok(())
    }

    fn header(&self, out: &mut String, live: &VtScreen) {
        if self.extra_palette {
            let meta = live.metadata();
            for (i, base) in crate::vt::parser::PALETTE.iter().enumerate() {
                let index = i as u8;
                let [r, g, b] = meta
                    .palette
                    .get(&index)
                    .or_else(|| live.theme()?.palette.get(&index))
                    .copied()
                    .unwrap_or(*base);
                let _ = write!(out, "\x1b]4;{i};rgb:{r:02x}/{g:02x}/{b:02x}\x1b\\");
            }
            for (i, color) in meta.colors.iter().enumerate() {
                if let Some([r, g, b]) = color {
                    let _ = write!(out, "\x1b]{};rgb:{r:02x}/{g:02x}/{b:02x}\x1b\\", 10 + i);
                }
            }
        }
        if self.extra_modes {
            for (_, number, ansi, set, default) in live.settings() {
                if set != default {
                    let _ = write!(
                        out,
                        "\x1b[{}{number}{}",
                        if ansi { "" } else { "?" },
                        if set { 'h' } else { 'l' }
                    );
                }
            }
        }
    }

    fn trailer(&self, out: &mut String, live: &VtScreen) {
        let grid = live.grid();
        let modes = live.modes();
        let meta = live.metadata();
        if self.extra_keyboard && modes.modify_other_keys != 0 {
            let _ = write!(out, "\x1b[>4;{}m", modes.modify_other_keys);
        }
        if self.extra_pwd && !meta.pwd.is_empty() {
            let _ = write!(out, "\x1b]7;{}\0\x1b\\", meta.pwd);
        }
        if self.extra_scrolling_region
            && (grid.scroll_top != 0 || grid.scroll_bottom + 1 != grid.rows)
        {
            let _ = write!(
                out,
                "\x1b[{};{}r",
                grid.scroll_top + 1,
                grid.scroll_bottom + 1
            );
        }
        if self.extra_cursor {
            let _ = write!(
                out,
                "\x1b[{};{}H",
                grid.cursor.y + 1,
                (grid.cursor.x + 1).min(grid.cols)
            );
        }
        if self.extra_style {
            push_separate_sgr(out, grid.current_style)
        }
        if self.extra_hyperlink && grid.current_style.link.is_some() {
            vt_link(out, grid.current_style.link);
        }
        if self.extra_protection && meta.protected {
            out.push_str("\x1b[1\"q");
        }
        if self.extra_kitty_keyboard && modes.kitty_keys != 0 {
            let _ = write!(out, "\x1b[={};1u", modes.kitty_keys);
        }
        if self.extra_charsets {
            let (g0, g1, shift) = live.dec_graphics(false);
            if g0 {
                out.push_str("\x1b(0")
            }
            if g1 {
                out.push_str("\x1b)0")
            }
            if shift {
                out.push('\x0e')
            }
        }
    }
}

#[derive(Default)]
struct Pen {
    style: CellStyle,
    link: Option<LinkId>,
    anchor: bool,
}

impl Pen {
    fn change(&mut self, out: &mut String, format: Format, mut to: CellStyle) {
        let link = to.link.take();
        if self.link != link {
            match format {
                Format::Vt => vt_link(out, link),
                Format::Html => {
                    html_style(out, self.style, CellStyle::default());
                    self.style = CellStyle::default();
                    if self.anchor {
                        out.push_str("</a>");
                    }
                    self.anchor = link.is_some_and(|id| html_link(out, id));
                }
                Format::Text => (),
            }
            self.link = link;
        }
        if self.style != to {
            match format {
                Format::Vt => push_separate_sgr(out, to),
                Format::Html => html_style(out, self.style, to),
                Format::Text => (),
            }
            self.style = to;
        }
    }
}

fn vt_link(out: &mut String, link: Option<LinkId>) {
    out.push_str("\x1b]8;");
    if let Some(id) = link {
        id.with_body(|body| out.push_str(body))
    } else {
        out.push(';')
    }
    out.push_str("\x1b\\");
}

fn html_char(out: &mut String, c: char) {
    match c {
        '&' => out.push_str("&amp;"),
        '<' => out.push_str("&lt;"),
        '>' => out.push_str("&gt;"),
        _ => out.push(c),
    }
}

fn html_link(out: &mut String, link: LinkId) -> bool {
    link.with_body(|body| {
        let Some((_, url)) = body.split_once(';') else {
            return false;
        };
        if !url.starts_with("https://") && !url.starts_with("http://") {
            return false;
        }
        out.push_str("<a href=\"");
        for c in url.chars() {
            match c {
                '"' => out.push_str("&quot;"),
                '\'' => out.push_str("&#39;"),
                _ => html_char(out, c),
            }
        }
        out.push_str("\">");
        true
    })
}

fn html_color(out: &mut String, key: &str, color: Option<Color>) {
    let Some(color) = color else { return };
    match color {
        Color::Rgb(r, g, b) => {
            let _ = write!(out, "{key}: rgb({r}, {g}, {b});");
        }
        _ => {
            let slot = match color {
                Color::Indexed(i) => i,
                _ => color.named_slot().unwrap_or_default(),
            };
            let _ = write!(out, "{key}: var(--vt-palette-{slot});");
        }
    }
}

fn html_style(out: &mut String, from: CellStyle, to: CellStyle) {
    if from != CellStyle::default() {
        out.push_str("</div>")
    }
    if to == CellStyle::default() {
        return;
    }
    // Emit only fixed CSS and numeric colors. A terminal title, hyperlink,
    // or any text supplied by the program must never become HTML markup.
    out.push_str("<div style=\"display: inline;");
    html_color(out, "color", to.fg);
    html_color(out, "background-color", to.bg);
    if to.is_underlined() || to.strike || to.blink {
        out.push_str("text-decoration-line:");
        if to.is_underlined() {
            out.push_str(" underline")
        }
        if to.strike {
            out.push_str(" line-through")
        }
        if to.blink {
            out.push_str(" blink")
        }
        out.push(';');
    }
    html_color(out, "text-decoration-color", to.underline_color);
    if to.is_underlined() {
        let line = match to.underline {
            Underline::Curly => "wavy",
            Underline::Double => "double",
            Underline::Dashed => "dashed",
            Underline::Dotted => "dotted",
            _ => "solid",
        };
        let _ = write!(out, "text-decoration-style: {line};");
    }
    for (active, css) in [
        (to.bold, "font-weight: bold;"),
        (to.italic, "font-style: italic;"),
        (to.faint, "opacity: 0.5;"),
        (to.conceal, "visibility: hidden;"),
        (to.reverse, "filter: invert(100%);"),
    ] {
        if active {
            out.push_str(css)
        }
    }
    out.push_str("\">");
}

pub fn modes(live: &VtScreen) -> Value {
    let modes = live
        .settings()
        .map(|(name, number, ansi, set, default)| {
            let mut mode = json!({"name":name,"number":number,"set":set});
            if ansi {
                mode["ansi"] = json!(true)
            }
            if default {
                mode["default"] = json!(true)
            }
            mode
        })
        .collect::<Vec<_>>();
    json!({"screen":if live.grid().alternate_screen(){"alternate"}else{"primary"},"modes":modes})
}
