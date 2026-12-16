use crate::{
    controls::*,
    dialogs::field,
    state::{Panel, Ui},
};
use mpx::rex::workspace::Dialog as WorkspaceDialog;
use mpx::rex::workspace::{Board, Edit, Identity, Listing, palette as shared};
use nsh_core::prelude::*;

#[derive(Clone, PartialEq)]
enum Action {
    Dialog(Panel),
    Workspace(shared::Operation),
    CopyLine(usize),
    ReviewLink,
    Join(Box<Identity>),
    Host,
    Sidebar,
    Mouse,
    Balance,
    ToggleBalance,
    TextSize(i16),
}

#[derive(Clone, PartialEq)]
struct Choice {
    name: String,
    action: Action,
    group: &'static str,
    target: String,
}

fn choices(ui: Ui, board: Option<&Board>) -> Vec<Choice> {
    use Action::*;
    use Panel::*;
    let mut rows = Vec::new();
    let query = ui.draft.get();
    let links = ui.panel.get() == Panel::Links;
    if links || ui.panel.get() == Panel::Find {
        return ui.history.with(|text| {
            mpx::tui::copy::matching_lines(text, &query)
                .into_iter()
                .map(|line| Choice {
                    name: line.preview,
                    group: if links { "Review" } else { "Copy line" },
                    target: line.text.into(),
                    action: if links {
                        ReviewLink
                    } else {
                        CopyLine(line.from_bottom)
                    },
                })
                .collect()
        });
    }
    let query = query.trim().to_lowercase();
    rows.extend(
        board
            .expect("palette board")
            .palette(&query)
            .into_iter()
            .map(|entry| Choice {
                group: entry.group,
                name: entry.name,
                target: entry.target,
                action: match entry.action {
                    shared::Action::Run(op) => Workspace(op),
                    shared::Action::Dialog(which) => Dialog(Ask(which)),
                    shared::Action::Find => Dialog(Find),
                    shared::Action::Links => Dialog(Links),
                },
            }),
    );
    let mut add = |group, name: &str, action, target: &str| {
        if format!("{group} {name}").to_lowercase().contains(&query) {
            rows.push(Choice {
                group,
                name: name.into(),
                action,
                target: target.into(),
            })
        }
    };
    add("Action", "Toggle sidebar", Sidebar, "");
    let mouse = if ui.local_mouse.get() {
        "Send mouse input to programs"
    } else {
        "Use mouse for local selection"
    };
    add("Action", mouse, Mouse, "");
    if board.is_some_and(|b| !b.dividers.is_empty()) {
        add("Action", "Balance panes", Balance, "");
    }
    let balance = if ui.settings.with(|s| s.auto_balance) {
        "Pause automatic pane balancing"
    } else {
        "Resume automatic pane balancing"
    };
    add("Action", balance, ToggleBalance, "");
    add("Action", "Change terminal font", Dialog(Font), "");
    add(
        "Appearance",
        "Themes & panes",
        Dialog(Panel::Appearance),
        "",
    );
    add("Action", "Larger text", TextSize(1), "");
    add("Action", "Smaller text", TextSize(-1), "");
    add("Action", "Connect phone over SSH", Dialog(Phone), "");
    add("Action", "Add SSH host", Dialog(AddHost), "");
    add("Action", "Find sessions on all hosts", Dialog(Sessions), "");
    add("Host", "Local", Host, "Local");
    ui.profiles.with(|p| {
        for host in p.available() {
            add("Host", &host.label, Host, &host.label)
        }
    });
    rows
}

fn apply(ui: Ui, choice: Choice) {
    use Action::*;
    ui.dismiss();
    match choice.action {
        ReviewLink => ui.review(&choice.target),
        CopyLine(_) => {
            ui.root.run(move || {
                let write = set_clipboard(choice.target);
                spawn(async move {
                    if matches!(write.await, ClipboardWrite::Failed) {
                        ui.error.set("Clipboard unavailable".into());
                    }
                });
            });
        }
        Dialog(panel) => ui.open(panel),
        Host => ui.connect(choice.target, false),
        Workspace(op) => {
            ui.try_send(|s| s.send(ui.board.with_untracked(|b| op.command(b, &choice.target))?))
        }
        Join(pin) => ui.join(choice.target, *pin),
        Sidebar => ui.toggle_sidebar(),
        Mouse => ui.local_mouse.update(|local| *local = !*local),
        Balance => ui.balance(),
        ToggleBalance => crate::theme::change(ui, |s| s.auto_balance = !s.auto_balance),
        TextSize(n) => crate::font::resize(ui, n),
    }
}

