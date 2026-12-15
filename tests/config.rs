use mpx::config::{Config, Passthrough, RemainOnExit};

#[test]
fn partial_file_keeps_defaults_for_missing_keys() {
    let cfg = Config::parse("prefix = \"C-a\"\nhistory_limit = 128\n").unwrap();
    assert_eq!(cfg.prefix, "C-a");
    assert_eq!(cfg.session.history_limit, 128);
}

#[test]
fn status_lines_and_status_format_parse_and_validate_the_row_count() {
    let cfg =
        Config::parse("status_lines = 3\nstatus_format = [\"\", \"#{session_name}\"]\n").unwrap();
    assert_eq!(cfg.status_lines, 3);
    assert_eq!(cfg.status_format[1], "#{session_name}");
    assert_eq!(Config::default().status_lines, 1);
    assert!(Config::parse("status_lines = 0\n").is_err());
    assert!(Config::parse("status_lines = 6\n").is_err());
}

#[test]
fn empty_file_and_comments_only_both_leave_the_builtin_bindings_and_options_intact() {
    assert_eq!(
        Config::parse("").unwrap(),
        Config::parse("# no overrides\n").unwrap()
    );
}

#[test]
fn unknown_keys_are_rejected() {
    assert!(Config::parse("prefx = \"C-a\"").is_err());
}

#[test]
fn bindings_and_resume_rules_parse() {
    let text = r#"
[bind]
"M-h" = "select-pane -L"

[[resume]]
name = "codex"
detect = ["codex"]
resume = ["codex", "resume", "{id}"]
fallback = ["codex", "resume", "--last"]
"#;
    let cfg = Config::parse(text).unwrap();
    assert_eq!(
        cfg.bind.get("M-h").map(String::as_str),
        Some("select-pane -L")
    );
    assert_eq!(cfg.resume[0].resume, vec!["codex", "resume", "{id}"]);
    assert_eq!(cfg.resume[0].fallback, vec!["codex", "resume", "--last"]);
}

#[test]
fn parse_style_dim_factor() {
    let defaults = Config::parse("").unwrap();
    assert!(!defaults.style.dim_inactive);
    assert_eq!(defaults.style.dim_factor, 0.5);
    let text = "[style]\ndim_inactive = true\ndim_factor = 0.05\n";
    let cfg = Config::parse(text).unwrap();
    assert!(cfg.style.dim_inactive);
    assert_eq!(cfg.style.dim_factor, 0.05);
}

#[test]
fn parse_style_active_inactive_templates() {
    let text = r##"
[style]
dim_inactive = true

[style.active]
fg = "#d8dee9"
bg = "#2e3440"

[style.inactive]
fg = "#4c566a"
bg = "#242933"
"##;
    let cfg = Config::parse(text).unwrap();
    assert_eq!(cfg.style.active.fg, "#d8dee9");
    assert_eq!(cfg.style.active.bg, "#2e3440");
    assert_eq!(cfg.style.inactive.fg, "#4c566a");
    assert_eq!(cfg.style.inactive.bg, "#242933");
}

#[test]
fn allow_passthrough_defaults_to_on_and_can_be_disabled() {
    assert_eq!(Config::default().allow_passthrough, Passthrough::On);
    let cfg = Config::parse("allow_passthrough = false\n").unwrap();
    assert_eq!(cfg.allow_passthrough, Passthrough::Off);
}

#[test]
fn removed_dimming_options_are_rejected_instead_of_ignored() {
    for text in [
        "[style.inactive]\ncolor_mode = \"dim\"\n",
        "[style.inactive]\nfactor = 0.3\n",
        "[style]\ndim_content_bg = true\n",
    ] {
        assert!(Config::parse(text).is_err(), "{text}");
    }
}

#[test]
fn remain_on_exit_decides_by_exit_status() {
    assert!(RemainOnExit::On.keeps(Some(0)) && RemainOnExit::On.keeps(Some(3)));
    assert!(RemainOnExit::On.keeps(None));
    assert!(!RemainOnExit::Off.keeps(Some(3)));
    assert!(!RemainOnExit::Failed.keeps(Some(0)));
    assert!(RemainOnExit::Failed.keeps(Some(3)));
    assert!(RemainOnExit::Failed.keeps(None), "a signal is a failure");
}

#[test]
fn file_keys_accept_the_old_switches_and_the_new_words() {
    let mode = |text: &str| Config::parse(text).map(|c| c.remain_on_exit);
    assert_eq!(mode("remain_on_exit = true"), Ok(RemainOnExit::On));
    assert_eq!(mode("remain_on_exit = false"), Ok(RemainOnExit::Off));
    assert_eq!(
        mode("remain_on_exit = \"failed\""),
        Ok(RemainOnExit::Failed)
    );
    assert!(mode("remain_on_exit = \"maybe\"").is_err());
    assert_eq!(
        Config::parse("allow_passthrough = \"all\"")
            .unwrap()
            .allow_passthrough,
        Passthrough::All
    );
}

#[test]
fn passthrough_follows_its_scope() {
    assert!(!Passthrough::Off.allows(true));
    assert!(Passthrough::On.allows(true));
    assert!(!Passthrough::On.allows(false));
    assert!(Passthrough::All.allows(false));
}

