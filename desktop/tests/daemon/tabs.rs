use super::{fixture::*, *};

#[test]
fn a_phone_selecting_a_distant_tab_reveals_it_in_both_tab_layouts() -> Result<(), String> {
    let mut b = board();
    b.windows
        .extend((3..=30).map(|n| item(&format!("w{n}"), &format!("Item {n}"))));
    let mut w = Workspace::left(b.clone())?;
    let visible = |s: &nsh_testing::Screen, label: &str| {
        s.layout(label)
            .ok()
            .flatten()
            .is_some_and(|l| !l.clipped && !l.hidden)
    };
    assert!(!visible(w.app.screen(), "Item 30"));
    b.active = "w30".into();
    w.updates
        .try_send(Update::State(Box::new(b.clone())))
        .unwrap();
    w.app
        .wait_until("vertical reveal", WAIT, |s| visible(s, "Item 30"))?;
    w.app.press_key(platform("cmd+/", "ctrl+shift+/"))?;
    w.app.wait_for_within("Change session", WAIT)?;
    w.app
        .wait_until("horizontal reveal", WAIT, |s| visible(s, "Item 30"))?;
    b.active = "w1".into();
    w.updates.try_send(Update::State(Box::new(b))).unwrap();
    w.app
        .wait_until("back at the start", WAIT, |s| visible(s, "Editor"))?;
    Ok(())
}

#[test]
fn activity_groups_select_by_id_and_retain_only_current_reports() -> Result<(), String> {
    let mut w = Workspace::with(working())?;
    w.app
        .wait_for_within("Tab activity · Approval · Blocked", WAIT)?;
    w.app.wait_for_within("Change session", WAIT)?;
    let terminal = w.app.screen().layout("Active terminal")?.unwrap().bounds;
    w.app.press_key(platform("cmd+.", "ctrl+shift+."))?;
    w.app.wait_for_within("By priority", WAIT)?;
    let popover = w.app.screen().layout("Activity popover")?.unwrap().bounds;
    assert_eq!(
        w.app.screen().layout("Active terminal")?.unwrap().bounds,
        terminal
    );
    assert!(popover.origin.x.0 > terminal.origin.x.0 + terminal.size.width.0 / 2.);
    let y = |name: &str| {
        w.app
            .screen()
            .layout(name)
            .unwrap()
            .unwrap()
            .bounds
            .origin
            .y
            .0
    };
    assert!(y("Approval · Blocked") < y("Tests · Working 30%"));
    w.app.press("By priority")?;
    w.app.wait_for_within("By session", WAIT)?;
    w.app.type_text("Filter activity", "runner")?;
    w.app.wait_for_gone("Tests · Working 30%", WAIT)?;
    w.app.press_key("enter")?;
    assert_eq!(w.request("session.focus_block")["block_id"], "p3");
    w.app.wait_for_gone("Activity popover", WAIT)?;
    w.app.press("Settings")?;
    w.app.press("Notifications")?;
    w.app.press("Show activity on tabs")?;
    w.app.press("Blocked or paused")?;
    w.app.press("Done")?;
    w.app.press("Toggle activity")?;
    w.app.wait_for_within("By session", WAIT)?;
    w.app.wait_for_gone("Approval · Blocked", WAIT)?;
    assert!(w.app.shows("Tests · Working 30%"));
    let mut next = working();
    next.reports.remove("p1");
    w.updates.try_send(Update::State(Box::new(next))).unwrap();
    w.app.wait_for_within("No activity reported", WAIT)?;
    w.app.press("Close activity")?;
    w.app.wait_for_within("Editor", WAIT)?;
    w.app
        .wait_for_gone("Tab activity · Approval · Blocked", WAIT)?;
    w.drain();
    assert_eq!(w.streams.len(), 2);
    Ok(())
}

