use super::*;

#[test]
fn embedded_desktop_obeys_the_same_route_and_rejects_incomplete_targets() {
    use mpx::cli::main_entry_with_gui;
    use rex::{remote::Endpoint, workspace::Launch};
    let argv = [
        "mpx",
        "-S",
        "studio",
        "gui",
        "work $HOME",
        "--autostart=false",
    ];
    let code = main_entry_with_gui(argv.map(String::from).to_vec(), |args| {
        let launch = Launch::new(
            &args,
            Endpoint::Local("local".into()),
            Some("fallback"),
            true,
        )?;
        assert_eq!(launch.host, "studio");
        assert_eq!(launch.session.as_deref(), Some("work $HOME"));
        assert!(!launch.autostart);
        Ok(23)
    });
    assert_eq!(code, 23);

    let argv = ["mpx", "gui", "--autostart=false", "-S"];
    assert_eq!(
        main_entry_with_gui(argv.map(String::from).to_vec(), |_| panic!(
            "invalid GUI target"
        )),
        2
    );
}

#[tokio::test]
async fn rex_hosts_and_the_account_server_api_share_a_single_directory() {
    timeout(LIMIT, async {
        let fx = Fixture::home().await;
        let added = fx.run(&["hosts", "add", "test", &fx.ep], 0).await;
        assert_eq!(added.trim(), "Added test.");
        let directory = fx.json(&["api", "call", "hosts.list"]).await;
        let id = &directory["hosts"][0]["id"];
        assert_eq!(directory["hosts"][0]["label"], "test");
        assert!(id.as_str().unwrap().starts_with("host:"));
        fx.run(&["hosts", "edit", "test", "--label", "build"], 0)
            .await;
        let after = fx.json(&["hosts", "list", "--json"]).await;
        assert_eq!(after["hosts"][0]["host"]["label"], "build");
        assert_eq!(&after["hosts"][0]["host"]["id"], id);
        assert_eq!(after["home"]["endpoint"], fx.ep);
        assert!(fx.run(&["hosts", "list"], 0).await.contains("build"));
        assert!(fx.run(&["hosts", "check"], 0).await.contains("reachable"));
        fx.run(&["hosts", "add", "BUILD", &fx.ep], 1).await;
        fx.run(&["hosts", "remove", "missing"], 1).await;
        assert_eq!(
            fx.json(&["hosts", "check", "build", "--json"]).await["hosts"][0]["status"],
            "reachable"
        );
        fx.run(&["hosts", "remove", "build"], 0).await;
        assert!(!fx.dir.path().join("state/peers/hosts.json").exists());
        assert_eq!(
            fx.json(&["hosts", "--json"]).await["hosts"]
                .as_array()
                .unwrap()
                .len(),
            0
        );
        fx.close().await;
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn a_missing_forwarded_socket_is_never_replaced_with_a_local_server() {
    timeout(LIMIT, async {
        let fx = Fixture::home().await;
        let remote = fx.create_session().await;
        let path = fx.dir.path().join("missing");
        let tunnel = format!("unix://{}", path.display());
        fx.run(&["hosts", "add", "fallback", &tunnel, &fx.ep], 0)
            .await;
        let rows = fx
            .json(&["-S", "fallback", "--autostart=true", "ls", "--json"])
            .await;
        assert_eq!(rows["sessions"][0]["session_id"], remote["session_id"]);
        assert!(!path.exists());
        let reachable = fx.json(&["hosts", "check", "fallback", "--json"]).await;
        let row = &reachable["hosts"][0];
        assert_eq!(row["status"], "reachable");
        assert_eq!(row["endpoint"], fx.ep);
        assert_eq!(row["attempts"][0]["endpoint"], tunnel);
        assert!(row["attempts"][0]["error"].is_string());
        assert_eq!(row["attempts"][1]["endpoint"], fx.ep);
        fx.run(&["hosts", "edit", "fallback", "--endpoint", &tunnel], 0)
            .await;
        let checked = fx.json(&["hosts", "check", "fallback", "--json"]).await;
        assert_eq!(checked["hosts"][0]["status"], "unreachable_from_here");
        assert_eq!(checked["hosts"][0]["attempts"][0]["endpoint"], tunnel);
        fx.run(&["-S", "fallback", "--autostart=true", "ls"], 1)
            .await;
        assert!(!path.exists());
        fx.close().await;
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn inherited_rex_target_applies_only_to_rex_commands_and_yields_to_explicit_overrides() {
    timeout(LIMIT, async {
        let home = Fixture::home().await;
        let peer = Fixture::start().await;
        let expected = peer.json(&["server", "status", "--json"]).await;
        let local = home.json(&["server", "status", "--json"]).await;
        assert_ne!(expected["instance_id"], local["instance_id"]);
        for (args, override_mpx, want) in [
            (&["rex"][..], false, &expected),
            (&[][..], false, &local),
            (&["rex"][..], true, &local),
            (&["rex", "-S", "Local"][..], false, &local),
        ] {
            let root = home.dir.path();
            let mut command = Command::new(env!("CARGO_BIN_EXE_mpx"));
            command
                .current_dir(root)
                .env_clear()
                .envs(std::env::var_os("LLVM_PROFILE_FILE").map(|p| ("LLVM_PROFILE_FILE", p)))
                .env("HOME", root)
                .env("XDG_RUNTIME_DIR", root)
                .env("XDG_STATE_HOME", root)
                .env("XDG_CONFIG_HOME", root)
                .env("REX_SERVER", &peer.ep)
                .env("REX_AUTOSTART", "0")
                .args(args)
                .args(["server", "status", "--json"])
                .kill_on_drop(true);
            if override_mpx {
                command.env("MPX_REX_SERVER", &home.ep);
            }
            let output = command.output().await.unwrap();
            assert!(
                output.status.success(),
                "{args:?}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            let status: Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(status["instance_id"], want["instance_id"], "{args:?}");
        }
        peer.close().await;
        home.close().await;
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn an_explicit_rex_tui_target_uses_the_account_directory_without_importing_the_host() {
    timeout(LIMIT, async {
        let home = Fixture::home().await;
        let peer = Fixture::start().await;
        let absent = format!("unix://{}/missing", home.dir.path().display());
        home.run(&["hosts", "add", "Build", &absent, &peer.ep], 0)
            .await;
        peer.json(&[
            "new",
            "remote",
            "--shell=none",
            "--json",
            "--",
            "/bin/sh",
            "-c",
            "stty raw -echo; printf READY; exec cat",
        ])
        .await;
        let args = [
            "rex",
            "tui",
            "-S",
            "build",
            "-s",
            "remote",
            "--autostart=false",
        ]
        .map(String::from)
        .to_vec();
        crate::cli::attach::drive(home.dir.path(), args).await;
        assert!(
            peer.run(&["capture", "-s", "remote", "--trim"], 0)
                .await
                .contains("READY-key-paste")
        );
        assert!(!home.dir.path().join("missing").exists());
        assert!(!home.dir.path().join("mpx/peers/hosts.json").exists());
        peer.close().await;
        home.close().await;
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn desktop_launcher_preserves_target_boundaries_and_exit_status() {
    use rex::cli::{Args, desktop};
    let dir = tempfile::tempdir().unwrap();
    let native = dir.path().join("mpx-gui");
    let cli = dir.path().join("mpx");
    crate::cli::fixture::link_tool("mpx-gui", &native);
    let args =
        Args::parse(&["gui", "-Sremote", "work $HOME", "--autostart=false"].map(String::from))
            .unwrap();
    let result = tokio::task::spawn_blocking(move || desktop(&args, &cli));
    assert_eq!(timeout(LIMIT, result).await.unwrap().unwrap().unwrap(), 23);
}

#[tokio::test]
async fn ssh_passwords_never_enter_the_directory_or_device_profiles() {
    timeout(LIMIT, async {
        let fx = Fixture::home().await;
        let addr = "ssh://dev:sample-secret@build.invalid";
        let add = ["hosts", "add", "Build", addr];
        let body = serde_json::json!({"host":{"label":"Build","endpoints":[addr]}}).to_string();
        let mut local = fx.command(&add);
        local.arg0("mpx");
        for mut cmd in [
            local,
            fx.command(&add),
            fx.command(&["api", "call", "hosts.put", &body]),
        ] {
            let output = cmd.output().await.unwrap();
            assert!(!output.status.success());
            assert!(!String::from_utf8_lossy(&output.stderr).contains("sample-secret"));
            assert!(output.stdout.is_empty());
        }
        assert!(!fx.dir.path().join("state/peers/hosts.json").exists());
        let listed = fx.json(&["api", "call", "hosts.list"]).await;
        assert_eq!(listed["hosts"].as_array().unwrap().len(), 0);
        fx.close().await;
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn device_profiles_work_offline_and_override_a_same_named_directory_entry() {
    timeout(LIMIT, async {
        let fx = Fixture::home().await;
        let missing = format!("unix://{}/absent", fx.dir.path().display());
        fx.run(&["hosts", "add", "studio", &missing], 0).await;
        let local = |args: &[&str]| {
            let mut cmd = fx.command(args);
            cmd.arg0("mpx");
            cmd
        };
        let added = local(&["hosts", "add", "studio", &fx.ep])
            .output()
            .await
            .unwrap();
        assert!(added.status.success());
        let listed = local(&["hosts", "--json"]).output().await.unwrap();
        let device: Value = serde_json::from_slice(&listed.stdout).unwrap();
        assert_eq!(device["hosts"][0]["label"], "studio");
        let home = fx.json(&["hosts", "--json"]).await;
        assert_eq!(home["hosts"][0]["host"]["endpoints"][0], missing);
        let sid = fx.create_session().await["session_id"].clone();
        assert_eq!(
            fx.json(&["-S", "studio", "ls", "--json"]).await["sessions"][0]["session_id"],
            sid
        );
        let checked = local(&["hosts", "check", "studio", "--json"])
            .output()
            .await
            .unwrap();
        assert!(checked.status.success());
        let result: Value = serde_json::from_slice(&checked.stdout).unwrap();
        assert_eq!(result["hosts"][0]["ok"], true);
        assert_eq!(result["hosts"][0]["endpoint"], fx.ep);
        assert!(
            local(&["hosts", "edit", "studio", "--label", "local-dev"])
                .output()
                .await
                .unwrap()
                .status
                .success()
        );
        assert!(
            String::from_utf8(local(&["hosts", "list"]).output().await.unwrap().stdout)
                .unwrap()
                .contains("local-dev")
        );
        assert!(
            local(&["hosts", "remove", "local-dev"])
                .output()
                .await
                .unwrap()
                .status
                .success()
        );
        fx.close().await;
    })
    .await
    .unwrap()
}
