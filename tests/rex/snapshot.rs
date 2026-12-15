use mpx::rex::snapshot::encode;
use mpx::vt::VtScreen;

fn records(data: &[u8]) -> Vec<(u16, u32, &[u8])> {
    assert_eq!(&data[..10], b"GHOSTSNP\x01\x00");
    let mut data = &data[10..];
    let mut result = Vec::new();
    while !data.is_empty() {
        let tag = u16::from_le_bytes(data[..2].try_into().unwrap());
        let n = u32::from_le_bytes(data[2..6].try_into().unwrap()) as usize;
        let checksum = u32::from_le_bytes(data[6..10].try_into().unwrap());
        let body = &data[10..10 + n];
        assert_eq!(checksum, crc32c::crc32c(&[&data[..6], body].concat()));
        data = &data[10 + n..];
        result.push((tag, checksum, body));
    }
    result
}

#[test]
fn primary_checkpoint_matches_reference_session() {
    // Record checksums from Rex 1.0.1 on an 80x24 PTY running printf followed by cat.
    let mut screen = VtScreen::new(80, 24);
    screen.feed(b"MPX_SAMPLE\r\n");
    let snapshot = encode(&screen, screen.grid(), (8, 16));
    let parsed = records(&snapshot);
    assert_eq!(
        parsed
            .iter()
            .map(|(tag, crc, b)| (*tag, *crc, b.len()))
            .collect::<Vec<_>>(),
        [
            (1, 0x7be379d2, 921),
            (2, 0x9209667b, 54),
            (3, 0xb21265fa, 106),
            (7, 0xd1638027, 0),
            (5, 0x0aef20e4, 0),
            (4, 0x5e8a11a1, 6),
            (6, 0x3e53eb3e, 0),
        ]
    );
}

#[test]
fn alternate_screen_has_styled_wide_cells_marks_and_primary_history() {
    let mut screen = VtScreen::new(21, 4);
    for _ in 0..12 {
        screen.feed(b"paused\r\n")
    }
    screen.feed(
        "\x1b]2;Editor\x07\x1b[?1049h\x1b[?1h\x1b[?2004h\x1b[1;34;48;2;10;80;220m界😀e\u{301}"
            .as_bytes(),
    );
    let snapshot = encode(&screen, screen.grid(), (11, 15));
    let r = records(&snapshot);
    assert_eq!(
        r.iter().map(|e| e.0).collect::<Vec<_>>(),
        [1, 2, 3, 2, 3, 7, 5, 4, 3, 4, 6]
    );
    assert!(r[0].2.ends_with(b"Editor"));
    assert_eq!(&r[0].2[21..25], &[1, 0, 2, 0]);
    assert_eq!(&r[3].2[..2], &[1, 0]);
    assert_eq!(&r[4].2[4..6], &[1, 0]); // shared style
    assert!(r[4].2.ends_with(&0x301u32.to_le_bytes()));
    assert!(r[8].2.windows(6).any(|s| s == b"paused"));
    assert_eq!(&r[9].2, &[1, 0, 0, 0, 0, 0]); // no alternate history
}

use bytes::Bytes;
use mpx::rex::{data::apc, snapshot::Decoder, workspace::Frames};
use serde_json::json;

