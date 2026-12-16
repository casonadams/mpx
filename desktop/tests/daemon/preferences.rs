use super::*;
use serde_json::{Value, json};
use std::fs;

const SEARCH: &str = "Search monospaced fonts";

#[test]
fn terminal_font_preview_can_be_cancelled_applied_reopened_and_reset() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let hosts = dir.path().join("hosts.json");
    let font = dir.path().join("font.json");
    let mut app = open(&hosts, String::new());
    app.press("Terminal font")?;
    app.wait_for_within("Fira Code", WAIT)?;
    assert!(!app.shows(".Hidden"));
    assert_eq!(
        app.screen()
            .texts()
            .iter()
            .filter(|s| **s == "Fira Code")
            .count(),
        1
    );
    app.press("Menlo")?;
    app.press("Decrease font size")?;
    app.wait_for_within("13 pt", WAIT)?;
    app.press_key("escape")?;
    app.wait_for_gone(SEARCH, WAIT)?;
    assert!(!font.exists());

    app.press("Quick switch")?;
    app.press_keys(&["f", "o", "n", "t", "enter"])?;
    app.wait_for_within(SEARCH, WAIT)?;
    app.type_text(SEARCH, "jet BRAINS")?;
    app.wait_for_within("JetBrains Mono", WAIT)?;
    assert!(!app.shows("Menlo"));
    app.press("Increase font size")?;
    app.wait_for_within("15 pt", WAIT)?;
    app.press("Apply")?;
    app.wait_for_gone("Apply", WAIT)?;
    let saved = || serde_json::from_slice::<Value>(&fs::read(&font).unwrap()).unwrap();
    assert_eq!(saved(), json!({"family":"JetBrains Mono","size":15}));
    assert!(!hosts.exists());
    drop(app);

    let mut app = open(&hosts, String::new());
    app.press("Terminal font")?;
    app.wait_for_within("15 pt", WAIT)?;
    app.wait_for_within("Menlo", WAIT)?;
    app.press_key("down")?;
    app.press_key("enter")?;
    app.wait_for_gone(SEARCH, WAIT)?;
    assert_eq!(saved(), json!({"family":"Menlo","size":15}));
    app.press("Terminal font")?;
    app.press("Reset")?;
    app.wait_for_within("14 pt", WAIT)?;
    app.press("Apply")?;
    assert_eq!(saved(), json!({"family":"","size":14}));
    Ok(())
}

#[test]
fn size_shortcuts_keep_the_family_and_skip_open_dialogs() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let font = dir.path().join("font.json");
    fs::write(&font, r#"{"family":"Menlo","size":31}"#).unwrap();
    let mut app = open(&dir.path().join("hosts.json"), String::new());
    let (up, down, reset) = if cfg!(target_os = "macos") {
        ("cmd+=", "cmd+-", "cmd+0")
    } else {
        ("ctrl+shift+=", "ctrl+shift+-", "ctrl+shift+0")
    };
    let saved = || serde_json::from_slice::<Value>(&fs::read(&font).unwrap()).unwrap();
    app.press_keys(&[up, up])?;
    assert_eq!(saved(), json!({"family":"Menlo","size":32}));
    app.press_key(down)?;
    assert_eq!(saved()["size"], 31);
    app.press("Terminal font")?;
    app.press_key(reset)?;
    app.press("Cancel")?;
    assert_eq!(saved()["size"], 31);
    app.press_key(reset)?;
    assert_eq!(saved(), json!({"family":"Menlo","size":14}));
    Ok(())
}

#[test]
fn missing_family_and_unwritable_store_leave_the_picker_usable() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let font = dir.path().join("font.json");
    fs::write(&font, r#"{"family":"Removed","size":12}"#).unwrap();
    let mut app = open(&dir.path().join("hosts.json"), String::new());
    app.press("Terminal font")?;
    app.wait_for_within("Removed (unavailable)", WAIT)?;
    app.press("Menlo")?;
    fs::rename(&font, dir.path().join("original")).unwrap();
    fs::create_dir(&font).unwrap();
    app.press("Apply")?;
    app.wait_until("save warning", WAIT, |screen| {
        screen
            .texts()
            .iter()
            .any(|s| s.contains("this window only"))
    })?;
    app.press("Terminal font")?;
    app.wait_for_within("12 pt", WAIT)?;
    app.wait_for_within("Fira Code", WAIT)?;
    assert_eq!(
        app.screen()
            .texts()
            .iter()
            .filter(|s| **s == "Menlo")
            .count(),
        2
    );
    assert!(font.is_dir());
    Ok(())
}

