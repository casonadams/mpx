use crossterm::event as host;
use mpx::keys::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use mpx::tui::terminal::{
    attach_query, enter_sequence, forward_events, from_host, leave_sequence, margins_reply,
    osc_color_reply, palette_reply, parse_color_spec, report_from,
};

#[cfg(unix)]
mod writer {
    use std::fs::File;
    use std::io::{ErrorKind, Write};
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    use mpx::tui::terminal::TerminalWriter;
    use tokio::io::AsyncReadExt;

    fn socket_pair() -> (TerminalWriter, tokio::net::UnixStream) {
        let (send, receive) = UnixStream::pair().unwrap();
        send.set_nonblocking(true).unwrap();
        receive.set_nonblocking(true).unwrap();
        let writer = TerminalWriter::new(File::from(OwnedFd::from(send))).unwrap();
        (writer, tokio::net::UnixStream::from_std(receive).unwrap())
    }

    #[tokio::test]
    async fn stalled_reader_can_resume_partial_writes_in_order() {
        let (mut writer, mut reader) = socket_pair();
        let mut payload: Vec<u8> = (0..1024 * 1024).map(|i| (i % 251) as u8).collect();
        writer.write_all(&payload).unwrap();
        assert!(
            tokio::time::timeout(Duration::from_millis(30), writer.drain())
                .await
                .is_err()
        );
        assert!(
            writer.pending(),
            "the paused reader must leave bytes pending"
        );

        writer.write_all(b"after pause").unwrap();
        payload.extend_from_slice(b"after pause");
        let mut actual = vec![0; payload.len()];
        tokio::time::timeout(Duration::from_secs(1), async {
            let (sent, read) = tokio::join!(writer.drain(), reader.read_exact(&mut actual));
            sent.unwrap();
            read.unwrap();
        })
        .await
        .unwrap();
        assert_eq!(actual, payload);
        assert!(!writer.pending());
    }

    #[tokio::test]
    async fn oversized_output_is_rejected_before_queueing_any_bytes() {
        let (mut writer, reader) = socket_pair();
        let error = writer
            .write_all(&vec![b'x'; 8 * 1024 * 1024 + 1])
            .unwrap_err();
        assert!(error.to_string().contains("pending limit"));
        assert!(!writer.pending());
        let mut byte = [0];
        assert_eq!(
            reader.try_read(&mut byte).unwrap_err().kind(),
            ErrorKind::WouldBlock
        );
        assert!(writer.flush().is_err());
    }

    #[tokio::test]
    async fn a_blocking_descriptor_cannot_be_registered() {
        let (blocking, _peer) = UnixStream::pair().unwrap();
        match TerminalWriter::new(File::from(OwnedFd::from(blocking))) {
            Ok(_) => panic!("accepted a blocking descriptor"),
            Err(error) => assert_eq!(error.kind(), ErrorKind::InvalidInput),
        }
    }
}

#[test]
fn host_keys_arrive_with_their_modifiers_and_kind() {
    let mut key = host::KeyEvent::new(
        host::KeyCode::Char('a'),
        host::KeyModifiers::CONTROL | host::KeyModifiers::ALT | host::KeyModifiers::SUPER,
    );
    key.kind = host::KeyEventKind::Release;
    assert_eq!(
        from_host(host::Event::Key(key)),
        Some(Event::Key(KeyEvent::new_with_kind(
            KeyCode::Char('a'),
            KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER,
            KeyEventKind::Release,
        )))
    );
    let f5 = host::KeyEvent::new(host::KeyCode::F(5), host::KeyModifiers::SHIFT);
    assert_eq!(
        from_host(host::Event::Key(f5)),
        Some(Event::Key(KeyEvent::new(
            KeyCode::F(5),
            KeyModifiers::SHIFT
        )))
    );
}