#[test]
fn defaults_are_tmux_status_formats() {
    let config = Config::default();
    assert_eq!((config.base_index, config.window.pane_base_index), (0, 0));
    assert!(config.mouse && config.status && config.set_clipboard);
    assert_eq!(config.status_position, mpx::config::StatusPosition::Bottom);
    assert_eq!(config.status_justify, mpx::config::Justify::Left);
    assert_eq!(config.mode_keys, mpx::config::ModeKeys::Vi);
    assert_eq!(config.status_left, "[#{session_name}] ");
    assert_eq!(
        config.status_right,
        "#{?pane_in_mode,[copy] ,}\"#{=21:pane_title}\" %H:%M %d-%b-%y"
    );
    assert_eq!(config.window_status_format, "#I:#W#{window_flags}");
    assert_eq!(
        config.window_status_current_format,
        config.window_status_format
    );
    assert_eq!(config.window_status_separator, " ");
    assert_eq!(config.display_time_ms, 3000);
}

#[test]
fn ui_options_read_from_the_config_file() {
    let config = Config::parse(
        "mouse = false\nmode_keys = \"emacs\"\nstatus_position = \"top\"\n\
         status_justify = \"centre\"\nbase_index = 1\nstatus_left = \"[a]\"\n",
    )
    .unwrap();
    assert!(!config.mouse);
    assert_eq!(config.mode_keys, mpx::config::ModeKeys::Emacs);
    assert_eq!(config.status_position, mpx::config::StatusPosition::Top);
    assert_eq!(config.status_justify, mpx::config::Justify::Centre);
    assert_eq!(config.base_index, 1);
    assert_eq!(config.status_left, "[a]");
}

#[test]
fn a_style_string_that_is_not_a_tmux_style_fails_the_load() {
    let err = Config::parse("[style]\nwindow_status_bell_style = \"blink\"\n").unwrap_err();
    assert!(err.contains("style.window_status_bell_style"), "{err}");
    let ok = Config::parse("[style]\nwindow_status_bell_style = \"fg=red,bold\"\n").unwrap();
    assert_eq!(ok.style.window_status_bell_style, "fg=red,bold");
}

fn env_of(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<std::ffi::OsString> {
    move |key| pairs.iter().find(|(k, _)| *k == key).map(|(_, v)| v.into())
}

#[test]
fn config_path_prefers_mpx_config_then_xdg_then_home() {
    let home = Some(std::path::PathBuf::from("/home/u"));
    let path = |pairs: &[(&str, &str)]| Config::path_with(env_of(pairs), home.clone());
    assert_eq!(
        path(&[("MPX_CONFIG", "/etc/m.toml"), ("XDG_CONFIG_HOME", "/xdg")]),
        Some("/etc/m.toml".into())
    );
    assert_eq!(
        path(&[("XDG_CONFIG_HOME", "/xdg")]),
        Some("/xdg/mpx/config.toml".into())
    );
    assert_eq!(path(&[]), Some("/home/u/.config/mpx/config.toml".into()));
}

#[test]
fn empty_config_variables_count_as_unset() {
    let home = Some(std::path::PathBuf::from("/home/u"));
    let path = |pairs: &[(&str, &str)]| Config::path_with(env_of(pairs), home.clone());
    let fallback = Some("/home/u/.config/mpx/config.toml".into());
    assert_eq!(path(&[("MPX_CONFIG", "")]), fallback);
    assert_eq!(
        path(&[("MPX_CONFIG", ""), ("XDG_CONFIG_HOME", "")]),
        fallback
    );
    assert_eq!(path(&[("XDG_CONFIG_HOME", "")]), fallback);
}

#[test]
fn no_home_and_no_variables_means_no_config_path() {
    assert_eq!(Config::path_with(env_of(&[]), None), None);
}

#[test]
fn missing_file_and_no_path_load_the_defaults() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(Config::load_at(None).unwrap(), Config::default());
    let missing = dir.path().join("absent.toml");
    assert_eq!(Config::load_at(Some(&missing)).unwrap(), Config::default());
    assert_eq!(Config::load_file(&missing).unwrap(), Config::default());
}

#[test]
fn a_file_loads_its_settings() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("config.toml");
    std::fs::write(&file, "prefix = \"C-a\"\n").unwrap();
    let config = Config::load_at(Some(&file)).unwrap();
    assert_eq!(config.prefix, "C-a");
}

#[test]
fn a_malformed_file_is_an_error_that_names_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("bad.toml");
    std::fs::write(&file, "this is = = not toml").unwrap();
    for err in [
        Config::load_at(Some(&file)).unwrap_err(),
        Config::load_file(&file).unwrap_err(),
    ] {
        assert!(err.contains("bad.toml"), "{err}");
    }
}

#[test]
fn a_file_that_cannot_be_read_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let err = Config::load_file(dir.path()).unwrap_err();
    assert!(err.contains(&dir.path().display().to_string()), "{err}");
}

#[test]
fn bell_action_rings_by_window_shown() {
    use mpx::config::BellAction;
    for (action, shown, rings) in [
        (BellAction::None, true, false),
        (BellAction::None, false, false),
        (BellAction::Any, true, true),
        (BellAction::Any, false, true),
        (BellAction::Current, true, true),
        (BellAction::Current, false, false),
        (BellAction::Other, true, false),
        (BellAction::Other, false, true),
    ] {
        assert_eq!(action.rings(shown), rings, "{action:?} shown={shown}");
    }
}
