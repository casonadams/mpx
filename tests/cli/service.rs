//! Disposable systemd user-manager fixtures. No test contacts the real manager.
use mpx::rex::remote::Endpoint;
use serde_json::{Value, json};
use std::os::fd::AsRawFd;
use std::os::unix::{fs::PermissionsExt, net::UnixListener};
use std::{
    fs,
    path::Path,
    process::{Output, Stdio},
    time::Duration,
};
use tokio::{process::Command, time::timeout};

const LIMIT: Duration = Duration::from_millis(1750);

fn fixture() -> tempfile::TempDir {
    let dir = tempfile::Builder::new()
        .prefix("mx")
        .tempdir_in("/tmp")
        .unwrap();
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let file = dir.path().join("systemctl");
    super::fixture::link_tool("systemctl", &file);
    std::os::unix::fs::symlink(file, dir.path().join("loginctl")).unwrap();
    dir
}

fn env(cmd: &mut Command, dir: &Path) {
    cmd.env_clear()
        .envs(std::env::var_os("LLVM_PROFILE_FILE").map(|p| ("LLVM_PROFILE_FILE", p)))
        .env("HOME", dir)
        .env("PATH", dir)
        .env("XDG_RUNTIME_DIR", dir)
        .env("XDG_CONFIG_HOME", dir)
        .env("MPX_STATE_DIR", dir.join("state"))
        .env("SHELL", "/bin/sh")
        .current_dir(dir)
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
}

async fn command(dir: &Path, args: &[&str]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_mpx"));
    env(&mut cmd, dir);
    cmd.arg0("rex")
        .args(["server"])
        .args(args)
        .output()
        .await
        .unwrap()
}