#[tokio::test]
async fn forwarded_input_is_stamped_skips_unused_keys_and_ends_when_the_reader_fails() {
    let before = std::time::Instant::now();
    let mut queued = vec![
        Ok(host::Event::FocusGained),
        Ok(host::Event::Key(host::KeyEvent::new(
            host::KeyCode::CapsLock,
            host::KeyModifiers::NONE,
        ))),
        Ok(host::Event::Resize(80, 24)),
        Err(std::io::Error::other("terminal gone")),
    ]
    .into_iter();
    let mut rx = forward_events(move || queued.next().expect("read past the failure"));
    let mut got = Vec::new();
    while let Ok(Some(received)) =
        tokio::time::timeout(std::time::Duration::from_secs(1), rx.recv()).await
    {
        assert!(received.at >= before, "stamped when read");
        got.push(received.event);
    }
    assert_eq!(got, [Event::FocusGained, Event::Resize(80, 24)]);
}

#[test]
fn host_keys_mpx_has_no_use_for_are_dropped() {
    for code in [
        host::KeyCode::CapsLock,
        host::KeyCode::Null,
        host::KeyCode::Media(host::MediaKeyCode::Play),
        host::KeyCode::Modifier(host::ModifierKeyCode::LeftShift),
    ] {
        let key = host::KeyEvent::new(code, host::KeyModifiers::NONE);
        assert_eq!(from_host(host::Event::Key(key)), None, "{code:?}");
    }
}

#[test]
fn host_mouse_paste_focus_and_resize_events_carry_over() {
    let drag = host::MouseEvent {
        kind: host::MouseEventKind::Drag(host::MouseButton::Middle),
        column: 3,
        row: 7,
        modifiers: host::KeyModifiers::SHIFT,
    };
    assert_eq!(
        from_host(host::Event::Mouse(drag)),
        Some(Event::Mouse(MouseEvent {
            kind: MouseEventKind::Drag(MouseButton::Middle),
            column: 3,
            row: 7,
            modifiers: KeyModifiers::SHIFT,
        }))
    );
    let cases = [
        (host::Event::Paste("hi".into()), Event::Paste("hi".into())),
        (host::Event::FocusGained, Event::FocusGained),
        (host::Event::FocusLost, Event::FocusLost),
        (host::Event::Resize(100, 40), Event::Resize(100, 40)),
    ];
    for (theirs, ours) in cases {
        assert_eq!(from_host(theirs), Some(ours));
    }
}

#[test]
fn a_terminal_reporting_mode_69_supports_margins() {
    for ps in ["1", "2", "3"] {
        let reply = format!("\x1b[?69;{ps}$y\x1b[?62;22c");
        assert_eq!(margins_reply(reply.as_bytes()), Some(true), "Ps {ps}");
    }
}

#[test]
fn an_unknown_or_unanswered_mode_means_no_margins() {
    assert_eq!(margins_reply(b"\x1b[?69;0$y\x1b[?62c"), Some(false));
    assert_eq!(
        margins_reply(b"\x1b[?69;4$y\x1b[?1;2c"),
        Some(false),
        "permanently reset"
    );
    assert_eq!(
        margins_reply(b"\x1b[?65;1;9c"),
        Some(false),
        "only DA1 came back"
    );
}

#[test]
fn the_answer_waits_for_device_attributes() {
    assert_eq!(margins_reply(b""), None);
    assert_eq!(margins_reply(b"\x1b[?69;1$y"), None);
    assert_eq!(
        margins_reply(b"\x1b[?69;1$y\x1b[?62;22"),
        None,
        "DA1 cut short"
    );
}

