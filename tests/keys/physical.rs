use mpx::keys::{PhysicalKey, TermModes, physical_names};
use serde_json::{Value, json};

fn send(value: Value, modes: TermModes) -> String {
    let report: PhysicalKey = serde_json::from_value(value).unwrap();
    assert!(report.valid());
    String::from_utf8(report.encode(&modes)).unwrap()
}

fn kitty(value: Value, flags: u8) -> String {
    send(
        value,
        TermModes {
            kitty_keys: flags,
            ..TermModes::default()
        },
    )
}

#[test]
fn legacy_keyboard_uses_physical_controls_and_committed_text() {
    for (event, expected) in [
        (json!({"key":"key_e","text":"é","composing":true}), ""),
        (
            json!({"key":"key_e","text":"é","mods":"alt","consumed_mods":"alt","unshifted_codepoint":101}),
            "é",
        ),
        (
            json!({"key":"key_e","text":"é","mods":"alt","unshifted_codepoint":101}),
            "\x1be",
        ),
        (
            json!({"key":"key_q","mods":"ctrl","unshifted_codepoint":97}),
            "\x11",
        ),
        (json!({"key":"digit_2","mods":"ctrl"}), "\x00"),
        (
            json!({"key":"key_i","mods":"ctrl","text":"i"}),
            "\x1b[105;5u",
        ),
        (
            json!({"key":"key_m","mods":"ctrl","text":"m"}),
            "\x1b[109;5u",
        ),
        (
            json!({"key":"key_a","mods":"ctrl","text":"B","unshifted_codepoint":98}),
            "\x02",
        ),
        (json!({"key":"key_a","mods":"alt"}), ""),
        (
            json!({"key":"key_e","mods":"ctrl+shift","text":"é","unshifted_codepoint":101}),
            "\x1b[233;5u",
        ),
        (json!({"key":"tab","mods":"shift"}), "\x1b[Z"),
        (
            json!({"key":"key_c","mods":"ctrl+shift","text":"C","unshifted_codepoint":99}),
            "\x1b[99;6u",
        ),
        (json!({"key":"key_c","mods":"ctrl+alt"}), "\x1b\x03"),
        (json!({"key":"key_z","mods":"super","text":"z"}), ""),
        (json!({"key":"enter","mods":"shift"}), "\x1b[27;2;13~"),
        (json!({"key":"numpad_7"}), "7"),
        (json!({"key":"numpad_enter"}), "\r"),
        (json!({"key":"f25"}), "\x1b[46~"),
        (json!({"key":"unidentified","text":"東京"}), "東京"),
    ] {
        assert_eq!(
            send(event.clone(), TermModes::default()),
            expected,
            "{event}"
        );
    }
}

#[test]
fn application_cursor_and_modify_other_keys_are_local_to_the_program() {
    let modes = TermModes {
        app_cursor: true,
        modify_other_keys: 2,
        ..Default::default()
    };
    assert_eq!(send(json!({"key":"numpad_down"}), modes), "\x1bOB");
    assert_eq!(
        send(json!({"key":"arrow_down","mods":"ctrl"}), modes),
        "\x1b[1;5B"
    );
    assert_eq!(
        send(json!({"key":"key_a","text":"a","mods":"ctrl"}), modes),
        "\x1b[27;5;97~"
    );
    assert_eq!(send(json!({"key":"f3","mods":"ctrl"}), modes), "\x1b[13;5~");
}

#[test]
fn extended_keys_preserve_layout_repeat_release_and_associated_text() {
    for (event, expected) in [
        (
            json!({"key":"key_q","unshifted_codepoint":97}),
            "\x1b[97::113u",
        ),
        (
            json!({"key":"key_q","text":"A","unshifted_codepoint":97,"mods":"shift"}),
            "\x1b[97:65:113;2;65u",
        ),
        (
            json!({"key":"key_e","text":"é","mods":"alt","consumed_mods":"alt","unshifted_codepoint":101}),
            "\x1b[101;;233u",
        ),
        (
            json!({"key":"key_a","text":"abc","unshifted_codepoint":97}),
            "\x1b[97;;97:98:99u",
        ),
        (
            json!({"key":"key_c","text":"C","mods":"ctrl+shift","unshifted_codepoint":99}),
            "\x1b[99:67;6u",
        ),
        (json!({"key":"numpad_1"}), "\x1b[57400::49u"),
        (
            json!({"key":"numpad_1","text":"1","unshifted_codepoint":49}),
            "\x1b[57400;;49u",
        ),
        (json!({"key":"f25"}), "\x1b[57388u"),
        (json!({"key":"unidentified","text":"字"}), "字"),
        (
            json!({"key":"shift_left","mods":"shift","action":"release"}),
            "\x1b[57441;2:3u",
        ),
        (json!({"key":"arrow_down","action":"repeat"}), "\x1b[1;1:2B"),
        (
            json!({"key":"f5","mods":"ctrl","action":"release"}),
            "\x1b[15;5:3~",
        ),
        (
            json!({"key":"key_a","text":"a","unshifted_codepoint":97,"action":"repeat"}),
            "\x1b[97;1:2;97u",
        ),
        (
            json!({"key":"key_a","text":"a","unshifted_codepoint":97,"action":"release"}),
            "\x1b[97;1:3u",
        ),
    ] {
        assert_eq!(kitty(event.clone(), 31), expected, "{event}");
    }
    let release = json!({"key":"key_a","text":"a","unshifted_codepoint":97,"action":"release"});
    assert_eq!(kitty(release.clone(), 1), "");
    assert_eq!(kitty(release, 3), "\x1b[97;1:3u");
    assert_eq!(
        kitty(
            json!({"key":"key_a","text":"A","mods":"shift","consumed_mods":"shift","unshifted_codepoint":97}),
            1
        ),
        "A"
    );
    assert_eq!(kitty(json!({"key":"escape"}), 1), "\x1b[27u");
    assert_eq!(kitty(json!({"key":"enter"}), 1), "\r");
    assert_eq!(kitty(json!({"key":"enter","action":"release"}), 3), "");
    assert_eq!(
        kitty(json!({"key":"enter","action":"release"}), 31),
        "\x1b[13;1:3u"
    );
}

#[test]
fn advertised_physical_keys_have_no_stray_legacy_releases() {
    for key in physical_names() {
        assert_eq!(
            kitty(json!({"key":key,"action":"release","text":"ignored"}), 0),
            "",
            "{key}"
        );
    }
}
