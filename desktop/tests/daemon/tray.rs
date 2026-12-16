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
    dir: Prop<String>,
    foreground: Prop<bool>,
}

#[component]
fn MenuApp(props: AppProps, _cx: Scope<NoEvent>) -> impl IntoElement {
    let dir = props.dir.get();
    tray::application(
        tray::Options {
            path: Path::new(&dir).join("desktop/tray.json"),
            local: Endpoint::Local(format!("{dir}/run/control")),
            autostart: false,
            foreground: props.foreground.get(),
            #[cfg(unix)]
            ssh_target: || "dev@studio.local".into(),
        },
        || view().child(text("Workspace")),
    )
}

fn launch(dir: &Path, foreground: bool, login: Option<Arc<Login>>) -> Headless {
    let dir = dir.display().to_string();
    let mut config = EngineConfig::new(Root::new::<MenuApp>(move || AppProps {
        dir: dir.clone().into(),
        foreground: foreground.into(),
    }));
    config.environment.os = Os::MacOs;
    config.login_item = login.map(|l| l as Arc<dyn LoginItemBackend>);
    let mut app = Headless::start(config).unwrap();
    app.first_render().unwrap();
    // The async login query replaces the startup menu. Click actions on
    // the current menu, just as a native user would after it has opened.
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
    dispatch(app, action.id, None);
}

fn dispatch(app: &mut Headless, id: u32, registered: Option<bool>) {
    let mut event = vec![("id", PayloadValue::Number(f64::from(id)))];
    if let Some(registered) = registered {
        event.push(("registered", PayloadValue::Bool(registered)));
    }
    app.engine()
        .control()
        .dispatch_event(ROOT_ID, EventKind::Menu, EventPayload::Map(event));
}

fn registration(screen: &Screen) -> Option<u32> {
    screen.commands().iter().rev().find_map(|(_, command)| {
        if let Command::Desktop(command) = command
            && let DesktopCommand::RegisterGlobalShortcut { id, .. } = &**command
        {
            return Some(*id);
        }
        None
    })
}

const SHORTCUT: &str = if cfg!(target_os = "macos") {
    "Global Shortcut · ⌃⌘M"
} else {
    "Global Shortcut · Ctrl+Alt+M"
};

#[test]
fn global_shortcut_hides_and_refocuses_the_same_window_and_reopens_a_closed_one() {
    let temp = tempfile::tempdir().unwrap();
    let mut app = launch(temp.path(), false, None);
    app.wait_for_within("Workspace", WAIT).unwrap();
    assert!(registration(app.screen()).is_none());
    choose(&mut app, SHORTCUT);
    app.wait_until("registration requested", WAIT, |s| {
        registration(s).is_some()
    })
    .unwrap();
    let id = registration(app.screen()).unwrap();
    dispatch(&mut app, id, Some(true));
    app.wait_until("registered", WAIT, |s| {
        item(s, SHORTCUT).is_some_and(|a| a.checked == Some(true))
    })
    .unwrap();
    dispatch(&mut app, id, None);
    app.wait(Duration::from_millis(25)).unwrap();
    assert!(!app.window_state("main").unwrap().unwrap().visible);
    dispatch(&mut app, id, None);
    app.wait(Duration::from_millis(25)).unwrap();
    assert!(app.window_state("main").unwrap().unwrap().focused);
    app.press_window_close("main").unwrap();
    app.wait_for_gone("Workspace", WAIT).unwrap();
    dispatch(&mut app, id, None);
    app.wait_for_within("Workspace", WAIT).unwrap();
    drop(app);
    let mut app = launch(temp.path(), false, None);
    let id = registration(app.screen()).expect("re-register the saved shortcut");
    dispatch(&mut app, id, Some(true));
    choose(&mut app, SHORTCUT);
    app.wait_until("shortcut off", WAIT, |s| {
        item(s, SHORTCUT).is_some_and(|a| a.checked == Some(false))
    })
    .unwrap();
    app.press_window_close("main").unwrap();
    dispatch(&mut app, id, None);
    app.wait(Duration::from_millis(25)).unwrap();
    assert!(app.window_ids().unwrap().is_empty());
    drop(app);
    let app = launch(temp.path(), false, None);
    assert!(registration(app.screen()).is_none());
}

