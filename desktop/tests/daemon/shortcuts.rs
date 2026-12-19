use super::{fixture::*, *};

#[test]
fn existing_paste_chord_override_leaves_other_shortcuts_intact() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("shortcuts.json"),
        r#"{"New tab":"ctrl+shift+v","Split below":"ctrl+alt+f10"}"#,
    )
    .unwrap();
    let mut w = Workspace::at(board(), dir)?;
    w.app.press_key("ctrl+shift+v")?;
    w.request("session.new_window");
    w.app.press_key("ctrl+alt+f10")?;
    assert_eq!(w.request("session.new_split")["direction"], "vertical");
    Ok(())
}

#[test]
fn host_enter_binding_owns_return_until_removed() -> Result<(), String> {
    let mut assigned = board();
    assigned.shortcuts = mpx::rex::workspace::Shortcuts::read(&serde_json::json!({
        "bindings": [{"keys":["enter"],"action":"custom.submit"}]
    }))
    .into();
    let mut w = Workspace::with(assigned)?;
    w.app.wait_for_within("live p1", WAIT)?;
    w.app.press_key("enter")?;
    let commands = w.drain();
    assert!(commands.iter().any(|c| matches!(c,
        Command::Request { method: "client.action", payload, .. } if payload["action"] == "custom.submit"
    )));
    assert!(!commands.iter().any(|c| matches!(
        c,
        Command::Request {
            method: "com.superlogical.terminal.write",
            ..
        }
    )));

    let mut next = board();
    next.panes[0].item.label = "Shell".into();
    w.update(next, "Shell")?;
    w.app.press_key("enter")?;
    let write = w.request("com.superlogical.terminal.write");
    assert_eq!(write["block_id"], "p1");
    assert_eq!(write["args"]["data"], "\r");
    Ok(())
}

#[cfg(target_os = "macos")]
fn menu(app: &Headless, label: &str) -> nsh_core::desktop::MenuAction {
    use nsh_core::{
        Command,
        desktop::{DesktopCommand, MenuItem},
    };
    let items = app
        .screen()
        .commands()
        .iter()
        .rev()
        .find_map(|(_, cmd)| {
            if let Command::Desktop(cmd) = cmd
                && let DesktopCommand::SetMenu(Some(menu)) = &**cmd
            {
                Some(menu)
            } else {
                None
            }
        })
        .expect("the Mac app menu");
    let mut found = None;
    MenuItem::each_action(items, &mut |a| {
        if a.label == label {
            found = Some(a.clone())
        }
    });
    found.unwrap_or_else(|| panic!("missing {label}"))
}

#[test]
#[cfg(target_os = "macos")]
fn mac_menu_pane_and_window_close_are_distinct_and_host_keys_stay_with_the_host()
-> Result<(), String> {
    use mpx::rex::workspace::Shortcuts;
    use nsh_core::{
        EventKind, EventPayload, PayloadValue, ROOT_ID,
        desktop::{MenuRole, Shortcut},
    };
    let mut b = board();
    b.shortcuts = Shortcuts::read(
        &serde_json::json!({"bindings":[{"keys":["cmd+t"],"action":"custom.tab"}]}),
    )
    .into();
    let mut w = Workspace::with(b)?;
    assert_eq!(menu(&w.app, "New Tab").shortcut, None);
    assert_eq!(
        menu(&w.app, "Toggle Activity").shortcut,
        Some(Shortcut::parse("cmd+.", true).unwrap())
    );
    assert_eq!(menu(&w.app, "Dismiss Notice").shortcut, None);
    assert_eq!(menu(&w.app, "Diagnostics…").shortcut, None);
    w.app.press_key("cmd+shift+,")?;
    w.app.wait_for_within("Copy report", WAIT)?;
    w.app.press_key("escape")?;
    w.app.wait_for_gone("Copy report", WAIT)?;
    let window = menu(&w.app, "Close Window");
    assert_eq!(window.role, Some(MenuRole::Close));
    assert_eq!(
        window.shortcut,
        Some(Shortcut::parse("cmd+shift+w", true).unwrap())
    );
    let pane = menu(&w.app, "Close Pane…");
    assert_eq!(pane.shortcut, Some(Shortcut::parse("cmd+w", true).unwrap()));
    w.app.engine().control().dispatch_event(
        ROOT_ID,
        EventKind::Menu,
        EventPayload::Map(vec![("id", PayloadValue::Number(f64::from(pane.id)))]),
    );
    w.app.wait_for_within("Close pane?", WAIT)?;
    assert!(!menu(&w.app, "New Tab").enabled);
    w.app.press_key("escape")?;
    w.app.press_key("cmd+t")?;
    assert_eq!(w.request("client.action")["action"], "custom.tab");
    Ok(())
}

