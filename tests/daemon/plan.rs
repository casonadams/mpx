use mpx::daemon::plan::{self, PaneIdentity};

fn pane(name: &str, id: u32) -> PaneIdentity<'_> {
    PaneIdentity {
        endpoint: "/tmp/mpx.sock",
        session: "work",
        name,
        id,
    }
}

fn value<'a>(env: &'a [(String, String)], key: &str) -> Option<&'a str> {
    env.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

#[test]
fn identity_variables_are_always_present() {
    let env = plan::pane_env(&pane("api", 7), &[]);
    assert_eq!(value(&env, "MPX_ENDPOINT"), Some("/tmp/mpx.sock"));
    assert_eq!(value(&env, "MPX_SESSION"), Some("work"));
    assert_eq!(value(&env, "MPX_PANE"), Some("api"));
    assert_eq!(value(&env, "MPX_PANE_ID"), Some("%7"));
}

#[test]
fn spawn_env_is_appended_and_wins_on_conflict() {
    let extra = vec![
        ("GREETING".to_string(), "hi".to_string()),
        ("MPX_PANE".to_string(), "override".to_string()),
    ];
    let env = plan::pane_env(&pane("api", 0), &extra);
    assert_eq!(value(&env, "GREETING"), Some("hi"));
    let last_pane = env.iter().rev().find(|(k, _)| k == "MPX_PANE").unwrap();
    assert_eq!(last_pane.1, "override");
}

#[test]
fn spawn_name_prefers_request_and_derives_the_first_free_name_otherwise() {
    let taken = ["cat-1", "cat-2"];
    let cases = [
        ("worker", "cat", 5, "worker"),
        ("", "/usr/bin/cat", 5, "cat-5"),
        ("", "claude", 0, "claude-0"),
        ("", "cat", 1, "cat-3"),
        ("cat-1", "cat", 1, "cat-1"),
    ];
    for (requested, command, id, expected) in cases {
        let name = plan::spawn_name(requested, command, id, |n| taken.contains(&n));
        assert_eq!(name, expected, "{requested:?} {command} {id}");
    }
}

#[test]
fn names_must_be_nonempty_and_not_pane_refs() {
    assert!(plan::validate_name("ok").is_ok());
    assert!(plan::validate_name("").is_err());
    assert!(plan::validate_name("%3").is_err());
}

#[test]
fn default_program_is_the_default_command_through_the_shell() {
    assert_eq!(
        plan::default_argv(Some("/bin/zsh"), Some("/bin/bash"), None),
        ("/bin/zsh".to_string(), Vec::new())
    );
    assert_eq!(
        plan::default_argv(None, Some("/bin/sh"), Some("echo hi")),
        (
            "/bin/sh".to_string(),
            vec!["-c".to_string(), "echo hi".to_string()]
        )
    );
}

#[cfg(unix)]
#[test]
fn unusable_inherited_shells_use_the_same_default_as_an_unset_shell() {
    let nonexecutable = tempfile::NamedTempFile::new().unwrap();
    let expected = plan::default_shell(None, None);
    for shell in [
        "",
        "relative-shell",
        "/bin",
        nonexecutable.path().to_str().unwrap(),
    ] {
        assert_eq!(
            plan::default_shell(None, Some(shell)),
            expected,
            "{shell:?}"
        );
    }
}

#[test]
fn cwd_anchor_follows_placement() {
    assert_eq!(
        plan::cwd_anchor(true, Some("a"), Some("b")),
        None,
        "plain spawn inherits nothing"
    );
    assert_eq!(
        plan::cwd_anchor(false, Some("a"), Some("b")),
        Some("a"),
        "split target wins"
    );
    assert_eq!(
        plan::cwd_anchor(false, None, Some("b")),
        Some("b"),
        "window or bare split uses focus"
    );
    assert_eq!(plan::cwd_anchor(false, None, None), None);
}
