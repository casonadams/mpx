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

// A pane can be visible before its PTY has run the fixture's startup script.
// Give process startup its own budget inside the same 1.65 s exercise.
fn wait_for_new_shell(app: &mut Headless) -> Result<(), String> {
    app.wait_for_within("test-shell-ready", Duration::from_millis(800))
}

// Both PTYs echo the input. Only the new shell runs cat and prints it again.
fn wait_for_shell_line(app: &mut Headless, line: &str) -> Result<(), String> {
    app.wait_until("new shell received the line", VIEW_WAIT, |s| {
        s.texts().iter().filter(|text| text.trim() == line).count() == 2
    })
}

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

async fn exercise(counts: [usize; 2], check: fn(&mut Headless, &str) -> Result<(), String>) {
    exercise_with(counts, "", true, move |app, endpoint, _| {
        check(app, endpoint)
    })
    .await
}

async fn exercise_with(
    counts: [usize; 2],
    script: &str,
    no_fs: bool,
    check: impl FnOnce(&mut Headless, &str, &Path) -> Result<(), String> + Send + 'static,
) {
    timeout(Duration::from_millis(1650), async {
        let temp = tempfile::Builder::new()
            .prefix("mx")
            .tempdir_in("/tmp")
            .unwrap();
        let root = temp.path();
        if !script.is_empty() {
            std::fs::write(root.join("init.lua"),script).unwrap();
        }
        let Server {listen,mut client,stop,task:server} = configured(root,no_fs).await;
        let mut ids = Vec::new();
        for (name, title) in [("day", "Editor"), ("night", "Logs")] {
            let block = json!({
                "flavor": SHELL,
                "label": "monitor",
                "options": {"cwd":root,"env":{"HOME":root},"shell":"none","command":["/bin/sh","-c","while read -r line; do printf 'pty '; stty size; done"]}
            });
            let window = json!({"window_label":title,"layout":{"block":block}});
            let start = json!({"label":name,"initial_windows":[window]});
            let session = client.call("session.create", start).await.unwrap();
            ids.push(session["session_id"].clone());
        }
        // These host-browsing exercises start with grouped sessions visible.
        std::fs::write(root.join("appearance.json"), r#"{"interface":{"layout":"left"}}"#).unwrap();
        let store = root.join("hosts.json");
        tokio::task::spawn_blocking(move || -> Result<(), String> {
            let mut app = launch_desktop(&store, listen.clone());
            app.wait_for_within("Editor", VIEW_WAIT)?;
            check(&mut app, &listen,store.parent().unwrap())?;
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
        // The sidebar can already show both sessions' tabs. The top
        // strip shows just the attached session.
        app.press_key(super::fixture::platform("cmd+/", "ctrl+shift+/"))?;
        app.wait_for_within("Logs", VIEW_WAIT)?;
        assert!(!app.shows("Editor"));
        // Close as soon as the second pane appears. Its process and
        // working-directory reports can still be in flight.
        split_right(app)?;
        app.press_key(if cfg!(target_os = "macos") {
            "cmd+w"
        } else {
            "ctrl+shift+w"
        })?;
        app.wait_for_within("Close pane?", WAIT)?;
        app.press_key("escape")?;
        app.wait_for_gone("Close pane?", WAIT)?;
        wait_for_new_shell(app)?;
        assert!(app.shows("monitor"));

        Ok(())
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn jumping_to_an_indexed_pane_connects_before_sending_input_or_a_split() {
    exercise([1, 2], |app, _| {
        // Both sessions have a pane named "monitor". Pick the inactive
        // one after the real host has advertised its tab and pane IDs.
        app.wait_for_within("Logs", Duration::from_millis(730))?;
        app.press_key(super::fixture::platform("cmd+p", "ctrl+shift+o"))?;
        app.wait_for_within("Go to Anything", WAIT)?;
        app.press("monitor  ·  Logs  ·  night")?;
        app.press_key(super::fixture::platform("cmd+/", "ctrl+shift+/"))?;
        app.wait_for_within("Logs", VIEW_WAIT)?;
        app.wait_for_gone("Editor", VIEW_WAIT)?;
        app.press_keys(&["o", "k", "enter"])?;
        app.wait_until("night monitor received input", VIEW_WAIT, |s| {
            s.texts().iter().any(|line| line.contains("pty "))
        })?;
        split_right(app)?;
        wait_for_new_shell(app)
    })
    .await
}

fn split_right(app: &mut Headless) -> Result<(), String> {
    app.wait_until("terminal dimensions", VIEW_WAIT, |s| {
        dimensions(s).is_some()
    })?;
    let (cols, _) = dimensions(app.screen()).unwrap();
    app.press("Split right")?;
    app.wait_until("terminal split into columns", VIEW_WAIT, |s| {
        dimensions(s).is_some_and(|(width, _)| width < cols)
    })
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
            "cmd+shift+p"
        } else {
            "ctrl+shift+p"
        })?;
        app.wait_for_within("Search commands", WAIT)?;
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
        for (label, uri) in [
            ("This device only", format!("unix://{listen}")),
            (
                "Local network (SSH)",
                format!("ssh://dev@studio.local{listen}"),
            ),
            (
                "Tailscale IPv4 (SSH)",
                format!("ssh://dev@100.101.102.103{listen}"),
            ),
        ] {
            app.wait_for_within(&format!("text:{uri}"), WAIT)?;
            app.press(&format!("Copy {label}"))?;
            app.wait_until("selected address copied", WAIT, |screen| {
                screen.clipboard() == Some(uri.as_str())
            })?;
        }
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
    .expect("phone should see even thirds")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_phone_can_split_twice_and_get_even_thirds_without_losing_size_ownership() {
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
        app.press("Command palette")?;
        app.press_keys(&["p", "a", "u", "s", "e"])?;
        app.press("Pause automatic pane balancing")?;
        let rt = tokio::runtime::Handle::current();
        let (mut client, id, _) = rt.block_on(phone(listen));
        for count in [1, 2] {
            app.press("Command palette")?;
            app.type_text("Search commands", "Split below")?;
            app.press_key("enter")?;
            app.wait_until(&format!("{count} new panes drawn"), VIEW_WAIT, |s| {
                s.texts()
                    .iter()
                    .filter(|t| t.trim() == "test-shell-ready")
                    .count()
                    == count
            })?;
        }
        let view = rt
            .block_on(client.call("session.view", json!({"session_id":id})))
            .unwrap();
        assert_eq!(
            view["windows"][0]["layers"][0]["layout"]["split"]["ratio"],
            0.5
        );

        app.press("Command palette")?;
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
            "cmd+shift+enter"
        } else {
            "ctrl+alt+enter"
        };
        app.press_key(zoom)?;
        app.wait_for_gone("monitor", VIEW_WAIT)?;
        assert!(app.shows("other-pane"));
        app.press_key(zoom)?;
        app.wait_for_within("monitor", VIEW_WAIT)?;
        app.press("Settings")?;
        app.wheel("Settings content", point(px(0.), px(420.)))?;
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

// Keep the request on a second control connection while the headless
// desktop handles the prompt, just as a second client would.
async fn requester(listen: String) -> rex::remote::Control {
    Endpoint::Local(listen)
        .dial(false)
        .await
        .unwrap()
        .control(Duration::from_millis(850), "cli")
        .await
        .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_prompt_from_another_client_reports_the_choice_or_cancellation_to_the_host() {
    let script = r#"
        rex.action{name="stage",title="Stage",run=function()
            local result,reason=rex.ui.pick{title="Deploy target",items={"Dev","Preview"},timeout=1}
            return result or reason
        end}
    "#;
    exercise_with([1, 1], script, true, |app, listen, _| {
        let rt = tokio::runtime::Handle::current();
        for (keys, expected) in [
            (&["down", "enter"][..], "Preview"),
            (&["enter"][..], "Dev"),
            (&["escape"][..], "cancelled"),
        ] {
            let endpoint = listen.to_owned();
            let task = rt.spawn(async move {
                let mut client = requester(endpoint).await;
                let chosen = client
                    .call("client.action", json!({"action":"stage"}))
                    .await
                    .unwrap();
                client.close().await;
                chosen
            });
            app.wait_for_within("Deploy target", VIEW_WAIT)?;
            app.wait_for_within("Local  ·  stage", WAIT)?;
            // Type ahead as soon as the prompt appears, before the terminal
            // necessarily receives the focus change.
            app.press_keys(keys)?;
            app.wait_for_gone("Deploy target", WAIT)?;
            assert_eq!(rt.block_on(task).unwrap()["result"], expected);
        }
        assert!(!app.screen().texts().iter().any(|t| t.contains("pty ")));
        app.press_keys(&["o", "k", "enter"])?;
        app.wait_until("terminal regains input", VIEW_WAIT, |s| {
            s.texts().iter().any(|t| t.contains("pty "))
        })
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_server_can_offer_a_file_but_only_the_desktop_can_choose_a_destination() {
    exercise_with([1, 1], "", false, |app, listen, root| {
        let rt = tokio::runtime::Handle::current();
        let source = root.join("report.bin");
        let dest = root.join("selected.bin");
        let bytes = b"test\x00file\xff";
        std::fs::write(&source, bytes).unwrap();
        app.on_pick_save_path(Some(dest.clone()))?;
        let endpoint = listen.to_owned();
        let task = rt.spawn(async move {
            let mut client = requester(endpoint).await;
            let apps = client
                .call("client.list", json!({"kinds":["app"]}))
                .await
                .unwrap();
            let id = &apps["clients"][0]["client_id"];
            let url =
                rex::workspace::Link::argument("report.bin", source.parent().unwrap()).unwrap();
            let result=client.call("client.perform",json!({
                "client_id":id,"action":"client.url.open","args":{"url":url.url()},"origin":"cli"
            })).await;
            client.close().await;
            result
        });
        app.wait_for_within("Save a copy of this file?", VIEW_WAIT)?;
        app.press_key("enter")?;
        assert!(!dest.exists());
        app.press("Save a copy…")?;
        app.wait_for_gone("Save a copy of this file?", WAIT)?;
        rt.block_on(task).unwrap().unwrap();
        assert_eq!(std::fs::read(dest).unwrap(), bytes);
        Ok(())
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn second_window_keeps_its_own_session_and_split_target() {
    exercise([1, 2], |app, _| {
        use super::fixture::platform;
        let visible = |s: &nsh_testing::Screen, label: &str| {
            s.texts().iter().filter(|t| **t == label).count()
        };
        // Show only the selected session's tabs, so a tab label proves
        // which session the window actually attached to.
        app.press_key(super::fixture::platform("cmd+/", "ctrl+shift+/"))?;
        app.press_key(platform("cmd+shift+n", "ctrl+alt+shift+n"))?;
        app.wait_until("two attached windows", VIEW_WAIT, |s| {
            visible(s, "Editor") == 2
        })?;
        app.press_key(platform("cmd+/", "ctrl+shift+/"))?;
        app.press_key(platform("cmd+k", "ctrl+shift+k"))?;
        app.press_keys(&["n", "i", "g", "h", "t", "enter"])?;
        app.wait_until("different sessions", VIEW_WAIT, |s| {
            visible(s, "Logs") == 1 && visible(s, "Editor") == 1
        })?;
        app.press_key(platform("cmd+d", "ctrl+shift+d"))?;
        wait_for_new_shell(app)?;
        let second = app
            .window_ids()?
            .into_iter()
            .find(|id| id != "main")
            .unwrap();
        app.press_window_close(&second)?;
        app.wait_for_gone("test-shell-ready", WAIT)?;
        assert!(app.shows("Editor"));
        app.press_keys(&["o", "k", "enter"])?;
        app.wait_until("original terminal still accepts input", VIEW_WAIT, |s| {
            s.texts().iter().any(|t| t.contains("pty "))
        })?;
        Ok(())
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn host_folder_browse_uses_the_selected_terminal_without_submitting_a_line() {
    exercise_with([1, 1], "", false, |app, _, root| {
        let folder = root.join("work tree");
        std::fs::create_dir_all(folder.join("subfolder")).unwrap();
        std::fs::write(folder.join("project notes.txt"), "local temporary document").unwrap();
        if cfg!(target_os = "macos") {
            app.press_key("ctrl+cmd+i")?;
        } else {
            app.press("Command palette")?;
            app.type_text("Search commands", "insert path")?;
            app.press_key("enter")?;
        }
        app.type_text("File or folder path", "~/work tree")?;
        app.press("Browse")?;
        app.wait_for_within("project notes.txt", VIEW_WAIT)?;
        app.press("subfolder")?;
        app.wait_for_within("Empty folder", VIEW_WAIT)?;
        app.press("Parent")?;
        app.wait_for_within("project notes.txt", VIEW_WAIT)?;
        app.press("project notes.txt")?;
        app.press("Insert")?;
        app.wait_until("terminal echoes a quoted file name", VIEW_WAIT, |s| {
            s.texts().iter().any(|t| t.contains("project notes.txt'"))
        })?;
        assert!(!app.screen().texts().iter().any(|t| t.contains("pty ")));
        app.press_key("enter")?;
        app.wait_until("user Return submits the line", VIEW_WAIT, |s| {
            s.texts().iter().any(|t| t.contains("pty "))
        })?;
        Ok(())
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn quick_terminal_starts_its_own_session_and_reopens_the_same_running_job() {
    exercise([1, 1], |app, _| {
        let toggle = |app: &mut Headless| -> Result<(), String> {
            app.press_key(super::fixture::platform("cmd+shift+p", "ctrl+shift+p"))?;
            app.type_text("Search commands", "quick terminal")?;
            app.press_key("enter")
        };
        toggle(app)?;
        app.wait_for_within("quick-terminal", VIEW_WAIT)?;
        wait_for_new_shell(app)?;
        assert!(app.shows("Editor") && app.shows("quick-terminal"));
        app.press_keys(&["r", "u", "n", "1", "enter"])?;
        wait_for_shell_line(app, "run1")?;
        let id = app
            .window_ids()?
            .into_iter()
            .find(|id| id != "main")
            .unwrap();
        app.press_window_close(&id)?;
        app.wait_for_gone("test-shell-ready", WAIT)?;
        toggle(app)?;
        app.wait_for_within("test-shell-ready", VIEW_WAIT)?;
        app.wait_until("same session on reopen", VIEW_WAIT, |s| {
            s.texts().iter().any(|text| text.trim() == "run1")
        })?;
        Ok(())
    })
    .await;
}

fn open_shell_tab(app: &mut Headless) -> Result<(), String> {
    app.press_key(super::fixture::platform("cmd+t", "ctrl+shift+t"))?;
    wait_for_new_shell(app)
}

fn open_tab_with_output(app: &mut Headless) -> Result<(), String> {
    open_shell_tab(app)?;
    app.press_keys(&["k", "e", "e", "p", "enter"])?;
    wait_for_shell_line(app, "keep")
}

fn move_to(app: &mut Headless, command: &str, target: &str) -> Result<(), String> {
    app.press("Command palette")?;
    app.type_text("Search commands", command)?;
    app.press_key("enter")?;
    app.wait_for_within(target, WAIT)?;
    app.press_key("enter")
}

fn verify_moved_terminal(app: &mut Headless) -> Result<(), String> {
    app.wait_for_within("keep", VIEW_WAIT)?;
    app.press_keys(&["a", "g", "a", "i", "n", "enter"])?;
    app.wait_for_within("again", VIEW_WAIT)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn moving_a_pane_into_an_existing_tab_keeps_the_running_terminal() {
    exercise([2, 1], |app, _| {
        open_tab_with_output(app)?;
        move_to(app, "Move pane to tab", "1  Editor")?;
        app.wait_for_within("monitor", VIEW_WAIT)?;
        verify_moved_terminal(app)
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn moving_a_live_tab_follows_it_to_the_chosen_session() {
    exercise([1, 1], |app, _| {
        open_tab_with_output(app)?;
        move_to(app, "Move tab to session", "1  night")?;
        app.press_key(super::fixture::platform("cmd+/", "ctrl+shift+/"))?;
        app.wait_for_within("Logs", VIEW_WAIT)?;
        app.wait_for_gone("Editor", VIEW_WAIT)?;
        verify_moved_terminal(app)
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn closing_other_panes_leaves_the_keeper_and_can_reopen_a_sibling() {
    exercise([2, 1], |app, listen| {
        let rt = tokio::runtime::Handle::current();
        let (mut client, id, first) = rt.block_on(phone(listen));
        let second = rt.block_on(split(&mut client, &id, &first, "horizontal", "second"));
        rt.block_on(split(&mut client, &id, &second, "vertical", "third"));
        app.wait_for_within("third", VIEW_WAIT)?;
        app.right_click("monitor")?;
        app.choose_menu_item("Close other panes…")?;
        app.press("Confirm close other panes")?;
        app.wait_for_gone("third", VIEW_WAIT)?;
        app.wait_for_gone("second", VIEW_WAIT)?;
        app.wait_for_within("monitor", WAIT)?;
        app.press_key(super::fixture::platform("cmd+shift+t", "ctrl+shift+u"))?;
        app.wait_for_within("other-pane", VIEW_WAIT)?;
        rt.block_on(client.close());
        Ok(())
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn closing_other_tabs_keeps_the_new_tab_and_its_input() {
    exercise([1, 1], |app, _| {
        open_shell_tab(app)?;
        app.press("Command palette")?;
        app.type_text("Search commands", "Close other tabs")?;
        app.press_key("enter")?;
        app.press("Confirm close other tabs")?;
        app.wait_for_gone("Editor", VIEW_WAIT)?;
        app.press_keys(&["o", "k", "enter"])?;
        app.wait_for_within("ok", VIEW_WAIT)?;
        Ok(())
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn paste_shortcut_still_sends_plain_text_to_the_terminal() {
    use super::fixture::platform;

    exercise([1, 1], |app, _| {
        app.set_clipboard(Some("clipboard text".into()));
        app.press_key(platform("cmd+v", "ctrl+shift+v"))?;
        app.wait_for_within("clipboard text", WAIT)?;
        assert!(!app.shows("Upload and insert"));
        Ok(())
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn insert_file_sends_only_reviewed_bytes_and_pastes_paths_in_picker_order() {
    exercise_with([1, 1], "", false, |app, _, root| {
        use std::io::Write;
        let log = root.join("first file.txt");
        let doc = root.join("last.bin");
        let uploads = root.join("state/rex/uploads");
        std::fs::write(&log,b"preview").unwrap();
        let contents = [0xff; 75_000];
        std::fs::write(&doc,contents).unwrap();
        app.on_pick_paths(vec![log.clone(),doc.clone()])?;
        app.press("Command palette")?;
        app.type_text("Search commands","Insert File")?;
        app.press_key("enter")?;
        app.wait_for_within("2 files",VIEW_WAIT)?;
        app.wait_for_within("75000 bytes",WAIT)?;
        assert!(app.shows("7 bytes"));
        app.press_key("enter")?;
        assert!(!uploads.exists());
        // An append and a pathname replacement after the user sees the
        // review must not expand the selection or switch file identities.
        std::fs::OpenOptions::new().append(true).open(&log).unwrap().write_all(b"extra").unwrap();
        std::fs::rename(&doc,root.join("moved")).unwrap();
        std::fs::write(&doc,b"replacement").unwrap();
        app.press("Upload and insert")?;
        app.wait_for_gone("Upload and insert",VIEW_WAIT)?;
        app.wait_until("shell echoes both paths",VIEW_WAIT,|s| {
            let text=s.texts().join("");
            matches!((text.find("first file.txt'"),text.find("last.bin'")),(Some(a),Some(b)) if a < b)
        })?;
        assert!(!app.screen().texts().iter().any(|t|t.contains("pty ")));
        let mut actual = std::collections::BTreeMap::new();
        for dir in std::fs::read_dir(&uploads).unwrap() {
            for entry in std::fs::read_dir(dir.unwrap().path()).unwrap() {
                let path = entry.unwrap().path();
                actual.insert(path.file_name().unwrap().to_str().unwrap().to_owned(),std::fs::read(&path).unwrap());
            }
        }
        assert_eq!(actual.len(),2);
        assert_eq!(actual["first file.txt"],b"preview");
        assert_eq!(actual["last.bin"].as_slice(),contents);
        Ok(())
    }).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn disconnecting_and_reconnecting_returns_to_the_same_live_session() {
    exercise([1, 1], |app, _| {
        app.press("night")?;
        app.press_key(super::fixture::platform("cmd+/", "ctrl+shift+/"))?;
        app.wait_for_within("Logs", VIEW_WAIT)?;
        app.press_keys(&["k", "e", "e", "p", "enter"])?;
        app.wait_until("night received input", VIEW_WAIT, |s| {
            s.texts().iter().any(|line| line.contains("pty "))
        })?;
        app.press_key(super::fixture::platform("cmd+,", "ctrl+shift+,"))?;
        app.press("Remote Hosts")?;
        app.press("Disconnect")?;
        app.wait_for_within("Reconnect", WAIT)?;
        app.wait_for_gone("monitor", WAIT)?;
        app.press("Reconnect")?;
        app.wait_for_within("Logs", VIEW_WAIT)?;
        app.wait_until("night still has its output", VIEW_WAIT, |s| {
            s.texts().iter().any(|line| line.contains("pty "))
        })?;
        assert!(!app.shows("Editor"));
        Ok(())
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn moving_a_split_to_a_new_tab_retains_the_terminal_and_focus() {
    exercise([1, 1], |app, _| {
        split_right(app)?;
        wait_for_new_shell(app)?;
        app.press_keys(&["a", "b", "enter"])?;
        wait_for_shell_line(app, "ab")?;
        app.press("Command palette")?;
        app.type_text("Search commands", "Move pane to new tab")?;
        app.press_key("enter")?;
        app.wait_for_gone("monitor", VIEW_WAIT)?;
        app.wait_for_within("ab", VIEW_WAIT)?;
        app.press_keys(&["c", "d", "enter"])?;
        wait_for_shell_line(app, "cd")?;
        app.press("Editor")?;
        app.wait_for_within("monitor", VIEW_WAIT)?;
        app.wait_for_gone("test-shell-ready", VIEW_WAIT)?;
        Ok(())
    })
    .await
}

fn show_move_tab_to_new_window(app: &mut Headless) -> Result<(), String> {
    app.press("Command palette")?;
    app.type_text("Search commands", "Move tab to new window")?;
    app.press_key("enter")?;
    app.wait_for_within("Move tab to new window?", WAIT)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancelling_a_tab_move_keeps_the_original_window_and_its_input() {
    exercise([1, 1], |app, _| {
        open_tab_with_output(app)?;
        show_move_tab_to_new_window(app)?;
        app.press("Cancel")?;
        app.wait_for_gone("Move tab to new window?", VIEW_WAIT)?;
        assert_eq!(app.window_ids()?, ["main"]);
        app.press_keys(&["s", "t", "a", "y", "enter"])?;
        wait_for_shell_line(app, "stay")
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn moving_a_tab_to_a_new_window_uses_an_independent_session_and_preserves_input() {
    exercise([1, 1], |app, _| {
        app.press_key(super::fixture::platform("cmd+/", "ctrl+shift+/"))?;
        open_tab_with_output(app)?;
        show_move_tab_to_new_window(app)?;
        app.press("Move tab")?;
        app.wait_for_within("monitor", VIEW_WAIT)?;
        app.wait_for_within("keep", VIEW_WAIT)?;
        let second = app
            .window_ids()?
            .into_iter()
            .find(|id| id != "main")
            .unwrap();
        app.press_keys(&["m", "o", "r", "e", "enter"])?;
        wait_for_shell_line(app, "more")?;
        app.press_window_close(&second)?;
        app.wait_for_gone("test-shell-ready", VIEW_WAIT)?;
        assert!(app.shows("Editor"));
        app.press_keys(&["o", "k", "enter"])?;
        app.wait_until("original window accepts input", VIEW_WAIT, |s| {
            s.texts().iter().any(|t| t.contains("pty "))
        })?;
        Ok(())
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn opting_into_close_session_for_the_last_pane_still_allows_reopening_it() {
    use super::fixture::platform;
    exercise([1, 1], |app, _| {
        app.press_keys(&["k", "e", "e", "p", "enter"])?;
        app.wait_until("output before closing", VIEW_WAIT, |s| {
            s.texts().iter().any(|t| t.contains("pty "))
        })?;
        app.press("Settings")?;
        app.type_text("Search settings", "closing last")?;
        app.press("Closing last tab · Close session")?;
        app.press("Undo Close · 15 s")?;
        app.press("Done")?;
        app.press_key(platform("cmd+w", "ctrl+shift+w"))?;
        app.wait_until("explicit session warning", WAIT, |s| {
            s.texts()
                .iter()
                .any(|t| t.contains("also closes its session") && t.contains("15 seconds"))
        })?;
        app.press("Confirm close pane")?;
        app.wait_for_gone("day", VIEW_WAIT)?;
        app.press_key(platform("cmd+shift+t", "ctrl+shift+u"))?;
        app.wait_for_within("Editor", VIEW_WAIT)?;
        app.wait_until("same output after reopening", VIEW_WAIT, |s| {
            s.texts().iter().any(|t| t.contains("pty "))
        })?;
        Ok(())
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn server_settings_show_the_same_listener_as_the_tray_and_cancel_stopping_two_sessions() {
    exercise([1, 1], |app, listen| {
        app.press("Settings")?;
        app.press("Server")?;
        app.press("Refresh Status")?;
        app.wait_for_within("Copy Rex SSH Address", VIEW_WAIT)?;
        let title = format!("mpx {} running · 2 sessions", env!("CARGO_PKG_VERSION"));
        assert!(app.shows(&title));
        assert!(
            app.screen()
                .texts()
                .iter()
                .any(|t| t.contains("Server API matches"))
        );
        assert!(!app.shows("Restart Local Server…"));
        assert!(super::tray::item(app.screen(), &title).is_some());
        app.press("Copy Rex SSH Address")?;
        app.wait_for_within("Rex SSH address copied", VIEW_WAIT)?;
        assert!(app.screen().clipboard().unwrap().ends_with(listen));
        app.press("Stop Local Server…")?;
        app.wait_for_within("Stop and End 2 sessions", VIEW_WAIT)?;
        assert!(
            app.screen()
                .texts()
                .iter()
                .filter(|t| **t == "night")
                .count()
                >= 2
        );
        app.press("Cancel")?;
        app.press("Done")?;
        app.wait_for_within("Editor", VIEW_WAIT)?;
        assert!(app.shows("night"));
        Ok(())
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn background_activity_counts_unseen_tabs_and_tray_focuses_the_reporting_pane() {
    use super::tray::{choose, item};
    exercise([1,1], |app, listen| {
        let rt = tokio::runtime::Handle::current();
        let (mut client, sid, _) = rt.block_on(phone(listen));
        let created = rt.block_on(client.call("session.new_window", json!({
            "session_id":sid,"focus":false,"window_label":"Task",
            "layout":{"block":{"flavor":SHELL,"label":"Builder",
                "options":{"shell":"none","command":["/bin/sh","-c",
                    r#"while read -r line; do printf 'Finished job\n\033]7501;state=done\007'; done"#]}}}
        }))).unwrap();
        app.wait_for_within("Task", VIEW_WAIT)?;
        let alert = "View Activity · 1 tab";
        assert!(item(app.screen(), alert).is_none());
        app.press("Settings")?;
        app.type_text("Search settings", "background alerts")?;
        app.press("Request attention in the background")?;
        #[cfg(target_os="macos")]
        {
            app.press("Badge Dock icon")?;
            app.press("Play sounds")?;
            app.press("Decrease Sound volume")?;
        }
        app.press("Done")?;
        let write = json!({"session_id":sid,"block_id":created["block_ids"][0],"args":{"data":"go\n"}});
        rt.block_on(client.call("com.superlogical.terminal.write", write)).unwrap();
        app.wait_until("unseen tab", VIEW_WAIT, |s| item(s,alert).is_some())?;
        choose(app, alert);
        app.wait_for_within("Finished job", VIEW_WAIT)?;
        app.wait_until("badge cleared", VIEW_WAIT, |s| item(s,alert).is_none())?;
        app.press("Editor")?;
        app.wait_for_within("monitor", VIEW_WAIT)?;
        assert!(item(app.screen(),alert).is_none());
        rt.block_on(client.close());
        Ok(())
    }).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn local_session_begins_in_the_chosen_directory_with_its_own_executable() {
    exercise_with([1, 1], "", true, |app, _, root| {
        let folder = root.join("private project");
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("marker"), "inside-project\n").unwrap();
        app.press("Settings")?;
        app.type_text("Search settings", "startup command")?;
        app.type_text("Default folder", folder.to_str().unwrap())?;
        app.type_text(
            "Startup command",
            "/bin/sh -c '/bin/cat marker; exec /bin/cat'",
        )?;
        app.press("Save local defaults")?;
        app.press("Done")?;
        app.press_key(fixture::platform("cmd+n", "ctrl+shift+n"))?;
        app.type_text("Session name", "fresh")?;
        app.press("Create session")?;
        app.wait_for_within("inside-project", VIEW_WAIT)?;
        app.press_keys(&["a", "b", "enter"])?;
        app.wait_for_within("ab", VIEW_WAIT)
    })
    .await
}