#[test]
fn program_activity_does_not_take_rows_from_the_terminal() -> Result<(), String> {
    use mpx::rex::workspace::{Progress, Report};

    let mut b = working();
    b.reports.clear();
    let mut w = Workspace::with(b.clone())?;
    w.app.wait_for_within("live p1", WAIT)?;
    let original = w.app.screen().layout("Active terminal")?.unwrap().bounds;
    b.activity = "omp · Done".into();
    b.reports.insert(
        "p1".into(),
        Report {
            state: Progress::Done,
            text: b.activity.clone(),
        },
    );
    b.panes[0].item.label = "Reported pane".into();
    w.update(b, "Reported pane")?;
    assert_eq!(
        w.app.screen().layout("Active terminal")?.unwrap().bounds,
        original
    );
    assert!(!w.app.shows("omp · Done"));
    w.app.press_key(platform("cmd+.", "ctrl+shift+."))?;
    w.app.wait_for_within("omp · Done", WAIT)
}

#[test]
fn a_named_idle_program_appears_in_activity_without_a_tab_badge() -> Result<(), String> {
    use mpx::rex::workspace::{Progress, Report};

    let mut b = working();
    b.reports.clear();
    b.reports.insert(
        "p3".into(),
        Report {
            state: Progress::Idle,
            text: "codex · Idle".into(),
        },
    );
    let mut w = Workspace::with(b)?;
    w.app.press_key(platform("cmd+.", "ctrl+shift+."))?;
    w.app.wait_for_within("codex · Idle", WAIT)?;
    assert!(!w.app.shows("Tab activity · codex · Idle"));
    w.app.press_key("enter")?;
    assert_eq!(w.request("session.focus_block")["block_id"], "p3");
    Ok(())
}

#[test]
fn tab_context_actions_keep_the_focused_terminal_and_use_the_clicked_id() -> Result<(), String> {
    let mut w = Workspace::with(board())?;
    w.app.wait_for_within("live p1", WAIT)?;
    w.app.right_click("Build")?;
    w.app.choose_menu_item("Mute tab")?;
    w.app.wait_for_within("Muted tab", WAIT)?;
    w.app.right_click("Build")?;
    w.app.choose_menu_item("Rename tab…")?;
    w.app.wait_for_within("Rename tab", WAIT)?;
    w.app.press_key("end")?;
    w.app.press_keys(&["backspace"; 5])?;
    w.app.press_keys(&["c", "i"])?;
    w.app.press("Rename")?;
    let sent = w.drain();
    assert!(sent.iter().any(|c|matches!(c,Command::Request{method:"session.set_window_label",payload,..} if payload["window_id"]=="w2" && payload["label"]=="ci")), "{sent:?}");
    assert!(!sent.iter().any(|c| matches!(
        c,
        Command::Request {
            method: "session.focus_window",
            ..
        }
    )));
    w.app.right_click("Build")?;
    w.app.choose_menu_item("Close tab…")?;
    w.app.wait_for_within("Close tab?", WAIT)?;
    assert!(!w.drain().iter().any(|c| matches!(
        c,
        Command::Request {
            method: "session.close_window",
            ..
        }
    )));
    w.app.press("Confirm close tab")?;
    assert_eq!(w.request("session.close_window")["window_id"], "w2");
    assert_eq!(w.streams.len(), 2);
    assert!(w.app.shows("live p1"));
    Ok(())
}

#[test]
fn context_menu_can_jump_to_a_tab_in_another_session_without_opening_a_terminal()
-> Result<(), String> {
    let mut w = Workspace::left(indexed())?;
    w.app.right_click("Deploy")?;
    assert!(w.app.choose_menu_item("Close tab…").is_err());
    w.app.choose_menu_item("Show tab")?;
    assert!(
        w.drain()
            .iter()
            .any(|c| matches!(c,Command::Select(id) if id=="s2"))
    );
    assert_eq!(w.streams.len(), 2);
    Ok(())
}

#[test]
fn a_pane_header_context_menu_targets_the_pane_under_the_pointer() -> Result<(), String> {
    let mut w = Workspace::with(board())?;
    w.app.right_click("Logs")?;
    w.app.choose_menu_item("Split below")?;
    assert_eq!(w.request("session.new_split")["anchor_id"], "p2");
    w.app.press("Pane actions")?;
    w.app.choose_menu_item("Copy block ID")?;
    w.app
        .wait_until("ID of selected pane", WAIT, |s| s.clipboard() == Some("p2"))?;
    Ok(())
}

