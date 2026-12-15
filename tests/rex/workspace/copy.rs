use super::*;

#[test]
fn copy_search_selection_remains_local_even_if_the_remote_emits_osc52() {
    let mut a = app();
    a.feed("block:B", b"\x1b]52;c;dW5zYWZl\x07");
    for i in 0..65 {
        a.feed("block:B", format!("row {i}\r\n").as_bytes())
    }
    prefix(&mut a, '[');
    key(&mut a, K::Char('/'));
    for c in "row 31".chars() {
        key(&mut a, K::Char(c));
    }
    key(&mut a, K::Enter);
    assert!(matches!(key(&mut a,K::Char('y')),Action::Yank(v) if v.trim()=="row 31"));
    assert_eq!(a.mode, Mode::Normal);
}

#[test]
fn shared_copy_highlights_only_the_selection_and_tracks_it_across_incoming_output() {
    use mpx::vt::{Color, VtScreen};
    let mut a = app();
    let mut monitor = VtScreen::live(100, 24);
    for row in 0..55 {
        a.feed("block:B", format!("item-{row} abc\r\n").as_bytes());
    }
    monitor.feed(&a.frame().unwrap());
    prefix(&mut a, '[');
    key(&mut a, K::Char('?'));
    assert!(matches!(
        a.event(Event::Paste("item-\n12".into())),
        Action::None
    ));
    monitor.feed(&a.frame().unwrap());
    let status: String = (0..100)
        .map(|x| monitor.grid().get_cell(x, 23).unwrap().c)
        .collect();
    assert!(status.contains("?item-12"));
    key(&mut a, K::Enter);
    key(&mut a, K::Char('v'));
    for _ in 0..3 {
        key(&mut a, K::Right);
    }
    monitor.feed(&a.frame().unwrap());
    let (x, y) = (monitor.grid().cursor.x, monitor.grid().cursor.y);
    assert!(monitor.grid().cursor.visible);
    assert_eq!(x, 63);
    assert!(y < 23);
    for output in [b"".as_slice(), b"more\r\nmore\r\n"] {
        a.feed("block:B", output);
        monitor.feed(&a.frame().unwrap());
        let g = monitor.grid();
        assert_eq!(g.get_cell(60, y).unwrap().c, 'i');
        assert_eq!(
            g.get_cell(63, y).unwrap().style.bg,
            Some(Color::Rgb(255, 140, 0))
        );
        assert_eq!(g.get_cell(64, y).unwrap().style.bg, None);
    }
    assert!(matches!(key(&mut a,K::Char('y')),Action::Yank(v) if v=="item"));
    monitor.feed(&a.frame().unwrap());
    assert_eq!(monitor.grid().get_cell(60, y).unwrap().style.bg, None);
    assert!(matches!(key(&mut a,K::Char('g')),Action::Write(_,data) if data=="g"));
}

#[test]
fn shared_line_selection_drops_on_reflow_or_change_of_target() {
    use mpx::rex::workspace::Frame;
    let mut a = app();
    a.feed("block:B", b"abc\r\ndef\r\n");
    prefix(&mut a, '[');
    for c in ['g', 'V', 'j'] {
        key(&mut a, K::Char(c));
    }
    assert!(matches!(key(&mut a,K::Char('y')),Action::Yank(v) if v.trim()=="abc\ndef"));
    prefix(&mut a, '[');
    for c in ['g', 'V', 'j'] {
        key(&mut a, K::Char(c));
    }
    a.apply(
        "block:B",
        Frame::Resize(mpx::rex::layout::TerminalSize {
            cols: 16,
            rows: 10,
            cell: None,
        }),
    );
    assert!(matches!(key(&mut a,K::Char('y')),Action::Yank(v) if v.trim()=="def"));
    prefix(&mut a, '[');
    key(&mut a, K::Char('v'));
    let mut other = reply();
    other["selected_session"]["view"]["windows"][0]["focused_block_id"] = json!("block:A");
    a.view("Local", Board::bootstrap(&other, None).unwrap(), false);
    assert_eq!(a.mode, Mode::Normal);
    assert!(
        matches!(key(&mut a,K::Char('y')),Action::Write(id,data) if id=="block:A" && data=="y")
    );
}

#[test]
fn shared_mouse_scroll_and_shift_selection_never_send_bytes_to_the_remote_program() {
    use mpx::keys::{MouseButton::Left, MouseEvent, MouseEventKind::*};
    let mut a = app();
    let m = |kind, column, modifiers| {
        Event::Mouse(MouseEvent {
            kind,
            column,
            row: 1,
            modifiers,
        })
    };
    a.feed("block:B", b"one\r\ntwo four\x1b[?1000h\x1b[?1006h");
    assert!(
        matches!(a.event(m(Down(Left),61,M::NONE)),Action::Send(_,Command::Request{payload,..}) if payload["args"]["data"]=="\x1b[<0;2;2M")
    );
    for (kind, col) in [(Down(Left), 60), (Drag(Left), 60), (Drag(Left), 61)] {
        assert!(matches!(a.event(m(kind, col, M::SHIFT)), Action::None));
    }
    assert!(matches!(a.event(m(Up(Left),62,M::SHIFT)),Action::Yank(s) if s=="two"));
    assert_eq!(a.mode, Mode::Normal);
    a.feed("block:B", b"\x1b[?1000l");
    for _ in 0..30 {
        a.feed("block:B", b"\r\nhello");
    }
    a.event(m(ScrollUp, 65, M::NONE));
    assert_eq!(a.mode, Mode::Copy);
    a.event(m(ScrollDown, 65, M::NONE));
    assert_eq!(a.mode, Mode::Normal);
    prefix(&mut a, '[');
    a.event(m(ScrollDown, 65, M::NONE));
    assert_eq!(a.mode, Mode::Copy);
    a.event(m(Down(Left), 62, M::NONE));
    assert!(matches!(a.event(m(Up(Left),58,M::NONE)), Action::Yank(t) if t=="hel"));
}

