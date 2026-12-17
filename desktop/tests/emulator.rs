use mpx::vt::{CellStyle, Color, VtScreen};
use mpx_gui::{
    emulator::style,
    theme::{Fill, TerminalColors, Theme},
};
use nsh_base::TerminalColor;

fn packed(c: TerminalColor) -> u32 {
    let TerminalColor::Rgb(r, g, b) = c else {
        panic!("expected RGB")
    };
    u32::from_be_bytes([0, r, g, b])
}

#[test]
fn opt_in_rendering_changes_text_while_preserving_explicit_background_and_conceal() {
    let mut colors = TerminalColors {
        theme: Theme::Paper,
        ..Default::default()
    };
    let mut cell = CellStyle {
        bold: true,
        italic: true,
        fg: Some(Color::Red),
        bg: Some(Color::Rgb(45, 67, 89)),
        ..Default::default()
    };
    let plain = style(cell, &colors);
    assert!(plain.bold && plain.italic);
    assert_eq!(packed(plain.fg.unwrap()), colors.slot(1).unwrap());
    colors.rendering.bold = false;
    colors.rendering.italic = false;
    colors.rendering.bright_bold = true;
    let bright = style(cell, &colors);
    assert!(!bright.bold && !bright.italic);
    assert_eq!(packed(bright.fg.unwrap()), colors.slot(9).unwrap());
    assert_eq!(bright.bg, plain.bg);
    cell.fg = Some(Color::Indexed(3));
    assert_eq!(
        packed(style(cell, &colors).fg.unwrap()),
        colors.slot(11).unwrap()
    );
    cell.fg = Some(Color::Rgb(44, 65, 90));
    colors.rendering.contrast = true;
    assert_ne!(
        style(cell, &colors).fg,
        Some(TerminalColor::Rgb(44, 65, 90))
    );
    cell.conceal = true;
    let hidden = style(cell, &colors);
    assert!(hidden.hidden);
    assert_eq!(hidden.fg, Some(TerminalColor::Rgb(44, 65, 90)));
    cell.conceal = false;
    cell.fg = Some(Color::Rgb(255, 190, 180));
    colors.rendering.palette_only = true;
    let mapped = packed(style(cell, &colors).fg.unwrap());
    assert!(Theme::Paper.palette(false).ansi.contains(&mapped));
    assert_eq!(colors.resolve(Color::Indexed(196)), 0xff0000);
    assert_eq!(colors.resolve(Color::Indexed(255)), 0xeeeeee);
}

#[test]
fn program_padding_respects_alternate_screen_and_ignores_an_isolated_status_line() {
    let colors = TerminalColors::default();
    let mut screen = VtScreen::new(24, 12);
    screen.feed(b"\x1b[48;2;23;45;67m\x1b[2J");
    assert_eq!(colors.padding(&screen, Fill::Off), None);
    assert_eq!(colors.padding(&screen, Fill::Auto), None);
    assert_eq!(colors.padding(&screen, Fill::Always), Some(0x172d43));
    screen.feed(b"\x1b[?1049h\x1b[0m\x1b[2J\x1b[48;2;18;52;86m\x1b[7;1H\x1b[2K");
    assert_eq!(colors.padding(&screen, Fill::Auto), None);
    screen.feed(b"\x1b[2J");
    assert_eq!(colors.padding(&screen, Fill::Auto), Some(0x123456));
    screen.feed(b"\x1b[?1049l");
    assert_eq!(colors.padding(&screen, Fill::Auto), None);
}

#[test]
fn contrast_falls_back_to_readable_text_when_every_ansi_slot_blends_into_the_background() {
    use mpx_gui::theme::Imported;
    for (grey, desired) in [(33, 0xffffff), (220, 0)] {
        let mut input = if grey < 128 {
            "background=ffffff\nforeground=202020\n"
        } else {
            "background=000000\nforeground=dddddd\n"
        }
        .to_owned();
        for index in 0..16 {
            input.push_str(&format!("palette={index}={grey:02x}{grey:02x}{grey:02x}\n"));
        }
        let mut colors = TerminalColors {
            custom: Some(Imported::parse(input.as_bytes()).unwrap()),
            ..Default::default()
        };
        colors.rendering.contrast = true;
        let cell = CellStyle {
            fg: Some(Color::Rgb(grey - 1, grey, grey)),
            bg: Some(Color::Rgb(grey, grey, grey)),
            ..Default::default()
        };
        assert_eq!(packed(style(cell, &colors).fg.unwrap()), desired);
    }
}
