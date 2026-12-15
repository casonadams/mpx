use std::collections::VecDeque;

/// Bounded byte buffer that remembers how many bytes were ever written, so readers can
/// resume from an absolute offset.
#[derive(Debug, Clone)]
pub struct RingBuffer {
    buffer: VecDeque<u8>,
    /// Bytes that are kept once written, whatever else is asked for.
    floor: usize,
    /// Most bytes ever kept.
    max: usize,
    /// Lines (newlines) to keep beyond `floor` bytes, up to `max` bytes.
    line_floor: usize,
    /// Newlines in `buffer`.
    lines: usize,
    written: u64,
}

impl RingBuffer {
    /// A ring that keeps exactly the newest `capacity` bytes.
    pub fn new(capacity: usize) -> Self {
        Self {
            buffer: VecDeque::new(),
            floor: capacity,
            max: capacity,
            line_floor: 0,
            lines: 0,
            written: 0,
        }
    }

    /// A ring that keeps the newest `RING_CAPACITY` bytes and, beyond them, as much older output
    /// as it takes to hold `lines` lines, up to `RING_MAX` bytes, so scrollback rebuilt from it
    /// reaches the pane's scrollback limit instead of stopping at a byte count.
    pub fn for_scrollback(lines: usize) -> Self {
        Self::with_limits(RING_CAPACITY, RING_MAX, lines)
    }

    /// A ring that always keeps the newest `floor` bytes, keeps older output while it takes to
    /// hold `lines` lines, and never keeps more than `max` bytes (`max` of at least `floor`).
    pub fn with_limits(floor: usize, max: usize, lines: usize) -> Self {
        Self {
            floor,
            max: max.max(floor),
            line_floor: lines,
            ..Self::new(floor)
        }
    }

    pub fn write(&mut self, data: &[u8]) {
        self.written += data.len() as u64;
        let data = &data[data.len().saturating_sub(self.max)..];
        if data.len() == self.max {
            self.buffer.clear();
            self.lines = 0;
        }
        self.buffer.extend(data);
        self.lines += count_newlines(data);
        self.evict();
    }

    /// Drops the oldest bytes the limits no longer need: those beyond `max`, and those beyond
    /// `floor` that hold lines beyond `line_floor`.
    fn evict(&mut self) {
        let len = self.buffer.len();
        if len <= self.floor {
            return;
        }
        let over_max = len.saturating_sub(self.max);
        let spare_lines = self.lines.saturating_sub(self.line_floor);
        let spare_bytes = self.bytes_holding(spare_lines, len - self.floor);
        self.drop_front(over_max.max(spare_bytes));
    }

    /// Bytes at the front that hold `lines` newlines, at most `limit`.
    fn bytes_holding(&self, lines: usize, limit: usize) -> usize {
        if lines == 0 {
            return 0;
        }
        let (first, second) = self.buffer.as_slices();
        let mut seen = 0;
        let mut scanned = 0;
        for part in [first, second] {
            let mut rest = &part[..part.len().min(limit - scanned)];
            while let Some(at) = rest.iter().position(|&b| b == b'\n') {
                seen += 1;
                scanned += at + 1;
                if seen == lines {
                    return scanned;
                }
                rest = &rest[at + 1..];
            }
            scanned += rest.len();
        }
        scanned
    }

    fn drop_front(&mut self, bytes: usize) {
        let (first, second) = self.buffer.as_slices();
        let in_first = bytes.min(first.len());
        self.lines -=
            count_newlines(&first[..in_first]) + count_newlines(&second[..bytes - in_first]);
        self.buffer.drain(..bytes);
    }

    /// Total bytes ever written; the absolute offset just past the newest byte.
    pub fn total_written(&self) -> u64 {
        self.written
    }

    /// Lowest absolute offset still retained.
    pub fn oldest_offset(&self) -> u64 {
        self.written - self.buffer.len() as u64
    }

