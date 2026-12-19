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
    server_only: Prop<bool>,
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
            server_only: props.server_only.get(),
            #[cfg(unix)]
            ssh_target: || "dev@studio.local".into(),
        },
        move || {
            view()
                .flex_1()
                .child(text("Workspace"))
                .child(mpx_gui::workspace(
                    mpx_gui::AppOptions {
                        profile_path: Path::new(&dir).join("hosts.json"),
                        font_path: Path::new(&dir).join("font.json"),
                        theme_dir: None,
                        font_families: Vec::new,
                        agents: None,
                        #[cfg(unix)]
                        ssh_target: || "local.test".into(),
                        #[cfg(unix)]
                        tailnet_lookup: || Box::pin(async { Vec::new() }),
                    },
                    |_| {
                        Err(mpx::rex::Error {
                            code: "offline",
                            status: 503,
                            message: "No connection".into(),
                        })
                    },
                ))
        },
    )
}

fn launch(dir: &Path, foreground: bool, login: Option<Arc<Login>>) -> Headless {
    launch_mode(dir, foreground, false, login)
}

fn launch_mode(
    dir: &Path,
    foreground: bool,
    server_only: bool,
    login: Option<Arc<Login>>,
) -> Headless {
    let dir = dir.display().to_string();
    let mut config = EngineConfig::new(Root::new::<MenuApp>(move || AppProps {
        dir: dir.clone().into(),
        foreground: foreground.into(),
        server_only: server_only.into(),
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

pub(super) fn item(screen: &Screen, label: &str) -> Option<MenuAction> {
    let mut result = None;
    MenuItem::each_action(&menu(screen)?.menu, &mut |action| {
        if action.label == label {
            result = Some(action.clone());
        }
    });
    result
}

pub(super) fn choose(app: &mut Headless, label: &str) {
    app.wait_until(label, WAIT, |s| item(s, label).is_some_and(|a| a.enabled))
        .unwrap();
    let action = item(app.screen(), label).unwrap();
    dispatch(app, action.id, None);
}

pub(super) fn dispatch(app: &mut Headless, id: u32, registered: Option<bool>) {
    let mut event = vec![("id", PayloadValue::Number(f64::from(id)))];
    if let Some(registered) = registered {
        event.push(("registered", PayloadValue::Bool(registered)));
    }
    app.engine()
        .control()
        .dispatch_event(ROOT_ID, EventKind::Menu, EventPayload::Map(event));
}

pub(super) fn registration(screen: &Screen) -> Option<u32> {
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
            let login = Arc::new(Login::default());
            let mut app = launch_mode(&root, false, true, Some(login));
            app.reopen().unwrap();
            assert!(app.window_ids().unwrap().is_empty());
            for action in [
                "Open Workspace",
                "New Window",
                "Quick Terminal",
                "Settings…",
                SHORTCUT,
            ] {
                assert!(item(app.screen(), action).is_none(), "{action}");
            }
            assert!(registration(app.screen()).is_none());
            choose(&mut app, "Start at Login");
            app.wait_until("registered", WAIT, |s| {
                item(s, "Start at Login").is_some_and(|a| a.enabled && a.checked == Some(true))
            })
            .unwrap();
            choose(&mut app, "Copy Local Socket");
            let socket = format!("unix://{}", server.listen);
            app.wait_until("local socket copied", WAIT, |s| {
                s.clipboard() == Some(socket.as_str())
            })
            .unwrap();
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

#[test]
fn settings_in_the_tray_can_reopen_a_closed_window_and_inspect_without_starting()
-> Result<(), String> {
    let temp = tempfile::tempdir().unwrap();
    let mut app = launch(temp.path(), true, None);
    app.press_window_close("main")?;
    app.wait_for_gone("Workspace", WAIT)?;
    choose(&mut app, "Settings…");
    app.wait_for_within("Search settings", WAIT)?;
    choose(&mut app, "Manage Local Server…");
    app.wait_for_within("Refresh Status", WAIT)?;
    app.press("Refresh Status")?;
    app.wait_for_within("Local server stopped", WAIT)?;
    assert!(app.shows("Start Local Server"));
    assert!(!temp.path().join("run/control").exists());
    assert_eq!(app.window_ids()?, ["main"]);
    choose(&mut app, "Settings…");
    app.wait_for_within("Local server stopped", WAIT)?;
    assert_eq!(app.window_ids()?, ["main"]);
    Ok(())
}

#[test]
fn settings_and_the_tray_share_launch_controls() -> Result<(), String> {
    let temp = tempfile::tempdir().unwrap();
    let login = Arc::new(Login::default());
    let mut app = launch(temp.path(), true, Some(login.clone()));
    app.press("Settings")?;
    app.press("General")?;
    app.press("Show window on launch")?;
    let hidden = if cfg!(target_os = "macos") {
        "Start in Menu Bar"
    } else {
        "Start in Tray"
    };
    app.wait_until("tray starts hidden", WAIT, |s| {
        item(s, hidden).is_some_and(|a| a.checked == Some(true))
    })?;
    app.press("Start at Login")?;
    app.wait_until("registered", WAIT, |s| {
        item(s, "Start at Login").is_some_and(|a| a.checked == Some(true))
    })?;
    assert_eq!(login.status().unwrap(), LoginItemStatus::Enabled);
    choose(&mut app, hidden);
    app.wait_until("tray starts open", WAIT, |s| {
        item(s, hidden).is_some_and(|a| a.checked == Some(false))
    })?;
    app.press("Show window on launch")?;
    app.wait_until("settings used new tray value", WAIT, |s| {
        item(s, hidden).is_some_and(|a| a.checked == Some(true))
    })?;
    app.press("Global shortcut · ⌃⌘M")?;
    app.wait_until("registration requested", WAIT, |s| {
        registration(s).is_some()
    })?;
    let id = registration(app.screen()).unwrap();
    dispatch(&mut app, id, Some(true));
    app.wait_until("registered", WAIT, |s| {
        item(s, SHORTCUT).is_some_and(|a| a.checked == Some(true))
    })?;
    Ok(())
}

#[test]
fn closing_a_window_with_a_live_preview_restores_the_other_windows_theme() -> Result<(), String> {
    use super::themes::workspace_color;
    let temp = tempfile::tempdir().unwrap();
    let mut app = launch(temp.path(), true, None);
    let original = workspace_color(&app);
    app.press_key("cmd+shift+p")?;
    app.type_text("Search commands", "change theme")?;
    app.press_key("enter")?;
    app.type_text("Search themes", "tomorrow dark")?;
    assert_eq!(workspace_color(&app), 0x252729);
    choose(&mut app, "New Window");
    app.wait_until("two workspaces", WAIT, |screen| {
        screen.texts().iter().filter(|s| **s == "Workspace").count() == 2
    })?;
    app.press_window_close("main")?;
    app.wait_for_gone("Search themes", WAIT)?;
    assert_eq!(workspace_color(&app), original);
    assert!(!temp.path().join("appearance.json").exists());
    Ok(())
}

#[test]
fn a_new_window_has_its_own_dialog_but_the_same_font_and_tray() -> Result<(), String> {
    let temp = tempfile::tempdir().unwrap();
    let mut app = launch(temp.path(), true, None);
    app.wait_for_within("Workspace", WAIT)?;
    app.press_key("cmd+shift+n")?;
    app.wait_until("two workspaces", WAIT, |screen| {
        screen.texts().iter().filter(|s| **s == "Workspace").count() == 2
    })?;
    let ids = app.window_ids()?;
    assert_eq!(ids.len(), 2);
    let second = ids.iter().find(|id| *id != "main").unwrap();
    app.press_key("cmd+=")?;
    app.press_key("cmd+,")?;
    app.wait_for_within("General", WAIT)?;
    assert_eq!(
        app.screen()
            .texts()
            .iter()
            .filter(|s| **s == "General")
            .count(),
        1
    );
    app.press_window_close(second)?;
    app.wait_for_gone("General", WAIT)?;
    app.press("Command palette")?;
    app.type_text("Search commands", "Change terminal font")?;
    app.press("Change terminal font")?;
    app.wait_for_within("15 pt", WAIT)?;
    choose(&mut app, "New Window");
    app.wait_until("tray opened another window", WAIT, |screen| {
        screen.texts().iter().filter(|s| **s == "Workspace").count() == 2
    })?;
    app.press_window_close("main")?;
    app.wait_for_gone("15 pt", WAIT)?;
    choose(&mut app, "Open Workspace");
    assert_eq!(app.window_ids()?.len(), 1);
    assert!(app.shows("Workspace"));
    Ok(())
}

#[test]
fn quick_terminal_visibility_is_separate_from_the_last_workspace_and_obeys_blur()
-> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let mut app = launch(dir.path(), true, None);
    choose(&mut app, "Quick Terminal");
    app.wait_until("open quick terminal", WAIT, |s| {
        s.texts().iter().filter(|x| **x == "Workspace").count() == 2
    })?;
    let id = app
        .window_ids()?
        .into_iter()
        .find(|id| id != "main")
        .unwrap();
    assert!(app.window_state(&id)?.unwrap().focused);
    choose(&mut app, "Open Workspace");
    app.wait(Duration::from_millis(25))?;
    assert!(app.window_state("main")?.unwrap().focused);
    assert!(!app.window_state(&id)?.unwrap().visible);
    app.press_key("cmd+,")?;
    app.press("Hide when focus is lost")?;
    app.press("Done")?;
    choose(&mut app, "Quick Terminal");
    app.wait(Duration::from_millis(25))?;
    assert!(app.window_state(&id)?.unwrap().focused);
    choose(&mut app, "Open Workspace");
    app.wait(Duration::from_millis(25))?;
    assert!(app.window_state(&id)?.unwrap().visible);
    assert_eq!(app.window_ids()?.len(), 2);
    app.press_window_close("main")?;
    choose(&mut app, "Open Workspace");
    app.wait(Duration::from_millis(25))?;
    assert!(app.window_state("main")?.is_some());
    Ok(())
}

#[test]
fn quick_terminal_host_and_global_key_persist_only_after_registration_and_can_be_removed()
-> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("hosts.json");
    Profiles::change(&path, |profiles| {
        profiles.save(
            None,
            mpx::rex::hosts::Profile {
                label: "Build".into(),
                endpoints: vec!["ssh://dev@example.test".into()],
                icon: String::new(),
            },
        )
    })
    .unwrap();
    let mut app = launch(dir.path(), true, None);
    app.press("Settings")?;
    app.press("Quick Terminal host")?;
    app.choose_menu_item("Build")?;
    app.wait_for_within("Build", WAIT)?;
    app.press("Edit Quick Terminal shortcut")?;
    app.type_text("Key combination", "cmd+t")?;
    app.press("Save shortcut")?;
    app.wait_for_within("Already assigned to New tab.", WAIT)?;
    app.press("Cancel")?;
    app.press("Edit Quick Terminal shortcut")?;
    app.type_text("Key combination", "ctrl+cmd+j")?;
    app.press("Save shortcut")?;
    app.wait_until("register quick key", WAIT, |s| registration(s).is_some())?;
    let id = registration(app.screen()).unwrap();
    dispatch(&mut app, id, Some(true));
    app.wait_for_gone("Registering…", WAIT)?;
    app.press("Done")?;
    dispatch(&mut app, id, None);
    app.wait_until("global shortcut opened another window", WAIT, |s| {
        s.texts().iter().filter(|x| **x == "Workspace").count() == 2
    })?;
    drop(app);
    let mut app = launch(dir.path(), true, None);
    let id = registration(app.screen()).expect("register saved global shortcut");
    dispatch(&mut app, id, Some(true));
    app.press("Settings")?;
    app.wait_for_within("Build", WAIT)?;
    app.press("Edit Quick Terminal shortcut")?;
    app.press("Remove shortcut")?;
    app.wait_for_within("Record shortcut…", WAIT)?;
    drop(app);
    let app = launch(dir.path(), true, None);
    assert!(registration(app.screen()).is_none());
    Ok(())
}

#[test]
fn unavailable_quick_key_keeps_the_previous_shortcut_and_never_shadows_the_tray_key()
-> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let mut app = launch(dir.path(), true, None);
    app.press("Settings")?;
    app.press("Edit Quick Terminal shortcut")?;
    app.type_text("Key combination", "ctrl+cmd+m")?;
    app.press("Save shortcut")?;
    app.wait_for_within("Reserved for a system or application command.", WAIT)?;
    app.press("Cancel")?;
    app.press("Edit Quick Terminal shortcut")?;
    app.type_text("Key combination", "ctrl+cmd+j")?;
    app.press("Save shortcut")?;
    app.wait_until("registration", WAIT, |s| registration(s).is_some())?;
    let first = registration(app.screen()).unwrap();
    dispatch(&mut app, first, Some(true));
    app.wait_for_gone("Registering…", WAIT)?;
    app.press("Edit Quick Terminal shortcut")?;
    app.type_text("Key combination", "ctrl+cmd+l")?;
    app.press("Save shortcut")?;
    app.wait_until("new registration", WAIT, |s| {
        registration(s).is_some_and(|id| id != first)
    })?;
    let next = registration(app.screen()).unwrap();
    dispatch(&mut app, next, Some(false));
    app.wait_for_within(
        "Quick Terminal shortcut unavailable or already in use",
        WAIT,
    )?;
    app.press("Done")?;
    dispatch(&mut app, first, None);
    app.wait_until("original key still opens quick window", WAIT, |s| {
        s.texts().iter().filter(|t| **t == "Workspace").count() == 2
    })?;
    Ok(())
}

#[test]
fn pinned_quick_terminal_uses_saved_dimensions_and_repositions_without_detaching()
-> Result<(), String> {
    let workspaces = |s: &Screen| s.texts().iter().filter(|t| **t == "Workspace").count();
    let dir = tempfile::tempdir().unwrap();
    let mut app = launch(dir.path(), true, None);
    app.press("Settings")?;
    app.press("Pin to · Bottom")?;
    app.press("Display · Primary")?;
    app.press("Increase Quick Terminal width")?;
    app.press("Increase Quick Terminal height")?;
    app.press("Done")?;
    drop(app);
    let mut app = launch(dir.path(), true, None);
    choose(&mut app, "Quick Terminal");
    app.wait_until("pinned window", WAIT, |s| workspaces(s) == 2)?;
    let id = app
        .window_ids()?
        .into_iter()
        .find(|id| id != "main")
        .unwrap();
    let bottom = app.window_state(&id)?.unwrap().bounds;
    assert_eq!(bottom.origin.y, bottom.size.height);
    assert!((bottom.origin.x.0 * 8. - bottom.size.width.0).abs() <= 1.);
    choose(&mut app, "Open Workspace");
    // Both windows say "Workspace" until the Quick Terminal loses focus.
    app.wait_until("quick terminal hidden", WAIT, |s| workspaces(s) == 1)?;
    assert!(app.window_state("main")?.unwrap().focused);
    assert!(!app.window_state(&id)?.unwrap().visible);
    app.press_key("cmd+,")?;
    app.wait_for_within("Pin to · Top", WAIT)?;
    app.press("Pin to · Top")?;
    app.press("Done")?;
    choose(&mut app, "Quick Terminal");
    app.wait_until("quick terminal reopened", WAIT, |s| workspaces(s) == 2)?;
    let top = app.window_state(&id)?.unwrap().bounds;
    assert_eq!(top.size, bottom.size);
    assert_eq!(top.origin.y, px(0.));
    assert_eq!(app.window_ids()?.len(), 2);
    Ok(())
}

#[test]
fn a_custom_quick_terminal_material_leaves_regular_windows_opaque() -> Result<(), String> {
    let dir = tempfile::tempdir().unwrap();
    let mut app = launch(dir.path(), true, None);
    let alpha = |app: &Headless, label: &str| {
        app.screen()
            .view_style(label)
            .unwrap()
            .unwrap()
            .background_color
            .unwrap()
            & 255
    };
    app.press("Settings")?;
    app.press("Style · Custom")?;
    app.press("Quick toolbar · Hidden")?;
    app.press("Quick material · Glass")?;
    app.press("Increase Quick transparency")?;
    app.press("Done")?;
    assert_eq!(alpha(&app, "id:workspace-surface"), 255);
    choose(&mut app, "Quick Terminal");
    app.wait_for_within("id:quick-surface", WAIT)?;
    assert!(alpha(&app, "id:quick-surface") < 255);
    assert_eq!(alpha(&app, "id:workspace-surface"), 255);
    choose(&mut app, "Open Workspace");
    app.wait(Duration::from_millis(25))?;
    app.press_key("cmd+,")?;
    app.press("Style · Match workspace")?;
    app.press("Done")?;
    choose(&mut app, "Quick Terminal");
    app.wait_for_within("id:quick-surface", WAIT)?;
    assert_eq!(alpha(&app, "id:quick-surface"), 255);
    assert_eq!(app.window_ids()?.len(), 2);
    Ok(())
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
