use crate::{
    controls::*,
    dialogs::field,
    state::{Panel, Ui},
    theme::picker as themes,
};
use mpx::rex::workspace::Dialog as WorkspaceDialog;
use mpx::rex::workspace::{Board, Identity, LayoutAction, Listing, palette as shared};
use nsh_core::prelude::*;
mod switcher;

#[derive(Clone, PartialEq)]
enum Action {
    Dialog(Panel),
    Theme(themes::Entry),
    Preference(crate::theme::Page),
    Transfer,
    Workspace(shared::Operation),
    Place,
    ReviewLink(bool),
    Join(Box<Identity>),
    JumpTo(crate::navigation::Jump),
    Host,
    CreateOn,
    Quick,
    Sidebar,
    TextSize(i16),
    Key(crate::commands::Action),
    Create,
}

#[derive(Clone, PartialEq)]
struct Choice {
    name: String,
    action: Action,
    group: &'static str,
    target: String,
}

fn theme_choices(entries: &[themes::Entry], query: &str, picker: bool) -> Vec<Choice> {
    let mut rows = Vec::new();
    // A named theme in command search is a local operation, even if the
    // server advertises an action with a similar title.
    if !picker
        && query.chars().count() >= 3
        && ["change theme", "theme picker", "themes"]
            .iter()
            .any(|alias| alias.contains(query))
    {
        rows.push(Choice {
            name: "Change theme".into(),
            action: Action::Key(crate::commands::Action::Open(Panel::ThemePicker)),
            group: "Action",
            target: String::new(),
        });
    }
    let words = query
        .split(|c: char| c.is_whitespace() || matches!(c, '-' | '_'))
        .filter(|w| {
            !w.is_empty() && (picker || !matches!(*w, "theme" | "themes" | "apply" | "change"))
        })
        .collect::<Vec<_>>();
    if !picker && (words.is_empty() || query.chars().count() < 3) {
        return rows;
    }
    for (i, entry) in entries.iter().enumerate() {
        let name = entry.name.to_lowercase();
        if words.iter().all(|w| name.contains(w)) {
            rows.push(Choice {
                name: entry.name.clone(),
                action: Action::Theme(entry.clone()),
                group: entry.source(),
                target: i.to_string(),
            });
        }
    }
    rows
}

