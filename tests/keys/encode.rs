use mpx::config::{Config, ExtendedKeys};
use mpx::keys::{KeyCode, KeyEvent, KeyModifiers};
use mpx::keys::{
    KeyPolicy, KeySpec, TermModes, encode_key, encode_key_names, focus_event, wrap_paste,
};

const NONE: KeyModifiers = KeyModifiers::NONE;
const CTRL: KeyModifiers = KeyModifiers::CONTROL;
const ALT: KeyModifiers = KeyModifiers::ALT;
const SHIFT: KeyModifiers = KeyModifiers::SHIFT;

fn plain() -> TermModes {
    TermModes::default()
}

fn app_cursor() -> TermModes {
    TermModes {
        app_cursor: true,
        ..TermModes::default()
    }
}

fn enc(code: KeyCode, mods: KeyModifiers, modes: &TermModes) -> Vec<u8> {
    enc_with(code, mods, modes, KeyPolicy::of(&Config::default()))
}

fn enc_with(code: KeyCode, mods: KeyModifiers, modes: &TermModes, policy: KeyPolicy) -> Vec<u8> {
    encode_key(&KeyEvent::new(code, mods), modes, policy)
}

fn names(args: &[&str], modes: &TermModes) -> Vec<u8> {
    let owned: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
    encode_key_names(&owned, modes, KeyPolicy::of(&Config::default()))
}

#[test]
fn encode_key_table() {
    let cases: &[(KeyCode, KeyModifiers, &str)] = &[
        (KeyCode::Char('a'), NONE, "a"),
        (KeyCode::Char('é'), NONE, "é"),
        (KeyCode::Char('b'), CTRL, "\x02"),
        (KeyCode::Char('a'), CTRL, "\x01"),
        (KeyCode::Char('z'), CTRL, "\x1a"),
        (KeyCode::Char('B'), CTRL, "\x02"),
        (KeyCode::Char(' '), CTRL, "\x00"),
        (KeyCode::Char('@'), CTRL, "\x00"),
        (KeyCode::Char('['), CTRL, "\x1b"),
        (KeyCode::Char('\\'), CTRL, "\x1c"),
        (KeyCode::Char(']'), CTRL, "\x1d"),
        (KeyCode::Char('^'), CTRL, "\x1e"),
        (KeyCode::Char('_'), CTRL, "\x1f"),
        (KeyCode::Char('x'), ALT, "\x1bx"),
        (KeyCode::Char('b'), ALT | CTRL, "\x1b\x02"),
        (KeyCode::Enter, NONE, "\r"),
        (KeyCode::Enter, SHIFT, "\x1b\r"),
        (KeyCode::Enter, ALT, "\x1b\r"),
        (KeyCode::Tab, NONE, "\t"),
        (KeyCode::Tab, ALT, "\x1b\t"),
        (KeyCode::BackTab, SHIFT, "\x1b[Z"),
        (KeyCode::BackTab, NONE, "\x1b[Z"),
        (KeyCode::Backspace, NONE, "\x7f"),
        (KeyCode::Backspace, CTRL, "\x08"),
        (KeyCode::Backspace, ALT, "\x1b\x7f"),
        (KeyCode::Esc, NONE, "\x1b"),
        (KeyCode::Up, NONE, "\x1b[A"),
        (KeyCode::Down, NONE, "\x1b[B"),
        (KeyCode::Right, NONE, "\x1b[C"),
        (KeyCode::Left, NONE, "\x1b[D"),
        (KeyCode::Home, NONE, "\x1b[H"),
        (KeyCode::End, NONE, "\x1b[F"),
        (KeyCode::Left, CTRL, "\x1b[1;5D"),
        (KeyCode::Right, SHIFT, "\x1b[1;2C"),
        (KeyCode::Up, ALT, "\x1b[1;3A"),
        (KeyCode::Up, SHIFT | ALT | CTRL, "\x1b[1;8A"),
        (KeyCode::Insert, NONE, "\x1b[2~"),
        (KeyCode::Delete, NONE, "\x1b[3~"),
        (KeyCode::PageUp, NONE, "\x1b[5~"),
        (KeyCode::PageDown, NONE, "\x1b[6~"),
        (KeyCode::Delete, CTRL, "\x1b[3;5~"),
        (KeyCode::PageUp, SHIFT, "\x1b[5;2~"),
        (KeyCode::F(1), NONE, "\x1bOP"),
        (KeyCode::F(4), NONE, "\x1bOS"),
        (KeyCode::F(1), CTRL, "\x1b[1;5P"),
        (KeyCode::F(5), NONE, "\x1b[15~"),
        (KeyCode::F(6), NONE, "\x1b[17~"),
        (KeyCode::F(12), NONE, "\x1b[24~"),
        (KeyCode::F(5), SHIFT, "\x1b[15;2~"),
        (KeyCode::F(13), NONE, ""),
    ];
    for (code, mods, expected) in cases {
        assert_eq!(
            enc(*code, *mods, &plain()),
            expected.as_bytes(),
            "{code:?} {mods:?}"
        );
    }
}