#[test]
fn generated_tabs_follow_terminal_titles_without_renaming_the_host_or_named_tabs()
-> Result<(), String> {
    let mut b = board();
    b.windows[0] = item("window_a8b70021", "Window a8b70021");
    b.active = b.windows[0].id.clone();
    b.windows[1].label = "Editor".into();
    b.panes[0].item.label = "shell".into();
    let mut w = Workspace::with(b.clone())?;
    w.streams[0]
        .try_send(Ok(Frame::Bytes("\x1b]2;nvim stock.rs\x07".into())))
        .unwrap();
    w.app
        .wait_until("title in both the pane and tab", WAIT, |s| {
            s.texts().iter().filter(|t| **t == "nvim stock.rs").count() == 2
        })?;
    assert!(!w.app.shows("Window a8b70021"));
    w.app.press_key(platform("cmd+p", "ctrl+shift+o"))?;
    w.app.press_keys(&["s", "t", "o", "c", "k", "enter"])?;
    assert_eq!(
        w.request("session.focus_window")["window_id"],
        "window_a8b70021"
    );
    b.windows[0].label = "Named tab".into();
    w.update(b, "Named tab")?;
    w.streams[0]
        .try_send(Ok(Frame::Bytes("\x1b]2;git status\x07".into())))
        .unwrap();
    w.app.wait_for_within("git status", WAIT)?;
    assert!(w.app.shows("Named tab"));
    assert_eq!(w.streams.len(), 2);
    assert!(!w.drain().iter().any(|c| matches!(
        c,
        Command::Request {
            method: "session.set_window_label",
            ..
        }
    )));
    Ok(())
}

#[test]
fn fresh_tabs_are_compact_clickable_and_sidebar_layouts_remain_available() -> Result<(), String> {
    let mut w = Workspace::with(board())?;
    w.app.wait_for_within("Change session", WAIT)?;
    assert!(!w.app.shows("Resize sidebar"));
    assert!(!w.app.shows("Toggle sidebar"));

    let bar = w
        .app
        .screen()
        .layout("id:workspace-toolbar")?
        .unwrap()
        .bounds;
    let tab = w.app.screen().layout("Tab · Editor")?.unwrap().bounds;
    let top = tab.origin.y.0 - bar.origin.y.0;
    let bottom = bar.origin.y.0 + bar.size.height.0 - tab.origin.y.0 - tab.size.height.0;
    assert_eq!(tab.size.height.0, 30.);
    assert!(top >= 3. && bottom >= 3. && (top - bottom).abs() <= 1.);
    w.app.press("Tab actions")?;
    w.app.choose_menu_item("Mute tab")?;
    w.app.wait_for_within("Muted tab", WAIT)?;
    w.app.press("Build")?;
    assert_eq!(w.request("session.focus_window")["window_id"], "w2");

    w.app.press("Settings")?;
    w.app.press("Tab position · Right")?;
    w.app.press("Done")?;
    w.app.wait_for_within("Resize sidebar", WAIT)?;
    let dir = w.dir;
    drop(w.app);
    let mut reopened = Workspace::at(board(), dir)?;
    reopened.app.wait_for_within("Resize sidebar", WAIT)?;
    assert!(!reopened.app.shows("Toggle sidebar"));
    reopened.app.press_key(platform("cmd+/", "ctrl+shift+/"))?;
    reopened.app.wait_for_within("Change session", WAIT)?;
    reopened.app.press_key(platform("cmd+/", "ctrl+shift+/"))?;
    reopened.app.wait_for_within("Resize sidebar", WAIT)?;
    Ok(())
}

