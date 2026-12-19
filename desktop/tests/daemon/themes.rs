use super::{
    fixture::{Workspace, board},
    *,
};
use serde_json::Value;
use std::fs;

const TOMORROW: &str = r##"
name = "tomorrow"
[dark]
slug = "tomorrow-dark"
background = "#1d1f21"
foreground = "#c5c8c6"
color01 = "#cc6666"
color04 = "#81a2be"

[light]
slug = "tomorrow-light"
background = "#ffffff"
foreground = "#4d4d4c"
color04 = "#4271ae"
"##;

pub(super) fn workspace_color(app: &Headless) -> u32 {
    app.screen()
        .view_style("id:workspace-surface")
        .unwrap()
        .unwrap()
        .background_color
        .unwrap()
        >> 8
}

fn text_color(app: &Headless, name: &str) -> u32 {
    app.screen().span_style(name).unwrap().color.0 >> 8
}

#[test]
fn walh_picker_previews_and_saves_live_ansi_without_creating_custom_themes() -> Result<(), String> {
    use fixture::Frame;
    let mut w = Workspace::with(board())?;
    w.app.wait_for_within("live p1", WAIT)?;
    w.streams[0]
        .try_send(Ok(Frame::Bytes(
            "\r\n\x1b[31mWalhRed\x1b[0m\r\n\x1b[38;5;208mWalhOrange\x1b[0m".into(),
        )))
        .unwrap();
    w.app.wait_for_within("WalhOrange", WAIT)?;
    let original = text_color(&w.app, "live p1");
    let prefs = w.dir.path().join("appearance.json");
    let library = w.dir.path().join("themes.json");
    w.invoke("Change theme")?;
    w.app.type_text("Search themes", "walh ayu-dark")?;
    w.app.wait_for_within("Walh ayu-dark", WAIT)?;
    assert_eq!(text_color(&w.app, "live p1"), 0xb3b1ad);
    assert_eq!(text_color(&w.app, "WalhRed"), 0xea6c73);
    assert_eq!(text_color(&w.app, "WalhOrange"), 0xf28f65);
    assert!(!prefs.exists());
    w.app.press_key("escape")?;
    assert_eq!(text_color(&w.app, "live p1"), original);
    w.invoke("Change theme")?;
    w.app.type_text("Search themes", "walh ayu-dark")?;
    w.app.wait_for_within("Walh ayu-dark", WAIT)?;
    w.app.press_key("enter")?;
    assert_eq!(text_color(&w.app, "WalhRed"), 0xea6c73);
    let saved: Value = serde_json::from_slice(&fs::read(prefs).unwrap()).unwrap();
    assert_eq!(saved["theme"]["walh"], "ayu-dark");
    assert!(!library.exists());
    Ok(())
}

#[test]
fn choosing_a_theme_recolors_the_original_pane_and_the_next_split() -> Result<(), String> {
    use fixture::Frame;
    let mut first = board();
    first.panes.truncate(1);
    first.panes[0].rect = [0., 0., 1., 1.];
    let mut w = Workspace::with(first)?;
    w.app.wait_for_within("live p1", WAIT)?;
    // The original pane has both a viewer palette and shell overrides.
    w.streams[0]
        .try_send(Ok(Frame::Theme(
            mpx::vt::Theme {
                colors: [Some([0xaa, 0xbb, 0xcc]), Some([0x12, 0x34, 0x56]), None],
                palette: [(4, [0x11, 0x22, 0x33])].into(),
                light: false,
            }
            .into(),
        )))
        .unwrap();
    w.streams[0]
        .try_send(Ok(Frame::Bytes(
            "\x1b]10;#ffeedd\x07\r\n\x1b[34mBlue\x1b[0m\r\n\x1b[38;2;33;44;55mLiteral\x1b[0m"
                .into(),
        )))
        .unwrap();
    w.app.wait_for_within("Literal", WAIT)?;
    let original = workspace_color(&w.app);
    assert_eq!(text_color(&w.app, "live p1"), 0xffeedd);
    w.invoke("Tomorrow Light")?;
    let light = workspace_color(&w.app);
    assert_ne!(light, original);
    assert_eq!(text_color(&w.app, "live p1"), 0x4d4d4c);
    assert_eq!(text_color(&w.app, "Blue"), 0x4271ae);
    assert_eq!(text_color(&w.app, "Literal"), 0x212c37);
    let mut split = board();
    split.preview_focus("p2");
    w.update(split, "Logs")?;
    w.drain();
    w.app.wait_for_within("live p2", WAIT)?;
    assert_eq!(workspace_color(&w.app), light);
    assert_eq!(text_color(&w.app, "live p2"), 0x4d4d4c);
    w.invoke("Tomorrow Dark")?;
    for line in ["live p1", "live p2"] {
        assert_eq!(text_color(&w.app, line), 0xc5c8c6);
    }
    assert_eq!(text_color(&w.app, "Blue"), 0x81a2be);
    w.invoke("Change theme")?;
    w.app.press("System")?;
    assert_eq!(text_color(&w.app, "live p1"), 0xffeedd);
    assert_eq!(w.streams.len(), 2);
    Ok(())
}

