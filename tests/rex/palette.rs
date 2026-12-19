use super::workspace::reply;
use mpx::rex::workspace::{Board, Command, Item};
use serde_json::json;

#[test]
fn forms_refuse_empty_names_and_never_redirect_on_a_new_attachment() {
    use mpx::rex::workspace::Dialog;
    let board = Board::bootstrap(&reply(), None).unwrap();
    let rename = Dialog::RenameWindow.bind(&board).unwrap();
    assert_eq!(rename.name, "editor");
    assert!(rename.submit(&board, "    ").is_err());
    assert!(matches!(rename.submit(&board,"  next ").unwrap(),
        Command::Request{session,method:"session.set_window_label",payload}
        if session=="session:A" && payload==json!({"window_id":"window:A","label":"next"})));
    let close = Dialog::ClosePane.bind(&board).unwrap();
    let mut switched = board.clone();
    switched.panes[0].focused = true;
    switched.panes[1].focused = false;
    assert!(close.submit(&switched, "").is_err());
    let mut reconnected = board.clone();
    reconnected.client = "client:later".into();
    assert!(rename.submit(&reconnected, "other").is_err());
    reconnected.identity.instance = "replacement".into();
    reconnected.client.clone_from(&board.client);
    assert!(rename.submit(&reconnected, "other").is_err());
    let empty = Default::default();
    assert!(Dialog::ClosePane.bind(&empty).is_err());
    assert!(Dialog::NewWindow.bind(&empty).is_err());
    assert!(
        matches!(Dialog::NewSession.bind(&empty).unwrap().submit(&empty, " dev ").unwrap(),Command::New(label) if label=="dev")
    );
}

#[test]
fn context_menu_on_an_inactive_window_is_pinned_and_never_falls_back_to_the_selected_one() {
    use mpx::rex::workspace::Dialog;
    let mut b = Board::bootstrap(&reply(), None).unwrap();
    b.windows.push(Item {
        id: "window:B".into(),
        label: "editor".into(),
    });
    let rename = Dialog::RenameWindow.bind_window(&b, "window:B").unwrap();
    let close = Dialog::CloseWindow.bind_window(&b, "window:B").unwrap();
    assert!(
        matches!(rename.submit(&b,"next").unwrap(),Command::Request{method:"session.set_window_label",payload,..} if payload["window_id"]=="window:B")
    );
    assert!(
        matches!(close.submit(&b,"").unwrap(),Command::Request{method:"session.close_window",payload,..} if payload["window_id"]=="window:B")
    );
    assert!(Dialog::ClosePane.bind_window(&b, "window:B").is_err());
    assert!(Dialog::CloseWindow.bind_window(&b, "missing").is_err());
    let mut switched = b.clone();
    switched.active = "window:B".into();
    assert!(close.submit(&switched, "").is_err());
    b.windows.pop();
    assert!(close.submit(&b, "").is_err());
    assert!(rename.submit(&b, "oops").is_err());
}

#[test]
fn stale_relative_commands_are_not_applied_to_a_displaced_split() {
    use mpx::rex::workspace::palette::Action;
    let board = Board::bootstrap(&reply(), None).unwrap();
    let choice = board.palette("grow pane left").remove(0);
    let Action::Run(op) = choice.action else {
        panic!("expected menu operation")
    };
    let mut changed = board.clone();
    changed.dividers[0].id = "split:B".into();
    assert!(op.command(&changed, &choice.target).is_err());
}

#[test]
fn matching_is_bounded_after_filtering_even_on_servers_with_many_sessions() {
    let mut b = Board::bootstrap(&reply(), None).unwrap();
    b.sessions.extend((1..=300).map(|n| Item {
        id: format!("session:{n}"),
        label: format!("Task {n}"),
    }));
    assert_eq!(b.palette("").len(), 100);
    assert_eq!(b.palette("Session TASK 300")[0].target, "session:300");
    assert_eq!(b.palette("Action Split").len(), 2);
}
