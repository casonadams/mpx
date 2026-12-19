use super::*;
use serde_json::{Value, json};
use std::fs;

const SEARCH: &str = "Search monospaced fonts";

fn open_font(app: &mut Headless) -> Result<(), String> {
    app.press("Command palette")?;
    app.type_text("Search commands", "Change terminal font")?;
    app.press("Change terminal font")
}

#[test]
fn terminal_font_preview_can_be_cancelled_applied_reopened_and_reset() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let hosts = dir.path().join("hosts.json");
    let font = dir.path().join("font.json");
    let mut app = open(&hosts, String::new());
    open_font(&mut app)?;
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

    app.press("Command palette")?;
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
    open_font(&mut app)?;
    app.wait_for_within("15 pt", WAIT)?;
    app.wait_for_within("Menlo", WAIT)?;
    app.press_key("down")?;
    app.press_key("enter")?;
    app.wait_for_gone(SEARCH, WAIT)?;
    assert_eq!(saved(), json!({"family":"Menlo","size":15}));
    open_font(&mut app)?;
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
    open_font(&mut app)?;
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
    open_font(&mut app)?;
    app.wait_for_within("Removed (unavailable)", WAIT)?;
    app.press("Menlo")?;
    fs::rename(&font, dir.path().join("original")).unwrap();
    fs::create_dir(&font).unwrap();
    app.press("Apply")?;
    app.wait_until("save warning", WAIT, |screen| {
        screen.texts().iter().any(|s| s.contains("this run only"))
    })?;
    open_font(&mut app)?;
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
    open_font(&mut app)?;
    app.wait_for_within("14 pt", WAIT)?;
    app.type_text(SEARCH, "no such font")?;
    app.wait_for_within("No matching fonts", WAIT)?;
    app.press_key("enter")?;
    assert!(app.shows("Apply"));
    app.press("Cancel")?;
    assert_eq!(fs::read_to_string(&font).unwrap(), invalid);
    open_font(&mut app)?;
    for _ in 0..7 {
        app.press("Decrease font size")?;
    }
    app.wait_for_within("9 pt", WAIT)?;
    app.press("Apply")?;
    drop(app);
    let mut app = open(&dir.path().join("hosts.json"), String::new());
    open_font(&mut app)?;
    app.wait_for_within("9 pt", WAIT)?;
    Ok(())
}

#[test]
fn disconnected_workspace_does_not_offer_an_address_for_an_unrelated_local_server()
-> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(&dir.path().join("hosts.json"), String::new());
    app.press("Command palette")?;
    app.type_text("Search commands", "Connect phone over SSH")?;
    app.press("Connect phone over SSH")?;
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
    app.wait_for_within("Tab position", WAIT)?;
    app.press("Themes")?;
    app.wait_for_within("Midnight", WAIT)?;
    for choice in ["Paper", "Terminal", "Bar", "Interface"] {
        app.press(choice)?;
    }
    app.wheel("Settings content", point(px(0.), px(560.)))?;
    for choice in [
        "Focus follows mouse",
        "Dim inactive panes",
        "Balance panes on split and close",
        "Done",
    ] {
        app.press(choice)?;
    }
    app.wait_for_gone("Done", WAIT)?;
    let saved = || serde_json::from_slice::<Value>(&fs::read(&preferences).unwrap()).unwrap();
    let chosen = saved();
    assert_eq!(chosen["theme"], "paper");
    assert_eq!(chosen["variants"]["light"], "paper");
    assert_eq!(chosen["cursor"], "bar");
    assert_eq!(chosen["focus_follows_mouse"], true);
    assert_eq!(chosen["dim_inactive"], false);
    assert_eq!(chosen["auto_balance"], false);
    drop(app);
    let mut app = open(&path, String::new());
    app.press("Command palette")?;
    app.press_keys(&["b", "a", "l", "a", "n", "c", "i", "n", "g"])?;
    app.wait_for_within("Resume automatic pane balancing", WAIT)?;
    app.press_key("enter")?;
    app.wait_for_gone("Resume automatic pane balancing", WAIT)?;
    assert_eq!(saved()["auto_balance"], true);
    app.press("Command palette")?;
    app.press_keys(&["t", "h", "e", "m", "e", "enter"])?;
    app.wait_for_within("Graphite", WAIT)?;
    app.press("High contrast")?;
    app.press_key("escape")?;
    assert_eq!(saved()["theme"], "contrast");
    assert_eq!(saved()["cursor"], "bar");
    assert_eq!(saved()["dim_inactive"], false);
    assert!(!path.exists());
    assert!(!dir.path().join("font.json").exists());
    Ok(())
}

