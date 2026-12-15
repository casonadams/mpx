use super::{Decoder, Next, Reader, check, invalid, printable};
use crate::rex::Result;
use crate::vt::{Cell, CellStyle, Color, Combining, LinkId};
use std::collections::HashMap;

pub(super) struct Row {
    cells: Vec<Cell>,
    wrapped: bool,
}

impl Reader<'_> {
    fn cell(
        &mut self,
        log: u8,
        styles: &HashMap<u16, CellStyle>,
        links: &HashMap<u16, Option<LinkId>>,
    ) -> Result<Cell> {
        let word = match log {
            0 => u64::from(self.u8()?) << 2,
            1 => u64::from(self.u16()?) << 2,
            2 => u64::from(self.u32()?),
            _ => self.u64()?,
        };
        let id = (word >> 26) as u16;
        let mut cell = Cell::default();
        if id != 0 {
            cell.style = *styles.get(&id).ok_or_else(invalid)?;
        }
        let link = (word >> 48) as u16;
        check((word & (1 << 45) != 0) == (link != 0))?;
        if link != 0 {
            cell.style.link = *links.get(&link).ok_or_else(invalid)?;
        }
        let value = ((word >> 2) & 0xff_ffff) as u32;
        match word & 3 {
            0 | 1 => match (word >> 42) & 3 {
                2 => cell.c = '\0',
                3 => (),
                _ if value != 0 => {
                    cell.c = printable(value)?;
                    cell.printed_space = cell.c == ' ';
                }
                _ => (),
            },
            2 => cell.style.bg = Some(Color::Indexed(value.try_into().map_err(|_| invalid())?)),
            _ => {
                cell.style.bg = Some(Color::Rgb(
                    value as u8,
                    (value >> 8) as u8,
                    (value >> 16) as u8,
                ))
            }
        }
        Ok(cell)
    }

    fn rows(&mut self, cols: usize, count: usize) -> Result<Vec<Row>> {
        let styles = self.u16()?;
        let links = self.u16()?;
        self.take(12)?; // allocator hints
        let mut table = HashMap::new();
        for _ in 0..styles {
            let id = self.u16()?;
            check(id != 0 && table.insert(id, self.style()?).is_none())?;
        }
        let mut destinations = HashMap::new();
        for _ in 0..links {
            let id = self.u16()?;
            check(id != 0 && destinations.insert(id, self.link(false)?).is_none())?;
        }
        let mut rows = Vec::with_capacity(count);
        for _ in 0..count {
            let flags = self.u8()?;
            let log = (flags >> 4) & 3;
            let n = usize::from(self.u16()?);
            check(n <= cols)?;
            let mut cells = Vec::with_capacity(n);
            for _ in 0..n {
                cells.push(self.cell(log, &table, &destinations)?);
            }
            rows.push(Row {
                cells,
                wrapped: flags & 1 != 0,
            });
        }
        let marks = self.u32()? as usize;
        check(marks <= cols * count)?;
        for _ in 0..marks {
            let y = usize::from(self.u16()?);
            let x = usize::from(self.u16()?);
            let n = self.u16()?;
            let cell = rows
                .get_mut(y)
                .and_then(|r| r.cells.get_mut(x))
                .ok_or_else(invalid)?;
            check(n != 0)?;
            for i in 0..n {
                let c = printable(self.u32()?)?;
                if usize::from(i) < crate::vt::combining::MAX_COMBINING_LEN {
                    cell.combining = Combining::append(cell.combining, c);
                }
            }
        }
        Ok(rows)
    }
}

impl Decoder {
    pub(super) fn page(&mut self, r: &mut Reader<'_>) -> Result<()> {
        let g = self.screen.as_mut().ok_or_else(invalid)?.grid_mut();
        let cols = usize::from(r.u16()?);
        let count = usize::from(r.u16()?);
        check(cols == g.cols && count != 0 && count * cols <= 1_000_000)?;
        self.pages = self.pages.checked_sub(1).ok_or_else(invalid)?;
        if self.next == Next::Visible {
            // Ghostty sends the smallest suffix of complete pages that
            // covers the screen, oldest first. Only the first can include
            // history. Bound later pages to less than one screen before
            // allocating any rows, regardless of the history declaration.
            if self.first_page.is_empty() {
                self.first_page = r.rows(cols, count)?;
            } else {
                check(self.later_rows.len() + count < g.rows)?;
                self.later_rows.extend(r.rows(cols, count)?);
            }
            if self.pages == 0 {
                let first = std::mem::take(&mut self.first_page);
                let rest = std::mem::take(&mut self.later_rows);
                let overlap = (first.len() + rest.len())
                    .checked_sub(g.rows)
                    .ok_or_else(invalid)?;
                let remaining = &mut self.history[self.key];
                *remaining = remaining.checked_sub(overlap as u64).ok_or_else(invalid)?;
                let (history, visible) = first.split_at(overlap);
                if self.key == 0 {
                    for row in history.iter().rev() {
                        g.prepend_history(&row.cells, row.wrapped);
                    }
                }
                for (y, row) in visible.iter().chain(&rest).enumerate() {
                    g.restore_row(y, &row.cells, row.wrapped);
                }
                self.key += 1;
                if self.key == self.screens {
                    g.set_alternate_screen(self.active == 1);
                    self.next = Next::Continuation;
                } else {
                    self.next = Next::Screen;
                }
            }
        } else {
            let remaining = &mut self.history[self.key];
            *remaining = remaining.checked_sub(count as u64).ok_or_else(invalid)?;
            if self.key == 0 && g.history_len() < g.history_limit {
                for row in r.rows(cols, count)?.into_iter().rev() {
                    g.prepend_history(&row.cells, row.wrapped);
                }
            } else {
                // The CRC and row count were checked. No reason to allocate
                // rows older than the scrollback retained by this client.
                r.0 = &[];
            }
            if self.pages == 0 {
                self.end_history()?;
            }
        }
        Ok(())
    }
}
