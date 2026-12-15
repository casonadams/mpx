//! Ghostty snapshot v1 codec for the Rex terminal data protocol.
//! Wire description: ghostty-org/ghostty, src/terminal/snapshot/snapshot.ksy.
//! Integers are little endian. Every record has a CRC32C over its tag,
//! length, and body, excluding the checksum field itself.
use crate::keys::MouseTracking;
use crate::vt::continuation::Continuation;
use crate::vt::{Cell, CellStyle, Color, CursorShape, Grid, VtScreen};
use std::collections::HashMap;

mod decode;
mod links;
pub use decode::Decoder;
pub(super) use links::client_screen;

const MAGIC: &[u8] = b"GHOSTSNP\x01\x00";
const MAX_HISTORY_CELLS: usize = 512 * 1024;
use crate::vt::parser::flags::DEFAULT_MODES as MODE_DEFAULT;

/// Encode a screen between VT commands.
pub fn encode(live: &VtScreen, history: &Grid, cell: (u16, u16)) -> Vec<u8> {
    encode_at(live, history, cell, &Continuation::default())
}

/// Encode at a single PTY output offset. The live grid owns visible cells.
/// The on-demand replay owns scrollback, newest history page first.
pub fn encode_at(
    live: &VtScreen,
    history: &Grid,
    cell: (u16, u16),
    pending: &Continuation,
) -> Vec<u8> {
    let cols = live.grid().cols;
    let lines = (4096 / cols).clamp(1, 64);
    let (bytes, dense) = encode_pages(live, history, cell, pending, lines);
    if dense && lines > 1 {
        // Only shrink pages if the number of distinct destinations
        // exceeds Ghostty's per-page capacity. Keep the usual compact
        // layout for long links and normal scrollback.
        let lines = (usize::from(links::MAX_PAGE_LINKS) / cols).max(1);
        return encode_pages(live, history, cell, pending, lines).0;
    }
    bytes
}

fn encode_pages(
    live: &VtScreen,
    history: &Grid,
    cell: (u16, u16),
    pending: &Continuation,
    lines: usize,
) -> (Vec<u8>, bool) {
    let grid = live.grid();
    let mut bytes = MAGIC.to_vec();
    let mut links = links::Links::default();
    let mut headers = Vec::with_capacity(2);
    let count = history.history_len().min(MAX_HISTORY_CELLS / grid.cols);
    let active = u16::from(grid.alternate_screen());
    record(&mut bytes, 1, &terminal(live, cell));
    for key in 0..=active {
        let visible = key == active;
        let n = if key == 0 { count } else { 0 };
        let (header, next_id) =
            screen(live, key, grid.rows.div_ceil(lines), n, visible, &mut links);
        let start = bytes.len();
        record(&mut bytes, 2, &header);
        headers.push((start..bytes.len(), 10 + next_id));
        let rows: Vec<_> = if visible {
            grid.screen_lines()
                .enumerate()
                .map(|(i, row)| (row, grid.line_wrapped(grid.history_len() + i)))
                .collect()
        } else {
            grid.hidden_screen_lines().collect()
        };
        let mut wrapped = key == 0 && count > 0 && history.line_wrapped(history.history_len() - 1);
        for chunk in rows.chunks(lines) {
            page(&mut bytes, grid.cols, chunk, &mut wrapped, &mut links);
        }
    }
    record(&mut bytes, 7, pending.as_str().as_bytes());
    record(&mut bytes, 5, &[]); // READY
    for key in 0..=active {
        let n = if key == 0 { count } else { 0 };
        let mut manifest = key.to_le_bytes().to_vec();
        manifest.extend((n.div_ceil(lines) as u32).to_le_bytes());
        record(&mut bytes, 4, &manifest);
        let mut end = history.history_len();
        let start = end - n;
        while end > start {
            let begin = end.saturating_sub(lines).max(start);
            let cells: Vec<_> = (begin..end).filter_map(|i| history.line_cells(i)).collect();
            let rows: Vec<_> = cells
                .iter()
                .enumerate()
                .map(|(y, row)| (row.as_ref(), history.line_wrapped(begin + y)))
                .collect();
            let mut wrapped = begin > start && history.line_wrapped(begin - 1);
            page(&mut bytes, grid.cols, &rows, &mut wrapped, &mut links);
            end = begin;
        }
    }
    record(&mut bytes, 6, &[]); // FINISH
    // A client can start assigning implicit link ids as soon as it
    // processes READY. Reserve ids from the later history records too.
    if links.next_id() != 0 {
        for (range, offset) in headers {
            let record = &mut bytes[range];
            record[offset..offset + 4].copy_from_slice(&links.next_id().to_le_bytes());
            checksum(record);
        }
    }
    (bytes, links.dense)
}

