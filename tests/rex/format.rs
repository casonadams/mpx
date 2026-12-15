use mpx::rex::format::{Capture, Format, modes};
use mpx::vt::{
    VtScreen,
    capture::{CaptureSpec, capture_text},
};

#[test]
fn text_preserves_printed_spaces_through_scrolling_and_resize_and_ignores_erased_columns() {
    let mut s = VtScreen::new(12, 2);
    s.feed(b"first   \r\n  next  \r\nend   \x1b[2D\x1b[K");
    let text = Capture::default();
    let trim = Capture { trim: true, ..text };
    assert_eq!(
        text.render(s.grid(), &s).unwrap(),
        "first   \n  next  \nend "
    );
    assert_eq!(trim.render(s.grid(), &s).unwrap(), "first\n  next\nend");
    s.grid_mut().resize(16, 3);
    assert_eq!(
        text.render(s.grid(), &s).unwrap(),
        "first   \n  next  \nend "
    );
    assert_eq!(
        capture_text(s.grid(), &CaptureSpec::default()),
        "first\n  next\nend\n"
    );
}

#[test]
fn html_escapes_terminal_content_and_retains_styles_wide_glyphs_and_combining_marks() {
    let mut s = VtScreen::new(48, 3);
    s.feed("\x1b]8;;javascript:alert(1)\x1b\\\x1b[1;4;38;2;4;8;64m<日&e\u{301}>\x1b[0m\x1b]8;;\x1b\\ tail  ".as_bytes());
    let html = Capture {
        format: Format::Html,
        trim: true,
        ..Default::default()
    }
    .render(s.grid(), &s)
    .unwrap();
    assert!(!html.contains("javascript:"));
    assert!(html.contains("&lt;日&amp;e\u{301}&gt;"));
    assert!(html.contains("font-weight: bold"));
    assert!(html.contains("color: rgb(4, 8, 64)"));
    assert!(html.contains("underline"));
    assert!(html.ends_with(" tail  </div>"));
    let vt = Capture {
        format: Format::Vt,
        extra_hyperlink: true,
        ..Default::default()
    }
    .render(s.grid(), &s)
    .unwrap();
    assert!(vt.contains("\x1b]8;;javascript:alert(1)\x1b\\"));
    assert!(vt.ends_with("tail  \r\n\r\n"));
}

#[test]
fn vt_metadata_can_restore_cursor_margins_attributes_keyboard_and_paste_modes() {
    let mut s = VtScreen::new(20, 6);
    s.feed(b"hello\r\nworld\x1b[3g\x1b[5G\x1bH\x1b[2;5r\x1b[?25l\x1b[?1h\x1b[?2004h\x1b[?1002h\x1b[=3u\x1b[1;3m\x1b[3;6H");
    let vt = Capture {
        format: Format::Vt,
        trim: true,
        extra_scrolling_region: true,
        extra_cursor: true,
        extra_tabstops: true,
        extra_modes: true,
        extra_kitty_keyboard: true,
        extra_keyboard: true,
        extra_style: true,
        ..Default::default()
    }
    .render(s.grid(), &s)
    .unwrap();
    let mut restored = VtScreen::new(20, 6);
    restored.feed(vt.as_bytes());
    assert_eq!(restored.snapshot(), s.snapshot());
    assert_eq!(restored.grid().cursor, s.grid().cursor);
    assert_eq!(restored.grid().tab_stops(), s.grid().tab_stops());
    assert_eq!(restored.grid().scroll_top, 1);
    assert_eq!(restored.grid().scroll_bottom, 4);
    assert_eq!(restored.grid().current_style, s.grid().current_style);
    assert_eq!(restored.modes(), s.modes());
    let report = modes(&restored);
    assert!(
        report["modes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["number"] == 1002 && m["set"] == true)
    );
}

#[test]
fn unwrap_joins_soft_lines_and_the_alternate_screen_has_no_primary_history() {
    let mut s = VtScreen::new(5, 2);
    s.feed(b"abc  defghij");
    let opts = Capture {
        unwrap: true,
        ..Default::default()
    };
    assert_eq!(opts.render(s.grid(), &s).unwrap(), "abc  defghij");
    s.feed(b"\x1b[?1049h\x1b[Halt");
    assert_eq!(opts.render(s.grid(), &s).unwrap(), "alt");
    assert_eq!(modes(&s)["screen"], "alternate");
}

#[test]
fn styled_tabs_and_printed_spaces_use_distinct_vt_encodings() {
    let mut s = VtScreen::new(24, 2);
    s.feed(b"\x1b[1;4;31mHello\t!\x1b[0m WORLD   ");
    let options = Capture {
        trim: true,
        format: Format::Vt,
        ..Default::default()
    };
    assert_eq!(
        options.render(s.grid(), &s).unwrap(),
        "\x1b[0m\x1b[1m\x1b[4m\x1b[38;5;1mHello\x1b[3C!\x1b[0m WORLD   "
    );
    let html = Capture {
        format: Format::Html,
        ..options
    }
    .render(s.grid(), &s)
    .unwrap();
    assert!(html.contains("color: var(--vt-palette-1);"));
    assert!(html.contains("Hello   !</div> WORLD   "));
}

#[test]
fn capture_escapes_web_links_and_keeps_unsafe_schemes_out_of_html() {
    let mut s = VtScreen::new(40, 2);
    s.feed(b"\x1b]8;;https://example.org/?x=\"1\"&y=<y>\x07a\x1b]8;;\x07:\x1b]8;;javascript:bad()\x07bad\x1b]8;;\x07");
    let html = Capture {
        format: Format::Html,
        ..Default::default()
    }
    .render(s.grid(), &s)
    .unwrap();
    assert!(
        html.contains(
            r#"<a href="https://example.org/?x=&quot;1&quot;&amp;y=&lt;y&gt;">a</a>:bad"#
        ),
        "{html}"
    );
    assert!(!html.contains("javascript:"));
}

#[test]
fn terminal_reports_ansi_and_dec_modes_independently_and_reset_clears_them() {
    let mut s = VtScreen::new(24, 4);
    let report = |s: &VtScreen, name: &str| {
        let v = modes(s);
        v["modes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["name"] == name)
            .unwrap()
            .clone()
    };
    s.feed(b"\x1b[12l\x1b[?12h\x1b[?1007l\x1b=\x1b[?2027l");
    let ansi = report(&s, "send_receive_mode");
    assert_eq!(ansi["ansi"], true);
    assert_eq!(ansi["default"], true);
    assert_eq!(ansi["set"], false);
    assert_eq!(report(&s, "cursor_blinking")["set"], true);
    assert_eq!(report(&s, "keypad_keys")["set"], true);
    assert_eq!(report(&s, "mouse_alternate_scroll")["set"], false);
    let opts = Capture {
        format: Format::Vt,
        extra_modes: true,
        trim: true,
        ..Default::default()
    };
    assert!(
        opts.render(s.grid(), &s)
            .unwrap()
            .contains("\x1b[12l\x1b[?12h")
    );
    s.feed(b"\x1bc");
    assert_eq!(report(&s, "send_receive_mode")["set"], true);
    assert_eq!(report(&s, "keypad_keys")["set"], false);
    assert_eq!(opts.render(s.grid(), &s).unwrap(), "");
}
