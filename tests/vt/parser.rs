use mpx::keys::TermModes;
use mpx::vt::grid::{CellStyle, Color, CursorShape, ShellMark, Underline};
use mpx::vt::{Alert, LinkId, VtScreen};

fn feed(vt: &mut VtScreen, bytes: &str) {
    vt.feed(bytes.as_bytes());
}

fn row(vt: &VtScreen, y: usize) -> String {
    let grid = vt.grid();
    grid.line_text(grid.history_len() + y).unwrap()
}

fn cursor(vt: &VtScreen) -> (usize, usize) {
    (vt.grid().cursor.x, vt.grid().cursor.y)
}

#[test]
fn plain_text_appears_in_snapshot() {
    let mut vt = VtScreen::new(20, 5);
    feed(&mut vt, "Hello from MPX\r\nSecond line");
    let snap = vt.snapshot();
    assert!(snap.contains("Hello from MPX"));
    assert!(snap.contains("Second line"));
}

#[test]
fn cup_moves_cursor_and_writes_at_position() {
    let mut vt = VtScreen::new(20, 5);
    feed(&mut vt, "\x1b[2;5HX");
    assert_eq!(vt.grid().cursor.x, 5);
    assert_eq!(vt.grid().cursor.y, 1);
    assert_eq!(vt.grid().get_cell(4, 1).unwrap().c, 'X');
}

#[test]
fn sgr_sets_style_and_reset_clears_it() {
    let style = styles_after("\x1b[1;31mRED\x1b[0mx");
    assert_eq!(style[0].fg, Some(Color::Red));
    assert!(style[0].bold);
    assert_eq!(style[3], CellStyle::default());
}

/// The style of each cell in the top row after `input`.
fn styles_after(input: &str) -> Vec<CellStyle> {
    let mut vt = VtScreen::new(20, 5);
    feed(&mut vt, input);
    (0..20)
        .map(|x| vt.grid().get_cell(x, 0).unwrap().style)
        .collect()
}

#[test]
fn faint_is_kept_and_sgr_22_ends_it_with_bold() {
    let style = styles_after("\x1b[2mdim\x1b[1;2mboth\x1b[22mnone");
    assert!(style[0].faint && !style[0].bold);
    assert!(style[3].faint && style[3].bold);
    assert!(!style[7].faint && !style[7].bold);
}

#[test]
fn dsr_and_device_attributes_produce_responses() {
    let mut vt = VtScreen::new(20, 5);
    feed(&mut vt, "\x1b[3;7H\x1b[6n");
    assert_eq!(vt.take_responses(), vec![b"\x1b[3;7R".to_vec()]);

    feed(&mut vt, "\x1b[c");
    assert_eq!(vt.take_responses(), vec![b"\x1b[?62;c".to_vec()]);
}

#[test]
fn scrolling_region_and_scroll_down_move_lines() {
    let mut vt = VtScreen::new(20, 5);
    feed(&mut vt, "\x1b[2;4r");
    assert_eq!(vt.grid().scroll_top, 1);
    assert_eq!(vt.grid().scroll_bottom, 3);

    feed(&mut vt, "\x1b[2;1Hline2");
    assert_eq!(vt.grid().get_cell(0, 1).unwrap().c, 'l');

    feed(&mut vt, "\x1b[1T");
    assert_eq!(vt.grid().get_cell(0, 2).unwrap().c, 'l');
}

#[test]
fn modes_start_unset() {
    let vt = VtScreen::new(20, 5);
    assert_eq!(vt.modes(), TermModes::default());
}

#[test]
fn private_modes_set_and_reset_their_flags() {
    let mut vt = VtScreen::new(20, 5);

    feed(&mut vt, "\x1b[?1h");
    assert!(vt.modes().app_cursor);
    feed(&mut vt, "\x1b[?1l");
    assert!(!vt.modes().app_cursor);

    feed(&mut vt, "\x1b[?2004h");
    assert!(vt.modes().bracketed_paste);
    feed(&mut vt, "\x1b[?2004l");
    assert!(!vt.modes().bracketed_paste);

    feed(&mut vt, "\x1b[?1004h");
    assert!(vt.modes().focus_events);
    feed(&mut vt, "\x1b[?1004l");
    assert!(!vt.modes().focus_events);

    feed(&mut vt, "\x1b[?2026h");
    assert!(vt.sync_output());
    feed(&mut vt, "\x1b[?2026l");
    assert!(!vt.sync_output());
}

#[test]
fn combined_private_mode_sets_every_listed_flag() {
    let mut vt = VtScreen::new(20, 5);
    feed(&mut vt, "\x1b[?1;2004;1004h");
    let modes = vt.modes();
    assert!(modes.app_cursor && modes.bracketed_paste && modes.focus_events);
}

#[test]
fn osc_zero_and_two_set_title() {
    let mut vt = VtScreen::new(20, 5);
    assert_eq!(vt.title(), None);

    feed(&mut vt, "\x1b]0;hello\x07");
    assert_eq!(vt.title(), Some("hello"));

    feed(&mut vt, "\x1b]2;a;b\x1b\\");
    assert_eq!(vt.title(), Some("a;b"));
}

#[test]
fn osc_one_does_not_set_title() {
    let mut vt = VtScreen::new(20, 5);
    feed(&mut vt, "\x1b]1;icon\x07");
    assert_eq!(vt.title(), None);
}

#[test]
fn bell_is_reported_once_and_drained() {
    let mut vt = VtScreen::new(20, 5);
    feed(&mut vt, "\x07");
    assert_eq!(vt.take_alerts(), vec![Alert::Bell]);
    assert!(vt.take_alerts().is_empty());
}

#[test]
fn a_flood_of_alerts_keeps_a_bounded_backlog() {
    let mut vt = VtScreen::new(20, 5);
    feed(&mut vt, &"\x07\x1b]9;hi\x07".repeat(10_000));
    let alerts = vt.take_alerts();
    assert!(!alerts.is_empty() && alerts.len() <= 64);
    assert_eq!(alerts[0], Alert::Bell);
}

#[test]
fn osc_nine_is_a_notification() {
    let mut vt = VtScreen::new(20, 5);
    feed(&mut vt, "\x1b]9;build done\x07");
    assert_eq!(vt.take_alerts(), vec![Alert::Notify("build done".into())]);
}

#[test]
fn osc_nine_rejoins_semicolons_in_message() {
    let mut vt = VtScreen::new(20, 5);
    feed(&mut vt, "\x1b]9;a;b\x07");
    assert_eq!(vt.take_alerts(), vec![Alert::Notify("a;b".into())]);
}

