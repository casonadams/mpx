use super::{fixture::*, *};

#[test]
fn switch_jump_and_commands_have_distinct_targets() -> Result<(), String> {
    let mut w = Workspace::with(board())?;
    w.app.press_key(platform("cmd+k", "ctrl+shift+k"))?;
    w.app.wait_for_within("Filter or create a session", WAIT)?;
    w.app.press_keys(&["n", "i", "g", "h", "enter"])?;
    assert!(
        w.drain()
            .iter()
            .any(|c| matches!(c,Command::Select(id) if id=="s2"))
    );
    w.app.press_key(platform("cmd+p", "ctrl+shift+o"))?;
    w.app.wait_for_within("Go to Anything", WAIT)?;
    w.app.press_keys(&["l", "o", "g", "s", "enter"])?;
    assert_eq!(w.request("session.focus_block")["block_id"], "p2");
    w.app.press_key(platform("cmd+shift+p", "ctrl+shift+p"))?;
    w.app.wait_for_within("Search commands", WAIT)?;
    w.app.press_keys(&["l", "o", "g", "s"])?;
    w.app.wait_for_within("No matches", WAIT)?;
    w.app.press_key("escape")?;
    w.app.press_key(platform("cmd+p", "ctrl+shift+o"))?;
    w.app.press_keys(&["b", "u", "i", "l", "d", "enter"])?;
    assert_eq!(w.request("session.focus_window")["window_id"], "w2");
    Ok(())
}

#[test]
fn session_picker_numbers_follow_filter_then_return_to_tabs() -> Result<(), String> {
    let mut w = Workspace::with(board())?;
    let switch = platform("cmd+k", "ctrl+shift+k");
    let second = platform("cmd+2", "ctrl+shift+2");
    w.app.press_key(switch)?;
    w.app.wait_for_within("Filter or create a session", WAIT)?;
    assert!(pos(&w.app, "Filter or create a session").0 < 170.);
    w.app.press_key(second)?;
    w.app.wait_for_gone("Filter or create a session", WAIT)?;
    let events = w.drain();
    assert!(
        events
            .iter()
            .any(|c| matches!(c,Command::Select(id) if id=="s2"))
    );
    assert!(!events.iter().any(|c| matches!(
        c,
        Command::Request {
            method: "session.focus_window",
            ..
        }
    )));
    w.app.press_key(switch)?;
    w.app.press_keys(&["n", "i", "g"])?;
    w.app.press_key(second)?;
    assert!(!w.drain().iter().any(|c| matches!(c, Command::Select(_))));
    w.app.press_key(platform("cmd+1", "ctrl+shift+1"))?;
    assert!(
        w.drain()
            .iter()
            .any(|c| matches!(c,Command::Select(id) if id=="s2"))
    );
    w.app.press_key(second)?;
    assert_eq!(w.request("session.focus_window")["window_id"], "w2");
    Ok(())
}

#[test]
fn all_hosts_groups_the_current_server_and_respects_the_query() -> Result<(), String> {
    // The only known host is already connected. No external discovery.
    let mut w = Workspace::with(board())?;
    w.app.press_key(platform("cmd+k", "ctrl+shift+k"))?;
    w.app.press_keys(&["n", "i", "g"])?;
    w.app.press("All hosts")?;
    w.app.wait_for_gone("Checking hosts…", WAIT)?;
    w.app.wait_for_gone("All hosts", WAIT)?;
    w.app
        .wait_for_within(platform("⌘1", "Ctrl+Shift+1"), WAIT)?;
    w.app.press_key("enter")?;
    assert!(
        w.drain()
            .iter()
            .any(|c| matches!(c,Command::Select(id) if id=="s2"))
    );
    assert_eq!(w.streams.len(), 2);
    w.app.press("Settings")?;
    w.app.press("Remote Hosts")?;
    w.app.press("Show sessions from all hosts")?;
    w.app.press("Done")?;
    w.app.press_key(platform("cmd+k", "ctrl+shift+k"))?;
    w.app
        .wait_for_within("Find a session by host or name", WAIT)?;
    w.app.wait_for_gone("All hosts", WAIT)?;
    w.app
        .wait_for_within(platform("⌘2", "Ctrl+Shift+2"), WAIT)?;
    w.app.press_key("escape")?;
    assert_eq!(w.streams.len(), 2);
    Ok(())
}

