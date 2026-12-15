use super::*;

#[tokio::test]
async fn cli_drives_the_server_by_name_position_and_id_and_returns_the_child_exit_status() {
    timeout(LIMIT, async {
        let fx = Fixture::start().await;
        let new = fx.create_session().await;
        let sid = new["session_id"].as_str().unwrap();
        let bid = new["initial_windows"][0]["block_ids"][0].as_str().unwrap();
        assert_eq!(fx.run(&["ls", "-q"], 0).await.trim(), sid);
        let split = fx
            .json(&[
                "split",
                "-s",
                "project",
                "--ratio=35",
                "--label=task",
                "--json",
                "--shell=none",
                "--",
                "cat",
            ])
            .await;
        assert_eq!(split["anchor_id"], bid);
        let view = fx
            .json(&["window", "inspect", "1", "-s", sid, "--json"])
            .await;
        assert_eq!(view["layers"][0]["layout"]["split"]["ratio"], 0.65);
        fx.run(&["resize", "task", "--ratio", "40", "-s", sid], 0)
            .await;
        let inspect = fx.json(&["session", "inspect", sid, "--json"]).await;
        assert_eq!(
            inspect["windows"][0]["layers"][0]["layout"]["split"]["ratio"],
            0.6
        );
        fx.run(&["zoom", "-b", bid, "--on"], 0).await;
        assert_eq!(
            fx.json(&["window", "ls", "--json"]).await["windows"][0]["zoomed_block_id"],
            bid
        );
        fx.run(&["zoom", "--off", "-b", bid], 0).await;
        fx.run(&["block", "rename", bid, "editor"], 0).await;
        let described = fx.json(&["block", "inspect", "editor", "--json"]).await;
        assert_eq!(described["block"]["block_id"], bid);
        let status = fx
            .run(
                &[
                    "run",
                    "--json",
                    "-s",
                    sid,
                    "--wait",
                    "--shell=none",
                    "--",
                    "sh",
                    "-c",
                    "exit 13",
                ],
                13,
            )
            .await;
        assert!(serde_json::from_str::<Value>(&status).unwrap()["block_ids"][0].is_string());
        assert!(fx.run(&["run", "--wait"], 2).await.is_empty());
        fx.run(&["block", "close", "task"], 0).await;
        fx.run(&["kill", sid], 0).await;
        assert_eq!(fx.run(&["list", "-q"], 0).await, "");
        fx.close().await;
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn window_move_resolves_destination_positions_in_the_destination_session() {
    timeout(LIMIT, async {
        let fx = Fixture::start().await;
        let original = fx.create_session().await;
        let window = &original["initial_windows"][0]["window_id"];
        let second = fx
            .json(&[
                "new",
                "other",
                "--json",
                "--window",
                "main",
                "--shell=none",
                "--",
                "cat",
            ])
            .await;
        let other = &second["initial_windows"][0]["window_id"];
        fx.run(
            &[
                "window", "move", "-s", "project", "main", "--to", "other", "--before", "main",
                "--focus",
            ],
            0,
        )
        .await;
        let state = fx.json(&["session", "inspect", "other", "--json"]).await;
        assert_eq!(state["active_window_id"], *window);
        assert_eq!(state["windows"][0]["window_id"], *window);
        assert_eq!(state["windows"][1]["window_id"], *other);
        fx.run(&["window", "move", "-s", "other", "1", "--index", "2"], 0)
            .await;
        let state = fx.json(&["session", "inspect", "other", "--json"]).await;
        assert_eq!(state["windows"][1]["window_id"], *window);
        fx.run(
            &["window", "move", "-s", "other", "2", "--to", "project"],
            0,
        )
        .await;
        let state = fx.json(&["session", "inspect", "project", "--json"]).await;
        assert_eq!(state["windows"][0]["window_id"], *window);
        fx.run(
            &[
                "window", "move", "-s", "project", "1", "--index", "2", "--focus",
            ],
            2,
        )
        .await;
        fx.close().await
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn window_navigation_stops_at_edges_unless_wrap_is_requested() {
    timeout(LIMIT, async {
        let fx = Fixture::start().await;
        let first = fx.create_session().await;
        let sid = first["session_id"].as_str().unwrap();
        let wid = &first["initial_windows"][0]["window_id"];
        let second = fx
            .json(&[
                "window",
                "new",
                "-s",
                sid,
                "other",
                "--json",
                "--shell=none",
                "--",
                "cat",
            ])
            .await;
        fx.run(&["window", "focus", "next", "-s", sid], 0).await;
        let view = fx.json(&["window", "ls", "-s", sid, "--json"]).await;
        assert_eq!(view["active_window_id"], second["window_id"]);
        fx.run(&["window", "focus", "next", "--wrap", "-s", sid], 0)
            .await;
        fx.run(&["window", "focus", "-s", sid], 0).await;
        let view = fx.json(&["window", "ls", "-s", sid, "--json"]).await;
        assert_eq!(view["active_window_id"], *wid);
        fx.run(&["window", "focus", "prev", "--wrap", "-s", sid], 0)
            .await;
        let view = fx.json(&["window", "ls", "-s", sid, "--json"]).await;
        assert_eq!(view["active_window_id"], second["window_id"]);
        fx.close().await;
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn stdin_and_env_commands_show_only_the_explicitly_selected_pane() {
    timeout(LIMIT, async {
        let f = Fixture::start().await;
        let session = f.create_session().await;
        let sid = session["session_id"].as_str().unwrap();
        let bid = session["initial_windows"][0]["block_ids"][0]
            .as_str()
            .unwrap();
        let mut sender = f
            .command(&["send", "-s", sid, "-b", bid])
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        sender
            .stdin
            .take()
            .unwrap()
            .write_all(b"via stdin\n")
            .await
            .unwrap();
        assert!(sender.wait().await.unwrap().success());
        let you = f.json(&["whoami", "-s", sid, "-b", bid, "--json"]).await;
        assert_eq!(you["session_id"], sid);
        assert_eq!(you["block_id"], bid);
        let file = f.dir.path().join("args");
        std::fs::write(&file, r#"{"trim":true}"#).unwrap();
        let capture = f
            .json(&["block", "call", "-s", sid, "-b", bid, "format", "@args"])
            .await;
        assert!(capture["content"].as_str().unwrap().contains("via stdin"));
        f.run(&["events", "-s", "missing", "--json"], 3).await;
        f.close().await
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn whoami_only_reports_a_live_caller_on_the_selected_server() {
    timeout(LIMIT, async {
        let f = Fixture::start().await;
        let created = f.create_session().await;
        let sid = created["session_id"].as_str().unwrap();
        let wid = created["initial_windows"][0]["window_id"].as_str().unwrap();
        let bid = created["initial_windows"][0]["block_ids"][0]
            .as_str()
            .unwrap();
        let outside = f.json(&["whoami", "--json"]).await;
        assert_eq!(outside["session_count"], 1);
        assert!(outside["exit_empty"].is_boolean());
        assert!(outside["rex_version"].as_str().unwrap().starts_with("mpx-"));
        assert!(outside.get("block_id").is_none() && outside.get("session_id").is_none());
        for (server, block, present) in [
            (&f.ep[..], bid, true),
            ("unix:///elsewhere", bid, false),
            (
                &f.ep[..],
                "block:00000000-0000-4000-8000-000000000000",
                false,
            ),
        ] {
            let result = f
                .command(&["whoami", "--json"])
                .env("REX_SERVER", server)
                .env("REX_BLOCK", block)
                .output()
                .await
                .unwrap();
            assert!(result.status.success());
            let identity: Value = serde_json::from_slice(&result.stdout).unwrap();
            if present {
                assert_eq!(identity["block_id"], bid);
                assert_eq!(identity["session_id"], sid);
            } else {
                assert!(identity.get("block_id").is_none() && identity.get("session_id").is_none());
            }
        }
        let window = f.json(&["whoami", "-w", wid, "--json"]).await;
        assert_eq!(window["window_id"], wid);
        assert!(window.get("block_id").is_none());
        let session = f.json(&["whoami", "-s", sid, "--json"]).await;
        assert_eq!(session["session_id"], sid);
        assert!(session.get("window_id").is_none());
        f.close().await
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn listing_multiple_sessions_disambiguates_windows_and_rejects_ambiguous_json() {
    timeout(LIMIT, async {
        let f = Fixture::start().await;
        let session = f.create_session().await;
        let sid = session["session_id"].as_str().unwrap();
        f.run(
            &[
                "new",
                "second",
                "--window",
                "next",
                "--shell=none",
                "--",
                "/bin/cat",
            ],
            0,
        )
        .await;
        let list = f.run(&["window", "ls"], 0).await;
        assert!(list.starts_with("SESSION") && list.contains("second") && list.contains("project"));
        f.run(&["window", "ls", "--json"], 2).await;
        let single = f.run(&["block", "ls", "-A", "-w", "next"], 0).await;
        assert!(single.starts_with("SESSION") && single.contains("second"));
        assert_eq!(single.lines().count(), 2);
        f.run(&["block", "ls", "-A", "-w", "1"], 3).await;
        f.run(&["block", "ls", "-A", "-w", "next", "-s", sid], 3)
            .await;
        let id = f
            .run(
                &["block", "ls", "-A", "-w", "1", "-s", sid, "--short", "-q"],
                0,
            )
            .await;
        assert_eq!(id.trim(), session["initial_windows"][0]["block_ids"][0]);
        f.close().await;
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn list_all_restarts_numbers_per_session_and_inspection_identifies_the_active_window() {
    timeout(LIMIT, async {
        let f = Fixture::start().await;
        assert!(f.run(&["block", "ls", "-A"], 0).await.starts_with("WINDOW"));
        let session = f.create_session().await;
        let sid = session["session_id"].as_str().unwrap();
        let wid = session["initial_windows"][0]["window_id"].as_str().unwrap();
        assert!(f.run(&["window", "ls", "-A"], 0).await.starts_with('#'));
        assert_eq!(f.run(&["ls", "-q", "--short"], 0).await.trim(), sid);
        f.run(
            &[
                "new",
                "second",
                "--window",
                "next",
                "--shell=none",
                "--",
                "/bin/cat",
            ],
            0,
        )
        .await;
        let windows = f.run(&["window", "ls", "-A"], 0).await;
        assert!(windows.starts_with("SESSION"));
        for line in windows.lines().skip(1) {
            assert_eq!(line.split_whitespace().nth(1), Some("1"));
            assert!(line.ends_with('*'));
        }
        assert_eq!(windows.lines().count(), 3);
        let blocks = f.run(&["block", "ls", "--all"], 0).await;
        assert_eq!(blocks.lines().count(), 3);
        assert!(
            blocks
                .lines()
                .skip(1)
                .all(|l| l.split_whitespace().nth(1) == Some("1"))
        );
        f.run(&["window", "ls", "--all", "--json"], 2).await;
        let detail = f.run(&["window", "inspect", "-s", sid, wid], 0).await;
        assert!(detail.contains("active: true") && detail.contains("blocks: 1"));
        let block_types = f.run(&["block", "types"], 0).await;
        assert!(block_types.contains("FLAVOR") && block_types.contains(rex::SHELL));
        f.close().await;
    })
    .await
    .unwrap()
}