#[test]
fn osc_nine_four_progress_is_ignored() {
    let mut vt = VtScreen::new(20, 5);
    feed(&mut vt, "\x1b]9;4;1;50\x07");
    assert!(vt.take_alerts().is_empty());
}

#[test]
fn osc_777_notify_combines_title_and_body() {
    let mut vt = VtScreen::new(20, 5);
    feed(&mut vt, "\x1b]777;notify;Title;Body text\x07");
    assert_eq!(
        vt.take_alerts(),
        vec![Alert::Notify("Title: Body text".into())]
    );
}

#[test]
fn osc_777_notify_without_body_uses_title_only() {
    let mut vt = VtScreen::new(20, 5);
    feed(&mut vt, "\x1b]777;notify;Only\x07");
    assert_eq!(vt.take_alerts(), vec![Alert::Notify("Only".into())]);
}

#[test]
fn osc_palette_theme_and_clipboard_passthroughs() {
    let mut vt = VtScreen::new(20, 5);
    feed(&mut vt, "\x1b]4;0;rgb:24/2A/36\x1b\\");
    feed(
        &mut vt,
        "\x1b]10;rgb:d8/de/e9\x1b\\\x1b]11;rgb:2e/34/40\x1b\\\x1b]12;;7\x1b\\",
    );
    feed(&mut vt, "\x1b]52;c;aGVsbG8=\x07");
    assert_eq!(
        vt.take_passthroughs(),
        vec![
            b"\x1b]4;0;rgb:24/2A/36\x1b\\".to_vec(),
            b"\x1b]10;rgb:d8/de/e9\x1b\\".to_vec(),
            b"\x1b]11;rgb:2e/34/40\x1b\\".to_vec(),
            b"\x1b]12;;7\x1b\\".to_vec(),
            b"\x1b]52;c;aGVsbG8=\x07".to_vec(),
        ]
    );
}

#[test]
fn osc_eleven_records_background_and_answers_query() {
    let mut vt = VtScreen::new(20, 5);
    feed(&mut vt, "\x1b]11;rgb:2e/34/40\x1b\\");
    assert_eq!(vt.bg_color(), Some("rgb:2e/34/40"));

    feed(&mut vt, "\x1b]11;?\x1b\\");
    assert_eq!(
        vt.take_responses(),
        vec![b"\x1b]11;rgb:2e/34/40\x1b\\".to_vec()]
    );
}

#[test]
fn dcs_tmux_and_mpx_passthroughs() {
    let mut vt = VtScreen::new(20, 5);
    feed(
        &mut vt,
        "\x1bPtmux;\x1b\x1b]4;0;rgb:24/2A/36\x1b\x1b\\\x1b\\",
    );
    feed(&mut vt, "\x1bPmpx;hello_world\x1b\\");
    assert_eq!(
        vt.take_passthroughs(),
        vec![
            b"\x1b]4;0;rgb:24/2A/36\x1b\\".to_vec(),
            b"hello_world".to_vec(),
        ]
    );
}

#[test]
fn other_dcs_sequences_are_ignored_and_passthroughs_after_them_still_work() {
    let mut vt = VtScreen::new(20, 5);
    feed(
        &mut vt,
        &format!("\x1bPq{}\x1b\\", "#0;2;0;0;0~".repeat(10_000)),
    );
    feed(&mut vt, "\x1bPtmuy;nope\x1b\\\x1bPmpx;kept\x1b\\");
    assert_eq!(vt.take_passthroughs(), vec![b"kept".to_vec()]);
    assert_eq!(vt.snapshot().trim(), "");
}

#[test]
fn alerts_drain_in_arrival_order() {
    let mut vt = VtScreen::new(20, 5);
    feed(&mut vt, "\x07\x1b]9;done\x07\x07");
    assert_eq!(
        vt.take_alerts(),
        vec![Alert::Bell, Alert::Notify("done".into()), Alert::Bell]
    );
}

#[test]
fn scrollback_text_includes_history_and_visible_rows() {
    let mut vt = VtScreen::new(10, 3);
    feed(&mut vt, "one\r\ntwo\r\nthree\r\nfour");
    assert_eq!(vt.scrollback_text(None), "one\ntwo\nthree\nfour");
}

#[test]
fn scrollback_tail_keeps_last_lines() {
    let mut vt = VtScreen::new(10, 3);
    feed(&mut vt, "one\r\ntwo\r\nthree\r\nfour");
    assert_eq!(vt.scrollback_text(Some(2)), "three\nfour");
    assert_eq!(vt.scrollback_text(Some(0)), "");
    assert_eq!(vt.scrollback_text(Some(100)), "one\ntwo\nthree\nfour");
}

#[test]
fn scrollback_trims_trailing_spaces_and_blank_lines() {
    let mut vt = VtScreen::new(10, 3);
    feed(&mut vt, "ab   \r\n\r\n\r\n");
    assert_eq!(vt.scrollback_text(None), "ab");
}

#[test]
fn scrollback_tail_preserves_internal_blank_lines() {
    let mut vt = VtScreen::new(10, 4);
    feed(&mut vt, "line1\r\n\r\nline2\r\nline3\r\n\r\n");
    assert_eq!(vt.scrollback_text(Some(3)), "\nline2\nline3");
}

#[test]
fn cha_hpa_vpa_set_absolute_cursor_position() {
    let cases: &[(&str, (usize, usize))] = &[
        ("\x1b[5G", (4, 0)),
        ("\x1b[G", (0, 0)),
        ("\x1b[0G", (0, 0)),
        ("\x1b[999G", (19, 0)),
        ("\x1b[3`", (2, 0)),
        ("\x1b[3d", (0, 2)),
        ("\x1b[99d", (0, 4)),
    ];
    for (seq, expected) in cases {
        let mut vt = VtScreen::new(20, 5);
        feed(&mut vt, seq);
        assert_eq!(cursor(&vt), *expected, "{seq:?}");
    }
}

#[test]
fn cnl_cpl_move_lines_and_reset_column() {
    let cases: &[(&str, (usize, usize))] = &[
        ("\x1b[2E", (0, 4)),
        ("\x1b[9E", (0, 4)),
        ("\x1b[2F", (0, 0)),
        ("\x1b[1F", (0, 1)),
    ];
    for (seq, expected) in cases {
        let mut vt = VtScreen::new(20, 5);
        feed(&mut vt, "\x1b[3;4H");
        feed(&mut vt, seq);
        assert_eq!(cursor(&vt), *expected, "{seq:?}");
    }
}

#[test]
fn hpr_moves_cursor_right_and_clamps() {
    let mut vt = VtScreen::new(20, 5);
    feed(&mut vt, "ab\x1b[3a");
    assert_eq!(cursor(&vt), (5, 0));

    feed(&mut vt, "\x1b[99a");
    assert_eq!(cursor(&vt), (19, 0));
}

