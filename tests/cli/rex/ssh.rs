use super::*;

// Re-executed only by the isolated SSH fixture. The master owns the Unix
// listeners; the control request adds one forwarding route to that master.
#[test]
fn ssh_forward_fixture_process() {
    use std::os::unix::fs::PermissionsExt;
    use tokio::net::{UnixListener, UnixStream};
    let Ok(role) = std::env::var("SSH_FIXTURE_ROLE") else {
        return;
    };
    let control = std::env::var("SSH_FIXTURE_CONTROL").unwrap();
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            if role == "request" {
                let mut stream = UnixStream::connect(control).await.unwrap();
                stream
                    .write_all(std::env::var("SSH_FIXTURE_FORWARD").unwrap().as_bytes())
                    .await
                    .unwrap();
                stream.shutdown().await.unwrap();
                let mut response = [0];
                stream.read_exact(&mut response).await.unwrap();
                assert_eq!(response[0], 1);
                return;
            }
            assert_eq!(role, "master");
            let directory = Path::new(&control).parent().unwrap();
            assert_eq!(
                std::fs::metadata(directory).unwrap().permissions().mode() & 0o777,
                0o700
            );
            let listener = UnixListener::bind(control).unwrap();
            let (mut request, _) = listener.accept().await.unwrap();
            let mut route = String::new();
            request.read_to_string(&mut route).await.unwrap();
            let (local, remote) = route.split_once(':').unwrap();
            let forward = UnixListener::bind(local).unwrap();
            request.write_all(&[1]).await.unwrap();
            loop {
                let (mut client, _) = forward.accept().await.unwrap();
                let remote = remote.to_owned();
                tokio::spawn(async move {
                    let mut server = UnixStream::connect(remote).await.unwrap();
                    let _ = tokio::io::copy_bidirectional(&mut client, &mut server).await;
                });
            }
        });
}