#[test]
fn picker_previews_both_panes_and_the_window_until_escape_or_return() -> Result<(), String> {
    let mut w = Workspace::with(board())?;
    w.app.wait_for_within("live p2", WAIT)?;
    let original = (workspace_color(&w.app), text_color(&w.app, "live p1"));
    let prefs = w.dir.path().join("appearance.json");
    w.invoke("Change theme")?;
    w.app.type_text("Search themes", "tomorrow")?;
    w.app.wait_for_within("Tomorrow Dark", WAIT)?;
    let dark = workspace_color(&w.app);
    for line in ["live p1", "live p2"] {
        assert_eq!(text_color(&w.app, line), 0xc5c8c6);
    }
    w.app.press_key("down")?;
    let light = workspace_color(&w.app);
    assert_ne!(dark, light);
    assert_eq!(text_color(&w.app, "live p1"), 0x4d4d4c);
    w.app.hover("Tomorrow Dark")?;
    assert_eq!(workspace_color(&w.app), dark);
    w.app.press_key("escape")?;
    assert_eq!(
        (workspace_color(&w.app), text_color(&w.app, "live p1")),
        original
    );
    assert!(!prefs.exists());
    w.app.press("Settings")?;
    w.app.press("Themes")?;
    w.app.press("Choose theme…")?;
    w.app.type_text("Search themes", "tomorrow light")?;
    w.app.wait_for_within("Tomorrow Light", WAIT)?;
    assert_eq!(workspace_color(&w.app), light);
    assert!(!prefs.exists());
    w.app.press_key("enter")?;
    w.app.press("Done")?;
    assert_eq!(workspace_color(&w.app), light);
    assert_eq!(text_color(&w.app, "live p2"), 0x4d4d4c);
    let saved: Value = serde_json::from_slice(&fs::read(prefs).unwrap()).unwrap();
    assert_eq!(saved["theme"], "tomorrow_light");
    Ok(())
}