#[test]
fn cbt_moves_to_previous_tab_stop() {
    let cases: &[(&str, (usize, usize))] = &[
        ("\x1b[12G\x1b[Z", (8, 0)),
        ("\x1b[12G\x1b[2Z", (0, 0)),
        ("\x1b[9G\x1b[Z", (0, 0)),
        ("\x1b[1G\x1b[Z", (0, 0)),
    ];
    for (seq, expected) in cases {
        let mut vt = VtScreen::new(20, 5);
        feed(&mut vt, seq);
        assert_eq!(cursor(&vt), *expected, "{seq:?}");
    }
}

#[test]
fn ech_blanks_chars_without_moving_cursor() {
    let mut vt = VtScreen::new(20, 5);
    feed(&mut vt, "abcdef\x1b[3G\x1b[2X");
    assert_eq!(row(&vt, 0), "ab  ef");
    assert_eq!(cursor(&vt), (2, 0));
}

#[test]
fn ech_stops_at_end_of_line() {
    let mut vt = VtScreen::new(6, 2);
    feed(&mut vt, "abcdef\x1b[5G\x1b[9X");
    assert_eq!(row(&vt, 0), "abcd");
}

#[test]
fn ich_inserts_blanks_and_shifts_right() {
    let mut vt = VtScreen::new(20, 5);
    feed(&mut vt, "abcdef\x1b[3G\x1b[2@");
    assert_eq!(row(&vt, 0), "ab  cdef");
    assert_eq!(cursor(&vt), (2, 0));
}

#[test]
fn ich_drops_chars_pushed_past_right_edge() {
    let mut vt = VtScreen::new(6, 2);
    feed(&mut vt, "abcdef\x1b[2G\x1b[2@");
    assert_eq!(row(&vt, 0), "a  bcd");
}

#[test]
fn dch_deletes_chars_and_blank_fills_end() {
    let mut vt = VtScreen::new(20, 5);
    feed(&mut vt, "abcdef\x1b[3G\x1b[2P");
    assert_eq!(row(&vt, 0), "abef");
    assert_eq!(cursor(&vt), (2, 0));
}

#[test]
fn rep_repeats_last_printed_char() {
    let mut vt = VtScreen::new(20, 5);
    feed(&mut vt, "x\x1b[3b");
    assert_eq!(row(&vt, 0), "xxxx");
    assert_eq!(cursor(&vt), (4, 0));
}

#[test]
fn rep_without_prior_char_prints_nothing() {
    let mut vt = VtScreen::new(20, 5);
    feed(&mut vt, "\x1b[3b");
    assert_eq!(row(&vt, 0), "");
    assert_eq!(cursor(&vt), (0, 0));
}

#[test]
fn decsc_decrc_save_and_restore_cursor() {
    let mut vt = VtScreen::new(20, 5);
    feed(&mut vt, "ab\x1b7\x1b[3;5H\x1b8X");
    assert_eq!(row(&vt, 0), "abX");
    assert_eq!(cursor(&vt), (3, 0));
}

#[test]
fn ris_resets_screen_modes_title_and_style() {
    let mut vt = VtScreen::new(20, 5);
    feed(
        &mut vt,
        "\x1b[?1h\x1b[?2004h\x1b]0;t\x07\x1b]11;rgb:2e/34/40\x1b\\\x1b[31mabc\x1bc",
    );
    assert_eq!(vt.modes(), TermModes::default());
    assert_eq!(vt.title(), None);
    assert_eq!(vt.bg_color(), None);
    assert_eq!(row(&vt, 0), "");
    assert_eq!(cursor(&vt), (0, 0));
    assert_eq!(vt.grid().current_style, CellStyle::default());
}

#[test]
fn ris_keeps_scrollback_history() {
    let mut vt = VtScreen::new(10, 2);
    feed(&mut vt, "one\r\ntwo\r\nthree\x1bc");
    assert_eq!(vt.scrollback_text(None), "one");
}

#[test]
fn cursor_down_stops_at_scroll_bottom_when_starting_above_it() {
    let mut vt = VtScreen::new(20, 5);
    feed(&mut vt, "\x1b[2;4r\x1b[10B");
    assert_eq!(cursor(&vt), (0, 3));
}

#[test]
fn cursor_down_below_region_clamps_to_last_row() {
    let mut vt = VtScreen::new(20, 5);
    feed(&mut vt, "\x1b[2;4r\x1b[5;1H\x1b[10B");
    assert_eq!(cursor(&vt), (0, 4));
}

#[test]
fn cursor_up_stops_at_scroll_top_when_starting_inside_region() {
    let mut vt = VtScreen::new(20, 5);
    feed(&mut vt, "\x1b[2;4r\x1b[3;1H\x1b[10A");
    assert_eq!(cursor(&vt), (0, 1));
}

#[test]
fn cursor_up_from_below_region_stops_at_scroll_top() {
    let mut vt = VtScreen::new(20, 5);
    feed(&mut vt, "\x1b[2;4r\x1b[5;1H\x1b[10A");
    assert_eq!(cursor(&vt), (0, 1));
}

#[test]
fn cursor_up_above_region_clamps_to_first_row() {
    let mut vt = VtScreen::new(20, 5);
    feed(&mut vt, "\x1b[2;4r\x1b[10A");
    assert_eq!(cursor(&vt), (0, 0));
}

#[test]
fn accessing_workspace_fragment_renders_at_column_one() {
    let mut vt = VtScreen::new(30, 2);
    feed(&mut vt, "\x1b[1GAccessing\x1b[11Gworkspace:");
    assert_eq!(row(&vt, 0), "Accessing workspace:");
}

#[test]
fn accessing_workspace_fragment_places_text_at_absolute_columns() {
    let mut vt = VtScreen::new(30, 2);
    feed(&mut vt, "\x1b[2GAccessing\x1b[12Gworkspace:");
    assert_eq!(vt.grid().get_cell(1, 0).unwrap().c, 'A');
    assert_eq!(vt.grid().get_cell(11, 0).unwrap().c, 'w');
    assert_eq!(row(&vt, 0), " Accessing workspace:");
}

fn bg_at(vt: &VtScreen, x: usize, y: usize) -> Option<Color> {
    vt.grid().get_cell(x, y).and_then(|c| c.style.bg)
}