#[test]
fn terminal_color_specs_scale_every_digit_width_to_eight_bits() {
    assert_eq!(parse_color_spec("rgb:ffff/8080/0000"), Some((255, 128, 0)));
    assert_eq!(parse_color_spec("rgb:ff/80/00"), Some((255, 128, 0)));
    assert_eq!(parse_color_spec("rgb:f/8/0"), Some((255, 136, 0)));
    assert_eq!(parse_color_spec("rgb:2e2e/3434/4040"), Some((46, 52, 64)));
    assert_eq!(parse_color_spec("#2e3440"), Some((46, 52, 64)));
    for bad in [
        "",
        "rgb:",
        "rgb:ff/ff",
        "rgb:ff/ff/ff/ff",
        "rgb:fffff/0/0",
        "rgb:zz/0/0",
        "#fff",
        "red",
    ] {
        assert_eq!(parse_color_spec(bad), None, "{bad}");
    }
}

#[test]
fn color_answers_are_found_among_the_other_replies_whatever_ends_them() {
    let reply =
        b"\x1b]10;rgb:d8d8/dede/e9e9\x1b\\\x1b]11;rgb:2e2e/3434/4040\x07\x1b[?69;2$y\x1b[?62c";
    let report = report_from(reply);
    assert_eq!(report.fg, Some((216, 222, 233)));
    assert_eq!(report.bg, Some((46, 52, 64)));
    assert!(report.margins);

    let silent = report_from(b"\x1b[?62c");
    assert_eq!((silent.fg, silent.bg, silent.margins), (None, None, false));
    assert_eq!(
        osc_color_reply(b"\x1b]11;rgb:0000/0000/0000", 11),
        None,
        "unterminated"
    );
    assert_eq!(
        osc_color_reply(b"\x1b]10;rgb:ffff/ffff/ffff\x07", 11),
        None,
        "other code"
    );
}

#[test]
fn entering_the_tui_switches_screens_and_leaving_hands_the_shell_its_own_back() {
    let enter = String::from_utf8(enter_sequence()).unwrap();
    for wanted in ["\x1b[?1049h", "\x1b[?25l", "\x1b[?2004h", "\x1b[?7l"] {
        assert!(enter.contains(wanted), "enter lacks {wanted:?}");
    }
    assert!(
        !enter.contains("\x1b[?1004h"),
        "focus reports wait for focus-events"
    );
    let leave = String::from_utf8(leave_sequence()).unwrap();
    for wanted in [
        "\x1b[?1049l",
        "\x1b[?25h",
        "\x1b[?2004l",
        "\x1b[?1004l",
        "\x1b[?7h",
        "\x1b[0 q",
    ] {
        assert!(leave.contains(wanted), "leave lacks {wanted:?}");
    }
    assert!(
        !leave.contains("\x1b[?1049h"),
        "leave must not enter the alternate screen"
    );
    assert!(!enter.contains("\x1b[?1049l"), "enter must not leave it");
}

#[test]
fn the_attach_query_asks_for_every_palette_color_before_the_da1_that_ends_it() {
    let query = String::from_utf8(attach_query(true)).unwrap();
    for index in 0..256 {
        assert!(
            query.contains(&format!("\x1b]4;{index};?\x1b\\")),
            "color {index}"
        );
    }
    assert!(query.ends_with("\x1b[c"), "DA1 last");
}

#[test]
fn palette_answers_are_matched_by_index_not_by_prefix() {
    let reply = b"\x1b]4;1;rgb:dc/32/2f\x1b\\\x1b]4;10;rgb:00/ff/00\x07\x1b[?62c";
    let report = report_from(reply);
    assert_eq!(report.palette.get(1), Some((220, 50, 47)));
    assert_eq!(report.palette.get(10), Some((0, 255, 0)));
    assert_eq!(report.palette.get(0), None);
    assert_eq!(palette_reply(reply, 11), None);
    assert_eq!(
        report.fg, None,
        "an OSC 4 answer for color 10 is not the default foreground"
    );
}

#[test]
fn without_dimming_the_attach_query_asks_only_about_margins() {
    let query = String::from_utf8(attach_query(false)).unwrap();
    assert_eq!(query, "\x1b[?69$p\x1b[c");
}