#[test]
fn tomorrow_pair_changes_visible_workspace_and_terminal_together_without_reconnecting()
-> Result<(), String> {
    let mut w = Workspace::with(board())?;
    w.app.wait_for_within("live p1", WAIT)?;
    let file = w.dir.path().join("tomorrow.toml");
    fs::write(&file, TOMORROW).unwrap();
    let prefs = w.dir.path().join("appearance.json");
    let library = w.dir.path().join("themes.json");
    let read = |path: &Path| serde_json::from_slice::<Value>(&fs::read(path).unwrap()).unwrap();
    let original = workspace_color(&w.app);
    w.app.press("Settings")?;
    w.app.press("Themes")?;
    w.app.on_pick_paths(vec![file.clone()])?;
    w.app.press("Import theme…")?;
    w.app.wait_for_within("Apply both themes", WAIT)?;
    assert!(w.app.shows("tomorrow-dark") && w.app.shows("tomorrow-light"));
    assert_eq!(workspace_color(&w.app), original);
    w.app.press("Cancel import")?;
    assert!(!prefs.exists() && !library.exists());
    w.app.press("Import theme…")?;
    w.app.wait_for_within("Apply both themes", WAIT)?;
    w.app.press("Apply both themes")?;
    assert_eq!(read(&prefs)["theme"], "system");
    assert_eq!(read(&library)["custom"].as_array().unwrap().len(), 2);
    w.app.press("Appearance · Dark")?;
    w.app.press("Done")?;
    assert_eq!(text_color(&w.app, "live p1"), 0xc5c8c6);
    let dark = workspace_color(&w.app);
    w.app.press("Settings")?;
    w.app.press("Themes")?;
    w.app.press("Appearance · Light")?;
    w.app.press("Done")?;
    assert_eq!(text_color(&w.app, "live p1"), 0x4d4d4c);
    assert_ne!(workspace_color(&w.app), dark);
    w.app.press("Settings")?;
    w.app.press("Themes")?;
    w.app.press("Import theme…")?;
    w.app.wait_for_within("Apply both themes", WAIT)?;
    w.app.press("Apply both themes")?;
    let settings = read(&prefs);
    assert_eq!(settings["theme"], settings["variants"]["light"]);
    assert_eq!(read(&library)["custom"].as_array().unwrap().len(), 2);
    w.app.press("Appearance · Dark")?;
    w.app.press("Tint interface with theme")?;
    assert_ne!(workspace_color(&w.app), dark);
    w.app.press("Done")?;
    assert_eq!(text_color(&w.app, "live p1"), 0xc5c8c6);
    w.drain();
    assert_eq!(w.streams.len(), 2);
    fs::remove_file(file).unwrap();
    let mut reopened = open(&w.dir.path().join("hosts.json"), String::new());
    reopened.press("Settings")?;
    reopened.press("Themes")?;
    reopened.press("Tint interface with theme")?;
    assert_eq!(workspace_color(&reopened), dark);
    Ok(())
}

#[test]
fn invalid_second_scheme_does_not_import_a_partial_pair() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("tomorrow.toml");
    let prefs = dir.path().join("appearance.json");
    let library = dir.path().join("themes.json");
    let mut app = open(&dir.path().join("hosts.json"), String::new());
    app.press("Settings")?;
    app.press("Themes")?;
    app.on_pick_paths(vec![file.clone()])?;
    for (bad, message) in [
        ("[dark", "Invalid TOML theme."),
        ("light = 1", "Expected a light or dark color table."),
        ("color02 = 5", "Use quoted RGB colors in TOML."),
        (
            "color256 = '000000'",
            "Palette entries range from 0 to 255.",
        ),
        (
            "[dark]\nforeground='000000'\nbackground='ffffff'",
            "The light and dark sections must match their background colors.",
        ),
        (
            &TOMORROW.replace("#1d1f21", "#XYZ"),
            "Use six-digit RGB colors.",
        ),
    ] {
        fs::write(&file, bad).unwrap();
        app.press("Import theme…")?;
        app.wait_for_within(message, WAIT)?;
        assert!(!app.shows("Apply both themes") && !app.shows("Apply theme"));
        assert!(!prefs.exists() && !library.exists());
    }
    fs::write(&file,"name = 'Night'\nforeground='#c5c8c6'\nbackground='#1d1f21'\ncolor208='#df976e'\ncommand='ignore'").unwrap();
    app.press("Import theme…")?;
    app.wait_for_within("Apply theme", WAIT)?;
    app.press("Apply theme")?;
    app.wait_for_within("Night", WAIT)?;
    let saved: Value = serde_json::from_slice(&fs::read(library).unwrap()).unwrap();
    assert_eq!(saved["custom"][0]["palette"]["colors"]["208"], 0xdf976e);
    assert!(!saved.to_string().contains("ignore"));
    Ok(())
}