#[test]
fn erasing_paints_the_current_background_but_no_attributes() {
    let mut vt = VtScreen::new(20, 4);
    feed(&mut vt, "\x1b[1;44mtab\x1b[K");
    let erased = vt.grid().get_cell(10, 0).copied().expect("cell");
    assert_eq!(erased.c, ' ');
    assert_eq!(
        erased.style,
        CellStyle {
            bg: Some(Color::Blue),
            ..CellStyle::default()
        },
        "only the background carries over"
    );
    assert_eq!(
        bg_at(&vt, 19, 0),
        Some(Color::Blue),
        "to the end of the line"
    );
    assert_eq!(bg_at(&vt, 0, 1), None, "other lines untouched");

    feed(&mut vt, "\x1b[0m\r\x1b[K");
    assert_eq!(
        bg_at(&vt, 10, 0),
        None,
        "after a reset, erase is default again"
    );
}

#[test]
fn cleared_screens_and_scrolled_in_lines_take_the_current_background() {
    let mut vt = VtScreen::new(10, 3);
    feed(&mut vt, "\x1b[41m\x1b[2J");
    assert!((0..3).all(|y| bg_at(&vt, 9, y) == Some(Color::Red)));

    feed(&mut vt, "\x1b[42m\x1b[3;1H\n");
    assert_eq!(bg_at(&vt, 5, 2), Some(Color::Green), "the new bottom line");
    assert_eq!(
        bg_at(&vt, 5, 1),
        Some(Color::Red),
        "the line above moved up"
    );
}

#[test]
fn reverse_video_is_set_by_sgr_7_and_cleared_by_27_or_reset() {
    let style = styles_after("\x1b[7ma\x1b[27mb\x1b[7mc\x1b[0md");
    let reverse: Vec<bool> = style[..4].iter().map(|s| s.reverse).collect();
    assert_eq!(reverse, [true, false, true, false]);
}

#[test]
fn private_csi_forms_do_not_act_as_sgr_or_cursor_restore() {
    let mut vt = VtScreen::new(20, 5);
    feed(&mut vt, "\x1b[3;4H\x1b[s\x1b[1;1H");
    feed(&mut vt, "\x1b[>4;2m\x1b[>1u\x1b[<u\x1b[?6nX");
    let cell = vt.grid().get_cell(0, 0).unwrap();
    assert_eq!(cell.c, 'X');
    assert!(!cell.style.is_underlined());
    assert_eq!(cursor(&vt), (1, 0));
    assert!(vt.take_responses().is_empty());
}

#[test]
fn underline_sgr_selects_a_style_and_underline_colour_is_kept() {
    let style = styles_after(
        "\x1b[4:3mA\x1b[4:0mB\x1b[4mC\x1b[21mD\x1b[24mE\x1b[4:2m\x1b[58;2;4;4;4mF\x1b[58:5:9mG\x1b[59mH",
    );
    assert_eq!(style[0].underline, Underline::Curly);
    assert_eq!(style[1].underline, Underline::None);
    assert_eq!(style[2].underline, Underline::Single);
    assert_eq!(style[3].underline, Underline::Double);
    assert_eq!(style[4].underline, Underline::None);
    assert_eq!(style[5].underline, Underline::Double);
    assert_eq!(style[5].underline_color, Some(Color::Rgb(4, 4, 4)));
    assert_eq!(style[6].underline_color, Some(Color::Indexed(9)));
    assert_eq!(style[7].underline_color, None);
}

fn link_body(style: &CellStyle) -> Option<String> {
    style.link.map(|id| id.with_body(str::to_owned))
}

#[test]
fn osc_8_links_the_text_printed_until_the_link_is_closed() {
    let mut vt = VtScreen::new(10, 1);
    feed(
        &mut vt,
        "a\x1b]8;id=1;https://x.test\x1b\\bc\x1b]8;;\x1b\\d",
    );
    let links: Vec<Option<String>> = (0..4)
        .map(|x| link_body(&vt.grid().get_cell(x, 0).unwrap().style))
        .collect();
    assert_eq!(
        links,
        [
            None,
            Some("id=1;https://x.test".to_owned()),
            Some("id=1;https://x.test".to_owned()),
            None,
        ]
    );
}

#[test]
fn osc_8_targets_keep_semicolons_and_equal_targets_share_an_id() {
    let mut vt = VtScreen::new(10, 1);
    feed(
        &mut vt,
        "\x1b]8;;https://x.test/a;b\x1b\\a\x1b]8;;\x1b\\\x1b]8;;https://x.test/a;b\x1b\\b",
    );
    let a = vt.grid().get_cell(0, 0).unwrap().style.link;
    let b = vt.grid().get_cell(1, 0).unwrap().style.link;
    assert_eq!(
        a.map(|id| id.with_body(str::to_owned)),
        Some(";https://x.test/a;b".to_owned())
    );
    assert_eq!(a, b);
    assert_ne!(a, None::<LinkId>);
}

#[test]
fn keyboard_modes_follow_modify_other_keys_and_the_kitty_stack() {
    let mut vt = VtScreen::new(10, 1);
    assert_eq!(modes_after(&mut vt, "\x1b[>4;2m").modify_other_keys, 2);
    assert_eq!(modes_after(&mut vt, "\x1b[>4;0m").modify_other_keys, 0);
    assert_eq!(modes_after(&mut vt, "\x1b[>1u\x1b[>8u").kitty_keys, 8);
    assert_eq!(modes_after(&mut vt, "\x1b[<u").kitty_keys, 1);
    feed(&mut vt, "\x1b[?u");
    assert_eq!(vt.take_responses(), vec![b"\x1b[?1u".to_vec()]);
    assert_eq!(modes_after(&mut vt, "\x1b[=3;3u").kitty_keys, 0);
}

/// The input modes once `input` has been fed to `vt`.
fn modes_after(vt: &mut VtScreen, input: &str) -> TermModes {
    feed(vt, input);
    vt.modes()
}

/// A 6x4 screen whose rows read `abcdef`, `ghijkl`, `mnopqr`, `stuvwx`.
fn lettered() -> VtScreen {
    let mut vt = VtScreen::new(6, 4);
    feed(&mut vt, "abcdef\r\nghijkl\r\nmnopqr\r\nstuvwx");
    vt
}

#[test]
fn csi_s_saves_the_cursor_unless_left_right_margin_mode_is_on() {
    let mut vt = lettered();
    feed(&mut vt, "\x1b[2;3H\x1b[s\x1b[H\x1b[u");
    assert_eq!(cursor(&vt), (2, 1), "CSI s / CSI u save and restore");
    feed(&mut vt, "\x1b[?69h\x1b[2;4s\x1b[S");
    assert_eq!(
        row(&vt, 0),
        "ahijef",
        "with DECLRMM, CSI s set margins 2..4"
    );
}

