use mpx::buffer::{PlainStream, RingBuffer, Utf8Stream, lossy, strip_ansi};

#[test]
fn writes_append_until_capacity() {
    let mut rb = ring_with(10, &[b"hello"]);
    assert_eq!(rb.snapshot(), b"hello");
    rb.write(b"world");
    assert_eq!(rb.snapshot(), b"helloworld");
    rb.write(b"123");
    assert_eq!(rb.snapshot(), b"loworld123");
}

#[test]
fn oldest_offset_tracks_the_retained_window() {
    let rb = ring_with(4, &[b"abcdef"]);
    assert_eq!((rb.total_written(), rb.oldest_offset()), (6, 2));
    assert_eq!(rb.since(0).0, b"cdef");
}

fn ring_with(capacity: usize, writes: &[&[u8]]) -> RingBuffer {
    let mut rb = RingBuffer::new(capacity);
    writes.iter().for_each(|bytes| rb.write(bytes));
    rb
}

#[test]
fn utf8_stream_holds_a_split_sequence_until_it_completes() {
    let mut stream = Utf8Stream::default();
    let euro = "€".as_bytes();
    let (text, held) = stream.feed(&euro[..2]);
    assert_eq!((text.as_str(), held), ("", 2));
    let (text, held) = stream.feed(&euro[2..]);
    assert_eq!((text.as_str(), held), ("€", 0));
}

#[test]
fn utf8_stream_replaces_invalid_bytes_and_keeps_going() {
    let mut stream = Utf8Stream::default();
    let (text, held) = stream.feed(b"a\xffb");
    assert_eq!((text.as_str(), held), ("a\u{FFFD}b", 0));
}

#[test]
fn utf8_stream_decodes_a_four_byte_char_fed_one_byte_at_a_time() {
    let mut stream = Utf8Stream::default();
    let bytes = "😀".as_bytes();
    for (i, byte) in bytes[..3].iter().enumerate() {
        assert_eq!(
            stream.feed(std::slice::from_ref(byte)),
            (String::new(), i + 1)
        );
    }
    assert_eq!(stream.feed(&bytes[3..]), ("😀".to_string(), 0));
}

#[test]
fn utf8_stream_decode_returns_the_bytes_of_the_characters_it_completes() {
    let mut stream = Utf8Stream::default();
    let (text, bytes) = stream.decode(b"ok\xE2\x82");
    assert_eq!((text.as_str(), bytes.as_slice()), ("ok", &b"ok"[..]));
    let (text, bytes) = stream.decode(b"\xAC\xFF");
    assert_eq!(
        (text.as_str(), bytes.as_slice()),
        ("\u{20AC}\u{FFFD}", &b"\xE2\x82\xAC\xFF"[..])
    );
}

#[test]
fn utf8_stream_holds_at_most_a_sequence_prefix() {
    for prefix in [&b"\xc2"[..], b"\xe2\x82", b"\xf0\x90\x80"] {
        let mut stream = Utf8Stream::default();
        let (text, held) = stream.feed(&[b"ok", prefix].concat());
        assert_eq!(text, "ok");
        assert_eq!(held, prefix.len());
        assert_eq!(stream.feed(b"x"), ("\u{FFFD}x".to_owned(), 0));
    }
}

#[test]
fn oversized_write_keeps_newest_bytes() {
    let mut rb = RingBuffer::new(5);
    rb.write(b"0123456789");
    assert_eq!(rb.snapshot(), b"56789");
    assert_eq!(rb.total_written(), 10);
}

#[test]
fn tail_lines_returns_last_n_lines() {
    let mut rb = RingBuffer::new(100);
    rb.write(b"line 1\nline 2\nline 3\nline 4\n");
    assert_eq!(rb.tail_lines(2), "line 3\nline 4\n");
}

#[test]
fn tail_lines_handles_edges() {
    let mut rb = RingBuffer::new(100);
    assert_eq!(rb.tail_lines(0), "");
    assert_eq!(rb.tail_lines(5), "");

    rb.write(b"single line without newline");
    assert_eq!(rb.tail_lines(1), "single line without newline\n");
    assert_eq!(rb.tail_lines(5), "single line without newline\n");

    let mut rb2 = RingBuffer::new(100);
    rb2.write(b"a\nb\nc\nd\ne");
    assert_eq!(rb2.tail_lines(2), "d\ne\n");
    assert_eq!(rb2.tail_lines(3), "c\nd\ne\n");
    assert_eq!(rb2.tail_lines(10), "a\nb\nc\nd\ne\n");
}

#[test]
fn since_returns_only_bytes_after_offset() {
    let mut rb = RingBuffer::new(100);
    rb.write(b"abc");
    let (first, next) = rb.since(0);
    assert_eq!(first, b"abc");
    assert_eq!(next, 3);

    rb.write(b"def");
    let (delta, next) = rb.since(next);
    assert_eq!(delta, b"def");
    assert_eq!(next, 6);
}

