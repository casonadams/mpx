use super::{fixture::*, *};

fn request_split() -> Result<Workspace, String> {
    let mut initial = board();
    initial.panes.truncate(1);
    initial.panes[0].rect = [0., 0., 1., 1.];
    let mut w = Workspace::with(initial)?;
    w.app.wait_for_within("live p1", WAIT)?;
    w.app.press("Split right")?;
    assert_eq!(w.request("session.new_split")["anchor_id"], "p1");
    Ok(w)
}

fn typed_in(w: &mut Workspace, pane: &str) -> String {
    let mut typed = String::new();
    for command in w.drain() {
        if let Command::Request {
            method: "com.superlogical.terminal.write",
            payload,
            ..
        } = command
        {
            assert_eq!(payload["block_id"], pane);
            typed.push_str(payload["args"]["data"].as_str().unwrap());
        }
    }
    typed
}

fn assert_typing(w: &mut Workspace, pane: &str) -> Result<(), String> {
    w.app.press_keys(&["a", "b", "enter"])?;
    assert_eq!(typed_in(w, pane), "ab\r");
    Ok(())
}

// AppKit can put the first responder back on the window as it finishes
// opening. The window stays active, so there is no second activation event.
#[component]
fn OpeningWindow(props: ShellProps, _cx: Scope<NoEvent>) -> impl IntoElement {
    let content = element_ref();
    let opening = stored(true);
    let ready = signal(false);
    content.on_focus_in(move || {
        if opening.replace(false) {
            nsh_core::element::dismiss_keyboard();
        }
    });
    content.on_focus_out(move || ready.set(true));
    view()
        .flex_1()
        .element_ref(&content)
        .label(move || {
            if ready.get() {
                "Window ready"
            } else {
                "Opening"
            }
        })
        .child(workspace(props.store.get(), props.local.get()))
}

#[test]
fn a_new_window_accepts_typing_even_if_it_lost_input_focus_while_opening() -> Result<(), String> {
    let mut start = board();
    start.preview_focus("p2");
    let mut w = Workspace::mount(start, tempfile::tempdir().unwrap(), |dir, link| {
        let path = dir.join("hosts.json").display().to_string();
        engine(nsh_testing::windowed_root_with::<OpeningWindow>(
            move || {
                provide_context(link.clone());
                ShellProps {
                    store: path.clone().into(),
                    local: "memory".to_string().into(),
                }
            },
        ))
    })?;
    w.app.wait_for_within("Window ready", WAIT)?;
    assert_typing(&mut w, "p2")
}

#[test]
fn clicking_the_selected_header_keeps_the_terminal_ready_for_typing() -> Result<(), String> {
    let mut start = board();
    start.preview_focus("p2");
    let mut w = Workspace::with(start)?;
    w.app
        .set_environment("desktop", |e| e.idiom = nsh_core::platform::Idiom::Desktop)?;
    w.app.wait_for_within("live p2", WAIT)?;
    w.app.press("Logs")?;
    assert_typing(&mut w, "p2")
}

#[test]
fn clicking_a_sibling_terminal_transfers_typing_without_bouncing_back() -> Result<(), String> {
    let mut w = Workspace::with(board())?;
    w.app.wait_for_within("live p2", WAIT)?;
    for pane in ["p2", "p1"] {
        w.app.press(&format!("live {pane}"))?;
        assert_typing(&mut w, pane)?;
    }
    Ok(())
}

#[test]
fn typing_as_soon_as_a_split_appears_goes_to_the_new_pane() -> Result<(), String> {
    let mut w = request_split()?;
    let mut split = board();
    split.preview_focus("p2");
    w.update(split, "Logs")?;
    assert_typing(&mut w, "p2")
}

#[test]
fn enter_matched_in_the_first_split_frame_still_submits_after_focus_changes() -> Result<(), String>
{
    use nsh_core::{EventKind, EventPayload, MountItem, PayloadValue, ROOT_ID, keymap::Keystroke};
    use std::sync::{Arc, OnceLock};

    let mut w = request_split()?;
    // The platform can match Return as soon as it paints the split, then
    // deliver the command after the terminal's focus callback has run.
    let pending = Arc::new(OnceLock::new());
    let matched = pending.clone();
    let enter = Keystroke::parse_with("enter", cfg!(target_os = "macos")).unwrap();
    w.app.observe(move |_, batch| {
        for item in &batch.items {
            if let MountItem::Keymap(keys) = item {
                let window = keys
                    .bindings()
                    .iter()
                    .find_map(|k| k.window)
                    .unwrap_or(ROOT_ID);
                if let Some(id) = keys.find_in(window, enter, true, false).fired() {
                    let _ = matched.set(id);
                }
            }
        }
    });
    let mut split = board();
    split.preview_focus("p2");
    w.update(split, "Logs")?;
    let id = *pending.get().expect("Return in the first split frame");
    w.app.press_keys(&["a", "b"])?;
    w.app.engine().control().dispatch_event(
        ROOT_ID,
        EventKind::KeyCommand,
        EventPayload::Value(PayloadValue::Number(f64::from(id))),
    );
    w.app.settle();
    assert_eq!(typed_in(&mut w, "p2"), "ab\r");
    Ok(())
}