fn record(out: &mut Vec<u8>, tag: u16, body: &[u8]) {
    let start = out.len();
    out.extend(tag.to_le_bytes());
    out.extend((body.len() as u32).to_le_bytes());
    out.extend([0; 4]);
    out.extend(body);
    checksum(&mut out[start..]);
}

fn checksum(record: &mut [u8]) {
    let crc = crc32c::crc32c_append(crc32c::crc32c(&record[..6]), &record[10..]);
    record[6..10].copy_from_slice(&crc.to_le_bytes());
}

fn terminal(live: &VtScreen, cell: (u16, u16)) -> Vec<u8> {
    let g = live.grid();
    let m = live.modes();
    let mut data = Vec::with_capacity(1024);
    data.extend((g.cols as u16).to_le_bytes());
    data.extend((g.rows as u16).to_le_bytes());
    data.extend((g.cols as u32 * u32::from(cell.0)).to_le_bytes());
    data.extend((g.rows as u32 * u32::from(cell.1)).to_le_bytes());
    for x in [g.scroll_top, g.scroll_bottom, g.scroll_left, g.scroll_right] {
        data.extend((x as u16).to_le_bytes());
    }
    data.push(0); // main display
    let alt = u16::from(g.alternate_screen());
    data.extend(alt.to_le_bytes());
    data.extend((1 + alt).to_le_bytes());
    data.extend(
        live.last_printed()
            .map_or(u32::MAX, u32::from)
            .to_le_bytes(),
    );
    let mouse = match m.mouse_tracking {
        MouseTracking::None => 0,
        MouseTracking::PressOnly => 1,
        MouseTracking::X10 => 2,
        MouseTracking::ButtonEvent => 3,
        MouseTracking::AnyEvent => 4,
    };
    data.extend([
        u8::from(g.cursor_shape == CursorShape::Default),
        1,
        1,
        1,
        u8::from(m.modify_other_keys == 2),
        mouse,
        match m.mouse_format {
            crate::keys::MouseFormat::X10 => 0,
            crate::keys::MouseFormat::Utf8 => 1,
            crate::keys::MouseFormat::Sgr => 2,
            crate::keys::MouseFormat::Urxvt => 3,
            crate::keys::MouseFormat::SgrPixels => 4,
        },
        0,
        8,
        0,
    ]);
    let current = live.mode_bits();
    // mpx saves cursor visibility with DECSC. Preserve it in the
    // corresponding saved DEC mode when the active screen hides the cursor.
    let mut saved_modes = MODE_DEFAULT & !(1 << 38);
    if g.saved_cursor.is_some_and(|c| !c.cursor.visible) {
        saved_modes &= !(1 << 13);
    }
    for mode in [current, saved_modes, MODE_DEFAULT] {
        data.extend(mode.to_le_bytes());
    }
    let metadata = live.metadata();
    for i in [1, 0, 2] {
        match live.theme().and_then(|t| t.colors[i]) {
            Some([r, g, b]) => data.extend([1, r, g, b]),
            None => data.extend([0; 4]),
        }
        match metadata.colors[i] {
            Some([r, g, b]) => data.extend([1, r, g, b]),
            None => data.extend([0; 4]),
        }
    }
    data.extend((64u64 * 1024 * 1024).to_le_bytes());
    data.extend(u64::MAX.to_le_bytes());
    for stops in g.tab_stops().chunks(8) {
        data.push(
            stops
                .iter()
                .enumerate()
                .fold(0, |byte, (i, &stop)| byte | (u8::from(stop) << i)),
        );
    }
    let start = data.len();
    data.extend_from_slice(crate::vt::parser::PALETTE.as_flattened());
    if let Some(theme) = live.theme() {
        for (&index, rgb) in &theme.palette {
            let at = start + usize::from(index) * 3;
            data[at..at + 3].copy_from_slice(rgb);
        }
    }
    let mut mask = [0u8; 32];
    for i in metadata.palette.keys().copied() {
        mask[usize::from(i / 8)] |= 1 << (i % 8);
    }
    data.extend(mask);
    for rgb in metadata.palette.values() {
        data.extend(rgb);
    }
    data.extend((metadata.pwd.len() as u32).to_le_bytes());
    data.extend(metadata.pwd.as_bytes());
    let title = live.title().unwrap_or_default();
    data.extend((title.len() as u32).to_le_bytes());
    data.extend(title.as_bytes());
    data
}