#[test]
fn focused_shell_theme_follows_pane_switches_and_resets_without_saving_any_settings()
-> Result<(), String> {
    use mpx::rex::workspace::{Frame, Update};
    let mut w = Workspace::with(board())?;
    w.app.wait_for_within("live p1", WAIT)?;
    w.app.wait_for_within("live p2", WAIT)?;
    let original = workspace_color(&w.app);
    w.streams[1]
        .try_send(Ok(Frame::Bytes(
            "\x1b]10;#ffffff\x07\x1b]11;#002451\x07\x1b]4;4;#bbdaff\x07\r\nBlue".into(),
        )))
        .unwrap();
    w.app.wait_for_within("Blue", WAIT)?;
    assert_eq!(workspace_color(&w.app), original);
    w.streams[0].try_send(Ok(Frame::Bytes(
        "\x1b]4;4;rgb:81/a2/be\x1b\\\x1b]10;rgb:c5/c8/c6\x1b\\\x1b]11;rgb:1d/1f/21\x1b\\\r\nNight".into()
    ))).unwrap();
    w.app.wait_for_within("Night", WAIT)?;
    let dark = workspace_color(&w.app);
    assert_ne!(dark, original);
    assert_eq!(w.app.screen().span_style("live p1")?.color.0 >> 8, 0xc5c8c6);
    let mut changed = board();
    changed.preview_focus("p2");
    w.updates
        .try_send(Update::State(Box::new(changed)))
        .unwrap();
    w.app
        .wait_until("workspace matches the blue pane", WAIT, |s| {
            let color = s
                .view_style("id:workspace-surface")
                .unwrap()
                .unwrap()
                .background_color
                .unwrap()
                >> 8;
            color != dark && color != original
        })?;
    let blue = workspace_color(&w.app);
    assert!((blue & 255) > (blue >> 16) + 45);
    w.streams[1]
        .try_send(Ok(Frame::Bytes(
            "\x1b]110\x07\x1b]111\x07\x1b]104\x07\r\nReset".into(),
        )))
        .unwrap();
    w.app.wait_for_within("Reset", WAIT)?;
    assert_eq!(workspace_color(&w.app), original);
    w.updates
        .try_send(Update::State(Box::new(board())))
        .unwrap();
    w.app.wait_until("first pane's theme restored", WAIT, |s| {
        s.view_style("id:workspace-surface")
            .unwrap()
            .unwrap()
            .background_color
            .unwrap()
            >> 8
            == dark
    })?;
    assert!(!w.dir.path().join("appearance.json").exists());
    assert!(!w.dir.path().join("themes.json").exists());
    w.app.press("Settings")?;
    w.app.press("Themes")?;
    w.app.press("Tint interface with theme")?;
    assert_eq!(workspace_color(&w.app), original);
    w.app.press("Done")?;
    assert_eq!(w.app.screen().span_style("live p1")?.color.0 >> 8, 0xc5c8c6);
    Ok(())
}

