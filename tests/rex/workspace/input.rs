use super::*;

#[test]
fn pane_controls_and_vt_input_are_qualified_by_session_and_selected_host() {
    let mut a = app();
    assert!(
        matches!(prefix(&mut a,'%'),Action::Send(host,Command::Request{session,method:"session.new_split",payload})
        if host=="Local" && session=="session:A" && payload["anchor_id"]=="block:B")
    );
    a.feed("block:B", b"\x1b[?2004h\x1b[?1h");
    assert!(
        matches!(a.event(Event::Paste("λ".into())),Action::Write(id,data) if id=="block:B" && data=="\x1b[200~λ\x1b[201~")
    );
    assert!(matches!(key(&mut a,K::Up),Action::Write(_,data) if data=="\x1bOA"));
    a.peers[0].phase = Phase::Offline("lost".into());
    assert!(matches!(key(&mut a, K::Char('a')), Action::None));
    assert!(matches!(
        a.event(Event::Paste("hello".into())),
        Action::None
    ));
    assert!(matches!(key(&mut a,K::Char('r')),Action::Reconnect(s) if s=="Local"));
}

#[test]
fn queued_typing_preserves_unicode_control_codes_targets_and_boundaries() {
    let input = |sid: &str, block: &str, text: &str| Command::Request {
        session: sid.into(),
        method: "com.superlogical.terminal.write",
        payload: json!({"block_id":block,"args":{"data":text}}),
    };
    let mut first = input("s", "a", "é");
    assert!(first.merge(&input("s", "a", "界\r")));
    assert!(!first.merge(&input("s", "b", "wrong-pane")));
    assert!(!first.merge(&input("x", "a", "wrong-session")));
    assert!(!first.merge(&Command::Refresh));
    assert!(!first.merge(&input("s", "a", &"x".repeat(128 * 1024))));
    let mut other = input("s", "a", "keep options");
    if let Command::Request { payload, .. } = &mut other {
        payload["args"]["extra"] = json!(true);
    }
    assert!(!first.merge(&other));
    assert!(matches!(first, Command::Request{payload,..} if payload["args"]["data"]=="é界\r"));
}

#[test]
fn a_resize_burst_uses_only_the_final_dimensions_on_the_same_target() {
    let resize = |id: &str, columns: u16| Command::Request {
        session: "s".into(),
        method: "com.superlogical.terminal.resize",
        payload: json!({"block_id":id,"args":{"columns":columns,"rows":30}}),
    };
    let mut first = resize("a", 22);
    assert!(first.merge(&resize("a", 97)));
    assert!(!first.merge(&resize("b", 33)));
    let measured = |w: u16| Command::Request {
        session: "s".into(),
        method: "com.superlogical.terminal.resize",
        payload: json!({"block_id":"a","args":{"columns":97,"rows":30,"cell_width_px":w,"cell_height_px":20}}),
    };
    let mut zoom = measured(9);
    assert!(zoom.merge(&measured(12)));
    assert!(
        !zoom.merge(&resize("a", 80)),
        "omitting metrics must not drop a pending pixel change"
    );
    assert!(matches!(zoom, Command::Request{payload,..} if payload["args"]["cell_width_px"]==12));
    let ratio = |id: &str, ratio: f64| Command::Request {
        session: "s".into(),
        method: "session.resize_pane",
        payload: json!({"before_block_id":"a","after_block_id":id,"direction":"horizontal","ratio":ratio}),
    };
    let mut divider = ratio("b", 0.2);
    assert!(!first.merge(&divider));
    assert!(matches!(first, Command::Request{payload,..} if payload["args"]["columns"]==97));
    assert!(divider.merge(&ratio("b", 0.67)));
    assert!(!divider.merge(&ratio("c", 0.26)));
    assert!(matches!(divider, Command::Request{payload,..} if payload["ratio"]==0.67));
}

