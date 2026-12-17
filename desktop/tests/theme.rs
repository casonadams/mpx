use mpx::vt::CursorShape;
use mpx_gui::theme::{Cursor, Theme};

fn luminance(color: u32) -> f64 {
    let [_, r, g, b] = color.to_be_bytes().map(|v| {
        let value = f64::from(v) / 255.;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

#[test]
fn dark_light_and_system_palettes_keep_text_and_selected_controls_legible() {
    for dark in [false, true] {
        for theme in [
            Theme::System,
            Theme::Graphite,
            Theme::Paper,
            Theme::Daylight,
            Theme::Midnight,
            Theme::Dusk,
            Theme::Contrast,
        ] {
            let p = theme.palette(dark);
            assert_eq!(
                luminance(p.base) < luminance(p.text),
                match theme {
                    Theme::System => dark,
                    Theme::Paper | Theme::Daylight => false,
                    _ => true,
                }
            );
            for (fg, bg) in [
                (p.text, p.base),
                (p.muted, p.sidebar),
                (p.accent, p.active),
                (p.base, p.accent),
                (p.danger, p.raised),
                (p.warning, p.raised),
            ] {
                let a = luminance(fg) + 0.05;
                let b = luminance(bg) + 0.05;
                assert!(
                    a.max(b) / a.min(b) >= 4.5,
                    "{theme:?} #{fg:06x} on #{bg:06x}"
                );
            }
        }
    }
}

#[test]
fn cursor_preferences_apply_only_while_the_program_uses_the_terminal_default() {
    use CursorShape::*;
    for (cursor, shape) in [
        (Cursor::Block, SteadyBlock),
        (Cursor::Bar, SteadyBar),
        (Cursor::Underline, SteadyUnderline),
    ] {
        assert_eq!(cursor.resolve(Default), shape);
        for explicit in [BlinkingBlock, SteadyBar, BlinkingUnderline] {
            assert_eq!(cursor.resolve(explicit), explicit);
        }
    }
}

#[test]
fn force_cursor_distinguishes_application_blink_from_the_user_default() {
    use CursorShape::*;
    for (cursor, steady, blink) in [
        (Cursor::Block, SteadyBlock, BlinkingBlock),
        (Cursor::Underline, SteadyUnderline, BlinkingUnderline),
        (Cursor::Bar, SteadyBar, BlinkingBar),
    ] {
        assert_eq!(cursor.effective(Default, false, true), blink);
        assert_eq!(
            cursor.effective(BlinkingUnderline, false, false),
            BlinkingUnderline
        );
        assert_eq!(cursor.effective(SteadyBlock, false, true), SteadyBlock);
        assert_eq!(cursor.effective(BlinkingBar, true, false), steady);
        assert_eq!(cursor.effective(SteadyBar, true, true), blink);
    }
}

#[test]
fn ghostty_import_accepts_both_hex_styles_and_ignores_commands_and_includes() {
    use mpx_gui::theme::Imported;
    let c=Imported::parse(b"# theme\r\nforeground = fffabc\r\nbackground=#040506\npalette=1=#CC1100\npalette = 204 = fefffe\ncursor-color = #020304\ncommand = no\nconfig-file = other\nselection-background = 565656").unwrap();
    assert_eq!(c.slot(1), Some(0xcc1100));
    assert_eq!(c.slot(204), Some(0xfefffe));
    assert_eq!(c.slot(0), None);
    assert_eq!(c.cursor, Some(0x020304));
    assert_eq!(c.selection, Some(0x565656));
    assert!(c.dark());
    for bad in [
        "",
        "foreground=1",
        "foreground=ffffff\nbackground=eeeeee",
        "foreground=ffffff\nbackground=121212\npalette=256=cacaca",
        "foreground=ffffff\nbackground=121212\npalette=2=+01010",
        "foreground=ffffff\nbackground=121212\npalette=2",
    ] {
        assert!(Imported::parse(bad.as_bytes()).is_err(), "{bad}");
    }
    assert!(Imported::parse(&[0xff]).is_err());
    assert!(Imported::parse(&vec![0; 256 * 1024 + 1]).is_err());
}

#[test]
fn xml_and_binary_iterm_rgb_values_are_validated_and_rounded() {
    use mpx_gui::theme::Imported;
    use std::collections::BTreeMap;
    let rgb = |r, g, b| {
        BTreeMap::from([
            ("Red Component", r),
            ("Green Component", g),
            ("Blue Component", b),
        ])
    };
    let mut scheme = BTreeMap::from([
        ("Background Color", rgb(1., 1., 1.)),
        ("Foreground Color", rgb(0., 0., 0.)),
        ("Ansi 14 Color", rgb(0., 0.5, 1.)),
        ("Cursor Color", rgb(1., 0., 0.)),
        ("Selection Color", rgb(0.5, 0.5, 0.5)),
    ]);
    let mut xml = Vec::new();
    let mut bin = Vec::new();
    plist::to_writer_xml(&mut xml, &scheme).unwrap();
    plist::to_writer_binary(&mut bin, &scheme).unwrap();
    let parsed = Imported::parse(&xml).unwrap();
    assert_eq!(parsed, Imported::parse(&bin).unwrap());
    assert!(!parsed.dark());
    assert_eq!(parsed.slot(14), Some(0x0080ff));
    assert_eq!(parsed.cursor, Some(0xff0000));
    assert_eq!(parsed.selection, Some(0x808080));
    scheme.insert("Cursor Color", rgb(-0.1, 0., 0.));
    xml.clear();
    plist::to_writer_xml(&mut xml, &scheme).unwrap();
    assert!(Imported::parse(&xml).is_err());
    assert!(Imported::parse(b"<invalid/>").is_err());
}

#[test]
fn imported_colors_tint_surfaces_only_when_legible_and_can_stay_terminal_only() {
    use mpx_gui::theme::{Imported, TerminalColors};
    let mut colors = TerminalColors {
        theme: Theme::CustomDark(1),
        custom: Some(
            Imported::parse(
                b"background=150241\nforeground=c0ffff\npalette=4=#88ddff\npalette=2=#130232\n",
            )
            .unwrap(),
        ),
        ..Default::default()
    };
    let p = colors.interface(true);
    let plain = colors.interface(false);
    assert_ne!(p.sidebar, plain.sidebar);
    assert_eq!(p.accent, 0x88ddff);
    assert_ne!(p.ansi[2], 0x130232);
    assert_eq!(plain.base, Theme::Graphite.palette(true).base);
    assert_eq!(colors.background(), 0x150241);
    assert_eq!(colors.slot(2), Some(0x130232));
    colors.custom = Some(
        Imported::parse(b"background=ffe1cc\nforeground=330011\npalette=4=#ffeeee\n").unwrap(),
    );
    colors.theme = Theme::CustomLight(2);
    let p = colors.interface(true);
    assert_ne!(p.accent, 0xffeeee);
    assert_eq!(
        colors.interface(false).sidebar,
        Theme::Daylight.palette(false).sidebar
    );
    assert!((luminance(p.active) + 0.05) / (luminance(p.accent) + 0.05) >= 4.5);
}

#[test]
fn custom_cursor_timing_is_bounded_and_respects_the_programs_blink_request() {
    use CursorShape::*;
    use mpx_gui::theme::Blink;
    use std::time::Duration;
    for (input, expected) in [(0, 100), (450, 450), (u16::MAX, 2000)] {
        assert_eq!(
            Blink::Custom.period(BlinkingUnderline, input),
            Some(Duration::from_millis(expected))
        );
        assert_eq!(Blink::Custom.period(SteadyBar, input), None);
    }
    assert_eq!(
        Blink::Off.period(BlinkingBlock, 0),
        Some(Duration::from_millis(500))
    );
    assert_eq!(Blink::Fast.period(SteadyBlock, 0), None);
}