#[cfg(target_os = "macos")]
#[test]
fn mac_line_and_word_shortcuts_send_exactly_one_edit_to_the_focused_terminal() -> Result<(), String>
{
    let mut w = Workspace::with(board())?;
    for (key, expected) in [
        ("cmd+backspace", "\x15"),
        ("cmd+left", "\x01"),
        ("cmd+right", "\x05"),
        ("alt+left", "\x1bb"),
        ("alt+right", "\x1bf"),
    ] {
        w.app.press_key(key)?;
        let cmds = w.drain();
        let writes = cmds
            .iter()
            .filter_map(|c| match c {
                Command::Request {
                    session,
                    method: "com.superlogical.terminal.write",
                    payload,
                } if session == "s1" && payload["block_id"] == "p1" => {
                    payload["args"]["data"].as_str()
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(writes, [expected], "{key} generated {cmds:?}");
    }
    w.updates
        .try_send(Update::Warning("Test notice".into()))
        .unwrap();
    w.app.wait_for_within("Test notice", WAIT)?;
    w.app.press_key("cmd+shift+.")?;
    w.app.wait_for_gone("Test notice", WAIT)?;
    Ok(())
}

#[test]
fn prefix_hint_cancels_on_escape_and_obeys_the_terminal_setting() -> Result<(), String> {
    let mut b = board();
    b.shortcuts = mpx::rex::workspace::Shortcuts::read(&serde_json::json!({"bindings":[
        {"keys":["ctrl+x","g"],"action":"pane.zoom"}
    ]}))
    .into();
    let mut w = Workspace::with(b)?;
    w.app.press_key("ctrl+x")?;
    w.app.wait_for_within("ctrl+x   →   escape   g", WAIT)?;
    w.app.press_key("escape")?;
    w.app.wait_for_gone("ctrl+x   →   escape   g", WAIT)?;
    w.app.press("Settings")?;
    w.app.press("Terminal")?;
    w.app.wheel("Settings content", point(px(0.), px(1250.)))?;
    w.app.press("Show key sequence hints")?;
    w.app.press("Done")?;
    w.app.press_key("ctrl+x")?;
    assert!(!w.app.shows("ctrl+x   →   escape   g"));
    w.app.press_key("g")?;
    assert_eq!(w.request("session.zoom_block")["block_id"], "p1");
    Ok(())
}

#[test]
fn edited_shortcut_updates_menu_and_keyboard_and_reset_restores_the_original() -> Result<(), String>
{
    let mut w = Workspace::with(board())?;
    let shortcut = platform("cmd+shift+l", "ctrl+shift+l");
    w.app.press("Settings")?;
    w.app.press("Shortcuts")?;
    w.app.wait_for_within("Filter shortcuts", WAIT)?;
    w.app.type_text("Filter shortcuts", "New tab")?;
    w.app.press("Edit New tab shortcut")?;
    w.app.wait_for_within("Key combination", WAIT)?;
    w.app.type_text("Key combination", shortcut)?;
    w.app.press("Save shortcut")?;
    w.app.wait_for_gone("Key combination", WAIT)?;
    w.app.press("Done")?;
    w.app.wait_for_gone("Done", WAIT)?;
    #[cfg(target_os = "macos")]
    assert_eq!(
        menu(&w.app, "New Tab").shortcut,
        Some(nsh_core::desktop::Shortcut::parse(shortcut, true).unwrap())
    );
    w.app.press_key(shortcut)?;
    w.request("session.new_window");
    let path = w.dir.path().join("shortcuts.json");
    let saved = || serde_json::from_slice::<Value>(&std::fs::read(&path).unwrap()).unwrap();
    assert!(
        saved()["New tab"]
            .as_str()
            .is_some_and(|s| s.ends_with("+l"))
    );
    w.app.press("Settings")?;
    w.app.press("Shortcuts")?;
    w.app.type_text("Filter shortcuts", "New tab")?;
    w.app.press("Edit New tab shortcut")?;
    w.app.press("Reset to default")?;
    w.app.press("Done")?;
    w.app.press_key(platform("cmd+t", "ctrl+shift+t"))?;
    w.request("session.new_window");
    assert_eq!(saved(), serde_json::json!({}));
    Ok(())
}

#[test]
fn shortcut_editor_rejects_plain_characters_duplicates_and_server_claims() -> Result<(), String> {
    let mut b = board();
    b.shortcuts = mpx::rex::workspace::Shortcuts::read(&serde_json::json!({"bindings":[
        {"keys":["ctrl+shift+b"],"action":"custom.zoom"}
    ]}))
    .into();
    let mut w = Workspace::with(b)?;
    w.app.press("Settings")?;
    w.app.press("Shortcuts")?;
    w.app.wait_for_within("Filter shortcuts", WAIT)?;
    for (key, error) in [
        ("h", "Include a modifier or use a function key."),
        (
            platform("cmd+p", "ctrl+shift+o"),
            "Already assigned to Go to Anything.",
        ),
        ("ctrl+shift+b", "Used by the connected host."),
        (
            platform("cmd+1", "ctrl+shift+1"),
            "Reserved for a system or application command.",
        ),
    ] {
        w.app.press("Edit Change session shortcut")?;
        w.app.wait_for_within("Key combination", WAIT)?;
        w.app.type_text("Key combination", key)?;
        w.app.press("Save shortcut")?;
        w.app.wait_for_within(error, WAIT)?;
        w.app.press_key("escape")?;
        w.app.wait_for_within("Filter shortcuts", WAIT)?;
    }
    w.app.press("Done")?;
    assert!(!w.dir.path().join("shortcuts.json").exists());
    w.app.press_key("ctrl+shift+b")?;
    assert_eq!(w.request("client.action")["action"], "custom.zoom");
    Ok(())
}

#[test]
fn recorded_shortcut_persists_and_yields_to_a_new_hosts_binding() -> Result<(), String> {
    use nsh_core::{EventKind, EventPayload, KeyEvent, keymap::Keystroke};
    let mut w = Workspace::with(board())?;
    w.app.press("Settings")?;
    w.app.press("Shortcuts")?;
    w.app.press("Edit Change session shortcut")?;
    let pad = "Shortcut recorder";
    w.app.wait_for_within(pad, WAIT)?;
    let id = w.app.screen().id(pad)?;
    w.app.press(pad)?;
    let key = "ctrl+alt+f7";
    // Only the Linux driver synthesizes raw transitions for custom views.
    let mut event = KeyEvent::default();
    event.key = "F7".into();
    event.modifiers = Keystroke::parse_with(key, false).unwrap().modifiers;
    w.app
        .engine()
        .control()
        .dispatch_event(id, EventKind::KeyDown, EventPayload::Key(event));
    w.app.wait_for_within(key, WAIT)?;
    w.app.press("Save shortcut")?;
    w.app.press("Done")?;
    let dir = w.dir;
    drop(w.app);
    let mut w = Workspace::at(board(), dir)?;
    w.app.press_key(key)?;
    w.app.wait_for_within("Filter or create a session", WAIT)?;
    w.app.press_key("escape")?;
    let mut host = board();
    host.windows[0].label = "Configured".into();
    host.shortcuts = mpx::rex::workspace::Shortcuts::read(&serde_json::json!({"bindings":[
        {"keys":[key],"action":"custom.hello"}
    ]}))
    .into();
    w.update(host, "Configured")?;
    w.app.press_key(key)?;
    assert_eq!(w.request("client.action")["action"], "custom.hello");
    w.app.press("Settings")?;
    w.app.press("Shortcuts")?;
    w.app.wait_for_within("Host override", WAIT)?;
    Ok(())
}

#[test]
fn recording_shifted_symbols_and_option_characters_uses_the_matching_keys() -> Result<(), String> {
    use nsh_core::{EventKind, EventPayload, KeyEvent, keymap::Keystroke};
    let mut w = Workspace::with(board())?;
    w.app.press("Settings")?;
    w.app.press("Shortcuts")?;
    w.app.press("Edit Change session shortcut")?;
    let pad = "Shortcut recorder";
    w.app.wait_for_within(pad, WAIT)?;
    let id = w.app.screen().id(pad)?;
    w.app.press(pad)?;
    for (key, code, chord) in [
        ("+", "", "ctrl+alt+shift+="),
        ("å", "KeyA", "ctrl+alt+a"),
        ("<", "Comma", "ctrl+alt+shift+,"),
    ] {
        let mut event = KeyEvent::default();
        event.key = key.into();
        event.code = code.into();
        event.modifiers = Keystroke::parse_with(chord, false).unwrap().modifiers;
        w.app
            .engine()
            .control()
            .dispatch_event(id, EventKind::KeyDown, EventPayload::Key(event));
        w.app.wait_for_within(chord, WAIT)?;
    }
    w.app.press("Save shortcut")?;
    w.app.press("Done")?;
    let dir = w.dir;
    drop(w.app);
    let mut w = Workspace::at(board(), dir)?;
    w.app.press_key("ctrl+alt+shift+,")?;
    w.app.wait_for_within("Filter or create a session", WAIT)?;
    Ok(())
}

#[cfg(target_os = "macos")]
#[test]
fn option_as_alt_sends_one_escape_prefix_without_masking_host_bindings() -> Result<(), String> {
    let mut b = board();
    b.shortcuts = mpx::rex::workspace::Shortcuts::read(&serde_json::json!({"bindings":[
        {"keys":["alt+b"],"action":"pane.zoom"}
    ]}))
    .into();
    let mut w = Workspace::with(b)?;
    w.app.press("Settings")?;
    w.app.press("Terminal")?;
    w.app.wheel("Settings content", point(px(0.), px(1500.)))?;
    w.app.press("Option key · Alt")?;
    w.app.press("Done")?;
    for (key, text) in [
        ("alt+d", "\x1bd"),
        ("alt+shift+/", "\x1b?"),
        ("alt+shift+t", "\x1bT"),
        ("alt+2", "\x1b2"),
        ("alt+space", "\x1b "),
    ] {
        w.app.press_key(key)?;
        let writes = w
            .drain()
            .into_iter()
            .filter_map(|c| match c {
                Command::Request {
                    method: "com.superlogical.terminal.write",
                    payload,
                    ..
                } => Some(payload["args"]["data"].clone()),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(writes, [text], "{key}");
    }
    w.app.press_key("alt+b")?;
    assert_eq!(w.request("session.zoom_block")["block_id"], "p1");
    w.app.press("Settings")?;
    w.app.press("Terminal")?;
    w.app.wheel("Settings content", point(px(0.), px(1500.)))?;
    w.app.press("Option key · Special characters")?;
    w.app.press("Done")?;
    w.app.press_key("alt+d")?;
    assert!(!w.drain().iter().any(|c|matches!(c,Command::Request{method:"com.superlogical.terminal.write",payload,..} if payload["args"]["data"]=="\x1bd")));
    Ok(())
}

#[test]
fn named_shortcuts_open_the_same_forms_and_keep_the_session_close_confirmation()
-> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("shortcuts.json"),
        serde_json::json!({
            "Rename tab":"ctrl+alt+f1",
            "Rename pane":"ctrl+alt+f2",
            "Rename session":"ctrl+alt+f3",
            "End session":"ctrl+alt+f4",
            "Change terminal font":"ctrl+alt+f5",
            "Toggle local mouse selection":"ctrl+alt+f6",
        })
        .to_string(),
    )
    .unwrap();
    let mut w = Workspace::at(board(), dir)?;
    for (key, label) in [
        ("ctrl+alt+f1", "Rename tab"),
        ("ctrl+alt+f2", "Rename pane"),
        ("ctrl+alt+f3", "Rename session"),
        ("ctrl+alt+f4", "End session?"),
        ("ctrl+alt+f5", "Search monospaced fonts"),
    ] {
        w.app.press_key(key)?;
        w.app.wait_for_within("Cancel", WAIT)?;
        w.app.wait_for_within(label, WAIT)?;
        w.app.press_key("escape")?;
        w.app.wait_for_gone("Cancel", WAIT)?;
    }
    assert!(!w.drain().iter().any(|c| matches!(
        c,
        Command::Request {
            method: "session.destroy",
            ..
        }
    )));
    w.app.press_key("ctrl+alt+f6")?;
    w.app.press("Command palette")?;
    w.app.type_text("Search commands", "mouse")?;
    w.app
        .wait_for_within("Send mouse input to programs", WAIT)?;
    Ok(())
}
