use super::*;

#[test]
fn external_link_confirmation_shows_the_real_destination_and_ignores_non_web_schemes() {
    use mpx::rex::workspace::Link;
    for invalid in [
        "file:///private/confidential",
        "javascript:alert(1)",
        "https://x.invalid@other.invalid/",
        "https://x.invalid%2f@other.invalid/",
        "https://x.invalid\\@other.invalid",
        "https://x.invalid/\ntext",
        " https://x.invalid/",
        "https://localhost:5000/login",
        "https://[::1]:8080",
        "http://127.0.0.1:8000/",
        "http://127.0.0.1.:8000/",
        "http://app.localhost./",
        "http://127.1/",
        "http://0177.0.0.1/",
        "http://0x7f000001/",
        "http://2130706433/",
        "http://[::ffff:127.0.0.1]/",
        "http://[example.test]/",
        "http://example.org@ex/",
        "http://ex@ex:55/",
        "http://ex:secret@ex:55/",
        "http://ex:invalid/",
        "http://example.org:65537/",
        "http://%31%32%37.1/",
        "mailto:dev@example.invalid?attach=/tmp/no",
        "mailto:-A/dev/null",
    ] {
        assert!(Link::parse(invalid).is_err(), "{invalid:?}");
    }
    for (url, target) in [
        ("https://docs.invalid:9443/a#b", "https://docs.invalid:9443"),
        ("mailto:user+test@team.invalid", "user+test@team.invalid"),
        ("http://intranet/a?b", "http://intranet"),
        ("http://192.0.2.1:8000/", "http://192.0.2.1:8000"),
        ("https://[2001:db8::1]/", "https://[2001:db8::1]"),
    ] {
        assert_eq!(Link::parse(url).unwrap().destination(), target);
    }
}

#[test]
fn recent_links_are_real_destinations_for_this_pane_in_reverse_display_order() {
    use mpx::rex::workspace::{Frame, Link, OpenLink, TerminalView};
    let mut pane = TerminalView::new(18, 3, 6);
    pane.apply(Frame::Bytes(bytes::Bytes::from_static(
        b"\x1b]8;id=one;https://example.org/one\x07other.test\x1b]8;;\x07\r\n\
        \x1b]8;;https://example.org/two\x07wrapped and continued\x1b]8;;\x07\r\n\
        \x1b]8;id=again;https://example.org/one\x07again\x1b]8;;\x07\r\n\
        \x1b[8m\x1b]8;;https://example.org/hidden\x07hidden\x1b[m\x1b]8;;\x07\r\n\
        \x1b]8;;file:///path\x07file\x1b]8;;\x07\x1b]8;;mailto:user@example.org\x07mail",
    )));
    let history = pane.link_history();
    let urls: Vec<_> = history.lines().rev().collect();
    assert_eq!(
        urls,
        [
            "mailto:user@example.org",
            "https://example.org/one",
            "https://example.org/two"
        ]
    );
    let selected = OpenLink::selected(Link::parse(urls[1]).unwrap());
    pane.apply(Frame::Bytes(bytes::Bytes::from_static(b"\x1bc")));
    // RIS clears the visible screen, while scrollback is retained.
    assert!(!pane.link_history().contains("mailto:"));
    assert!(pane.link_history().contains("example.org/two"));
    pane.apply(Frame::Snapshot(Box::new(mpx::vt::VtScreen::new(18, 3))));
    assert!(pane.link_history().is_empty());
    assert_eq!(selected.link.destination(), "https://example.org");
    assert!(selected.active());
    selected.respond(false);
}

#[test]
fn a_link_chooser_is_bounded_even_with_many_unique_destinations() {
    use mpx::rex::workspace::{Frame, TerminalView};
    let mut pane = TerminalView::new(80, 12, 10);
    let mut text = String::new();
    for n in 0..550 {
        text.push_str(&format!("\x1b]8;;https://example.org/{n}\x07x"));
    }
    pane.apply(Frame::Bytes(text.into()));
    let history = pane.link_history();
    let urls: Vec<_> = history.lines().rev().collect();
    assert_eq!(urls.len(), 512);
    assert_eq!(urls[0], "https://example.org/549");
    assert_eq!(urls[511], "https://example.org/38");
}

