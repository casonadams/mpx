use super::*;

#[tokio::test]
async fn tui_reaches_the_requested_session_and_preserves_typed_input_after_detach() {
    timeout(LIMIT, async {
        let f = Fixture::start().await;
        let _other = f.create_session().await;
        let session = f
            .json(&[
                "new",
                "work",
                "--shell=none",
                "--json",
                "--",
                "/bin/sh",
                "-c",
                "stty raw -echo; printf READY; exec cat",
            ])
            .await;
        let bid = session["initial_windows"][0]["block_ids"][0]
            .as_str()
            .unwrap();
        let args = ["tui", "-S", &f.ep, "-s", "work", "--autostart=false"]
            .map(String::from)
            .to_vec();
        crate::cli::attach::drive(f.dir.path(), args).await;
        let content = f
            .run(&["capture", "-s", "work", "-b", bid, "--trim"], 0)
            .await;
        assert!(content.contains("READY-key-paste"), "{content}");
        let other = f.run(&["capture", "-s", "project", "--trim"], 0).await;
        assert!(!other.contains("-key"));
        f.close().await;
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn tui_negotiates_focus_and_keyboard_reports_and_restores_the_host() {
    timeout(LIMIT, async {
        let f = Fixture::start().await;
        let root = f.dir.path();
        std::fs::create_dir_all(root.join("mpx")).unwrap();
        std::fs::write(root.join("mpx/config.toml"), "focus_events = true\nextended_keys = \"on\"\n").unwrap();
        let keys = b"\x1b[1;5D\x1b[1;5:2D\x1b[1;5:3D\x1b[O\x1b[I";
        let hex: String = keys.iter().map(|b|format!("{b:02x}")).collect();
        // Echo a printable record since the terminal consumes escape sequences.
        let script = format!("stty raw -echo; printf '\\033[?1004h\\033[>3uREADY'; dd bs=1 count={} 2>/dev/null | od -An -v -tx1 | tr -d ' \\n'; exec cat",keys.len());
        f.json(&["new","editor","--shell=none","--json","--","/bin/sh","-c",&script]).await;
        let args = ["tui","-S",&f.ep,"-s","editor","--autostart=false"].map(String::from).to_vec();
        let (initial, outer) = crate::cli::attach::drive_until(root, args, &[("READY",keys),(&hex, b"\x02d")]).await;
        assert!(initial.focus_events);
        assert_eq!(initial.kitty_keys, 3);
        assert!(!outer.modes().focus_events);
        assert_eq!(outer.modes().kitty_keys, 0);
        f.close().await;
    }).await.unwrap();
}

// A real server with the same executable as the client is necessary for
// the local terminal handoff. Nothing uses the user's runtime or home.
#[cfg(any(target_os = "linux", target_os = "macos"))]
impl Fixture {
    async fn local_workspace() -> (Self, Value, Vec<String>) {
        let dir = tempfile::Builder::new()
            .prefix("rx")
            .tempdir_in("/tmp")
            .unwrap();
        let ep = format!("unix://{}/test/control", dir.path().display());
        let mut host = Self::command_at(dir.path(), &ep, &["server", "run", "--restore=false"])
            .spawn()
            .unwrap();
        let target = rex::remote::Endpoint::parse(&ep).unwrap();
        while target.dial(false).await.is_err() {
            assert!(host.try_wait().unwrap().is_none());
            tokio::time::sleep(Duration::from_millis(4)).await;
        }
        let mut shutdown = Self::command_at(dir.path(), &ep, &["server", "stop"]);
        let (stop, rx) = oneshot::channel();
        let task = tokio::spawn(async move {
            if rx.await.is_ok() {
                assert!(shutdown.status().await.unwrap().success());
                assert!(host.wait().await.unwrap().success());
            }
            Ok(())
        });
        let args = ["tui", "-S", &ep, "-s", "work", "--autostart=false"]
            .map(String::from)
            .to_vec();
        let f = Self {
            dir,
            ep,
            stop,
            task,
        };
        let session = f
            .json(&[
                "new",
                "work",
                "--json",
                "--shell=none",
                "--",
                "/bin/sh",
                "-c",
                "stty raw -echo; printf READY; exec cat",
            ])
            .await;
        (f, session, args)
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[tokio::test]
async fn local_workspace_returns_prefix_paste_and_the_terminal_to_the_correct_pane() {
    timeout(LIMIT, async {
        use serde_json::json;
        let (f, session, args) = Fixture::local_workspace().await;
        let first = session["initial_windows"][0]["block_ids"][0]
            .as_str()
            .unwrap();
        let sid = &session["session_id"];
        let actions: &[(&str, &[u8])] = &[
            ("READY", b"-one"),
            ("READY-one", b"\x02"),
            ("c window", b"["),
            ("scrollback +", b"q"),
            ("1:", b"\x1b[200~-paste\x1b[201~"),
            ("READY-one-paste", b"-second"),
            ("SIDE", b"-right"),
            ("SIDE-right", b"\x02d"),
        ];
        let driver =
            crate::cli::attach::drive_after(f.dir.path(), args, actions, Duration::from_millis(50));
        let split =
            async {
                let endpoint = rex::remote::Endpoint::parse(&f.ep).unwrap();
                let mut observer = endpoint
                    .dial(false)
                    .await
                    .unwrap()
                    .control(LIMIT, "cli")
                    .await
                    .unwrap();
                observer
                    .call("session.attach", json!({"session_id":sid}))
                    .await
                    .unwrap();
                loop {
                    tokio::time::sleep(Duration::from_millis(12)).await;
                    let left = observer.call("com.superlogical.terminal.format", json!({
                    "session_id":sid, "block_id":first, "args":{"format":"text","trim":true}
                })).await.unwrap();
                    if left["content"]
                        .as_str()
                        .unwrap()
                        .contains("READY-one-paste-second")
                    {
                        break;
                    }
                }
                observer.close().await;
                f.json(&[
                    "split",
                    "-s",
                    "work",
                    "--json",
                    "--split",
                    "right",
                    "--label",
                    "other",
                    "--shell=none",
                    "--",
                    "/bin/sh",
                    "-c",
                    "stty raw -echo; printf SIDE; exec cat",
                ])
                .await
            };
        tokio::join!(driver, split);
        for (pane, expected) in [(first, "READY-one-paste-second"), ("other", "SIDE-right")] {
            let text = f
                .run(&["capture", "-s", "work", "-b", pane, "--trim"], 0)
                .await;
            assert_eq!(text.trim(), expected);
        }
        f.close().await;
    })
    .await
    .unwrap();
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[tokio::test]
async fn local_workspace_tuis_share_the_pane_while_one_opens_an_overlay() {
    timeout(LIMIT, async {
        let (f, _, args) = Fixture::local_workspace().await;
        let other = f.dir.path().join("second");
        std::fs::create_dir(&other).unwrap();
        let a: &[(&str, &[u8])] = &[
            ("READY", b"-a"),
            ("READY-a-b", b"\x02["),
            ("scrollback +", b"q"),
            ("1:", b"-c"),
            ("READY-a-b-c-d", b"\x02d"),
        ];
        let b: &[(&str, &[u8])] = &[
            ("READY-a", b"-b"),
            ("READY-a-b-c", b"-d"),
            ("READY-a-b-c-d", b"\x02d"),
        ];
        let pause = Duration::from_millis(55);
        tokio::join!(
            crate::cli::attach::drive_after(f.dir.path(), args.clone(), a, pause),
            crate::cli::attach::drive_after(&other, args, b, pause),
        );
        let text = f.run(&["capture", "-s", "work", "--trim"], 0).await;
        assert_eq!(text.trim(), "READY-a-b-c-d");
        f.close().await;
    })
    .await
    .unwrap();
}