#[test]
fn scrolling_down_inside_left_right_margins_moves_only_those_columns() {
    let mut vt = lettered();
    feed(&mut vt, "\x1b[?69h\x1b[2;4s\x1b[2T");
    assert_eq!(
        (row(&vt, 0), row(&vt, 1), row(&vt, 2), row(&vt, 3)),
        (
            "a   ef".into(),
            "g   kl".into(),
            "mbcdqr".into(),
            "shijwx".into()
        )
    );
}

#[test]
fn scrolling_inside_left_right_margins_moves_only_those_columns() {
    let mut vt = lettered();
    feed(&mut vt, "\x1b[?69h\x1b[2;3r\x1b[3;5s\x1b[S");
    assert_eq!(
        (row(&vt, 0), row(&vt, 1), row(&vt, 2), row(&vt, 3)),
        (
            "abcdef".into(),
            "ghopql".into(),
            "mn   r".into(),
            "stuvwx".into()
        )
    );
    feed(&mut vt, "\x1b[T");
    assert_eq!(
        (row(&vt, 1), row(&vt, 2)),
        ("gh   l".into(), "mnopqr".into())
    );
    assert_eq!(vt.grid().history_len(), 0, "a partial scroll keeps nothing");
}

#[test]
fn leaving_margin_mode_restores_full_width_scrolling() {
    let mut vt = lettered();
    feed(&mut vt, "\x1b[?69h\x1b[3;5s\x1b[?69l\x1b[S");
    assert_eq!(row(&vt, 0), "ghijkl");
    assert_eq!(vt.grid().history_len(), 1);
}

#[test]
fn delete_and_insert_line_respect_left_right_margins() {
    let mut vt = lettered();
    feed(&mut vt, "\x1b[?69h\x1b[1;2s\x1b[2;1H\x1b[M");
    assert_eq!(
        (row(&vt, 1), row(&vt, 3)),
        ("mnijkl".into(), "  uvwx".into())
    );
    feed(&mut vt, "\x1b[2;1H\x1b[L");
    assert_eq!(row(&vt, 1), "  ijkl");
}

#[test]
fn osc_133_marks_the_row_of_each_prompt_and_command_output_start() {
    let mut vt = VtScreen::new(10, 3);
    feed(
        &mut vt,
        "\x1b]133;A\x07$ one\r\n\x1b]133;C\x07out\r\n\x1b]133;A\x07$ two",
    );
    let prompts: Vec<usize> = vt.grid().shell_marks(ShellMark::Prompt).collect();
    let outputs: Vec<usize> = vt.grid().shell_marks(ShellMark::Output).collect();
    assert_eq!((prompts, outputs), (vec![0, 2], vec![1]));
}

#[test]
fn shell_marks_follow_their_row_into_history_and_drop_when_it_leaves() {
    let mut vt = VtScreen::new(10, 2);
    vt.grid_mut().set_history_limit(2);
    let marks = |vt: &VtScreen| vt.grid().shell_marks(ShellMark::Prompt).collect::<Vec<_>>();
    feed(&mut vt, "\x1b]133;A\x07p1\r\nx\r\n");
    assert_eq!(marks(&vt), vec![0], "p1 is in history at line 0");
    feed(&mut vt, "y\r\n");
    assert_eq!(marks(&vt), vec![0], "still in history after one more line");
    feed(&mut vt, "z\r\n");
    assert!(marks(&vt).is_empty(), "p1 left the history");
}

#[test]
fn erase_saved_lines_clears_history_and_leaves_the_screen() {
    let mut vt = VtScreen::new(10, 2);
    feed(&mut vt, "a\r\nb\r\nc\r\nd");
    assert_eq!(vt.grid().history_len(), 2);

    feed(&mut vt, "\x1b[3J");
    assert_eq!(vt.grid().history_len(), 0);
    assert_eq!((row(&vt, 0), row(&vt, 1)), ("c".to_owned(), "d".to_owned()));
    assert_eq!(cursor(&vt), (1, 1));
}

#[test]
fn erase_display_keeps_history() {
    let mut vt = VtScreen::new(10, 2);
    feed(&mut vt, "a\r\nb\r\nc\r\nd\x1b[2J");
    assert_eq!(vt.grid().history_len(), 2);
    assert_eq!((row(&vt, 0), row(&vt, 1)), (String::new(), String::new()));
}

/// The text of each row of `grid`, top to bottom.
fn grid_rows(grid: &mpx::vt::Grid) -> Vec<String> {
    grid.screen_lines()
        .map(|line| {
            line.iter()
                .map(|cell| cell.c)
                .collect::<String>()
                .trim_end()
                .to_owned()
        })
        .collect()
}

#[test]
fn a_resized_grid_pulls_the_log_back_from_history_and_pads_the_top() {
    let log = b"a\r\nb\r\nc\r\nd\r\ne";
    let grid = VtScreen::resized_grid(log, &[], (10, 2), (10, 5), 0);
    assert_eq!(grid_rows(&grid), ["a", "b", "c", "d", "e"]);
    assert_eq!(grid.cursor.y, 4, "the cursor stays on the bottom row");
    assert_eq!(grid.history_len(), 0, "live screens keep no history");

    let padded = VtScreen::resized_grid(log, &[], (10, 2), (10, 6), 0);
    assert_eq!(
        grid_rows(&padded),
        ["", "a", "b", "c", "d", "e"],
        "the rows history cannot fill go on top"
    );
}

#[test]
fn a_width_change_reflows_the_main_screen_but_not_the_alternate_screen() {
    let shell = b"0123456789abcd";
    let reflowed = VtScreen::resized_grid(shell, &[], (10, 3), (14, 3), 0);
    assert_eq!(grid_rows(&reflowed), ["0123456789abcd", "", ""]);

    let app = b"\x1b[?1049h\x1b[H0123456789abcd\x1b[3;1H|x";
    let replayed = VtScreen::resized_grid(app, b"!", (10, 3), (14, 3), 0);
    assert_eq!(
        grid_rows(&replayed),
        ["0123456789", "abcd", "|x!"],
        "the app's rows stay as it drew them, as a terminal keeps them"
    );
}

#[test]
fn a_resized_grid_keeps_scrollback_only_when_asked() {
    let log = b"a\r\nb\r\nc\r\nd\r\ne";
    let kept = VtScreen::resized_grid(log, &[], (10, 5), (10, 1), 100_000);
    assert_eq!(
        kept.history_len(),
        4,
        "the rows pushed off the top are kept"
    );
    let live = VtScreen::resized_grid(log, &[], (10, 5), (10, 1), 0);
    assert_eq!(live.history_len(), 0);
    assert_eq!(live.cursor.y, 0);
}

