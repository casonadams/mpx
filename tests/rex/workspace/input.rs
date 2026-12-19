use super::*;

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
