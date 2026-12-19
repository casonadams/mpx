use super::{fixture::*, *};

#[test]
fn one_spread_zooms_the_target_once_and_pinch_only_restores() -> Result<(), String> {
    use nsh_core::{EventKind, EventPayload, PinchEvent, PinchPhase, geometry::Percentage};
    fn pinch(app: &mut Headless, pane: &str, direction: f32) -> Result<(), String> {
        let id = app.screen().id(pane)?;
        let pos = point(px(60.), px(120.));
        for (phase, delta) in [
            (PinchPhase::Start, 0.01),
            (PinchPhase::Move, 0.1),
            (PinchPhase::Move, 0.12),
            (PinchPhase::Move, 0.4),
            (PinchPhase::End, 0.),
        ] {
            app.engine().control().dispatch_event(
                id,
                EventKind::Pinch,
                EventPayload::Pinch(PinchEvent::new(
                    pos,
                    pos,
                    Percentage(delta * direction),
                    phase,
                    Default::default(),
                )),
            );
        }
        app.press_key(platform("cmd+r", "ctrl+shift+r"))
    }
    let mut w = Workspace::with(board())?;
    let zooms = |w: &mut Workspace| {
        w.drain()
            .into_iter()
            .filter_map(|c| match c {
                Command::Request {
                    method: "session.zoom_block",
                    payload,
                    ..
                } => Some(payload["block_id"].as_str()?.to_string()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    pinch(&mut w.app, "Pane · Logs", -1.)?;
    assert!(zooms(&mut w).is_empty());
    pinch(&mut w.app, "Pane · Logs", 1.)?;
    assert_eq!(zooms(&mut w), ["p2"]);
    let mut zoomed = board();
    zoomed.zoomed = true;
    zoomed.panes[0].item.label = "Zoomed".into();
    w.update(zoomed, "Zoomed")?;
    pinch(&mut w.app, "Pane · Zoomed", 1.)?;
    assert!(zooms(&mut w).is_empty());
    pinch(&mut w.app, "Pane · Zoomed", -1.)?;
    assert_eq!(zooms(&mut w), ["p1"]);
    w.app.press("Settings")?;
    w.app.wheel("Settings content", point(px(0.), px(1700.)))?;
    w.app.press("Use trackpad gestures")?;
    w.app.press("Done")?;
    pinch(&mut w.app, "Pane · Zoomed", -1.)?;
    assert!(zooms(&mut w).is_empty());
    Ok(())
}

#[test]
fn horizontal_gesture_moves_the_sidebar_but_vertical_scrolling_leaves_it_alone()
-> Result<(), String> {
    let mut w = Workspace::left(board())?;
    w.app.wait_for_within("live p1", WAIT)?;
    w.app.wheel("Active terminal", point(px(20.), px(175.)))?;
    assert!(!w.app.shows("Change session"));
    for _ in 0..3 {
        w.app.wheel("Active terminal", point(px(38.), px(0.)))?;
    }
    w.app.wait_for_within("Change session", WAIT)?;
    assert!(w.app.shows("live p1"));
    assert_eq!(w.streams.len(), 2);
    Ok(())
}

fn left_release(app: &mut Headless) -> Result<(), String> {
    use nsh_core::{EventKind, EventPayload, MouseButton, MouseEvent};
    // Headless drag ends with the gesture event. The native mouse
    // backend also delivers MouseUp through the view's ancestors.
    let id = app.screen().id("Active terminal")?;
    let pos = point(px(42.), px(10.));
    app.engine().control().dispatch_event(
        id,
        EventKind::MouseUp,
        EventPayload::Mouse(MouseEvent::released(
            pos,
            pos,
            Default::default(),
            MouseButton::Left,
        )),
    );
    Ok(())
}

#[test]
fn selection_copies_on_local_release_and_yields_to_application_mouse_mode() -> Result<(), String> {
    let mut w = Workspace::with(board())?;
    w.app.wait_for_within("live p1", WAIT)?;
    w.app.press("Settings")?;
    w.app.press("Terminal")?;
    w.app.press("Copy on select")?;
    w.app.press("Done")?;
    let half = w
        .app
        .screen()
        .layout("live p1")?
        .unwrap()
        .bounds
        .size
        .width
        .0
        / 2.;
    w.app.drag(
        "live p1",
        point(px(-half), px(0.)),
        nsh_testing::DragOptions::default().hold(Duration::ZERO),
    )?;
    assert!(w.app.screen().clipboard().is_none());
    left_release(&mut w.app)?;
    w.app.wait_until("selected text copied", WAIT, |s| {
        s.clipboard().is_some_and(|t| t.trim() == "live p1")
    })?;
    let previous = w.app.screen().clipboard().map(str::to_owned);
    w.streams[0]
        .try_send(Ok(Frame::Bytes("\x1b[?1002h\x1b[?1006h\rredrawn".into())))
        .unwrap();
    w.app.wait_for_within("Terminal mouse input", WAIT)?;
    left_release(&mut w.app)?;
    w.app.wait_for_within("redrawn", WAIT)?;
    assert_eq!(w.app.screen().clipboard(), previous.as_deref());
    Ok(())
}

#[test]
fn optional_modifier_and_disabling_sidebar_gestures_preserve_scroll() -> Result<(), String> {
    let mut w = Workspace::left(board())?;
    let change = |app: &mut Headless, control: &str| -> Result<(), String> {
        app.press("Settings")?;
        app.wheel("Settings content", point(px(0.), px(1800.)))?;
        app.press(control)?;
        app.press("Done")
    };
    change(
        &mut w.app,
        platform(
            "Show or hide sidebar · ⌥ Swipe",
            "Show or hide sidebar · Alt Swipe",
        ),
    )?;
    let swipe = point(px(110.), px(0.));
    w.app.wheel("Active terminal", swipe)?;
    pos(&w.app, "Resize sidebar");
    w.app.hold_keys("alt", true)?;
    w.app.wheel("Active terminal", swipe)?;
    w.app.hold_keys("alt", false)?;
    w.app.wait_for_within("Change session", WAIT)?;
    w.app.press_key(platform("cmd+/", "ctrl+shift+/"))?;
    change(&mut w.app, "Show or hide sidebar · Off")?;
    w.app.wheel("Active terminal", swipe)?;
    pos(&w.app, "Resize sidebar");
    Ok(())
}

#[test]
fn mouse_reports_reach_the_program_in_the_clicked_pane_until_local_selection_is_enabled()
-> Result<(), String> {
    let mut w = Workspace::with(board())?;
    w.app.wait_for_within("live p2", WAIT)?;
    w.streams[1]
        .try_send(Ok(Frame::Resize(mpx::rex::layout::TerminalSize {
            cols: 53,
            rows: 34,
            cell: None,
        })))
        .unwrap();
    w.streams[1]
        .try_send(Ok(Frame::Bytes("\x1b[?1000h\x1b[?1006h".into())))
        .unwrap();
    w.app.wait_for_within("Terminal mouse input", WAIT)?;
    w.app
        .press_at("Terminal mouse input", point(px(60.), px(420.)))?;
    let writes = w
        .drain()
        .into_iter()
        .filter_map(|c| match c {
            Command::Request {
                method: "com.superlogical.terminal.write",
                payload,
                ..
            } => Some(payload),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(writes.len(), 2);
    assert_eq!(writes[0]["block_id"], "p2");
    let press = writes[0]["args"]["data"].as_str().unwrap();
    assert!(
        press.starts_with("\x1b[<0;") && press.ends_with('M'),
        "{press:?}"
    );
    assert_eq!(writes[1]["args"]["data"], press.replace('M', "m"));
    w.invoke("use mouse for local selection")?;
    w.app.wait_for_gone("Terminal mouse input", WAIT)?;
    w.app.press("live p2")?;
    assert!(!w.drain().iter().any(|c| matches!(
        c,
        Command::Request {
            method: "com.superlogical.terminal.write",
            ..
        }
    )));
    Ok(())
}
