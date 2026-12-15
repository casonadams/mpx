use super::*;

#[tokio::test]
async fn skill_guide_and_startup_context_are_local_and_never_export_pane_contents() {
    timeout(LIMIT, async {
        let f = Fixture::start().await;
        let guide = f.run(&["skill", "show"], 0).await;
        assert!(guide.contains("rex block ls -s SESSION"));
        let text = f
            .run(
                &["__internal", "skill", "--feature-session-naming=false"],
                0,
            )
            .await;
        assert!(!text.contains("rex session rename"));
        let block = "block:00000000-0000-7000-8000-000000000001";
        for (id, agent) in [
            (block, "codex"),
            (block, "claude"),
            ("malicious\nforged", "claude"),
        ] {
            let child = f
                .command(&["__internal", "session-start", "--agent", agent])
                .env("REX_BLOCK", id)
                .env("REX_SERVER", "ssh://sensitive/secret")
                .output()
                .await
                .unwrap();
            let message = String::from_utf8(child.stdout).unwrap();
            assert!(child.status.success());
            assert!(!message.contains("sensitive"));
            if id != block {
                assert!(message.is_empty());
            } else if agent == "codex" {
                assert!(!message.contains(block));
                assert!(message.contains("-s SESSION and -b BLOCK"));
            } else {
                assert!(message.contains(block));
            }
        }
        f.close().await;
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn agent_setup_is_previewable_and_only_removes_its_own_hook_and_guide() {
    timeout(LIMIT,async{
        let f=Fixture::start().await;
        let root=f.dir.path();
        let path=root.join(".codex/hooks.json");
        let guide=root.join(".agents/skills/rex/SKILL.md");
        std::fs::create_dir(root.join(".codex")).unwrap();
        let saved=serde_json::json!({"mySetting":5,"hooks":{"SessionStart":[{"hooks":[{"type":"command","command":"existing"}]}]}});
        std::fs::write(&path,saved.to_string()).unwrap();
        let read=||serde_json::from_slice::<Value>(&std::fs::read(&path).unwrap()).unwrap();
        let plan=f.json(&["skill","setup","--agent","codex","--json","--dry-run"]).await;
        assert_eq!(plan["steps"][1]["kind"],"hook");
        assert_eq!(saved,read());
        assert!(!guide.exists());
        let install=["skill","setup","--agent=codex","--session-naming","--json"];
        f.json(&install).await;
        let installed=read();
        assert_eq!(installed["hooks"]["SessionStart"][0],saved["hooks"]["SessionStart"][0]);
        let command=installed["hooks"]["SessionStart"][1]["hooks"][0]["command"].as_str().unwrap();
        assert!(command.contains("--agent=codex") && command.ends_with("naming=true"));
        f.run(&["skill","setup","--agent","codex"],0).await;
        let report=f.json(&["skill","status","--json"]).await;
        assert!(report["harnesses"][1]["items"].as_array().unwrap().iter().all(|i|i["state"]=="current"));
        assert_eq!(read(),installed);
        assert!(std::fs::read_to_string(&guide).unwrap().contains("session-naming=true"));
        let changed=f.json(&["skill","setup","--agent","codex","--session-naming=false","--json"]).await;
        assert_eq!(changed["steps"][1]["change"],"updated");
        f.run(&["skill","remove","--agent=codex"],0).await;
        assert_eq!(saved,read());
        assert!(!guide.exists());
        assert!(f.run(&["skill","status"],0).await.contains("missing"));
        f.close().await
    }).await.unwrap()
}

#[tokio::test]
async fn project_skills_do_not_clobber_other_guides_malformed_settings_or_link_targets() {
    timeout(LIMIT, async {
        let f = Fixture::start().await;
        let root = f.dir.path();
        let settings = root.join(".claude/settings.local.json");
        let skill = root.join(".claude/skills/rex/SKILL.md");
        std::fs::create_dir_all(skill.parent().unwrap()).unwrap();
        std::fs::write(&skill, "other guide").unwrap();
        let setup = ["skill", "setup", "--agent", "claude", "--project"];
        f.run(&setup, 2).await;
        assert_eq!(std::fs::read_to_string(&skill).unwrap(), "other guide");
        f.run(&["skill", "remove", "--project"], 0).await;
        assert!(skill.exists());
        std::fs::write(&settings, "[]").unwrap();
        let force = ["skill", "setup", "--agent=claude", "--project", "--force"];
        f.run(&force, 2).await;
        assert_eq!(std::fs::read_to_string(&skill).unwrap(), "other guide");
        std::fs::write(&settings, "{}").unwrap();
        f.run(&force, 0).await;
        assert!(
            std::fs::read_to_string(&skill)
                .unwrap()
                .contains("mpx __internal skill")
        );
        assert!(
            std::fs::read_to_string(&settings)
                .unwrap()
                .contains("mpx __internal session-start")
        );
        let outside = root.join("outside");
        std::fs::create_dir(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, root.join(".agents")).unwrap();
        f.run(&["skill", "setup", "--agent=codex", "--project"], 2)
            .await;
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);
        f.close().await;
    })
    .await
    .unwrap()
}