    /// Find a suffix including its delimiter without copying the scrollback.
    /// A wrapped match needs a copy only if it crosses the end of the deque.
    pub fn last_suffix(&self, byte: u8, limit: usize) -> std::borrow::Cow<'_, [u8]> {
        use std::borrow::Cow;
        let (front, back) = self.buffer.as_slices();
        let search = |part: &[u8], max: usize| {
            let from = part.len().saturating_sub(max);
            memchr::memrchr(byte, &part[from..]).map(|i| from + i)
        };
        if let Some(i) = search(back, limit) {
            Cow::Borrowed(&back[i..])
        } else if let Some(i) = search(front, limit.saturating_sub(back.len())) {
            if back.is_empty() {
                Cow::Borrowed(&front[i..])
            } else {
                Cow::Owned([&front[i..], back].concat())
            }
        } else {
            Cow::Borrowed(&[])
        }
    }

    /// Bytes at or after `offset` still retained (an offset older than the retained data starts
    /// at the oldest byte), and the offset to resume from (`total_written`).
    pub fn since(&self, offset: u64) -> (Vec<u8>, u64) {
        let oldest = self.written - self.buffer.len() as u64;
        let start = offset.clamp(oldest, self.written);
        let skip = (start - oldest) as usize;
        let needed = self.buffer.len() - skip;
        let mut out = Vec::with_capacity(needed);
        let (first, second) = self.buffer.as_slices();
        if skip < first.len() {
            out.extend_from_slice(&first[skip..]);
            out.extend_from_slice(second);
        } else {
            let second_skip = skip - first.len();
            out.extend_from_slice(&second[second_skip..]);
        }
        (out, self.written)
    }

    /// Retained bytes before `offset` (an offset older than the retained data yields none), so a
    /// reader can split the log at a point it recorded.
    pub fn before(&self, offset: u64) -> Vec<u8> {
        let oldest = self.oldest_offset();
        let take = (offset.clamp(oldest, self.written) - oldest) as usize;
        let (first, second) = self.buffer.as_slices();
        let mut out = Vec::with_capacity(take);
        let from_first = take.min(first.len());
        out.extend_from_slice(&first[..from_first]);
        out.extend_from_slice(&second[..take - from_first]);
        out
    }

    /// The retained bytes, oldest first, as the two contiguous halves of the ring.
    pub fn slices(&self) -> (&[u8], &[u8]) {
        self.buffer.as_slices()
    }

    pub fn snapshot(&self) -> Vec<u8> {
        let (first, second) = self.buffer.as_slices();
        let mut out = Vec::with_capacity(self.buffer.len());
        out.extend_from_slice(first);
        out.extend_from_slice(second);
        out
    }

    /// The retained bytes from index `skip` on, counted from the oldest retained byte.
    fn bytes_from(&self, skip: usize) -> Vec<u8> {
        let (first, second) = self.buffer.as_slices();
        let mut out = Vec::with_capacity((first.len() + second.len()).saturating_sub(skip));
        out.extend_from_slice(&first[skip.min(first.len())..]);
        out.extend_from_slice(&second[skip.saturating_sub(first.len())..]);
        out
    }

    /// The newest `n` retained bytes (all of them when fewer are held).
    pub fn tail(&self, n: usize) -> Vec<u8> {
        self.bytes_from(self.buffer.len().saturating_sub(n))
    }

    /// The newest `n` retained bytes (at most), from the start of a line: unless they are all the
    /// output ever written, they start past a newline, not inside a line or a sequence.
    pub fn line_tail(&self, n: usize) -> Vec<u8> {
        let len = self.buffer.len();
        let skip = len.saturating_sub(n.saturating_add(1));
        let held = len - skip;
        if held <= n && held as u64 == self.written {
            return self.bytes_from(skip);
        }
        let start = match self.buffer.range(skip..).position(|&b| b == b'\n') {
            Some(at) => skip + at + 1,
            None => skip + held.saturating_sub(n),
        };
        self.bytes_from(start)
    }

    pub fn snapshot_str(&self) -> String {
        lossy(self.snapshot())
    }

    pub fn tail_lines(&self, n: usize) -> String {
        if n == 0 || self.buffer.is_empty() {
            return String::new();
        }

        let (first, second) = self.buffer.as_slices();
        let total_len = first.len() + second.len();
        let start_idx = find_tail_start(first, second, n);

        let mut out = Vec::with_capacity(total_len - start_idx);
        if start_idx < first.len() {
            out.extend_from_slice(&first[start_idx..]);
            out.extend_from_slice(second);
        } else {
            out.extend_from_slice(&second[start_idx - first.len()..]);
        }

        let mut result = String::from_utf8_lossy(&out).into_owned();
        if !result.is_empty() && !result.ends_with('\n') {
            result.push('\n');
        }
        result
    }

    pub fn len(&self) -> usize {
        self.buffer.len()
    }

    pub fn is_empty(&self) -> bool {
        self.buffer.is_empty()
    }

    pub fn clear(&mut self) {
        self.buffer.clear();
        self.lines = 0;
    }
}