#[test]
fn the_top_bar_keeps_the_new_tab_button_above_the_terminal() -> Result<(), String> {
    let mut w = Workspace::with(board())?;
    w.app.wait_for_within("Change session", WAIT)?;
    let bounds = |label| w.app.screen().layout(label).unwrap().unwrap().bounds;
    let bar = bounds("id:workspace-toolbar");
    let terminal = bounds("Active terminal").origin.y.0;
    let button = bounds("New tab");
    assert_eq!(bar.size.height.0, 38.);
    assert!(button.origin.y.0 >= bar.origin.y.0);
    assert!(button.origin.y.0 + button.size.height.0 <= bar.origin.y.0 + bar.size.height.0);
    assert!(bar.origin.y.0 + bar.size.height.0 <= terminal);
    w.app.press("New tab")?;
    w.request("session.new_window");
    Ok(())
}

#[test]
fn new_tab_has_the_same_effect_from_the_toolbar_shortcut_and_palette() -> Result<(), String> {
    let mut w = Workspace::with(board())?;
    w.app.press("New tab")?;
    let created = w.request("session.new_window");
    w.app.press_key(platform("cmd+t", "ctrl+shift+t"))?;
    assert_eq!(created, w.request("session.new_window"));
    w.invoke("New tab")?;
    assert_eq!(created, w.request("session.new_window"));
    w.invoke("New named tab")?;
    w.app.press_keys(&["w", "e", "b", "enter"])?;
    assert_eq!(w.request("session.new_window")["window_label"], "web");
    Ok(())
}

#[test]
fn close_uses_the_tab_only_when_there_is_no_active_pane() -> Result<(), String> {
    let mut b = board();
    b.panes.clear();
    let mut w = Workspace::with(b)?;
    w.app.press_key(platform("cmd+w", "ctrl+shift+w"))?;
    w.app.wait_for_within("Close tab?", WAIT)?;
    w.app.wait_for_within(
        "Close “Editor” on Local? Reopen it within a minute while connected to keep its processes.",
        WAIT,
    )?;
    w.app.press("Close tab")?;
    assert_eq!(w.request("session.close_window")["window_id"], "w1");
    Ok(())
}

#[test]
fn directional_moves_do_not_wrap_and_tab_close_waits_for_confirmation() -> Result<(), String> {
    let mut w = Workspace::with(board())?;
    w.invoke("Move pane left")?;
    assert!(!w.drain().iter().any(|c| matches!(
        c,
        Command::Request {
            method: "session.swap_blocks",
            ..
        }
    )));
    if cfg!(target_os = "macos") {
        w.app.press_key("cmd+alt+shift+right")?;
    } else {
        w.invoke("Move pane right")?;
    }
    let moved = w.request("session.swap_blocks");
    assert_eq!(moved["block_id"], "p1");
    assert_eq!(moved["other_block_id"], "p2");
    w.app.press_key(platform("cmd+alt+w", "ctrl+alt+w"))?;
    w.app.wait_for_within("Close tab?", WAIT)?;
    w.app.press_key("escape")?;
    assert!(!w.drain().iter().any(|c| matches!(
        c,
        Command::Request {
            method: "session.close_window",
            ..
        }
    )));
    w.app.press_key(platform("cmd+r", "ctrl+shift+r"))?;
    assert!(w.drain().iter().any(|c| matches!(c, Command::Refresh)));
    w.invoke("Copy block ID")?;
    w.app.wait_until("only the focused pane id", WAIT, |s| {
        s.clipboard() == Some("p1")
    })?;
    Ok(())
}

#[test]
fn tab_marks_are_local_clear_on_return_and_never_follow_a_reused_label() -> Result<(), String> {
    let mut w = Workspace::with(working())?;
    let unread = platform("cmd+alt+u", "ctrl+alt+u");
    w.app.press_key(unread)?;
    w.app.wait_for_within("Unread tab", WAIT)?;
    w.invoke("Mute tab")?;
    w.app.wait_for_within("Muted tab", WAIT)?;
    w.app
        .wait_for_gone("Tab activity · Tests · Working 30%", WAIT)?;
    let mut next = working();
    next.active = "w2".into();
    next.panes = vec![Pane {
        item: item("p3", "Runner"),
        rect: [0., 0., 1., 1.],
        focused: true,
        ..Default::default()
    }];
    w.update(next, "Runner")?;
    w.app.wait_for_within("Unread tab", WAIT)?;
    w.update(working(), "Neovim")?;
    w.app.wait_for_gone("Unread tab", WAIT)?;
    w.app.press_key(unread)?;
    let mut fresh = working();
    fresh.active = "new".into();
    fresh.windows[0].id = "new".into();
    w.updates.try_send(Update::State(Box::new(fresh))).unwrap();
    w.app.wait_for_gone("Unread tab", WAIT)?;
    w.app.wait_for_gone("Muted tab", WAIT)?;
    Ok(())
}