#[test]
fn restore_editor_across_fragmented_records_and_return_to_shell_with_scrollback() {
    let mut host = VtScreen::new(61, 6);
    for i in 0..156 {
        host.feed(format!("row {i}  {}\r\n", "r".repeat(i % 84)).as_bytes());
    }
    host.feed(b"\x1b[3g\x1b[4G\x1bH\x1b[6G\x1bH");
    host.feed("\x1b]2;Editor\x07\x1b[?1049h\x1b[?25l\x1b[?1h\x1b[?1004h\x1b[?2004h\x1b[?1002h\x1b[?1006h\x1b[>3u\x1b[2;5r\x1b[3;9Hξ\r\n\x1b[2;3;4:3;5;7;9;38;5;130;48;2;9;83;84m界😀e\u{301}r".as_bytes());
    let mut bytes = encode(&host, host.grid(), (8, 16));
    let snapshot_len = bytes.len();
    bytes.extend_from_slice(b"\x1b[3b");
    let mut parser = Decoder::default();
    for b in &bytes[..snapshot_len - 1] {
        assert!(parser.push(Bytes::from(vec![*b])).unwrap().is_none());
    }
    let (mut guest, extra) = parser
        .push(Bytes::copy_from_slice(&bytes[snapshot_len - 1..]))
        .unwrap()
        .unwrap();
    assert_eq!(guest.grid().history, host.grid().history);
    assert_eq!(guest.modes(), host.modes());
    assert_eq!(guest.title(), Some("Editor"));
    assert_eq!(guest.grid().tab_stops(), host.grid().tab_stops());
    assert_eq!(
        (guest.grid().scroll_top, guest.grid().scroll_bottom),
        (1, 4)
    );
    assert_eq!(guest.grid().cursor, host.grid().cursor);
    assert_eq!(guest.grid().current_style, host.grid().current_style);
    assert_eq!(extra.as_ref(), b"\x1b[3b");
    for input in [&extra[..], b"\x1b[?1049l" as &[u8], b"\r\n\tmore output"] {
        guest.feed(input);
        host.feed(input);
        assert_eq!(guest.grid().cursor, host.grid().cursor);
        assert!(guest.grid().screen_lines().eq(host.grid().screen_lines()));
    }
}

fn record(tag: u16, body: &[u8]) -> Vec<u8> {
    let mut bytes = tag.to_le_bytes().to_vec();
    bytes.extend((body.len() as u32).to_le_bytes());
    bytes.extend(crc32c::crc32c_append(crc32c::crc32c(&bytes), body).to_le_bytes());
    bytes.extend(body);
    bytes
}

#[test]
fn stream_reassembles_control_fragments_and_only_obeys_the_negotiated_nonce() {
    let screen = VtScreen::new(62, 3);
    let mut bytes = encode(&screen, screen.grid(), (8, 16));
    bytes.splice(10..10, record(511, b"optional record"));
    bytes.extend(b"first");
    bytes.extend(apc(25, &json!({"type":"resize","rows":999,"cols":999})));
    bytes.extend(apc(26, &json!({"type":"resize","rows":5,"cols":60})));
    bytes.extend(apc(
        26,
        &json!({"type":"resize","rows":5,"cols":60,"cell_width_px":12,"cell_height_px":23}),
    ));
    bytes.extend(apc(26, &json!({"type":"resize","rows":5,"cols":60})));
    bytes.extend(apc(26, &json!({"type":"theme_changed"})));
    bytes.extend(b"\r\nsecond");
    for chunk in [1, 2, 3, 32, bytes.len()] {
        let mut frames = Frames::new(26);
        let mut guest = VtScreen::new(1, 1);
        for part in bytes.chunks(chunk) {
            for frame in frames.push(Bytes::copy_from_slice(part)).unwrap() {
                frame.apply(&mut guest);
            }
        }
        assert_eq!((guest.grid().cols, guest.grid().rows), (60, 5));
        assert_eq!(guest.cell_size(), Some((12, 23)));
        assert!(guest.snapshot().contains("first"));
        assert!(guest.snapshot().contains("second"));
        assert!(!guest.snapshot().contains("resize"));
    }
}

