use mpx::vt::VtScreen;

fn replies(screen: &mut VtScreen, request: &[u8]) -> String {
    screen.feed(request);
    String::from_utf8(screen.take_responses().concat()).unwrap()
}

#[test]
fn window_queries_use_rows_then_columns_and_height_then_width() {
    let mut screen = VtScreen::new(39, 60);
    let all = b"\x1b[14t\x1b[16t\x1b[18t\x1b[19t";
    assert_eq!(replies(&mut screen, all), "\x1b[8;60;39t\x1b[9;60;39t");
    screen.set_cell_size(Some((10, 19)));
    assert_eq!(
        replies(&mut screen, all),
        "\x1b[4;1140;390t\x1b[6;19;10t\x1b[8;60;39t\x1b[9;60;39t"
    );
    assert!(replies(&mut screen, b"\x1b[8;30;80t\x1b[48t\x1b[?14t").is_empty());
    assert_eq!((screen.grid().cols, screen.grid().rows), (39, 60));
    screen.set_cell_size(Some((0, 19)));
    assert!(replies(&mut screen, b"\x1b[16t").is_empty());
}

#[test]
fn in_band_reports_start_immediately_follow_a_resize_and_stop_on_reset() {
    let mut screen = VtScreen::new(83, 20);
    screen.set_cell_size(Some((10, 19)));
    assert!(screen.in_band_size_report().is_none());
    assert_eq!(
        replies(&mut screen, b"\x1b[?2048$p\x1b[?2048h\x1b[?2048$p"),
        "\x1b[?2048;2$y\x1b[48;20;83;380;830t\x1b[?2048;1$y"
    );
    screen.set_cell_size(Some((11, 20)));
    assert_eq!(
        screen.in_band_size_report().unwrap(),
        b"\x1b[48;20;83;400;913t"
    );
    assert!(replies(&mut screen, b"\x1b[?2048l").is_empty());
    assert!(screen.in_band_size_report().is_none());
    screen.feed(b"\x1b[?2048h");
    screen.take_responses();
    assert_eq!(
        replies(&mut screen, b"\x1bc\x1b[?2048$p\x1b[16t"),
        "\x1b[?2048;2$y\x1b[6;20;11t"
    );
    assert!(screen.in_band_size_report().is_none());
}

#[test]
fn mode_queries_distinguish_unknown_disabled_and_enabled_ansi_and_dec_modes() {
    let mut screen = VtScreen::new(10, 4);
    assert_eq!(
        replies(
            &mut screen,
            b"\x1b[4h\x1b[4$p\x1b[?4$p\x1b[?8888$p\x1b[999$p"
        ),
        "\x1b[4;1$y\x1b[?4;2$y\x1b[?8888;0$y\x1b[999;0$y"
    );
    assert_eq!(
        replies(
            &mut screen,
            b"\x1b[?1006h\x1b[?1006$p\x1b[?25l\x1b[?25$p\x1b[?7$p"
        ),
        "\x1b[?1006;1$y\x1b[?25;2$y\x1b[?7;1$y"
    );
}
