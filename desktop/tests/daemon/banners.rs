//! Drive the OS side of NSH's permission and notification protocol. Tests
//! never ask macOS for access or put messages in the user's Notification Center.
use super::{fixture::*, *};
use mpx::rex::workspace::{Notice, Progress, Report};
use nsh_core::{
    EventKind, EventPayload, PayloadValue, ROOT_ID,
    notifications::{Notification, NotificationCommand as Action},
};
use nsh_testing::Screen;
use std::time::Instant;

fn launch(appearance: &str) -> Result<Workspace, String> {
    let mut b = working();
    b.reports.clear();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("appearance.json"), appearance).unwrap();
    std::fs::write(dir.path().join("tray.json"), r#"{"global_shortcut":true}"#).unwrap();
    Workspace::mount(b, dir, |dir, link| {
        let store = dir.join("hosts.json").display().to_string();
        let local = dir.join("control").display().to_string();
        let mut config = EngineConfig::new(mpx_gui::root_with::<Desktop>(move || {
            provide_context(link.clone());
            ShellProps {
                store: store.clone().into(),
                local: local.clone().into(),
            }
        }));
        config.viewport = size(px(1120.), px(700.));
        config.environment.os = nsh_core::platform::Os::MacOs;
        config.environment.notifications = true;
        let mut app = Headless::start(config).unwrap();
        app.first_render().unwrap();
        app
    })
}

fn actions(s: &Screen) -> impl DoubleEndedIterator<Item = &Action> {
    s.commands()
        .iter()
        .filter_map(|(_, command)| match command {
            nsh_core::Command::Notification(action) => Some(action),
            _ => None,
        })
}

