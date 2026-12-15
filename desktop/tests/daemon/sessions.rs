use super::*;
use mpx::{
    config::Config,
    rex::{self, SHELL, ServerOptions},
};
use serde_json::json;
use tokio::{sync::oneshot, time::timeout};

async fn exercise(counts: [usize; 2], check: fn(&mut Headless) -> Result<(), String>) {
    timeout(Duration::from_millis(1650), async {
        let temp = tempfile::Builder::new()
            .prefix("mx")
            .tempdir_in("/tmp")
            .unwrap();
        let root = temp.path();
        let listen = root.join("run/control").display().to_string();
        let opts = ServerOptions {
            listen: listen.clone(),
            extra_listen: Vec::new(),
            runtime_dir: None,
            socket_dir: root.join("s"),
            state_dir: root.join("state"),
            config: Config::default(),
            shell: "/bin/sh".into(),
            restore: false,
            exit_empty: false,
            limits: Default::default(),
            no_fs: true,
            script_path: Some(root.join("init.lua")),
            home: root.into(),
            search: vec!["/bin".into(), "/usr/bin".into()].into(),
        };
        let (stop, shutdown) = oneshot::channel();
        let server = tokio::spawn(rex::serve(opts, async move {
            let _ = shutdown.await;
        }));
        let endpoint = Endpoint::Local(listen.clone());
        let mut client = loop {
            if let Ok(t) = endpoint.dial(false).await {
                break t.control(Duration::from_millis(400), "cli").await.unwrap();
            }
            assert!(!server.is_finished());
            tokio::task::yield_now().await;
        };
        let mut ids = Vec::new();
        for (name, title) in [("day", "Editor"), ("night", "Logs")] {
            let block = json!({
                "flavor": SHELL,
                "label": "monitor",
                "options": {"shell":"none","command":["/bin/sh","-c","while read -r line; do printf 'pty '; stty size; done"]}
            });
            let window = json!({"window_label":title,"layout":{"block":block}});
            let start = json!({"label":name,"initial_windows":[window]});
            let session = client.call("session.create", start).await.unwrap();
            ids.push(session["session_id"].clone());
        }
        let store = root.join("hosts.json");
        tokio::task::spawn_blocking(move || -> Result<(), String> {
            let mut app = open(&store, listen);
            let wait = Duration::from_millis(380);
            app.wait_for_within("Editor", wait)?;
            check(&mut app)?;
            Ok(())
        })
        .await
        .unwrap()
        .unwrap();
        for (id, count) in ids.into_iter().zip(counts) {
            let reply = client
                .call("session.attach", json!({"session_id":id}))
                .await
                .unwrap();
            let layer = &reply["view"]["windows"][0]["layers"][0];
            assert_eq!(layer["blocks"].as_array().unwrap().len(), count);
        }
        client.close().await;
        let _ = stop.send(());
        server.await.unwrap().unwrap();
    })
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn switching_sessions_only_splits_the_selected_session_and_cancel_keeps_the_pane() {
    exercise([1, 2], |app| {
        let wait = Duration::from_millis(380);
        app.press("night")?;
        app.wait_for_within("Logs", wait)?;
        assert!(!app.shows("Editor"));
        app.press("Split right")?;
        app.wait_for_within("shell", wait)?;
        app.press_key(if cfg!(target_os = "macos") {
            "cmd+w"
        } else {
            "ctrl+shift+w"
        })?;
        app.wait_for_within("Close pane?", WAIT)?;
        app.press_key("escape")?;
        app.wait_for_gone("Close pane?", WAIT)?;
        assert!(app.shows("shell") && app.shows("monitor"));

        Ok(())
    })
    .await
}

fn dimensions(screen: &nsh_testing::Screen) -> Option<(usize, usize)> {
    screen.texts().iter().find_map(|t| {
        let (cols, rows) = t.split_once('×')?;
        let cols = cols.split_whitespace().last()?.parse().ok()?;
        let rows = rows.trim().parse().ok()?;
        (cols > 0 && rows > 0).then_some((cols, rows))
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn changing_font_reflows_the_pty_without_resizing_the_window_or_losing_input() {
    exercise([1, 1], |app| {
        let wait = Duration::from_millis(380);
        app.wait_until("terminal layout", wait, |screen| {
            dimensions(screen).is_some()
        })?;
        let (cols, rows) = dimensions(app.screen()).unwrap();
        app.press_key(if cfg!(target_os = "macos") {
            "cmd+p"
        } else {
            "ctrl+shift+p"
        })?;
        app.wait_for_within("Find sessions, windows, hosts and commands", WAIT)?;
        app.press_keys(&["s", "m", "a", "l", "l", "e", "r"])?;
        app.press_key("enter")?;
        app.wait_until("more rows with a smaller font", wait, |screen| {
            dimensions(screen).is_some_and(|(c, r)| c >= cols && r > rows)
        })?;
        let (cols, rows) = dimensions(app.screen()).unwrap();
        let expected = format!("pty {rows} {cols}");
        app.press_key("enter")?;
        app.wait_until("program sees the same dimensions", wait, |screen| {
            screen.texts().iter().any(|s| s.contains(&expected))
        })?;
        Ok(())
    })
    .await
}
