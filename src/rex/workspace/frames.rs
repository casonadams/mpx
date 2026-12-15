use super::{Error, Result};
use crate::rex::layout::TerminalSize;
use crate::rex::snapshot::Decoder;
use crate::vt::{Alert, VtScreen};
use bytes::{Bytes, BytesMut};
use memchr::{memchr, memmem};

/// Ordered changes to one terminal. Only apply these to that pane's
/// in-memory model. Untrusted VT output must never reach a system console.
pub enum Frame {
    Snapshot(Box<VtScreen>),
    Resize(TerminalSize),
    Theme(std::sync::Arc<crate::vt::Theme>),
    Bytes(Bytes),
}

impl Frame {
    pub fn apply(self, screen: &mut VtScreen) {
        match self {
            Self::Snapshot(next) => *screen = *next,
            Self::Theme(theme) => {
                screen.set_theme(theme);
            }
            Self::Resize(TerminalSize { cols, rows, cell }) => {
                if cell.is_some() {
                    screen.set_cell_size(cell);
                }
                let cols = usize::from(cols.clamp(1, 1000));
                let rows = usize::from(rows.clamp(1, 1000));
                if (screen.grid().cols, screen.grid().rows) != (cols, rows) {
                    screen.grid_mut().resize(cols, rows);
                }
            }
            Self::Bytes(b) => screen.feed(&b),
        }
    }
}

/// Both interfaces use one model per mounted pane. Once the host supplies
/// a grid, only its stream can change wrapping. Another device may own the
/// PTY, with a very different viewport.
pub struct TerminalView {
    pub(crate) screen: VtScreen,
    extent: (u16, u16),
    authoritative: bool,
    history: usize,
}

/// A bottom-aligned list keeps every scrollback row. Pad below a short
/// remote screen, or show the last rows of a taller one. Cursor and mouse
/// coordinates must use inverse transforms.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Viewport {
    pub lines: usize,
    pub first: u16,
    pub cols: u16,
    pub rows: u16,
}

impl Viewport {
    pub fn point(self, column: u16, row: u16) -> Option<(u16, u16)> {
        (column < self.cols && row < self.rows).then(|| (column, row.saturating_add(self.first)))
    }

    pub fn cursor(self, column: u16, row: u16) -> Option<(u16, u16)> {
        let row = row.checked_sub(self.first)?;
        (column < self.cols && row < self.rows).then_some((column, row))
    }
}

impl TerminalView {
    /// Number of local scrollback rows for the desktop and terminal clients.
    pub const SCROLLBACK: usize = 20_000;

    pub fn new(cols: u16, rows: u16, history: usize) -> Self {
        let screen = crate::rex::snapshot::client_screen(
            cols.clamp(1, 1000).into(),
            rows.clamp(1, 1000).into(),
        );
        let mut view = Self {
            screen,
            extent: (cols.max(1), rows.max(1)),
            authoritative: false,
            history: history.min(50_000),
        };
        view.limit_history();
        view
    }

    fn limit_history(&mut self) {
        // The snapshot decoder bounds the transfer. Once attached, apply
        // the viewer's own budget, also bounding very wide remote grids.
        let grid = self.screen.grid_mut();
        let limit = self.history.min(4 * 1024 * 1024 / grid.cols.max(1));
        grid.set_history_limit(limit);
    }

    pub fn screen(&self) -> &VtScreen {
        &self.screen
    }

    pub fn fit(&mut self, cols: u16, rows: u16) {
        self.extent = (cols.max(1), rows.max(1));
        if !self.authoritative {
            Frame::Resize(TerminalSize {
                cols,
                rows,
                cell: None,
            })
            .apply(&mut self.screen);
            self.limit_history();
        }
    }

    pub fn viewport(&self) -> Viewport {
        let grid = self.screen.grid();
        let (cols, rows) = self.extent;
        Viewport {
            lines: grid.history_len() + grid.rows.max(usize::from(rows)),
            first: grid.rows.saturating_sub(usize::from(rows)) as u16,
            cols: cols.min(grid.cols as u16),
            rows: rows.min(grid.rows as u16),
        }
    }

    /// Return whether to indicate a bell. Only the daemon answers queries.
    /// Neither renderer executes passthroughs from a peer.
    pub fn apply(&mut self, frame: Frame) -> bool {
        let geometry = matches!(frame, Frame::Snapshot(_) | Frame::Resize(..));
        frame.apply(&mut self.screen);
        if geometry {
            self.authoritative = true;
            self.limit_history();
        }
        self.screen.take_responses();
        self.screen.take_passthroughs();
        self.screen.take_alerts().contains(&Alert::Bell)
    }
}

/// One decoder per negotiated data channel. The nonce is supplied by the
/// server's binary welcome, independent of the shell and session contents.
pub struct Frames {
    snapshot: Option<Decoder>,
    prefix: Vec<u8>,
    pending: Bytes,
}

const MAX_CONTROL: usize = 16 * 1024;

impl Frames {
    pub fn new(nonce: u64) -> Self {
        Self {
            snapshot: Some(Decoder::default()),
            prefix: format!("\x1b_rex1;{nonce};").into_bytes(),
            pending: Bytes::new(),
        }
    }

    pub fn push(&mut self, mut bytes: Bytes) -> Result<Vec<Frame>> {
        let mut result = Vec::new();
        if let Some(decoder) = &mut self.snapshot {
            let Some((screen, tail)) = decoder.push(bytes)? else {
                return Ok(result);
            };
            self.snapshot = None;
            result.push(Frame::Snapshot(screen));
            bytes = tail;
        }
        if !self.pending.is_empty() {
            let mut joined = BytesMut::with_capacity(self.pending.len() + bytes.len());
            joined.extend_from_slice(&self.pending);
            joined.extend_from_slice(&bytes);
            bytes = joined.freeze();
            self.pending = Bytes::new();
        }
        let (mut start, mut search) = (0, 0);
        while let Some(pos) = memchr(0x1b, &bytes[search..]) {
            let pos = search + pos;
            search = pos + 1;
            let rest = &bytes[pos..];
            let n = rest.len().min(self.prefix.len());
            if rest[..n] != self.prefix[..n] {
                continue;
            }
            if start < pos {
                result.push(Frame::Bytes(bytes.slice(start..pos)));
            }
            let data = &rest[n..];
            let Some(end) = memmem::find(data, b"\x1b\\") else {
                if data.len() > MAX_CONTROL {
                    return Err(Error::bad("terminal control exceeds 16 KiB"));
                }
                self.pending = Bytes::copy_from_slice(rest);
                return Ok(result);
            };
            if end > MAX_CONTROL || result.len() >= 4096 {
                return Err(Error::bad("terminal control limit exceeded"));
            }
            let value: serde_json::Value = serde_json::from_slice(&data[..end])
                .map_err(|_| Error::bad("malformed terminal control"))?;
            if value["type"] == "resize" {
                result.push(Frame::Resize(TerminalSize::parse(&value, "cols")?));
            } else if value["type"] == "theme" {
                let theme = crate::rex::layout::theme(&value)?;
                result.push(Frame::Theme(crate::rex::layout::resolved_theme(&theme)));
            }
            start = pos + n + end + 2;
            search = start;
        }
        if start < bytes.len() {
            result.push(Frame::Bytes(bytes.slice(start..)));
        }
        Ok(result)
    }
}