fn reply(app: &Headless, fields: Vec<(&'static str, PayloadValue)>) {
    app.engine().control().dispatch_event(
        ROOT_ID,
        EventKind::Notification,
        EventPayload::Map(fields),
    );
}

fn hide(app: &mut Headless) -> Result<(), String> {
    let id = tray::registration(app.screen()).unwrap();
    tray::dispatch(app, id, Some(true));
    app.wait(Duration::from_millis(18))?;
    tray::dispatch(app, id, None);
    app.wait(Duration::from_millis(18))?;
    assert!(!app.window_state("main")?.unwrap().visible);
    Ok(())
}

fn shown(screen: &Screen) -> Vec<Notification> {
    actions(screen)
        .filter_map(|a| match a {
            Action::Show { notification, .. } => Some(notification.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn enabling_a_source_requests_permission_and_only_persists_a_grant() -> Result<(), String> {
    let mut w = launch("{}")?;
    w.app.press("Settings")?;
    w.app.type_text("Search settings", "system notifications")?;
    assert!(!actions(w.app.screen()).any(|a| matches!(a, Action::Permission { .. })));
    for (source, answer) in [
        ("Show system notifications", "denied"),
        ("Terminal notifications", "granted"),
    ] {
        w.app.press(source)?;
        let id = actions(w.app.screen())
            .rev()
            .find_map(|a| match a {
                Action::Permission { id, ask: true } => Some(*id),
                _ => None,
            })
            .expect("explicit permission request");
        reply(
            &w.app,
            vec![
                ("id", PayloadValue::Number(id.into())),
                ("permission", PayloadValue::Str(answer.into())),
            ],
        );
        if answer == "denied" {
            w.app
                .wait_for_within("Allow mpx in System Settings → Notifications.", WAIT)?;
        } else {
            w.app.wait_for_within("Show message previews", WAIT)?;
        }
    }
    let path = w.dir.path().join("appearance.json");
    let saved: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(saved["notifications"]["system"], false);
    assert_eq!(saved["notifications"]["terminal"], true);
    w.app.press("Terminal notifications")?;
    w.app.wait_for_gone("Show message previews", WAIT)?;
    Ok(())
}

#[test]
fn a_private_background_report_routes_only_to_the_unseen_pane() -> Result<(), String> {
    let mut w = launch(r#"{"notifications":{"system":true,"badge":true}}"#)?;
    let mut b = working();
    b.panes[1].item.label = "Foreground".into();
    w.update(b.clone(), "Foreground")?;
    w.app.wait_until("one unseen task", WAIT, |s| {
        actions(s).any(|a| matches!(a, Action::SetBadge(1)))
    })?;
    hide(&mut w.app)?;
    assert!(shown(w.app.screen()).is_empty());
    b.reports.insert(
        "p3".into(),
        Report {
            state: Progress::Done,
            text: "Private directory · Done".into(),
        },
    );
    w.updates
        .try_send(Update::State(Box::new(b.clone())))
        .unwrap();
    w.app
        .wait_until("background completion", WAIT, |s| !shown(s).is_empty())?;
    let notices = shown(w.app.screen());
    assert_eq!(notices.len(), 1);
    let note = &notices[0];
    assert_eq!(note.title, "A program finished");
    assert!(note.silent && !note.body.contains("Private") && !note.id.contains("p3"));
    b.reports.get_mut("p3").unwrap().text = "Another report".into();
    w.updates.try_send(Update::State(Box::new(b))).unwrap();
    w.app.wait(Duration::from_millis(15))?;
    assert_eq!(shown(w.app.screen()).len(), 1);
    reply(
        &w.app,
        vec![("pressed", PayloadValue::Str(note.id.clone()))],
    );
    w.app.wait_for_within("Foreground", WAIT)?;
    assert!(w.app.window_state("main")?.unwrap().focused);
    assert_eq!(w.request("session.focus_block")["block_id"], "p3");
    Ok(())
}

#[test]
fn muting_a_tab_silences_system_banners_and_dock_badges() -> Result<(), String> {
    let mut w = launch(r#"{"notifications":{"system":true,"badge":true,"terminal":true}}"#)?;
    w.invoke("Mute tab")?;
    w.app.wait_for_within("Muted tab", WAIT)?;
    hide(&mut w.app)?;
    let mut b = working();
    b.reports.remove("p3");
    b.reports.get_mut("p1").unwrap().state = Progress::Error;
    b.notice = Some(Notice {
        bell: false,
        block: "p2".into(),
        text: "Hidden".into(),
        until: Instant::now() + Duration::from_secs(4),
    });
    w.updates.try_send(Update::State(Box::new(b))).unwrap();
    w.app.wait(Duration::from_millis(30))?;
    assert!(shown(w.app.screen()).is_empty());
    assert!(!actions(w.app.screen()).any(|a| matches!(a, Action::SetBadge(n) if *n > 0)));
    Ok(())
}

#[test]
fn clicking_a_terminal_banner_selects_a_visible_pane_without_a_host_index() -> Result<(), String> {
    let mut w = launch(r#"{"notifications":{"terminal":true}}"#)?;
    hide(&mut w.app)?;
    let mut b = board();
    b.notice = Some(Notice {
        bell: false,
        block: "p2".into(),
        text: "Secret".into(),
        until: Instant::now() + Duration::from_secs(4),
    });
    w.updates.try_send(Update::State(Box::new(b))).unwrap();
    w.app
        .wait_until("terminal message", WAIT, |s| !shown(s).is_empty())?;
    let note = shown(w.app.screen()).remove(0);
    assert!(!note.body.contains("Secret"));
    reply(&w.app, vec![("pressed", PayloadValue::Str(note.id))]);
    w.app.wait_for_within("Logs", WAIT)?;
    assert_eq!(w.request("session.focus_block")["block_id"], "p2");
    Ok(())
}

#[test]
fn only_osc_messages_reach_the_system_and_an_old_host_cannot_receive_a_click() -> Result<(), String>
{
    let mut w = launch(r#"{"notifications":{"terminal":true,"previews":true}}"#)?;
    hide(&mut w.app)?;
    let mut b = working();
    for bell in [true, false] {
        b.notice = Some(Notice {
            bell,
            block: "p2".into(),
            text: if bell { "Bell" } else { "Finished build" }.into(),
            until: Instant::now() + Duration::from_secs(4),
        });
        w.updates
            .try_send(Update::State(Box::new(b.clone())))
            .unwrap();
        w.app.wait(Duration::from_millis(25))?;
        assert_eq!(shown(w.app.screen()).len(), usize::from(!bell));
    }
    let note = shown(w.app.screen()).remove(0);
    assert_eq!(note.title, "Terminal message");
    assert_eq!(note.body, "Finished build");
    b.identity.instance = "replacement".into();
    b.notice = None;
    w.updates.try_send(Update::State(Box::new(b))).unwrap();
    w.app.wait_until("withdraw old alert", WAIT, |s| {
        actions(s).any(|a| matches!(a,Action::Close(id) if id == &note.id))
    })?;
    reply(&w.app, vec![("pressed", PayloadValue::Str(note.id))]);
    w.app.wait(Duration::from_millis(15))?;
    assert!(!w.app.window_state("main")?.unwrap().visible);
    assert!(!w.drain().iter().any(|c| matches!(
        c,
        Command::Request {
            method: "session.focus_block",
            ..
        }
    )));
    Ok(())
}
