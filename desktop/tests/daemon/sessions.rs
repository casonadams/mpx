use super::*;
use mpx::{
    config::Config,
    rex::{self, ServerOptions},
};
use tokio::sync::oneshot;
pub(super) struct Server {
    pub listen: String,
    pub client: rex::remote::Control,
    pub stop: oneshot::Sender<()>,
    pub task: tokio::task::JoinHandle<Result<(), rex::Error>>,
}

pub(super) async fn start(root: &Path) -> Server {
    configured(root, true).await
}

async fn configured(root: &Path, no_fs: bool) -> Server {
    let listen = root.join("run/control").display().to_string();
    use std::os::unix::fs::PermissionsExt;
    // An unconfigured split would otherwise start an interactive login
    // shell. Keep it in this server's fixture and skip login scripts.
    let shell = root.join("test-shell");
    std::fs::write(
        &shell,
        r#"#!/bin/sh
cd "${0%/*}" || exit 1
echo test-shell-ready
exec /bin/cat
"#,
    )
    .unwrap();
    std::fs::set_permissions(&shell, std::fs::Permissions::from_mode(0o700)).unwrap();
    let opts = ServerOptions {
        listen: listen.clone(),
        extra_listen: Vec::new(),
        runtime_dir: None,
        socket_dir: root.join("s"),
        state_dir: root.join("state"),
        config: Config::default(),
        shell: shell.display().to_string(),
        restore: false,
        exit_empty: false,
        limits: Default::default(),
        no_fs,
        script_path: Some(root.join("init.lua")),
        home: root.into(),
        search: vec!["/bin".into(), "/usr/bin".into()].into(),
    };
    let (stop, shutdown) = oneshot::channel();
    let server = tokio::spawn(rex::serve(opts, async move {
        let _ = shutdown.await;
    }));
    let endpoint = Endpoint::Local(listen.clone());
    let client = loop {
        if let Ok(t) = endpoint.dial(false).await {
            break t.control(Duration::from_millis(400), "cli").await.unwrap();
        }
        if server.is_finished() {
            panic!(
                "test server exited before accepting a connection: {:?}",
                server.await
            );
        }
        tokio::task::yield_now().await;
    };

    Server {
        listen,
        client,
        stop,
        task: server,
    }
}