#[test]
fn reject_bad_envelope_checksum_dimensions_rows_and_control_in_text_cells() {
    let mut host = VtScreen::new(7, 3);
    host.feed(b"hello");
    let bytes = encode(&host, host.grid(), (8, 16));
    let reject = |data: Vec<u8>| assert!(Decoder::default().push(data.into()).is_err());
    for i in [0, 8, 19, 40, bytes.len() - 1] {
        let mut broken = bytes.clone();
        broken[i] ^= 1;
        reject(broken);
    }
    let mut broken = bytes.clone();
    broken[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
    reject(broken);
    for (tag, offset, b) in [
        (1, 0, 0),
        (1, 1, 255),
        (2, 0, 1),
        (2, 12, 99),
        (3, 21, 88),
        (3, 23, 0x1b),
    ] {
        let mut broken = bytes[..10].to_vec();
        for (id, _, body) in records(&bytes) {
            let mut body = body.to_vec();
            if id == tag {
                body[offset] = b;
            }
            broken.extend(record(id, &body));
        }
        reject(broken);
    }
    for ctl in [
        apc(42, &json!({"type":"resize","cols":0,"rows":7})),
        apc(
            42,
            &json!({"type":"resize","cols":40,"rows":7,"cell_width_px":8}),
        ),
        apc(
            42,
            &json!({"type":"resize","cols":40,"rows":7,"cell_width_px":0,"cell_height_px":45}),
        ),
        b"\x1b_rex1;42;not-json\x1b\\".to_vec(),
        [b"\x1b_rex1;42;".to_vec(), vec![b'x'; 16385]].concat(),
    ] {
        let mut frames = Frames::new(42);
        assert!(frames.push(bytes.clone().into()).is_ok());
        assert!(frames.push(ctl.into()).is_err());
    }
}

#[test]
fn reconnect_retains_osc_metadata_character_sets_and_saved_cursor_attributes() {
    use mpx::rex::format::{Capture, Format, modes};
    let options = Capture {
        format: Format::Vt,
        trim: true,
        extra_protection: true,
        extra_pwd: true,
        extra_palette: true,
        extra_charsets: true,
        extra_modes: true,
        ..Default::default()
    };
    let mut host = VtScreen::new(52, 5);
    host.feed(b"\x1b]7;file:///tmp/example\x07\x1b]4;5;rgb:cc/bb/11;252;#abcdef\x07\x1b]10;#112233\x07\x1b]12;#445566\x07");
    host.feed(b"\x1b[?1007l\x1b[?1045h\x1b(0\x1b[1\"q\x1b7\x1b(B\x1b[0\"q\x1b)0\x0eq");
    let snapshot = encode(&host, host.grid(), (8, 16));
    let (mut client, _) = Decoder::default()
        .push(Bytes::from(snapshot))
        .unwrap()
        .unwrap();
    assert_eq!(modes(&host), modes(&client));
    let text = options.render(client.grid(), &client).unwrap();
    assert_eq!(text, options.render(host.grid(), &host).unwrap());
    assert!(text.contains("\x1b]4;5;rgb:cc/bb/11\x1b\\"));
    assert!(text.contains("\x1b]10;rgb:11/22/33\x1b\\"));
    assert!(text.contains("\x1b]7;file:///tmp/example"));
    assert!(text.ends_with("\x1b)0\x0e"));
    client.feed(b"x");
    assert!(client.snapshot().contains("─│"));
    client.feed(b"\x1b8l");
    assert!(client.snapshot().starts_with('┌'));
    let saved = options.render(client.grid(), &client).unwrap();
    assert!(saved.ends_with("\x1b[1\"q\x1b(0"));
    client.feed(b"\x1b]104;5\x07\x1b]110\x07\x1b]112\x07");
    let reset = options.render(client.grid(), &client).unwrap();
    assert!(reset.contains("\x1b]4;5;rgb:b2/94/bb"));
    assert!(!reset.contains("\x1b]10;"));
    assert!(reset.contains("\x1b]4;252;rgb:ab/cd/ef"));
    client.feed(b"\x1b]104\x07\x1bc");
    let reset = options.render(client.grid(), &client).unwrap();
    assert!(!reset.contains("file:///"));
    assert!(!reset.contains("rgb:ab/cd/ef"));
}

/// Construct a stream with Ghostty's page boundary independent of both the
/// history boundary and the app's message boundaries.
fn overlapping_pages(pages: &[&str], history: u64, older: &str) -> Vec<u8> {
    fn page(lines: &str) -> Vec<u8> {
        let mut screen = VtScreen::new(14, lines.lines().count());
        screen.feed(lines.replace('\n', "\r\n").as_bytes());
        let bytes = encode(&screen, screen.grid(), (8, 16));
        assert_eq!(records(&bytes)[2].0, 3);
        record(3, records(&bytes)[2].2)
    }
    let screen = VtScreen::new(14, 3);
    let data = encode(&screen, screen.grid(), (8, 16));
    let mut out = data[..10].to_vec();
    for (tag, _, body) in records(&data) {
        match tag {
            2 => {
                let mut header = body.to_vec();
                header[2..4].copy_from_slice(&(pages.len() as u16).to_le_bytes());
                header[4..12].copy_from_slice(&history.to_le_bytes());
                out.extend(record(tag, &header))
            }
            3 => {
                for lines in pages {
                    out.extend(page(lines))
                }
            }
            4 if !older.is_empty() => {
                out.extend(record(tag, &[0, 0, 1, 0, 0, 0]));
                out.extend(page(older))
            }
            _ => out.extend(record(tag, body)),
        }
    }
    out
}

#[test]
fn screen_page_can_start_in_history_after_a_phone_rotation() {
    for pages in [
        &["hist1\nhist2\ntop\nmiddle\nbottom"][..],
        &["hist1\nhist2\ntop", "middle\nbottom"],
        &["hist1\nhist2\ntop", "middle", "bottom"],
    ] {
        for older in ["", "hist0"] {
            let history = 2 + u64::from(!older.is_empty());
            let bytes = overlapping_pages(pages, history, older);
            let mut decoder = Decoder::default();
            let mut output = None;
            for chunk in bytes.chunks(5) {
                output = decoder.push(Bytes::copy_from_slice(chunk)).unwrap();
            }
            let (screen, end) = output.unwrap();
            assert!(end.is_empty());
            let grid = screen.grid();
            assert_eq!(grid.history_len(), history as usize);
            let lines = (0..grid.history_len() + 3)
                .map(|n| grid.line_text(n).unwrap())
                .collect::<Vec<_>>();
            assert_eq!(
                lines,
                ["hist0", "hist1", "hist2", "top", "middle", "bottom"]
                    [usize::from(older.is_empty())..]
            );
        }
    }
}

#[test]
fn screen_pages_require_full_coverage_and_only_the_first_can_overlap_history() {
    for (pages, history) in [
        (&["one\ntwo"][..], 0),
        (&["h1\nh2\ntop\nmiddle\nbottom"], 1),
        (&["h1", "top\nmiddle\nbottom"], 1),
        (&["h1\ntop", "middle\nbottom"], 2),
    ] {
        let bytes = overlapping_pages(pages, history, "");
        assert!(Decoder::default().push(bytes.into()).is_err())
    }
}

#[test]
fn continuation_cannot_smuggle_a_completed_command_into_another_screen() {
    let host = VtScreen::new(12, 3);
    let data = encode(&host, host.grid(), (8, 16));
    let insert = |extra: &[u8]| {
        let mut replaced = data[..10].to_vec();
        for (tag, _, body) in records(&data) {
            replaced.extend(record(tag, if tag == 7 { extra } else { body }));
        }
        Decoder::default().push(replaced.into())
    };
    for effect in [
        b"\x1b]52;c;ZGF0YQ==\x07".as_slice(),
        b"\x1b[4\x072",
        b"X\x1b",
        b"\x1b[2J",
    ] {
        assert!(insert(effect).is_err());
    }
    let (mut phone, _) = insert(b"\xe7\x95").unwrap().unwrap();
    phone.feed(b"\x8c!");
    assert!(phone.snapshot().contains("界!"));
}

#[test]
fn reattached_clients_keep_the_programs_mouse_protocol_and_pixel_size() {
    use mpx::keys::{KeyModifiers, MouseButton, MouseEventKind, encode_mouse_with_cell};
    for (flag, expected) in [
        (1005, b"\x1b[M \xc2\x9c)".as_slice()),
        (1006, b"\x1b[<0;124;9M"),
        (1015, b"\x1b[32;124;9M"),
        (1016, b"\x1b[<0;1359;162M"),
    ] {
        let mut host = VtScreen::new(150, 24);
        host.feed(format!("\x1b[?1003h\x1b[?{flag}h").as_bytes());
        let data = encode(&host, host.grid(), (11, 19));
        let (client, _) = Decoder::default().push(data.into()).unwrap().unwrap();
        let report = encode_mouse_with_cell(
            &client.modes(),
            MouseEventKind::Down(MouseButton::Left),
            124,
            9,
            KeyModifiers::NONE,
            client.cell_size().unwrap(),
        )
        .unwrap();
        assert_eq!(report, expected, "{flag}");
    }
    let mut screen = VtScreen::new(80, 24);
    screen.feed(b"\x1b[?9h");
    let (client, _) = Decoder::default()
        .push(encode(&screen, screen.grid(), (8, 16)).into())
        .unwrap()
        .unwrap();
    assert!(
        encode_mouse_with_cell(
            &client.modes(),
            MouseEventKind::Up(MouseButton::Right),
            4,
            5,
            KeyModifiers::CONTROL,
            (8, 16)
        )
        .is_none()
    );
}

#[test]
fn hyperlinks_survive_scrollback_and_writing_at_the_restored_cursor() {
    let mut screen = VtScreen::new(24, 4);
    screen.feed(b"\x1b]8;id=work;https://example.org/archive\x07\x1b[1mold\x1b[m\x1b]8;;\x07\r\n");
    screen.feed(b"a\r\nb\r\nc\r\n\x1b]8;;https://example.org/live\x07new");
    let snapshot = encode(&screen, screen.grid(), (8, 16));
    let (mut client, _) = Decoder::default().push(snapshot.into()).unwrap().unwrap();
    client.feed(b"+\x1b]8;;\x07.");
    let grid = client.grid();
    let old = grid.line_cell(0, 0).unwrap().style;
    assert!(old.bold);
    assert_eq!(
        old.link.unwrap().with_body(str::to_string),
        "id=work;https://example.org/archive"
    );
    let expected = grid.get_cell(0, 3).unwrap().style.link.unwrap();
    assert_eq!(
        expected.with_body(str::to_string),
        ";https://example.org/live"
    );
    assert_eq!(grid.get_cell(3, 3).unwrap().style.link, Some(expected));
    assert_eq!(grid.get_cell(4, 3).unwrap().style.link, None);
}

#[test]
fn live_and_restored_terminal_links_use_the_same_destination_rules() {
    use mpx::rex::workspace::{Frame, TerminalView};
    let mut host = VtScreen::new(20, 4);
    let mut live = TerminalView::new(20, 4, 100);
    let incoming = b"\x1bc\x1b]8;;file:///private/data\x07A\x1b]8;;\x07\x1b]8;;https://example.org@invalid.test/x\x07B\x1b]8;;\x07\x1b]8;id=x:y=3;https://example.org/page\x07C";
    host.feed(incoming);
    live.apply(Frame::Bytes(Bytes::from_static(incoming)));
    let (guest, _) = Decoder::default()
        .push(encode(&host, host.grid(), (8, 16)).into())
        .unwrap()
        .unwrap();
    for screen in [live.screen(), guest.as_ref()] {
        let grid = screen.grid();
        assert_eq!(screen.snapshot(), "ABC\n");
        assert!(grid.get_cell(0, 0).unwrap().style.link.is_none());
        assert!(grid.get_cell(1, 0).unwrap().style.link.is_none());
        assert_eq!(
            grid.get_cell(2, 0)
                .unwrap()
                .style
                .link
                .unwrap()
                .with_body(str::to_string),
            "id=x;https://example.org/page"
        );
    }
}

#[test]
fn excessive_link_metadata_still_delivers_the_text_and_following_links() {
    let mut host = VtScreen::new(20, 3);
    let uri = format!(";https://example.org/{}", "x".repeat(8200));
    let long = mpx::vt::LinkId::intern(&uri).unwrap();
    host.feed(b"\x1b[3mword\x1b[m\x1b]8;;https://example.org\x07web");
    host.grid_mut().get_cell_mut(0, 0).unwrap().style.link = Some(long);
    let data = encode(&host, host.grid(), (8, 16));
    assert!(data.len() < 4096);
    let (guest, _) = Decoder::default().push(data.into()).unwrap().unwrap();
    assert_eq!(guest.snapshot(), "wordweb\n");
    let first = guest.grid().get_cell(0, 0).unwrap().style;
    assert!(first.italic && first.link.is_none());
    assert!(guest.grid().get_cell(4, 0).unwrap().style.link.is_some());
}

#[test]
fn dense_links_preserve_destinations_across_visible_and_history_pages() {
    let mut screen = VtScreen::new(80, 16);
    for i in 0..1100 {
        screen.feed(format!("\x1b]8;;https://example.org/{i}\x07x").as_bytes());
    }
    screen.feed(b"\x1b]8;;\x07");
    for history in [0, 14] {
        let snapshot = encode(&screen, screen.grid(), (8, 16));
        let (client, _) = Decoder::default().push(snapshot.into()).unwrap().unwrap();
        let grid = client.grid();
        assert_eq!(grid.history_len(), history);
        for i in 0..1100 {
            let cell = grid.line_cell(i / 80, i % 80).unwrap();
            assert_eq!(cell.c, 'x');
            assert_eq!(
                cell.style.link.unwrap().with_body(str::to_string),
                format!(";https://example.org/{i}")
            );
        }
        for _ in 0..16 {
            screen.feed(b"\r\n");
        }
    }
}

#[test]
fn replacing_a_snapshot_limits_existing_history_without_capping_future_output() {
    use mpx::rex::workspace::{Frame, TerminalView};
    let mut remote = VtScreen::new(40, 2);
    remote.feed(b"one\r\ntwo\r\nthree\r\nfour\r\nfive");
    let snapshot = encode(&remote, remote.grid(), (8, 16));
    let mut pane = TerminalView::new(40, 2, 2);
    let (screen, _) = Decoder::default().push(snapshot.into()).unwrap().unwrap();
    pane.apply(Frame::Snapshot(screen));
    assert_eq!(pane.screen().grid().history_len(), 2);
    assert_eq!(pane.screen().grid().line_text(0).unwrap(), "two");
    pane.apply(Frame::Bytes("\r\nsix".into()));
    assert_eq!(pane.screen().grid().line_text(0).unwrap(), "three");

    // Starting from a narrow transfer budget must not discard live lines.
    let mut pane = TerminalView::new(1, 1, 5);
    remote.grid_mut().set_history_limit(1);
    pane.apply(Frame::Snapshot(Box::new(remote)));
    pane.apply(Frame::Bytes("\r\nsix\r\nseven\r\neight".into()));
    assert_eq!(pane.screen().grid().history_len(), 4);
    assert_eq!(pane.screen().grid().line_text(0).unwrap(), "three");
    assert_eq!(pane.screen().grid().line_text(3).unwrap(), "six");
}

#[test]
fn a_snapshot_keeps_palette_defaults_separate_from_application_overrides() {
    use mpx::vt::{CellStyle, Color, Theme};
    let mut host = VtScreen::new(24, 3);
    host.set_theme(
        Theme {
            colors: [
                Some([0xab, 0xcd, 0xef]),
                Some([0x01, 0x23, 0x45]),
                Some([0, 255, 35]),
            ],
            palette: [(123, [255, 0, 255])].into(),
            light: false,
        }
        .into(),
    );
    host.feed(b"\x1b]4;123;#112233\x07\x1b]10;#446688\x07");
    let mut bytes = encode(&host, host.grid(), (8, 16));
    let style = CellStyle {
        bg: Some(Color::Indexed(123)),
        ..Default::default()
    };
    let mut view = VtScreen::new(1, 1);
    let mut frames = Frames::new(812);
    let snapshot = frames
        .push(Bytes::from(std::mem::take(&mut bytes)))
        .unwrap();
    for frame in snapshot {
        frame.apply(&mut view)
    }
    let look = |view: &VtScreen| view.color_overrides().unwrap().style(style);
    assert_eq!(look(&view).fg, Some(Color::Rgb(68, 102, 136)));
    assert_eq!(look(&view).bg, Some(Color::Rgb(17, 34, 51)));
    view.feed(b"\x1b]104;123\x07\x1b]110\x07");
    assert_eq!(look(&view).fg, Some(Color::Rgb(171, 205, 239)));
    assert_eq!(look(&view).bg, Some(Color::Rgb(255, 0, 255)));
    let msg = apc(
        812,
        &json!({"type":"theme","foreground":"#eeeeee","palette":["123=123abc"]}),
    );
    for chunk in msg.chunks(3) {
        for frame in frames.push(Bytes::copy_from_slice(chunk)).unwrap() {
            frame.apply(&mut view);
        }
    }
    assert_eq!(look(&view).fg, Some(Color::Rgb(238, 238, 238)));
    assert_eq!(look(&view).bg, Some(Color::Rgb(18, 58, 188)));
    let bad = apc(
        812,
        &json!({"type":"theme","foreground":"\u{1b}]52;c;payload"}),
    );
    assert!(frames.push(Bytes::from(bad)).is_err());
}