#[test]
fn minimized_layers_restore_from_the_chosen_corner_without_shrinking_the_terminal()
-> Result<(), String> {
    let mut b = board();
    b.layers.push(mpx::rex::workspace::Layer {
        id: "floating".into(),
        label: "Inspector".into(),
        minimized: true,
        focused: false,
        zoomed: false,
        rect: [0., 0., 0.5, 0.5],
    });
    let mut w = Workspace::with(b)?;
    let label = "Restore Inspector";
    w.app.wait_for_within(label, WAIT)?;
    let first = w.app.screen().layout(label)?.unwrap().bounds.origin;
    let before = w.app.screen().layout("Active terminal")?.unwrap().bounds;
    w.app.press("Settings")?;
    w.app.wheel("Settings content", point(px(0.), px(1400.)))?;
    w.app.press("Minimized panes · ↖")?;
    w.app.press("Done")?;
    let pos = w.app.screen().layout(label)?.unwrap().bounds.origin;
    assert!(pos.x.0 < first.x.0 && pos.y.0 < first.y.0);
    assert_eq!(
        before,
        w.app.screen().layout("Active terminal")?.unwrap().bounds
    );
    w.app.press(label)?;
    assert_eq!(
        w.request("session.set_layer_state"),
        serde_json::json!({"layer_id":"floating","state":"normal","focus":true})
    );
    assert_eq!(w.streams.len(), 2);
    Ok(())
}

#[test]
fn working_directory_follows_the_selected_pane_without_replacing_explicit_names()
-> Result<(), String> {
    use mpx::rex::workspace::Foreground;
    let mut b = board();
    b.panes[0].item.label = "shell".into();
    for (id, name, dir) in [
        ("p1", "vim", "/tmp/work/inventory"),
        ("p2", "sh", "/tmp/services/worker"),
    ] {
        b.foreground.insert(
            id.into(),
            Foreground {
                name: name.into(),
                directory: dir.into(),
            },
        );
    }
    let mut w = Workspace::left(b.clone())?;
    w.app.wait_for_within("…/inventory", WAIT)?;
    assert!(w.app.shows("…/work/inventory"));
    assert!(w.app.shows("vim") && w.app.shows("Editor"));
    assert!(w.app.shows("…/services/worker") && w.app.shows("Logs"));
    b.preview_focus("p2");
    w.update(b.clone(), "…/worker")?;
    assert!(!w.app.shows("text:…/inventory"));
    w.app.press("Settings")?;
    w.app.press("Show working directories")?;
    w.app.press("Done")?;
    w.app.wait_for_gone("…/services/worker", WAIT)?;
    assert!(!w.app.shows("…/work/inventory"));
    assert!(w.app.shows("Editor"));
    assert_eq!(w.streams.len(), 2);
    Ok(())
}

#[test]
fn changes_from_the_phone_expire_group_confirmations_and_move_pickers() -> Result<(), String> {
    let mut b = working();
    let mut w = Workspace::with(b.clone())?;
    w.app.right_click("Editor")?;
    w.app.choose_menu_item("Close other tabs…")?;
    w.app.wait_for_within("Close other tabs?", WAIT)?;
    w.app.press_key("enter")?;
    assert!(w.app.shows("Close other tabs?"));
    b.locations.last_mut().unwrap().item.id = "replacement".into();
    b.windows[1].label = "Changed".into();
    w.update(b.clone(), "Changed")?;
    w.app.press("Confirm close other tabs")?;
    w.app
        .wait_for_within("The layout changed. Choose the action again.", WAIT)?;
    w.app.press_key("escape")?;
    w.invoke("Move pane to tab")?;
    w.app.type_text("Move pane to tab", "chan")?;
    w.app.wait_for_within("1  Changed", WAIT)?;
    b.windows[1].label = "Renamed".into();
    w.update(b, "Renamed")?;
    w.app.press_key("enter")?;
    w.app
        .wait_for_within("The layout changed. Choose the action again.", WAIT)?;
    assert!(
        !w.drain()
            .iter()
            .any(|c| matches!(c, Command::Layout { .. }))
    );
    assert_eq!(w.streams.len(), 2);
    Ok(())
}

