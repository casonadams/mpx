//! Exercise the compatibility entry point as a real process, including its
//! argv[0], environment, JSON stdout, error statuses and streaming calls.
mod mobile;

use mpx::{
    config::Config,
    rex::{self, ServerOptions},
};
use serde_json::Value;
use std::{path::Path, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::Command,
    sync::oneshot,
    time::timeout,
};

const LIMIT: Duration = Duration::from_millis(1800);

struct Fixture {
    dir: tempfile::TempDir,
    ep: String,
    stop: oneshot::Sender<()>,
    task: tokio::task::JoinHandle<Result<(), rex::Error>>,
}

impl Fixture {
    async fn start() -> Self {
        Self::with_restore(false).await
    }

    async fn with_restore(restore: bool) -> Self {
        Self::at(restore, "run/control").await
    }

    async fn home() -> Self {
        Self::at(false, "mpx/rex/control").await
    }

    async fn at(restore: bool, path: &str) -> Self {
        let dir = tempfile::Builder::new()
            .prefix("rx")
            .tempdir_in("/tmp")
            .unwrap();
        let root = dir.path();
        let listen = root.join(path).to_string_lossy().to_string();
        let ep = format!("unix://{listen}");
        let opts = ServerOptions {
            listen: listen.clone(),
            search: vec!["/bin".into(), "/usr/bin".into()].into(),
            extra_listen: vec![],
            runtime_dir: None,
            socket_dir: root.join("s"),
            state_dir: root.join("state"),
            config: Config::default(),
            shell: "/bin/sh".into(),
            restore,
            exit_empty: false,
            limits: Default::default(),
            no_fs: false,
            script_path: Some(root.join("init.lua")),
            home: root.into(),
        };
        let (stop, rx) = oneshot::channel();
        let task = tokio::spawn(rex::serve(opts, async move {
            let _ = rx.await;
        }));
        while !Path::new(&listen).exists() {
            assert!(!task.is_finished());
            tokio::task::yield_now().await
        }
        Self {
            dir,
            ep,
            stop,
            task,
        }
    }

    async fn close(self) {
        let _ = self.stop.send(());
        self.task.await.unwrap().unwrap()
    }

    fn command(&self, args: &[&str]) -> Command {
        Self::command_at(self.dir.path(), &self.ep, args)
    }

    fn command_at(root: &Path, ep: &str, args: &[&str]) -> Command {
        let mut cmd = isolated_cli(root);
        cmd.arg0("rex")
            .env("MPX_STATE_DIR", root.join("state"))
            .args(["-S", ep, "--autostart=false", "--timeout=900ms"])
            .args(args);
        cmd
    }

    fn ssh(&self, mode: &str) {
        use std::os::unix::fs::symlink;
        let root = self.dir.path();
        std::fs::write(root.join("transport"), format!("{mode}\n{}\n", self.ep)).unwrap();
        crate::cli::fixture::link_tool("ssh", &root.join("ssh"));
        if mode == "fallback" {
            symlink(env!("CARGO_BIN_EXE_mpx"), root.join("mpx-test-cli")).unwrap();
        }
    }

    async fn run(&self, args: &[&str], code: i32) -> String {
        checked_output(self.command(args), code).await
    }

    async fn json(&self, args: &[&str]) -> Value {
        let text = self.run(args, 0).await;
        serde_json::from_str(&text).unwrap_or_else(|e| panic!("{args:?}: {text}: {e}"))
    }

    async fn create_session(&self) -> Value {
        self.json(&[
            "new",
            "project",
            "--json",
            "--window",
            "main",
            "--shell=none",
            "--",
            "cat",
        ])
        .await
    }
}

fn isolated_cli(root: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_mpx"));
    cmd.current_dir(root)
        .env_clear()
        // Keep the instrumented CLI in the parent coverage report.
        .envs(std::env::var_os("LLVM_PROFILE_FILE").map(|p| ("LLVM_PROFILE_FILE", p)))
        .env("HOME", root)
        .env("XDG_RUNTIME_DIR", root)
        .env("XDG_CONFIG_HOME", root)
        .env("XDG_STATE_HOME", root)
        .env("PATH", "/usr/bin:/bin")
        .env("SHELL", "/bin/sh")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    cmd
}

async fn checked_output(mut cmd: Command, code: i32) -> String {
    let result = cmd.output().await.unwrap();
    assert_eq!(
        result.status.code(),
        Some(code),
        "{cmd:?}: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    String::from_utf8(result.stdout).unwrap()
}

mod agents;
mod api;
mod files;
mod hosts;
mod server;
mod sessions;
mod ssh;
mod tui;