#[test]
fn split_follows_focused_pane_and_keeps_the_original_terminal() -> Result<(), String> {
    let mut w = Workspace::with(board())?;
    w.app.wait_for_within("live p1", WAIT)?;
    w.app.press("Split right")?;
    assert_eq!(w.request("session.new_split")["anchor_id"], "p1");
    let mut update = board();
    update.preview_focus("p2");
    update.panes[1].item.label = "Monitor".into();
    w.updates.try_send(Update::State(Box::new(update))).unwrap();
    w.app.wait_for_within("Monitor", WAIT)?;
    w.app.press("Split below")?;
    assert_eq!(w.request("session.new_split")["anchor_id"], "p2");
    assert!(w.app.shows("live p1"));
    assert_eq!(w.streams.len(), 2);
    assert!(!w.dir.path().join("hosts.json").exists());
    Ok(())
}

#[test]
fn best_fit_uses_the_active_rectangle_and_zoom_uses_shift() -> Result<(), String> {
    let mut w = Workspace::with(board())?;
    w.app.wait_for_within("live p2", WAIT)?;
    let enter = platform("cmd+enter", "ctrl+shift+enter");
    w.app.press_key(enter)?;
    let vertical = w.request("session.new_split");
    assert_eq!(vertical["direction"], "vertical");
    w.app
        .press_key(platform("cmd+shift+enter", "ctrl+alt+enter"))?;
    assert_eq!(w.request("session.zoom_block")["block_id"], "p1");
    let mut wide = board();
    wide.panes[0].rect = [0., 0., 1., 0.45];
    wide.panes[1].rect = [0., 0.45, 1., 0.55];
    wide.panes[1].item.label = "Below".into();
    w.updates.try_send(Update::State(Box::new(wide))).unwrap();
    w.app.wait_for_within("Below", WAIT)?;
    w.app.press_key(enter)?;
    assert_eq!(w.request("session.new_split")["direction"], "horizontal");
    w.app
        .press_key(platform("cmd+shift+left", "ctrl+alt+shift+left"))?;
    let left = w.request("session.new_split");
    assert_eq!(left["direction"], "horizontal");
    assert_eq!(left["side"], "before");
    w.app
        .press_key(platform("cmd+shift+up", "ctrl+alt+shift+up"))?;
    assert_eq!(w.request("session.new_split")["side"], "before");
    Ok(())
}

#[test]
fn layouts_move_the_tabs_without_reconnecting_or_losing_the_terminal() -> Result<(), String> {
    let mut w = Workspace::left(board())?;
    w.app.wait_for_within("live p1", WAIT)?;

    let (left, _) = pos(&w.app, "Editor");
    assert!(left < pos(&w.app, "Neovim").0);
    let cycle = platform("cmd+shift+s", "ctrl+shift+s");
    w.app.press_key(cycle)?;
    let (right, _) = pos(&w.app, "Editor");
    assert!(right > pos(&w.app, "Logs").0);
    w.app.press_key(cycle)?;
    w.app.wait_for_within("Change session", WAIT)?;
    assert!(pos(&w.app, "Editor").1 < pos(&w.app, "Neovim").1);
    w.app.press("Change session")?;
    w.app.wait_for_within("Filter or create a session", WAIT)?;
    w.app.press_key("escape")?;
    w.app.press_key(platform("cmd+/", "ctrl+shift+/"))?;
    assert_eq!(left, pos(&w.app, "Editor").0);
    w.app.press("Build")?;
    assert_eq!(w.request("session.focus_window")["window_id"], "w2");
    assert_eq!(w.streams.len(), 2);
    assert!(w.app.shows("live p1") && w.app.shows("live p2"));
    Ok(())
}