#[test]
fn command_search_offers_local_tomorrow_even_when_the_server_has_a_similar_action()
-> Result<(), String> {
    use super::fixture::{item, platform};
    let mut old = board();
    std::sync::Arc::make_mut(&mut old.shortcuts)
        .actions
        .push(item("script", "Apply Tomorrow Theme"));
    let mut w = Workspace::with(old)?;
    w.app.wait_for_within("live p1", WAIT)?;
    let prefs = w.dir.path().join("appearance.json");
    let active =
        || serde_json::from_slice::<Value>(&fs::read(&prefs).unwrap()).unwrap()["theme"].clone();
    let shortcut = platform("cmd+shift+p", "ctrl+shift+p");
    w.app.press_key(shortcut)?;
    w.app.type_text("Search commands", "tomorrow")?;
    for title in ["Tomorrow Dark", "Tomorrow Light", "Apply Tomorrow Theme"] {
        assert!(w.app.shows(title), "{title}");
    }
    w.app.press_key("enter")?;
    assert_eq!(active(), "tomorrow_dark");
    assert_eq!(w.app.screen().span_style("live p1")?.color.0 >> 8, 0xc5c8c6);
    let dark = workspace_color(&w.app);
    w.invoke("theme picker")?;
    w.app.wait_for_within("Search themes", WAIT)?;
    assert!(!w.app.shows("Apply Tomorrow Theme"));
    w.app.type_text("Search themes", "ToMoRRow")?;
    w.app.press_key("down")?;
    w.app.press_key("enter")?;
    assert_eq!(active(), "tomorrow_light");
    assert_eq!(w.app.screen().span_style("live p1")?.color.0 >> 8, 0x4d4d4c);
    assert_ne!(workspace_color(&w.app), dark);
    w.invoke("Apply Tomorrow Theme")?;
    assert_eq!(active(), "tomorrow_dark");
    w.invoke("Switch appearance mode")?;
    assert_eq!(active(), "tomorrow_light");
    assert!(!w.dir.path().join("themes.json").exists());
    Ok(())
}

fn write_picker_themes(root: &std::path::Path) {
    let folder = root.join("themes");
    let color = "foreground=ffffff\nbackground=101926\ncommand=ignore\n";
    fs::create_dir_all(folder.join("nested")).unwrap();
    fs::write(folder.join("New-Harbor.ghostty"), color).unwrap();
    fs::write(
        folder.join("Sunrise"),
        "foreground=223344\nbackground=fafaf0",
    )
    .unwrap();
    fs::write(folder.join("Pair.toml"), TOMORROW).unwrap();
    for (file, background) in [
        (folder.join(".hidden"), "aaaaaa"),
        (folder.join("wrong.lua"), "bbbbbb"),
        (folder.join("nested/Outside"), "111111"),
        (root.join("Elsewhere"), "222222"),
    ] {
        fs::write(file, format!("background={background}\nforeground=ffffff")).unwrap();
    }
    fs::write(folder.join("Malformed"), "broken").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(root.join("Elsewhere"), folder.join("Redirect")).unwrap();
}

#[test]
fn picker_discovers_only_local_color_files_and_saves_only_the_selection() -> Result<(), String> {
    let mut w = Workspace::with(board())?;
    w.app.wait_for_within("live p1", WAIT)?;
    let original = text_color(&w.app, "live p1");
    let folder = w.dir.path().join("themes");
    let prefs = w.dir.path().join("appearance.json");
    let library = w.dir.path().join("themes.json");
    w.invoke("theme")?;
    w.app.wait_for_within("Search themes", WAIT)?;
    w.app.press_key("escape")?;
    write_picker_themes(w.dir.path());
    w.invoke("Change theme")?;
    w.app.wait_for_within("New-Harbor", WAIT)?;
    for visible in ["Sunrise", "tomorrow-dark", "tomorrow-light"] {
        assert!(w.app.shows(visible), "{visible}");
    }
    for absent in [
        ".hidden",
        "wrong",
        "Outside",
        "Elsewhere",
        "Malformed",
        "Redirect",
    ] {
        assert!(!w.app.shows(absent), "{absent}");
    }
    w.app.hover("Sunrise")?;
    assert_eq!(text_color(&w.app, "live p1"), 0x223344);
    assert!(!prefs.exists() && !library.exists());
    w.app.type_text("Search themes", "no such theme")?;
    w.app.wait_for_within("No matching themes", WAIT)?;
    assert_eq!(text_color(&w.app, "live p1"), original);
    w.app.press_key("escape")?;
    assert!(!prefs.exists() && !library.exists());
    w.invoke("Change theme")?;
    w.app.type_text("Search themes", "new harbor")?;
    w.app.wait_for_within("New-Harbor", WAIT)?;
    assert_eq!(text_color(&w.app, "live p1"), 0xffffff);
    assert!(!prefs.exists() && !library.exists());
    w.app.press_key("enter")?;
    assert_eq!(text_color(&w.app, "live p1"), 0xffffff);
    let saved: Value = serde_json::from_slice(&fs::read(&library).unwrap()).unwrap();
    assert_eq!(saved["custom"].as_array().unwrap().len(), 1);
    assert_eq!(saved["custom"][0]["name"], "New-Harbor");
    assert!(!saved.to_string().contains("command"));
    assert!(prefs.exists());
    // The chosen colors still work after moving the source file or restarting.
    fs::remove_file(folder.join("New-Harbor.ghostty")).unwrap();
    w.invoke("Midnight")?;
    let mut restored = open(&w.dir.path().join("hosts.json"), String::new());
    restored.press("Settings")?;
    restored.press("Themes")?;
    restored.press("Choose theme…")?;
    restored.press("New-Harbor")?;
    restored.wait_for_within("Tint interface with theme", WAIT)?;
    let current: Value = serde_json::from_slice(&fs::read(prefs).unwrap()).unwrap();
    assert_eq!(current["theme"]["custom_dark"], saved["custom"][0]["id"]);
    Ok(())
}

