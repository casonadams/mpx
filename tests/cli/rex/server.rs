use super::*;

#[tokio::test]
async fn plain_mpx_shares_the_native_session_and_reuses_the_listener() {
    let dir = tempfile::Builder::new()
        .prefix("rx")
        .tempdir_in("/tmp")
        .unwrap();
    let root = dir.path();
    let ep = format!("unix://{}/mpx/rex/control", root.display());
    let cleanup = NativeStartup {
        root,
        endpoint: &ep,
    };
    timeout(LIMIT, async {
        cleanup
            .native(&[
                "new-window",
                "-n",
                "shared",
                "--pty",
                "--",
                "/bin/sh",
                "-c",
                "stty raw -echo; printf READY; exec cat",
            ])
            .await;
        assert!(root.join("mpx/rex/control").exists());
        crate::cli::attach::drive(root, vec![]).await;

        cleanup.native(&["-s", "second", "new-session", "-d"]).await;
        let server = cleanup.shared(&["server", "status", "--json"]).await;
        let sessions = cleanup.shared(&["ls", "--json"]).await;
        for name in ["0", "second"] {
            let socket = mpx::ipc::endpoint_in(&root.join("mpx"), name);
            let mut client = mpx::client::Client::connect(&socket).await.unwrap();
            assert_eq!(
                u64::from(client.info().await.unwrap().pid),
                server["pid"].as_u64().unwrap()
            );
            assert!(
                sessions["sessions"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|s| s["label"] == name && s["mpx_native_socket"] == socket)
            );
        }
        cleanup.native(&["-s", "second", "kill-session"]).await;
        let remaining = cleanup.shared(&["ls", "--json"]).await;
        assert_eq!(remaining["sessions"].as_array().unwrap().len(), 1);
        assert_eq!(remaining["sessions"][0]["label"], "0");
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn restarting_the_server_closes_and_restores_its_native_sessions() {
    let dir = tempfile::Builder::new()
        .prefix("rx")
        .tempdir_in("/tmp")
        .unwrap();
    let root = dir.path();
    let ep = format!("unix://{}/mpx/rex/control", root.display());
    let cleanup = NativeStartup {
        root,
        endpoint: &ep,
    };
    timeout(LIMIT, async {
        let mut server = isolated_cli(root).args(["server", "run"]).spawn().unwrap();
        let target = rex::remote::Endpoint::parse(&ep).unwrap();
        while target.dial(false).await.is_err() {
            assert!(
                server.try_wait().unwrap().is_none(),
                "server exited before listening"
            );
            tokio::task::yield_now().await;
        }
        cleanup
            .native(&["new-window", "--pty", "--", "/bin/cat"])
            .await;
        let before = cleanup.shared(&["server", "status", "--json"]).await;
        let sessions = cleanup.shared(&["ls", "--json"]).await;
        cleanup.native(&["server", "stop"]).await;
        assert!(server.wait().await.unwrap().success());
        assert!(!root.join("mpx/0.sock").exists());
        cleanup.native(&["server", "start"]).await;
        let restarted = cleanup.shared(&["server", "status", "--json"]).await;
        assert_ne!(before["instance_id"], restarted["instance_id"]);
        let restored = cleanup.shared(&["ls", "--json"]).await;
        assert_eq!(
            restored["sessions"][0]["session_id"],
            sessions["sessions"][0]["session_id"]
        );
        let mut native =
            mpx::client::Client::connect(&mpx::ipc::endpoint_in(&root.join("mpx"), "0"))
                .await
                .unwrap();
        assert_eq!(native.info().await.unwrap().windows, 1);
    })
    .await
    .unwrap();
}

struct NativeStartup<'a> {
    root: &'a Path,
    endpoint: &'a str,
}

impl NativeStartup<'_> {
    async fn native(&self, args: &[&str]) {
        let mut cmd = isolated_cli(self.root);
        cmd.args(args);
        checked_output(cmd, 0).await;
    }

    async fn shared(&self, args: &[&str]) -> Value {
        let text = checked_output(Fixture::command_at(self.root, self.endpoint, args), 0).await;
        serde_json::from_str(&text).unwrap()
    }
}

impl Drop for NativeStartup<'_> {
    fn drop(&mut self) {
        let _ = Fixture::command_at(self.root, self.endpoint, &["server", "stop"])
            .as_std_mut()
            .output();
    }
}