fn count_newlines(bytes: &[u8]) -> usize {
    bytes.iter().filter(|&&b| b == b'\n').count()
}

fn find_tail_start(first: &[u8], second: &[u8], n: usize) -> usize {
    let total_len = first.len() + second.len();
    let get_byte = |idx: usize| -> u8 {
        if idx < first.len() {
            first[idx]
        } else {
            second[idx - first.len()]
        }
    };

    let mut idx = total_len;
    if idx > 0 && get_byte(idx - 1) == b'\n' {
        idx -= 1;
        if idx > 0 && get_byte(idx - 1) == b'\r' {
            idx -= 1;
        }
    }

    let mut lines_found = 0;
    while idx > 0 {
        idx -= 1;
        if get_byte(idx) == b'\n' {
            lines_found += 1;
            if lines_found == n {
                return idx + 1;
            }
        }
    }
    0
}

/// Plain text from terminal output: CSI/OSC/DCS sequences and two-byte escapes are removed,
/// carriage returns and other control bytes dropped; newlines and tabs kept.
pub fn strip_ansi(bytes: &[u8]) -> String {
    let mut out = Vec::with_capacity(bytes.len());
    strip_into(bytes, &mut out);
    lossy(out)
}

/// UTF-8 text of `bytes`, invalid sequences replaced by U+FFFD; valid input is reused, not copied.
pub fn lossy(bytes: Vec<u8>) -> String {
    String::from_utf8(bytes).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

/// Appends the plain text of `bytes` to `out` and returns how many bytes it consumed. A trailing
/// escape sequence that later bytes may continue is left unconsumed.
fn strip_into(bytes: &[u8], out: &mut Vec<u8>) -> usize {
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            0x1b => {
                let end = skip_escape(bytes, i);
                if end == bytes.len() {
                    return i;
                }
                i = end;
            }
            b'\n' | b'\t' => {
                out.push(bytes[i]);
                i += 1;
            }
            c if c < 0x20 || c == 0x7f => i += 1,
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    i
}

/// Longest escape sequence `PlainStream` waits for the end of; past this it is given up on, so a
/// sequence that never ends is not rescanned in full by every chunk.
const MAX_PENDING_ESCAPE: usize = 64 * 1024;

/// Incremental `strip_ansi` over a stream: escape sequences and multi-byte characters split
/// across chunks come out as if the whole stream had been stripped at once, except that a
/// sequence longer than `MAX_PENDING_ESCAPE` is dropped where it stands.
#[derive(Debug, Clone, Default)]
pub struct PlainStream {
    pending: Vec<u8>,
    utf8: Utf8Stream,
}

impl PlainStream {
    /// Appends the plain text `bytes` completes to `out`.
    pub fn feed(&mut self, bytes: &[u8], out: &mut String) {
        let mut buf = std::mem::take(&mut self.pending);
        buf.extend_from_slice(bytes);
        let mut plain = Vec::with_capacity(buf.len());
        let consumed = strip_into(&buf, &mut plain);
        self.pending = buf.split_off(consumed);
        if self.pending.len() > MAX_PENDING_ESCAPE {
            self.pending.clear();
        }
        out.push_str(&self.utf8.feed(&plain).0);
    }
}

/// Index just past the escape sequence starting at `start` (which holds ESC).
fn skip_escape(bytes: &[u8], start: usize) -> usize {
    let len = bytes.len();
    match bytes.get(start + 1) {
        None => len,
        Some(b'[') => {
            let end = bytes[start + 2..]
                .iter()
                .position(|b| (0x40..=0x7e).contains(b))
                .map_or(len, |p| start + 2 + p + 1);
            end.min(len)
        }
        Some(b']' | b'P' | b'_' | b'^' | b'X') => skip_string(bytes, start + 2),
        Some(b) if (0x20..=0x2f).contains(b) => {
            let mut i = start + 2;
            while i < len && (0x20..=0x2f).contains(&bytes[i]) {
                i += 1;
            }
            (i + 1).min(len)
        }
        Some(_) => (start + 2).min(len),
    }
}

/// Skips a string-type sequence (OSC, DCS, APC, PM, SOS) terminated by BEL or ST (ESC \).
fn skip_string(bytes: &[u8], from: usize) -> usize {
    let mut i = from;
    while i < bytes.len() {
        if bytes[i] == 0x07 {
            return i + 1;
        }
        if bytes[i] == 0x1b && bytes.get(i + 1) == Some(&b'\\') {
            return i + 2;
        }
        i += 1;
    }
    bytes.len()
}

/// Bytes of output a node's log always keeps once that much was written.
pub const RING_CAPACITY: usize = 2 * 1024 * 1024;

/// Most bytes a node's log keeps while it holds the lines its scrollback asks for.
pub const RING_MAX: usize = 64 * 1024 * 1024;

impl Default for RingBuffer {
    fn default() -> Self {
        Self::new(RING_CAPACITY)
    }
}

/// Incremental UTF-8 decoder for one output stream. An incomplete sequence at the end of a chunk is
/// held (at most three bytes) until the next chunk; invalid bytes decode to U+FFFD.
#[derive(Debug, Clone, Default)]
pub struct Utf8Stream {
    held: Vec<u8>,
}

impl Utf8Stream {
    /// Decodes `bytes` after any held prefix. Returns the text and the number of trailing bytes held.
    pub fn feed(&mut self, bytes: &[u8]) -> (String, usize) {
        let (text, _) = self.decode(bytes);
        (text, self.held.len())
    }

    /// Decodes `bytes` after any held prefix. Returns the text and the raw bytes it covers: the held
    /// prefix and `bytes`, less a trailing incomplete sequence, which is held for the next chunk.
    pub fn decode(&mut self, bytes: &[u8]) -> (String, Vec<u8>) {
        let mut buf = std::mem::take(&mut self.held);
        buf.extend_from_slice(bytes);
        let mut out = String::new();
        let mut rest = buf.as_slice();
        while !rest.is_empty() {
            match std::str::from_utf8(rest) {
                Ok(text) => {
                    out.push_str(text);
                    break;
                }
                Err(e) => {
                    let (valid, after) = rest.split_at(e.valid_up_to());
                    out.push_str(&String::from_utf8_lossy(valid));
                    match e.error_len() {
                        Some(n) => {
                            out.push(char::REPLACEMENT_CHARACTER);
                            rest = &after[n..];
                        }
                        None => {
                            self.held = after.to_vec();
                            break;
                        }
                    }
                }
            }
        }
        buf.truncate(buf.len() - self.held.len());
        (out, buf)
    }
}