fn sessions(listings: &[Listing], query: &str) -> Vec<Choice> {
    let query = query.to_lowercase();
    let mut rows = Vec::new();
    for Listing { host, result } in listings {
        let Ok(board) = result else { continue };
        let mut append = |name: String, session: String| {
            let lower = name.to_lowercase();
            if query.split_whitespace().all(|word| lower.contains(word)) {
                rows.push(Choice {
                    group: if session.is_empty() {
                        "Host"
                    } else {
                        "Session"
                    },
                    name,
                    target: host.clone(),
                    action: Action::Join(Box::new(Identity {
                        session,
                        ..board.identity.clone()
                    })),
                });
            }
            rows.len() == 100
        };
        if board.sessions.is_empty() {
            append(format!("{host}  /  No sessions"), String::new());
        }
        for item in &board.sessions {
            if append(format!("{host}  /  {}", item.label), item.id.clone()) {
                break;
            }
        }
        if rows.len() >= 100 {
            break;
        }
    }
    rows
}

pub fn palette(ui: Ui) -> impl IntoElement {
    let panel = ui.panel.get_untracked();
    let found = signal(Vec::<Listing>::new());
    let checking = signal(false);
    if panel == Panel::Sessions
        && let Some(mut hosts) = ui.discover()
    {
        checking.set(true);
        // Owned by this dialog. Its task and in-flight SSH probes are
        // cancelled when the panel closes. Late hosts only append rows.
        spawn(async move {
            while let Some(host) = hosts.recv().await {
                found.update(|rows| rows.push(host));
            }
            checking.set(false);
        });
    }
    // Freeze rows while the user types, even when another client is
    // adding windows. Never send a command to a new target on Enter.
    let basis = stored((panel == Panel::Palette).then(|| ui.board.get_untracked()));
    let choose = move |choice| {
        if basis.with(|b| {
            b.as_ref().is_some_and(|b| {
                !ui.board
                    .with_untracked(|v| v.same_key_target(b) && v.active == b.active)
            })
        }) {
            ui.dismiss();
            ui.error
                .set("The selected pane changed. Open the palette again.".into());
        } else {
            apply(ui, choice)
        }
    };
    let choices = computed(move || {
        if panel == Panel::Sessions {
            found.with(|hosts| sessions(hosts, &ui.draft.get()))
        } else {
            basis.with(|b| choices(ui, b.as_ref()))
        }
    });
    let selected = signal(0usize);
    let list = element_ref();
    let pick = move || {
        if let Some(choice) = choices.with_untracked(|v| v.get(selected.get_untracked()).cloned()) {
            choose(choice)
        }
    };
    effect(move || {
        ui.draft.get();
        selected.set(0);
        list.scroll_to_offset(px(0.), false);
    });
    for (key, delta) in [("up", -1isize), ("down", 1), ("ctrl+k", -1), ("ctrl+j", 1)] {
        on_key_with(
            key,
            KeyOptions {
                when: nsh_core::keymap::When::Always,
                repeat: true,
                ..Default::default()
            },
            move |_| {
                let n = choices.with_untracked(Vec::len);
                let next = selected
                    .get_untracked()
                    .saturating_add_signed(delta)
                    .min(n.saturating_sub(1));
                selected.set(next);
                list.scroll_to_offset(px(next.saturating_sub(4) as f32 * 36.), false);
            },
        );
    }
    view()
        .p(px(12.))
        .gap(px(10.))
        .child(field(
            match panel {
                Panel::Find => "Find in scrollback",
                Panel::Links => "Find a link in this pane",
                Panel::Sessions => "Find a session by host or name",
                _ => "Find sessions, windows, hosts and commands",
            },
            ui.draft,
            true,
            pick,
        ))
        .child(
            scroll()
                .element_ref(&list)
                .max_h(px(320.))
                .child(view().child(each(
                    move || choices.get(),
                    |item: &Choice| match item.action {
                        Action::CopyLine(index) => (item.group, index.to_string(), String::new()),
                        Action::Join(ref pin) => (item.group, item.target.clone(),pin.session.clone()),
                        _ => (item.group, item.target.clone(), item.name.clone()),
                    },
                    move |item, i| {
                        let active = move || i.get() == selected.get();
                        view()
                            .h(px(36.))
                            .flex_row()
                            .items_center()
                            .gap(px(12.))
                            .rounded(px(6.))
                            .px(px(10.))
                            .bg(move || ink(if active() { ACTIVE } else { RAISED }))
                            .hover(|s| s.bg(paint(HOVER)))
                            .cursor_pointer()
                            .on_press(move || choose(item.get_untracked()))
                            .child(
                                text(move || item.get().name)
                                    .text_color(paint(TEXT))
                                    .text_size(px(14.))
                                    .flex_1()
                                    .number_of_lines(1),
                            )
                            .child(
                                text(move || item.get().group)
                                    .text_color(paint(MUTED))
                                    .text_size(px(12.)),
                            )
                    },
                ))),
        )
        .child(when(
            move || !checking.get() && choices.with(Vec::is_empty),
            move || text(if panel == Panel::Links && ui.history.with(|t| t.is_empty()) { "No links in this pane" } else { "No matches" }).text_color(paint(MUTED)).p(px(12.)),
        ))
        .child(when(move || checking.get(),move || text("Checking hosts…").text_color(paint(MUTED)).text_size(px(12.)).px(px(10.))))
        .child(when(
            move || found.with(|v| v.iter().any(|item| item.result.is_err())),
            move || text(move || found.with(|v| v.iter().filter_map(|item| {
                let error = item.result.as_ref().err()?;
                Some(format!("{} · {error}", item.host))
            }).collect::<Vec<_>>().join("   "))).number_of_lines(2)
                .text_color(paint(WARNING)).text_size(px(12.)).px(px(10.)),
        ))
        .child(
            text(match panel {
                Panel::Sessions => "First 100 matches       ↑ ↓   Select       Return   Connect       Esc   Cancel",
                Panel::Find => "Latest 100 matches       ↑ ↓   Select       Return   Copy line       Esc   Cancel",
                Panel::Links => "↑ ↓   Select       Return   Review destination       Esc   Cancel",
                _ => "↑ ↓   Select       Return   Open       Esc   Cancel",
            })
            .px(px(10.))
            .text_color(paint(MUTED))
            .text_size(px(12.)),
        )
}

