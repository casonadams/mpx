use super::*;

#[test]
fn status_follows_focus_and_plain_notifications_reveal_progress_again_on_expiry() {
    use mpx::rex::{CREATOR, workspace::Activity};
    use std::time::{Duration, Instant};
    let mut b = Board::bootstrap(&reply(), None).unwrap();
    let mut a = Activity::default();
    a.sync(&b);
    let t = Instant::now();
    let event = |block: &str, name: &str, data: Value| json!({"block_id":block,"creator_name":CREATOR,"name":name,"payload":data});
    let progress = event(
        "block:B",
        "progress_report",
        json!({"state":"set","progress":68}),
    );
    a.observe(&b, "other", &progress, t);
    assert_eq!(a.text(&b, t), "");
    a.observe(&b, "session:A", &progress, t);
    assert_eq!(a.text(&b, t), "Working 68%");
    let notice = event(
        "block:A",
        "desktop_notification",
        json!({"title":"Agent","body":"Build\n\u{1b}\u{202e}Finished"}),
    );
    a.observe(&b, "session:A", &notice, t);
    assert_eq!(a.text(&b, t), "notes · Agent · BuildFinished");
    assert!(a.publish(&mut b, t));
    assert_eq!(b.notice.as_ref().unwrap().block, "block:A");
    assert!(!b.notice.as_ref().unwrap().bell);
    assert_eq!(b.reports["block:B"].text, "Working 68%");
    a.observe(&b, "session:A", &notice, t + Duration::from_millis(100));
    assert!(a.publish(&mut b, t + Duration::from_millis(100)));
    assert_eq!(
        b.notice.as_ref().unwrap().until,
        t + Duration::from_millis(4100)
    );
    assert!(a.publish(&mut b, t + Duration::from_secs(5)));
    assert!(b.notice.is_none());
    assert_eq!(b.activity, "Working 68%");
    assert!(a.deadline().is_none());
    a.observe(&b, "session:A", &event("block:A", "bell", json!({})), t);
    assert!(a.publish(&mut b, t));
    assert!(b.notice.as_ref().unwrap().bell);
    assert!(a.publish(&mut b, t + Duration::from_secs(5)));
    let changed = event(
        "block:A",
        "program_status_changed",
        json!({"id":"worker","record":{"state":"blocked","title":"Deploy"}}),
    );
    a.observe(&b, "session:A", &changed, t);
    assert_eq!(a.text(&b, t), "Working 68%");
    b.panes.iter_mut().for_each(|p| p.focused = !p.focused);
    a.sync(&b);
    assert_eq!(a.text(&b, t), "Deploy · Blocked");
    let removed = event(
        "block:A",
        "program_status_removed",
        json!({"ids":["worker"]}),
    );
    a.observe(&b, "session:A", &removed, t);
    assert_eq!(a.text(&b, t), "");
    a.observe(&b, "session:A", &changed, t);
    b.identity.session = "session:B".into();
    a.sync(&b);
    assert_eq!(a.text(&b, t), "");
}

#[test]
fn terminal_view_fits_a_placeholder_then_obeys_only_the_hosts_wrap_width() {
    use mpx::rex::workspace::{Frame, TerminalView};
    let mut view = TerminalView::new(0, 0, 200);
    view.fit(35, 21);
    assert_eq!(view.screen().grid().cols, 35);
    view.apply(Frame::Resize(mpx::rex::layout::TerminalSize {
        cols: 7,
        rows: 4,
        cell: None,
    }));
    view.fit(120, 32);
    assert!(view.apply(Frame::Bytes("\x1b[H123456789\x07\x1b[5n".into())));
    assert!(!view.apply(Frame::Bytes("0".into())));
    let g = view.screen().grid();
    assert_eq!((g.cols, g.rows), (7, 4));
    assert_eq!(g.get_cell(0, 1).unwrap().c, '8');
    assert_eq!(g.get_cell(2, 1).unwrap().c, '0');
}

