use super::*;

#[test]
fn palette_adds_a_host_and_forgetting_it_requires_confirmation() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("hosts.json");
    let mut app = open(&path, String::new());
    // No endpoint should be tried for an unknown profile.
    app.wait_for_within("unknown host \"Missing\"", WAIT)?;
    app.press_key(if cfg!(target_os = "macos") {
        "cmd+/"
    } else {
        "ctrl+shift+/"
    })?;
    app.press_key(if cfg!(target_os = "macos") {
        "cmd+shift+p"
    } else {
        "ctrl+shift+p"
    })?;
    app.wait_for_within("Search commands", WAIT)?;
    app.press_keys(&["a", "d", "d", "space", "s", "s", "h", "enter"])?;
    app.wait_for_within("Host label", WAIT)?;
    app.press_keys(&["l", "a", "b"])?;
    app.press_key("tab")?;
    app.press_keys(&["b", "u", "i", "l", "d"])?;
    app.press_key("enter")?;
    app.wait_for_within("lab", WAIT)?;
    assert_eq!(
        Profiles::read(&path).unwrap().get("lab").unwrap().endpoints,
        ["ssh://build"]
    );
    drop(app);
    let mut app = open(&path, String::new());
    app.wait_for_within("lab", WAIT)?;
    app.press("Edit SSH host")?;
    app.wait_for_within("Save changes", WAIT)?;
    app.press("Forget")?;
    app.wait_for_within("Forget SSH host?", WAIT)?;
    app.press_key("escape")?;
    app.wait_for_gone("Forget SSH host?", WAIT)?;
    assert!(app.shows("lab"));
    app.press("Edit SSH host")?;
    app.wait_for_within("Save changes", WAIT)?;
    app.press("Forget")?;
    app.wait_for_within("Forget SSH host?", WAIT)?;
    app.press("Confirm forget host")?;
    app.wait_for_gone("lab", WAIT)?;
    assert!(Profiles::read(&path).unwrap().hosts.is_empty());
    Ok(())
}

#[test]
fn remote_host_forms_and_phone_setup_return_to_the_host_list() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(&dir.path().join("hosts.json"), String::new());
    app.press("Settings")?;
    app.press("Remote Hosts")?;
    app.press("Add SSH host…")?;
    app.wait_for_within("Host label", WAIT)?;
    app.press_keys(&["d", "e", "v", "tab", "b", "o", "x", "enter"])?;
    app.wait_for_within("Edit", WAIT)?;
    app.press("Edit")?;
    app.press("Forget")?;
    app.press_key("escape")?;
    app.wait_for_within("Edit", WAIT)?;
    app.press("Connect phone…")?;
    app.wait_for_within("Connect phone over SSH", WAIT)?;
    app.press("Done")?;
    app.wait_for_within("Add SSH host…", WAIT)?;
    app.press("Edit")?;
    app.press("Forget")?;
    app.press("Confirm forget host")?;
    app.wait_for_within("Add SSH host…", WAIT)?;
    assert!(!app.shows("Edit"));
    app.press("Done")?;
    app.wait_for_gone("Add SSH host…", WAIT)?;
    Ok(())
}
