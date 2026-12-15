use mpx::keys::{MouseTracking, TermModes};
use mpx::rex::input::{key, key_event, mouse};
use serde_json::json;

#[test]
fn physical_keys_and_composed_text_preserve_the_terminal_input_model() {
    let modes = TermModes::default();
    for (wire, expected) in [
        ("enter", "\r"),
        ("ctrl+c", "\x03"),
        ("alt+left", "\x1b[1;3D"),
        ("pageup", "\x1b[5~"),
        ("f5", "\x1b[15~"),
        ("8", "8"),
        ("shift+a", "A"),
        ("shift+1", "!"),
        ("shift+'", "\""),
        ("shift+/", "?"),
        ("space", " "),
    ] {
        let event = key_event(wire, "press").unwrap();
        assert_eq!(
            key(&event).unwrap().encode(&modes),
            expected.as_bytes(),
            "{wire}"
        );
    }
    let input = json!({"action":"press","key":"key_e","text":"é"});
    assert_eq!(key(&input).unwrap().encode(&modes), "é".as_bytes());
    for input in [
        json!({"action":"press","key":"shift_right"}),
        json!({"action":"release","key":"key_a"}),
    ] {
        assert!(key(&input).unwrap().encode(&modes).is_empty());
    }
    assert!(key(&json!({"action":"bad"})).is_err());
    assert!(key_event("bad+modifier", "press").is_err());
    assert!(key_event("not-a-key", "press").is_err());
}

#[test]
fn mouse_input_converts_zero_based_coordinates_and_respects_the_programs_tracking_mode() {
    let mut modes = TermModes::default();
    let point = json!({"action":"press","button":"left","x":4,"y":8});
    assert_eq!(mouse(&point, false, &modes).unwrap(), None);
    modes.mouse_format = mpx::keys::MouseFormat::Sgr;
    modes.mouse_tracking = MouseTracking::X10;
    assert_eq!(
        mouse(&point, false, &modes).unwrap().unwrap(),
        b"\x1b[<0;5;9M"
    );
    assert_eq!(
        mouse(&json!({"x":3,"y":3,"delta_y":1}), true, &modes)
            .unwrap()
            .unwrap(),
        b"\x1b[<65;4;4M"
    );
    modes.mouse_format = mpx::keys::MouseFormat::X10;
    assert_eq!(
        mouse(
            &json!({"x":123,"y":119,"action":"press","button":"left"}),
            false,
            &modes
        )
        .unwrap()
        .unwrap(),
        b"\x1b[M \x9c\x98"
    );
    for invalid in [
        json!({"button":5}),
        json!({"action":"other"}),
        json!({"action":"move","x":65535,"y":0}),
    ] {
        assert!(mouse(&invalid, false, &modes).is_err())
    }
}

#[test]
fn mouse_selection_preserves_wide_glyphs_marks_wraps_and_explicit_links() {
    use mpx::rex::input::Selection;
    use mpx::vt::VtScreen;
    let mut s = VtScreen::new(8, 4);
    s.feed("ab界e\u{301} xyz\r\n\x1b]8;;https://example.org\x07link\x1b]8;;\x07".as_bytes());
    let select = |start, end, clicks| Selection { start, end, clicks }.resolve(s.grid());
    let text = "界e\u{301} xyz\nlin";
    for (a, b) in [((3, 0), (2, 2)), ((2, 2), (3, 0))] {
        assert_eq!(
            select(a, b, 0),
            Some(json!({"text":text,"bytes":text.len()}))
        );
    }
    assert_eq!(
        select((3, 2), (3, 2), 1),
        Some(json!({"url":"https://example.org"}))
    );
    assert!(select((4, 2), (4, 2), 1).is_none());
    assert!(select((8, 0), (0, 0), 0).is_none());
    assert!(select((0, 0), (0, 4), 0).is_none());
    assert!(select((1, 3), (4, 3), 0).is_none());
}

#[test]
fn repeated_clicks_select_word_then_line_only_inside_the_same_block() {
    use mpx::rex::input::Gesture;
    use mpx::vt::VtScreen;
    use std::time::{Duration, Instant};
    let mut s = VtScreen::new(18, 1);
    s.feed(b"two rust_words!");
    let mut g = Gesture::default();
    let start = Instant::now();
    let mut click = |press: &str, release: &str, t: u64| {
        let at = start + Duration::from_millis(t);
        assert!(
            g.update(press, &json!({"action":"press","x":6,"y":0}), at)
                .is_none()
        );
        g.update(release, &json!({"action":"release","x":6,"y":0}), at)
            .and_then(|v| v.resolve(s.grid()))
    };
    assert!(click("a", "b", 0).is_none());
    assert!(click("a", "a", 10).is_none());
    assert_eq!(click("a", "a", 35).unwrap()["text"], "rust_words");
    assert_eq!(click("a", "a", 90).unwrap()["text"], "two rust_words!");
    assert!(click("a", "a", 1020).is_none());
    assert!(click("b", "b", 1040).is_none());
}