#[test]
fn vim_list_keys_move_in_the_font_picker_before_selection() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(&dir.path().join("hosts.json"), String::new());
    open_font(&mut app)?;
    app.wait_for_within("Menlo", WAIT)?;
    app.press_keys(&["ctrl+j", "ctrl+j", "ctrl+k", "enter"])?;
    app.wait_for_gone("Apply", WAIT)?;
    let font: Value =
        serde_json::from_slice(&fs::read(dir.path().join("font.json")).unwrap()).unwrap();
    assert_eq!(font["family"], "Fira Code");
    Ok(())
}

#[test]
fn a_single_saved_theme_survives_appearance_changes_and_restart() -> Result<(), String> {
    let temp = tempfile::tempdir().unwrap();
    let profile = temp.path().join("hosts.json");
    let prefs = temp.path().join("appearance.json");
    fs::write(&prefs, r#"{"theme":"midnight","cursor":"underline"}"#).unwrap();
    let read = || serde_json::from_slice::<Value>(&fs::read(&prefs).unwrap()).unwrap();
    let mut app = open(&profile, String::new());
    app.press("Settings")?;
    app.press("Light")?;
    assert_eq!(read()["theme"], "daylight");
    drop(app);
    let mut app = open(&profile, String::new());
    app.press("Settings")?;
    app.press("Dark")?;
    assert_eq!(read()["theme"], "midnight");
    assert_eq!(read()["cursor"], "underline");
    Ok(())
}

#[test]
fn theme_import_previews_before_applying_and_retains_independent_system_modes() -> Result<(), String>
{
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("hosts.json");
    let theme = temp.path().join("Harbor.ghostty");
    let library = temp.path().join("themes.json");
    let prefs = temp.path().join("appearance.json");
    let mut app = open(&path, String::new());
    app.press("Settings")?;
    app.press("Themes")?;
    fs::write(
        &theme,
        "foreground=ffffff\nbackground=123456\npalette=200=abcdef",
    )
    .unwrap();
    app.on_pick_paths(vec![theme.clone()])?;
    app.press("Import theme…")?;
    app.wait_for_within("Harbor", WAIT)?;
    app.press("Cancel import")?;
    assert!(!library.exists() && !prefs.exists());
    app.press("Import theme…")?;
    app.wait_for_within("Apply theme", WAIT)?;
    app.press("Apply theme")?;
    app.wait_for_within("Remove theme", WAIT)?;
    assert!(library.exists());
    app.press("Daylight")?;
    app.press("Appearance · System")?;
    let read = || serde_json::from_slice::<Value>(&fs::read(&prefs).unwrap()).unwrap();
    assert_eq!(read()["theme"], "system");
    assert_eq!(read()["variants"]["light"], "daylight");
    assert!(read()["variants"]["dark"]["custom_dark"].is_number());
    drop(app);
    fs::remove_file(theme).unwrap();
    let mut app = open(&path, String::new());
    app.press("Settings")?;
    app.press("Appearance · Dark")?;
    assert_eq!(read()["theme"], read()["variants"]["dark"]);
    app.press("Themes")?;
    app.wait_for_within("Harbor", WAIT)?;
    app.press("Remove theme")?;
    app.press("Keep")?;
    app.press("Remove theme")?;
    app.press("Remove")?;
    app.wait_for_gone("Harbor", WAIT)?;
    assert_eq!(read()["theme"], "graphite");
    app.press("Appearance · Light")?;
    assert_eq!(read()["theme"], "daylight");
    Ok(())
}

#[test]
fn malformed_theme_and_cancelled_file_picker_cannot_replace_the_current_palette()
-> Result<(), String> {
    let temp = tempfile::tempdir().unwrap();
    let broken = temp.path().join("Broken");
    let prefs = temp.path().join("appearance.json");
    fs::write(&prefs, r#"{"theme":"midnight"}"#).unwrap();
    fs::write(&broken, "background=000000").unwrap();
    let mut app = open(&temp.path().join("hosts.json"), String::new());
    app.press("Settings")?;
    app.press("Themes")?;
    app.on_pick_paths(vec![broken])?;
    app.press("Import theme…")?;
    app.wait_for_within("Missing foreground color.", WAIT)?;
    app.on_pick_paths(vec![])?;
    app.press("Import theme…")?;
    app.wait_for_gone("Missing foreground color.", WAIT)?;
    assert!(!app.shows("Apply theme"));
    assert_eq!(
        fs::read_to_string(prefs).unwrap(),
        r#"{"theme":"midnight"}"#
    );
    Ok(())
}

#[test]
fn changing_a_font_from_settings_returns_to_terminal_preferences() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let mut app = open(&dir.path().join("hosts.json"), String::new());
    app.press("Settings")?;
    app.press("Terminal")?;
    app.press("Change font…")?;
    app.wait_for_within("Fira Code", WAIT)?;
    app.press_key("escape")?;
    app.wait_for_within("Change font…", WAIT)?;
    app.press("Change font…")?;
    app.press("Menlo")?;
    app.press("Apply")?;
    app.wait_for_within("Change font…", WAIT)?;
    app.wait_for_within("Menlo · 14 pt", WAIT)?;
    app.press("Done")?;
    app.wait_for_gone("Change font…", WAIT)?;
    open_font(&mut app)?;
    app.press("Cancel")?;
    app.wait_for_gone(SEARCH, WAIT)?;
    assert!(!app.shows("Change font…"));
    Ok(())
}

#[test]
fn fallback_fonts_have_a_persistent_order_and_keep_the_primary_size() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("font.json");
    let hosts = dir.path().join("hosts.json");
    fs::write(&path, r#"{"family":"Menlo","size":15}"#).unwrap();
    let mut app = open(&hosts, String::new());
    app.press("Settings")?;
    app.press("Terminal")?;
    app.press("Fallback fonts")?;
    app.type_text("Font family", "Symbol, Regular")?;
    app.press("Add font")?;
    app.type_text("Font family", "Han Mono")?;
    app.press_key("enter")?;
    app.wait_for_within("Symbol, Regular, Han Mono", WAIT)?;
    app.press("Move font up")?;
    app.wait_for_within("Han Mono, Symbol, Regular", WAIT)?;
    app.type_text("Font family", "han mono")?;
    app.press("Add font")?;
    app.wait_for_within("That font is already in the list.", WAIT)?;
    drop(app);
    let mut app = open(&hosts, String::new());
    app.press("Settings")?;
    app.press("Terminal")?;
    app.wait_for_within("Han Mono, Symbol, Regular", WAIT)?;
    app.press("Fallback fonts")?;
    app.press("Remove fallback >> nth=0")?;
    app.wait_for_gone("Han Mono", WAIT)?;
    let saved: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(
        saved,
        json!({"family":"Menlo","size":15,"fallbacks":["Symbol, Regular"]})
    );
    Ok(())
}

#[test]
fn general_settings_copy_the_install_details_and_reload_shortcuts_in_place() -> Result<(), String> {
    use super::fixture::{Workspace, board, platform};
    let mut w = Workspace::with(board())?;
    let shortcut = platform("cmd+shift+l", "ctrl+shift+l");
    w.app.press("Settings")?;
    w.app.press("General")?;
    w.app.press("Copy version")?;
    assert_eq!(
        w.app.screen().clipboard(),
        Some(concat!("mpx ", env!("CARGO_PKG_VERSION")))
    );
    w.app.press("Copy settings folder")?;
    assert_eq!(w.app.screen().clipboard(), w.dir.path().to_str());
    fs::write(
        w.dir.path().join("shortcuts.json"),
        json!({"New tab": shortcut}).to_string(),
    )
    .unwrap();
    w.app.press("Reload settings")?;
    w.app.wait_for_within("Desktop settings reloaded.", WAIT)?;
    w.app.press("Done")?;
    w.app.press_key(shortcut)?;
    w.request("session.new_window");
    assert_eq!(w.streams.len(), 2);
    assert!(w.app.shows("live p1"));
    Ok(())
}

#[test]
fn settings_search_and_palette_open_the_same_controls_without_losing_the_page() -> Result<(), String>
{
    use super::fixture::{Workspace, board};
    let mut w = Workspace::with(board())?;
    w.app.press("Settings")?;
    w.app.type_text("Search settings", "blink CURSOR")?;
    w.app.wait_for_within("Blink", WAIT)?;
    assert!(!w.app.shows("Tab position"));
    w.app.press("Fast")?;
    w.app.press("Clear")?;
    w.app.wait_for_within("Tab position", WAIT)?;
    w.app.type_text("Search settings", "does not exist")?;
    w.app
        .wait_for_within("No matching settings. Try another word.", WAIT)?;
    w.app.press("Terminal")?;
    w.app.wait_for_within("Typography", WAIT)?;
    w.app.press("Done")?;

    w.invoke("focus follows mouse")?;
    w.app.wait_for_within("Focus follows mouse", WAIT)?;
    assert!(!w.app.shows("Typography"));
    w.app.press("Focus follows mouse")?;
    w.app.press("Done")?;
    let prefs = fs::read(w.dir.path().join("appearance.json")).unwrap();
    let saved: Value = serde_json::from_slice(&prefs).unwrap();
    assert_eq!(saved["terminal"]["blink"], "fast");
    assert_eq!(saved["focus_follows_mouse"], true);
    w.app.press("Settings")?;
    w.app.wait_for_within("Tab position", WAIT)?;
    assert!(!w.app.shows("Search results"));
    Ok(())
}

#[test]
fn appearance_commands_preserve_both_palettes_and_import_requires_confirmation()
-> Result<(), String> {
    use super::fixture::{Workspace, board};
    let mut w = Workspace::with(board())?;
    let input = w.dir.path().join("Harbor.ghostty");
    fs::write(&input, "foreground=ffffff\nbackground=123456").unwrap();
    w.app.on_pick_paths(vec![input])?;
    w.invoke("Import theme file")?;
    w.app.wait_for_within("Harbor", WAIT)?;
    w.app.press("Cancel import")?;
    w.app.press("Done")?;
    assert!(!w.dir.path().join("themes.json").exists());
    w.invoke("Change theme")?;
    w.app.press("Paper")?;
    w.invoke("Change theme")?;
    w.app.press("Midnight")?;
    let saved = w.dir.path().join("appearance.json");
    for theme in ["paper", "midnight"] {
        w.invoke("Switch appearance mode")?;
        let settings: Value = serde_json::from_slice(&fs::read(&saved).unwrap()).unwrap();
        assert_eq!(settings["theme"], theme);
    }
    w.invoke("Edit shortcuts")?;
    w.app.wait_for_within("Filter shortcuts", WAIT)?;
    Ok(())
}

#[test]
fn theme_drafts_validate_colors_and_cancel_without_changing_the_workspace() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let prefs = dir.path().join("appearance.json");
    let themes = dir.path().join("themes.json");
    fs::write(&prefs, r#"{"theme":"midnight"}"#).unwrap();
    let mut app = open(&dir.path().join("hosts.json"), String::new());
    app.press("Settings")?;
    app.press("Themes")?;
    app.press("New theme…")?;
    app.wait_for_within("Theme name", WAIT)?;
    app.press("Save theme")?;
    app.wait_for_within("Enter a theme name of up to 48 characters.", WAIT)?;
    app.type_text("Theme name", "Ink")?;
    app.clear("#E4EEFF")?;
    app.type_text("Hex color", "#fff")?;
    app.press("Save theme")?;
    app.wait_for_within("Use six hexadecimal digits for Foreground.", WAIT)?;
    app.clear("#fff")?;
    app.type_text("Hex color", "#0E1422")?;
    app.press("Save theme")?;
    app.wait_for_within("Choose more contrast between text and background.", WAIT)?;
    app.press("Reset color")?;
    app.wait_for_within("#E4EEFF", WAIT)?;
    app.press("Live preview")?;
    app.press("Edit Selection")?;
    app.press("Live preview")?;
    app.press("Cancel")?;
    app.wait_for_within("New theme…", WAIT)?;
    assert_eq!(
        fs::read_to_string(prefs).unwrap(),
        r#"{"theme":"midnight"}"#
    );
    assert!(!themes.exists());
    Ok(())
}

#[test]
fn theme_editor_can_create_update_and_copy_without_changing_the_original() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("hosts.json");
    let prefs = dir.path().join("appearance.json");
    let library = dir.path().join("themes.json");
    fs::write(&prefs, r#"{"theme":"midnight"}"#).unwrap();
    let read =
        |file: &std::path::Path| serde_json::from_slice::<Value>(&fs::read(file).unwrap()).unwrap();
    let mut app = open(&path, String::new());
    app.press("Settings")?;
    app.press("Themes")?;
    app.press("New theme…")?;
    app.type_text("Theme name", "Ink")?;
    app.press("Edit Bright red")?;
    app.clear("#FFA8B6")?;
    app.type_text("Hex color", "ffab8e")?;
    app.press("Edit Background")?;
    app.clear("#0E1422")?;
    app.type_text("Hex color", "#142337")?;
    app.press("Save theme")?;
    app.wait_for_within("Ink", WAIT)?;
    let saved = read(&library)["custom"][0].clone();
    assert_eq!(saved["palette"]["colors"]["9"], 0xffab8e);
    assert_eq!(saved["palette"]["background"], 0x142337);
    assert_eq!(saved["palette"]["colors"]["5"], 0xc09dff);
    assert_eq!(read(&prefs)["theme"]["custom_dark"], saved["id"]);
    app.press("Edit theme")?;
    app.clear("Ink")?;
    app.type_text("Theme name", "Blueprint")?;
    app.press("Edit Cursor color")?;
    app.clear("#8AC5FF")?;
    app.type_text("Hex color", "5abbfa")?;
    app.press("Save theme")?;
    app.wait_for_gone("Ink", WAIT)?;
    let edited = read(&library)["custom"][0].clone();
    assert_eq!(edited["id"], saved["id"]);
    assert_eq!(edited["name"], "Blueprint");
    assert_eq!(edited["palette"]["cursor"], 0x5abbfa);
    drop(app);
    let mut app = open(&path, String::new());
    app.press("Settings")?;
    app.press("Themes")?;
    app.press("Edit theme")?;
    app.press("Save a copy")?;
    app.wait_for_within("Blueprint copy", WAIT)?;
    let copy = read(&library)["custom"][1].clone();
    assert_eq!(read(&library)["custom"][0], edited);
    assert_eq!(copy["palette"], edited["palette"]);
    assert_ne!(copy["id"], edited["id"]);
    assert_eq!(read(&prefs)["theme"]["custom_dark"], copy["id"]);
    Ok(())
}

#[test]
fn theme_editor_retains_the_extended_palette_and_reassigns_light_and_dark_slots()
-> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("Dawn.ghostty");
    let library = dir.path().join("themes.json");
    fs::write(
        &source,
        "foreground=ffffff\nbackground=123456\npalette=210=ab231f",
    )
    .unwrap();
    let mut app = open(&dir.path().join("hosts.json"), String::new());
    app.press("Settings")?;
    app.press("Themes")?;
    app.on_pick_paths(vec![source])?;
    app.press("Import theme…")?;
    app.wait_for_within("Apply theme", WAIT)?;
    app.press("Apply theme")?;
    app.press("Edit theme")?;
    app.clear("#FFFFFF")?;
    app.type_text("Hex color", "121212")?;
    app.press("Edit Background")?;
    app.clear("#123456")?;
    app.type_text("Hex color", "fafafa")?;
    app.press("Edit Selection")?;
    app.clear("#77DFC0")?;
    app.type_text("Hex color", "abbcfa")?;
    app.press("Save theme")?;
    app.wait_for_within("Dawn", WAIT)?;
    let themes: Value = serde_json::from_slice(&fs::read(&library).unwrap()).unwrap();
    let p = &themes["custom"][0]["palette"];
    assert_eq!(p["selection"], 0xabbcfa);
    assert_eq!(p["colors"], json!({"210":0xab231f}));
    assert!(p["cursor"].is_null());
    let v: Value =
        serde_json::from_slice(&fs::read(dir.path().join("appearance.json")).unwrap()).unwrap();
    assert_eq!(v["theme"], v["variants"]["light"]);
    assert!(v["theme"]["custom_light"].is_number());
    assert_eq!(v["variants"]["dark"], "graphite");
    Ok(())
}

