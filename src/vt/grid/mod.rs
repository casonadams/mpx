mod cell;
mod edit;
mod history;
mod marks;
mod resize;
mod screen;
mod scroll;
mod tabs;

use std::collections::VecDeque;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

pub use cell::{Cell, CellStyle, Color, Underline, WIDE_SPACER, char_width};
pub use history::HistoryRow;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cursor {
    pub x: usize,
    pub y: usize,
    pub visible: bool,
}

impl Default for Cursor {
    fn default() -> Self {
        Self {
            x: 0,
            y: 0,
            visible: true,
        }
    }
}

/// The cursor style a program picks with DECSCUSR (`CSI Ps SP q`); `Default` is the terminal's own.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum CursorShape {
    #[default]
    Default = 0,
    BlinkingBlock = 1,
    SteadyBlock = 2,
    BlinkingUnderline = 3,
    SteadyUnderline = 4,
    BlinkingBar = 5,
    SteadyBar = 6,
}

impl CursorShape {
    /// The shape DECSCUSR parameter `ps` selects, if it names one.
    pub fn from_param(ps: u16) -> Option<Self> {
        Some(match ps {
            0 => Self::Default,
            1 => Self::BlinkingBlock,
            2 => Self::SteadyBlock,
            3 => Self::BlinkingUnderline,
            4 => Self::SteadyUnderline,
            5 => Self::BlinkingBar,
            6 => Self::SteadyBar,
            _ => return None,
        })
    }

    /// The DECSCUSR sequence that selects this shape.
    pub fn sequence(self) -> String {
        format!("\x1b[{} q", self as u8)
    }
}

/// How far the content of rows `top..=bottom` moved since it was last taken: `lines` up when
/// positive, down when negative. Lets a renderer scroll the terminal instead of repainting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScrollHint {
    pub top: usize,
    pub bottom: usize,
    pub lines: isize,
}

/// What DECSC saves and DECRC restores: the cursor, the rendition and origin mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SavedCursor {
    pub cursor: Cursor,
    pub style: CellStyle,
    pub origin_mode: bool,
}

/// A shell-integration mark (OSC 133): where a prompt starts (`A`) or command output starts (`C`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellMark {
    Prompt,
    Output,
}

// A paint stamp follows the cells through scrolling and expires on mutable access.
#[derive(Debug, Clone)]
struct ScreenRow {
    cells: RowCells,
    stamp: u64,
}

// Fresh panes often spend their whole lifetime without touching the
// alternate screen or most of the primary screen. Share those blank rows.
// Written rows use a plain Vec so editing a hot cell needs no atomics.
#[derive(Debug, Clone)]
enum RowCells {
    Blank(Arc<Vec<Cell>>),
    Written(Vec<Cell>),
}

impl ScreenRow {
    fn blank(cols: usize) -> Self {
        // Sessions often create many panes of the same width on one
        // reactor thread. Keep only a weak reference to the last width.
        thread_local! {
            static LAST: std::cell::RefCell<std::sync::Weak<Vec<Cell>>> =
                const { std::cell::RefCell::new(std::sync::Weak::new()) };
        }
        let row = LAST.with_borrow_mut(|last| {
            if let Some(row) = last.upgrade()
                && row.len() == cols
            {
                return row;
            }
            let row = Arc::new(vec![Cell::default(); cols]);
            *last = Arc::downgrade(&row);
            row
        });
        Self {
            cells: RowCells::Blank(row),
            stamp: 0,
        }
    }

    // Erasing an already blank row only changes it when a background
    // colour is active. Keep written rows allocated for their next repaint.
    fn erase(&mut self, blank: Cell) {
        if blank.style.bg.is_some() || matches!(self.cells, RowCells::Written(_)) {
            self.fill(blank);
        }
    }
}

impl From<Vec<Cell>> for ScreenRow {
    fn from(cells: Vec<Cell>) -> Self {
        Self {
            cells: RowCells::Written(cells),
            stamp: 0,
        }
    }
}

impl Deref for ScreenRow {
    type Target = Vec<Cell>;

    fn deref(&self) -> &Self::Target {
        match &self.cells {
            RowCells::Blank(row) => row,
            RowCells::Written(row) => row,
        }
    }
}

impl DerefMut for ScreenRow {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.stamp = 0;
        if let RowCells::Blank(template) = &self.cells {
            self.cells = RowCells::Written((**template).clone());
        }
        let RowCells::Written(row) = &mut self.cells else {
            unreachable!()
        };
        row
    }
}