#[test]
fn a_growing_copy_pane_pulls_its_scrollback_back_onto_the_screen() {
    let log = b"a\r\nb\r\nc\r\nd\r\ne\r\nf\r\ng";
    let grid = VtScreen::resized_grid(log, &[], (10, 2), (10, 4), 100_000);
    assert_eq!(grid_rows(&grid), ["d", "e", "f", "g"]);
    assert_eq!(
        grid.history_len(),
        3,
        "the two rows pulled back leave three in history"
    );
}

/// Bytes one ConPTY pane sent on Windows (`tests/vt/fixtures/conpty_pane_grow.bin`, CI run
/// 41775175372): 20 numbered lines and `PROMPT$` at 100x14, then the pane grows to 100x29 at
/// offset 342. ConPTY repaints the screen from its top row at the grow and keeps no scrollback
/// to pull rows back from, so the repaint, not the pull-back, decides what the grow shows.
#[test]
fn a_grow_replays_the_conpty_repaint_it_was_sent() {
    let log: &[u8] = include_bytes!("fixtures/conpty_pane_grow.bin");
    let (before, after) = log.split_at(342);
    let grid = VtScreen::resized_grid(before, after, (100, 14), (100, 29), 0);
    let mut expected: Vec<String> = (8..=20).map(|i| format!("top {i:02}")).collect();
    expected.push("PROMPT$".to_string());
    let rows = grid_rows(&grid);
    assert_eq!(rows[..14], expected[..]);
    assert!(rows[14..].iter().all(String::is_empty), "{rows:#?}");
    assert_eq!((grid.cursor.x, grid.cursor.y), (7, 13));
}

/// The same bytes without the repaint: the pull-back alone puts the prompt on the bottom row.
#[test]
fn the_conpty_fixture_pulls_back_to_the_bottom_without_the_repaint() {
    let log: &[u8] = include_bytes!("fixtures/conpty_pane_grow.bin");
    let grid = VtScreen::resized_grid(&log[..342], &[], (100, 14), (100, 29), 0);
    let rows = grid_rows(&grid);
    assert_eq!(rows[28], "PROMPT$");
    assert_eq!(rows[27], "top 20");
    assert_eq!(rows[0], "", "the rows above the content are the pad");
    assert_eq!((grid.cursor.x, grid.cursor.y), (7, 28));
}

#[test]
fn a_resized_grid_replays_at_the_new_width_when_the_width_changes() {
    let log = b"abcdefgh\r\nx";
    let narrow = VtScreen::resized_grid(log, &[], (4, 3), (4, 3), 0);
    assert_eq!(grid_rows(&narrow)[..2], ["abcd", "efgh"]);
    let wide = VtScreen::resized_grid(log, &[], (4, 3), (8, 3), 0);
    assert_eq!(grid_rows(&wide)[..2], ["abcdefgh", "x"]);
}

struct ResizeCase {
    log: &'static [u8],
    from: (usize, usize),
    to: (usize, usize),
    history: usize,
    in_place: bool,
}

#[test]
fn a_resize_in_place_is_taken_only_where_it_matches_a_replay_of_the_log() {
    let lines: &[u8] = b"a\r\nb\r\nc\r\nd\r\ne";
    let alternate: &[u8] = b"\x1b[?1049hx\r\ny\x1b[2;3H";
    let case = |log, from, to, history, in_place| ResizeCase {
        log,
        from,
        to,
        history,
        in_place,
    };
    let cases = [
        case(lines, (10, 5), (10, 2), 0, true),
        case(lines, (10, 2), (10, 5), 0, false),
        case(lines, (10, 2), (10, 5), 100, true),
        case(lines, (10, 5), (8, 5), 0, false),
        case(alternate, (10, 2), (10, 6), 0, true),
        case(alternate, (10, 6), (10, 2), 0, true),
        case(alternate, (10, 2), (6, 2), 0, true),
        case(alternate, (10, 2), (14, 4), 0, true),
    ];
    for ResizeCase {
        log,
        from,
        to,
        history,
        in_place,
    } in cases
    {
        let mut screen = VtScreen::new(from.0, from.1);
        screen.grid_mut().set_history_limit(history);
        screen.feed(log);
        assert_eq!(
            screen.resize_in_place(to),
            in_place,
            "{from:?} -> {to:?}, history {history}"
        );
        if !in_place {
            assert_eq!(
                grid_size(screen.grid()),
                from,
                "a refused resize leaves the grid"
            );
            continue;
        }
        let replayed = VtScreen::resized_grid(log, &[], from, to, history);
        let grid = screen.grid();
        assert_eq!(grid_rows(grid), grid_rows(&replayed), "{from:?} -> {to:?}");
        assert_eq!(
            (grid.cursor.x, grid.cursor.y, grid.history_len()),
            (replayed.cursor.x, replayed.cursor.y, replayed.history_len()),
            "{from:?} -> {to:?}"
        );
    }
}

fn grid_size(grid: &mpx::vt::Grid) -> (usize, usize) {
    (grid.cols, grid.rows)
}

#[test]
fn output_after_a_resize_is_fed_at_the_new_size() {
    // Cursor addressing below the old height must reach the new rows, as it did on the live pane:
    // replayed at the old size it would clamp onto the last old row.
    let before = b"a\r\nb\r\nc\r\nd\r\ne";
    let after = b"\x1b[5;1Hlast";
    let grid = VtScreen::resized_grid(before, after, (10, 2), (10, 5), 0);
    assert_eq!(grid_rows(&grid), ["a", "b", "c", "d", "last"]);
}

#[test]
fn reverse_index_moves_up_and_scrolls_down_at_the_top_margin() {
    let mut vt = VtScreen::new(10, 3);
    feed(&mut vt, "a\r\nb\r\nc");
    feed(&mut vt, "\x1bM");
    assert_eq!(cursor(&vt).1, 1);
    assert_eq!(row(&vt, 2), "c");

    feed(&mut vt, "\x1b[1;1H\x1bM");
    assert_eq!(cursor(&vt).1, 0);
    assert_eq!(row(&vt, 0), "");
    assert_eq!(row(&vt, 1), "a");
    assert_eq!(row(&vt, 2), "b");
}

#[test]
fn a_resized_grid_keeps_at_most_the_history_it_is_given() {
    let log = b"a\r\nb\r\nc\r\nd\r\ne\r\nf\r\ng";
    let capped = VtScreen::resized_grid(log, &[], (10, 2), (10, 2), 3);
    assert_eq!(capped.history_len(), 3);
    assert_eq!(grid_rows(&capped), ["f", "g"]);
    let all = VtScreen::resized_grid(log, &[], (10, 2), (10, 2), 100);
    assert_eq!(all.history_len(), 5);
}

