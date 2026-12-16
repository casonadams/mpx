use super::*;

#[test]
fn zoom_covers_the_client_and_invalid_remote_bounds_or_duplicates_are_rejected() {
    let mut r = reply();
    r["selected_session"]["view"]["windows"][0]["zoomed_block_id"] = json!("block:B");
    let b = Board::bootstrap(&r, None).unwrap();
    assert_eq!(b.panes.len(), 1);
    assert_eq!(b.panes[0].rect, [0., 0., 1., 1.]);
    assert!(b.zoomed && b.dividers.is_empty());
    for bad in [
        json!([-0.1, 0, 1, 1]),
        json!([0, 0.5, 1, 1]),
        json!([0, 0, 0, 1]),
        json!([1, 1]),
    ] {
        let mut r = reply();
        r["selected_session"]["view"]["windows"][0]["layers"][0]["layout"]["rect"] = bad;
        assert!(Board::bootstrap(&r, None).is_err())
    }
    let mut r = reply();
    r["selected_session"]["view"]["windows"][0]["layers"][0]["layout"]["split"]["after"]["block_id"] =
        json!("block:A");
    assert!(Board::bootstrap(&r, None).is_err());
    assert_eq!(region([0., 0., 0.6, 1.], 101, 24).width, 60);
    assert_eq!(region([0.6, 0., 0.4, 1.], 101, 24).x, 61);
    assert_eq!(region([0., 0., 1., 1.], 1, 0).height, 0);
    assert_eq!(window("dev")["window_label"], "dev");
    assert_eq!(split("b", true)["direction"], "vertical");
}

#[test]
fn dragging_a_border_sends_one_edit_with_the_final_ratio_and_cancels_if_layout_changes() {
    use mpx::keys::{MouseButton::Left, MouseEvent, MouseEventKind::*};
    let mut a = app();
    let mouse = |kind, column| {
        Event::Mouse(MouseEvent {
            kind,
            column,
            row: 4,
            modifiers: M::NONE,
        })
    };
    assert!(matches!(a.event(mouse(Down(Left), 59)), Action::None));
    assert!(matches!(a.event(mouse(Drag(Left), 71)), Action::None));
    let res = a.event(mouse(Up(Left), 74));
    assert!(
        matches!(res,Action::Send(host,Command::Request{session,method:"session.resize_pane",payload})
        if host=="Local" && session=="session:A" && payload==json!({"direction":"horizontal","ratio":0.75,"before_block_id":"block:A","after_block_id":"block:B"}))
    );
    a.event(mouse(Down(Left), 59));
    let mut board = a.board().clone();
    board.dividers.clear();
    a.view("Local", board, false);
    assert!(matches!(a.event(mouse(Up(Left), 90)), Action::None));
}

#[test]
fn nested_dividers_use_local_bounds_and_clamp_to_visible_panes() {
    let mut d = Board::bootstrap(&reply(), None).unwrap().dividers.remove(0);
    d.horizontal = false;
    d.rect = [0.25, 0.5, 0.75, 0.5];
    assert_eq!(d.line(0.5), [0.25, 0.75, 0.75, 0.]);
    assert_eq!(d.ratio_at(0.5, 0.875), 0.75);
    assert_eq!(d.ratio_at(0.5, 0.), 0.02);
    assert_eq!(d.ratio_at(0.5, f32::NAN), d.ratio);
}