#[tokio::test]
async fn explicit_ssh_socket_forwards_without_remote_helper() {
    timeout(LIMIT, async {
        let f = Fixture::start().await;
        f.create_session().await;
        let root = f.dir.path();
        f.ssh("forward");
        let remote = f.ep.strip_prefix("unix://").unwrap();
        let address = format!("ssh://build{remote}");
        let output = Fixture::command_at(root, &address, &["ls", "--json"])
            .env("TMPDIR", root)
            .env("PATH", root)
            .env("SSH_FIXTURE_BIN", std::env::current_exe().unwrap())
            .output()
            .await
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let sessions: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert!(sessions.to_string().contains("project"), "{sessions}");
        let routes = std::fs::read_to_string(root.join("forward-routes")).unwrap();
        let mut lines = routes.lines();
        let control = lines.next().unwrap().strip_prefix("master ").unwrap();
        let request = lines.next().unwrap().strip_prefix("forward ").unwrap();
        assert!(lines.next().is_none());
        let forward = request.strip_prefix(&format!("{control} ")).unwrap();
        let (local, destination) = forward.split_once(':').unwrap();
        assert_eq!(destination, remote);
        let directory = Path::new(local).parent().unwrap();
        assert_eq!(Path::new(control).parent(), Some(directory));
        // The CLI has exited, so both the master and its private sockets
        // must already be gone.
        assert!(!directory.exists());
        f.close().await;
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn ssh_command_named_rex_starts_one_server_and_honors_no_autostart() {
    timeout(LIMIT, async {
        let dir = tempfile::Builder::new()
            .prefix("rx")
            .tempdir_in("/tmp")
            .unwrap();
        let root = dir.path();
        // Check both installation methods. The optional binary must
        // autostart itself without recursively adding a rex subcommand.
        #[cfg(feature = "rex-cli")]
        let rex = Path::new(env!("CARGO_BIN_EXE_rex"));
        #[cfg(not(feature = "rex-cli"))]
        let rex = {
            let path = root.join("bin/rex");
            std::fs::create_dir(path.parent().unwrap()).unwrap();
            std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_mpx"), &path).unwrap();
            path
        };
        let socket = root.join("run/control");
        let endpoint = format!("unix://{}", socket.display());
        let command = |args: &[&str]| {
            let mut cmd = Command::new(rex.as_os_str());
            cmd.current_dir(root)
                .env_clear()
                .envs(std::env::var_os("LLVM_PROFILE_FILE").map(|p| ("LLVM_PROFILE_FILE", p)))
                .env("HOME", root)
                .env("XDG_RUNTIME_DIR", root)
                .env("XDG_CONFIG_HOME", root)
                .env("XDG_STATE_HOME", root)
                .env("SHELL", "/bin/sh")
                .env("PATH", "/usr/bin:/bin")
                .env("REX_SERVER", &endpoint)
                .env("REX_AUTOSTART", "0")
                .arg("--timeout=800ms")
                .args(args)
                .kill_on_drop(true);
            cmd
        };
        let disabled = command(&["ls"]).output().await.unwrap();
        assert_eq!(disabled.status.code(), Some(4));
        assert!(!socket.exists());
        let start = command(&[
            "server",
            "start",
            "--restore=false",
            "--json",
            "--log-format=json",
            "--log-max-size=8KiB",
        ])
        .output()
        .await
        .unwrap();
        let status = command(&["__internal", "autostart-status"])
            .output()
            .await
            .unwrap();
        let stop = command(&["server", "stop"]).output().await.unwrap();
        for result in [&start, &status, &stop] {
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
        }
        let started: Value = serde_json::from_slice(&start.stdout).unwrap();
        let current: Value = serde_json::from_slice(&status.stdout).unwrap();
        assert_eq!(started["endpoint"], endpoint);
        assert_eq!(started["instance_id"], current["instance_id"]);
        assert_eq!(current["api_revision"], rex::REVISION);
        assert_eq!(current["log_path"], started["log_path"]);
        let path = Path::new(started["log_path"].as_str().unwrap());
        assert!(path.starts_with(root) && path.is_file());
        while socket.exists() {
            tokio::time::sleep(Duration::from_millis(4)).await;
        }
        let logs = command(&["server", "logs", "--follow", "-n1"])
            .output()
            .await
            .unwrap();
        assert!(
            logs.status.success(),
            "{}",
            String::from_utf8_lossy(&logs.stderr)
        );
        let last: Value = serde_json::from_slice(&logs.stdout).unwrap();
        assert_eq!(last["msg"], "server stopped");
        assert_eq!(last["pid"], started["pid"]);
        assert!(!socket.exists());
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn interactive_ssh_uses_private_channels_and_can_attach_on_a_single_channel_host() {
    timeout(LIMIT, async {
        let f = Fixture::start().await;
        let sid = f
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
        let root = f.dir.path();
        f.ssh("single");
        let args = [
            "tui",
            "-S",
            "ssh://build",
            "-s",
            "work",
            "--autostart=false",
        ]
        .map(String::from)
        .to_vec();
        crate::cli::attach::drive(root, args).await;
        let data = f
            .run(
                &[
                    "capture",
                    "-s",
                    sid["session_id"].as_str().unwrap(),
                    "--trim",
                ],
                0,
            )
            .await;
        assert_eq!(data.matches("READY-key-paste").count(), 1);
        let trace = std::fs::read_to_string(root.join("routes")).unwrap();
        let routes = trace.lines().collect::<Vec<_>>();
        let path = Path::new(routes[0].strip_prefix("yes ").unwrap());
        assert!(path.starts_with(root));
        assert_eq!(routes[1].strip_prefix("no "), path.to_str());
        assert_eq!(routes[2], "no none");
        assert!(
            !path.parent().unwrap().exists(),
            "private master directory leaked on detach"
        );
        f.close().await;
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn desktop_ssh_helper_serves_private_channels_and_revokes_them_on_parent_eof() {
    use std::os::unix::fs::PermissionsExt;
    timeout(LIMIT, async {
        let f = Fixture::start().await;
        let root = f.dir.path();
        f.ssh("fallback");
        let mut p = f
            .command(&["__internal", "ssh-tunnel", "ssh://build", "--no-prompt"])
            .env("TMPDIR", root)
            .env("PATH", root)
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(p.stdout.take().unwrap()).lines();
        let ready: Value =
            serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
        assert_eq!(ready["type"], "ready", "{ready}");
        assert_eq!(ready["version"], 1);
        assert_eq!(ready["network"], "unix");
        assert_eq!(ready["host"], "ssh://build");
        assert_eq!(ready["remote_socket"], f.ep.trim_start_matches("unix://"));
        let path = Path::new(ready["socket"].as_str().unwrap());
        assert!(path.starts_with(root));
        assert_eq!(
            std::fs::metadata(path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let mut streams = Vec::new();
        for _ in 0..2 {
            let ep = mpx::rex::remote::Endpoint::Local(path.display().to_string());
            let mut channel = ep
                .dial(false)
                .await
                .unwrap()
                .control(LIMIT, "app")
                .await
                .unwrap();
            let status = channel
                .call("server.status", serde_json::json!({}))
                .await
                .unwrap();
            assert_eq!(status["api_revision"], 31);
            streams.push(channel);
        }
        let helpers = std::fs::read_to_string(root.join("helpers")).unwrap();
        assert_eq!(helpers.lines().filter(|h| *h == "rex").count(), 1);
        assert_eq!(
            helpers.lines().filter(|h| *h == "~/.local/bin/rex").count(),
            3
        );
        drop(p.stdin.take());
        assert!(p.wait().await.unwrap().success());
        assert!(!path.parent().unwrap().exists());
        for mut c in streams {
            assert!(
                c.call("server.status", serde_json::json!({}))
                    .await
                    .is_err()
            );
        }
        f.close().await;
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn desktop_ssh_failure_is_machine_readable_without_ssh_banner_or_key_details() {
    timeout(LIMIT, async {
        let f = Fixture::start().await;
        let root = f.dir.path();
        f.ssh("auth");
        for (uri, kind) in [("ssh://build", "auth"), ("unix:///missing", "address")] {
            let mut p = f
                .command(&["__internal", "ssh-tunnel", uri, "--no-prompt"])
                .env("TMPDIR", root)
                .env("PATH", root)
                .stdin(Stdio::piped())
                .spawn()
                .unwrap();
            let mut lines = BufReader::new(p.stdout.take().unwrap()).lines();
            let line = lines.next_line().await.unwrap().unwrap();
            let response: Value = serde_json::from_str(&line).unwrap();
            assert_eq!(response["type"], "exit");
            assert_eq!(response["error_kind"], kind);
            assert!(!line.contains("private details"));
            assert_eq!(p.wait().await.unwrap().code(), Some(1));
        }
        assert_eq!(
            std::fs::read_to_string(root.join("attempts")).unwrap(),
            "run\n"
        );
        f.close().await;
    })
    .await
    .unwrap()
}
