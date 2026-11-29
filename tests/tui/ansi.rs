use mpx::tui::ansi::{Layer, move_to, paint_runs, set_color};
use mpx::vt::Color;

fn written(f: impl FnOnce(&mut Vec<u8>) -> std::io::Result<()>) -> String {
    let mut out = Vec::new();
    f(&mut out).unwrap();
    String::from_utf8(out).unwrap()
}

#[test]
fn cursor_moves_address_cells_from_one() {
    assert_eq!(written(|o| move_to(o, 0, 0)), "\x1b[1;1H");
    assert_eq!(written(|o| move_to(o, 9, 4)), "\x1b[5;10H");
    assert_eq!(
        written(|o| move_to(o, u16::MAX, u16::MAX)),
        "\x1b[65536;65536H",
        "no overflow at the edge"
    );
}

#[test]
fn painted_runs_take_their_own_colours_and_leave_the_attributes_reset() {
    let runs = [(Color::Cyan, "ab"), (Color::BrightYellow, "c")];
    assert_eq!(
        written(|o| paint_runs(o, (2, 1), Some(Color::Black), &runs)),
        "\x1b[2;3H\x1b[40m\x1b[36mab\x1b[93mc\x1b[0m"
    );
    assert_eq!(
        written(|o| paint_runs(o, (0, 0), None, &runs[..1])),
        "\x1b[1;1H\x1b[36mab\x1b[0m",
        "no background keeps the terminal's own"
    );
}

#[test]
fn colors_use_the_shortest_sgr_form_for_their_layer() {
    let cases = [
        (Color::Red, Layer::Foreground, "\x1b[31m"),
        (Color::White, Layer::Background, "\x1b[47m"),
        (Color::BrightBlack, Layer::Foreground, "\x1b[90m"),
        (Color::BrightCyan, Layer::Background, "\x1b[106m"),
        (Color::Indexed(208), Layer::Foreground, "\x1b[38;5;208m"),
        (Color::Rgb(1, 2, 3), Layer::Background, "\x1b[48;2;1;2;3m"),
    ];
    for (color, layer, expected) in cases {
        assert_eq!(
            written(|o| set_color(o, color, layer)),
            expected,
            "{color:?} {layer:?}"
        );
    }
}
