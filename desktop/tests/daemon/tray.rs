use super::*;
use mpx_gui::tray;
use nsh_core::{
    Command, EventKind, EventPayload, PayloadValue, ROOT_ID,
    desktop::{DesktopCommand, LoginItemBackend, LoginItemStatus, MenuAction, MenuItem, Tray},
    element::Root,
    platform::Os,
};
use nsh_testing::Screen;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Default)]
struct Login(AtomicBool);

impl LoginItemBackend for Login {
    fn status(&self) -> std::io::Result<LoginItemStatus> {
        Ok(if self.0.load(Ordering::Relaxed) {
            LoginItemStatus::Enabled
        } else {
            LoginItemStatus::Disabled
        })
    }

    fn set(&self, enabled: bool) -> std::io::Result<LoginItemStatus> {
        self.0.store(enabled, Ordering::Relaxed);
        self.status()
    }
}

#[derive(Debug, PartialEq, Clone, Props)]
struct AppProps {
    listener: Prop<String>,
}

#[component]
fn MenuApp(props: AppProps, _cx: Scope<NoEvent>) -> impl IntoElement {
    tray::application(tray::Options {
        local: Endpoint::Local(props.listener.get()),
        autostart: false,
        #[cfg(unix)]
        ssh_target: || "dev@studio.local".into(),
    })
}

fn launch(listener: String) -> Headless {
    let mut config = EngineConfig::new(Root::new::<MenuApp>(move || AppProps {
        listener: listener.clone().into(),
    }));
    config.environment.os = if cfg!(windows) {
        Os::Windows
    } else {
        Os::MacOs
    };
    config.login_item = Some(Arc::new(Login::default()));
    let mut app = Headless::start(config).unwrap();
    app.first_render().unwrap();
    app.wait_until("login status checked", WAIT, |s| {
        item(s, "Start at Login").is_some_and(|a| a.enabled)
    })
    .unwrap();
    app
}

fn menu(screen: &Screen) -> Option<&Tray> {
    screen.commands().iter().rev().find_map(|(_, command)| {
        if let Command::Desktop(command) = command
            && let DesktopCommand::SetTray(tray) = &**command
        {
            return tray.as_ref();
        }
        None
    })
}

fn item(screen: &Screen, label: &str) -> Option<MenuAction> {
    let mut result = None;
    MenuItem::each_action(&menu(screen)?.menu, &mut |action| {
        if action.label == label {
            result = Some(action.clone());
        }
    });
    result
}

fn choose(app: &mut Headless, label: &str) {
    app.wait_until(label, WAIT, |s| item(s, label).is_some_and(|a| a.enabled))
        .unwrap();
    let action = item(app.screen(), label).unwrap();
    app.engine().control().dispatch_event(
        ROOT_ID,
        EventKind::Menu,
        EventPayload::Map(vec![("id", PayloadValue::Number(f64::from(action.id)))]),
    );
}