#[test]
fn decckm_switches_unmodified_cursor_keys_and_leaves_the_rest_alone() {
    let cases: &[(KeyCode, KeyModifiers, &str)] = &[
        (KeyCode::Up, NONE, "\x1bOA"),
        (KeyCode::Down, NONE, "\x1bOB"),
        (KeyCode::Right, NONE, "\x1bOC"),
        (KeyCode::Left, NONE, "\x1bOD"),
        (KeyCode::Home, NONE, "\x1bOH"),
        (KeyCode::End, NONE, "\x1bOF"),
        (KeyCode::Left, CTRL, "\x1b[1;5D"),
        (KeyCode::F(1), NONE, "\x1bOP"),
        (KeyCode::PageUp, NONE, "\x1b[5~"),
    ];
    for (code, mods, expected) in cases {
        assert_eq!(
            enc(*code, *mods, &app_cursor()),
            expected.as_bytes(),
            "{code:?}"
        );
    }
}

#[test]
fn key_names_encode_when_they_parse_and_literal_text_otherwise() {
    assert_eq!(names(&["C-c"], &plain()), b"\x03");
    assert_eq!(names(&["S-Tab"], &plain()), b"\x1b[Z");
    assert_eq!(names(&["M-x"], &plain()), b"\x1bx");
    assert_eq!(names(&["Enter"], &plain()), b"\r");
    assert_eq!(names(&["Escape"], &plain()), b"\x1b");
    assert_eq!(names(&["Space"], &plain()), b" ");
    assert_eq!(names(&["^c"], &plain()), b"\x03");
    assert_eq!(names(&["hello"], &plain()), b"hello");
    assert_eq!(names(&["C-"], &plain()), b"C-");
    assert_eq!(names(&["x"], &plain()), b"x");
    assert_eq!(names(&["H"], &plain()), b"H");
    assert_eq!(names(&["é"], &plain()), "é".as_bytes());
    assert!(names(&[], &plain()).is_empty());
}

#[test]
fn key_names_concatenate_in_order() {
    assert_eq!(names(&["l", "s", "Enter"], &plain()), b"ls\r");
    assert_eq!(names(&["C-u", "ls", "Enter"], &plain()), b"\x15ls\r");
}

#[test]
fn key_names_honour_decckm_for_arrows() {
    assert_eq!(names(&["Up"], &app_cursor()), b"\x1bOA");
    assert_eq!(names(&["Up"], &plain()), b"\x1b[A");
}

#[test]
fn key_spec_encode_matches_encode_key() {
    let up = KeySpec::parse("S-Up").unwrap();
    assert_eq!(
        up.encode(&plain(), default_policy()),
        enc(KeyCode::Up, SHIFT, &plain())
    );
    let ctrl_c = KeySpec::parse("C-c").unwrap();
    assert_eq!(ctrl_c.encode(&plain(), default_policy()), b"\x03");
}

#[test]
fn wrap_paste_plain_normalizes_newlines_without_markers() {
    let modes = plain();
    assert_eq!(wrap_paste("a\nb", &modes), b"a\rb");
    assert_eq!(wrap_paste("a\r\nb", &modes), b"a\rb");
    assert_eq!(wrap_paste("a\r\n\r\nb", &modes), b"a\r\rb");
    assert_eq!(wrap_paste("x\x1b[201~y", &modes), b"x\x1b[201~y");
}

#[test]
fn wrap_paste_bracketed_adds_markers() {
    let modes = TermModes {
        bracketed_paste: true,
        ..TermModes::default()
    };
    assert_eq!(wrap_paste("hi", &modes), b"\x1b[200~hi\x1b[201~");
    assert_eq!(wrap_paste("a\nb", &modes), b"\x1b[200~a\rb\x1b[201~");
    assert_eq!(wrap_paste("", &modes), b"\x1b[200~\x1b[201~");
}

#[test]
fn wrap_paste_bracketed_strips_embedded_end_markers() {
    let modes = TermModes {
        bracketed_paste: true,
        ..TermModes::default()
    };
    assert_eq!(wrap_paste("x\x1b[201~y", &modes), b"\x1b[200~xy\x1b[201~");
    assert_eq!(
        wrap_paste("\x1b[20\x1b[201~1~", &modes),
        b"\x1b[200~\x1b[201~"
    );
}