#[test]
fn native_pointer_uses_bottom_aligned_cells_and_accumulates_partial_wheel_lines() {
    use mpx::rex::workspace::{PointerGrid, Wheel};
    let grid = PointerGrid {
        cells: (80, 24),
        cell_width: 7.5,
        line_height: 18.,
        height: 439.,
    };
    assert_eq!(grid.position(7.51, 24.9), Some((1, 0)));
    assert_eq!(grid.position(15., 25.), Some((2, 1)));
    assert_eq!(grid.position(-8., -4.), Some((0, 0)));
    assert_eq!(grid.position(985., 501.), Some((79, 23)));
    assert_eq!(grid.position(f32::NAN, 0.), None);
    assert_eq!(
        PointerGrid {
            cells: (0, 1),
            ..grid
        }
        .position(0., 0.),
        None
    );
    let mut wheel = Wheel::default();
    assert_eq!(wheel.scroll(0.25), 0);
    assert_eq!(wheel.scroll(1.75), 2);
    assert_eq!(wheel.scroll(0.9), 0);
    assert_eq!(wheel.scroll(-1.25), -1);
    assert_eq!(wheel.scroll(-0.75), -1);
    assert_eq!(wheel.scroll(f32::NAN), 0);
    assert_eq!(wheel.scroll(78.), 8);
}

#[test]
fn legacy_drag_and_button_coordinates_round_trip_with_modifiers_in_the_shared_client() {
    use mpx::keys::{
        MouseButton::*, MouseEvent, MouseEventKind::*, MouseTracking, TermModes, encode_mouse_event,
    };
    let mut modes = TermModes {
        mouse_tracking: MouseTracking::ButtonEvent,
        ..Default::default()
    };
    for kind in [Up(Middle), Down(Right), Drag(Left), ScrollDown] {
        let e = MouseEvent {
            kind,
            column: 155,
            row: 190,
            modifiers: M::ALT | M::CONTROL,
        };
        let Some(Command::Request { payload, .. }) = Command::pointer("s", "b", &modes, e) else {
            panic!()
        };
        let event = &payload["event"];
        let received =
            mpx::rex::input::mouse(&event["payload"], event["type"] == "wheel", &modes).unwrap();
        assert_eq!(
            received,
            encode_mouse_event(&modes, kind, 156, 191, e.modifiers)
        );
    }
    modes.mouse_tracking = MouseTracking::None;
    let e = MouseEvent {
        kind: Down(Left),
        column: 50,
        row: 5,
        modifiers: M::NONE,
    };
    assert!(Command::pointer("s", "b", &modes, e).is_none());
}

#[test]
fn a_phone_and_desktop_with_different_heights_hit_the_same_displayed_cell() {
    use mpx::rex::workspace::{Frame, TerminalView};
    let mut v = TerminalView::new(100, 30, 200);
    v.apply(Frame::Resize(mpx::rex::layout::TerminalSize {
        cols: 39,
        rows: 60,
        cell: None,
    }));
    v.apply(Frame::Bytes("\x1b[58;14HX".into()));
    let tall = v.viewport();
    assert_eq!((tall.first, tall.lines), (30, 60));
    assert_eq!(tall.point(13, 27), Some((13, 57)));
    assert_eq!(v.screen().grid().get_cell(13, 57).unwrap().c, 'X');
    assert_eq!(tall.cursor(13, 57), Some((13, 27)));
    assert_eq!(tall.cursor(0, 29), None);
    assert_eq!(tall.point(39, 12), None);
    v.apply(Frame::Resize(mpx::rex::layout::TerminalSize {
        cols: 83,
        rows: 20,
        cell: None,
    }));
    let short = v.viewport();
    let history = v.screen().grid().history_len();
    assert_eq!((short.first, short.lines), (0, history + 30));
    assert_eq!(short.point(45, 19), Some((45, 19)));
    assert_eq!(short.point(45, 20), None);
    assert_eq!(short.cursor(45, 19), Some((45, 19)));
    v.fit(43, 11);
    assert_eq!(v.viewport().cursor(45, 19), None);
    assert_eq!(v.viewport().cursor(42, 19), Some((42, 10)));
}