#[derive(Debug, Clone)]
pub struct Grid {
    pub cols: usize,
    pub rows: usize,
    lines: Vec<ScreenRow>,
    /// Per screen row: the row wrapped at the right margin, so its text continues on the next row.
    wrapped: Vec<bool>,
    pub cursor: Cursor,
    pub saved_cursor: Option<SavedCursor>,
    pub cursor_shape: CursorShape,
    pub scroll_top: usize,
    pub scroll_bottom: usize,
    /// Left/right margins (DECSLRM), honoured while `lr_margins` (DECLRMM, mode 69) is set.
    pub lr_margins: bool,
    pub scroll_left: usize,
    pub scroll_right: usize,
    pub current_style: CellStyle,
    /// Rows that scrolled off the top, oldest first, each without its trailing default blanks.
    pub history: VecDeque<HistoryRow>,
    pub history_limit: usize,
    /// Rows that have ever scrolled off the top, kept in history or not: numbers the shell marks.
    scrolled_off: usize,
    /// Blank rows a grow added at the top of the screen: they carry no number and never reach history.
    pad_rows: usize,
    /// Shell marks by row number, oldest first; a mark is kept while its row is in history.
    prompts: VecDeque<usize>,
    outputs: VecDeque<usize>,
    scrolled: Option<ScrollHint>,
    /// Scrolls of different regions (or a resize) happened since the hint was last taken.
    scroll_mixed: bool,
    /// The alternate screen is shown: its rows never move to or from history on a resize.
    alternate_screen: bool,
    /// The rows of the screen that is not shown (primary while the alternate is up, and back).
    hidden_lines: Vec<ScreenRow>,
    hidden_wrapped: Vec<bool>,
    /// DECAWM (mode 7): printing past the right margin wraps to the next row.
    pub autowrap: bool,
    /// DECOM (mode 6): cursor addressing is relative to the scroll margins.
    pub origin_mode: bool,
    /// IRM (`CSI 4 h`): printing shifts the rest of the row right instead of overwriting it.
    pub insert_mode: bool,
    /// Tab stops (HTS, TBC), one flag per column; every eighth column is set at first.
    tab_stops: Vec<bool>,
}

impl Grid {
    pub fn new(cols: usize, rows: usize) -> Self {
        let cols = cols.max(1);
        let rows = rows.max(1);
        let blank = ScreenRow::blank(cols);
        Self {
            cols,
            rows,
            lines: vec![blank.clone(); rows],
            wrapped: vec![false; rows],
            cursor: Cursor::default(),
            saved_cursor: None,
            cursor_shape: CursorShape::Default,
            scroll_top: 0,
            scroll_bottom: rows.saturating_sub(1),
            lr_margins: false,
            scroll_left: 0,
            scroll_right: cols.saturating_sub(1),
            current_style: CellStyle::default(),
            history: VecDeque::new(),
            history_limit: 100_000,
            scrolled_off: 0,
            pad_rows: 0,
            prompts: VecDeque::new(),
            outputs: VecDeque::new(),
            scrolled: None,
            scroll_mixed: false,
            alternate_screen: false,
            hidden_lines: vec![blank; rows],
            hidden_wrapped: vec![false; rows],
            autowrap: true,
            origin_mode: false,
            insert_mode: false,
            tab_stops: default_tab_stops(cols),
        }
    }

    pub(crate) fn stamp_rows(&mut self) {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        for row in &mut self.lines {
            if row.stamp == 0 {
                row.stamp = NEXT.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    /// A palette change also recolors old cells on the other screen.
    pub(crate) fn invalidate_colors(&mut self) {
        for row in self.lines.iter_mut().chain(&mut self.hidden_lines) {
            row.stamp = 0;
        }
    }

    pub(crate) fn row_stamp(&self, y: usize) -> Option<u64> {
        self.lines
            .get(y)
            .map(|row| row.stamp)
            .filter(|&stamp| stamp != 0)
    }

    /// The screen as it is after a terminal reset (RIS) at the same size. Scrollback stays, with
    /// its limit and the count of rows scrolled off, so its rows keep their numbers.
    pub fn reset(&mut self) {
        let fresh = Self::new(self.cols, self.rows);
        *self = Self {
            history: std::mem::take(&mut self.history),
            history_limit: self.history_limit,
            scrolled_off: self.scrolled_off,
            ..fresh
        };
    }
}

fn default_tab_stops(cols: usize) -> Vec<bool> {
    (0..cols).map(|x| x > 0 && x % 8 == 0).collect()
}