#[test]
fn picker_returns_to_settings_on_escape_and_offers_manual_import() -> Result<(), String> {
    let mut w = Workspace::with(board())?;
    let file = w.dir.path().join("Winter");
    fs::write(&file, "background=111111\nforeground=dddddd").unwrap();
    w.app.press("Settings")?;
    w.app.press("Themes")?;
    w.app.press("Choose theme…")?;
    w.app.press_key("escape")?;
    w.app.wait_for_within("Tint interface with theme", WAIT)?;
    w.app.press("Done")?;
    w.invoke("Change theme")?;
    w.app.press("Manage themes…")?;
    w.app.wait_for_within("New theme…", WAIT)?;
    w.app.on_pick_paths(vec![file])?;
    w.app.press("Choose theme…")?;
    w.app.press("Import theme…")?;
    w.app.wait_for_within("Apply theme", WAIT)?;
    w.app.press("Cancel import")?;
    w.app.press("Done")?;
    assert!(!w.dir.path().join("themes.json").exists());
    assert!(!w.dir.path().join("appearance.json").exists());
    Ok(())
}

#[test]
fn a_short_window_keeps_picker_controls_and_keyboard_selection_visible() -> Result<(), String> {
    let mut w = Workspace::with(board())?;
    w.app.set_viewport(size(px(420.), px(366.)))?;
    w.invoke("Change theme")?;
    w.app.wait_for_within("Tomorrow Dark", WAIT)?;
    for name in ["Import theme…", "Manage themes…", "System"] {
        assert!(!w.app.screen().layout(name)?.unwrap().clipped, "{name}");
    }
    for _ in 0..8 {
        w.app.press_key("down")?;
    }
    assert!(!w.app.screen().layout("Daylight")?.unwrap().clipped);
    w.app.press_key("enter")?;
    let prefs = fs::read(w.dir.path().join("appearance.json")).unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&prefs).unwrap()["theme"],
        "daylight"
    );
    Ok(())
}

#[test]
fn theme_commands_are_local_even_when_a_phone_changes_the_focused_pane() -> Result<(), String> {
    use mpx::rex::workspace::Update;
    let mut w = Workspace::with(board())?;
    w.app.wait_for_within("live p2", WAIT)?;
    w.app.press("Command palette")?;
    w.app.type_text("Search commands", "tomorrow dark")?;
    let mut next = board();
    next.preview_focus("p2");
    next.panes[1].item.label = "Changed elsewhere".into();
    w.updates.try_send(Update::State(Box::new(next))).unwrap();
    w.app.wait_for_within("Changed elsewhere", WAIT)?;
    w.app.press_key("enter")?;
    let prefs = fs::read(w.dir.path().join("appearance.json")).unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&prefs).unwrap()["theme"],
        "tomorrow_dark"
    );
    assert_eq!(w.app.screen().span_style("live p2")?.color.0 >> 8, 0xc5c8c6);
    Ok(())
}
