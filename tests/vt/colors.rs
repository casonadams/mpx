use mpx::vt::{CellStyle, Color, Theme, VtScreen};

fn theme() -> Theme {
    Theme {
        colors: [Some([0xab, 0xcd, 0xef]), Some([0xff; 3]), None],
        palette: [(1, [0x12, 0x34, 0x56])].into(),
        light: true,
    }
}

fn replies(s: &mut VtScreen, request: &[u8]) -> Vec<u8> {
    s.feed(request);
    s.take_responses().concat()
}

#[test]
fn shared_color_queries_respect_terminators_overrides_and_reset() {
    let mut s = VtScreen::new(24, 5);
    s.set_theme(Default::default());
    assert_eq!(
        replies(&mut s, b"\x1b]10;?;?;?\x07\x1b[?996n"),
        b"\x1b[?997;1n"
    );
    s.feed(b"\x1b[?2031h");
    assert_eq!(
        s.set_theme(theme().into()),
        Some(b"\x1b[?997;2n".as_slice())
    );
    assert_eq!(s.set_theme(theme().into()), None);
    assert_eq!(
        replies(&mut s,b"\x1b]10;?;?;?\x07"),
        b"\x1b]10;rgb:abab/cdcd/efef\x07\x1b]11;rgb:ffff/ffff/ffff\x07\x1b]12;rgb:abab/cdcd/efef\x07"
    );
    assert_eq!(
        replies(&mut s, b"\x1b]4;1;?;1;#f100ff;1;?\x1b\\"),
        b"\x1b]4;1;rgb:1212/3434/5656\x1b\\\x1b]4;1;rgb:f1f1/0000/ffff\x1b\\"
    );
    assert_eq!(
        replies(
            &mut s,
            b"\x1b]11;#123456;#789abc\x07\x1b]11;?;?\x07\x1b[?996n"
        ),
        b"\x1b]11;rgb:1212/3434/5656\x07\x1b]12;rgb:7878/9a9a/bcbc\x07\x1b[?997;2n"
    );
    s.feed(b"\x1b[?2031l");
    assert_eq!(s.cursor_color(), Some([0x78, 0x9a, 0xbc]));
    assert_eq!(s.set_theme(Default::default()), None);
    assert_eq!(
        replies(
            &mut s,
            b"\x1b]11;?\x07\x1b]104;1\x07\x1b]111\x07\x1b]112\x07\x1b]4;1;?\x07\x1b]11;?;?\x07"
        ),
        b"\x1b]11;rgb:1212/3434/5656\x07\x1b]4;1;rgb:cccc/6666/6666\x07"
    );
    assert!(s.take_passthroughs().is_empty());
    assert!(s.color_overrides().is_none());
    assert_eq!(s.cursor_color(), None);
}

#[test]
fn all_256_palette_entries_can_be_set_and_queried_across_packet_boundaries() {
    let mut set = String::from("\x1b]4");
    let mut ask = String::from("\x1b]4");
    let mut expected = String::new();
    for n in 0..=255 {
        set.push_str(&format!(";{n};#{n:02x}0022"));
        ask.push_str(&format!(";{n};?"));
        expected.push_str(&format!("\x1b]4;{n};rgb:{n:02x}{n:02x}/0000/2222\x1b\\"));
    }
    let input = format!("start{set}\x07{ask}\x1b\\end");
    for n in [1, 2, 3, 7, 10, 511, 1024, input.len()] {
        let mut s = VtScreen::new(40, 4);
        s.set_theme(Default::default());
        for chunk in input.as_bytes().chunks(n) {
            s.feed(chunk);
        }
        assert_eq!(
            s.take_responses().concat(),
            expected.as_bytes(),
            "chunk size {n}"
        );
        assert_eq!(s.snapshot().trim(), "startend");
        let colors = s.color_overrides().unwrap();
        let style = colors.style(CellStyle {
            fg: Some(Color::Indexed(251)),
            bg: Some(Color::Red),
            ..Default::default()
        });
        assert_eq!(style.fg, Some(Color::Rgb(251, 0, 34)));
        assert_eq!(style.bg, Some(Color::Rgb(1, 0, 34)));
    }
}

#[test]
fn rejected_palette_does_not_block_the_following_display_or_query() {
    let mut s = VtScreen::new(32, 4);
    s.set_theme(Default::default());
    s.feed(b"\x1b]4;0;#111111;0;?;0;?;1;?;1;?;1;?;1;?;2;?");
    s.feed(&vec![b'a'; 17000]);
    s.feed(b"\x07ok");
    assert_eq!(
        replies(&mut s, b"\x1b]4;0;?\x07"),
        b"\x1b]4;0;rgb:1d1d/1f1f/2121\x07"
    );
    assert_eq!(s.snapshot().trim(), "ok");
}

#[test]
fn light_scheme_is_inferred_from_brightness_unless_explicitly_specified() {
    let mut t = Theme::default();
    for (bg, light) in [
        ([128; 3], false),
        ([128, 128, 129], true),
        ([0, 218, 0], false),
        ([0, 219, 0], true),
    ] {
        t.colors[1] = Some(bg);
        assert_eq!(t.light_background(), light);
    }
    let mut s = VtScreen::new(24, 5);
    s.set_theme(t.into());
    assert_eq!(replies(&mut s, b"\x1b[?996n"), b"\x1b[?997;1n");
}