#[test]
fn actions_fit_in_narrow_panes_and_follow_the_original_target() -> Result<(), String> {
    let mut w = Workspace::with(board())?;
    w.app.press("Float pane")?;
    assert_eq!(w.request("session.float_block")["block_id"], "p1");
    w.app.press("Toggle zoom")?;
    assert_eq!(w.request("session.zoom_block")["block_id"], "p1");
    let mut next = board();
    next.panes[0].rect = [0., 0., 0.12, 1.];
    next.panes[1].rect = [0.12, 0., 0.88, 1.];
    w.updates.try_send(Update::State(Box::new(next))).unwrap();
    w.app.wait_for_gone("Split right", WAIT)?;
    assert!(!w.app.screen().layout("Pane actions")?.unwrap().clipped);
    w.app.press_key(platform("cmd+shift+d", "ctrl+shift+e"))?;
    assert_eq!(w.request("session.new_split")["anchor_id"], "p1");
    Ok(())
}

#[test]
fn settings_reflow_and_change_the_running_workspace() -> Result<(), String> {
    let mut w = Workspace::with(board())?;
    w.app.press("Settings")?;
    w.app.wait_for_within("Tab position", WAIT)?;
    w.app.press("Tab position · Right")?;
    w.app.press("Increase Sidebar text size")?;
    w.app.press("Density · Compact")?;
    w.app.press("Pane headers · Hidden")?;
    w.app.press("Number tabs")?;
    w.app.press("Shortcuts")?;
    w.app.wait_for_within("Split pane best fit", WAIT)?;
    w.app.press("Remote Hosts")?;
    w.app.wait_for_within("Add SSH host…", WAIT)?;
    w.app.set_viewport(size(px(515.), px(364.)))?;
    w.app.press("Terminal")?;
    w.app.wait_for_within("Change font…", WAIT)?;
    assert!(!w.app.screen().layout("Done")?.unwrap().clipped);
    w.app.press("Done")?;
    w.app.wait_for_gone("Done", WAIT)?;
    w.app.wait_for_gone("Split right", WAIT)?;
    w.app.set_viewport(size(px(1140.), px(720.)))?;
    w.app.wait_for_within("live p1", WAIT)?;
    w.app
        .press_key(platform("cmd+alt+shift+t", "ctrl+alt+shift+t"))?;
    w.app.wait_for_within("Split right", WAIT)?;
    let settings: Value =
        serde_json::from_slice(&std::fs::read(w.dir.path().join("appearance.json")).unwrap())
            .unwrap();
    assert_eq!(settings["interface"]["layout"], "right");
    assert_eq!(settings["interface"]["headers"], "hidden");
    assert_eq!(settings["interface"]["sidebar_size"], 14);
    w.drain();
    assert_eq!(w.streams.len(), 2);
    Ok(())
}

#[test]
fn terminal_spacing_changes_the_reported_grid_without_losing_history() -> Result<(), String> {
    let mut w = Workspace::with(board())?;
    w.app.wait_for_within("live p1", WAIT)?;
    w.app.press("Settings")?;
    w.app.press("Terminal")?;
    w.drain();
    w.app.press("Increase Line spacing")?;
    w.app.press("Blink · Fast")?;
    w.app.press("Override program cursor")?;
    w.app.press("Done")?;
    w.app.wait_for_within("live p1", WAIT)?;
    let resize = w.request("com.superlogical.terminal.resize");
    assert_eq!(resize["args"]["cell_height_px"], 20);
    assert_eq!(w.streams.len(), 2);
    w.streams[0]
        .try_send(Ok(Frame::Bytes("\r\npost edit".into())))
        .unwrap();
    w.app.wait_for_within("post edit", WAIT)?;
    assert!(w.app.shows("live p1"));
    Ok(())
}

fn tiled(ratio: f32, split: bool) -> Board {
    use mpx::rex::workspace::Divider;
    let mut b = board();
    let divider = |id: &str, a: &str, b: &str, r: [f32; 4], ratio| Divider {
        id: id.into(),
        before: a.into(),
        after: b.into(),
        horizontal: true,
        layer: None,
        focused_before: Some(a == "p1"),
        rect: r,
        ratio,
    };
    b.panes[0].rect = [0., 0., ratio, 1.];
    b.panes[1].rect = [ratio, 0., 1. - ratio, 1.];
    if split {
        let w = (1. - ratio) / 2.;
        b.panes[1].rect[2] = w;
        b.panes.push(Pane {
            item: item("p3", "From phone"),
            rect: [ratio + w, 0., w, 1.],
            ..Default::default()
        });
        b.dividers.push(divider(
            "inner",
            "p2",
            "p3",
            [ratio, 0., 1. - ratio, 1.],
            0.5,
        ));
    }
    b.dividers
        .push(divider("outer", "p1", "p2", [0., 0., 1., 1.], ratio));
    b
}

