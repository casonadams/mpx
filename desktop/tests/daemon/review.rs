use super::{fixture::*, *};

#[test]
fn find_tracks_individual_matches_in_a_frozen_terminal_and_returns_to_live_output()
-> Result<(), String> {
    let mut w = Workspace::with(board())?;
    w.streams[0]
        .try_send(Ok(Frame::Bytes("\r\nAlpha hit\r\nbeta hit hit".into())))
        .unwrap();
    w.app.wait_for_within("beta hit hit", WAIT)?;
    w.app.press_key(platform("cmd+f", "ctrl+shift+f"))?;
    w.app.wait_for_within("Find in scrollback", WAIT)?;
    w.app.press_keys(&["h", "i", "t"])?;
    w.app.wait_for_within("3 / 3", WAIT)?;
    w.app.press_key(platform("cmd+g", "ctrl+g"))?;
    w.app.wait_for_within("1 / 3", WAIT)?;
    w.app.press_key(platform("cmd+shift+g", "ctrl+shift+g"))?;
    w.app.wait_for_within("3 / 3", WAIT)?;
    w.app.press("Next match")?;
    w.streams[0]
        .try_send(Ok(Frame::Bytes("\r\nlatest hit".into())))
        .unwrap();
    w.app.wait_for_within("1 / 3", WAIT)?;
    w.app.press("Copy matching line")?;
    w.app.wait_until("first logical line copied", WAIT, |s| {
        s.clipboard() == Some("Alpha hit")
    })?;
    w.app.wait_for_within("latest hit", WAIT)?;
    assert!(!w.drain().iter().any(|c| matches!(
        c,
        Command::Request {
            method: "com.superlogical.terminal.write",
            ..
        }
    )));
    assert_eq!(w.streams.len(), 2);
    Ok(())
}