#[test]
fn new_session_command_uses_the_picker_filter_and_can_be_cancelled() -> Result<(), String> {
    let mut w = Workspace::with(board())?;
    w.app.press_key(platform("cmd+k", "ctrl+shift+k"))?;
    w.app.press_keys(&["n", "i", "g"])?;
    w.app.press_key(platform("cmd+n", "ctrl+shift+n"))?;
    w.app.wait_for_within("Create session", WAIT)?;
    w.app.press_key("escape")?;
    assert!(
        !w.drain()
            .iter()
            .any(|c| matches!(c, Command::New(_) | Command::Select(_)))
    );
    Ok(())
}

#[test]
fn switcher_prefills_but_never_creates_an_unmatched_session_silently() -> Result<(), String> {
    let mut w = Workspace::with(board())?;
    w.app.press_key(platform("cmd+k", "ctrl+shift+k"))?;
    w.app.press_keys(&["p", "r", "o", "j", "enter"])?;
    w.app.wait_for_within("Create session", WAIT)?;
    assert!(!w.drain().iter().any(|c| matches!(c, Command::New(_))));
    w.app.press_key("enter")?;
    assert!(
        w.drain()
            .iter()
            .any(|c| matches!(c,Command::New(s) if s=="proj"))
    );
    Ok(())
}

#[test]
fn tab_and_pane_navigation_leave_dialog_input_alone() -> Result<(), String> {
    let mut w = Workspace::with(board())?;
    for (key, method) in [
        ("ctrl+tab", "session.focus_next_window"),
        ("ctrl+shift+tab", "session.focus_previous_window"),
        (platform("cmd+]", "ctrl+shift+]"), "session.focus_next_pane"),
        (
            platform("cmd+[", "ctrl+shift+["),
            "session.focus_previous_pane",
        ),
    ] {
        w.app.press_key(key)?;
        assert_eq!(w.request(method)["wrap"], true);
    }
    w.app.press_key(platform("cmd+2", "ctrl+shift+2"))?;
    assert_eq!(w.request("session.focus_window")["window_id"], "w2");
    w.app.press_key("ctrl+shift+down")?;
    assert_eq!(w.request("session.move_window")["window_id"], "w1");
    w.app
        .press_key(platform("cmd+alt+enter", "ctrl+alt+shift+enter"))?;
    assert_eq!(w.request("session.float_block")["block_id"], "p1");
    w.app.press_key(platform("cmd+n", "ctrl+shift+n"))?;
    w.app.wait_for_within("Session name", WAIT)?;
    w.app.press_key(platform("cmd+d", "ctrl+shift+d"))?;
    assert!(!w.drain().iter().any(|c| matches!(
        c,
        Command::Request {
            method: "session.new_split",
            ..
        }
    )));
    w.app.press_key("escape")?;
    Ok(())
}

#[test]
fn filter_tabs_returns_to_the_terminal_and_selects_by_id() -> Result<(), String> {
    let mut w = Workspace::with(board())?;
    let filter = platform("cmd+alt+f", "ctrl+alt+f");
    w.app.press_key(filter)?;
    w.app.wait_for_within("Filter tabs", WAIT)?;
    w.app.press_keys(&["b", "u", "i"])?;
    w.app.wait_for_gone("Editor", WAIT)?;
    assert!(w.app.shows("Build"));
    w.app.press_key("enter")?;
    assert_eq!(w.request("session.focus_window")["window_id"], "w2");
    w.app.wait_for_within("Editor", WAIT)?;
    w.app.press_key(filter)?;
    w.app.press_keys(&["x", "escape"])?;
    w.app.wait_for_gone("Clear filter", WAIT)?;
    w.app.wait_for_within("Build", WAIT)?;
    w.app.press_key(platform("cmd+d", "ctrl+shift+d"))?;
    assert_eq!(w.request("session.new_split")["anchor_id"], "p1");
    Ok(())
}