#[test]
fn phone_split_after_moving_the_sidebar_balances_columns_and_retains_the_pty() -> Result<(), String>
{
    let mut w = Workspace::with(tiled(0.5, false))?;
    w.app.wait_for_within("live p1", WAIT)?;
    w.app.press_key(platform("cmd+shift+s", "ctrl+shift+s"))?;
    w.update(tiled(0.5, true), "From phone")?;
    let response = w.request("session.resize_pane");
    assert_eq!(response["before_block_id"], "p1");
    assert_eq!(response["after_block_id"], "p2");
    assert!((response["ratio"].as_f64().unwrap() - 1. / 3.).abs() < 0.0001);
    let mut adjusted = tiled(1. / 3., true);
    adjusted.panes[2].item.label = "Adjusted".into();
    w.update(adjusted, "Adjusted")?;
    w.app.wait_for_within("live p3", WAIT)?;
    // NSH coalesces terminal resizes until shortly after layout.
    w.app.wait_until(
        "all three terminals show equally wide rows",
        Duration::from_millis(420),
        |screen| {
            let widths = ["live p1", "live p2", "live p3"].map(|name| {
                screen
                    .layout(name)
                    .ok()
                    .flatten()
                    .map_or(0., |layout| layout.bounds.size.width.0)
            });
            widths[0] > 200. && widths.iter().all(|&width| (width - widths[0]).abs() <= 1.)
        },
    )?;
    assert_eq!(w.streams.len(), 3);
    Ok(())
}

#[test]
fn manual_ratio_survives_phone_split_banner_and_layout_switch() -> Result<(), String> {
    let mut w = Workspace::with(tiled(0.6, false))?;
    w.app.press_key(platform("cmd+shift+s", "ctrl+shift+s"))?;
    w.updates
        .try_send(Update::Warning("Peer connected".into()))
        .unwrap();
    w.app.wait_for_within("Peer connected", WAIT)?;
    w.update(tiled(0.6, true), "From phone")?;
    assert!(!w.drain().iter().any(|c| matches!(
        c,
        Command::Request {
            method: "session.resize_pane",
            ..
        }
    )));
    w.app.press("Dismiss error")?;
    w.invoke("Balance panes")?;
    let response = w.request("session.resize_pane");
    assert!((response["ratio"].as_f64().unwrap() - 1. / 3.).abs() < 0.0001);
    Ok(())
}

#[test]
fn drag_both_sidebar_edges_and_restore_the_saved_width_without_reconnecting() -> Result<(), String>
{
    let mut w = Workspace::left(board())?;
    w.app.wait_for_within("live p1", WAIT)?;
    let grip = "Resize sidebar";
    let drag = |app: &mut Headless, dx| {
        app.drag(
            grip,
            point(px(dx), px(0.)),
            nsh_testing::DragOptions::default().hold(Duration::ZERO),
        )
    };
    let left = pos(&w.app, grip).0;
    drag(&mut w.app, 22.)?;
    assert_eq!(pos(&w.app, grip).0, left + 22.);
    w.app.press_key(platform("cmd+shift+s", "ctrl+shift+s"))?;
    let right = pos(&w.app, grip).0;
    assert!(right > pos(&w.app, "Logs").0);
    drag(&mut w.app, -18.)?;
    assert_eq!(pos(&w.app, grip).0, right - 18.);
    w.drain();
    assert_eq!(w.streams.len(), 2);
    assert!(w.app.shows("live p1") && w.app.shows("live p2"));
    let dir = w.dir;
    drop(w.app);
    let mut w = Workspace::at(board(), dir)?;
    assert_eq!(pos(&w.app, grip).0, right - 18.);
    w.app.press("Settings")?;
    w.app.press("Reset sidebar width")?;
    w.app.press("Done")?;
    assert_eq!(pos(&w.app, grip).0, right + 22.);
    w.app.set_viewport(size(px(532.), px(460.)))?;
    let compact = pos(&w.app, grip).0;
    drag(&mut w.app, -32.)?;
    assert_eq!(pos(&w.app, grip).0, compact - 16.);
    drag(&mut w.app, 32.)?;
    assert_eq!(pos(&w.app, grip).0, compact + 10.);
    pos(&w.app, "Add SSH host");
    Ok(())
}