#[test]
fn focus_event_reports_focus_changes() {
    assert_eq!(focus_event(true), b"\x1b[I");
    assert_eq!(focus_event(false), b"\x1b[O");
}

#[test]
fn sgr_mouse_encoding_formats_clicks_and_wheel() {
    use mpx::keys::{MouseButton, MouseEventKind};
    use mpx::keys::{MouseTracking, encode_mouse_event};

    let modes = TermModes {
        mouse_tracking: MouseTracking::ButtonEvent,
        mouse_format: mpx::keys::MouseFormat::Sgr,
        ..Default::default()
    };

    let down =
        encode_mouse_event(&modes, MouseEventKind::Down(MouseButton::Left), 15, 5, NONE).unwrap();
    assert_eq!(down, b"\x1b[<0;15;5M");

    let up =
        encode_mouse_event(&modes, MouseEventKind::Up(MouseButton::Left), 15, 5, NONE).unwrap();
    assert_eq!(up, b"\x1b[<0;15;5m");

    let scroll = encode_mouse_event(&modes, MouseEventKind::ScrollUp, 10, 20, NONE).unwrap();
    assert_eq!(scroll, b"\x1b[<64;10;20M");

    let disabled = TermModes::default();
    assert_eq!(
        encode_mouse_event(
            &disabled,
            MouseEventKind::Down(MouseButton::Left),
            15,
            5,
            NONE
        ),
        None
    );
}

#[test]
fn x10_mouse_reports_presses_releases_and_wheel_but_not_drags_or_moves() {
    use mpx::keys::{MouseButton, MouseEventKind};
    use mpx::keys::{MouseTracking, encode_mouse_event};

    let modes = TermModes {
        mouse_tracking: MouseTracking::X10,
        ..Default::default()
    };
    let at = |kind| encode_mouse_event(&modes, kind, 15, 5, NONE);

    assert_eq!(
        at(MouseEventKind::Down(MouseButton::Left)),
        Some(vec![0x1b, b'[', b'M', 32, 47, 37])
    );
    assert_eq!(
        at(MouseEventKind::Up(MouseButton::Left)),
        Some(vec![0x1b, b'[', b'M', 35, 47, 37])
    );
    assert_eq!(
        at(MouseEventKind::ScrollUp),
        Some(vec![0x1b, b'[', b'M', 96, 47, 37])
    );
    assert_eq!(
        at(MouseEventKind::ScrollDown),
        Some(vec![0x1b, b'[', b'M', 97, 47, 37])
    );
    assert_eq!(at(MouseEventKind::Drag(MouseButton::Left)), None);
    assert_eq!(at(MouseEventKind::Moved), None);
}

#[test]
fn x10_mouse_clamps_coordinates_to_the_encodable_range() {
    use mpx::keys::{MouseButton, MouseEventKind};
    use mpx::keys::{MouseTracking, encode_mouse_event};

    let modes = TermModes {
        mouse_tracking: MouseTracking::X10,
        ..Default::default()
    };
    let down = MouseEventKind::Down(MouseButton::Right);
    assert_eq!(
        encode_mouse_event(&modes, down, 300, 0, NONE),
        Some(vec![0x1b, b'[', b'M', 34, 255, 33])
    );
}

fn default_policy() -> KeyPolicy {
    KeyPolicy::of(&Config::default())
}

fn modified(extended: ExtendedKeys, xterm_keys: bool) -> KeyPolicy {
    KeyPolicy {
        extended,
        xterm_keys,
    }
}

/// Asserts each `(code, mods, modes, policy, expected)` encodes to its bytes.
fn assert_encodes(cases: &[(KeyCode, KeyModifiers, TermModes, KeyPolicy, &[u8])]) {
    for (code, mods, modes, policy, want) in cases {
        assert_eq!(
            enc_with(*code, *mods, modes, *policy),
            *want,
            "{code:?} {mods:?}"
        );
    }
}

fn modify_modes(level: u8) -> TermModes {
    TermModes {
        modify_other_keys: level,
        ..TermModes::default()
    }
}

fn kitty_modes(flags: u8) -> TermModes {
    TermModes {
        kitty_keys: flags,
        ..TermModes::default()
    }
}