#[test]
fn changing_the_active_palette_recolors_already_painted_rows_and_respects_resets() {
    use mpx::rex::workspace::Frame;
    use mpx::vt::{Color, Theme, VtScreen};
    let mut app = app();
    let mut monitor = VtScreen::new(100, 24);
    app.feed(
        "block:B",
        b"text\r\n\x1b[31mred\x1b[m\r\n\x1b[38;2;25;50;75mtrue",
    );
    let x = usize::from(app.screen("block:B").unwrap().1.x);
    let read = |m: &VtScreen, y| m.grid().get_cell(x, y).unwrap().style;
    monitor.feed(&app.frame().unwrap());
    assert_eq!(read(&monitor, 1).fg, Some(Color::Red));
    let t = Theme {
        colors: [Some([99; 3]), Some([34; 3]), None],
        palette: [(1, [200, 20, 30])].into(),
        light: false,
    };
    app.apply("block:B", Frame::Theme(t.into()));
    monitor.feed(&app.frame().unwrap());
    assert_eq!(read(&monitor, 0).fg, Some(Color::Rgb(99, 99, 99)));
    assert_eq!(read(&monitor, 0).bg, Some(Color::Rgb(34, 34, 34)));
    assert_eq!(read(&monitor, 1).fg, Some(Color::Rgb(200, 20, 30)));
    assert_eq!(read(&monitor, 2).fg, Some(Color::Rgb(25, 50, 75)));
    app.feed("block:B", b"\x1b]4;1;#aa6633\x07\x1b]11;#111100\x07");
    monitor.feed(&app.frame().unwrap());
    assert_eq!(read(&monitor, 1).fg, Some(Color::Rgb(170, 102, 51)));
    assert_eq!(read(&monitor, 2).bg, Some(Color::Rgb(17, 17, 0)));
    app.apply("block:B", Frame::Theme(Default::default()));
    monitor.feed(&app.frame().unwrap());
    assert_eq!(read(&monitor, 1).fg, Some(Color::Rgb(170, 102, 51)));
    assert_eq!(read(&monitor, 0).fg, None);
    app.feed("block:B", b"\x1b]104\x07\x1b]111\x07");
    monitor.feed(&app.frame().unwrap());
    assert_eq!(read(&monitor, 1).fg, Some(Color::Red));
    assert_eq!(read(&monitor, 0).bg, None);
}

#[test]
fn a_short_tui_shows_the_bottom_of_the_phone_and_reports_the_cells_it_draws() {
    use mpx::keys::{MouseButton::Left, MouseEvent, MouseEventKind::*};
    use mpx::rex::{layout::TerminalSize, workspace::Frame};
    use mpx::vt::VtScreen;
    let mut app = app();
    let mut display = VtScreen::live(100, 24);
    app.apply(
        "block:B",
        Frame::Resize(TerminalSize {
            cols: 39,
            rows: 60,
            cell: None,
        }),
    );
    app.feed(
        "block:B",
        b"\x1b[1;1Hfirst\x1b[38;1Hmiddle\x1b[58;1Hprompt\x1b[?1000h\x1b[?1006h",
    );
    display.feed(&app.frame().unwrap());
    let grid = display.grid();
    assert!(grid.cursor.visible);
    assert_eq!((grid.cursor.x, grid.cursor.y), (66, 20));
    assert!(grid.line_text(0).unwrap().ends_with("middle"));
    assert!(grid.line_text(20).unwrap().ends_with("prompt"));
    let mouse = |kind, column, modifiers| {
        Event::Mouse(MouseEvent {
            kind,
            column,
            row: 20,
            modifiers,
        })
    };
    assert!(
        matches!(app.event(mouse(Down(Left), 62, M::NONE)),Action::Send(_,Command::Request{payload,..}) if payload["args"]["data"]=="\x1b[<0;3;58M")
    );
    assert!(matches!(
        app.event(mouse(Down(Left), 99, M::NONE)),
        Action::None
    ));
    app.event(mouse(Down(Left), 60, M::SHIFT));
    assert!(matches!(app.event(mouse(Up(Left),65,M::SHIFT)),Action::Yank(t) if t=="prompt"));

    // Stamps must correspond to the source row, not the destination.
    app.feed("block:B", b"\x1b[58;1Hsecond");
    display.feed(&app.frame().unwrap());
    assert!(display.grid().line_text(20).unwrap().ends_with("second"));
    app.feed("block:B", b"\x1b[2;1H");
    display.feed(&app.frame().unwrap());
    assert!(!display.grid().cursor.visible);
    app.apply(
        "block:B",
        Frame::Resize(TerminalSize {
            cols: 39,
            rows: 10,
            cell: None,
        }),
    );
    display.feed(&app.frame().unwrap());
    assert!(matches!(
        app.event(mouse(Down(Left), 62, M::NONE)),
        Action::None
    ));
    assert!(display.grid().line_text(20).unwrap().trim().ends_with('│'));
}