#[test]
fn mouse_edges_scroll_axes_and_shift_selection_are_independent_per_client() {
    use mpx::keys::MouseFormat;
    use mpx::rex::input::{Gesture, PointerRoute, mouse_in};
    let mut modes = TermModes {
        mouse_tracking: MouseTracking::AnyEvent,
        mouse_format: MouseFormat::SgrPixels,
        ..Default::default()
    };
    let event = |p, wheel| mouse_in(&p, wheel, &modes, (80, 24), (8, 16)).unwrap();
    let press = json!({"action":"press","button":"left","x":3,"y":4});
    assert_eq!(event(press.clone(), false).unwrap(), b"\x1b[<0;28;72M");
    assert_eq!(
        event(
            json!({"action":"release","button":"left","x":91,"y":29}),
            false
        )
        .unwrap(),
        b"\x1b[<0;732;472m"
    );
    assert_eq!(
        event(
            json!({"action":"press","button":"left","x":-1,"y":2}),
            false
        ),
        None
    );
    assert_eq!(
        event(json!({"x":0,"y":0,"delta_x":2,"delta_y":-1}), true).unwrap(),
        b"\x1b[<67;4;8M"
    );
    assert_eq!(
        event(json!({"x":0,"y":0,"delta_x":-1}), true).unwrap(),
        b"\x1b[<66;4;8M"
    );
    assert_eq!(
        event(json!({"x":0,"y":0,"delta_y":-0.25}), true).unwrap(),
        b"\x1b[<64;4;8M"
    );
    assert_eq!(event(json!({"x":0,"y":0,"delta_y":0}), true), None);
    let shift = json!({"action":"press","button":"left","x":3,"y":4,"mods":"shift"});
    let motion = json!({"action":"motion","button":"left","x":3,"y":4});
    let outside = json!({"x":-1,"y":2,"button":"left","action":"release"});
    assert_eq!(
        mouse_in(&outside, false, &modes, (300, 82), (11, 19))
            .unwrap()
            .unwrap(),
        b"\x1b[<0;-6;48m"
    );
    let mut cells = modes;
    cells.mouse_format = MouseFormat::Sgr;
    assert_eq!(
        mouse_in(&outside, false, &cells, (300, 82), (11, 19))
            .unwrap()
            .unwrap(),
        b"\x1b[<0;1;3m"
    );
    let mut first = Gesture::default();
    let mut second = Gesture::default();
    assert_eq!(
        first.route("pane", &shift, &modes).unwrap(),
        PointerRoute::Select
    );
    assert_eq!(
        first.route("pane", &press, &modes).unwrap(),
        PointerRoute::Select
    );
    assert_eq!(
        second.route("pane", &press, &modes).unwrap(),
        PointerRoute::Send
    );
    assert_eq!(
        second.route("pane", &motion, &modes).unwrap(),
        PointerRoute::Skip
    );
    assert_eq!(
        first.route("other", &press, &modes).unwrap(),
        PointerRoute::Send
    );
    modes.mouse_tracking = MouseTracking::None;
    assert_eq!(
        first.route("other", &press, &modes).unwrap(),
        PointerRoute::Select
    );
}

#[test]
fn cli_chords_normalize_shortcuts_without_turning_physical_names_into_text() {
    use mpx::rex::input::Chord;
    for name in [
        " Command + Ctrl + c + Shift + Opt ",
        "windows+control+shift+option+c",
        "shift+shift+CTRL+ALT+META+C",
        "ctrl+alt+shift+win+c",
    ] {
        let stroke = Chord::parse(name).unwrap();
        for phase in ["press", "repeat", "release"] {
            let event = stroke.report(phase).unwrap();
            assert_eq!(
                event,
                json!({"key":"key_c", "action":phase, "mods":"shift+ctrl+alt+super",
                "consumed_mods":"", "text":"", "unshifted_codepoint":99, "composing":false})
            );
        }
    }
    let pressed = |s: &str| Chord::parse(s).unwrap().report("press").unwrap();
    assert_eq!(pressed("ctrl++"), pressed("plus+ctrl"));
    assert_eq!(pressed("+")["text"], "+");
    assert_eq!(pressed("shift++")["consumed_mods"], "shift");
    assert_eq!(pressed("F001")["key"], "f1");
    assert_eq!(pressed("Page_Down")["key"], "page_down");
    assert_eq!(pressed("PageUp")["key"], "page_up");
    assert_eq!(pressed("esc")["key"], "escape");
    let shift = Chord::parse("shift+a").unwrap();
    assert_eq!(shift.report("repeat").unwrap()["text"], "A");
    assert_eq!(shift.report("release").unwrap()["text"], "");
    assert!(shift.report("unknown").is_err());
    for invalid in [
        "",
        "bspace",
        "return",
        "key_c",
        "numpad_1",
        "arrow_left",
        "ctrl+?",
        "ctrl+",
        "shift",
        "a+b",
        "option++x",
        "f26",
    ] {
        assert!(Chord::parse(invalid).is_err(), "{invalid:?}");
    }
    let physical = key_event("ctrl+key_c", "press").unwrap();
    assert_eq!(physical["key"], "key_c");
    assert_eq!(physical["unshifted_codepoint"], 0);
    assert_eq!(physical["text"], "");
    assert_eq!(key_event("return", "press").unwrap(), pressed("enter"));
    assert_eq!(key_event("bspace", "press").unwrap(), pressed("backspace"));
}