#[test]
fn modify_other_keys_sends_ctrl_and_modified_keys_as_csi_27_and_leaves_plain_keys_alone() {
    let on = modified(ExtendedKeys::On, true);
    assert_encodes(&[
        (
            KeyCode::Char('a'),
            CTRL,
            modify_modes(2),
            on,
            b"\x1b[27;5;97~",
        ),
        (
            KeyCode::Char('A'),
            CTRL | SHIFT,
            modify_modes(2),
            on,
            b"\x1b[27;6;65~",
        ),
        (KeyCode::Enter, SHIFT, modify_modes(2), on, b"\x1b[27;2;13~"),
        (KeyCode::Esc, ALT, modify_modes(2), on, b"\x1b[27;3;27~"),
        (
            KeyCode::Char('i'),
            CTRL,
            modify_modes(2),
            on,
            b"\x1b[27;5;105~",
        ),
        (KeyCode::Tab, NONE, modify_modes(2), on, b"\t"),
        (KeyCode::Char('x'), NONE, modify_modes(2), on, b"x"),
        (KeyCode::Char('A'), SHIFT, modify_modes(2), on, b"A"),
        (KeyCode::Char('x'), ALT, modify_modes(2), on, b"\x1bx"),
        (KeyCode::Enter, NONE, modify_modes(2), on, b"\r"),
    ]);
}

#[test]
fn kitty_disambiguation_and_extended_keys_policy_pick_the_encoding() {
    let on = modified(ExtendedKeys::On, true);
    assert_encodes(&[
        (KeyCode::Esc, NONE, kitty_modes(1), on, b"\x1b[27u"),
        (KeyCode::Enter, SHIFT, kitty_modes(1), on, b"\x1b[13;2u"),
        (KeyCode::Char('i'), CTRL, kitty_modes(1), on, b"\x1b[105;5u"),
        (
            KeyCode::Char('A'),
            CTRL | SHIFT,
            kitty_modes(1),
            on,
            b"\x1b[97;6u",
        ),
        (KeyCode::Tab, NONE, kitty_modes(1), on, b"\t"),
        (KeyCode::Enter, NONE, kitty_modes(1), on, b"\r"),
        (KeyCode::Char('A'), SHIFT, kitty_modes(1), on, b"A"),
        // extended-keys decides whether a pane's modifyOtherKeys request counts
        (KeyCode::Char('a'), CTRL, TermModes::default(), on, b"\x01"),
        (
            KeyCode::Char('a'),
            CTRL,
            modify_modes(2),
            modified(ExtendedKeys::Off, true),
            b"\x01",
        ),
        (
            KeyCode::Char('a'),
            CTRL,
            modify_modes(2),
            on,
            b"\x1b[27;5;97~",
        ),
        (
            KeyCode::Char('a'),
            CTRL,
            TermModes::default(),
            modified(ExtendedKeys::Always, true),
            b"\x1b[27;5;97~",
        ),
    ]);
}

#[test]
fn xterm_keys_off_sends_function_and_cursor_keys_without_modifiers() {
    let modes = TermModes::default();
    assert_eq!(
        enc_with(
            KeyCode::Up,
            CTRL,
            &modes,
            modified(ExtendedKeys::Off, false)
        ),
        b"\x1b[A"
    );
    assert_eq!(
        enc_with(
            KeyCode::F(5),
            SHIFT,
            &modes,
            modified(ExtendedKeys::Off, false)
        ),
        b"\x1b[15~"
    );
    assert_eq!(
        enc_with(KeyCode::Up, CTRL, &modes, modified(ExtendedKeys::Off, true)),
        b"\x1b[1;5A"
    );
}

#[test]
fn widget_distinguishes_pastes_composition_and_extended_keystrokes() {
    use mpx::keys::terminal_data;
    let mut m = TermModes::default();
    assert_eq!(terminal_data("\x03", &m), "\x03");
    assert_eq!(terminal_data("\x1b[200~a\x03b\nλ\x1b[201~", &m), "a b\rλ");
    m.modify_other_keys = 2;
    assert_eq!(terminal_data("\x03", &m), "\x1b[27;5;99~");
    m.kitty_keys = 31;
    m.bracketed_paste = true;
    for (input, expected) in [
        (
            "\x1b[200~x\x1b[201~\x03y\n\x1b[201~",
            "\x1b[200~x [201~ y\n\x1b[201~",
        ),
        ("a", "\x1b[97;;97u"),
        ("B", "\x1b[98:66;2;66u"),
        ("\x03", "\x1b[99;5u"),
        ("\x1b", "\x1b[27u"),
        ("\x7f", "\x1b[127u"),
        ("\r", "\x1b[13u"),
        ("\t", "\x1b[9u"),
        ("\x1b[Z", "\x1b[9;2u"),
        ("\x1b\x7f", "\x1b[127;3u"),
        ("\x1bx", "\x1b[120;3u"),
        ("\x1b[D", "\x1b[D"),
        ("\x1b[1;5D", "\x1b[1;5D"),
        ("\x1bOP", "\x1bOP"),
        ("e\u{301}日本語", "e\u{301}日本語"),
    ] {
        assert_eq!(terminal_data(input, &m), expected, "{input:?}");
    }
}