pub fn keys(ui: Ui) {
    // Leave Ctrl+C, Ctrl+D and other terminal chords to the program.
    let command = if cfg!(target_os = "macos") {
        "cmd"
    } else {
        "ctrl+shift"
    };
    let binds = [
        (",", Panel::Appearance),
        ("p", Panel::Palette),
        ("f", Panel::Find),
        ("n", Panel::Ask(WorkspaceDialog::NewSession)),
        ("w", Panel::Ask(WorkspaceDialog::ClosePane)),
    ];
    for (key, panel) in binds {
        on_key(&format!("{command}+{key}"), move |_| {
            if ui.panel.get_untracked() == Panel::None {
                ui.open(panel)
            }
        });
    }
    let run = move |key: &str, f: fn(Ui)| {
        on_key(key, move |_| {
            if ui.panel.get_untracked() == Panel::None {
                f(ui)
            }
        })
    };
    if cfg!(target_os = "macos") {
        run("cmd+k", |ui| ui.open(Panel::Palette));
        run("cmd+shift+plus", |ui| crate::font::resize(ui, 1));
    }
    run(&format!("{command}+plus"), |ui| crate::font::resize(ui, 1));
    run(&format!("{command}+minus"), |ui| {
        crate::font::resize(ui, -1)
    });
    run(&format!("{command}+0"), crate::font::reset_size);
    run(&format!("{command}+t"), |ui| {
        if !ui.session().is_empty() {
            ui.submit(Edit::NewWindow("Shell"))
        }
    });
    run(&format!("{command}+d"), |ui| ui.split(false));
    run(
        if cfg!(target_os = "macos") {
            "cmd+shift+d"
        } else {
            "ctrl+shift+e"
        },
        |ui| ui.split(true),
    );
    run(&format!("{command}+b"), Ui::toggle_sidebar);
    run(
        if cfg!(target_os = "macos") {
            "cmd+shift+t"
        } else {
            "ctrl+shift+u"
        },
        Ui::undo,
    );
    // Terminal and text views normally take Return themselves. Only the
    // modified Return belongs to the workspace.
    on_key_with(
        &format!("{command}+enter"),
        KeyOptions {
            when: nsh_core::keymap::When::Always,
            over_focused: nsh_core::keymap::OverFocused::Always,
            ..Default::default()
        },
        move |_| {
            if ui.panel.get_untracked() == Panel::None {
                ui.zoom()
            }
        },
    );
    for i in 1..=9 {
        on_key(&format!("{command}+{i}"), move |_| {
            if ui.panel.get_untracked() != Panel::None {
                return;
            }
            if let Some(t) = ui.board.with_untracked(|b| b.windows.get(i - 1).cloned()) {
                ui.submit(Edit::FocusWindow(&t.id))
            }
        });
    }
}