#[test]
fn copy_mode_selects_with_the_keyboard_and_a_phone_focus_change_closes_review() -> Result<(), String>
{
    let mut w = Workspace::with(board())?;
    w.app.wait_for_within("live p1", WAIT)?;
    let copy = platform("cmd+shift+c", "ctrl+shift+y");
    w.app.press_key(copy)?;
    w.app.wait_for_within("Copy Mode", WAIT)?;
    w.app.press_keys(&["0", "v", "l", "l", "l"])?;
    w.app.wait_for_within("Character selection", WAIT)?;
    w.app.press_key("y")?;
    w.app.wait_until("selected cells copied", WAIT, |s| {
        s.clipboard() == Some("live")
    })?;
    w.app.wait_for_gone("Return to terminal", WAIT)?;
    w.app.press_key(copy)?;
    w.app.press_key("shift+v")?;
    w.app.wait_for_within("Line selection", WAIT)?;
    w.app.press_key("escape")?;
    w.app.wait_for_within("Copy Mode", WAIT)?;
    w.app.press_key("/")?;
    w.app.wait_for_within("Find in scrollback", WAIT)?;
    w.app.press_keys(&["l", "i", "v", "e"])?;
    w.app.wait_for_within("1 / 1", WAIT)?;
    w.app.press_keys(&["enter", "n", "shift+n"])?;
    w.app.wait_for_within("Copy Mode", WAIT)?;
    let mut changed = board();
    changed.preview_focus("p2");
    w.updates
        .try_send(Update::State(Box::new(changed)))
        .unwrap();
    w.app.wait_for_gone("Return to terminal", WAIT)?;
    assert_eq!(w.app.screen().clipboard(), Some("live"));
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
fn till_motions_step_over_the_adjacent_match_and_count_wide_glyphs_once() -> Result<(), String> {
    let mut w = Workspace::with(board())?;
    w.streams[0]
        .try_send(Ok(Frame::Bytes("\r\nabx界xYZxK".into())))
        .unwrap();
    w.app.wait_for_within("xYZxK", WAIT)?;
    let copy = platform("cmd+shift+c", "ctrl+shift+y");
    for (keys, after, expected) in [
        (&["0", "t"][..], &[";", "shift+d"][..], "界xYZxK"),
        (&["0", "2", "t"][..], &["v", "y"][..], "界"),
        (&["shift+4", "shift+t"][..], &[";", "v", "y"][..], "Y"),
        (
            &["shift+4", "shift+t"][..],
            &[";", ";", ",", "v", "y"][..],
            "Z",
        ),
    ] {
        w.app.press_key(copy)?;
        w.app.wait_for_within("Copy Mode", WAIT)?;
        w.app.press_keys(keys)?;
        w.app.wait_for_within(
            if keys.contains(&"t") {
                "Find character"
            } else {
                "Find previous character"
            },
            WAIT,
        )?;
        w.app.press_key("x")?;
        w.app.wait_for_within("Copy Mode", WAIT)?;
        w.app.press_keys(after)?;
        w.app
            .wait_until("till selection", WAIT, |s| s.clipboard() == Some(expected))?;
        w.app.wait_for_gone("Return to terminal", WAIT)?;
    }
    Ok(())
}

#[test]
fn counts_motions_swap_and_character_search_yank_only_the_expected_text() -> Result<(), String> {
    let mut w = Workspace::with(board())?;
    w.streams[0]
        .try_send(Ok(Frame::Bytes("\r\nfox jumps over x".into())))
        .unwrap();
    w.app.wait_for_within("fox jumps over x", WAIT)?;
    let copy = platform("cmd+shift+c", "ctrl+shift+y");
    for (keys, expected) in [
        (&["0", "2", "w", "shift+d"][..], "over x"),
        (&["0", "v", "2", "l", "o", "l", "y"][..], "ox"),
        (&["0", "shift+right", "shift+right", "y"][..], "fox"),
        (&["0", "e", "v", "w", "enter"][..], "x j"),
    ] {
        w.app.press_key(copy)?;
        w.app.wait_for_within("Copy Mode", WAIT)?;
        w.app.press_keys(keys)?;
        w.app
            .wait_until("exact selection", WAIT, |s| s.clipboard() == Some(expected))?;
        w.app.wait_for_gone("Return to terminal", WAIT)?;
    }
    w.app.press_key(copy)?;
    w.app.press_keys(&["0", "f"])?;
    w.app.wait_for_within("Find character", WAIT)?;
    w.app.press_key("x")?;
    w.app.wait_for_within("Copy Mode", WAIT)?;
    w.app.press_keys(&[";", ",", "v", "h", "h", "y"])?;
    w.app.wait_until("repeated character search", WAIT, |s| {
        s.clipboard() == Some("fox")
    })?;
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
fn keyboard_scrolling_tracks_shell_marks_and_new_output_without_adding_streams()
-> Result<(), String> {
    let mut w = Workspace::with(board())?;
    let mut bytes = String::from("\r\n\x1b]133;A\x07older prompt\r\n");
    for n in 0..90 {
        if n == 45 {
            bytes.push_str("\x1b]133;A\x07recent prompt\r\n");
        }
        bytes.push_str(&format!("log {n:03}\r\n"));
    }
    w.streams[0]
        .try_send(Ok(Frame::Bytes(bytes.into_bytes().into())))
        .unwrap();
    let visible = |app: &mut Headless, name: &str| {
        app.wait_until(name, WAIT, |s| {
            s.layout(name)
                .ok()
                .flatten()
                .is_some_and(|v| !v.hidden && !v.clipped)
        })
    };
    visible(&mut w.app, "log 089")?;
    w.invoke("Jump to previous prompt")?;
    visible(&mut w.app, "recent prompt")?;
    w.app.wait_for_gone("log 089", WAIT)?;
    w.streams[0]
        .try_send(Ok(Frame::Bytes("latest output".into())))
        .unwrap();
    w.invoke("Jump to previous prompt")?;
    visible(&mut w.app, "older prompt")?;
    w.invoke("Jump to next prompt")?;
    visible(&mut w.app, "recent prompt")?;
    w.invoke("Scroll to top")?;
    visible(&mut w.app, "live p1")?;
    w.invoke("Scroll page down")?;
    visible(&mut w.app, "log 052")?;
    w.invoke("Scroll page up")?;
    visible(&mut w.app, "live p1")?;
    w.invoke("Scroll to bottom")?;
    visible(&mut w.app, "latest output")?;
    assert!(!w.drain().iter().any(|c| matches!(
        c,
        Command::Request {
            method: "com.superlogical.terminal.write",
            ..
        }
    )));
    assert_eq!(w.streams.len(), 2);
    Ok(())
}

#[test]
fn directional_search_and_find_next_resume_at_the_right_match() -> Result<(), String> {
    let mut w = Workspace::with(board())?;
    w.streams[0]
        .try_send(Ok(Frame::Bytes(
            "\r\nhit one\r\nhit two\r\nhit three".into(),
        )))
        .unwrap();
    w.app.wait_for_within("hit three", WAIT)?;
    let copy = platform("cmd+shift+c", "ctrl+shift+y");
    w.app.press_key(copy)?;
    w.app.wait_for_within("Copy Mode", WAIT)?;
    w.app.press_keys(&["k", "0", "shift+/"])?;
    w.app.wait_for_within("Find in scrollback", WAIT)?;
    w.app.press_keys(&["h", "i", "t"])?;
    w.app.wait_for_within("1 / 3", WAIT)?;
    w.app.press_key("enter")?;
    w.app.wait_for_within("Copy Mode", WAIT)?;
    w.app.press_key("shift+d")?;
    w.app.wait_for_gone("Copy Mode", WAIT)?;
    w.app.wait_until("previous occurrence", WAIT, |s| {
        s.clipboard() == Some("hit one")
    })?;
    if cfg!(target_os = "macos") {
        w.app.press_key("cmd+g")?;
        w.app.wait_for_within("2 / 3", WAIT)?;
        w.app.press_key("escape")?;
    }
    w.app.press_key(copy)?;
    w.app.wait_for_within("Copy Mode", WAIT)?;
    w.app.press_keys(&["k", "0", "/"])?;
    w.app.wait_for_within("Find in scrollback", WAIT)?;
    w.app.press_keys(&["h", "i", "t"])?;
    w.app.wait_for_within("3 / 3", WAIT)?;
    w.app.press_key("escape")?;
    w.app.wait_for_within("Copy Mode", WAIT)?;
    w.app.press_key("shift+d")?;
    w.app
        .wait_until("cancel returns to original position", WAIT, |s| {
            s.clipboard() == Some("hit two")
        })?;
    Ok(())
}

#[test]
fn remapped_find_and_find_next_follow_review_into_copy_mode() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("shortcuts.json"),
        r#"{
        "Find in scrollback": "ctrl+alt+f6",
        "Find next": "ctrl+alt+f8"
    }"#,
    )
    .unwrap();
    let mut w = Workspace::at(board(), dir)?;
    w.streams[0]
        .try_send(Ok(Frame::Bytes("\r\nfind one\r\nfind two".into())))
        .unwrap();
    w.app.wait_for_within("find two", WAIT)?;
    w.app.press_key(platform("cmd+shift+c", "ctrl+shift+y"))?;
    w.app.wait_for_within("Copy Mode", WAIT)?;
    w.app.press_key("ctrl+alt+f6")?;
    w.app.wait_for_within("Find in scrollback", WAIT)?;
    w.app.press_keys(&["f", "i", "n", "d"])?;
    w.app.wait_for_within("1 / 2", WAIT)?;
    w.app.press_key("ctrl+alt+f8")?;
    w.app.wait_for_within("2 / 2", WAIT)?;
    w.app.press_key("escape")?;
    w.app.wait_for_within("Copy Mode", WAIT)?;
    w.app.press_key("escape")?;
    w.app.wait_for_gone("Copy Mode", WAIT)?;
    w.app.press_key("ctrl+alt+f6")?;
    w.app.wait_for_within("2 / 2", WAIT)?;
    w.app.press_key("ctrl+alt+f8")?;
    w.app.wait_for_within("1 / 2", WAIT)?;
    Ok(())
}