#[test]
fn since_older_than_retained_starts_at_oldest_byte() {
    let mut rb = RingBuffer::new(4);
    rb.write(b"0123456789");
    let (bytes, next) = rb.since(2);
    assert_eq!(bytes, b"6789");
    assert_eq!(next, 10);
}

#[test]
fn since_future_offset_is_empty() {
    let mut rb = RingBuffer::new(16);
    rb.write(b"xy");
    let (bytes, next) = rb.since(99);
    assert!(bytes.is_empty());
    assert_eq!(next, 2);
}

#[test]
fn since_wrapped_buffer_slices() {
    let mut rb = RingBuffer::new(6);
    rb.write(b"abcdef");
    // Writing 3 more evicts 3, leaving "defghi" wrapped across slices in VecDeque.
    rb.write(b"ghi");
    assert_eq!(rb.oldest_offset(), 3);
    assert_eq!(rb.total_written(), 9);

    // Read spanning both slices:
    let (all, _) = rb.since(3);
    assert_eq!(all, b"defghi");

    // Read starting partially in first slice:
    let (part_first, _) = rb.since(4);
    assert_eq!(part_first, b"efghi");

    // Read starting in second slice:
    let (second_slice, _) = rb.since(7);
    assert_eq!(second_slice, b"hi");
}

#[test]
fn strip_ansi_removes_csi_and_osc_sequences() {
    let raw = b"\x1b[31mred\x1b[0m \x1b]0;title\x07ok\x1b]2;t\x1b\\!";
    assert_eq!(strip_ansi(raw), "red ok!");
}

#[test]
fn strip_ansi_drops_carriage_returns_and_bells_keeps_newlines() {
    assert_eq!(strip_ansi(b"a\r\nb\x07\tc"), "a\nb\tc");
}

#[test]
fn strip_ansi_handles_charset_designation_and_truncated_escape() {
    assert_eq!(strip_ansi(b"\x1b(Bplain"), "plain");
    assert_eq!(strip_ansi(b"tail\x1b["), "tail");
}

#[test]
fn before_returns_the_retained_bytes_ahead_of_an_offset() {
    let mut ring = ring_with(8, &[b"abcdef"]);
    assert_eq!(ring.before(4), b"abcd");
    ring.write(b"ghijk");
    let ahead: Vec<_> = [4, 11, 2].map(|offset| ring.before(offset)).into();
    assert_eq!(ahead, [&b"d"[..], b"defghijk", b""]);
}

#[test]
fn plain_stream_equals_strip_ansi_at_every_split() {
    let stream: &[u8] =
        b"a\x1b[31mred\x1b[0m \x1b]0;title\x07caf\xC3\xA9\x1b(Bx\x1bPdcs\x1b\\\r\ny\x1b[2";
    let expected = strip_ansi(stream);
    for cut in 0..=stream.len() {
        let mut plain = PlainStream::default();
        let mut text = String::new();
        plain.feed(&stream[..cut], &mut text);
        plain.feed(&stream[cut..], &mut text);
        assert_eq!(text, expected, "split at {cut}");
    }
}

#[test]
fn lossy_replaces_invalid_bytes_and_keeps_valid_text() {
    assert_eq!(lossy("caf\u{e9}".as_bytes().to_vec()), "caf\u{e9}");
    assert_eq!(lossy(vec![b'a', 0xFF, b'b']), "a\u{fffd}b");
}

#[test]
fn slices_join_to_the_snapshot_after_wrapping() {
    let mut rb = RingBuffer::new(8);
    rb.write(b"abcdef");
    rb.write(b"ghij");
    let (first, second) = rb.slices();
    assert_eq!([first, second].concat(), rb.snapshot());
    assert_eq!(rb.snapshot(), b"cdefghij");
}

fn numbered_lines(count: usize, width: usize) -> Vec<u8> {
    (0..count)
        .flat_map(|i| format!("{i:0width$}\n").into_bytes())
        .collect()
}

fn newlines(ring: &RingBuffer) -> usize {
    ring.snapshot().iter().filter(|&&b| b == b'\n').count()
}

#[test]
fn a_scrollback_ring_keeps_the_lines_it_was_asked_for_beyond_the_byte_floor() {
    let mut ring = RingBuffer::for_scrollback(40_000);
    // 40,000 lines of 100 bytes are 4 MB, twice the byte floor.
    for chunk in numbered_lines(40_000, 99).chunks(4096) {
        ring.write(chunk);
    }
    assert_eq!(
        newlines(&ring),
        40_000,
        "no line is dropped before the limit"
    );
    ring.write(&numbered_lines(1_000, 99));
    assert_eq!(
        newlines(&ring),
        40_000,
        "older lines go once the limit is passed"
    );
    assert!(ring.len() > mpx::buffer::RING_CAPACITY);
}

