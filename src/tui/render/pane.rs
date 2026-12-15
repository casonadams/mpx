use std::io::{self, Write};

use super::Compositor;
use super::colors::PaneColors;
use super::selection::SelectionRange;
use crate::layout::geometry::Rect;
use crate::style::color::{Palette, from_terminal_palette, inactive_color};
use crate::tui::ansi::{self, Layer};
use crate::tui::canvas::Canvas;
use crate::vt::grid::Grid;
use crate::vt::{Cell, CellStyle, Color as VtColor};

pub struct RenderPaneContext<'a> {
    pub rect: Rect,
    pub grid: &'a Grid,
    pub selection: Option<&'a SelectionRange>,
    pub scroll_offset: usize,
    pub badge: Option<&'a str>,
    pub dimmed: bool,
    pub dim_factor: f32,
    pub active_fg: Option<VtColor>,
    pub active_bg: Option<VtColor>,
    pub inactive_fg: Option<VtColor>,
    pub inactive_bg: Option<VtColor>,
    /// What a default-colored cell is: the configured active color, else the host terminal's.
    pub default_fg: Option<VtColor>,
    pub default_bg: Option<VtColor>,
    /// The terminal's own ANSI colors, when it reported them; dimming starts from these.
    pub palette: &'a Palette,
    /// Program and client colors of this pane, resolved before dimming.
    pub overrides: Option<crate::vt::ColorOverrides<'a>>,
}

impl<'a> RenderPaneContext<'a> {
    pub fn from_config(
        colors: &'a PaneColors,
        rect: Rect,
        grid: &'a Grid,
        selection: Option<&'a SelectionRange>,
        scroll_offset: usize,
        badge: Option<&'a str>,
        dimmed: bool,
    ) -> Self {
        Self {
            rect,
            grid,
            selection,
            scroll_offset,
            badge,
            dimmed,
            dim_factor: colors.dim_factor,
            active_fg: colors.active_fg,
            active_bg: colors.active_bg,
            inactive_fg: colors.inactive_fg,
            inactive_bg: colors.inactive_bg,
            default_fg: colors.active_fg.or(colors.host_fg),
            default_bg: colors.active_bg.or(colors.host_bg),
            palette: &colors.host_palette,
            overrides: None,
        }
    }
}

pub(crate) struct RowBatch {
    next: usize,
    first_row: usize,
    limit: usize,
    cells: Vec<Cell>,
}

impl RowBatch {
    pub(crate) fn new(limit: usize) -> Self {
        Self {
            next: 0,
            first_row: 0,
            limit,
            cells: Vec::new(),
        }
    }
}

fn pane_row(rect: Rect, row: usize) -> Rect {
    Rect::new(rect.x, rect.y + row as u16, rect.width, 1)
}

impl Compositor {
    /// Draws a pane's cells (with selection, scroll offset and badge) into its rect on `canvas`.
    pub fn draw_pane_content<W: Write>(
        canvas: &mut Canvas,
        w: &mut W,
        ctx: RenderPaneContext<'_>,
    ) -> io::Result<()> {
        Self::draw_pane_rows(canvas, w, ctx, false, 0)
    }

    pub(crate) fn draw_pane_rows<W: Write>(
        canvas: &mut Canvas,
        w: &mut W,
        mut ctx: RenderPaneContext<'_>,
        cache_rows: bool,
        first_row: usize,
    ) -> io::Result<()> {
        // A short viewer scrolls through the hidden part of the live
        // screen before reaching the grid's actual scrollback.
        let mut batch = RowBatch::new(usize::MAX);
        batch.first_row = first_row.saturating_sub(ctx.scroll_offset);
        ctx.scroll_offset = ctx.scroll_offset.saturating_sub(first_row);
        Self::draw_pane_batch(canvas, w, &ctx, cache_rows, &mut batch).map(|_| ())
    }

    #[cfg(unix)]
    pub(crate) fn repaint_at_least(
        canvas: &Canvas,
        ctx: &RenderPaneContext<'_>,
        cells: usize,
    ) -> bool {
        let threshold = cells.div_ceil(usize::from(ctx.rect.width));
        (0..usize::from(ctx.rect.height))
            .filter(|&row| {
                !ctx.grid.row_stamp(row).is_some_and(|stamp| {
                    canvas.has_pane_row(pane_row(ctx.rect, row), stamp, ctx.dimmed)
                })
            })
            .nth(threshold - 1)
            .is_some()
    }