#[test]
fn server_key_sequences_coexist_with_the_tmux_prefix_and_cancel_on_host_switch() {
    use mpx::rex::workspace::Shortcuts;
    let mut a = app();
    let mut board = a.board().clone();
    board.shortcuts = Shortcuts::read(&json!({"bindings":[
        {"keys":["ctrl+b","g"],"action":"client.key.forward"},
        {"keys":["ctrl+j","g"],"action":"pane.zoom"},
        {"keys":["ctrl+z"],"action":"pane.split","args":{"direction":"left"}}
    ],"actions":[{"name":"toggle","title":"Toggle"}]}))
    .into();
    a.view("Local", board.clone(), true);
    assert!(matches!(
        prefix(&mut a, '%'),
        Action::Send(
            _,
            Command::Request {
                method: "session.new_split",
                ..
            }
        )
    ));
    assert!(
        matches!(prefix(&mut a,'g'),Action::Send(host,Command::Request{session,method:"client.key",payload})
        if host=="Local" && session=="session:A" && payload["block_id"]=="block:B" && payload["prefix"]==json!(["ctrl+b"]) && payload["key"]["key"]=="key_g")
    );
    let event = |c| Event::Key(KeyEvent::new(K::Char(c), M::CONTROL));
    assert!(
        matches!(a.event(event('z')),Action::Send(_,Command::Request{method:"session.new_split",payload,..}) if payload["side"]=="before")
    );
    assert!(matches!(a.event(event('j')), Action::None));
    board.client = "client:second".into();
    a.view("studio", board, true);
    assert!(
        matches!(key(&mut a,K::Char('g')),Action::Write(id,text) if id=="block:B" && text=="g")
    );
    prefix(&mut a, ':');
    for c in "do toggle".chars() {
        key(&mut a, K::Char(c));
    }
    assert!(
        matches!(key(&mut a,K::Enter),Action::Send(host,Command::Request{method:"client.action",payload,..})
        if host=="studio" && payload["origin"]=="palette" && payload["action"]=="toggle")
    );
}

#[test]
fn shortcuts_reject_unavailable_modes_and_expire_incomplete_sequences() {
    use mpx::rex::workspace::{KeyState, Shortcuts, Stroke, stroke_name};
    use std::time::{Duration, Instant};
    let mut board = Board::bootstrap(&reply(), None).unwrap();
    board.shortcuts = Shortcuts::read(&json!({
        "modes":[{"name":"pane","exclusive":true,"timeout_ms":900,"blocked":[["q"]]}],
        "bindings":[
            {"keys":["ctrl+g"],"action":"client.mode.enter","args":{"name":"pane"}},
            {"keys":["ctrl+p"],"action":"client.mode.enter","args":{"name":"unavailable"}},
            {"keys":["j"],"mode":"pane","action":"pane.focus","args":{"direction":"down"}},
            {"keys":["t"],"mode":"pane","action":"client.mode.exit"},
            {"keys":["ctrl+shift+x","k"],"action":"marker","args":{"n":4}},
            {"keys":["ctrl+f1"],"action":"marker","when":"unknown condition"}
        ]
    }))
    .into();
    let mut keys = KeyState::default();
    let now = Instant::now();
    let name = |code, mods| stroke_name(KeyEvent::new(code, mods));
    assert_eq!(name(K::BackTab, M::NONE), "shift+tab");
    assert_eq!(name(K::F(2), M::META), "cmd+f2");
    let prefix = name(K::Char('X'), M::CONTROL);
    assert!(!board.shortcuts.keys(&keys).contains("ctrl+f1"));
    assert!(keys.press(&board, "ctrl+p", false, now).is_err());
    assert!(matches!(
        keys.press(&board, &prefix, false, now).unwrap(),
        Stroke::Consumed
    ));
    assert_eq!(keys.label(), "ctrl+shift+x");
    assert!(board.shortcuts.keys(&keys).contains("k"));
    let later = now + Duration::from_secs(3);
    assert!(matches!(
        keys.press(&board, "k", false, later).unwrap(),
        Stroke::Pass
    ));
    keys.press(&board, &prefix, false, later).unwrap();
    assert!(
        matches!(keys.press(&board,"k",false,later).unwrap(),Stroke::Send(Command::Request{method:"client.action",payload,..}) if payload["action"]=="marker" && payload["args"]["n"]==4)
    );
    keys.press(&board, "ctrl+g", false, later).unwrap();
    assert_eq!(keys.deadline(), Some(later + Duration::from_millis(900)));
    assert_eq!(
        board.shortcuts.keys(&keys).into_iter().collect::<Vec<_>>(),
        ["escape", "j", "q", "t"]
    );
    assert!(
        matches!(keys.press(&board,"j",false,later).unwrap(),Stroke::Send(Command::Request{method:"session.focus_direction",payload,..}) if payload["direction"]=="down")
    );
    keys.press(&board, "t", false, later).unwrap();
    assert!(!keys.active());
    keys.press(&board, "ctrl+g", false, later).unwrap();
    keys.press(&board, "escape", false, later).unwrap();
    assert!(!keys.active());
    assert!(board.configured_action("missing").is_err());
}