#[test]
fn growing_after_a_terminal_reset_still_pulls_the_kept_scrollback_back() {
    let log = b"a\r\nb\r\nc\r\nd\x1bc";
    let grid = VtScreen::resized_grid(log, &[], (10, 2), (10, 5), 100);
    assert_eq!(grid_rows(&grid), ["a", "b", "", "", ""]);
    assert_eq!(grid.history_len(), 0);
    assert_eq!(
        grid.cursor.y, 2,
        "the cursor keeps its place below the pulled rows"
    );
}

#[test]
fn decscusr_sets_the_cursor_shape_and_ignores_unknown_shapes() {
    for (input, want) in [
        ("\x1b[6 q", CursorShape::SteadyBar),
        ("\x1b[5 q", CursorShape::BlinkingBar),
        ("\x1b[4 q", CursorShape::SteadyUnderline),
        ("\x1b[2 q", CursorShape::SteadyBlock),
        ("\x1b[6 q\x1b[ q", CursorShape::Default),
        ("\x1b[6 q\x1b[0 q", CursorShape::Default),
        ("\x1b[6 q\x1b[7 q", CursorShape::SteadyBar),
        ("\x1b[6q", CursorShape::Default),
    ] {
        let mut vt = VtScreen::new(20, 5);
        feed(&mut vt, &format!("{input}x"));
        assert_eq!(vt.grid().cursor_shape, want, "{input:?}");
        assert_eq!(row(&vt, 0), "x", "{input:?} prints nothing");
    }
}

#[test]
fn the_cursor_shape_survives_cursor_restore_and_falls_back_on_reset() {
    let mut vt = VtScreen::new(20, 5);
    feed(&mut vt, "\x1b7\x1b[6 q\x1b8");
    assert_eq!(vt.grid().cursor_shape, CursorShape::SteadyBar);
    feed(&mut vt, "\x1bc");
    assert_eq!(vt.grid().cursor_shape, CursorShape::Default);
}

#[test]
fn decstbm_with_a_zero_bottom_means_the_last_row() {
    let mut vt = VtScreen::new(10, 4);
    feed(&mut vt, "\x1b[2;0r");
    assert_eq!(vt.grid().scroll_top, 1);
    assert_eq!(vt.grid().scroll_bottom, 3);
}

#[test]
fn out_of_range_extended_colours_are_ignored() {
    for seq in [
        "\x1b[38;5;300mx",
        "\x1b[38;2;256;0;0mx",
        "\x1b[38:5:300mx",
        "\x1b[38:2::0:300:0mx",
    ] {
        assert_eq!(styles_after(seq)[0].fg, None, "{seq:?}");
    }
    assert_eq!(
        styles_after("\x1b[38;5;255mx")[0].fg,
        Some(Color::Indexed(255))
    );
}

#[test]
fn csi_with_too_many_parameters_is_dropped() {
    let mut vt = VtScreen::new(20, 5);
    feed(&mut vt, "\x1b[3;3H");
    feed(&mut vt, &format!("\x1b[{}H", "1;".repeat(40)));
    assert_eq!(cursor(&vt), (2, 2));
}

#[test]
fn osc_52_clipboard_queries_are_not_forwarded() {
    let mut vt = VtScreen::new(20, 5);
    feed(&mut vt, "\x1b]52;c;?\x07\x1b]52;c;aGk=\x07");
    assert_eq!(vt.take_passthroughs(), vec![b"\x1b]52;c;aGk=\x07".to_vec()]);
}

#[test]
fn an_oversized_dcs_passthrough_is_dropped_whole() {
    let mut vt = VtScreen::new(20, 5);
    feed(
        &mut vt,
        &format!(
            "\x1bPmpx;{}\x1b\\\x1bPmpx;kept\x1b\\",
            "a".repeat(2 * 1024 * 1024)
        ),
    );
    assert_eq!(vt.take_passthroughs(), vec![b"kept".to_vec()]);
}

#[test]
fn the_alternate_screen_keeps_the_primary_rows_and_1049_restores_the_cursor() {
    let mut vt = VtScreen::new(10, 4);
    feed(&mut vt, "one\r\ntwo\x1b[2;2H");
    feed(&mut vt, "\x1b[?1049h");
    assert_eq!(row(&vt, 0), "", "alternate starts blank");
    feed(&mut vt, "\x1b[Halt");
    feed(&mut vt, "\x1b[?1049l");
    assert_eq!((row(&vt, 0), row(&vt, 1)), ("one".into(), "two".into()));
    assert_eq!(cursor(&vt), (1, 1));
}

#[test]
fn modes_47_and_1047_differ_on_whether_the_alternate_rows_survive() {
    let mut vt = VtScreen::new(10, 3);
    feed(&mut vt, "main\x1b[?47h\x1b[Halt\x1b[?47l");
    assert_eq!(row(&vt, 0), "main");
    feed(&mut vt, "\x1b[?47h");
    assert_eq!(row(&vt, 0), "alt", "47 does not clear");
    feed(&mut vt, "\x1b[?1047l\x1b[?1047h");
    assert_eq!(row(&vt, 0), "", "1047 clears the alternate screen");
    feed(&mut vt, "\x1b[?1047l");
    assert_eq!(row(&vt, 0), "main");
}

#[test]
fn mode_1048_saves_and_restores_the_cursor() {
    let mut vt = VtScreen::new(10, 4);
    feed(&mut vt, "\x1b[3;4H\x1b[?1048h\x1b[H\x1b[?1048l");
    assert_eq!(cursor(&vt), (3, 2));
}

#[test]
fn autowrap_off_overwrites_the_last_column() {
    let mut vt = VtScreen::new(5, 2);
    feed(&mut vt, "\x1b[?7labcdefg");
    assert_eq!((row(&vt, 0), row(&vt, 1)), ("abcdg".into(), "".into()));
    feed(&mut vt, "\x1b[?7hxy");
    assert_eq!((row(&vt, 0), row(&vt, 1)), ("abcdx".into(), "y".into()));
}

#[test]
fn origin_mode_addresses_inside_the_scroll_region() {
    let mut vt = VtScreen::new(10, 8);
    feed(&mut vt, "\x1b[3;6r\x1b[?6h");
    assert_eq!(cursor(&vt), (0, 2), "enabling homes into the region");
    feed(&mut vt, "\x1b[2;3H");
    assert_eq!(cursor(&vt), (2, 3));
    feed(&mut vt, "\x1b[99;1H");
    assert_eq!(cursor(&vt), (0, 5), "clamped to the region");
    feed(&mut vt, "\x1b[2d\x1b[6n");
    assert_eq!(cursor(&vt).1, 3);
    assert_eq!(vt.take_responses(), vec![b"\x1b[2;1R".to_vec()]);
    feed(&mut vt, "\x1b[?6l\x1b[2;3H");
    assert_eq!(cursor(&vt), (2, 1));
}