    pub(crate) fn draw_pane_batch<W: Write>(
        canvas: &mut Canvas,
        w: &mut W,
        ctx: &RenderPaneContext<'_>,
        cache_rows: bool,
        batch: &mut RowBatch,
    ) -> io::Result<bool> {
        let badge_chars = ctx.badge.map(|b| b.chars().collect::<Vec<char>>());
        let badge_info = badge_chars.as_ref().and_then(|chars| {
            if (ctx.rect.width as usize) > chars.len() + 1 {
                let start_col = (ctx.rect.width as usize) - chars.len() - 1;
                Some((start_col, chars.as_slice()))
            } else {
                None
            }
        });
        let mut left = batch.limit;
        for row in batch.next..ctx.rect.height as usize {
            let area = pane_row(ctx.rect, row);
            let source = batch.first_row + row;
            let stamp = cache_rows.then(|| ctx.grid.row_stamp(source)).flatten();
            if stamp.is_some_and(|stamp| canvas.has_pane_row(area, stamp, ctx.dimmed)) {
                continue;
            }
            if left == 0 {
                batch.next = row;
                return Ok(false);
            }
            left -= 1;
            let abs_row = ctx.grid.abs_line(source, ctx.scroll_offset);
            batch.cells.clear();
            batch.cells.extend(
                (0..ctx.rect.width as usize)
                    .map(|col| cell_content(col, source, abs_row, ctx, badge_info)),
            );
            canvas.put_row(w, area.x, area.y, &batch.cells)?;
            if let Some(stamp) = stamp {
                canvas.remember_pane_row(area, stamp, ctx.dimmed);
            }
        }
        Ok(true)
    }

    pub fn draw_copy_mode_badge<W: Write>(
        w: &mut W,
        rect: Rect,
        mode_label: &str,
        scroll_offset: usize,
        total_history: usize,
    ) -> io::Result<()> {
        let text = format!(
            " [{} | -{}/{} lines | y: yank | q: exit] ",
            mode_label, scroll_offset, total_history
        );
        let badge_x = (rect.x + rect.width).saturating_sub(text.len() as u16 + 1);
        if badge_x >= rect.x {
            ansi::move_to(w, badge_x, rect.y)?;
            ansi::set_color(w, HIGHLIGHT_BG, Layer::Background)?;
            ansi::set_color(w, HIGHLIGHT_FG, Layer::Foreground)?;
            w.write_all(text.as_bytes())?;
            w.write_all(ansi::RESET)?;
        }
        Ok(())
    }
}

fn cell_content(
    col: usize,
    row: usize,
    abs_row: usize,
    ctx: &RenderPaneContext<'_>,
    badge_info: Option<(usize, &[char])>,
) -> Cell {
    if row == 0
        && let Some((b_start, b_chars)) = badge_info
        && col >= b_start
        && col < b_start + b_chars.len()
    {
        return highlighted(b_chars[col - b_start]);
    }
    let mut cell = ctx
        .grid
        .get_cell_scrolled(col, row, ctx.scroll_offset)
        .unwrap_or_default();
    if let Some(colors) = ctx.overrides {
        cell.style = colors.style(cell.style);
    }
    if ctx.selection.is_some_and(|s| s.contains_abs(col, abs_row)) {
        Cell {
            style: highlighted(cell.c).style,
            ..cell
        }
    } else if ctx.dimmed {
        Cell {
            style: CellStyle {
                fg: inactive_color(
                    cell.style.fg.map(|c| from_terminal_palette(c, ctx.palette)),
                    ctx.inactive_fg,
                    ctx.default_fg,
                    ctx.dim_factor,
                ),
                bg: inactive_color(
                    cell.style.bg.map(|c| from_terminal_palette(c, ctx.palette)),
                    ctx.inactive_bg,
                    ctx.default_bg,
                    ctx.dim_factor,
                ),
                bold: false,
                ..cell.style
            },
            ..cell
        }
    } else {
        apply_active_style(cell, ctx.active_fg, ctx.active_bg)
    }
}

pub fn apply_active_style(
    cell: Cell,
    active_fg: Option<VtColor>,
    active_bg: Option<VtColor>,
) -> Cell {
    let fg = cell.style.fg.or(active_fg);
    let bg = cell.style.bg.or(active_bg);
    if fg == cell.style.fg && bg == cell.style.bg {
        cell
    } else {
        Cell {
            style: CellStyle {
                fg,
                bg,
                ..cell.style
            },
            ..cell
        }
    }
}

/// Black on orange, for badges and copy-mode selection.
const HIGHLIGHT_FG: VtColor = VtColor::Black;
const HIGHLIGHT_BG: VtColor = VtColor::Rgb(255, 140, 0);

fn highlighted(c: char) -> Cell {
    Cell {
        c,
        style: CellStyle {
            fg: Some(HIGHLIGHT_FG),
            bg: Some(HIGHLIGHT_BG),
            ..CellStyle::default()
        },
        ..Cell::default()
    }
}
