use super::workspace::{app, key, prefix};
use mpx::keys::{Event, KeyCode as K, KeyEvent, KeyModifiers as M};
use mpx::rex::{
    tui::{Action, App, Mode},
    workspace::{Command, Item, Shortcuts},
};
use mpx::vt::VtScreen;
use serde_json::json;

fn palette(a: &mut App, query: &str) {
    assert!(matches!(
        a.event(Event::Key(KeyEvent::new(K::Char(' '), M::CONTROL))),
        Action::None
    ));
    assert!(matches!(a.event(Event::Paste(query.into())), Action::None));
}

#[test]
fn search_and_submit_use_the_displayed_selection_despite_concurrent_edits() {
    let mut a = app();
    let mut terminal = VtScreen::live(100, 24);
    terminal.feed(&a.frame().unwrap());
    palette(&mut a, "sPLit");
    key(&mut a, K::Down);
    terminal.feed(&a.frame().unwrap());
    let seen = terminal.snapshot();
    assert!(
        seen.contains("Command palette")
            && seen.contains("Split right")
            && seen.contains("Split below")
    );
    assert!(!seen.contains("End session"));
    let mut b = a.board().clone();
    b.sessions.insert(
        0,
        Item {
            id: "session:B".into(),
            label: "split".into(),
        },
    );
    a.view("Local", b, false);
    terminal.feed(&a.frame().unwrap());
    assert_eq!(seen, terminal.snapshot());
    assert!(
        matches!(key(&mut a,K::Enter),Action::Send(host, Command::Request{session, method:"session.new_split",payload})
        if host=="Local" && session=="session:A" && payload["anchor_id"]=="block:B" && payload["direction"]=="vertical")
    );
    assert_eq!(a.mode, Mode::Normal);
    prefix(&mut a, ':');
    a.event(Event::Paste("palette".into()));
    key(&mut a, K::Enter);
    for c in "Grow pane leftx".chars() {
        key(&mut a, K::Char(c));
    }
    assert!(matches!(key(&mut a, K::Enter), Action::None));
    terminal.feed(&a.frame().unwrap());
    assert!(terminal.snapshot().contains("No matches"));
    key(&mut a, K::Backspace);
    assert!(
        matches!(key(&mut a,K::Enter), Action::Send(_, Command::Request{method:"session.resize_pane", payload,..})
        if (payload["ratio"].as_f64().unwrap() - 0.55).abs() < 0.001)
    );
}

#[test]
fn naming_and_confirmations_are_bound_to_the_original_session_and_pane() {
    let mut a = app();
    palette(&mut a, "Rename pane");
    key(&mut a, K::Enter);
    assert_eq!(a.text, "build");
    a.event(Event::Key(KeyEvent::new(K::Char('u'), M::CONTROL)));
    a.event(Event::Paste("tests".into()));
    assert!(
        matches!(key(&mut a,K::Enter),Action::Send(_, Command::Request{method:"session.set_block_label",payload,..})
        if payload == json!({"block_id":"block:B","label":"tests"}))
    );
    palette(&mut a, "New window");
    key(&mut a, K::Enter);
    a.event(Event::Paste("shells".into()));
    assert!(
        matches!(key(&mut a,K::Enter),Action::Send(_, Command::Request{method:"session.new_window",payload,..})
        if payload["window_label"]=="shells")
    );
    let mut terminal = VtScreen::live(100, 24);
    for c in ['n', 'y'] {
        palette(&mut a, "End session");
        assert!(matches!(key(&mut a, K::Enter), Action::None));
        terminal.feed(&a.frame().unwrap());
        assert!(
            terminal.snapshot().contains("End session “dev” on Local?"),
            "{}",
            terminal.snapshot()
        );
        let action = key(&mut a, K::Char(c));
        terminal.feed(&a.frame().unwrap());
        assert!(!terminal.snapshot().contains("End session"));
        if c == 'y' {
            assert!(
                matches!(action, Action::Send(_, Command::Request{session,method:"session.destroy",payload})
                if session=="session:A" && payload["undoable"]==true)
            );
        } else {
            assert!(matches!(action, Action::None));
        }
    }
    palette(&mut a, "Close pane");
    key(&mut a, K::Enter);
    let mut b = a.board().clone();
    b.panes[0].focused = true;
    b.panes[1].focused = false;
    a.view("Local", b, false);
    assert!(matches!(key(&mut a, K::Char('y')), Action::None));
    assert!(matches!(a.event(Event::Paste("rm\n".into())), Action::None));
    assert!(matches!(key(&mut a, K::Esc), Action::None));
    assert_eq!(a.mode, Mode::Normal);
}

#[test]
fn pane_search_is_local_and_configured_actions_stay_on_the_server() {
    let mut a = app();
    let mut b = a.board().clone();
    b.shortcuts =
        Shortcuts::read(&json!({"actions":[{"name":"demo.run","title":"Compile"}]})).into();
    a.view("Local", b, false);
    palette(&mut a, "server comp");
    assert!(
        matches!(key(&mut a,K::Enter),Action::Send(_, Command::Request{method:"client.action",payload,..})
        if payload["action"]=="demo.run" && payload["origin"]=="palette")
    );
    a.feed("block:B", b"build ok");
    palette(&mut a, "find in scrollback");
    key(&mut a, K::Enter);
    a.event(Event::Paste("build".into()));
    let mut terminal = VtScreen::live(100, 24);
    terminal.feed(&a.frame().unwrap());
    assert!(terminal.snapshot().contains("/build"));
    key(&mut a, K::Esc);
    key(&mut a, K::Esc);
    palette(&mut a, "reopen");
    assert!(matches!(
        key(&mut a, K::Enter),
        Action::Send(_, Command::Undo)
    ));
}

#[test]
fn forms_refuse_empty_names_and_never_redirect_on_a_new_attachment() {
    use mpx::rex::workspace::Dialog;
    let a = app();
    let board = a.board();
    let rename = Dialog::RenameWindow.bind(board).unwrap();
    assert_eq!(rename.name, "editor");
    assert!(rename.submit(board, "    ").is_err());
    assert!(matches!(rename.submit(board,"  next ").unwrap(),
        Command::Request{session,method:"session.set_window_label",payload}
        if session=="session:A" && payload==json!({"window_id":"window:A","label":"next"})));
    let close = Dialog::ClosePane.bind(board).unwrap();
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
    let mut b = app().board().clone();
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
    let a = app();
    let board = a.board();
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
    let mut b = app().board().clone();
    b.sessions.extend((1..=300).map(|n| Item {
        id: format!("session:{n}"),
        label: format!("Task {n}"),
    }));
    assert_eq!(b.palette("").len(), 100);
    assert_eq!(b.palette("Session TASK 300")[0].target, "session:300");
    assert_eq!(b.palette("Action Split").len(), 2);
}