#[test]
fn key_releases_only_follow_a_forwarded_key_to_the_same_pane() {
    use mpx::{
        config::ExtendedKeys,
        keys::KeyEventKind::{Press, Release, Repeat},
    };
    let mut config = Config::default();
    config.terminal.extended_keys = ExtendedKeys::On;
    config.terminal.focus_events = true;
    let mut a = App::new(&config, Profiles::default(), (100, 24)).unwrap();
    let first = Board::bootstrap(&reply(), None).unwrap();
    a.view("Local", first.clone(), true);
    for id in ["block:A", "block:B"] {
        a.feed(id, b"\x1b[>3u\x1b[?1004h");
    }
    let left = |kind| Event::Key(KeyEvent::new_with_kind(K::Left, M::CONTROL, kind));
    for (kind, expected) in [
        (Press, "\x1b[1;5D"),
        (Repeat, "\x1b[1;5:2D"),
        (Release, "\x1b[1;5:3D"),
    ] {
        assert!(
            matches!(a.event(left(kind)),Action::Write(id,data) if id=="block:B" && data==expected)
        );
    }
    assert!(matches!(a.event(left(Release)), Action::None));
    a.event(left(Press));
    assert!(
        matches!(a.event(Event::FocusLost),Action::Send(_,Command::Request {method:"block.event", payload, ..}) if payload["event"]["payload"]["action"]=="out")
    );
    assert!(matches!(a.event(left(Release)), Action::None));
    a.event(left(Press));
    let mut next = reply();
    next["selected_session"]["view"]["windows"][0]["focused_block_id"] = json!("block:A");
    a.view("Local", Board::bootstrap(&next, None).unwrap(), false);
    assert!(matches!(a.event(left(Release)), Action::None));

    // An application can turn reporting off while a key is held.
    a.event(left(Press));
    a.feed("block:A", b"\x1b[<u");
    assert!(matches!(a.event(left(Release)), Action::None));
    a.feed("block:A", b"\x1b[>11u");
    let release = |code, mods| Event::Key(KeyEvent::new_with_kind(code, mods, Release));
    assert!(matches!(prefix(&mut a, '%'), Action::Send(..)));
    assert!(matches!(
        a.event(release(K::Char('b'), M::CONTROL)),
        Action::None
    ));
    assert!(matches!(
        a.event(release(K::Char('%'), M::SHIFT)),
        Action::None
    ));
    key(&mut a, K::Char('a'));
    assert!(
        matches!(a.event(release(K::Char('a'),M::NONE)),Action::Write(_,data) if data=="\x1b[97;1:3u")
    );

    let mut off = app();
    off.feed("block:B", b"\x1b[>3u\x1b[?1004h");
    assert!(matches!(off.event(Event::FocusLost), Action::None));
    off.event(left(Press));
    assert!(matches!(off.event(left(Release)), Action::None));
}

#[test]
fn focus_reports_only_follow_transitions_while_requested() {
    use mpx::rex::workspace::FocusReport;
    let mut state = FocusReport::default();
    for (notify, active, action) in [
        (false, false, None),
        (true, false, Some("out")),
        (true, true, Some("in")),
        (true, true, None),
        (false, true, None),
        (true, true, Some("in")),
    ] {
        let message = state.update("session:A", "block:B", notify, active);
        match message {
            Some(Command::Request {
                session,
                method: "block.event",
                payload,
            }) => {
                assert_eq!(session, "session:A");
                assert_eq!(payload["block_id"], "block:B");
                assert_eq!(payload["event"]["type"], "focus");
                assert_eq!(payload["event"]["payload"]["action"].as_str(), action);
            }
            None => assert!(action.is_none()),
            _ => panic!("expected a focus event"),
        }
    }
}