#[test]
fn inactive_tabs_can_report_work_without_getting_a_terminal_or_overwriting_visible_messages() {
    use mpx::rex::{
        CREATOR,
        workspace::{Activity, Progress},
    };
    let mut input = reply();
    let view = &mut input["selected_session"]["view"];
    view["windows"].as_array_mut().unwrap().push(json!({
        "window_id":"window:B","label":"checks","focused_block_id":"block:C",
        "layers":[{"layout":{"rect":[0,0,1,1],"block_id":"block:C"},
            "blocks":[{"block_id":"block:C","label":"tests\n"}]}]
    }));
    let mut b = Board::bootstrap(&input, None).unwrap();
    assert_eq!(b.locations.len(), 3);
    assert_eq!(b.panes.len(), 2);
    assert_eq!(b.locations[2].item.label, "tests");
    let mut a = Activity::default();
    a.sync(&b);
    let t = std::time::Instant::now();
    let event = |name: &str, data: Value| json!({"block_id":"block:C","creator_name":CREATOR,"name":name,"payload":data});
    let blocked = event(
        "program_status_changed",
        json!({"id":"dep","record":{"state":"blocked","title":"check\u{1b}\u{2066}"}}),
    );
    let progress = event("progress_report", json!({"state":"set","progress":45}));
    a.observe(&b, "session:A", &blocked, t);
    a.observe(&b, "session:A", &progress, t);
    a.observe(&b, "session:A", &event("bell", json!({})), t);
    assert!(a.publish(&mut b, t));
    assert!(!a.publish(&mut b, t));
    assert_eq!(b.reports["block:C"].state, Progress::Blocked);
    assert_eq!(b.reports["block:C"].text, "check · Blocked");
    assert!(b.activity.is_empty());
    let view = &mut input["selected_session"]["view"];
    view["active_window_id"] = json!("window:B");
    b = b.with_view(view).unwrap();
    a.sync(&b);
    assert!(a.publish(&mut b, t));
    assert_eq!(b.activity, "Working 45%");
    a.observe(
        &b,
        "session:A",
        &event("program_status_removed", json!({"ids":["dep"]})),
        t,
    );
    assert!(a.publish(&mut b, t));
    assert_eq!(b.reports["block:C"].state, Progress::Working);
    a.observe(&b, "session:A", &event("child_exited", json!({})), t);
    assert!(a.publish(&mut b, t));
    assert!(b.reports.is_empty());
    a.sync(&b);
    assert!(!a.publish(&mut b, t));
    a.observe(&b, "session:A", &blocked, t);
    a.publish(&mut b, t);
    assert_eq!(b.reports["block:C"].state, Progress::Blocked);
    b.identity.instance = "restarted".into();
    assert!(a.publish(&mut b, t));
    assert!(b.reports.is_empty() && b.activity.is_empty());
}

#[test]
fn a_session_catalog_disallows_ambiguous_pane_ids_in_inactive_tabs() {
    let mut r = reply();
    let windows = r["selected_session"]["view"]["windows"]
        .as_array_mut()
        .unwrap();
    let mut duplicate = windows[0].clone();
    duplicate["window_id"] = json!("window:B");
    windows.push(duplicate);
    assert!(Board::bootstrap(&r, None).is_err());
}