#[test]
fn paragraph_motions_stop_at_the_first_boundary_even_for_one_line_paragraphs() -> Result<(), String>
{
    let mut w = Workspace::with(board())?;
    w.streams[0]
        .try_send(Ok(Frame::Bytes(
            "\r\n\r\nalpha\r\n\r\nbeta\r\n\r\ngamma".into(),
        )))
        .unwrap();
    w.app.wait_for_within("gamma", WAIT)?;
    let copy = platform("cmd+shift+c", "ctrl+shift+y");
    for (keys, line) in [
        (&["shift+[", "k", "0", "shift+d"][..], "beta"),
        (&["4", "k", "shift+]", "j", "0", "shift+d"][..], "beta"),
        (&["2", "shift+[", "k", "0", "shift+d"][..], "alpha"),
    ] {
        w.app.press_key(copy)?;
        w.app.wait_for_within("Copy Mode", WAIT)?;
        w.app.press_keys(keys)?;
        w.app.wait_for_gone("Copy Mode", WAIT)?;
        assert_eq!(w.app.screen().clipboard(), Some(line), "{keys:?}");
    }
    Ok(())
}

#[test]
fn declining_a_link_leaves_undo_available_in_the_same_workspace() -> Result<(), String> {
    let mut w = Workspace::with(board())?;
    w.streams[0]
        .try_send(Ok(Frame::Bytes(
            "\r\n\x1b]8;;https://docs.example/demo\x1b\\guide\x1b]8;;\x1b\\".into(),
        )))
        .unwrap();
    w.app.wait_for_within("guide", WAIT)?;
    w.invoke("review terminal links")?;
    w.app.wait_for_within("Find a link in this pane", WAIT)?;
    w.app.press_key("enter")?;
    w.app.wait_for_within("Open external link?", WAIT)?;
    w.app.wait_for_within("text:https://docs.example", WAIT)?;
    w.app.press_key("enter")?;
    assert!(w.app.shows("Open external link?"));
    w.app.press("Decline")?;
    w.app.wait_for_gone("Open external link?", WAIT)?;
    w.app.press_key(platform("cmd+shift+t", "ctrl+shift+u"))?;
    assert!(w.drain().iter().any(|c| matches!(c, Command::Undo)));
    Ok(())
}

