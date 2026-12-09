use std::io::{self, Write};

use super::Compositor;
use crate::layout::geometry::Rect;
use crate::tui::ansi::paint_runs;
use crate::tui::canvas::BoxRows;
use crate::vt::Color;

/// Where the prefix HUD sits: bottom-right above the status row; `None` when the screen is too small.
pub fn hud_rect(screen_w: u16, screen_h: u16) -> Option<Rect> {
    let box_w: u16 = 30;
    let box_h: u16 = (HUD_ITEMS.len() as u16 + 2).min(screen_h.saturating_sub(2));
    if box_w >= screen_w || box_h < 4 {
        return None;
    }
    let box_x = screen_w.saturating_sub(box_w + 2);
    let box_y = screen_h.saturating_sub(box_h + 1);
    Some(Rect::new(box_x, box_y, box_w, box_h))
}

const HUD_ITEMS: &[(&str, &str)] = &[
    ("c", "new window"),
    ("p", "previous window"),
    ("n", "next window"),
    ("%", "split vertical"),
    ("\"", "split horizontal"),
    ("h", "focus left"),
    ("j", "focus down"),
    ("k", "focus up"),
    ("l", "focus right"),
    ("o", "next pane"),
    ("m", "mark pane"),
    ("z", "toggle zoom"),
    ("[", "copy mode"),
    ("]", "paste buffer"),
    ("f", "find window/pane"),
    ("x", "kill pane"),
    ("d", "detach"),
    ("s", "sessions"),
    ("$", "rename session"),
    (",", "rename window"),
    ("w", "windows"),
    ("?", "help"),
];

const FRAME: Color = Color::Cyan;
const KEY: Color = Color::BrightYellow;
const ARROW: Color = Color::BrightBlack;
const LABEL: Color = Color::BrightCyan;

/// Writes `runs` of text at (`x`, `y`) on the HUD's black background.
fn draw_runs<W: Write>(w: &mut W, x: u16, y: u16, runs: &[(Color, &str)]) -> io::Result<()> {
    paint_runs(w, (x, y), Some(Color::Black), runs)
}

fn draw_hud_header<W: Write>(w: &mut W, x: u16, y: u16, box_w: u16) -> io::Result<()> {
    let rule = "─".repeat(box_w.saturating_sub(2) as usize);
    draw_runs(w, x, y, &[(FRAME, &format!("╭{rule}╮"))])
}

fn draw_hud_row<W: Write>(
    w: &mut W,
    (x, y): (u16, u16),
    box_w: u16,
    (key, desc): (&str, &str),
) -> io::Result<()> {
    let used = 2 + 2 + 3 + 18;
    let pad = " ".repeat((box_w as usize).saturating_sub(used + 1));
    draw_runs(
        w,
        x,
        y,
        &[
            (FRAME, "│ "),
            (KEY, &format!("{key:<2}")),
            (ARROW, " → "),
            (LABEL, &format!("{desc:<18}")),
            (FRAME, &format!("{pad}│")),
        ],
    )
}

fn draw_hud_footer<W: Write>(w: &mut W, x: u16, y: u16, box_w: u16) -> io::Result<()> {
    let footer_text = " ESC close ";
    let dash_count = (box_w as usize).saturating_sub(footer_text.len() + 2);
    draw_runs(
        w,
        x,
        y,
        &[
            (FRAME, &format!("╰{}", "─".repeat(dash_count))),
            (KEY, " ESC "),
            (ARROW, "close"),
            (FRAME, " ╯"),
        ],
    )
}

fn draw_hud_line<W: Write>(out: &mut W, area: Rect, row: u16) -> io::Result<()> {
    let (x, y, width) = (area.x, area.y + row, area.width);
    match row {
        0 => draw_hud_header(out, x, y, width),
        r if r == area.height - 1 => draw_hud_footer(out, x, y, width),
        r => draw_hud_row(out, (x, y), width, HUD_ITEMS[usize::from(r - 1)]),
    }
}

impl Compositor {
    /// Floating popup listing the prefix shortcuts, anchored bottom-right above the status row.
    pub fn draw_shortcut_hud<W: Write>(w: &mut W, screen_w: u16, screen_h: u16) -> io::Result<()> {
        let Some(area) = hud_rect(screen_w, screen_h) else {
            return Ok(());
        };
        for row in 0..area.height {
            draw_hud_line(w, area, row)?;
        }
        Ok(())
    }

    pub(crate) fn draw_cached_hud<W: Write>(
        out: &mut W,
        area: Rect,
        cache: &mut BoxRows,
    ) -> io::Result<()> {
        for row in 0..area.height {
            cache.paint(out, row, |line| draw_hud_line(line, area, row))?;
        }
        Ok(())
    }
}