#[test]
fn insert_mode_shifts_the_row_right() {
    let mut vt = VtScreen::new(6, 2);
    feed(&mut vt, "abcd\x1b[1G\x1b[4hXY");
    assert_eq!(row(&vt, 0), "XYabcd");
    feed(&mut vt, "Z");
    assert_eq!(row(&vt, 0), "XYZabc", "the last cell falls off");
    feed(&mut vt, "\x1b[4l\x1b[1GQ");
    assert_eq!(row(&vt, 0), "QYZabc");
}

#[test]
fn blink_conceal_and_strike_are_kept_and_reset() {
    let style = styles_after("\x1b[5ma\x1b[8mb\x1b[9mc\x1b[25md\x1b[28me\x1b[29mf");
    let flags = |i: usize| (style[i].blink, style[i].conceal, style[i].strike);
    assert_eq!(flags(0), (true, false, false));
    assert_eq!(flags(1), (true, true, false));
    assert_eq!(flags(2), (true, true, true));
    assert_eq!(flags(3), (false, true, true));
    assert_eq!(flags(4), (false, false, true));
    assert_eq!(flags(5), (false, false, false));
}

#[test]
fn a_large_packet_matches_small_reads_in_every_terminal_state() {
    let text = (0..500).map(|n| format!("{n:03}\r\n")).collect::<String>();
    let cases: [&[u8]; 12] = [
        b"\x1b[31;42m\x1b[3;1H",
        b"\x1b[3;6r",
        b"\x1b[?1049h",
        b"\x1b[4h",
        b"\x1b]2;partial",
        b"\x1bP+q",
        b"\x1b(0",
        b"\x1b[?7l",
        b"\x1b[69h",
        b"\xf0\x9f",
        b"\x1b[",
        b"partial",
    ];
    for prefix in cases {
        for cols in [2, 3, 19] {
            let mut a = VtScreen::live(cols, 7);
            let mut b = VtScreen::live(cols, 7);
            for screen in [&mut a, &mut b] {
                screen.feed(b"abcdefghij\r\n0123456789\r\n");
                screen.feed(prefix);
            }
            for raw in [
                text.as_bytes(),
                b"A\r\n".repeat(600).as_slice(),
                b"\r\n".repeat(700).as_slice(),
            ] {
                a.feed(raw);
                for part in raw.chunks(11) {
                    b.feed(part);
                }
                for screen in [&mut a, &mut b] {
                    screen.feed(b"\x1b\\\x1b[2b");
                }
                assert_eq!(a.snapshot(), b.snapshot(), "start {prefix:?} cols {cols}");
                assert_eq!(a.grid().cursor, b.grid().cursor);
                assert_eq!(a.last_printed(), b.last_printed());
                assert_eq!(a.grid().rows_scrolled_off(), b.grid().rows_scrolled_off());
                assert_eq!(a.grid_mut().take_scroll(), b.grid_mut().take_scroll());
                for y in 0..7 {
                    for x in 0..cols {
                        assert_eq!(a.grid().get_cell(x, y), b.grid().get_cell(x, y));
                    }
                }
            }
        }
    }
}

fn compare_scrollback(fast: &mut VtScreen, reference: &mut VtScreen) {
    assert_eq!(fast.last_printed(), reference.last_printed());
    assert_eq!(
        fast.grid_mut().take_scroll(),
        reference.grid_mut().take_scroll()
    );
    let (a, b) = (fast.grid(), reference.grid());
    assert_eq!(a.cursor, b.cursor);
    assert_eq!(a.rows_scrolled_off(), b.rows_scrolled_off());
    assert_eq!(a.history_len(), b.history_len());
    assert!(
        a.shell_marks(ShellMark::Prompt)
            .eq(b.shell_marks(ShellMark::Prompt))
    );
    for row in 0..a.history_len() + a.rows {
        assert_eq!(a.line_wrapped(row), b.line_wrapped(row));
        let left = a.line_cells(row).unwrap();
        let right = b.line_cells(row).unwrap();
        assert_eq!(left, right, "line {row}");
        assert!(
            left.iter()
                .zip(right.iter())
                .all(|(x, y)| x.printed_space == y.printed_space),
            "space on line {row}"
        );
    }
}

#[test]
fn bulk_output_preserves_scrollback_limits_spaces_styles_and_prompt_locations() {
    for (height, limit) in [(1, 1), (2, 17), (5, 400), (12, 210)] {
        let mut a = VtScreen::new(32, height);
        let mut b = VtScreen::new(32, height);
        for screen in [&mut a, &mut b] {
            screen.grid_mut().set_history_limit(limit);
            feed(
                screen,
                &"a long wrapped line with mixed 漢字 \x1b[31mfg\x1b[m\r\n".repeat(height),
            );
            feed(screen, "\x1b]133;A\x07prompt ");
        }
        for packet in [
            format!(
                "packet\r\n{}partial\r",
                "a  \r\n\r\n0123456789abcdefghijklmnopqrstuv\r\n".repeat(54)
            ),
            format!("\nfoo\r\n{}end", "left\rright\r\n".repeat(57)),
            format!("next\r\n{}", "\r\n".repeat(350)),
            format!("LAST\r\n{}\r", "xyz\r\n".repeat(150)),
            format!("mid\r\n{}\x1b[2b", "a\r\n".repeat(222)),
        ] {
            feed(&mut a, &packet);
            for part in packet.as_bytes().chunks(13) {
                b.feed(part);
            }
            for screen in [&mut a, &mut b] {
                feed(screen, "\x1b[3b");
            }
            compare_scrollback(&mut a, &mut b);
        }
        for screen in [&mut a, &mut b] {
            screen.grid_mut().resize(32, height + 8);
        }
        compare_scrollback(&mut a, &mut b);
    }
}

#[test]
fn reads_may_split_a_line_before_either_byte_of_crlf() {
    let data = "x\r\n\r\nab  \r\n".repeat(600);
    for history in [0, 500] {
        for packet in [512, 1024, 4096] {
            let mut a = VtScreen::new(7, 4);
            let mut b = VtScreen::new(7, 4);
            for screen in [&mut a, &mut b] {
                screen.grid_mut().set_history_limit(history);
            }
            for bytes in data.as_bytes().chunks(packet) {
                a.feed(bytes);
                for part in bytes.chunks(13) {
                    b.feed(part);
                }
                compare_scrollback(&mut a, &mut b);
            }
        }
    }
}