#[test]
#[cfg(target_os = "macos")]
fn quick_look_waits_for_a_click_and_leaves_remote_paths_alone() -> Result<(), String> {
    let mut w = Workspace::with(board())?;
    w.app.press_key("cmd+y")?;
    w.app
        .wait_for_within("No visible links or local file paths", WAIT)?;
    w.app.press_key("escape")?;
    w.streams[0]
        .try_send(Ok(Frame::Bytes(
            "\r\nhttps://docs.example/read\r\n/tmp/remote.txt".into(),
        )))
        .unwrap();
    w.app.wait_for_within("/tmp/remote.txt", WAIT)?;
    w.app.press_key("cmd+y")?;
    w.app.wait_for_within("Quick Look", WAIT)?;
    w.app.press_keys(&["r", "e", "m", "o", "t", "e"])?;
    w.app.wait_for_within("No matches", WAIT)?;
    w.app.press_key("escape")?;
    w.invoke("quick look")?;
    w.app.press_key("enter")?;
    w.app.wait_for_within("Preview", WAIT)?;
    w.app.press_key("enter")?;
    assert!(w.app.shows("Preview"));
    w.app.press("Cancel")?;
    w.app.wait_for_gone("Preview", WAIT)?;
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
#[cfg(target_os = "macos")]
fn quick_look_reports_a_local_file_vanishing_before_confirmation() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let mut b = board();
    b.local_listener = Some(Endpoint::Local(
        dir.path().join("server").display().to_string(),
    ));
    let mut w = Workspace::with(b)?;
    let path = dir.path().join("gone.txt");
    w.streams[0]
        .try_send(Ok(Frame::Bytes(
            format!("\r\n{}\r\nReady", path.display()).into(),
        )))
        .unwrap();
    w.app.wait_for_within("Ready", WAIT)?;
    w.app.press_key("cmd+y")?;
    w.app.press_key("enter")?;
    w.app
        .wait_for_within("Preview this file on your Mac?", WAIT)?;
    w.app.press("Preview")?;
    w.app
        .wait_for_within("Choose a regular file on this Mac.", WAIT)?;
    Ok(())
}