#[test]
fn stopped_server_tray_copies_the_address_and_registers_at_login_without_opening_a_window() {
    let dir = tempfile::tempdir().unwrap();
    let listener = mpx::ipc::endpoint_in(dir.path(), "control");
    let address = Endpoint::Local(listener.clone()).uri();
    let mut app = launch(listener);

    app.wait_until("server stopped", WAIT, |s| {
        item(s, "Start Local Server").is_some_and(|a| a.enabled)
    })
    .unwrap();
    choose(&mut app, "Start at Login");
    app.wait_until("registered at login", WAIT, |s| {
        item(s, "Start at Login").is_some_and(|a| a.enabled && a.checked == Some(true))
    })
    .unwrap();
    choose(&mut app, "Copy Local Socket");
    app.wait_until("local address copied", WAIT, |s| {
        s.clipboard() == Some(address.as_str())
    })
    .unwrap();
    app.reopen().unwrap();
    assert!(app.window_ids().unwrap().is_empty());
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tray_refuses_a_replaced_server_or_a_new_session_and_never_autostarts_on_refresh() {
    use super::sessions::start;
    use tray::{Request::*, manage};
    tokio::time::timeout(Duration::from_millis(1550), async {
        let temp = tempfile::tempdir_in("/tmp").unwrap();
        let mut old = start(temp.path()).await;
        let local = Endpoint::Local(old.listen.clone());
        // Start is idempotent with an existing listener.
        let status = manage(local.clone(), Start).await.unwrap().unwrap();
        assert_eq!(status.sessions, 0);
        assert!(status.version.starts_with(env!("CARGO_PKG_VERSION")));
        old.client.close().await;
        old.stop.send(()).unwrap();
        old.task.await.unwrap().unwrap();
        assert!(manage(local.clone(), Inspect).await.unwrap().is_none());
        assert!(
            manage(Endpoint::Ssh("ssh://other".into()), Start)
                .await
                .is_err()
        );

        let mut replacement = start(temp.path()).await;
        let stale = manage(local.clone(), Stop(status)).await.unwrap_err();
        assert!(stale.contains("changed"));
        let current = manage(local.clone(), Inspect).await.unwrap().unwrap();
        replacement
            .client
            .call("session.create", serde_json::json!({"label":"live"}))
            .await
            .unwrap();
        let stale = manage(local.clone(), Stop(current)).await.unwrap_err();
        assert!(stale.contains("changed"));
        let status = manage(local.clone(), Inspect).await.unwrap().unwrap();
        assert_eq!(status.sessions, 1);
        replacement.client.close().await;
        assert!(manage(local, Stop(status)).await.unwrap().is_none());
        replacement.task.await.unwrap().unwrap();
    })
    .await
    .unwrap();
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn server_only_tray_manages_the_listener_and_never_opens_a_workspace() {
    tokio::time::timeout(Duration::from_millis(1650), async {
        let temp = tempfile::tempdir_in("/tmp").unwrap();
        let mut server = super::sessions::start(temp.path()).await;
        let root = temp.path().to_owned();
        std::fs::create_dir(root.join("desktop")).unwrap();
        std::fs::write(
            root.join("desktop/tray.json"),
            br#"{"global_shortcut":true}"#,
        )
        .unwrap();
        server.client.close().await;
        tokio::task::spawn_blocking(move || {
            let mut app = launch(server.listen.clone());
            app.reopen().unwrap();
            assert!(app.window_ids().unwrap().is_empty());
            for action in [
                "Open Workspace",
                "New Window",
                "Quick Terminal",
                "Settings…",
                "Global Shortcut · ⌃⌘M",
            ] {
                assert!(item(app.screen(), action).is_none(), "{action}");
            }
            choose(&mut app, "Copy Rex SSH Address");
            let address = format!("ssh://dev@studio.local{}", server.listen);
            app.wait_until("verified listener", WAIT, |s| {
                s.clipboard() == Some(address.as_str())
                    && item(s, "Rex SSH address copied").is_some()
            })
            .unwrap();
            choose(&mut app, "Disconnect Clients and Stop");
            app.wait_until("server stopped", Duration::from_millis(450), |s| {
                item(s, "Start Local Server").is_some_and(|a| a.enabled)
            })
            .unwrap_or_else(|e| panic!("{e}: {:?}", menu(app.screen())));
            assert!(app.window_ids().unwrap().is_empty());
            choose(&mut app, "Quit Tray");
            app.wait(Duration::from_millis(25)).unwrap();
            assert!(app.quit());
        })
        .await
        .unwrap();
        server.task.await.unwrap().unwrap();
    })
    .await
    .unwrap();
}
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reviewed_stop_checks_names_even_when_the_number_of_sessions_has_not_changed() {
    use serde_json::json;
    use tray::{Request, Review, manage};
    tokio::time::timeout(Duration::from_millis(1650), async {
        let temp = tempfile::tempdir_in("/tmp").unwrap();
        let mut server = super::sessions::start(temp.path()).await;
        let local = Endpoint::Local(server.listen.clone());
        let created = server
            .client
            .call("session.create", json!({"label":"before"}))
            .await
            .unwrap();
        let sid = &created["session_id"];
        server
            .client
            .call("session.attach", json!({"session_id":sid}))
            .await
            .unwrap();
        let status = manage(local.clone(), Request::Inspect)
            .await
            .unwrap()
            .unwrap();
        // An embedded daemon cannot be relaunched with desktop defaults.
        assert!(Review::prepare(&local, status.clone(), true).await.is_err());
        let checked = Review::prepare(&local, status.clone(), false)
            .await
            .unwrap();
        assert_eq!(checked.names().collect::<Vec<_>>(), ["before"]);
        server
            .client
            .call(
                "session.set_label",
                json!({"session_id":sid,"label":"after"}),
            )
            .await
            .unwrap();
        assert!(
            manage(local.clone(), Request::Confirmed(checked))
                .await
                .unwrap_err()
                .contains("changed")
        );
        let updated = Review::prepare(&local, status, false).await.unwrap();
        assert_eq!(updated.names().collect::<Vec<_>>(), ["after"]);
        server.client.close().await;
        assert_eq!(
            manage(local, Request::Confirmed(updated)).await.unwrap(),
            None
        );
        server.task.await.unwrap().unwrap();
    })
    .await
    .unwrap();
}