#[tokio::test]
async fn stop_rejects_ssh_before_dial_and_preserves_active_sessions_with_if_idle() {
    timeout(LIMIT, async {
        let fx = Fixture::start().await;
        let request = fx
            .command(&["-S", "ssh://test@localhost", "server", "stop"])
            .env("PATH", fx.dir.path())
            .output()
            .await
            .unwrap();
        assert_eq!(request.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&request.stderr).contains("local server"));
        let first = fx.create_session().await;
        fx.run(&["server", "stop", "--if-idle"], 1).await;
        let rows = fx.json(&["api", "call", "mpx.sessions"]).await;
        assert_eq!(rows["sessions"][0]["session_id"], first["session_id"]);
        fx.close().await;
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn log_tail_and_follow_track_rotation_until_the_server_stops() {
    timeout(LIMIT, async {
        let f = Fixture::start().await;
        let ep = format!("unix://{}/test/control", f.dir.path().display());
        let run = |a: &[&str]| {
            let mut cmd = f.command(&["-S", &ep]);
            cmd.args(a);
            cmd
        };
        let mut host = run(&[
            "server",
            "run",
            "--detached-log",
            "--restore=false",
            "--log-level",
            "debug",
            "--state-dir",
            "db",
        ])
        .spawn()
        .unwrap();
        let target = rex::remote::Endpoint::parse(&ep).unwrap();
        while target.dial(false).await.is_err() {
            if let Some(code) = host.try_wait().unwrap() {
                let mut diagnostic = String::new();
                host.stderr
                    .take()
                    .unwrap()
                    .read_to_string(&mut diagnostic)
                    .await
                    .unwrap();
                panic!("server stopped ({code}): {diagnostic}");
            }
            tokio::time::sleep(Duration::from_millis(4)).await;
        }
        let status = run(&["server", "status", "--json"]).output().await.unwrap();
        assert!(
            status.status.success(),
            "status {}: {}",
            status.status,
            String::from_utf8_lossy(&status.stderr)
        );
        let status: Value = serde_json::from_slice(&status.stdout).unwrap();
        let path = f.dir.path().join(status["log_path"].as_str().unwrap());
        let logs = |args: &[&str]| {
            let mut c = run(&["server", "logs", "--state-dir", "db"]);
            c.args(args);
            c
        };
        let all = logs(&["--all"]).output().await.unwrap();
        assert!(String::from_utf8_lossy(&all.stdout).contains("server ready"));
        std::fs::write(&path, format!("old\n{}\nnewest", "log".repeat(3100))).unwrap();
        let mut follow = logs(&["-n", "1", "--follow"]).spawn().unwrap();
        let mut out = BufReader::new(follow.stdout.take().unwrap());
        let mut first = [0; 6];
        out.read_exact(&mut first).await.unwrap();
        assert_eq!(&first, b"newest");
        std::fs::rename(&path, path.with_extension("old")).unwrap();
        assert!(
            run(&["server", "stop"])
                .output()
                .await
                .unwrap()
                .status
                .success()
        );
        assert!(host.wait().await.unwrap().success());
        assert!(follow.wait().await.unwrap().success());
        let mut tail = String::new();
        out.read_to_string(&mut tail).await.unwrap();
        assert!(tail.contains("server stopped"), "{tail}");
        assert!(!tail.contains("newest"));
        for args in [&["--all", "-n2"][..], &["--lines=0"], &["--lines=x"]] {
            assert_eq!(logs(args).output().await.unwrap().status.code(), Some(2))
        }
        f.close().await
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn discard_waits_for_the_final_snapshot_and_refusal_preserves_the_running_session() {
    use std::fs;
    timeout(LIMIT, async {
        let fx = Fixture::with_restore(true).await;
        let sid = fx.create_session().await["session_id"]
            .as_str()
            .unwrap()
            .to_owned();
        let key = mpx::store::component(&sid);
        let state = fx.dir.path().join("state");
        let dir = state.join("rex");
        let host = fs::read(dir.join("host-id")).unwrap();
        let catalog = dir.join("catalog").join(format!("{key}.json"));
        let snapshot = dir.join("sessions").join(&key).join("snapshot.json");
        let unrelated = state.join("snapshot.json");
        fs::write(&unrelated, b"native session").unwrap();

        fx.run(
            &[
                "server",
                "stop",
                "--state-dir",
                "state",
                "--discard",
                "--if-idle",
            ],
            1,
        )
        .await;
        assert!(catalog.is_file());
        let wrong = fx.dir.path().join("other/rex");
        fs::create_dir_all(&wrong).unwrap();
        fs::write(wrong.join("host-id"), [0; 16]).unwrap();
        fx.run(&["server", "stop", "--state-dir", "other", "--discard"], 1)
            .await;
        assert_eq!(fx.run(&["ls", "-q"], 0).await.trim(), sid);

        fx.run(&["server", "stop", "--state-dir", "state", "--discard"], 0)
            .await;
        assert!(!catalog.exists() && !snapshot.exists());
        assert_eq!(fs::read(dir.join("host-id")).unwrap(), host);
        assert_eq!(fs::read(unrelated).unwrap(), b"native session");
        fx.close().await;
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn offline_discard_clears_the_catalog_without_starting_a_server_or_removing_unrelated_files()
{
    use std::fs;
    timeout(LIMIT, async {
        let mut fx = Fixture::with_restore(true).await;
        let sid = fx.create_session().await["session_id"]
            .as_str()
            .unwrap()
            .to_owned();
        fx.run(&["server", "stop"], 0).await;
        (&mut fx.task).await.unwrap().unwrap();
        let root = fx.dir.path().join("state/rex");
        let key = mpx::store::component(&sid);
        let session = root.join("sessions").join(&key);
        let catalog = root.join("catalog").join(format!("{key}.json"));
        let snapshot = session.join("snapshot.json");
        assert!(catalog.is_file() && snapshot.is_file());
        fs::write(session.join("other"), b"saved by user").unwrap();
        fs::write(root.join("hosts.json"), b"hosts").unwrap();
        let path = fx.dir.path().join("run/control");
        assert!(!path.exists());
        for _ in 0..2 {
            fx.run(&["server", "stop", "--state-dir", "state", "--discard"], 0)
                .await;
            assert!(!catalog.exists() && !snapshot.exists() && !path.exists());
            assert_eq!(fs::read(session.join("other")).unwrap(), b"saved by user");
            assert_eq!(fs::read(root.join("hosts.json")).unwrap(), b"hosts");
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn reusing_a_server_warns_about_unapplied_environment_names_without_disclosing_values() {
    timeout(LIMIT, async {
        let fx = Fixture::start().await;
        let result = fx
            .command(&[
                "server",
                "start",
                "--json",
                "--env",
                "SERVICE_TEST_KEY",
                "--env",
                "EXAMPLE=other-secret",
            ])
            .env("SERVICE_TEST_KEY", "private-value")
            .output()
            .await
            .unwrap();
        assert!(result.status.success());
        let text = String::from_utf8(result.stderr).unwrap();
        assert!(text.contains("SERVICE_TEST_KEY") && text.contains("EXAMPLE"));
        assert!(!text.contains("private-value") && !text.contains("other-secret"));
        fx.run(&["server", "start", "--env", "MISSING_MPX_TEST_KEY"], 2)
            .await;
        fx.close().await;
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn private_listeners_share_a_host_and_drop_only_the_sockets_they_created() {
    use std::os::unix::fs::PermissionsExt;
    timeout(LIMIT, async {
        let f = Fixture::start().await;
        let root = f.dir.path().join("also");
        let endpoints =
            ["main", "two", "three"].map(|key| format!("unix://{}/{key}", root.display()));
        let [main, second, third] = &endpoints;
        let run = [
            "-S",
            main,
            "server",
            "run",
            "--state-dir",
            "other-state",
            "--restore=false",
            "--extra-listen",
            second,
            "--extra-listen",
        ];
        for bad in ["ssh://test", "http://127.0.0.1:0", main, &f.ep] {
            let result = f.command(&run).arg(bad).output().await.unwrap();
            assert!(!result.status.success(), "unexpected listener {bad}");
            assert!(!root.join("main").exists() && !root.join("two").exists());
        }
        let mut child = f.command(&run).arg(third).spawn().unwrap();
        while !root.join("three").exists() {
            assert!(child.try_wait().unwrap().is_none());
            tokio::task::yield_now().await;
        }
        let created = f
            .json(&[
                "-S",
                second,
                "new",
                "Shared",
                "--shell=none",
                "--json",
                "--",
                "/bin/cat",
            ])
            .await;
        let detail = f.json(&["-S", third, "server", "status", "--json"]).await;
        assert_eq!(detail["endpoint"], *third);
        let listeners = detail["listeners"].as_array().unwrap();
        assert_eq!(listeners.len(), 3);
        for (i, ep) in endpoints.iter().enumerate() {
            assert_eq!(listeners[i]["endpoint"], *ep);
            assert_eq!(listeners[i].get("primary").is_some(), i == 0);
            let path = Path::new(ep.strip_prefix("unix://").unwrap());
            assert_eq!(
                std::fs::metadata(path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        let me = f.json(&["-S", second, "whoami", "--json"]).await;
        assert_eq!(me["endpoint"], *second);
        assert_eq!(me["instance_id"], detail["instance_id"]);
        assert_eq!(
            f.json(&["-S", main, "ls", "--json"]).await["sessions"][0]["session_id"],
            created["session_id"]
        );
        f.run(&["-S", third, "server", "stop"], 0).await;
        assert!(child.wait().await.unwrap().success());
        for ep in endpoints {
            assert!(
                !Path::new(ep.strip_prefix("unix://").unwrap()).exists(),
                "{ep}"
            );
        }
        assert_eq!(
            f.json(&["server", "status", "--json"]).await["session_count"],
            0
        );
        f.close().await;
    })
    .await
    .unwrap()
}
