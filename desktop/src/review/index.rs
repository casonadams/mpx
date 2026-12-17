//! Search the exact text the grid would copy. Soft wraps do not insert
//! newlines. Coordinates are derived from the original cells, including
//! wide spacers and combining marks, never from a font width estimate.
use mpx::vt::Grid;
use std::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Match {
    pub start: (usize, usize),
    pub end: (usize, usize),
}

pub struct Transcript {
    text: String,
    starts: Vec<usize>,
}

impl Transcript {
    pub fn new(grid: &Grid) -> Self {
        let mut text = String::new();
        let mut starts = Vec::new();
        for y in 0..grid.history_len() + grid.rows {
            starts.push(text.len());
            if let Some(cells) = grid.line_cells(y) {
                for cell in cells.iter() {
                    cell.push_text(&mut text);
                }
            }
            if !grid.line_wrapped(y) {
                let width = text[starts[y]..].trim_end().len();
                text.truncate(starts[y] + width);
                text.push('\n');
            }
        }
        Self { text, starts }
    }

    /// Literal matches are kept as byte ranges. Only visible hits need a
    /// cell lookup. A long log with repeated single letters stays bounded.
    pub fn search(&self, query: &str) -> Vec<Range<u32>> {
        if query.is_empty() || query.len() > 4096 || query.contains(['\n', '\r']) {
            return Vec::new();
        }
        let Ok(pattern) = regex::RegexBuilder::new(&regex::escape(query))
            .case_insensitive(true)
            .build()
        else {
            return Vec::new();
        };
        pattern
            .find_iter(&self.text)
            .map(|m| m.start() as u32..m.end() as u32)
            .collect()
    }

    fn cell(&self, grid: &Grid, offset: usize) -> Option<(usize, usize)> {
        let y = self
            .starts
            .partition_point(|&b| b <= offset)
            .checked_sub(1)?;
        let mut len = self.starts[y];
        let mut single = String::new();
        for (x, c) in grid.line_cells(y)?.iter().enumerate() {
            single.clear();
            c.push_text(&mut single);
            len += single.len();
            if len > offset {
                return Some((x, y));
            }
        }
        None
    }

    pub fn locate(&self, grid: &Grid, range: &Range<u32>) -> Option<Match> {
        if range.is_empty() || range.end as usize > self.text.len() {
            return None;
        }
        Some(Match {
            start: self.cell(grid, range.start as usize)?,
            end: self.cell(grid, (range.end - 1) as usize)?,
        })
    }

    /// Return the first hit strictly beyond the cursor in the requested
    /// direction, wrapping once. The cursor is a cell, never a byte index.
    pub fn next(
        &self,
        grid: &Grid,
        hits: &[Range<u32>],
        cursor: (usize, usize),
        reverse: bool,
    ) -> Option<usize> {
        if hits.is_empty() {
            return None;
        }
        let (x, y) = cursor;
        let start = *self.starts.get(y)?;
        let mut before = String::new();
        for cell in grid.line_cells(y)?.iter().take(x) {
            cell.push_text(&mut before);
        }
        let offset = start + before.len();
        Some(if reverse {
            hits.partition_point(|h| (h.start as usize) < offset)
                .checked_sub(1)
                .unwrap_or(hits.len() - 1)
        } else {
            hits.partition_point(|h| h.start as usize <= offset) % hits.len()
        })
    }

    pub fn line(&self, y: usize) -> Option<&str> {
        let at = *self.starts.get(y)?;
        let from = self.text[..at].rfind('\n').map_or(0, |n| n + 1);
        let to = self.text[at..]
            .find('\n')
            .map_or(self.text.len(), |n| at + n);
        Some(&self.text[from..to])
    }
}