#[test]
fn closing_siblings_in_a_pane_menu_is_cancellable() -> Result<(), String> {
    let mut w = Workspace::with(working())?;
    w.app.right_click("Neovim")?;
    w.app.choose_menu_item("Close other panes…")?;
    w.app.wait_for_within("Close other panes?", WAIT)?;
    w.app.press("Cancel")?;
    assert!(
        !w.drain()
            .iter()
            .any(|c| matches!(c, Command::Layout { .. }))
    );
    assert_eq!(w.streams.len(), 2);
    Ok(())
}

#[test]
fn a_notification_floats_without_resizing_or_stealing_focus_and_can_reveal_its_pane()
-> Result<(), String> {
    use mpx::rex::workspace::Notice;
    let mut b = board();
    let mut w = Workspace::with(b.clone())?;
    w.app.wait_for_within("live p1", WAIT)?;
    let original = w.app.screen().layout("Active terminal")?.unwrap().bounds;
    w.drain();
    b.activity = "Logs · Build complete".into();
    b.notice = Some(Notice {
        text: b.activity.clone(),
        bell: false,
        block: "p2".into(),
        until: std::time::Instant::now() + Duration::from_secs(4),
    });
    w.update(b.clone(), "Show reporting pane")?;
    let first = w
        .app
        .screen()
        .layout("Show reporting pane")?
        .unwrap()
        .bounds
        .origin;
    assert_eq!(
        original,
        w.app.screen().layout("Active terminal")?.unwrap().bounds
    );
    assert!(!w.drain().iter().any(|c| matches!(
        c,
        Command::Request {
            method: "session.focus_block" | "com.superlogical.terminal.resize",
            ..
        }
    )));
    w.app.press("Settings")?;
    w.app.press("Notifications")?;
    w.app.press("Notification position · ↙")?;
    w.app.press("Done")?;
    w.app.wait_for_within("Show reporting pane", WAIT)?;
    let moved = w
        .app
        .screen()
        .layout("Show reporting pane")?
        .unwrap()
        .bounds
        .origin;
    assert!(first.x > moved.x && first.y < moved.y);
    w.app.press("Dismiss notification")?;
    w.app.wait_for_gone("Show reporting pane", WAIT)?;
    b.notice.as_mut().unwrap().until += Duration::from_millis(80);
    w.update(b, "Show reporting pane")?;
    w.app.press("Show reporting pane")?;
    w.app.wait_for_gone("Show reporting pane", WAIT)?;
    assert_eq!(w.request("session.focus_block")["block_id"], "p2");
    assert_eq!(w.streams.len(), 2);
    Ok(())
}

#[test]
fn a_muted_tab_keeps_the_terminal_visible_and_suppresses_notifications() -> Result<(), String> {
    use mpx::rex::workspace::Notice;
    let mut b = board();
    let mut w = Workspace::with(b.clone())?;
    w.invoke("Mute tab")?;
    w.app.wait_for_within("Muted tab", WAIT)?;
    b.panes[0].item.label = "Current".into();
    b.activity = "Build complete".into();
    b.notice = Some(Notice {
        block: "p1".into(),
        text: b.activity.clone(),
        bell: false,
        until: std::time::Instant::now() + Duration::from_secs(4),
    });
    w.update(b, "Current")?;
    assert!(w.app.shows("live p1"));
    assert!(!w.app.shows("Dismiss notification"));
    w.invoke("Unmute tab")?;
    w.app.wait_for_within("Build complete", WAIT)?;
    if cfg!(target_os = "macos") {
        w.app.press_key("cmd+shift+.")?;
        w.app.wait_for_gone("Build complete", WAIT)?;
    }
    Ok(())
}

