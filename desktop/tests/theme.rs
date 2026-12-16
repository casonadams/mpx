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
            Theme::Midnight,
            Theme::Dusk,
            Theme::Contrast,
        ] {
            let p = theme.palette(dark);
            assert_eq!(
                luminance(p.base) < luminance(p.text),
                match theme {
                    Theme::System => dark,
                    Theme::Paper => false,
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
