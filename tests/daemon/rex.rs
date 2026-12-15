//! End-to-end checks with a user-private, disposable server and real PTYs.
use mpx::{
    config::Config,
    rex::{
        self, CREATOR, SHELL, ServerOptions, TERMINAL,
        remote::{Control, Data, Endpoint},
        workspace::{Command, Connect, Update},
    },
};
use serde_json::{Value, json};
use std::{path::Path, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    sync::oneshot,
    time::timeout,
};

const LIMIT: Duration = Duration::from_millis(1650);

fn temp() -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix("mx")
        .tempdir_in("/tmp")
        .unwrap()
}

struct Server {
    endpoint: Endpoint,
    stop: oneshot::Sender<()>,
    task: tokio::task::JoinHandle<Result<(), rex::Error>>,
}

impl Server {
    async fn start(root: &Path, restore: bool) -> Self {
        Self::limited(root, restore, Default::default()).await
    }

    async fn limited(root: &Path, restore: bool, limits: rex::Limits) -> Self {
        Self::configured(root, restore, limits, false).await
    }

    async fn configured(root: &Path, restore: bool, limits: rex::Limits, no_fs: bool) -> Self {
        let listen = root.join("control/socket").to_string_lossy().into_owned();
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
            limits,
            no_fs,
            script_path: Some(root.join("init.lua")),
            home: root.into(),
        };
        let (stop, shutdown) = oneshot::channel();
        let task = tokio::spawn(rex::serve(opts, async move {
            let _ = shutdown.await;
        }));
        let endpoint = Endpoint::Local(listen);
        while endpoint.dial(false).await.is_err() {
            if task.is_finished() {
                panic!("server ended during startup: {:?}", task.await)
            }
            tokio::task::yield_now().await
        }
        Self {
            endpoint,
            stop,
            task,
        }
    }

    async fn control(&self) -> Control {
        self.endpoint
            .dial(false)
            .await
            .unwrap()
            .control(LIMIT, "app")
            .await
            .unwrap()
    }

    async fn finish(self) {
        let _ = self.stop.send(());
        self.task.await.unwrap().unwrap()
    }
}

fn cat() -> Value {
    json!({"block":{"label":"tty","flavor":SHELL,"options":{"shell":"none","command":["/bin/cat"]}}})
}

async fn create(c: &mut Control) -> (String, String, String) {
    let created = c
        .call(
            "session.create",
            json!({"label":"dev","initial_windows":[{"window_label":"main","layout":cat()}]}),
        )
        .await
        .unwrap();
    let win = &created["initial_windows"][0];
    (
        created["session_id"].as_str().unwrap().into(),
        win["window_id"].as_str().unwrap().into(),
        win["block_ids"][0].as_str().unwrap().into(),
    )
}

async fn term(c: &mut Control, s: &str, b: &str, m: &str, args: Value) -> Value {
    c.call(
        &format!("{CREATOR}.{m}"),
        json!({"session_id":s,"block_id":b,"args":args}),
    )
    .await
    .unwrap_or_else(|e| panic!("terminal {m} failed for {b}: {e}"))
}

async fn bytes_until(stream: &mut Data, needle: &[u8]) -> Vec<u8> {
    let mut got = Vec::new();
    while !got.windows(needle.len()).any(|b| b == needle) {
        let chunk = stream
            .next_chunk()
            .await
            .unwrap()
            .expect("ended before output");
        got.extend_from_slice(&chunk);
        assert!(got.len() < 2 * 1024 * 1024)
    }
    got
}

mod clients;
mod imported;
mod layout;
mod mobile;
mod onboarding;
mod reconnect;
mod reports;
mod scripts;
mod selection;
mod sessions;
mod transfer;

mod calls;
mod directory;
mod discovery;
mod prompt;
#[cfg(any(target_os = "macos", target_os = "linux"))]
mod resume;
mod terminal;
