use super::{fixture::*, *};

#[test]
fn local_directory_picker_creates_a_tab_with_a_literal_working_directory() -> Result<(), String> {
    let mut b = board();
    b.local_listener = Some(Endpoint::Local("memory".into()));
    let mut w = Workspace::with(b)?;
    let path = w.dir.path().join("two words; real");
    w.app.on_pick_paths(vec![path.clone()])?;
    if cfg!(target_os = "macos") {
        w.app.press_key("cmd+shift+g")?;
    } else {
        w.invoke("Go to Directory")?;
    }
    w.app.wait_for_within("Absolute directory path", WAIT)?;
    w.app.type_text("Absolute directory path", "relative")?;
    w.app.press("Open tab")?;
    w.app
        .wait_for_within("Use an absolute directory path on this host.", WAIT)?;
    w.app.press("Choose…")?;
    w.app
        .wait_for_gone("Use an absolute directory path on this host.", WAIT)?;
    w.app.press("Open tab")?;
    let request = w.request("session.new_window");
    assert_eq!(
        request["layout"]["block"]["options"],
        serde_json::json!({"cwd":path})
    );
    assert_eq!(request["window_label"], "two words; real");
    Ok(())
}

#[test]
fn insert_path_quotes_as_one_word_uses_paste_mode_and_closes_on_phone_focus_change()
-> Result<(), String> {
    let mut w = Workspace::with(board())?;
    w.streams[0]
        .try_send(Ok(Frame::Bytes("\r\n\x1b[?2004hpaste ready".into())))
        .unwrap();
    w.app.wait_for_within("paste ready", WAIT)?;
    if cfg!(target_os = "macos") {
        w.app.press_key("cmd+ctrl+i")?;
    } else {
        w.invoke("Insert Path")?;
    }
    let field = "File or folder path";
    w.app.wait_for_within(field, WAIT)?;
    assert!(!w.app.shows("Choose…"));
    w.app.type_text(field, "/tmp/test's $(whoami)")?;
    w.app.press("Insert")?;
    let write = w.request("com.superlogical.terminal.write");
    assert_eq!(
        write["args"]["data"],
        "\x1b[200~'/tmp/test'\\''s $(whoami)'\x1b[201~"
    );
    assert_eq!(write["block_id"], "p1");
    w.invoke("Insert Path")?;
    w.app.wait_for_within(field, WAIT)?;
    w.app.type_text(field, "draft")?;
    let mut b = board();
    b.preview_focus("p2");
    w.updates.try_send(Update::State(Box::new(b))).unwrap();
    w.app.wait_for_gone("Insert Path", WAIT)?;
    assert!(!w.drain().iter().any(|c| matches!(
        c,
        Command::Request {
            method: "com.superlogical.terminal.write",
            ..
        }
    )));
    Ok(())
}

#[test]
fn diagnostics_only_copy_the_visible_summary_without_workspace_details() -> Result<(), String> {
    let mut w = Workspace::with(board())?;
    w.app.wait_for_within("live p1", WAIT)?;
    w.invoke("Diagnostics")?;
    w.app.wait_for_within("Copy report", WAIT)?;
    w.app.press("Copy report")?;
    w.app.wait_until("report", WAIT, |s| {
        s.clipboard().is_some_and(|s| s.contains("2 visible panes"))
    })?;
    let report = w.app.screen().clipboard().unwrap();
    for private in ["live p1", "Neovim", "Editor", "day", "machine"] {
        assert!(!report.contains(private));
    }
    w.app.press("Done")?;
    w.app.wait_for_gone("Copy report", WAIT)?;
    Ok(())
}

fn browsing(
    w: &mut Workspace,
    files: bool,
    path: &str,
) -> tokio::sync::oneshot::Sender<Result<Value, mpx::rex::Error>> {
    w.drain()
        .into_iter()
        .find_map(|command| match command {
            Command::ListDirectory {
                session,
                block,
                path: input,
                files: include,
                reply,
            } => {
                assert_eq!(session, "s1");
                assert_eq!(block, "p1");
                assert_eq!(files, include);
                assert_eq!(path, input);
                Some(reply)
            }
            _ => None,
        })
        .expect("host directory lookup")
}

