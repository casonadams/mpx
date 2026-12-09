use std::io::{self, Write};
use std::ops::Range;

use crate::layout::Rect;

#[derive(Debug, Default)]
pub(crate) struct BoxRows {
    rect: Rect,
    sent: Vec<Vec<u8>>,
    row: Vec<u8>,
}

impl BoxRows {
    pub(crate) fn begin(&mut self, rect: Rect) {
        if self.rect != rect {
            self.rect = rect;
            self.sent.clear();
            self.sent.resize_with(usize::from(rect.height), Vec::new);
        }
    }

    pub(crate) fn invalidate(&mut self) {
        self.sent.iter_mut().for_each(Vec::clear);
    }

    pub(crate) fn invalidate_row(&mut self, y: u16) {
        if let Some(sent) = y
            .checked_sub(self.rect.y)
            .and_then(|y| self.sent.get_mut(y as usize))
        {
            sent.clear();
        }
    }

    pub(super) fn columns(&self, y: u16) -> Range<u16> {
        if y >= self.rect.y && y - self.rect.y < self.rect.height {
            self.rect.x..self.rect.x + self.rect.width
        } else {
            0..0
        }
    }

    pub(crate) fn paint<W: Write>(
        &mut self,
        out: &mut W,
        row: u16,
        draw: impl FnOnce(&mut Vec<u8>) -> io::Result<()>,
    ) -> io::Result<()> {
        self.row.clear();
        draw(&mut self.row)?;
        let sent = &mut self.sent[row as usize];
        if *sent != self.row {
            out.write_all(&self.row)?;
            std::mem::swap(sent, &mut self.row);
        }
        Ok(())
    }
}
