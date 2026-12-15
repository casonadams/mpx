//! OSC 8 metadata in Ghostty version 1. A page uses local table indices.
//! An implicit link also has an identity spanning multiple pages.
use crate::vt::{LinkId, VtScreen};
use std::collections::HashMap;

const MAX_URI: usize = 8192;
const MAX_ID: usize = 256;
pub(super) const MAX_PAGE_LINKS: u16 = 1024;
const MAX_LINK_BYTES: usize = 2 << 20;

/// An identifier can't introduce another OSC field or local control
/// sequence. Keep the destination even when the id has to be dropped.
fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

fn explicit(params: &str) -> Option<&str> {
    params
        .split(':')
        .find_map(|p| p.strip_prefix("id="))
        .filter(|id| valid_id(id))
}

fn client_link(id: Option<&str>, uri: &str) -> Option<LinkId> {
    // Never pass a peer's file, custom-scheme or control-bearing URI
    // through to a local terminal. This does not launch applications.
    let link = crate::rex::workspace::Link::parse(uri).ok()?;
    let params = id
        .filter(|id| valid_id(id))
        .map(|id| format!("id={id}"))
        .unwrap_or_default();
    LinkId::intern(&format!("{params};{}", link.url()))
}

pub(in crate::rex) fn client_screen(cols: usize, rows: usize) -> VtScreen {
    let mut screen = VtScreen::new(cols, rows);
    screen.set_theme(Default::default());
    screen.resolve_hyperlinks_with(|body| {
        let (params, uri) = body.split_once(';')?;
        client_link(explicit(params), uri)
    });
    screen
}

pub(super) fn decode(id: &[u8], uri: &[u8]) -> Option<LinkId> {
    client_link(std::str::from_utf8(id).ok(), std::str::from_utf8(uri).ok()?)
}

#[derive(Default)]
pub(super) struct Links {
    implicit: HashMap<LinkId, u32>,
    written: usize,
    pub dense: bool,
}

impl Links {
    pub fn next_id(&self) -> u32 {
        self.implicit.len() as u32
    }

    /// One record, without a page-local index. The screen header also
    /// uses this encoding for the link continued by the next character.
    pub fn write(&mut self, link: LinkId, out: &mut Vec<u8>) -> bool {
        link.with_body(|body| {
            let Some((params, uri)) = body.split_once(';') else {
                return false;
            };
            if uri.is_empty()
                || uri.len() > MAX_URI
                || self.written + body.len() + 12 > MAX_LINK_BYTES
            {
                return false;
            }
            let before = out.len();
            if let Some(id) = explicit(params) {
                out.push(2);
                write_string(out, id);
            } else {
                out.push(1);
                let next = self.next_id();
                let id = *self.implicit.entry(link).or_insert(next);
                out.extend(id.to_le_bytes());
            }
            write_string(out, uri);
            self.written += out.len() - before;
            true
        })
    }
}

fn write_string(out: &mut Vec<u8>, text: &str) {
    out.extend((text.len() as u32).to_le_bytes());
    out.extend(text.as_bytes());
}

#[derive(Default)]
pub(super) struct Page {
    ids: HashMap<LinkId, u16>,
    pub table: Vec<u8>,
    pub count: u16,
    cells: usize,
}

impl Page {
    /// Bit 45 marks a link. Bits 48..63 name the entry. If a table
    /// reaches its budget, keep rendering the text and its styling.
    pub fn bits(&mut self, links: &mut Links, link: LinkId) -> u64 {
        let id = *self.ids.entry(link).or_insert_with(|| {
            if self.count >= MAX_PAGE_LINKS {
                links.dense = true;
                return 0;
            }
            let id = self.count + 1;
            let start = self.table.len();
            self.table.extend(id.to_le_bytes());
            if !links.write(link, &mut self.table) {
                self.table.truncate(start);
                return 0;
            }
            self.count = id;
            id
        });
        if id == 0 {
            return 0;
        }
        self.cells += 1;
        (1 << 45) | (u64::from(id) << 48)
    }

    /// Ghostty allocates both the link table and its cell map from
    /// this byte count, assuming sixteen linked cells per entry.
    pub fn capacity(&self) -> u16 {
        let entries = self.cells.div_ceil(16).max(usize::from(self.count));
        (entries * 96).clamp(192, usize::from(u16::MAX)) as u16
    }

    pub fn strings(&self) -> u32 {
        // Each entry can have two independently rounded 32-byte strings.
        (self.table.len() + usize::from(self.count) * 64)
            .next_power_of_two()
            .max(2048) as u32
    }
}
