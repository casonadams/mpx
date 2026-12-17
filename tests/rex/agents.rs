use mpx::rex::cli::AgentScope;
use std::fs;

#[test]
fn a_changed_hook_invalidates_the_whole_preview_before_a_guide_is_created() {
    let dir = tempfile::tempdir().unwrap();
    let scope = AgentScope::at(dir.path().into()).unwrap();
    let hook = dir.path().join(".codex/hooks.json");
    fs::create_dir(hook.parent().unwrap()).unwrap();
    let plan = scope.preview(&["codex"], false, None).unwrap();
    assert_eq!(plan.changes().count(), 2);
    let newer = r#"{"settings":"saved after preview"}"#;
    fs::write(&hook, newer).unwrap();
    assert!(plan.apply().unwrap_err().message.contains("changed"));
    assert!(!dir.path().join(".agents").exists());
    assert_eq!(fs::read_to_string(hook).unwrap(), newer);
}

#[test]
fn the_shared_guide_and_agent_hooks_keep_the_selected_naming_preference() {
    let dir = tempfile::tempdir().unwrap();
    let scope = AgentScope::at(dir.path().into()).unwrap();
    let agents = ["opencode", "claude", "pi", "codex"];
    let plan = scope.preview(&agents, false, Some(true)).unwrap();
    assert_eq!(plan.changes().count(), 4);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    plan.apply().unwrap();
    for status in scope.inspect() {
        assert_eq!(status.guide, "current");
        assert!(status.naming);
        if matches!(status.id, "codex" | "claude") {
            assert_eq!(status.hook, Some("current"));
            assert!(status.detected);
        } else {
            assert!(status.hook.is_none());
        }
    }
    assert_eq!(
        scope
            .preview(&agents, false, None)
            .unwrap()
            .changes()
            .count(),
        0
    );
    scope
        .preview(&["codex"], false, Some(false))
        .unwrap()
        .apply()
        .unwrap();
    for status in scope.inspect() {
        assert_eq!(status.naming, status.id == "claude");
    }
    scope.preview(&["pi"], true, None).unwrap().apply().unwrap();
    let status = scope.inspect();
    let codex = status.iter().find(|a| a.id == "codex").unwrap();
    assert_eq!(codex.guide, "missing");
    assert_eq!(codex.hook, Some("current"));
    assert!(dir.path().join(".claude/skills/rex/SKILL.md").is_file());
}

#[test]
fn setup_will_not_take_over_an_existing_rex_installation_or_assume_targets() {
    assert!(AgentScope::at("relative".into()).is_err());
    let dir = tempfile::tempdir().unwrap();
    let scope = AgentScope::at(dir.path().into()).unwrap();
    let path = dir.path().join(".agents/skills/rex/SKILL.md");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "maintained by another tool").unwrap();
    for names in [vec![], vec!["unknown"], vec!["codex", "pi"]] {
        assert!(scope.preview(&names, false, None).is_err());
    }
    let remove = scope.preview(&["codex"], true, None).unwrap();
    assert_eq!(remove.changes().count(), 0);
    remove.apply().unwrap();
    assert_eq!(
        fs::read_to_string(path).unwrap(),
        "maintained by another tool"
    );
    assert!(!dir.path().join(".codex").exists());
}