#[test]
fn jump_to_a_pane_in_an_inactive_tab_never_subscribes_until_it_appears() -> Result<(), String> {
    let mut w = Workspace::with(working())?;
    w.app.press_key(platform("cmd+p", "ctrl+shift+o"))?;
    w.app.wait_for_within("Runner  ·  Build", WAIT)?;
    w.app.press_keys(&["r", "u", "n", "enter"])?;
    assert_eq!(w.request("session.focus_block")["block_id"], "p3");
    assert_eq!(w.streams.len(), 2);
    Ok(())
}

#[test]
fn navigation_waits_for_the_right_session_and_skips_a_closed_pane() -> Result<(), String> {
    let mut w = Workspace::with(board())?;
    let mut logs = board();
    logs.preview_focus("p2");
    logs.panes[1].item.label = "Deploy".into();
    w.update(logs.clone(), "Deploy")?;
    let back = platform("cmd+alt+[", "ctrl+alt+[");
    let forward = platform("cmd+alt+]", "ctrl+alt+]");
    w.app.press_key(back)?;
    assert_eq!(w.request("session.focus_block")["block_id"], "p1");
    w.update(board(), "Logs")?;
    w.app.press_key(forward)?;
    assert_eq!(w.request("session.focus_block")["block_id"], "p2");
    w.update(logs, "Deploy")?;
    let mut night = board();
    night.identity.session = "s2".into();
    night.panes[0].item = item("p4", "Watch");
    night.panes[1].item = item("p5", "Prepare");
    w.update(night, "Watch")?;
    w.app.press_key(back)?;
    let commands = w.drain();
    assert!(
        commands
            .iter()
            .any(|c| matches!(c,Command::Select(s) if s=="s1"))
    );
    assert!(!commands.iter().any(|c| matches!(
        c,
        Command::Request {
            method: "session.focus_block",
            ..
        }
    )));
    w.update(board(), "Logs")?;
    assert_eq!(w.request("session.focus_block")["block_id"], "p2");
    let mut removed = board();
    removed.panes.pop();
    removed.panes[0].item.label = "Only".into();
    w.update(removed, "Only")?;
    w.app.press_key(back)?;
    assert!(!w.drain().iter().any(|c|matches!(c,Command::Request{method:"session.focus_block",payload,..} if payload["block_id"]=="p2")));
    w.invoke("Next session")?;
    assert!(
        w.drain()
            .iter()
            .any(|c| matches!(c,Command::Select(id) if id=="s2"))
    );
    Ok(())
}

#[test]
fn choosing_a_host_only_opens_a_bound_new_session_form() -> Result<(), String> {
    let mut w = Workspace::with(board())?;
    let shortcut = platform("cmd+alt+n", "ctrl+alt+n");
    w.app.press_key(shortcut)?;
    w.app
        .wait_for_within("Choose a host for the new session", WAIT)?;
    w.app.press_keys(&["l", "o", "c", "enter"])?;
    w.app.wait_for_within("Create on Local", WAIT)?;
    w.app.press_key("escape")?;
    assert!(!w.drain().iter().any(|c| matches!(c, Command::New(_))));
    w.app.press_key(shortcut)?;
    w.app.press_key("enter")?;
    w.app.type_text("Session name", "project")?;
    w.app.press("Create session")?;
    assert!(
        w.drain()
            .iter()
            .any(|c| matches!(c,Command::New(s) if s=="project"))
    );
    Ok(())
}

