//! Incremental reader for a terminal stream. Record and WebSocket message
//! boundaries are independent. Commit the new screen only after FINISH.
mod page;
mod screen;

use super::{MAGIC, MAX_HISTORY_CELLS};
use crate::rex::{Error, Result};
use crate::vt::VtScreen;
use bytes::{Buf, Bytes, BytesMut};

const MAX_RECORD: usize = 16 << 20;
const MAX_SNAPSHOT: usize = 64 << 20;
const HEADER: usize = 10;

fn invalid() -> Error {
    Error::bad("invalid terminal snapshot")
}

fn check(valid: bool) -> Result<()> {
    if valid { Ok(()) } else { Err(invalid()) }
}

struct Reader<'a>(&'a [u8]);
impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let (bytes, rest) = self.0.split_at_checked(n).ok_or_else(invalid)?;
        self.0 = rest;
        Ok(bytes)
    }
    fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn string(&mut self) -> Result<&'a [u8]> {
        let len = self.u32()? as usize;
        self.take(len)
    }
    fn link(&mut self, optional: bool) -> Result<Option<crate::vt::LinkId>> {
        let id: &[u8] = match self.u8()? {
            0 if optional => return Ok(None),
            1 => {
                self.take(4)?;
                &[]
            }
            2 => self.string()?,
            _ => return Err(invalid()),
        };
        let uri = self.string()?;
        Ok(super::links::decode(id, uri))
    }
}

fn printable(code: u32) -> Result<char> {
    char::from_u32(code)
        .filter(|c| !c.is_control())
        .ok_or_else(invalid)
}

#[derive(Default, Copy, Clone, PartialEq)]
enum Next {
    #[default]
    Terminal,
    Screen,
    Visible,
    Continuation,
    Ready,
    History,
    Older,
    Finish,
    Done,
}

/// Decodes Ghostty v1 without requiring a complete snapshot buffer.
#[derive(Default)]
pub struct Decoder {
    buf: BytesMut,
    consumed: usize,
    next: Next,
    screen: Option<Box<VtScreen>>,
    active: usize,
    screens: usize,
    default_cursor: bool,
    blink: bool,
    saved_visible: bool,
    key: usize,
    history: [u64; 2],
    pages: u32,
    first_page: Vec<page::Row>,
    later_rows: Vec<page::Row>,
    continuation: Bytes,
}

impl Decoder {
    /// Returns the complete screen and the first bytes of live output.
    /// Discard the decoder after an error or a successful return.
    pub fn push(&mut self, chunk: Bytes) -> Result<Option<(Box<VtScreen>, Bytes)>> {
        check(
            self.next != Next::Done && self.consumed + self.buf.len() + chunk.len() <= MAX_SNAPSHOT,
        )?;
        self.buf.extend_from_slice(&chunk);
        if self.consumed == 0 {
            if self.buf.len() < MAGIC.len() {
                return Ok(None);
            }
            check(self.buf.starts_with(MAGIC))?;
            self.buf.advance(MAGIC.len());
            self.consumed += MAGIC.len();
        }
        while self.buf.len() >= HEADER {
            let mut header = Reader(&self.buf);
            let tag = header.u16()?;
            let len = header.u32()? as usize;
            let crc = header.u32()?;
            check(len <= MAX_RECORD && self.consumed + HEADER + len <= MAX_SNAPSHOT)?;
            if self.buf.len() < HEADER + len {
                break;
            }
            let bytes = self.buf.split_to(HEADER + len).freeze();
            self.consumed += bytes.len();
            let body = bytes.slice(HEADER..);
            if crc32c::crc32c_append(crc32c::crc32c(&bytes[..6]), &body) != crc {
                return Err(Error::bad("terminal snapshot checksum mismatch"));
            }
            if tag == 7 && self.next == Next::Continuation {
                check(crate::vt::continuation::valid(&body))?;
                self.continuation = body;
                self.next = Next::Ready;
                continue;
            }
            let mut reader = Reader(&body);
            self.record(tag, &mut reader)?;
            check(reader.0.is_empty())?;
            if self.next == Next::Done {
                let mut screen = self.screen.take().ok_or_else(invalid)?;
                // Only the local parser sees pending VT state. In particular
                // never copy remote escape sequences to the outer terminal.
                screen.feed(&self.continuation);
                screen.take_alerts();
                screen.take_passthroughs();
                screen.take_responses();
                return Ok(Some((screen, self.buf.split().freeze())));
            }
        }
        Ok(None)
    }

    fn record(&mut self, tag: u16, r: &mut Reader<'_>) -> Result<()> {
        match (self.next, tag) {
            (Next::Terminal, 1) => {
                self.terminal(r)?;
                self.next = Next::Screen;
            }
            (Next::Screen, 2) => {
                self.header(r)?;
                self.next = Next::Visible;
            }
            (Next::Visible | Next::Older, 3) => self.page(r)?,
            (Next::Ready, 5) => {
                self.key = 0;
                self.next = Next::History;
            }
            (Next::History, 4) => {
                check(usize::from(r.u16()?) == self.key)?;
                self.pages = r.u32()?;
                if self.pages == 0 {
                    self.end_history()?;
                } else {
                    self.next = Next::Older;
                }
            }
            (Next::Finish, 6) => self.next = Next::Done,
            (_, 1..=7) => return Err(invalid()),
            // Future extensions and optional graphics have their own CRC.
            _ => r.0 = &[],
        }
        Ok(())
    }

    fn end_history(&mut self) -> Result<()> {
        check(self.history[self.key] == 0)?;
        self.key += 1;
        self.next = if self.key == self.screens {
            Next::Finish
        } else {
            Next::History
        };
        Ok(())
    }
}