fn choices(ui: Ui, board: Option<&Board>, entries: &[themes::Entry]) -> Vec<Choice> {
    use Action::*;
    use Panel::*;
    let query = ui.draft.get();
    if let Organize(action) = ui.panel.get() {
        let query = query.trim().to_lowercase();
        return ui.layout_selection.with(|selection| {
            selection
                .iter()
                .flat_map(|s| s.targets())
                .enumerate()
                .filter_map(|(n, target)| {
                    let name = format!("{}  {}", n + 1, target.label);
                    name.to_lowercase().contains(&query).then(|| Choice {
                        name,
                        action: Place,
                        group: if action == LayoutAction::MoveTab {
                            "Session"
                        } else {
                            "Tab"
                        },
                        target: target.id.clone(),
                    })
                })
                .take(100)
                .collect()
        });
    }
    let preview = ui.panel.get() == Panel::QuickLook;
    if preview || ui.panel.get() == Panel::Links {
        return ui.history.with(|text| {
            mpx::tui::copy::matching_lines(text, &query)
                .into_iter()
                .map(|line| Choice {
                    name: line.preview,
                    group: if preview { "Quick Look" } else { "Review" },
                    target: line.text.into(),
                    action: ReviewLink(preview),
                })
                .collect()
        });
    }
    if matches!(ui.panel.get(), Jump | Switch | OnHost) {
        return destinations(ui, board.expect("picker board"), &query);
    }
    let query = query.trim().to_lowercase();
    let picker = ui.panel.get() == ThemePicker;
    let mut rows = theme_choices(entries, &query, picker);
    if picker {
        return rows;
    }
    rows.extend(
        board
            .expect("palette board")
            .commands(&query.replace("tab", "window"))
            .into_iter()
            .filter(|entry| {
                !matches!(
                    entry.action,
                    shared::Action::Run(shared::Operation::Move(_))
                )
            })
            .map(|entry| Choice {
                group: entry.group,
                name: match entry.action {
                    shared::Action::Run(shared::Operation::Minimize) => {
                        "Minimize floating pane".into()
                    }
                    _ if entry.group == "Action" => entry.name.replace("window", "tab"),
                    _ => entry.name,
                },
                target: entry.target,
                action: match entry.action {
                    shared::Action::Dialog(WorkspaceDialog::NewWindow) => {
                        Key(crate::commands::Action::NewTab)
                    }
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
    if ui.app.is_some() {
        add("Action", "Toggle Quick Terminal", Quick, "");
    }
    add("Action", "Toggle sidebar", Sidebar, "");
    if board.is_some_and(|b| b.selected().is_some()) {
        add(
            "Action",
            "New named tab…",
            Key(crate::commands::Action::Open(Ask(
                WorkspaceDialog::NewWindow,
            ))),
            "",
        );
    }
    for binding in crate::commands::bindings() {
        use crate::commands::Action as KeyAction;
        if let KeyAction::Open(Organize(action)) = binding.action
            && board.is_some_and(|b| action.available(b))
            && (action != LayoutAction::MoveTabToWindow || ui.app.is_some())
        {
            add("Action", binding.name, Key(binding.action), "");
        }
        if binding.action == KeyAction::NewWindow && ui.app.is_some() {
            add("Action", binding.name, Key(binding.action), "");
        }
        if binding.action == KeyAction::BreakPane && board.is_some_and(Board::has_siblings) {
            add("Action", binding.name, Key(binding.action), "");
        }
        if let KeyAction::Transfer(forward) = binding.action
            && let Some(to) = board
                .filter(|b| !b.active.is_empty())
                .and_then(|b| crate::navigation::adjacent_session(b, forward))
        {
            add("Action", binding.name, Transfer, to);
        }
        if ui.side() != crate::theme::Layout::Top
            && let Some(b) = board
            && !b.identity.session.is_empty()
        {
            let show = match binding.action {
                KeyAction::Collapse(collapse) => {
                    ui.marks.with(|m| m.collapsed.contains(&b.identity.session)) != collapse
                }
                KeyAction::CollapseOthers => b.sessions.len() > 1,
                _ => false,
            };
            if show {
                add("Action", binding.name, Key(binding.action), "");
            }
        }
        if matches!(binding.action, KeyAction::Disconnect | KeyAction::Reconnect)
            && ui.connected() == (binding.action == KeyAction::Disconnect)
        {
            add("Action", binding.name, Key(binding.action), "");
        }
        if let KeyAction::MoveTab(forward) = binding.action
            && board.is_some_and(|b| b.shift_window(forward).is_some())
        {
            add("Action", binding.name, Key(binding.action), "");
        }
        if matches!(
            binding.action,
            KeyAction::FindNext
                | KeyAction::CopyVersion
                | KeyAction::CopySettingsPath
                | KeyAction::Reload
                | KeyAction::Scroll(_)
                | KeyAction::Dismiss
                | KeyAction::Activity
                | KeyAction::GroupActivity(_)
                | KeyAction::SwitchMode
                | KeyAction::ImportTheme
                | KeyAction::Open(Panel::Settings(
                    crate::theme::Page::Shortcuts
                        | crate::theme::Page::Server
                        | crate::theme::Page::Integrations
                ))
                | KeyAction::MovePane(_)
                | KeyAction::Navigate(_)
                | KeyAction::Refresh
                | KeyAction::CopyId
                | KeyAction::CycleSession(_)
                | KeyAction::Mark(_)
                | KeyAction::Layout
                | KeyAction::Reveal(_)
                | KeyAction::Filter
                | KeyAction::Minimize(true)
                | KeyAction::Edit(
                    mpx::rex::workspace::Edit::NextPane
                        | mpx::rex::workspace::Edit::PreviousPane
                        | mpx::rex::workspace::Edit::Direction(_)
                )
        ) {
            let name = if let KeyAction::Mark(mute) = binding.action
                && board.is_some_and(|b| ui.marked(&b.active, mute))
            {
                if mute { "Unmute tab" } else { "Mark tab read" }
            } else {
                binding.name
            };
            add("Action", name, Key(binding.action), "");
        }
    }
    add("Action", "Enter Copy Mode", Dialog(CopyMode), "");
    #[cfg(target_os = "macos")]
    add("Action", "Quick Look", Dialog(QuickLook), "");
    add("Action", "Diagnostics", Dialog(Diagnostics), "");
    add("Action", "Go to Directory", Dialog(Directory), "");
    add("Action", "Insert Path", Dialog(Insert), "");
    add("Action", "Insert File", Dialog(Upload), "");
    add("Action", "Go to Anything", Dialog(Jump), "");
    add("Action", "Change session", Dialog(Switch), "");
    add("Action", "New session on host", Dialog(OnHost), "");
    add(
        "Action",
        "Settings",
        Dialog(Settings(crate::theme::Page::Interface)),
        "",
    );
    if board.is_some_and(|b| b.focused().is_some()) {
        for (name, dir) in [
            ("Split pane best fit", "auto"),
            ("Split left", "left"),
            ("Split above", "up"),
        ] {
            add("Action", name, Key(crate::commands::Action::Split(dir)), "");
        }
    }
    let mouse = if ui.local_mouse.get() {
        "Send mouse input to programs"
    } else {
        "Use mouse for local selection"
    };
    add(
        "Action",
        mouse,
        Key(crate::commands::Action::ToggleMouse),
        "",
    );
    if board.is_some_and(|b| !b.dividers.is_empty()) {
        add(
            "Action",
            "Balance panes",
            Key(crate::commands::Action::Balance),
            "",
        );
    }
    let balance = if ui.settings.with(|s| s.auto_balance) {
        "Pause automatic pane balancing"
    } else {
        "Resume automatic pane balancing"
    };
    add(
        "Action",
        balance,
        Key(crate::commands::Action::ToggleBalance),
        "",
    );
    add("Action", "Change terminal font", Dialog(Font), "");
    if query.is_empty() {
        add(
            "Action",
            "Change theme",
            Key(crate::commands::Action::Open(ThemePicker)),
            "",
        );
    }
    add(
        "Appearance",
        "Manage themes…",
        Dialog(Panel::Settings(crate::theme::Page::Themes)),
        "",
    );
    add("Action", "Larger text", TextSize(1), "");
    add("Action", "Smaller text", TextSize(-1), "");
    add("Action", "Connect phone over SSH", Dialog(Phone), "");
    add("Action", "Add SSH host", Dialog(AddHost), "");
    add("Action", "Find sessions on all hosts", Dialog(Sessions), "");
    add("Action", "Reset text size", TextSize(0), "");
    if !query.is_empty() {
        for (page, title) in crate::theme::dialog::matches(ui, &query) {
            rows.push(Choice {
                name: title.into(),
                group: "Settings",
                target: title.into(),
                action: Preference(page),
            });
        }
    }
    rows
}

fn destinations(ui: Ui, board: &Board, query: &str) -> Vec<Choice> {
    use Action::*;
    let jump = ui.panel.get() == Panel::Jump;
    let on_host = ui.panel.get() == Panel::OnHost;
    let lower = query.to_lowercase();
    let host = ui.host.get();
    let mut rows = Vec::new();
    let mut add = |group: &'static str, name: &str, action: Action, target: &str, context: &str| {
        let haystack = format!("{group} {name} {context}").to_lowercase();
        if rows.len() < 100 && lower.split_whitespace().all(|part| haystack.contains(part)) {
            rows.push(Choice {
                group,
                name: name.to_owned(),
                action,
                target: target.to_owned(),
            });
        }
    };
    if ui.connected() && !on_host {
        for session in &board.sessions {
            add(
                "Session",
                &session.label,
                Workspace(shared::Operation::Session),
                &session.id,
                &host,
            );
        }
        if jump {
            for tab in &board.windows {
                add(
                    "Tab",
                    &tab.label,
                    Workspace(shared::Operation::Window),
                    &tab.id,
                    &host,
                );
            }
            for pane in &board.locations {
                let tab = board
                    .windows
                    .iter()
                    .find(|t| t.id == pane.window)
                    .map_or("", |t| t.label.as_str());
                let name = format!("{}  ·  {tab}", pane.item.label);
                add(
                    "Pane",
                    &name,
                    Workspace(shared::Operation::Pane),
                    &pane.item.id,
                    &host,
                );
            }
            if board.locations.is_empty() {
                for pane in &board.panes {
                    add(
                        "Pane",
                        &pane.item.label,
                        Workspace(shared::Operation::Pane),
                        &pane.item.id,
                        &host,
                    );
                }
            }
            for s in board
                .sessions
                .iter()
                .filter(|s| s.id != board.identity.session)
            {
                let (tabs, panes) = board.tabs(&s.id);
                let jump = |tab: &str, pane| {
                    JumpTo(crate::navigation::Jump {
                        session: s.id.clone(),
                        tab: tab.into(),
                        pane,
                    })
                };
                for t in tabs {
                    add(
                        "Tab",
                        &format!("{}  ·  {}", t.label, s.label),
                        jump(&t.id, None),
                        &t.id,
                        &host,
                    );
                }
                for p in panes {
                    let Some(t) = tabs.iter().find(|t| t.id == p.window) else {
                        continue;
                    };
                    add(
                        "Pane",
                        &format!("{}  ·  {}  ·  {}", p.item.label, t.label, s.label),
                        jump(&t.id, Some(p.item.id.clone())),
                        &p.item.id,
                        &host,
                    );
                }
            }
        }
    }
    let host_action = || if on_host { CreateOn } else { Host };
    let show_current = jump || on_host || !ui.connected();
    if show_current || host != "Local" {
        add("Host", "Local", host_action(), "Local", "");
    }
    if host != "Local"
        && !host.is_empty()
        && ui.connected()
        && show_current
        && !ui.profiles.with(|p| p.available().any(|h| h.label == host))
    {
        add("Host", &host, host_action(), &host, "");
    }
    ui.profiles.with(|p| {
        for entry in p
            .available()
            .filter(|entry| show_current || entry.label != host)
        {
            add("Host", &entry.label, host_action(), &entry.label, "")
        }
    });
    if !jump && !on_host && ui.connected() && !query.trim().is_empty() && rows.is_empty() {
        rows.push(Choice {
            name: format!("Create “{}”", query.trim()),
            action: Create,
            group: "New session",
            target: query.trim().into(),
        });
    }
    rows
}

fn apply(ui: Ui, choice: Choice) {
    use Action::*;
    if choice.action != Place {
        ui.dismiss();
    }
    match choice.action {
        Place => {
            let command = crate::dialogs::layout_command(ui, &choice.target);
            ui.dismiss();
            match command {
                Ok(command) => ui.try_send(|tx| tx.send(command)),
                Err(message) => ui.error.set(message),
            }
        }
        ReviewLink(preview) => ui.review(&choice.target, preview),
        Dialog(panel) => ui.open(panel),
        Theme(entry) => entry.apply(ui),
        Transfer => ui.transfer_to(&choice.target),
        Preference(page) => {
            ui.open(Panel::Settings(page));
            ui.settings_filter.set(choice.target);
        }
        Host => ui.connect(choice.target, false),
        CreateOn => ui.new_on(choice.target),
        Quick => {
            if let Some(app) = ui.app {
                app.toggle_quick();
            }
        }
        Workspace(op) => ui.try_send(|s| {
            let command = ui.board.with_untracked(|b| op.command(b, &choice.target))?;
            s.send(ui.prepare_terminal(command))
        }),
        Join(pin) => ui.join(choice.target, *pin),
        JumpTo(target) => ui.jump(target),
        Sidebar => ui.toggle_sidebar(),
        Key(action) => action.run(ui),
        Create => {
            ui.open(Panel::Ask(WorkspaceDialog::NewSession));
            ui.draft.set(choice.target);
        }
        TextSize(0) => crate::font::reset_size(ui),
        TextSize(n) => crate::font::resize(ui, n),
    }
}

fn sessions(listings: &[Listing], query: &str) -> Vec<Choice> {
    let query = query.to_lowercase();
    let mut rows = Vec::new();
    for Listing { host, result } in listings {
        let Ok(board) = result else { continue };
        let mut append = |name: String, session: String| {
            let lower = format!("{host} {name}").to_lowercase();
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
            append("No sessions".into(), String::new());
        }
        for item in &board.sessions {
            if append(item.label.clone(), item.id.clone()) {
                break;
            }
        }
        if rows.len() >= 100 {
            break;
        }
    }
    rows
}

fn list_selection(
    ui: Ui,
    choices: Memo<Vec<Choice>>,
    list: ElementRef,
    visible_rows: impl Fn() -> usize + Copy + 'static,
) -> Signal<usize> {
    let panel = ui.panel.get_untracked();
    let selected = signal(0usize);
    effect(move || {
        ui.draft.get();
        selected.set(0);
        list.scroll_to_offset(px(0.), false);
    });
    if matches!(panel, Panel::ThemePicker | Panel::Palette) {
        themes::preview_selection(move || {
            choices.with(|rows| match &rows.get(selected.get())?.action {
                Action::Theme(entry) => Some(entry.clone()),
                _ => None,
            })
        });
    }
    for (key, delta) in list_keys(ui.settings.with_untracked(|s| s.interface.vim_lists)) {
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
                if !matches!(panel, Panel::Switch | Panel::Sessions) {
                    let middle = if panel == Panel::ThemePicker {
                        visible_rows() / 2
                    } else {
                        4
                    };
                    list.scroll_to_offset(px(next.saturating_sub(middle) as f32 * 36.), false);
                }
            },
        );
    }
    selected
}

pub fn palette(ui: Ui, available: ReadSignal<f32>) -> impl IntoElement {
    let panel = ui.panel.get_untracked();
    let found = signal(Vec::<Listing>::new());
    let checking = signal(false);
    let themes = themes::load(ui, checking);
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
    let basis = stored(
        matches!(
            panel,
            Panel::Palette | Panel::Jump | Panel::Switch | Panel::OnHost
        )
        .then(|| {
            let mut b = ui.board.get_untracked();
            if panel == Panel::Jump {
                for tab in &mut b.windows {
                    *tab = untracked(|| ui.display_tab(tab));
                }
            }
            b
        }),
    );
    let choose = move |choice: Choice| {
        let local_theme = matches!(
            choice.action,
            Action::Theme(_) | Action::Key(crate::commands::Action::Open(Panel::ThemePicker))
        );
        if !local_theme
            && basis.with(|b| {
                b.as_ref().is_some_and(|b| {
                    !ui.board
                        .with_untracked(|v| v.same_key_target(b) && v.active == b.active)
                })
            })
        {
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
            themes.with(|entries| basis.with(|b| choices(ui, b.as_ref(), entries)))
        }
    });
    let picker = matches!(panel, Panel::Switch | Panel::Sessions);
    if picker {
        switcher::numbers(choices, choose);
    }
    let claimed = computed(move || crate::commands::Overrides::claimed(ui));
    let list = element_ref();
    // Leave the theme controls visible in a short or floating window.
    let visible_rows = move || {
        let height = available.get();
        ((height * 0.92 - 144.) / 36.).clamp(2., 9.) as usize
    };
    let selected = list_selection(ui, choices, list, visible_rows);
    let pick = move || {
        if let Some(choice) = choices.with_untracked(|v| v.get(selected.get_untracked()).cloned()) {
            choose(choice)
        }
    };
    view()
        .p(px(if picker { 7. } else { 12. }))
        .gap(px(if picker { 5. } else { 10. }))
        .min_h(px(0.))
        .child(field(
            match panel {
                Panel::ThemePicker => "Search themes",
                Panel::QuickLook => "Quick Look",
                Panel::Links => "Find a link in this pane",
                Panel::Sessions => "Find a session by host or name",
                Panel::Jump => "Go to Anything",
                Panel::Switch => "Filter or create a session",
                Panel::OnHost => "Choose a host for the new session",
                Panel::Organize(LayoutAction::MoveTab) => "Move tab to session",
                Panel::Organize(LayoutAction::MovePane) => "Move pane to tab",
                _ => "Search commands",
            },
            ui.draft,
            true,
            pick,
        ))
        .child(
            scroll()
                .element_ref(&list)
                .min_h(px(0.))
                .flex_shrink(1.)
                .max_h(move || {
                    px(if panel == Panel::ThemePicker {
                        visible_rows() as f32 * 36.
                    } else {
                        320.
                    })
                })
                .child(view().child(each(
                    move || choices.get(),
                    |item: &Choice| match item.action {
                        Action::Join(ref pin) => {
                            (item.group, item.target.clone(), pin.session.clone())
                        }
                        _ => (item.group, item.target.clone(), item.name.clone()),
                    },
                    move |item, i| {
                        if picker {
                            return switcher::row(ui, choices, item, i, selected, choose)
                                .into_element();
                        }
                        let active = move || i.get() == selected.get();
                        let mut row = view()
                            .h(px(36.))
                            .flex_row()
                            .items_center()
                            .gap(px(12.))
                            .rounded(px(6.))
                            .px(px(10.))
                            .bg(move || ink(if active() { ACTIVE } else { RAISED }))
                            .hover(|s| s.bg(paint(HOVER)))
                            .cursor_pointer()
                            .on_press(move || choose(item.get_untracked()));
                        if panel == Panel::ThemePicker {
                            row = row.on_mouse_move(move |_: &MouseEvent| {
                                selected.set(i.get_untracked())
                            });
                        }
                        if let Action::Theme(entry) = item.get_untracked().action {
                            row = row.child(entry.preview(ui));
                        }
                        row.child(
                            text(move || item.get().name)
                                .text_color(paint(TEXT))
                                .text_size(px(14.))
                                .flex_1()
                                .number_of_lines(1),
                        )
                        .child(
                            text(move || {
                                let choice = item.get();
                                if panel == Panel::Palette
                                    && let Some(binding) =
                                        crate::commands::bindings().iter().find(|b| {
                                            match choice.action {
                                                Action::Key(key) => key == b.action,
                                                _ => {
                                                    choice.group == "Action"
                                                        && b.name == choice.name
                                                }
                                            }
                                        })
                                {
                                    return claimed.with(|taken| binding.label(ui, taken));
                                }
                                if choice.group == "Action" {
                                    String::new()
                                } else {
                                    choice.group.to_string()
                                }
                            })
                            .text_color(paint(MUTED))
                            .text_size(px(12.)),
                        )
                        .into_element()
                    },
                ))),
        )
        .child(when(
            move || !checking.get() && choices.with(Vec::is_empty),
            move || {
                text(if panel == Panel::ThemePicker {
                    "No matching themes"
                } else if panel == Panel::Links && ui.history.with(|t| t.is_empty()) {
                    "No links in this pane"
                } else if panel == Panel::QuickLook && ui.history.with(|t| t.is_empty()) {
                    "No visible links or local file paths"
                } else {
                    "No matches"
                })
                .text_color(paint(MUTED))
                .p(px(12.))
            },
        ))
        .child(when(
            move || checking.get(),
            move || {
                text(if panel == Panel::ThemePicker {
                    "Loading themes…"
                } else {
                    "Checking hosts…"
                })
                .text_color(paint(MUTED))
                .text_size(px(12.))
                .px(px(10.))
            },
        ))
        .child(when(
            move || found.with(|v| v.iter().any(|item| item.result.is_err())),
            move || {
                text(move || {
                    found.with(|v| {
                        v.iter()
                            .filter_map(|item| {
                                let error = item.result.as_ref().err()?;
                                Some(format!("{} · {error}", item.host))
                            })
                            .collect::<Vec<_>>()
                            .join("   ")
                    })
                })
                .number_of_lines(2)
                .text_color(paint(WARNING))
                .text_size(px(12.))
                .px(px(10.))
            },
        ))
        .child(when(
            move || panel == Panel::ThemePicker,
            move || themes::footer(ui),
        ))
        .child(when(move || picker, move || switcher::footer(ui, panel)))
        .child(when(
            move || panel == Panel::Jump,
            move || {
                view()
                    .flex_row()
                    .items_center()
                    .gap(px(6.))
                    .border_t_1()
                    .border_color(paint(LINE))
                    .pt(px(8.))
                    .child(when(
                        move || ui.connected(),
                        move || {
                            button("New session", false, move || {
                                ui.open(Panel::Ask(WorkspaceDialog::NewSession))
                            })
                        },
                    ))
                    .child(button("Add SSH host", false, move || {
                        ui.open(Panel::AddHost)
                    }))
                    .child(button("All hosts", true, move || switcher::all_hosts(ui)))
            },
        ))
        .child(when(
            move || !picker && panel != Panel::ThemePicker,
            move || {
                text(if matches!(panel, Panel::Links | Panel::QuickLook) {
                    "↑ ↓   Select       Return   Review destination       Esc   Cancel"
                } else {
                    "↑ ↓   Select       Return   Open       Esc   Cancel"
                })
                .px(px(10.))
                .text_color(paint(MUTED))
                .text_size(px(12.))
            },
        ))
}

/// The owner of the dialog-free view also owns these registrations. NSH
/// removes them on a host switch, reload, chord change or dialog opening.
pub fn configured(ui: Ui, keys: std::collections::BTreeSet<String>, many: bool) {
    use mpx::rex::workspace::{KeyState, Stroke};
    use nsh_core::keymap::{Keystroke, OverFocused, When};
    use std::time::Instant;
    if ui.filtering.get() {
        on_key_with(
            "escape",
            KeyOptions {
                when: When::Always,
                ..Default::default()
            },
            move |_| ui.filter(false),
        );
        return;
    }
    let entered = ui.shortcut.get();
    if !entered.active() {
        crate::commands::register(ui, &keys, many);
    }
    if !ui.connected() {
        return;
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
                    Ok(Stroke::Send(cmd)) => ui.try_send(|s| s.send(ui.prepare_terminal(cmd))),
                    Err(e) => ui.error.set(e.to_string()),
                    _ => (),
                }
            },
        );
    }
}