#[test]
fn equal_tab_width_uses_available_space_and_follows_window_resizes() -> Result<(), String> {
    let mut w = Workspace::with(board())?;
    w.app.set_viewport(size(px(1320.), px(720.)))?;
    w.app.wait_for_within("Build", WAIT)?;
    let spacing = |app: &Headless| {
        let x = |name| {
            app.screen()
                .layout(name)
                .unwrap()
                .unwrap()
                .bounds
                .origin
                .x
                .0
        };
        x("Build") - x("Editor")
    };
    let initial = spacing(&w.app);
    w.app.press("Settings")?;
    w.app.wheel("Settings content", point(px(0.), px(1900.)))?;
    w.app.press("Fill tab bar equally")?;
    w.app.press("Use icon colors · Active tab")?;
    w.app.press("Shell icon · Accent")?;
    w.app.press("Themes")?;
    w.app.press("Tint interface with theme")?;
    w.app.press("Done")?;
    w.app.wait_for_within("Editor", WAIT)?;
    let wide = spacing(&w.app);
    assert!(wide > initial + 60., "{wide} vs {initial}");
    w.app.set_viewport(size(px(1040.), px(720.)))?;
    let narrow = spacing(&w.app);
    assert!((wide - narrow - 140.).abs() < 3., "{wide} vs {narrow}");
    w.app.press("Build")?;
    assert_eq!(w.request("session.focus_window")["window_id"], "w2");
    assert_eq!(w.streams.len(), 2);
    let saved: Value =
        serde_json::from_slice(&std::fs::read(w.dir.path().join("appearance.json")).unwrap())
            .unwrap();
    assert_eq!(saved["interface"]["tint"], false);
    assert_eq!(saved["interface"]["shell_icon"], "accent");
    assert_eq!(saved["interface"]["icon_color"], "active_tabs");
    Ok(())
}

#[test]
fn sidebar_and_top_tab_icons_each_respect_the_selected_pane_count() -> Result<(), String> {
    let mut w = Workspace::left(working())?;
    w.app.wait_for_within("Tab icon · Neovim", WAIT)?;
    w.app.wait_for_gone("Tab icon · Logs", WAIT)?;
    w.app.press("Settings")?;
    w.app.type_text("Search settings", "tabs icons")?;
    w.app.press("Increase Sidebar tab icons")?;
    w.app.press("Decrease Top tab icons")?;
    w.app.press("Done")?;
    w.app.wait_for_within("Tab icon · Logs", WAIT)?;
    w.app.wait_for_within("Tab icon · Runner", WAIT)?;
    w.app.press_key(platform("cmd+/", "ctrl+shift+/"))?;
    w.app.wait_for_gone("Tab icon · Neovim", WAIT)?;
    w.app.wait_for_gone("Tab icon · Runner", WAIT)?;
    assert!(w.app.shows("Editor"));
    w.app.press_key(platform("cmd+/", "ctrl+shift+/"))?;
    w.app.wait_for_within("Tab icon · Logs", WAIT)?;
    Ok(())
}

#[cfg(target_os = "macos")]
#[test]
fn glass_changes_the_mac_backdrop_while_text_and_cell_bounds_stay_intact() -> Result<(), String> {
    use nsh_core::desktop::{Backdrop, DesktopCommand};
    let mut w = Workspace::with(board())?;
    w.app.wait_for_within("live p1", WAIT)?;
    let cell = |app: &Headless| app.screen().layout("live p1").unwrap().unwrap().bounds;
    let shade = |app: &Headless| {
        app.screen()
            .view_style("id:workspace-surface")
            .unwrap()
            .unwrap()
            .background_color
            .unwrap()
            & 0xff
    };
    let material = |app: &Headless| {
        app.screen().commands().iter().rev().find_map(|(_, cmd)| {
            if let nsh_core::Command::Desktop(d) = cmd
                && let DesktopCommand::SetAttributes(a) = &**d
            {
                a.backdrop
            } else {
                None
            }
        })
    };
    let initial = cell(&w.app);
    w.app.press("Settings")?;
    w.app.clear_commands();
    w.app.press("Interface style · Glass")?;
    w.app.wait_for_within("Window transparency", WAIT)?;
    let alpha = shade(&w.app);
    assert!(alpha < 255 && alpha > 0);
    assert_eq!(material(&w.app), Some(Backdrop::Sidebar));
    w.app.press("Increase Window transparency")?;
    assert!(shade(&w.app) < alpha);
    w.app.press("Done")?;
    assert_eq!(cell(&w.app), initial);
    assert_eq!(
        w.app
            .screen()
            .view_style("Active terminal")?
            .unwrap()
            .effective_opacity,
        1.
    );
    w.app.press("Settings")?;
    w.app.press("Interface style · Classic")?;
    assert_eq!(material(&w.app), Some(Backdrop::None));
    assert_eq!(shade(&w.app), 255);
    w.app.press("Done")?;
    assert_eq!(cell(&w.app), initial);
    w.drain();
    assert_eq!(w.streams.len(), 2);
    Ok(())
}

