use super::{fixture::*, *};
use std::fs;

#[test]
fn a_local_agent_preview_can_be_cancelled_applied_and_removed_from_a_remote_workspace()
-> Result<(), String> {
    let mut w = Workspace::with(board())?;
    let dir = w.dir.path();
    let hook = dir.join(".codex").join("hooks.json");
    let guide = dir.join(".agents/skills/rex/SKILL.md");
    fs::create_dir(hook.parent().unwrap()).unwrap();
    fs::write(&hook, r#"{"preserve":true}"#).unwrap();
    w.app.press("Settings")?;
    w.app.press("Integrations")?;
    w.app.press("Check for agents")?;
    w.app.wait_for_within("Preview setup", WAIT)?;
    w.app.press("Let agents name sessions · On")?;
    w.app.press("Preview setup")?;
    w.app.wait_for_within("Review local files", WAIT)?;
    assert!(w.app.shows(&hook.to_string_lossy()));
    assert!(!guide.exists());
    w.app.press("Cancel")?;
    assert!(!guide.exists());
    w.app.press("Preview setup")?;
    w.app.wait_for_within("Apply changes", WAIT)?;
    w.app.press("Apply changes")?;
    w.app.wait_for_within("Preview removal", WAIT)?;
    assert!(
        fs::read_to_string(&guide)
            .unwrap()
            .contains("session-naming=true")
    );
    let saved = || serde_json::from_slice::<Value>(&fs::read(&hook).unwrap()).unwrap();
    assert!(
        saved()["hooks"]["SessionStart"][0]["hooks"][0]["command"]
            .as_str()
            .unwrap()
            .contains("agent=codex")
    );
    assert!(!dir.join(".claude").exists());
    w.app.press("Preview removal")?;
    w.app.wait_for_within("Apply changes", WAIT)?;
    assert!(guide.exists());
    w.app.press("Apply changes")?;
    w.app.wait_for_within("Preview setup", WAIT)?;
    assert!(!guide.exists());
    assert_eq!(saved(), serde_json::json!({"preserve":true}));
    assert!(
        !w.drain()
            .iter()
            .any(|c| matches!(c, Command::Request { .. }))
    );
    Ok(())
}

#[test]
fn settings_search_reaches_setup_without_opting_in_or_overwriting_a_foreign_guide()
-> Result<(), String> {
    let mut w = Workspace::with(board())?;
    let guide = w.dir.path().join(".agents/skills/rex/SKILL.md");
    fs::create_dir_all(guide.parent().unwrap()).unwrap();
    fs::write(&guide, "Rex").unwrap();
    w.app.press("Settings")?;
    w.app.type_text("Search settings", "coding agents")?;
    w.app.press("Check for agents")?;
    w.app.wait_for_within("Codex", WAIT)?;
    w.app.press("Preview setup")?;
    w.app
        .wait_for_within("Select at least one coding agent.", WAIT)?;
    w.app.press("Codex")?;
    w.app.press("Preview setup")?;
    w.app.wait_until("preserve a different guide", WAIT, |s| {
        s.texts()
            .iter()
            .any(|t| t.contains("An existing guide differs"))
    })?;
    assert!(!w.app.shows("Apply changes"));
    assert_eq!(fs::read_to_string(guide).unwrap(), "Rex");
    Ok(())
}
