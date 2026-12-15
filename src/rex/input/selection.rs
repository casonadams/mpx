//! Mouse gestures belong to the client that pressed the button. Resolve
//! their coordinates on the terminal actor so a link or selection always
//! comes from one screen, without requesting a copy of its history.
use crate::tui::copy::{CopyState, SelectionKind};
use crate::vt::Grid;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct Selection {
    pub start: (u16, u16),
    pub end: (u16, u16),
    pub clicks: u8,
}

#[derive(Default)]
pub struct Gesture {
    pub(super) block: String,
    pub(super) pressed: Option<(u16, u16)>,
    pub(super) motion: Option<(i64, i64)>,
    pub(super) local_left: bool,
    last: Option<((u16, u16), Instant, u8)>,
}

impl Gesture {
    pub fn update(&mut self, block: &str, payload: &Value, now: Instant) -> Option<Selection> {
        let pos = |k: &str| payload[k].as_u64().and_then(|v| u16::try_from(v).ok());
        let at = (pos("x")?, pos("y")?);
        if !matches!(payload["button"].as_str(), None | Some("left" | "primary")) {
            return None;
        }
        match payload["action"].as_str()? {
            "press" | "down" => {
                if block != self.block {
                    self.last = None;
                    self.block = block.to_owned();
                }
                self.pressed = Some(at);
                None
            }
            "release" | "up" => {
                let start = self.pressed.take()?;
                if block != self.block {
                    self.last = None;
                    return None;
                }
                let clicks = if at == start {
                    self.last
                        .filter(|(p, t, _)| {
                            *p == at && now.duration_since(*t) < Duration::from_millis(500)
                        })
                        .map_or(1, |(_, _, n)| n % 3 + 1)
                } else {
                    0
                };
                self.last = (clicks != 0).then_some((at, now, clicks));
                Some(Selection {
                    start,
                    end: at,
                    clicks,
                })
            }
            _ => None,
        }
    }
}

impl Selection {
    pub fn resolve(&self, grid: &Grid) -> Option<Value> {
        let check = |(x, y): (u16, u16)| {
            let (x, y) = (usize::from(x), usize::from(y));
            (x < grid.cols && y < grid.rows).then_some((x, y))
        };
        let (mut left, top) = check(self.start)?;
        let (mut right, bottom) = check(self.end)?;
        let first = grid.abs_line(top, 0);
        if self.start == self.end {
            let cells = grid.line_cells(first)?;
            match self.clicks {
                2 => {
                    let is_word = |x: usize| {
                        cells[x].is_wide_spacer()
                            || cells[x].c.is_alphanumeric()
                            || cells[x].c == '_'
                    };
                    if !is_word(left) {
                        return None;
                    }
                    while left > 0 && is_word(left - 1) {
                        left -= 1;
                    }
                    while right + 1 < cells.len() && is_word(right + 1) {
                        right += 1;
                    }
                }
                3 => {
                    left = 0;
                    right = grid.cols - 1;
                }
                _ => {
                    let link = cells[left].style.link?;
                    return link.with_body(|body| {
                        let (_, url) = body.split_once(';')?;
                        (!url.is_empty()).then(|| json!({"url":url}))
                    });
                }
            }
        }
        // When the drag starts in the second cell of a wide glyph,
        // include the leading cell that actually holds its text.
        if (top, left) <= (bottom, right) {
            if grid.line_cell(first, left)?.is_wide_spacer() {
                left = left.saturating_sub(1);
            }
        } else if grid
            .line_cell(grid.abs_line(bottom, 0), right)?
            .is_wide_spacer()
        {
            right = right.saturating_sub(1);
        }
        let text = CopyState {
            mode: SelectionKind::Character,
            anchor_x: left,
            anchor_abs_y: first,
            cursor_x: right,
            cursor_y: bottom,
            ..CopyState::default()
        }
        .yank_text(grid);
        (!text.is_empty()).then(|| json!({"text":text,"bytes":text.len()}))
    }
}
