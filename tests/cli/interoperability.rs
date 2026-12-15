//! Optional two-way interoperability with a separately installed Rex.
//! Both processes get a private home and an explicit socket. No lookup,
//! autostart or teardown of the operator's own server is permitted.
use mpx::rex::{
    remote::Endpoint,
    workspace::{Connect, Update},
};
use mpx::vt::VtScreen;
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{process::Command, time::timeout};

struct Program<'a> {
    exe: &'a Path,
    home: &'a Path,
    endpoint: &'a str,
}

impl Program<'_> {
    fn command(&self) -> Command {
        let mut cmd = Command::new(self.exe);
        cmd.env_clear()
            .env("HOME", self.home)
            .env("XDG_CONFIG_HOME", self.home)
            .env("XDG_STATE_HOME", self.home)
            .env("XDG_RUNTIME_DIR", self.home)
            .env("TMPDIR", self.home)
            .env("PATH", "/usr/bin:/bin")
            .env("SHELL", "/bin/sh")
            .env("TERM", "xterm-256color")
            .current_dir(self.home)
            .stdin(Stdio::null())
            .kill_on_drop(true);
        if self.exe == Path::new(env!("CARGO_BIN_EXE_mpx")) {
            cmd.arg("rex");
        }
        cmd
    }

    async fn call(&self, args: &[&str]) -> String {
        let output = self
            .command()
            .args(["-S", self.endpoint, "--autostart=false"])
            .args(args)
            .output()
            .await
            .unwrap();
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }
}

fn reference() -> PathBuf {
    let path = std::env::var_os("MPX_REX_REFERENCE")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::split_paths(&std::env::var_os("PATH")?)
                .map(|p| p.join("rex"))
                .find(|p| p.is_absolute() && p.is_file())
        })
        .expect("set MPX_REX_REFERENCE to the installed Rex executable");
    assert!(path.is_absolute());
    path
}

async fn compare(mpx_server: bool) {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    let root = tempfile::Builder::new()
        .prefix("interop")
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir_in("/tmp")
        .unwrap();
    let home = root.path();
    // Each client's hosts command asks its own account server, even
    // with -S. Serve that exact socket inside the disposable runtime.
    let path = home.join(if mpx_server {
        "rex/server.sock"
    } else {
        "mpx/rex/control"
    });
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path.parent().unwrap())
        .unwrap();
    let endpoint = format!("unix://{}", path.display());
    let installed = reference();
    let mpx = Program {
        exe: Path::new(env!("CARGO_BIN_EXE_mpx")),
        home,
        endpoint: &endpoint,
    };
    let rex = Program {
        exe: &installed,
        home,
        endpoint: &endpoint,
    };
    let version: Value = serde_json::from_str(&rex.call(&["version", "--json"]).await).unwrap();
    assert!(
        version["rex_version"]
            .as_str()
            .is_some_and(|v| !v.starts_with("mpx-")),
        "set MPX_REX_REFERENCE to a separate Rex installation (found {version})"
    );
    let (host, client) = if mpx_server {
        (&mpx, &rex)
    } else {
        (&rex, &mpx)
    };
    let mut process = host
        .command()
        .args([
            "server",
            "run",
            "--listen",
            &endpoint,
            "--state-dir",
            "state",
            "--restore=false",
            "--log-level=error",
        ])
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    while !path.exists() {
        assert!(
            process.try_wait().unwrap().is_none(),
            "server exited before binding"
        );
        tokio::time::sleep(Duration::from_millis(3)).await;
    }
    client.call(&["hosts", "add", "Demo", &endpoint]).await;
    let hosts: Value = serde_json::from_str(&client.call(&["hosts", "--json"]).await).unwrap();
    assert_eq!(hosts["hosts"][0]["host"]["label"], "Demo");
    let made: Value = serde_json::from_str(
        &client
            .call(&["new", "Shared", "--json", "--shell=none", "--", "/bin/cat"])
            .await,
    )
    .unwrap();
    let sid = made["session_id"].as_str().unwrap();
    let block = made["initial_windows"][0]["block_ids"][0].as_str().unwrap();
    let (tx, mut events) = Connect {
        endpoints: vec![Endpoint::parse(&endpoint).unwrap()],
        preferred: Some(sid.into()),
        pin: None,
        autostart: false,
    }
    .start();
    let Some(Update::State(view)) = events.recv().await else {
        panic!("no initial workspace")
    };
    assert_eq!(view.identity.session, sid);
    let mut output = tx.watch(sid, block).unwrap();
    let mut screen = VtScreen::new(1, 1);
    for (cols, rows, marker) in [(39, 60, "portrait"), (83, 20, "landscape")] {
        tx.size(sid, block, cols, rows).unwrap();
        tx.input(sid, block, &format!("{marker}\n")).unwrap();
        while (screen.grid().cols, screen.grid().rows) != (cols as usize, rows as usize)
            || !screen.snapshot().contains(marker)
        {
            output
                .recv()
                .await
                .expect("terminal closed")
                .unwrap()
                .apply(&mut screen);
        }
    }
    client
        .call(&[
            "send-key", "-s", sid, "-b", block, "shift+p", "a", "s", "s", "enter",
        ])
        .await;
    while !screen.snapshot().contains("Pass") {
        output
            .recv()
            .await
            .expect("terminal closed")
            .unwrap()
            .apply(&mut screen);
    }
    tx.detach().await;
    let capture = client
        .call(&["capture", "-s", sid, "-b", block, "--trim"])
        .await;
    assert!(
        capture.contains("landscape") && capture.contains("Pass"),
        "{capture:?}"
    );
    let split: Value = serde_json::from_str(
        &client
            .call(&[
                "split",
                "-s",
                sid,
                "-b",
                block,
                "--ratio=35",
                "--json",
                "--shell=none",
                "--",
                "/bin/cat",
            ])
            .await,
    )
    .unwrap();
    assert_eq!(split["anchor_id"], block);
    let layout: Value = serde_json::from_str(
        &client
            .call(&["window", "inspect", "1", "-s", sid, "--json"])
            .await,
    )
    .unwrap();
    assert_eq!(layout["layers"][0]["layout"]["split"]["ratio"], 0.65);
    let other = split["block_ids"][0].as_str().unwrap();
    client.call(&["swap", block, other, "-s", sid]).await;
    let swapped: Value = serde_json::from_str(
        &client
            .call(&["window", "inspect", "1", "-s", sid, "--json"])
            .await,
    )
    .unwrap();
    let split = &swapped["layers"][0]["layout"]["split"];
    assert_eq!(split["before"]["block_id"], other);
    assert_eq!(split["after"]["block_id"], block);
    assert_eq!(swapped["focused_block_id"], layout["focused_block_id"]);
    client.call(&["server", "stop"]).await;
    assert!(process.wait().await.unwrap().success());
}

#[tokio::test]
#[ignore = "requires a separately installed Rex CLI"]
async fn installed_rex_client_operates_mpx_server() {
    timeout(Duration::from_millis(1850), compare(true))
        .await
        .unwrap();
}

#[tokio::test]
#[ignore = "requires a separately installed Rex server"]
async fn mpx_cli_and_workspace_operate_installed_rex() {
    timeout(Duration::from_millis(1850), compare(false))
        .await
        .unwrap();
}
