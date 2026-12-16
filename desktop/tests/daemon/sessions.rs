use super::*;
use mpx::{
    config::Config,
    rex::{self, SHELL, ServerOptions},
};
use serde_json::json;
use tokio::{sync::oneshot, time::timeout};

// A remote edit must reach the daemon and the desktop subscription before
// NSH can draw it. The enclosing exercise still has a single 1.65 s deadline.
const VIEW_WAIT: Duration = Duration::from_millis(450);

pub(super) struct Server {
    pub listen: String,
    pub client: rex::remote::Control,
    pub stop: oneshot::Sender<()>,
    pub task: tokio::task::JoinHandle<Result<(), rex::Error>>,
}

pub(super) async fn start(root: &Path) -> Server {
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
    let client = loop {
        if let Ok(t) = endpoint.dial(false).await {
            break t.control(Duration::from_millis(400), "cli").await.unwrap();
        }
        assert!(!server.is_finished());
        tokio::task::yield_now().await;
    };

    Server {
        listen,
        client,
        stop,
        task: server,
    }
}

async fn exercise(counts: [usize; 2], check: fn(&mut Headless, &str) -> Result<(), String>) {
    timeout(Duration::from_millis(1650), async {
        let temp = tempfile::Builder::new()
            .prefix("mx")
            .tempdir_in("/tmp")
            .unwrap();
        let root = temp.path();
        let Server {listen,mut client,stop,task:server} = start(root).await;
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
            let mut app = open(&store, listen.clone());
            app.wait_for_within("Editor", VIEW_WAIT)?;
            check(&mut app, &listen)?;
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
    exercise([1, 2], |app, _| {
        app.press("night")?;
        app.wait_for_within("Logs", VIEW_WAIT)?;
        assert!(!app.shows("Editor"));
        app.press("Split right")?;
        app.wait_for_within("shell", VIEW_WAIT)?;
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
    exercise([1, 1], |app, _| {
        app.wait_until("terminal layout", VIEW_WAIT, |screen| {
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
        app.wait_until("more rows with a smaller font", VIEW_WAIT, |screen| {
            dimensions(screen).is_some_and(|(c, r)| c >= cols && r > rows)
        })?;
        let (cols, rows) = dimensions(app.screen()).unwrap();
        let expected = format!("pty {rows} {cols}");
        app.press_key("enter")?;
        app.wait_until("program sees the same dimensions", VIEW_WAIT, |screen| {
            screen.texts().iter().any(|s| s.contains(&expected))
        })?;
        app.press("Terminal font")?;
        app.wait_for_within("Fira Code", WAIT)?;
        app.press("Fira Code")?;
        app.press("Apply")?;
        app.wait_for_gone("Apply", WAIT)?;
        app.press_keys(&["o", "k", "enter"])?;
        app.wait_until(
            "same pane and input after a family change",
            VIEW_WAIT,
            |screen| {
                let text = screen.texts().join(" ");
                text.contains(&expected) && text.contains("ok") && text.matches("pty ").count() >= 2
            },
        )?;
        Ok(())
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn phone_setup_copies_the_live_socket_even_after_changing_host_and_port() {
    exercise([1, 1], |app, listen| {
        app.press("Connect phone")?;
        let uri = format!("ssh://dev@studio.local{listen}");
        app.wait_for_within(&format!("text:{uri}"), WAIT)?;
        app.press("Copy address")?;
        app.wait_for_within("Copied", WAIT)?;
        assert_eq!(app.screen().clipboard(), Some(uri.as_str()));
        app.clear("dev@studio.local")?;
        app.wait_for_gone("Copy address", WAIT)?;
        const HINT: &str = "text:user@host or user@host:port";
        app.type_text(HINT, "dev@host/wrong")?;
        assert!(!app.shows("Copy address"));
        app.clear("dev@host/wrong")?;
        app.type_text(HINT, "dev@10.0.0.4:2222")?;
        app.press_key("enter")?;
        app.wait_for_within("Copied", WAIT)?;
        let uri = format!("ssh://dev@10.0.0.4:2222{listen}");
        assert_eq!(app.screen().clipboard(), Some(uri.as_str()));
        app.press("Done")?;
        app.wait_for_gone("Copy address", WAIT)?;
        app.wait_for_within("Editor", WAIT)
    })
    .await
}

/// A second app changes the session over the same control API as Rex iOS.
async fn phone(listen: &str) -> (rex::remote::Control, serde_json::Value, serde_json::Value) {
    let mut client = Endpoint::Local(listen.into())
        .dial(false)
        .await
        .unwrap()
        .control(Duration::from_millis(360), "app")
        .await
        .unwrap();
    let sessions = client.call("session.list", json!({})).await.unwrap();
    let id = sessions["sessions"][0]["session_id"].clone();
    let boot = client
        .call(
            "session.bootstrap",
            json!({"event_scope":"all","preferred_session_id":id}),
        )
        .await
        .unwrap();
    let pane = boot["selected_session"]["view"]["windows"][0]["focused_block_id"].clone();
    (client, id, pane)
}

async fn split(
    client: &mut rex::remote::Control,
    id: &serde_json::Value,
    anchor: &serde_json::Value,
    axis: &str,
    name: &str,
) -> serde_json::Value {
    let result = client.call("session.new_split", json!({
        "session_id":id,"anchor_id":anchor,"direction":axis,"side":"after","focus":false,
        "layout":{"block":{"flavor": SHELL,"label":name,
          "options":{"shell":"none","command":["/bin/sh","-c","echo other-pane; exec /bin/cat"]}}}
    })).await.unwrap();
    result["block_ids"][0].clone()
}

async fn wait_for_thirds(
    client: &mut rex::remote::Control,
    id: &serde_json::Value,
) -> serde_json::Value {
    timeout(VIEW_WAIT, async {
        loop {
            let view = client
                .call("session.view", json!({"session_id":id}))
                .await
                .unwrap();
            let layer = &view["windows"][0]["layers"][0];
            let split = &layer["layout"]["split"];
            if (split["ratio"].as_f64().unwrap() - 1. / 3.).abs() < 0.0001 {
                assert_eq!(split["after"]["split"]["ratio"], 0.5);
                return layer.clone();
            }
            tokio::time::sleep(Duration::from_millis(8)).await;
        }
    })
    .await
    .expect("desktop should publish even thirds to the phone")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_phone_can_split_twice_and_the_desktop_equalizes_all_three_without_stealing_size() {
    exercise([3, 1], |app, listen| {
        let rt = tokio::runtime::Handle::current();
        let (mut client, id, first) = rt.block_on(phone(listen));
        let owner = rt
            .block_on(client.call(
                "session.own_block",
                json!({
                    "session_id":id,"block_ids":[first],"mode":"take"
                }),
            ))
            .unwrap()["blocks"][0]["owner"]
            .clone();
        assert!(owner.is_string());
        let second = rt.block_on(split(&mut client, &id, &first, "horizontal", "second"));
        app.wait_for_within("second", VIEW_WAIT)?;
        rt.block_on(split(&mut client, &id, &second, "horizontal", "third"));
        app.wait_for_within("third", VIEW_WAIT)?;
        let layer = rt.block_on(wait_for_thirds(&mut client, &id));
        let original = layer["blocks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["block_id"] == first)
            .unwrap();
        assert_eq!(original["owner"], owner);
        rt.block_on(client.close());
        Ok(())
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_phone_split_while_zoomed_balances_against_the_previous_full_layout() {
    exercise([3, 1], |app, listen| {
        let rt = tokio::runtime::Handle::current();
        let (mut client, id, first) = rt.block_on(phone(listen));
        let second = rt.block_on(split(&mut client, &id, &first, "vertical", "second"));
        app.wait_for_within("second", VIEW_WAIT)?;
        rt.block_on(client.call(
            "session.zoom_block",
            json!({"session_id":id,"block_id":second,"zoom":true}),
        ))
        .unwrap();
        app.wait_for_gone("monitor", VIEW_WAIT)?;
        assert!(app.shows("second"));
        rt.block_on(split(&mut client, &id, &second, "vertical", "third"));
        app.wait_for_within("third", VIEW_WAIT)?;
        app.wait_for_within("monitor", VIEW_WAIT)?;
        rt.block_on(wait_for_thirds(&mut client, &id));
        rt.block_on(client.close());
        Ok(())
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn paused_balancing_leaves_rows_uneven_until_the_user_balances_them() {
    exercise([3, 1], |app, listen| {
        app.press("Quick switch")?;
        app.press_keys(&["p", "a", "u", "s", "e"])?;
        app.press("Pause automatic pane balancing")?;
        let rt = tokio::runtime::Handle::current();
        let (mut client, id, first) = rt.block_on(phone(listen));
        let second = rt.block_on(split(&mut client, &id, &first, "vertical", "second"));
        app.wait_for_within("second", VIEW_WAIT)?;
        rt.block_on(split(&mut client, &id, &second, "vertical", "third"));
        app.wait_for_within("third", VIEW_WAIT)?;
        let view = rt
            .block_on(client.call("session.view", json!({"session_id":id})))
            .unwrap();
        assert_eq!(
            view["windows"][0]["layers"][0]["layout"]["split"]["ratio"],
            0.5
        );

        app.press("Quick switch")?;
        app.press_keys(&["b", "a", "l", "a", "n", "c", "e"])?;
        app.press("Balance panes")?;
        rt.block_on(wait_for_thirds(&mut client, &id));
        rt.block_on(client.close());
        Ok(())
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn clicking_terminal_text_changes_the_active_pane_before_typing_and_hover_is_opt_in() {
    exercise([2, 1], |app, listen| {
        let rt = tokio::runtime::Handle::current();
        let (mut client, id, first) = rt.block_on(phone(listen));
        rt.block_on(split(&mut client, &id, &first, "vertical", "below"));
        app.wait_for_within("other-pane", VIEW_WAIT)?;
        app.hover("other-pane")?;
        app.press_key("enter")?;
        app.wait_until("original pane receives input", VIEW_WAIT, |s| {
            s.texts().join(" ").contains("pty ")
        })?;
        app.press("other-pane")?;
        let zoom = if cfg!(target_os = "macos") {
            "cmd+enter"
        } else {
            "ctrl+shift+enter"
        };
        app.press_key(zoom)?;
        app.wait_for_gone("monitor", VIEW_WAIT)?;
        assert!(app.shows("other-pane"));
        app.press_key(zoom)?;
        app.wait_for_within("monitor", VIEW_WAIT)?;
        app.press("Themes & panes")?;
        app.press("Focus follows mouse")?;
        app.press("Done")?;
        app.wait_for_gone("Done", WAIT)?;
        app.hover("monitor")?;
        app.press_key(zoom)?;
        app.wait_for_gone("below", VIEW_WAIT)?;
        assert!(app.shows("monitor"));
        rt.block_on(client.close());
        Ok(())
    })
    .await
}