#[test]
fn links_picker_keeps_the_displayed_urls_stable_and_never_opens_a_browser() {
    use mpx::vt::VtScreen;
    let mut a = app();
    let mut monitor = VtScreen::live(100, 24);
    let open = |a: &mut App| {
        prefix(a, ':');
        a.event(Event::Paste("links".into()));
        assert!(matches!(key(a, K::Enter), Action::None));
    };
    open(&mut a);
    assert_eq!(a.mode, Mode::Normal);
    assert!(a.notice.contains("No links"));
    a.feed(
        "block:A",
        b"\x1b]8;;https://example.org/elsewhere\x07other\x1b]8;;\x07",
    );
    a.feed(
        "block:B",
        b"\x1b]8;;https://example.org/history\x07wrong.org\x1b]8;;\x07\r\n",
    );
    for _ in 0..55 {
        a.feed("block:B", b"more\r\n");
    }
    a.feed(
        "block:B",
        b"\x1b]8;;https://example.org/visible\x07here\x1b]8;;\x07",
    );
    monitor.feed(&a.frame().unwrap());
    open(&mut a);
    monitor.feed(&a.frame().unwrap());
    let lines = monitor.snapshot();
    assert!(lines.contains("Terminal links"));
    assert!(!lines.contains("elsewhere") && !lines.contains("wrong.org"));
    assert!(lines.find("/visible").unwrap() < lines.find("/history").unwrap());
    key(&mut a, K::Char('/'));
    a.event(Event::Paste("HISTORY".into()));
    monitor.feed(&a.frame().unwrap());
    assert!(!monitor.snapshot().contains("/visible"));
    a.feed(
        "block:B",
        b"\x1b]8;;https://example.org/history2\x07race\x1b]8;;\x07",
    );
    assert!(matches!(key(&mut a,K::Enter),Action::Yank(url) if url=="https://example.org/history"));
    assert_eq!(a.mode, Mode::Normal);
    open(&mut a);
    key(&mut a, K::Char('j'));
    assert!(
        matches!(key(&mut a,K::Char('y')),Action::Yank(url) if url=="https://example.org/visible")
    );
    open(&mut a);
    let mut board = Board::bootstrap(&reply(), None).unwrap();
    for p in &mut board.panes {
        p.focused = !p.focused;
    }
    assert!(a.view("Local", board, false));
    assert_eq!(a.mode, Mode::Normal);
}

#[test]
fn only_explicit_file_arguments_can_name_unambiguous_server_files() {
    use mpx::rex::workspace::Link;
    let cwd = std::path::Path::new("/");
    for (url, path) in [
        ("file:///tmp/abc%20file", "/tmp/abc file"),
        ("file:///tmp/%252e%23x", "/tmp/%2e#x"),
        ("file:///C:/dir/%E6%9C%AC.pdf", "/C:/dir/本.pdf"),
    ] {
        assert_eq!(Link::argument(url, cwd).unwrap().file_source(), Some(path));
        assert!(Link::parse(url).is_err());
    }
    for url in [
        "file://other/tmp/a",
        "file:one",
        "file:///",
        "file:////server/file",
        "file:///tmp/name?",
        "file:///tmp/name#frag",
        "file:///a/..",
        "file:///a/%2e%2e/a",
        "file:///a/%2Fetc",
        "file:///a%5cb",
        "file:///a%00",
        "file:///a%1b",
        "file:///a%E2%80%AEb",
        "file:///a%",
        "file:///a%ff",
        "file:///a%XZ",
        "file:///tmp/./a",
        "file:///tmp/foo//a",
        "file:///tmp/foo/",
    ] {
        assert!(Link::argument(url, cwd).is_err(), "{url:?}");
    }
}