#[test]
fn folder_picker_filters_bad_names_and_navigates_without_opening_a_tab_until_accepted()
-> Result<(), String> {
    use serde_json::json;
    let mut w = Workspace::with(board())?;
    w.invoke("Go to Directory")?;
    w.app.press("Browse")?;
    browsing(&mut w, false, "")
        .send(Ok(json!({
            "path":"/mnt/work","status":"ok","entries":[
                {"name":"tests"},{"name":"readme","file":true},{"name":".."},{"name":"x/y"},
                {"name":"foo\nbar"},{"name":"src"},{"name":"skip\u{202e}"}
            ]
        })))
        .unwrap();
    w.app.wait_for_within("src", WAIT)?;
    for hidden in ["readme", "..", "x/y", "foo\nbar", "skip\u{202e}"] {
        assert!(!w.app.shows(&format!("text:{hidden}")));
    }
    w.app.press_keys(&["down", "enter"])?;
    browsing(&mut w, false, "/mnt/work/src")
        .send(Ok(json!({
            "path":"/mnt/work/src","status":"ok","entries":[]
        })))
        .unwrap();
    w.app.wait_for_within("Empty folder", WAIT)?;
    assert!(!w.drain().iter().any(|c| matches!(
        c,
        Command::Request {
            method: "session.new_window",
            ..
        }
    )));
    w.app.press("Open tab")?;
    let req = w.request("session.new_window");
    assert_eq!(req["layout"]["block"]["options"]["cwd"], "/mnt/work/src");
    Ok(())
}

#[test]
fn slow_folder_reads_never_replace_newer_input_or_cross_a_focus_change() -> Result<(), String> {
    use serde_json::json;
    let mut w = Workspace::with(board())?;
    w.invoke("Insert Path")?;
    w.app.press("Browse")?;
    let delayed = browsing(&mut w, true, "");
    w.app.wait_for_within("Reading folder…", WAIT)?;
    w.app.type_text("File or folder path", "mine")?;
    let data = json!({"path":"/mnt/work","status":"ok","entries":[{"name":"private"}]});
    delayed.send(Ok(data.clone())).unwrap();
    w.app.wait_for_gone("Reading folder…", WAIT)?;
    assert!(!w.app.shows("private"));
    w.app.press("Insert")?;
    assert_eq!(
        w.request("com.superlogical.terminal.write")["args"]["data"],
        "mine"
    );
    w.invoke("Insert Path")?;
    w.app.press("Browse")?;
    let late = browsing(&mut w, true, "");
    let mut b = board();
    b.preview_focus("p2");
    w.updates.try_send(Update::State(Box::new(b))).unwrap();
    w.app.wait_for_gone("Insert Path", WAIT)?;
    assert!(late.send(Ok(data)).is_err());
    assert!(!w.app.shows("private"));
    Ok(())
}

#[test]
fn failed_folder_lookup_preserves_the_manual_path_and_allows_retrying() -> Result<(), String> {
    use serde_json::json;
    let mut w = Workspace::with(board())?;
    w.invoke("Insert Path")?;
    w.app.type_text("File or folder path", "/mnt")?;
    w.app.press("Browse")?;
    browsing(&mut w, true, "/mnt")
        .send(Ok(json!({"status":"denied"})))
        .unwrap();
    w.app
        .wait_for_within("Permission denied on this host.", WAIT)?;
    w.app.press("Browse")?;
    browsing(&mut w, true, "/mnt")
        .send(Ok(
            json!({"path":"/mnt","status":"ok","entries":[{"name":"alpha","file":true}]}),
        ))
        .unwrap();
    w.app.wait_for_within("alpha", WAIT)?;
    w.app.press("Home")?;
    browsing(&mut w,true,"~").send(Ok(json!({"path":"/home/admin","status":"ok","entries":[{"name":"user notes","file":true}]}))).unwrap();
    w.app.wait_for_within("user notes", WAIT)?;
    w.app.press("user notes")?;
    w.app.press("Insert")?;
    assert_eq!(
        w.request("com.superlogical.terminal.write")["args"]["data"],
        "'/home/admin/user notes'"
    );
    Ok(())
}