#[test]
fn shared_paste_buffer_accepts_explicit_selections_and_never_follows_a_reconnect() {
    let mut a = app();
    a.feed("block:B", b"local\x1b[?2004h");
    prefix(&mut a, '[');
    assert!(matches!(key(&mut a,K::Char('y')),Action::Yank(t) if t=="local"));
    a.feed("block:B", b"\x1b]52;c;dW5zYWZl\x07");
    assert!(
        matches!(prefix(&mut a,']'),Action::Write(id,t) if id=="block:B"&&t=="\x1b[200~local\x1b[201~")
    );
    let mut other = reply();
    other["client_id"] = json!("client:new");
    a.view("Local", Board::bootstrap(&other, None).unwrap(), true);
    assert!(matches!(prefix(&mut a, ']'), Action::None));
}

#[test]
fn shared_page_up_enters_copy_mode_and_emacs_movement_takes_precedence_over_the_prefix() {
    let mut a = App::new(
        &Config {
            mode_keys: mpx::config::ModeKeys::Emacs,
            ..Default::default()
        },
        Profiles::default(),
        (100, 24),
    )
    .unwrap();
    a.view("Local", Board::bootstrap(&reply(), None).unwrap(), true);
    for _ in 0..40 {
        a.feed("block:B", b"line\r\n");
    }
    a.feed("block:B", b"abc");
    key_mod(&mut a, 'b');
    key(&mut a, K::PageUp);
    let mut t = mpx::vt::VtScreen::live(100, 24);
    t.feed(&a.frame().unwrap());
    assert_eq!(t.grid().get_cell(60, 22).unwrap().c, 'l');
    key_mod(&mut a, 'g');
    prefix(&mut a, '[');
    key_mod(&mut a, 'b');
    key_mod(&mut a, 'b');
    assert_eq!(a.mode, Mode::Copy);
    t.feed(&a.frame().unwrap());
    assert_eq!(t.grid().cursor.x, 61);
    key_mod(&mut a, 'g');
    assert_eq!(a.mode, Mode::Normal);

    fn key_mod(a: &mut App, c: char) {
        a.event(Event::Key(KeyEvent::new(K::Char(c), M::CONTROL)));
    }
}

#[test]
fn a_short_tui_can_scroll_search_and_yank_hidden_live_rows_and_scrollback() {
    use mpx::keys::{MouseEvent, MouseEventKind::*};
    use mpx::rex::{layout::TerminalSize, workspace::Frame};
    use mpx::vt::VtScreen;
    let mut app = app();
    let mut display = VtScreen::live(100, 24);
    app.apply(
        "block:B",
        Frame::Resize(TerminalSize {
            cols: 40,
            rows: 60,
            cell: None,
        }),
    );
    for row in 1..=60 {
        app.feed("block:B", format!("\x1b[{row};1Hline-{row:02}").as_bytes());
    }
    let wheel = |kind| {
        Event::Mouse(MouseEvent {
            kind,
            column: 60,
            row: 3,
            modifiers: M::NONE,
        })
    };
    app.event(wheel(ScrollUp));
    display.feed(&app.frame().unwrap());
    assert_eq!(app.mode, Mode::Copy);
    assert!(display.grid().line_text(0).unwrap().ends_with("line-35"));
    app.event(wheel(ScrollDown));
    assert_eq!(app.mode, Mode::Normal);
    app.feed("block:B", b"\r\nline-61\r\nline-62");
    display.feed(&app.frame().unwrap());
    assert!(display.grid().line_text(22).unwrap().ends_with("line-62"));

    prefix(&mut app, '[');
    key(&mut app, K::Char('?'));
    app.event(Event::Paste("line-17".into()));
    key(&mut app, K::Enter);
    display.feed(&app.frame().unwrap());
    let y = display.grid().cursor.y;
    assert!(display.grid().line_text(y).unwrap().ends_with("line-17"));
    key(&mut app, K::Char('v'));
    for _ in 0..6 {
        key(&mut app, K::Right);
    }
    app.feed("block:B", b"\r\nline-63");
    display.feed(&app.frame().unwrap());
    assert!(display.grid().line_text(y).unwrap().ends_with("line-17"));
    assert!(matches!(key(&mut app,K::Char('y')),Action::Yank(v) if v=="line-17"));

    prefix(&mut app, '[');
    key(&mut app, K::Char('g'));
    key(&mut app, K::Char('g'));
    display.feed(&app.frame().unwrap());
    assert!(display.grid().line_text(0).unwrap().ends_with("line-01"));
    assert!(display.grid().line_text(3).unwrap().ends_with("line-04"));
    key(&mut app, K::Char('G'));
    display.feed(&app.frame().unwrap());
    assert!(display.grid().line_text(22).unwrap().ends_with("line-63"));
}