#[test]
fn unusable_font_settings_do_not_block_recovery_or_allow_empty_search_to_overwrite_them()
-> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let font = dir.path().join("font.json");
    let invalid = r#"{"family":"Bad\nName","size":999}"#;
    fs::write(&font, invalid).unwrap();
    let mut app = open(&dir.path().join("hosts.json"), String::new());
    app.press("Terminal font")?;
    app.wait_for_within("14 pt", WAIT)?;
    app.type_text(SEARCH, "no such font")?;
    app.wait_for_within("No matching fonts", WAIT)?;
    app.press_key("enter")?;
    assert!(app.shows("Apply"));
    app.press("Cancel")?;
    assert_eq!(fs::read_to_string(&font).unwrap(), invalid);
    app.press("Terminal font")?;
    for _ in 0..7 {
        app.press("Decrease font size")?;
    }
    app.wait_for_within("9 pt", WAIT)?;
    app.press("Apply")?;
    drop(app);
    let mut app = open(&dir.path().join("hosts.json"), String::new());
    app.press("Terminal font")?;
    app.wait_for_within("9 pt", WAIT)?;
    Ok(())
}

#[test]
fn disconnected_workspace_does_not_offer_an_address_for_an_unrelated_local_server()
-> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(&dir.path().join("hosts.json"), String::new());
    app.press("Connect phone")?;
    app.wait_for_within("Connect phone over SSH", WAIT)?;
    assert!(!app.shows("Copy address"));
    assert!(
        app.screen()
            .texts()
            .iter()
            .any(|s| s.contains("mpx server status"))
    );
    app.press("Done")?;
    app.wait_for_gone("Connect phone over SSH", WAIT)
}

#[test]
fn appearance_persists_per_device_and_the_palette_controls_the_same_balancing_setting()
-> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("hosts.json");
    let preferences = dir.path().join("appearance.json");
    fs::write(&preferences, b"{invalid").unwrap();
    let mut app = open(&path, String::new());
    app.press_key(if cfg!(target_os = "macos") {
        "cmd+,"
    } else {
        "ctrl+shift+,"
    })?;
    app.wait_for_within("Midnight", WAIT)?;
    for choice in [
        "Paper",
        "Bar",
        "Focus follows mouse",
        "Dim inactive panes",
        "Balance panes on split and close",
        "Done",
    ] {
        app.press(choice)?;
    }
    app.wait_for_gone("Done", WAIT)?;
    let saved = || serde_json::from_slice::<Value>(&fs::read(&preferences).unwrap()).unwrap();
    assert_eq!(
        saved(),
        json!({"theme":"paper","cursor":"bar","focus_follows_mouse":true,
       "dim_inactive":true,"auto_balance":false})
    );
    drop(app);
    let mut app = open(&path, String::new());
    app.press("Quick switch")?;
    app.press_keys(&["b", "a", "l", "a", "n", "c", "i", "n", "g"])?;
    app.wait_for_within("Resume automatic pane balancing", WAIT)?;
    app.press_key("enter")?;
    app.wait_for_gone("Resume automatic pane balancing", WAIT)?;
    assert_eq!(saved()["auto_balance"], true);
    app.press("Quick switch")?;
    app.press_keys(&["t", "h", "e", "m", "e", "enter"])?;
    app.wait_for_within("Graphite", WAIT)?;
    app.press("High contrast")?;
    app.press_key("escape")?;
    assert_eq!(saved()["theme"], "contrast");
    assert_eq!(saved()["cursor"], "bar");
    assert_eq!(saved()["dim_inactive"], true);
    assert!(!path.exists());
    assert!(!dir.path().join("font.json").exists());
    Ok(())
}

#[test]
fn vim_list_keys_move_in_the_font_picker_before_selection() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(&dir.path().join("hosts.json"), String::new());
    app.press("Terminal font")?;
    app.wait_for_within("Menlo", WAIT)?;
    app.press_keys(&["ctrl+j", "ctrl+j", "ctrl+k", "enter"])?;
    app.wait_for_gone("Apply", WAIT)?;
    let font: Value =
        serde_json::from_slice(&fs::read(dir.path().join("font.json")).unwrap()).unwrap();
    assert_eq!(font["family"], "Fira Code");
    Ok(())
}
