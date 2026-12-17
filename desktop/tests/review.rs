use mpx::vt::VtScreen;
use mpx_gui::review::{Match, Transcript};

#[test]
fn wide_cells_marks_and_wrapped_matches_use_the_original_cell_positions() {
    let mut screen = VtScreen::new(8, 3);
    screen.feed("猫e\u{301} xyz123 \r\nRust 🐈".as_bytes());
    let g = screen.grid();
    let text = Transcript::new(g);
    let locate = |q: &str| text.locate(g, &text.search(q)[0]).unwrap();
    assert_eq!(
        locate("猫e\u{301}"),
        Match {
            start: (0, 0),
            end: (2, 0)
        }
    );
    assert_eq!(
        locate("YZ12"),
        Match {
            start: (5, 0),
            end: (0, 1)
        }
    );
    assert_eq!(
        locate("rust"),
        Match {
            start: (0, 2),
            end: (3, 2)
        }
    );
    assert_eq!(text.line(1), Some("猫e\u{301} xyz123"));
    assert!(text.line(3).is_none());
    for query in ["", "123Rust", "123\nRust", ".*", "^", "foo"] {
        assert!(text.search(query).is_empty());
    }
    assert!(text.locate(g, &(3..3)).is_none());
    assert!(text.locate(g, &(2..5000)).is_none());
}

#[test]
fn finding_text_is_not_capped_at_the_old_hundred_line_picker() {
    let mut screen = VtScreen::new(20, 5);
    screen.feed("case cASE\r\n".repeat(160).as_bytes());
    let g = screen.grid();
    let text = Transcript::new(g);
    let hits = text.search("case");
    assert_eq!(hits.len(), 320);
    assert_eq!(text.locate(g, &hits[319]).unwrap().start, (5, 159));
    assert_eq!(text.locate(g, &hits[0]).unwrap().start, (0, 0));
}

#[test]
fn directional_matches_start_beyond_the_current_cell_and_wrap_in_both_directions() {
    let mut screen = VtScreen::new(15, 3);
    screen.feed("猫ab ab\r\nAB".as_bytes());
    let g = screen.grid();
    let text = Transcript::new(g);
    let hits = text.search("ab");
    assert_eq!(text.next(g, &hits, (2, 0), false), Some(1));
    assert_eq!(text.next(g, &hits, (2, 0), true), Some(2));
    assert_eq!(text.next(g, &hits, (0, 1), false), Some(0));
    assert_eq!(text.next(g, &hits, (0, 1), true), Some(1));
    assert_eq!(text.next(g, &[], (0, 1), true), None);
}

#[test]
fn quick_look_limits_candidates_to_visible_destinations_on_the_right_device() {
    use mpx_gui::review::preview::targets;
    let mut screen = VtScreen::new(36, 12);
    screen.feed(
        concat!(
            "https://outside.example\r\n",
            "https://docs.example/path/to/a/very/long/address\r\n",
            "src: '/tmp/two words.txt'\r\n",
            "/tmp/one.png /tmp/one.png\r\n",
            "\x1b[8mhttps://hidden.example\x1b[0m\r\n",
            "\x1b]8;;https://actual.example\x1b\\https://caption.example\x1b]8;;\x1b\\\r\n",
            "https://u:p@host.test /tmp/../x\r\n",
            "/tmp/a\u{202e}t.txt file:///etc/foo\r\n",
            "https://outside.example"
        )
        .as_bytes(),
    );
    let remote = [
        "https://docs.example/path/to/a/very/long/address",
        "https://actual.example",
    ];
    assert_eq!(targets(screen.grid(), 1, 8, 36, false), remote);
    assert_eq!(
        targets(screen.grid(), 1, 8, 36, true),
        [remote[0], "/tmp/two words.txt", "/tmp/one.png", remote[1]]
    );
    assert_eq!(targets(screen.grid(), 4, 1, 12, true), ["/tmp/one.png"]);
}

#[test]
#[cfg(unix)]
fn quick_look_keeps_the_exact_url_until_the_preview_ends_and_checks_local_files() {
    use mpx_gui::review::preview::prepare;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let url = "https://docs.example/page?a=1&b=2";
    let item = prepare(url, false, root).unwrap();
    let path = item.path().to_owned();
    let actual: std::collections::BTreeMap<String, String> = plist::from_file(&path).unwrap();
    assert_eq!(actual["URL"], url);
    drop(item);
    assert!(!path.exists());
    let doc = root.join("a space; two.txt");
    let name = doc.to_str().unwrap();
    assert!(prepare(name, true, root).is_err());
    std::fs::write(&doc, "preview").unwrap();
    assert_eq!(prepare(name, true, root).unwrap().path(), doc);
    assert!(prepare(name, false, root).is_err());
    assert!(prepare(root.to_str().unwrap(), true, root).is_err());
    let alias = root.join("alias");
    std::os::unix::fs::symlink(doc, &alias).unwrap();
    assert!(prepare(alias.to_str().unwrap(), true, root).is_err());
    for invalid in [
        "-p",
        "../test",
        "file:///x",
        "mailto:me@host.test",
        "javascript:alert(0)",
    ] {
        assert!(prepare(invalid, true, root).is_err());
    }
}