#[test]
fn rearranging_uses_visible_tiles_and_numbered_windows_only() {
    use mpx::rex::workspace::Edit;
    let mut ui = app();
    let command = |ui: &mut App, name: &str| {
        prefix(ui, ':');
        for c in name.chars() {
            key(ui, K::Char(c));
        }
        key(ui, K::Enter)
    };
    let mut b = ui.board().clone();
    b.panes.insert(
        0,
        Pane {
            item: Item {
                id: "floating".into(),
                label: "tools".into(),
            },
            layer: Some(0),
            ..Default::default()
        },
    );
    b.panes.push(Pane {
        item: Item {
            id: "block:C".into(),
            label: "tests".into(),
        },
        ..Default::default()
    });
    ui.view("Local", b.clone(), true);
    for (action, expected) in [
        (prefix(&mut ui, '{'), "block:A"),
        (prefix(&mut ui, '}'), "block:C"),
        (command(&mut ui, "swap-pane -U"), "block:A"),
        (command(&mut ui, "swap-pane -D"), "block:C"),
    ] {
        assert!(
            matches!(action,Action::Send(h,Command::Request{session,method:"session.swap_blocks",payload})
            if h=="Local" && session=="session:A" && payload==json!({"block_id":"block:B","other_block_id":expected}))
        );
    }
    b.panes[2].focused = false;
    b.panes[3].focused = true;
    assert_eq!(b.swap_pane(true), Some(Edit::Swap("block:C", "block:A")));
    b.zoomed = true;
    ui.view("Local", b.clone(), true);
    assert!(matches!(prefix(&mut ui, '{'), Action::None));
    b.zoomed = false;
    b.panes[3].focused = false;
    b.panes[0].focused = true;
    ui.view("Local", b.clone(), true);
    assert!(matches!(prefix(&mut ui, '}'), Action::None));
    b.windows.extend(["B", "C", "D"].map(|i| Item {
        id: format!("window:{i}"),
        label: i.into(),
    }));
    ui.view("Local", b.clone(), true);
    assert_eq!(b.shift_window(false), None);
    assert_eq!(
        b.shift_window(true),
        Some(Edit::MoveWindow("window:A", Some("window:C")))
    );
    assert!(
        matches!(command(&mut ui,"move-window -t 3"),Action::Send(_,Command::Request{method:"session.move_window",payload,..})
        if payload==json!({"window_id":"window:A","before_window_id":"window:D"}))
    );
    assert!(
        matches!(command(&mut ui,"move-window -t 4"),Action::Send(_,Command::Request{method:"session.move_window",payload,..})
        if payload==json!({"window_id":"window:A"}))
    );
    b.active = "window:D".into();
    assert_eq!(
        b.shift_window(false),
        Some(Edit::MoveWindow("window:D", Some("window:C")))
    );
    assert_eq!(b.shift_window(true), None);
    ui.view("Local", b, true);
    for n in ["-t 4", "-t 5", "-t 0", "-t one", "-t"] {
        assert!(matches!(
            command(&mut ui, &format!("move-window {n}")),
            Action::None
        ));
    }
    assert!(ui.notice.contains("1–4"));
}

#[test]
fn resizing_uses_the_nearest_ancestor_on_the_requested_side() {
    use mpx::layout::tree::Side;
    let mut state = reply();
    let layer = &mut state["selected_session"]["view"]["windows"][0]["layers"][0];
    layer["blocks"]
        .as_array_mut()
        .unwrap()
        .push(json!({"block_id":"block:C"}));
    layer["layout"]["split"]["after"] = json!({
        "rect":[0.6,0,0.4,1],
        "split":{"split_id":"split:B","direction":"horizontal","ratio":0.5,
        "before":{"rect":[0.6,0,0.2,1],"block_id":"block:B"},
        "after":{"rect":[0.8,0,0.2,1],"block_id":"block:C"}}
    });
    let b = Board::bootstrap(&state, None).unwrap();
    let inner = b.border(Side::Right).unwrap();
    let outer = b.border(Side::Left).unwrap();
    assert_eq!(inner.id, "split:B");
    assert_eq!(outer.id, "split:A");
    assert!((inner.grow(inner.ratio, 0.05) - 0.625).abs() < 0.0001);
    assert!((outer.grow(outer.ratio, 0.05) - 0.55).abs() < 0.0001);
    assert!(b.border(Side::Up).is_none());
    assert!(b.border(Side::Down).is_none());
    let window = &mut state["selected_session"]["view"]["windows"][0];
    window["focused_block_id"] = json!("block:C");
    let edge = Board::bootstrap(&state, None).unwrap();
    assert_eq!(edge.border(Side::Left).unwrap().id, "split:B");
    assert!(edge.border(Side::Right).is_none());
    let mut clicked = b;
    clicked.preview_focus("block:C");
    assert_eq!(clicked.border(Side::Left).unwrap().id, "split:B");
    assert!(clicked.border(Side::Right).is_none());
    clicked.preview_focus("block:A");
    assert_eq!(clicked.border(Side::Right).unwrap().id, "split:A");
    assert!(clicked.border(Side::Left).is_none());
    state["selected_session"]["view"]["windows"][0]["zoomed_block_id"] = json!("block:C");
    assert!(
        Board::bootstrap(&state, None)
            .unwrap()
            .border(Side::Left)
            .is_none()
    );
}