#[test]
fn theme_picker_drags_change_only_the_selected_color_and_reset_restores_it() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let prefs = dir.path().join("appearance.json");
    fs::write(&prefs, r#"{"theme":"midnight"}"#).unwrap();
    let mut app = open(&dir.path().join("hosts.json"), String::new());
    app.press("Settings")?;
    app.press("Themes")?;
    app.press("New theme…")?;
    app.type_text("Theme name", "Dusk variant")?;
    app.press("Edit Red")?;
    app.wait_for_within("#FF899E", WAIT)?;
    app.drag(
        "label:Hue",
        point(px(-50.), px(0.)),
        nsh_testing::DragOptions::default().hold(Duration::ZERO),
    )?;
    app.wait_for_gone("#FF899E", WAIT)?;
    app.press("Reset color")?;
    app.wait_for_within("#FF899E", WAIT)?;
    app.drag(
        "label:Saturation and brightness",
        point(px(-35.), px(-18.)),
        nsh_testing::DragOptions::default().hold(Duration::ZERO),
    )?;
    app.wait_for_gone("#FF899E", WAIT)?;
    app.press("Save theme")?;
    app.wait_for_within("Dusk variant", WAIT)?;
    let saved: Value =
        serde_json::from_slice(&fs::read(dir.path().join("themes.json")).unwrap()).unwrap();
    let p = &saved["custom"][0]["palette"];
    let red = p["colors"]["1"].as_u64().unwrap();
    assert_eq!(red >> 16, 255);
    assert!(
        (red >> 8) & 255 > 0x89,
        "dragging left must reduce saturation for {red:06x}"
    );
    assert_eq!(p["colors"]["9"], 0xffa8b6);
    Ok(())
}

#[test]
fn custom_blink_interval_survives_speed_changes_and_reopening_the_workspace() -> Result<(), String>
{
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("hosts.json");
    let mut app = open(&path, String::new());
    app.press("Settings")?;
    app.press("Terminal")?;
    app.press("Blink · Custom")?;
    app.press("Decrease Blink interval")?;
    app.press("Decrease Blink interval")?;
    app.press("Increase Blink interval")?;
    app.wait_for_within("450 ms", WAIT)?;
    app.press("Blink · Off")?;
    app.wait_for_gone("Blink interval", WAIT)?;
    drop(app);
    let mut app = open(&path, String::new());
    app.press("Settings")?;
    app.type_text("Search settings", "cursor blink")?;
    assert!(!app.shows("Blink interval"));
    app.press("Blink · Custom")?;
    app.wait_for_within("450 ms", WAIT)?;
    Ok(())
}