#[test]
fn desktop_commands_still_match_when_the_session_picker_is_full() {
    let mut b = Board::bootstrap(&reply(), None).unwrap();
    b.sessions.extend((0..110).map(|i| Item {
        id: i.to_string(),
        label: format!("run {i}"),
    }));
    assert!(b.commands("").iter().any(|e| e.name == "New window"));
    assert!(b.commands("run 42").is_empty());
}

#[test]
fn desktop_index_uses_server_completions_once_without_exposing_detached_panes() {
    let mut b = Board::bootstrap(&reply(), None).unwrap();
    b.sessions.push(Item {
        id: "session:B".into(),
        label: "ops".into(),
    });
    let mut catalog = mpx::rex::targets::Index::default();
    catalog.add(&reply()["selected_session"]["view"], &[]);
    let background = json!({"session_id":"session:B","label":"ops","active_window_id":"window:B",
        "windows":[{"window_id":"window:B","label":"z","layers":[{"blocks":[{"block_id":"block:C","label":"notes"}]}]},
        {"window_id":"window:C","label":"a"}]});
    catalog.add(
        &background,
        &[json!({"block_id":"block:D","label":"detached"})],
    );
    catalog.add(
        &json!({"session_id":"session:gone","windows":[{"window_id":"window:D"}]}),
        &[],
    );
    let results = catalog
        .search(&json!({"kinds":["window","block"],"prefix":""}), true)
        .unwrap();
    assert!(b.index_targets(&results).unwrap());
    assert!(!b.index_targets(&results).unwrap());
    let (tabs, panes) = b.tabs("session:B");
    assert_eq!(
        tabs.iter().map(|t| t.label.as_str()).collect::<Vec<_>>(),
        ["z", "a"]
    );
    assert_eq!(panes.len(), 1);
    assert_eq!(panes[0].item.id, "block:C");
    assert!(b.tabs("session:gone").0.is_empty());
    assert_eq!(b.focused().unwrap().item.id, "block:B");
    b.windows[0].label = "new title".into();
    assert_eq!(b.tabs("session:A").0[0].label, "new title");
    let mut invalid = results.clone();
    invalid["completions"]
        .as_array_mut()
        .unwrap()
        .extend_from_slice(results["completions"].as_array().unwrap());
    assert!(b.index_targets(&invalid).is_err());
    assert_eq!(b.tabs("session:B").0.len(), 2);
    assert!(b.index_targets(&json!({"completions":[]})).unwrap());
    assert!(b.tabs("session:B").0.is_empty());
}

#[test]
fn program_names_and_folders_follow_the_block_and_expire_when_its_process_leaves() {
    use mpx::rex::{CREATOR, workspace::Activity};
    let mut b = Board::bootstrap(&reply(), None).unwrap();
    let mut a = Activity::default();
    a.sync(&b);
    let now = std::time::Instant::now();
    let event = |foreground: Value| json!({"block_id":"block:B","creator_name":CREATOR,"name":"process_changed","payload":{"foreground":foreground}});
    let vim = event(json!({"name":"\u{1b}nvim","cwd":"/tmp/notes"}));
    a.observe(&b, "other", &vim, now);
    assert!(!a.publish(&mut b, now));
    a.observe(&b, "session:A", &vim, now);
    assert!(a.publish(&mut b, now));
    let p = &b.foreground["block:B"];
    assert_eq!(p.name, "nvim");
    assert_eq!(p.directory, "/tmp/notes");
    assert!(b.activity.is_empty());
    a.observe(
        &b,
        "session:A",
        &event(json!({"name":"sh","cwd":"/tmp/\u{202e}evil"})),
        now,
    );
    assert!(a.publish(&mut b, now));
    assert!(b.foreground["block:B"].directory.is_empty());
    a.observe(&b, "session:A", &event(Value::Null), now);
    assert!(a.publish(&mut b, now));
    assert!(b.foreground.is_empty());
    a.observe(&b, "session:A", &vim, now);
    a.publish(&mut b, now);
    b.identity.instance = "replacement".into();
    assert!(a.publish(&mut b, now));
    assert!(b.foreground.is_empty());
}