// The three supported selectors are G0, G1 and the GL shift. The
// default right-hand set is G2. A value of 3 selects DEC graphics.
fn charset(live: &VtScreen, saved: bool) -> [u8; 2] {
    let (g0, g1, shift) = live.dec_graphics(saved);
    [
        (u8::from(g0) * 3) | (u8::from(g1) * 12),
        8 | u8::from(shift),
    ]
}

fn screen(
    live: &VtScreen,
    key: u16,
    pages: usize,
    history: usize,
    visible: bool,
    links: &mut links::Links,
) -> (Vec<u8>, usize) {
    let g = live.grid();
    let m = live.modes();
    let meta = live.metadata();
    let protected = if visible {
        meta.protected
    } else {
        meta.saved_protected
    };
    let mut s = key.to_le_bytes().to_vec();
    s.extend((pages as u16).to_le_bytes());
    s.extend((history as u64).to_le_bytes());
    let (cursor, pen) = if visible {
        (g.cursor, g.current_style)
    } else {
        g.saved_cursor
            .map(|c| (c.cursor, c.style))
            .unwrap_or_default()
    };
    let shape = match g.cursor_shape {
        CursorShape::BlinkingBar | CursorShape::SteadyBar => 0,
        CursorShape::BlinkingUnderline | CursorShape::SteadyUnderline => 2,
        _ => 1,
    };
    s.extend((cursor.x.min(g.cols - 1) as u16).to_le_bytes());
    s.extend((cursor.y.min(g.rows - 1) as u16).to_le_bytes());
    s.extend([
        shape,
        u8::from(cursor.x >= g.cols) | (u8::from(protected) << 1),
    ]);
    s.extend(style(pen));
    let next_id = s.len();
    s.extend([0; 4]);
    s.extend(charset(live, !visible));
    s.extend([
        u8::from(protected) * 2,
        0,
        if visible { m.kitty_keys & 31 } else { 0 },
    ]);
    s.extend([0; 9]); // remaining kitty stack and semantic click
    if let Some(saved) = g.saved_cursor.filter(|_| key == 0) {
        s.push(1);
        s.extend((saved.cursor.x.min(g.cols - 1) as u16).to_le_bytes());
        s.extend((saved.cursor.y.min(g.rows - 1) as u16).to_le_bytes());
        s.extend(style(saved.style));
        s.push(
            u8::from(meta.saved_protected)
                | (u8::from(saved.cursor.x >= g.cols) * 2)
                | (u8::from(saved.origin_mode) * 4),
        );
        s.extend(charset(live, true));
    } else {
        s.push(0)
    }
    if !pen.link.is_some_and(|id| links.write(id, &mut s)) {
        s.push(0);
    }
    (s, next_id)
}