#[test]
fn system_reduce_motion_pauses_workspace_motion_without_losing_the_chosen_style()
-> Result<(), String> {
    let mut w = Workspace::with(tiled(0.5, false))?;
    w.app.wait_for_within("live p1", WAIT)?;
    w.app.press("Settings")?;
    w.app.press("Animation style · Natural")?;
    w.app.press("Animate active pane highlight")?;
    w.app
        .set_environment("reduce motion", |env| env.reduce_motion = true)?;
    let message = "Reduce Motion is on. Animations are paused.";
    w.app.wait_for_within(message, WAIT)?;
    w.app.press("Done")?;
    w.app.press_key(platform("cmd+/", "ctrl+shift+/"))?;
    w.update(tiled(0.5, true), "From phone")?;
    assert_eq!(w.request("session.resize_pane")["before_block_id"], "p1");
    w.app.wait_for_within("live p3", WAIT)?;
    w.app.press_key(platform("cmd+,", "ctrl+shift+,"))?;
    w.app
        .set_environment("allow motion", |env| env.reduce_motion = false)?;
    w.app.wait_for_gone(message, WAIT)?;
    let settings: Value =
        serde_json::from_slice(&std::fs::read(w.dir.path().join("appearance.json")).unwrap())
            .unwrap();
    assert_eq!(settings["interface"]["motion"], "natural");
    w.app.press("Animation style · Off")?;
    w.app.press("Done")?;
    w.app.press_key(platform("cmd+/", "ctrl+shift+/"))?;
    assert!(w.app.shows("live p1") && w.app.shows("live p3"));
    Ok(())
}

#[test]
fn pane_shortcuts_follow_the_live_divider_and_fit_only_the_selected_terminal() -> Result<(), String>
{
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("shortcuts.json"),
        serde_json::json!({
            "Grow pane right":"ctrl+alt+f1",
            "Grow pane left":"ctrl+alt+f2",
            "Balance panes":"ctrl+alt+f3",
            "Fit terminal to this device":"ctrl+alt+f4",
            "Swap with next pane":"ctrl+alt+f5",
            "New floating terminal":"ctrl+alt+f6",
            "Toggle automatic pane balancing":"ctrl+alt+f7",
        })
        .to_string(),
    )
    .unwrap();
    let mut w = Workspace::at(tiled(0.6, false), dir)?;
    w.app.press_key("ctrl+alt+f2")?;
    assert!(!w.drain().iter().any(|c| matches!(
        c,
        Command::Request {
            method: "session.resize_pane",
            ..
        }
    )));
    w.app.press_key("ctrl+alt+f1")?;
    let right = w.request("session.resize_pane");
    assert_eq!(right["before_block_id"], "p1");
    assert!((right["ratio"].as_f64().unwrap() - 0.65).abs() < 0.0001);
    w.app.press_key("ctrl+alt+f7")?;
    w.update(tiled(0.6, true), "From phone")?;
    assert!(!w.drain().iter().any(|c| matches!(
        c,
        Command::Request {
            method: "session.resize_pane",
            ..
        }
    )));
    w.app.press_key("ctrl+alt+f3")?;
    let r = w.request("session.resize_pane");
    assert!((r["ratio"].as_f64().unwrap() - 1. / 3.).abs() < 0.0001);
    w.app.press_key("ctrl+alt+f4")?;
    assert_eq!(
        w.request("session.own_block")["block_ids"],
        serde_json::json!(["p1"])
    );
    w.app.press_key("ctrl+alt+f5")?;
    let swap = w.request("session.swap_blocks");
    assert_eq!(swap["block_id"], "p1");
    assert_eq!(swap["other_block_id"], "p2");
    w.app.press_key("ctrl+alt+f6")?;
    assert_eq!(w.request("session.new_layer")["focus"], true);
    Ok(())
}
