//! Only answer queries. An application cannot change the host's window
//! position, size or title through these window operations.
use super::{VtHandler, VtScreen};

impl VtHandler {
    fn size_reply(&self, kind: u16) -> Option<Vec<u8>> {
        let (cols, rows) = (self.grid.cols, self.grid.rows);
        let (w, h) = self.cell.unwrap_or_default();
        let width = cols.saturating_mul(w.into());
        let height = rows.saturating_mul(h.into());
        let reply = match kind {
            14 if self.cell.is_some() => format!("\x1b[4;{height};{width}t"),
            16 if self.cell.is_some() => format!("\x1b[6;{h};{w}t"),
            18 => format!("\x1b[8;{rows};{cols}t"),
            19 => format!("\x1b[9;{rows};{cols}t"),
            48 => format!("\x1b[48;{rows};{cols};{height};{width}t"),
            _ => return None,
        };
        Some(reply.into_bytes())
    }

    pub(super) fn query_size(&mut self, kind: u16) {
        if matches!(kind, 14 | 16 | 18 | 19)
            && let Some(bytes) = self.size_reply(kind)
        {
            self.responses.push(bytes);
        }
    }

    /// Enabling mode 2048 immediately reports the current dimensions.
    pub(super) fn report_size(&mut self) {
        if let Some(bytes) = self.size_reply(48) {
            self.responses.push(bytes);
        }
    }
}

impl VtScreen {
    /// The physical display is independent of VT state. RIS resets the
    /// reporting mode, but the display measurements survive it.
    pub fn set_cell_size(&mut self, cell: Option<(u16, u16)>) {
        self.handler.cell = cell.filter(|(w, h)| *w != 0 && *h != 0);
    }

    pub fn cell_size(&self) -> Option<(u16, u16)> {
        self.handler.cell
    }

    /// Sent to the program after applying a PTY resize, including a
    /// pixel-only change when moving a window to another display.
    pub fn in_band_size_report(&self) -> Option<Vec<u8>> {
        if self.handler.mode(false, 2048) == Some(true) {
            self.handler.size_reply(48)
        } else {
            None
        }
    }
}