#[tokio::test]
async fn account_unit_preview_escapes_arguments_without_running_a_manager() {
    timeout(LIMIT, async {
        let temp = fixture();
        let dir = temp.path();
        let units = dir.join("systemd/user");
        let calls = dir.join("calls");
        let plan = command(
            dir,
            &[
                "install",
                "--dry-run",
                "--",
                "--config",
                "/tmp/a %t$VALUE.lua",
            ],
        )
        .await;
        let text = String::from_utf8(plan.stdout).unwrap();
        assert!(
            text.contains("\"--config=/tmp/a %%t$$VALUE.lua\""),
            "{text}"
        );
        assert!(!calls.exists() && !units.exists());
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn reinstallation_updates_server_options_and_can_enable_lingering() {
    timeout(LIMIT, async {
        let temp = fixture();
        let dir = temp.path();
        let units = dir.join("systemd/user");
        let service = units.join("mpx-rex.service");
        let socket = units.join("mpx-rex.socket");
        let calls = dir.join("calls");
        let result = command(
            dir,
            &[
                "install",
                "--user",
                "--json",
                "--",
                "--no-fs",
                "--max-windows=8",
            ],
        )
        .await;
        assert!(result.status.success(), "{:?}", result.stderr);
        let info: Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(info["systemd"]["socket"], json!(socket));
        let first = fs::read_to_string(&service).unwrap();
        assert!(first.contains("server run --listen unix://%t/mpx/rex/control"));
        assert!(first.contains("--no-fs=true") && first.contains("--max-windows=8"));
        assert!(
            fs::read_to_string(&socket)
                .unwrap()
                .contains("SocketMode=0600")
        );
        let trace = fs::read_to_string(&calls).unwrap();
        assert!(trace.contains("--user --no-ask-password enable --now mpx-rex.socket"));
        assert!(!trace.contains("enable-linger"));
        let reinstalled = command(dir, &["install", "--json"]).await;
        assert!(
            fs::read_to_string(&calls)
                .unwrap()
                .contains("enable-linger")
        );
        assert_eq!(
            serde_json::from_slice::<Value>(&reinstalled.stdout).unwrap()["linger_enabled"],
            true
        );
        assert!(
            !fs::read_to_string(&service)
                .unwrap()
                .contains("--no-fs=true")
        );
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn remove_only_the_managed_service_and_preserve_lingering() {
    timeout(LIMIT, async {
        let temp = fixture();
        let dir = temp.path();
        let service = dir.join("systemd/user/mpx-rex.service");
        let socket = dir.join("systemd/user/mpx-rex.socket");
        let calls = dir.join("calls");
        assert!(command(dir, &["install", "--user"]).await.status.success());
        assert!(
            command(dir, &["uninstall", "--user"])
                .await
                .status
                .success()
        );
        assert!(!service.exists() && !socket.exists());
        let trace = fs::read_to_string(&calls).unwrap();
        assert!(trace.contains("disable --now mpx-rex.socket"));
        assert!(trace.contains("stop mpx-rex.service"));
        assert!(!trace.contains("disable-linger"));
        assert!(command(dir, &["uninstall"]).await.status.success());
        assert_eq!(fs::read_to_string(&calls).unwrap(), trace);
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn rejected_activation_restores_the_previous_unit_and_protects_local_edits() {
    timeout(LIMIT, async {
        let temp = fixture();
        let dir = temp.path();
        let service = dir.join("systemd/user/mpx-rex.service");
        let calls = dir.join("calls");
        assert!(command(dir, &["install", "--user"]).await.status.success());
        fs::write(dir.join("reject"), "").unwrap();
        let original = fs::read(&service).unwrap();
        let update = command(dir, &["install", "--user", "--", "--no-fs"]).await;
        assert!(!update.status.success());
        assert_eq!(fs::read(&service).unwrap(), original);
        let trace = fs::read_to_string(&calls).unwrap();
        fs::write(&service, [&original[..], b"# private changes\n"].concat()).unwrap();
        assert!(!command(dir, &["uninstall"]).await.status.success());
        assert!(
            fs::read_to_string(&service)
                .unwrap()
                .ends_with("# private changes\n")
        );
        assert!(!command(dir, &["install", "--user"]).await.status.success());
        assert_eq!(fs::read_to_string(&calls).unwrap(), trace);
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn installation_preserves_a_detached_listener_and_refuses_a_remote_or_unusable_target() {
    timeout(LIMIT, async {
        let temp = fixture();
        let dir = temp.path();
        for args in [
            &["install", "-S", "ssh://you@example.invalid"][..],
            &["install", "--", "--config", "../relative"],
            &["install", "--", "--listen", "unix:///tmp/other"],
            &["install", "--", "--state-dir", "/tmp/one\nExecStart=two"],
            &["install", "--", "--max-panes", "many"],
        ] {
            assert!(!command(dir, args).await.status.success(), "{args:?}");
        }
        assert!(!dir.join("calls").exists());
        let path = dir.join("mpx/rex/control");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let _listener = UnixListener::bind(&path).unwrap();
        assert!(!command(dir, &["install"]).await.status.success());
        assert!(!dir.join("systemd").exists());
        assert!(std::os::unix::net::UnixStream::connect(&path).is_ok());
    })
    .await
    .unwrap()
}

fn activated(dir: &Path, manager: &UnixListener, path: &Path) -> Command {
    let mut cmd = Command::new("/bin/sh");
    env(&mut cmd, dir);
    cmd.args([
        "-c",
        r#"export LISTEN_PID=$$ LISTEN_FDS=1; exec "$@""#,
        "sh",
        env!("CARGO_BIN_EXE_mpx"),
        "server",
        "run",
        "--restore=false",
        "--listen",
    ])
    .arg(format!("unix://{}", path.display()));
    let fd = manager.as_raw_fd();
    // SAFETY: only async-signal-safe fd operations in the child. Keep the
    // borrowed listener open in the parent until the command has spawned.
    unsafe {
        cmd.pre_exec(move || {
            if libc::dup2(fd, 3) < 0 || libc::fcntl(3, libc::F_SETFD, 0) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    cmd
}

#[tokio::test]
async fn activation_rejects_the_wrong_address_or_insecure_permissions() {
    timeout(LIMIT, async {
        let dir = fixture();
        let path = dir.path().join("listener");
        let manager = UnixListener::bind(&path).unwrap();
        let wrong = dir.path().join("other");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        let wrong_address = activated(dir.path(), &manager, &wrong)
            .output()
            .await
            .unwrap();
        assert!(!wrong_address.status.success() && !wrong.exists());
        fs::set_permissions(&path, fs::Permissions::from_mode(0o666)).unwrap();
        assert!(
            !activated(dir.path(), &manager, &path)
                .output()
                .await
                .unwrap()
                .status
                .success()
        );
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn activation_serves_an_already_queued_connection_and_keeps_the_managers_listener() {
    timeout(LIMIT, async {
        let dir = fixture();
        let path = dir.path().join("listener");
        let manager = UnixListener::bind(&path).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        let ep = Endpoint::Local(path.to_string_lossy().into_owned());
        for _ in 0..2 {
            let transport = ep.dial(false).await.unwrap();
            let mut process = activated(dir.path(), &manager, &path).spawn().unwrap();
            let mut c = tokio::select! {
                value = transport.control(LIMIT, "cli") => value.unwrap(),
                result = process.wait() => {
                    let output = process.wait_with_output().await.unwrap();
                    panic!("service exited before accepting a client {result:?} {}", String::from_utf8_lossy(&output.stderr))
                }
            };
            let status = c.call("server.status", json!({})).await.unwrap();
            assert_eq!(status["listeners"][0]["endpoint"], ep.uri());
            c.call("server.stop", json!({})).await.unwrap();
            c.close().await;
            let result = process.wait_with_output().await.unwrap();
            assert!(result.status.success(), "{:?}", result.stderr);
            assert!(path.exists());
        }
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn a_failed_first_activation_withdraws_the_enablement_and_staged_units() {
    timeout(LIMIT, async {
        let temp = fixture();
        let dir = temp.path();
        fs::write(dir.join("reject"), "").unwrap();
        let install = command(dir, &["install"]).await;
        assert!(!install.status.success());
        let trace = fs::read_to_string(dir.join("calls")).unwrap();
        assert!(trace.contains("disable --now mpx-rex.socket"));
        assert!(!trace.contains("enable-linger"));
        assert!(!dir.join("systemd/user/mpx-rex.socket").exists());
        assert!(!dir.join("systemd/user/mpx-rex.service").exists());
    })
    .await
    .unwrap()
}