#[test]
fn resize_keys_accumulate_before_the_next_view_and_stop_after_a_focus_change() {
    fn ratio(action: Action) -> f64 {
        let Action::Send(
            peer,
            Command::Request {
                session,
                method: "session.resize_pane",
                payload,
            },
        ) = action
        else {
            panic!("missing resize: {action:?}")
        };
        assert_eq!(peer, "Local");
        assert_eq!(session, "session:A");
        assert_eq!(payload["before_block_id"], "block:A");
        assert_eq!(payload["after_block_id"], "block:B");
        payload["ratio"].as_f64().unwrap()
    }
    let mut a = app();
    assert!((ratio(prefix(&mut a, 'H')) - 0.55).abs() < 0.001);
    for (mods, expected) in [(M::CONTROL, 0.54), (M::ALT, 0.49)] {
        let result = a.event(Event::Key(KeyEvent::new(K::Left, mods)));
        assert!((ratio(result) - expected).abs() < 0.001);
    }
    let mut r = reply();
    r["selected_session"]["view"]["windows"][0]["focused_block_id"] = json!("block:A");
    a.view("Local", Board::bootstrap(&r, None).unwrap(), false);
    assert!(
        matches!(key(&mut a,K::Char('L')), Action::Write(ref id,ref text) if id=="block:A" && text=="L")
    );
    let run = |a: &mut App, text: &str| {
        prefix(a, ':');
        a.event(Event::Paste(text.into()));
        key(a, K::Enter)
    };
    assert!((ratio(run(&mut a, "resize-pane -R 8")) - 0.68).abs() < 0.001);
    assert!(matches!(run(&mut a, "resize-pane -D"), Action::None));
    assert!(a.notice.contains("divider"));
    assert!(matches!(run(&mut a, "resize-pane -L wrong"), Action::None));
    assert!(a.notice.contains("resize-pane"));
    assert!(
        matches!(run(&mut a,"resize-pane -Z"),Action::Send(_,Command::Request{payload,..}) if payload["block_id"]=="block:A")
    );
}

#[test]
fn selecting_a_floating_pane_targets_it_without_changing_the_tiled_layout() {
    use mpx::layout::tree::Side;
    let mut view = reply();
    let layers = &mut view["selected_session"]["view"]["windows"][0]["layers"];
    layers.as_array_mut().unwrap().push(json!({
        "kind":"floating","layer_id":"popup","blocks":[{"block_id":"front"}],
        "layout":{"block_id":"front","rect":[0.25,0.2,0.5,0.5]}
    }));
    let mut board = Board::bootstrap(&view, None).unwrap();
    board.preview_focus("front");
    assert!(board.layers[0].focused);
    assert!(board.border(Side::Left).is_none());
    assert!(board.swap_pane(true).is_none());
    board.preview_focus("already closed");
    assert_eq!(board.focused().unwrap().item.id, "front");
    board.preview_focus("block:A");
    assert!(!board.layers[0].focused);
    assert_eq!(board.border(Side::Right).unwrap().id, "split:A");
    assert_eq!(board.dividers[0].ratio, 0.6);
}

#[test]
fn a_floating_terminal_covers_the_divider_and_its_resize_handle() {
    use mpx::keys::{MouseButton::Left, MouseEvent, MouseEventKind::*};
    let mut view = reply();
    let layers = &mut view["selected_session"]["view"]["windows"][0]["layers"];
    let layer = json!({"kind":"floating", "layer_id":"layer:first", "blocks":[{"block_id":"front","label":"popup"}],
        "layout":{"block_id":"front","rect":[0.25,0.2,0.5,0.5]}});
    layers.as_array_mut().unwrap().push(layer.clone());
    let mut a = app();
    let board = Board::bootstrap(&view, None).unwrap();
    assert!(a.view("Local", board, true));
    let mouse = |kind, row| {
        Event::Mouse(MouseEvent {
            kind,
            row,
            column: 59,
            modifiers: M::NONE,
        })
    };
    assert!(
        matches!(a.event(mouse(Down(Left),8)),Action::Send(_,Command::Request{method:"session.focus_block",payload,..})if payload["block_id"]=="front")
    );
    assert!(matches!(a.event(mouse(Drag(Left), 8)), Action::None));
    assert!(matches!(a.event(mouse(Up(Left), 8)), Action::None));
    assert!(matches!(a.event(mouse(Down(Left), 1)), Action::None));
    assert!(matches!(
        a.event(mouse(Up(Left), 1)),
        Action::Send(
            _,
            Command::Request {
                method: "session.resize_pane",
                ..
            }
        )
    ));
    view["selected_session"]["view"]["windows"][0]["layers"]
        .as_array_mut()
        .unwrap()
        .push(layer);
    assert!(Board::bootstrap(&view, None).is_err());
}