fn style(s: CellStyle) -> [u8; 16] {
    let mut bytes = [0; 16];
    for (slot, color) in bytes.chunks_mut(4).zip([s.fg, s.bg, s.underline_color]) {
        slot.copy_from_slice(&match color {
            None => [0; 4],
            Some(Color::Rgb(r, g, b)) => [2, r, g, b],
            Some(Color::Indexed(i)) => [1, i, 0, 0],
            Some(color) => [1, color.named_slot().unwrap_or_default(), 0, 0],
        });
    }
    for (index, on) in [
        s.bold, s.italic, s.faint, s.blink, s.reverse, s.conceal, s.strike,
    ]
    .into_iter()
    .enumerate()
    {
        bytes[12] |= u8::from(on) << index;
    }
    bytes[13] = s.underline as u8;
    bytes
}

fn page(
    out: &mut Vec<u8>,
    cols: usize,
    rows: &[(&[Cell], bool)],
    wrapped: &mut bool,
    links: &mut links::Links,
) {
    let mut ids = HashMap::<[u8; 16], u16>::new();
    let mut page_links = links::Page::default();
    let mut table = Vec::new();
    let mut grid = Vec::new();
    let mut suffix = Vec::new();
    let mut marks = 0u32;
    let mut words = Vec::with_capacity(cols);
    for (y, (cells, wrap)) in rows.iter().enumerate() {
        let cells = &cells[..cells.len().min(cols)];
        let n = cells
            .iter()
            .rposition(|c| c.printed_space || *c != Cell::default())
            .map_or(0, |pos| pos + 1);
        let mut flags = u8::from(*wrap) | (u8::from(*wrapped) << 1);
        *wrapped = *wrap;
        words.clear();
        let mut log = 0;
        for (x, c) in cells[..n].iter().enumerate() {
            let mut pen = c.style;
            let link = pen.link.take().map_or(0, |id| page_links.bits(links, id));
            let style_id = if pen == CellStyle::default() {
                0
            } else {
                let key = style(pen);
                let next = ids.len() as u16 + 1;
                *ids.entry(key).or_insert_with(|| {
                    table.extend(next.to_le_bytes());
                    table.extend(key);
                    next
                })
            };
            let width = if c.is_wide_spacer() && x > 0 && cells[x - 1].is_wide() {
                2
            } else if c.is_wide()
                && x + 1 < cols
                && cells.get(x + 1).is_some_and(Cell::is_wide_spacer)
            {
                1
            } else {
                0u64
            };
            let code = c.c as u32;
            let word = (u64::from(code) << 2) | (u64::from(style_id) << 26) | (width << 42) | link;
            log = log.max(if word > u64::from(u32::MAX) {
                3
            } else if style_id != 0 || code > 0xffff {
                2
            } else if code > 255 {
                1
            } else {
                0
            });
            words.push(word);
            if let Some(combining) = c.combining {
                combining.with_str(|s| {
                    let n = s.chars().count();
                    if n == 0 {
                        return;
                    }
                    marks += 1;
                    for v in [y, x, n] {
                        suffix.extend((v as u16).to_le_bytes())
                    }
                    for c in s.chars() {
                        suffix.extend((c as u32).to_le_bytes())
                    }
                });
            }
        }
        flags |= log << 4;
        grid.push(flags);
        grid.extend((n as u16).to_le_bytes());
        for word in &words {
            let value = if log < 2 { *word >> 2 } else { *word };
            grid.extend(&value.to_le_bytes()[..1usize << log]);
        }
    }
    let mut body =
        Vec::with_capacity(24 + grid.len() + table.len() + page_links.table.len() + suffix.len());
    let n = ids.len() as u16;
    for field in [
        cols as u16,
        rows.len() as u16,
        n,
        page_links.count,
        (n + 1).next_power_of_two().max(128),
        page_links.capacity(),
    ] {
        body.extend(field.to_le_bytes());
    }
    let grapheme_bytes = (suffix.len() as u32 * 4).next_power_of_two().max(8192);
    body.extend(grapheme_bytes.to_le_bytes());
    body.extend(page_links.strings().to_le_bytes());
    body.extend(table);
    body.extend(page_links.table);
    body.extend(grid);
    body.extend(marks.to_le_bytes());
    body.extend(suffix);
    record(out, 3, &body);
}