#[test]
fn a_terminal_bell_does_not_open_a_popup_in_an_unmuted_tab() -> Result<(), String> {
    use mpx::rex::workspace::Notice;
    let mut b = board();
    let mut w = Workspace::with(b.clone())?;
    w.app.wait_for_within("live p1", WAIT)?;
    b.panes[0].item.label = "Bell test pane".into();
    b.activity = "Bell".into();
    b.notice = Some(Notice {
        block: "p1".into(),
        text: b.activity.clone(),
        bell: true,
        until: std::time::Instant::now() + Duration::from_secs(4),
    });
    w.update(b, "Bell test pane")?;
    assert!(!w.app.shows("Dismiss notification"));
    Ok(())
}

#[test]
fn generated_titles_can_override_shell_titles_and_leave_explicit_names_alone() -> Result<(), String>
{
    let mut b = board();
    b.panes[0].item.label = "shell".into();
    b.foreground.insert(
        "p1".into(),
        mpx::rex::workspace::Foreground {
            name: "ripgrep".into(),
            directory: "/src".into(),
        },
    );
    let mut w = Workspace::with(b)?;
    w.streams[0]
        .try_send(Ok(Frame::Bytes("\x1b]2;Shell title\x07".into())))
        .unwrap();
    w.app.wait_for_within("Shell title", WAIT)?;
    w.app.press("Settings")?;
    w.app.press("Terminal")?;
    w.app.wheel("Settings content", point(px(0.), px(1800.)))?;
    w.app.press("Prefer generated titles")?;
    w.app.press("Done")?;
    w.app.wait_for_within("ripgrep", WAIT)?;
    assert!(!w.app.shows("Shell title"));
    assert!(w.app.shows("Editor"));
    assert_eq!(w.streams.len(), 2);
    Ok(())
}

#[test]
fn activity_group_commands_reveal_the_list_and_keep_it_visible() -> Result<(), String> {
    let mut w = Workspace::with(working())?;
    w.invoke("Show activity by session")?;
    w.app.wait_for_within("By session", WAIT)?;
    w.app.press_key(platform("cmd+.", "ctrl+shift+."))?;
    w.app.wait_for_gone("Activity popover", WAIT)?;
    w.invoke("Show activity by priority")?;
    w.app.wait_for_within("By priority", WAIT)?;
    w.app.press_keys(&["down", "enter"])?;
    assert_eq!(w.request("session.focus_block")["block_id"], "p1");
    w.app.wait_for_gone("Activity popover", WAIT)?;
    w.app.wait_for_within("Editor", WAIT)?;
    Ok(())
}

#[test]
fn close_options_do_not_end_the_session_when_another_tab_remains() -> Result<(), String> {
    let mut w = Workspace::with(working())?;
    for (limit, seconds) in [("30 s", Some(30_000)), ("Off", None)] {
        w.app.press("Settings")?;
        w.app.type_text("Search settings", "undo close")?;
        w.app.press("Closing last tab · Close session")?;
        w.app.press(&format!("Undo Close · {limit}"))?;
        w.app.press("Done")?;
        w.app.press_key(platform("alt+cmd+w", "ctrl+alt+w"))?;
        let expected = if seconds.is_some() {
            "30 seconds"
        } else {
            "Closing is permanent"
        };
        w.app.wait_until("current undo limit", WAIT, |s| {
            s.texts()
                .iter()
                .any(|t| t.contains(expected) && !t.contains("also closes"))
        })?;
        w.app.press("Confirm close tab")?;
        let p = w.request("session.close_window");
        assert_eq!(p["undoable"], seconds.is_some());
        assert_eq!(p["mpx_undo_ms"].as_u64(), seconds);
        assert_eq!(p["window_id"], "w1");
    }
    Ok(())
}