#[test]
fn moving_and_resizing_an_entire_layer_preserves_its_splits_and_stays_inside_the_window() {
    use mpx::rex::workspace::{Edit, palette::Action as Selection};
    let mut view = reply();
    let window = &mut view["selected_session"]["view"]["windows"][0];
    let base = window["layers"][0].clone();
    window["layers"] = json!([
        {"kind":"tiled","blocks":[{"block_id":"tile"}],"layout":{"rect":[0.,0.,1.,1.],"block_id":"tile"}},
        {"kind":"floating","layer_id":"popup","blocks":base["blocks"],"layout":base["layout"]}
    ]);
    window["layers"][1]["layout"]["rect"] = json!([0.1, 0.1, 0.6, 0.5]);
    window["layers"][1]["layout"]["split"]["before"]["rect"] = json!([0.1, 0.1, 0.36, 0.5]);
    window["layers"][1]["layout"]["split"]["after"]["rect"] = json!([0.46, 0.1, 0.24, 0.5]);
    let board = Board::bootstrap(&view, None).unwrap();
    let layer = &board.layers[0];
    assert_eq!(board.panes[0].layer, None);
    assert!(board.panes[1..].iter().all(|p| p.layer == Some(0)));
    assert_eq!(board.dividers[0].layer, Some(0));
    let dragged = layer.drag([1., -1.], false);
    assert_eq!(dragged[1], 0.);
    assert_eq!(&dragged[2..], &layer.rect[2..]);
    assert_eq!(layer.drag([f32::NAN, f32::INFINITY], true), layer.rect);
    assert_eq!(layer.drag([-2., -3.], true), [0.1, 0.1, 0.15, 0.15]);
    for rect in [dragged, layer.drag([2., 3.], true)] {
        let Command::Request {
            method: "session.resize_layer",
            payload,
            ..
        } = Edit::Bounds(&layer.id, rect).command("session:A")
        else {
            panic!()
        };
        assert_eq!(payload["layer_id"], "popup");
        let [x, y, w, h]: [f64; 4] = serde_json::from_value(payload["bounds"].clone()).unwrap();
        assert!(x + w <= 1. && y + h <= 1. && w > 0. && h > 0.);
    }
    for (title, coordinate, expected) in [
        ("move floating layer right", 0, 0.15),
        ("shrink floating", 3, 0.45),
        ("center floating", 1, 0.25),
    ] {
        let row = board.palette(title).remove(0);
        let Selection::Run(op) = row.action else {
            panic!()
        };
        let Command::Request {
            method: "session.resize_layer",
            payload,
            ..
        } = op.command(&board, &row.target).unwrap()
        else {
            panic!()
        };
        assert!((payload["bounds"][coordinate].as_f64().unwrap() - expected).abs() < 0.0001);
    }
}

#[test]
fn minimizing_the_only_floating_pane_clears_its_cells_and_shows_how_to_restore_it() {
    use mpx::vt::VtScreen;
    let mut ui = app();
    let mut screen = VtScreen::live(100, 24);
    ui.feed("block:B", b"previous content");
    screen.feed(&ui.frame().unwrap());
    let mut data = reply();
    let layers = &mut data["selected_session"]["view"]["windows"][0]["layers"];
    *layers = json!([{"kind":"floating", "layer_id":"layer:first",
        "blocks":[{"block_id":"block:B","label":"popup"}],
        "layout":{"block_id":"block:B","rect":[0.2,0.2,0.5,0.6]}}]);
    ui.view("Local", Board::bootstrap(&data, None).unwrap(), true);
    ui.feed("block:B", b"\x1b[2J\x1b[Hnow floating");
    screen.feed(&ui.frame().unwrap());
    assert!(screen.snapshot().contains("now floating"));
    assert!(!screen.snapshot().contains("previous content"));
    data["selected_session"]["view"]["windows"][0]["layers"][0]["state"] = json!("minimized");
    ui.view("Local", Board::bootstrap(&data, None).unwrap(), false);
    screen.feed(&ui.frame().unwrap());
    assert!(screen.snapshot().contains(":restore"));
    assert!(!screen.snapshot().contains("now floating"));
    assert!(!screen.grid().cursor.visible);
    data["selected_session"]["view"]["windows"] = json!([]);
    ui.view("Local", Board::bootstrap(&data, None).unwrap(), false);
    screen.feed(&ui.frame().unwrap());
    assert!(screen.snapshot().contains("No windows"));
    assert!(!screen.snapshot().contains(":restore"));
}