/// The owner of the dialog-free view also owns these registrations. NSH
/// removes them on a host switch, reload, chord change or dialog opening.
pub fn configured(ui: Ui) {
    use mpx::rex::workspace::{KeyState, Stroke};
    use nsh_core::keymap::{Keystroke, OverFocused, When};
    use std::time::Instant;
    if !ui.connected() {
        return;
    }
    let entered = ui.shortcut.get();
    let keys = ui.board.with(|board| board.shortcuts.keys(&entered));
    // Do not consume navigation chords in an unsplit terminal, a prompt
    // or a configured key sequence. An explicit server binding wins.
    if entered.deadline().is_none() && ui.board.with(|b| b.swap_pane(true).is_some()) {
        let prefix = if apple_keys() { "cmd+alt" } else { "ctrl+alt" };
        for direction in ["left", "down", "up", "right"] {
            let key = format!("{prefix}+{direction}");
            let parsed = Keystroke::parse_with(&key, apple_keys()).unwrap();
            if parsed.reserved(os()).is_some()
                || keys
                    .iter()
                    .any(|k| Keystroke::parse_with(k, apple_keys()).ok() == Some(parsed))
            {
                continue;
            }
            on_key_with(
                &key,
                KeyOptions {
                    when: When::Always,
                    over_focused: OverFocused::Always,
                    ..Default::default()
                },
                move |_| ui.submit(Edit::Direction(direction)),
            );
        }
    }
    if let Some(at) = entered.deadline() {
        spawn(async move {
            timer(at.saturating_duration_since(Instant::now())).await;
            if ui.shortcut.with_untracked(|s| s.deadline()) == Some(at) {
                ui.shortcut.set(KeyState::default())
            }
        });
    }
    for key in keys {
        // on_key_with panics for malformed or system-reserved keys.
        let Ok(parsed) = Keystroke::parse_with(&key, apple_keys()) else {
            continue;
        };
        if parsed.reserved(os()).is_some() {
            continue;
        }
        on_key_with(
            &key,
            KeyOptions {
                when: When::Always,
                over_focused: OverFocused::Always,
                ..Default::default()
            },
            move |name| {
                if ui.panel.get_untracked() != Panel::None {
                    return;
                }
                let mut next = ui.shortcut.get_untracked();
                let result = ui
                    .board
                    .with_untracked(|b| next.press(b, name, false, Instant::now()));
                ui.shortcut.set(next);
                match result {
                    Ok(Stroke::Send(cmd)) => ui.try_send(|s| s.send(cmd)),
                    Err(e) => ui.error.set(e.to_string()),
                    _ => (),
                }
            },
        );
    }
}