#[test]
fn sidebar_queries_names_across_sessions_without_watching_inactive_panes() -> Result<(), String> {
    let mut w = Workspace::left(indexed())?;
    w.app.wait_for_within("Deploy", WAIT)?;
    w.app.press_key(platform("cmd+alt+f", "ctrl+alt+f"))?;
    w.app.press_keys(&["p", "r", "o", "d"])?;
    w.app.wait_for_gone("Build", WAIT)?;
    assert!(w.app.shows("Deploy"));
    w.app.press_key("enter")?;
    let commands = w.drain();
    assert!(
        commands
            .iter()
            .any(|c| matches!(c,Command::Select(id) if id=="s2"))
    );
    assert!(!commands.iter().any(|c| matches!(
        c,
        Command::Request {
            method: "session.focus_window",
            ..
        }
    )));
    assert_eq!(w.streams.len(), 2);
    w.update(night(), "Staging")?;
    assert!(w.drain().iter().any(|c|matches!(c,Command::Request{session,method:"session.focus_window",payload} if session=="s2"&&payload["window_id"]=="w4")));
    Ok(())
}

#[test]
fn go_to_anything_revalidates_background_tab_and_pane_on_arrival() -> Result<(), String> {
    let mut w = Workspace::with(indexed())?;
    w.app.press_key(platform("cmd+p", "ctrl+shift+o"))?;
    w.app.wait_for_within("Build  ·  night", WAIT)?;
    w.app.press("Production  ·  Deploy  ·  night")?;
    assert!(
        w.drain()
            .iter()
            .any(|c| matches!(c,Command::Select(id) if id=="s2"))
    );
    let mut moved = night();
    moved.locations[0].window = "w3".into();
    w.update(moved, "The selected tab or pane is no longer available.")?;
    assert!(!w.drain().iter().any(|c| matches!(
        c,
        Command::Request {
            method: "session.focus_block",
            ..
        }
    )));
    Ok(())
}

#[test]
fn collapsed_sessions_stay_folded_across_sidebar_changes_and_reveal_matches_for_search()
-> Result<(), String> {
    let mut w = Workspace::left(indexed())?;
    w.app.wait_for_within("Deploy", WAIT)?;
    w.invoke("Collapse other sessions")?;
    w.app.wait_for_gone("Deploy", WAIT)?;
    assert!(w.app.shows("Editor"));
    w.app.press_key(platform("cmd+/", "ctrl+shift+/"))?;
    w.app.press_key(platform("cmd+/", "ctrl+shift+/"))?;
    assert!(!w.app.shows("Deploy"));
    w.app.press_key(platform("cmd+alt+f", "ctrl+alt+f"))?;
    w.app.press_keys(&["p", "r", "o", "d"])?;
    w.app.wait_for_within("Deploy", WAIT)?;
    w.app.press_key("escape")?;
    w.app.wait_for_gone("Deploy", WAIT)?;
    w.invoke("Collapse session")?;
    w.app.wait_for_gone("Editor", WAIT)?;
    w.invoke("Expand session")?;
    w.app.wait_for_within("Editor", WAIT)?;
    assert!(!w.app.shows("Deploy"));
    w.update(night(), "Staging")?;
    w.app.wait_for_within("Deploy", WAIT)?;
    Ok(())
}

#[test]
fn adjacent_transfers_stop_at_the_edge_and_keep_the_original_destination_when_reordered()
-> Result<(), String> {
    let mut next = indexed();
    let mut w = Workspace::left(next.clone())?;
    w.app.press("Command palette")?;
    w.app
        .type_text("Search commands", "Move tab to previous session")?;
    assert!(!w.app.shows("Move tab to previous session"));
    w.app.press_key("escape")?;
    w.app.press("Command palette")?;
    w.app
        .type_text("Search commands", "Move tab to next session")?;
    w.app.wait_for_within("Move tab to next session", WAIT)?;
    next.sessions.insert(1, item("s3", "other"));
    w.update(next, "other")?;
    w.app.press_key("enter")?;
    assert!(w.drain().iter().any(|c| matches!(
        c, Command::Layout{selection, destination, ..}
        if selection.source().id == "w1" && destination == "s2"
    )));
    Ok(())
}