#[test]
fn dropping_a_file_reviews_the_target_pane_and_cancels_on_a_phone_focus_change()
-> Result<(), String> {
    let mut w = Workspace::with(board())?;
    let path = w.dir.path().join("two words.txt");
    std::fs::write(&path, "review me").unwrap();
    let uri = mpx::rex::workspace::Link::argument("two words.txt", w.dir.path())
        .unwrap()
        .url()
        .to_string();
    w.app.drop_files("Pane · Logs", vec![uri.clone()])?;
    w.app.wait_for_within("9 bytes", WAIT)?;
    w.app.wait_for_within("Local  ›  day  ›  Logs", WAIT)?;
    assert_eq!(w.request("session.focus_block")["block_id"], "p2");
    w.app.press_key("enter")?;
    w.app.wait_for_within("Upload and insert", WAIT)?;
    w.app.press("Cancel")?;
    w.app.wait_for_gone("Upload and insert", WAIT)?;
    w.app.drop_files("Pane · Logs", vec![uri])?;
    w.app.wait_for_within("9 bytes", WAIT)?;
    let mut next = board();
    next.panes[0].item.label = "Phone".into();
    w.update(next, "Phone")?;
    w.app.wait_for_gone("Upload and insert", WAIT)?;
    assert!(!w.drain().iter().any(|c| matches!(c, Command::Upload(_))));
    Ok(())
}

#[test]
fn a_nonlocal_drop_or_folder_never_starts_an_upload() -> Result<(), String> {
    let mut w = Workspace::with(board())?;
    w.app
        .drop_files("Pane · Logs", vec!["file://example.invalid/file".into()])?;
    w.app
        .wait_for_within("expected a file:/// URL with an absolute UTF-8 path", WAIT)?;
    w.app.press("Cancel")?;
    w.app.on_pick_paths(vec![w.dir.path().to_owned()])?;
    w.invoke("Insert File")?;
    w.app.wait_for_within(
        "Choose regular files. Folders and links cannot be uploaded.",
        WAIT,
    )?;
    w.app.press_key("escape")?;
    assert!(!w.drain().iter().any(|c| matches!(c, Command::Upload(_))));
    Ok(())
}

#[test]
fn recent_insertions_are_opt_in_host_scoped_and_never_submit_on_selection() -> Result<(), String> {
    let mut w = Workspace::with(board())?;
    let settings = |app: &mut Headless| -> Result<(), String> {
        app.press("Settings")?;
        app.press("Terminal")?;
        app.wheel("Settings content", point(px(0.), px(1800.)))?;
        app.press("Show recently used paths")?;
        app.press("Done")
    };
    settings(&mut w.app)?;
    w.invoke("Insert Path")?;
    w.app
        .type_text("File or folder path", "/project/two words")?;
    w.app.press("Insert")?;
    assert_eq!(
        w.request("com.superlogical.terminal.write")["args"]["data"],
        "'/project/two words'"
    );
    let mut next = board();
    next.identity.session = "s2".into();
    next.panes[0].item.label = "Night terminal".into();
    w.update(next.clone(), "Night terminal")?;
    w.invoke("Insert Path")?;
    w.app.wait_for_within("Recent paths", WAIT)?;
    w.app.press("/project/two words")?;
    w.app.wait_for_gone("Recent paths", WAIT)?;
    assert!(!w.drain().iter().any(|c| matches!(
        c,
        Command::Request {
            method: "com.superlogical.terminal.write",
            ..
        }
    )));
    w.app.press("Insert")?;
    assert!(w.drain().iter().any(|c| matches!(c, Command::Request {
        session, method:"com.superlogical.terminal.write",payload
    } if session=="s2" && payload["args"]["data"]=="'/project/two words'")));
    next.identity.host = "remote".into();
    next.panes[0].item.label = "Remote terminal".into();
    w.update(next, "Remote terminal")?;
    w.invoke("Insert Path")?;
    w.app.wait_for_within("File or folder path", WAIT)?;
    assert!(!w.app.shows("Recent paths"));
    w.app.press("Cancel")?;
    settings(&mut w.app)?;
    w.update(board(), "Neovim")?;
    settings(&mut w.app)?;
    w.invoke("Insert Path")?;
    assert!(!w.app.shows("Recent paths"));
    Ok(())
}