#[test]
fn a_busy_global_shortcut_does_not_get_saved() {
    let temp = tempfile::tempdir().unwrap();
    let mut app = launch(temp.path(), false, None);
    choose(&mut app, SHORTCUT);
    app.wait_until("registration requested", WAIT, |s| {
        registration(s).is_some()
    })
    .unwrap();
    let id = registration(app.screen()).unwrap();
    dispatch(&mut app, id, Some(false));
    app.wait_until("registration refused", WAIT, |s| {
        item(s, "Global shortcut unavailable or already in use").is_some()
    })
    .unwrap();
    assert_eq!(item(app.screen(), SHORTCUT).unwrap().checked, Some(false));
    drop(app);
    let app = launch(temp.path(), false, None);
    assert!(registration(app.screen()).is_none());
}

#[test]
fn close_leaves_a_usable_tray_and_reopen_never_duplicates_the_window() {
    let temp = tempfile::tempdir().unwrap();
    let mut app = launch(temp.path(), false, None);
    app.wait_for_within("Workspace", WAIT).unwrap();
    app.press_window_close("main").unwrap();
    app.wait_for_gone("Workspace", WAIT).unwrap();
    assert!(!app.quit());
    assert!(menu(app.screen()).unwrap().icon.is_some());
    choose(&mut app, "Open Workspace");
    app.wait_for_within("Workspace", WAIT).unwrap();
    choose(&mut app, "Open Workspace");
    app.reopen().unwrap();
    assert_eq!(app.window_ids().unwrap(), ["main"]);
    choose(&mut app, "Start at Login");
    app.wait_until("login unavailable", WAIT, |s| {
        item(s, "Use the packaged mpx app to change login items").is_some()
    })
    .unwrap();
    choose(&mut app, "Quit mpx");
    app.wait(Duration::from_millis(25)).unwrap();
    assert!(app.quit());
}

#[test]
fn background_launch_and_the_system_login_item_are_independent_and_reversible() {
    let temp = tempfile::tempdir().unwrap();
    let login = Arc::new(Login::default());
    let hidden = if cfg!(target_os = "macos") {
        "Start in Menu Bar"
    } else {
        "Start in Tray"
    };
    let mut app = launch(temp.path(), false, Some(login.clone()));
    choose(&mut app, hidden);
    app.wait_until("start hidden", WAIT, |s| {
        item(s, hidden).is_some_and(|a| a.checked == Some(true))
    })
    .unwrap();
    assert_eq!(login.status().unwrap(), LoginItemStatus::Disabled);
    choose(&mut app, "Start at Login");
    app.wait_until("registered", WAIT, |s| {
        item(s, "Start at Login").is_some_and(|a| a.enabled && a.checked == Some(true))
    })
    .unwrap();
    assert_eq!(login.status().unwrap(), LoginItemStatus::Enabled);
    drop(app);
    let mut app = launch(temp.path(), false, Some(login.clone()));
    assert!(app.window_ids().unwrap().is_empty());
    app.reopen().unwrap();
    app.wait_for_within("Workspace", WAIT).unwrap();
    choose(&mut app, "Start at Login");
    app.wait_until("unregistered", WAIT, |s| {
        // The menu is also unchecked while the login backend is still busy.
        item(s, "Start at Login").is_some_and(|a| a.enabled && a.checked == Some(false))
    })
    .unwrap();
    assert_eq!(login.status().unwrap(), LoginItemStatus::Disabled);
    drop(app);
    let mut app = launch(temp.path(), true, Some(login));
    app.wait_for_within("Workspace", WAIT).unwrap();
    choose(&mut app, hidden);
    app.wait_until("show at startup", WAIT, |s| {
        item(s, hidden).is_some_and(|a| a.checked == Some(false))
    })
    .unwrap();
    drop(app);
    let mut app = launch(temp.path(), false, None);
    app.wait_for_within("Workspace", WAIT).unwrap();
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
async fn hidden_menu_manages_the_local_listener_and_copies_its_address_without_a_window() {
    tokio::time::timeout(Duration::from_millis(1650), async {
        let temp = tempfile::tempdir_in("/tmp").unwrap();
        let mut server = super::sessions::start(temp.path()).await;
        let root = temp.path().to_owned();
        std::fs::create_dir(root.join("desktop")).unwrap();
        std::fs::write(root.join("desktop/tray.json"), br#"{"start_hidden":true}"#).unwrap();
        server.client.close().await;
        tokio::task::spawn_blocking(move || {
            let mut app = launch(&root, false, None);
            assert!(app.window_ids().unwrap().is_empty());
            choose(&mut app, "Refresh Status");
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
        })
        .await
        .unwrap();
        server.task.await.unwrap().unwrap();
    })
    .await
    .unwrap();
}