#[test]
fn a_limited_ring_never_drops_below_its_byte_floor_or_beyond_its_cap() {
    let mut ring = RingBuffer::with_limits(1_000, 10_000, 5);
    for chunk in numbered_lines(2_000, 9).chunks(100) {
        ring.write(chunk);
    }
    assert_eq!(
        ring.len(),
        1_000,
        "only the floor stays once the lines are covered"
    );
    assert!(newlines(&ring) >= 5);

    let mut many = RingBuffer::with_limits(1_000, 10_000, usize::MAX);
    for chunk in numbered_lines(2_000, 9).chunks(100) {
        many.write(chunk);
    }
    assert_eq!(many.len(), 10_000, "lines never push it past the cap");
    let (_, next) = many.since(0);
    assert_eq!(many.oldest_offset(), next - 10_000);
}

#[test]
fn one_write_larger_than_the_cap_keeps_its_newest_bytes() {
    let mut ring = RingBuffer::with_limits(100, 1_000, usize::MAX);
    ring.write(b"old\n");
    let data = numbered_lines(500, 9);
    ring.write(&data);
    assert_eq!(ring.snapshot(), data[data.len() - 1_000..]);
    assert_eq!(newlines(&ring), 100);
}

#[test]
fn offsets_stay_absolute_when_a_limited_ring_drops_lines() {
    let mut ring = RingBuffer::with_limits(1_000, 100_000, 100);
    let data = numbered_lines(3_000, 9);
    for chunk in data.chunks(100) {
        ring.write(chunk);
    }
    assert_eq!(ring.total_written(), data.len() as u64);
    let (tail, next) = ring.since(ring.oldest_offset());
    assert_eq!(next, data.len() as u64);
    assert_eq!(tail, data[data.len() - tail.len()..]);
}

#[test]
fn tail_returns_the_newest_bytes_across_a_wrapped_ring() {
    let mut rb = RingBuffer::new(8);
    rb.write(b"abcdef");
    rb.write(b"ghij");
    assert_eq!(rb.snapshot(), b"cdefghij");
    assert_eq!(rb.tail(3), b"hij");
    assert_eq!(rb.tail(8), b"cdefghij");
    assert_eq!(rb.tail(100), b"cdefghij", "fewer bytes held than asked for");
    assert!(rb.tail(0).is_empty());
}

/// What a case checks, the writes, the tail length asked for and the tail expected.
type LineTailCase = (&'static str, &'static [&'static [u8]], usize, &'static [u8]);

#[test]
fn a_line_tail_starts_on_a_line_unless_it_holds_all_output() {
    let cases: [LineTailCase; 4] = [
        ("whole output", &[b"\x1b[1mab\ncd"], 100, b"\x1b[1mab\ncd"),
        ("cut inside a line", &[b"ab\ncd\nef"], 4, b"ef"),
        ("cut at a line start", &[b"ab\ncd\nef"], 5, b"cd\nef"),
        ("no newline to start at", &[b"abcdef"], 3, b"def"),
    ];
    for (case, writes, n, expected) in cases {
        let ring = ring_with(64, writes);
        assert_eq!(ring.line_tail(n), expected, "{case}");
    }
    let ring = ring_with(4, &[b"ab\ncdef"]);
    assert_eq!(
        ring.line_tail(100),
        b"cdef",
        "the ring dropped older output, so its oldest byte is not the first written"
    );
}

#[test]
fn an_escape_sequence_that_never_ends_is_given_up_on() {
    let mut plain = PlainStream::default();
    let mut out = String::new();
    plain.feed(b"\x1b]0;", &mut out);
    for _ in 0..40 {
        plain.feed(&[b'x'; 4096], &mut out);
    }
    plain.feed(b"after\n", &mut out);
    assert!(out.ends_with("after\n"), "text after it is shown again");
    assert!(out.len() < 40 * 4096, "the long sequence itself is dropped");
}

#[test]
fn bounded_suffix_includes_only_the_last_matching_delimiter_across_wraps() {
    let mut log = RingBuffer::new(8);
    let mut sent = Vec::new();
    for chunk in b"old:A:bcdefghijk::LM:nop:Qrs".chunks(2) {
        log.write(chunk);
        sent.extend_from_slice(chunk);
        for max in 0..=10usize {
            let retained = &sent[sent.len().saturating_sub(max.min(8))..];
            let expect = retained
                .iter()
                .rposition(|c| *c == b':')
                .map_or(&[][..], |pos| &retained[pos..]);
            assert_eq!(log.last_suffix(b':', max).as_ref(), expect);
        }
    }
}
