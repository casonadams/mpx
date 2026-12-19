//! The same desktop actions power shortcuts, menus and shortcut hints.
//! A host's configured bindings are registered before the local defaults.
use crate::{
    font,
    state::{Panel, Ui},
};
use mpx::{
    protocol::Side,
    rex::workspace::{Command, Dialog, Edit, LayoutAction},
};
use nsh_core::{
    keymap::{Keystroke, OverFocused, When},
    prelude::*,
};

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Action {
    Open(Panel),
    Close,
    NewWindow,
    NewTab,
    Edit(Edit<'static>),
    Tab(usize),
    MoveTab(bool),
    Transfer(bool),
    Collapse(bool),
    CollapseOthers,
    MovePane(Side),
    Grow(Side),
    Swap(bool),
    Fit,
    Balance,
    ToggleBalance,
    ToggleMouse,
    BreakPane,
    Navigate(bool),
    CycleSession(bool),
    Refresh,
    Disconnect,
    Reconnect,
    CopyVersion,
    CopySettingsPath,
    Reload,
    Mark(bool),
    CopyId,
    Paste,
    Scroll(crate::panes::Scroll),
    Send(&'static str),
    Meta(char),
    Dismiss,
    FindNext,
    Sidebar,
    Activity,
    GroupActivity(bool),
    SwitchMode,
    ImportTheme,
    Layout,
    Filter,
    Reveal(bool),
    Split(&'static str),
    Zoom,
    Float,
    Minimize(bool),
    Undo,
    Size(i16),
}

fn send(ui: Ui, key: &str) {
    let Some(id) = ui.block() else { return };
    ui.focused_terminal.with(|t| {
        if let Some(t) = t {
            t.resume(ui)
        }
    });
    ui.try_send(|s| s.input(&ui.session(), &id, key))
}

impl Action {
    pub fn run(self, ui: Ui) {
        use Action::*;
        match self {
            Open(panel) => ui.open(panel),
            Paste => ui.paste(),
            Close if !ui.connected() => nsh_core::element::desktop::current_window().close(),
            Close if ui.block().is_some() => ui.open(Panel::Ask(Dialog::ClosePane)),
            Close if ui.board.with_untracked(|b| !b.active.is_empty()) => {
                ui.open(Panel::Ask(Dialog::CloseWindow))
            }
            Close => nsh_core::element::desktop::current_window().close(),
            NewWindow => {
                if let Some(app) = ui.app {
                    app.new_window()
                }
            }
            NewTab => ui.new_tab(),
            Disconnect => ui.disconnect(),
            Reconnect => {
                if !ui.connected() && ui.pending.get_untracked().is_empty() {
                    ui.connect(ui.host.get_untracked(), true);
                }
            }
            CopyVersion => ui.copy(concat!("mpx ", env!("CARGO_PKG_VERSION")).into()),
            CopySettingsPath => ui.options.with(|opts| {
                if let Some(dir) = opts.font_path.parent() {
                    ui.copy(dir.display().to_string());
                }
            }),
            Reload => {
                if let Err(e) = ui.reload_settings() {
                    ui.error.set(e)
                }
            }
            Sidebar => ui.toggle_sidebar(),
            ToggleMouse => ui.local_mouse.update(|local| *local = !*local),
            ToggleBalance => crate::theme::change(ui, |s| s.auto_balance = !s.auto_balance),
            Activity => ui.toggle_activity(),
            GroupActivity(priority) => {
                crate::theme::change(ui, |s| s.notifications.priority = priority);
                ui.open(Panel::Activity);
            }
            SwitchMode => crate::theme::switch_mode(ui),
            ImportTheme => {
                ui.import_theme.replace(true);
                ui.open(Panel::Settings(crate::theme::Page::Themes))
            }
            Layout => ui.cycle_layout(),
            Filter => ui.filter(true),
            Reveal(header) => ui.reveal(header),
            Size(0) => font::reset_size(ui),
            Size(delta) => font::resize(ui, delta),
            Dismiss if !ui.error.get_untracked().is_empty() => ui.error.set(String::new()),
            Dismiss => ui.dismiss_notice(),
            FindNext => {
                ui.last_search.with(|s| s.advance = true);
                ui.open(Panel::Find);
            }
            _ if !ui.connected() => (),
            Scroll(step) => ui.focused_terminal.with(|t| {
                if let Some(t) = t {
                    t.scroll(ui, step)
                }
            }),
            Send(key) => send(ui, key),
            Meta(c) => send(ui, &format!("\x1b{c}")),
            Undo => ui.undo(),
            Refresh => ui.try_send(|s| s.send(Command::Refresh)),
            Navigate(forward) => ui.navigate(forward),
            CycleSession(forward) => ui.cycle_session(forward),
            Collapse(collapse) => ui.collapse(ui.session(), collapse),
            CollapseOthers => ui.collapse_others(),
            Transfer(forward) => {
                let destination = ui.board.with_untracked(|b| {
                    crate::navigation::adjacent_session(b, forward).map(str::to_owned)
                });
                if let Some(to) = destination {
                    ui.transfer_to(&to)
                }
            }
            Mark(muted) => ui.mark(muted),
            CopyId => {
                if let Some(id) = ui.block() {
                    ui.copy(id)
                }
            }
            MovePane(side) => ui.move_pane(side),
            BreakPane => ui.board.with_untracked(|board| {
                if let Some(focused) = board.focused().filter(|_| board.has_siblings()) {
                    ui.submit(mpx::rex::workspace::Edit::BreakPane(
                        &board.active,
                        &focused.item.id,
                    ));
                }
            }),
            _ if ui.session().is_empty() => (),
            Edit(edit) => ui.submit(edit),
            Balance => ui.balance(),
            Fit => {
                if let Some(id) = ui.block() {
                    ui.submit(mpx::rex::workspace::Edit::TakeSize(&id));
                }
            }
            Grow(side) => ui.board.with_untracked(|b| {
                if let Some(border) = b.border(side) {
                    ui.submit(mpx::rex::workspace::Edit::Resize(
                        border,
                        border.grow(border.ratio, 0.05),
                    ));
                }
            }),
            Swap(next) => ui.board.with_untracked(|b| {
                if let Some(edit) = b.swap_pane(next) {
                    ui.submit(edit);
                }
            }),
            Tab(n) => {
                if let Some(tab) = ui.board.with_untracked(|b| b.windows.get(n).cloned()) {
                    ui.submit(mpx::rex::workspace::Edit::FocusWindow(&tab.id));
                }
            }
            MoveTab(forward) => ui.board.with_untracked(|b| {
                if let Some(edit) = b.shift_window(forward) {
                    ui.submit(edit)
                }
            }),
            Split(direction) => ui.split_toward(direction),
            Zoom => ui.zoom(),
            Float => {
                if let Some(id) = ui.board.with_untracked(|b| {
                    b.focused()
                        .filter(|p| p.layer.is_none())
                        .map(|p| p.item.id.clone())
                }) {
                    ui.submit(mpx::rex::workspace::Edit::Float(&id))
                }
            }
            Minimize(all) => ui.board.with_untracked(|b| {
                for layer in b
                    .layers
                    .iter()
                    .filter(|l| !l.minimized && (all || l.focused))
                {
                    ui.submit(mpx::rex::workspace::Edit::Minimize(&layer.id));
                }
            }),
        }
    }
}

pub(crate) struct Binding {
    pub name: &'static str,
    pub action: Action,
    mac: &'static str,
    other: &'static str,
}

mod shortcuts;
pub(crate) use shortcuts::Overrides;

pub fn bindings() -> &'static [Binding] {
    use crate::panes::Scroll::*;
    use Action::{Minimize, MoveTab, Open, Scroll, Send, Size, Split};
    use Panel::*;
    const fn bind(
        name: &'static str,
        action: Action,
        mac: &'static str,
        other: &'static str,
    ) -> Binding {
        Binding {
            name,
            action,
            mac,
            other,
        }
    }
    const ALL: &[Binding] = &[
        bind(
            "New window",
            Action::NewWindow,
            "cmd+shift+n",
            "ctrl+alt+shift+n",
        ),
        bind("Change session", Open(Switch), "cmd+k", "ctrl+shift+k"),
        bind("Go to Anything", Open(Jump), "cmd+p", "ctrl+shift+o"),
        bind(
            "Command palette",
            Open(Palette),
            "cmd+shift+p",
            "ctrl+shift+p",
        ),
        bind(
            "Settings",
            Open(Settings(crate::theme::Page::Interface)),
            "cmd+,",
            "ctrl+shift+,",
        ),
        bind("Toggle sidebar", Action::Sidebar, "cmd+/", "ctrl+shift+/"),
        bind("Toggle activity", Action::Activity, "cmd+.", "ctrl+shift+."),
        bind(
            "Show activity by priority",
            Action::GroupActivity(true),
            "",
            "",
        ),
        bind(
            "Show activity by session",
            Action::GroupActivity(false),
            "",
            "",
        ),
        bind("Switch appearance mode", Action::SwitchMode, "", ""),
        bind("Change theme", Open(ThemePicker), "", ""),
        bind("Import theme file", Action::ImportTheme, "", ""),
        bind(
            "Manage local server",
            Open(Settings(crate::theme::Page::Server)),
            "",
            "",
        ),
        bind(
            "Set up coding agents",
            Open(Settings(crate::theme::Page::Integrations)),
            "",
            "",
        ),
        bind(
            "Edit shortcuts",
            Open(Settings(crate::theme::Page::Shortcuts)),
            "",
            "",
        ),
        bind(
            "Toggle toolbar layout",
            Action::Layout,
            "cmd+shift+s",
            "ctrl+shift+s",
        ),
        bind("Filter tabs", Action::Filter, "cmd+alt+f", "ctrl+alt+f"),
        bind(
            "Reveal toolbar",
            Action::Reveal(false),
            "cmd+alt+t",
            "ctrl+alt+t",
        ),
        bind(
            "Reveal pane header",
            Action::Reveal(true),
            "cmd+alt+shift+t",
            "ctrl+alt+shift+t",
        ),
        bind(
            "New session on host",
            Open(OnHost),
            "alt+cmd+n",
            "ctrl+alt+n",
        ),
        bind(
            "New session",
            Open(Ask(Dialog::NewSession)),
            "cmd+n",
            "ctrl+shift+n",
        ),
        bind("Refresh sessions", Action::Refresh, "cmd+r", "ctrl+shift+r"),
        bind("Find sessions on all hosts", Open(Sessions), "", ""),
        bind("Add SSH host", Open(AddHost), "", ""),
        bind("Connect phone over SSH", Open(Phone), "", ""),
        bind("Rename session", Open(Ask(Dialog::RenameSession)), "", ""),
        bind("End session", Open(Ask(Dialog::EndSession)), "", ""),
        bind("Next session", Action::CycleSession(true), "", ""),
        bind("Previous session", Action::CycleSession(false), "", ""),
        bind("Collapse session", Action::Collapse(true), "", ""),
        bind("Expand session", Action::Collapse(false), "", ""),
        bind("Collapse other sessions", Action::CollapseOthers, "", ""),
        bind(
            "Navigate back",
            Action::Navigate(false),
            "alt+cmd+[",
            "ctrl+alt+[",
        ),
        bind(
            "Navigate forward",
            Action::Navigate(true),
            "alt+cmd+]",
            "ctrl+alt+]",
        ),
        bind(
            "Move pane left",
            Action::MovePane(Side::Left),
            "alt+shift+cmd+left",
            "",
        ),
        bind(
            "Move pane right",
            Action::MovePane(Side::Right),
            "alt+shift+cmd+right",
            "",
        ),
        bind(
            "Move pane up",
            Action::MovePane(Side::Up),
            "alt+shift+cmd+up",
            "",
        ),
        bind(
            "Move pane down",
            Action::MovePane(Side::Down),
            "alt+shift+cmd+down",
            "",
        ),
        bind("Copy block ID", Action::CopyId, "", ""),
        bind(
            "Mark tab unread",
            Action::Mark(false),
            "alt+cmd+u",
            "ctrl+alt+u",
        ),
        bind("Mute tab", Action::Mark(true), "", ""),
        bind(
            "Close tab",
            Open(Ask(Dialog::CloseWindow)),
            "alt+cmd+w",
            "ctrl+alt+w",
        ),
        bind("New tab", Action::NewTab, "cmd+t", "ctrl+shift+t"),
        bind("New named tab", Open(Ask(Dialog::NewWindow)), "", ""),
        bind("Rename tab", Open(Ask(Dialog::RenameWindow)), "", ""),
        bind("Rename pane", Open(Ask(Dialog::RenamePane)), "", ""),
        bind(
            "New floating terminal",
            Action::Edit(Edit::NewLayer),
            "",
            "",
        ),
        bind("Grow pane left", Action::Grow(Side::Left), "", ""),
        bind("Grow pane right", Action::Grow(Side::Right), "", ""),
        bind("Grow pane up", Action::Grow(Side::Up), "", ""),
        bind("Grow pane down", Action::Grow(Side::Down), "", ""),
        bind("Swap with previous pane", Action::Swap(false), "", ""),
        bind("Swap with next pane", Action::Swap(true), "", ""),
        bind("Balance panes", Action::Balance, "", ""),
        bind(
            "Toggle automatic pane balancing",
            Action::ToggleBalance,
            "",
            "",
        ),
        bind("Fit terminal to this device", Action::Fit, "", ""),
        bind("Toggle local mouse selection", Action::ToggleMouse, "", ""),
        bind("Change terminal font", Open(Font), "", ""),
        bind("Review terminal links", Open(Links), "", ""),
        bind("Disconnect host", Action::Disconnect, "", ""),
        bind("Reconnect host", Action::Reconnect, "", ""),
        bind("Copy version", Action::CopyVersion, "", ""),
        bind("Copy settings folder", Action::CopySettingsPath, "", ""),
        bind("Reload desktop settings", Action::Reload, "", ""),
        bind("Move pane to new tab", Action::BreakPane, "", ""),
        bind(
            "Move tab to new window",
            Open(Organize(LayoutAction::MoveTabToWindow)),
            "",
            "",
        ),
        bind("Move tab to next session", Action::Transfer(true), "", ""),
        bind(
            "Move tab to previous session",
            Action::Transfer(false),
            "",
            "",
        ),
        bind(
            "Move tab to session",
            Open(Organize(LayoutAction::MoveTab)),
            "",
            "",
        ),
        bind(
            "Move pane to tab",
            Open(Organize(LayoutAction::MovePane)),
            "",
            "",
        ),
        bind(
            "Close other tabs",
            Open(Organize(LayoutAction::CloseOtherTabs)),
            "",
            "",
        ),
        bind(
            "Close other panes",
            Open(Organize(LayoutAction::CloseOtherPanes)),
            "",
            "",
        ),
        bind(
            "Next tab",
            Action::Edit(Edit::NextWindow),
            "ctrl+tab cmd+shift+]",
            "ctrl+tab",
        ),
        bind(
            "Previous tab",
            Action::Edit(Edit::PreviousWindow),
            "ctrl+shift+tab cmd+shift+[",
            "ctrl+shift+tab",
        ),
        bind(
            "Move tab backward",
            MoveTab(false),
            "ctrl+shift+up",
            "ctrl+shift+up",
        ),
        bind(
            "Move tab forward",
            MoveTab(true),
            "ctrl+shift+down",
            "ctrl+shift+down",
        ),
        bind(
            "Split pane best fit",
            Split("auto"),
            "cmd+enter",
            "ctrl+shift+enter",
        ),
        bind(
            "Split right",
            Split("right"),
            "cmd+d cmd+shift+right",
            "ctrl+shift+d",
        ),
        bind(
            "Split below",
            Split("down"),
            "cmd+shift+d cmd+shift+down",
            "ctrl+shift+e",
        ),
        bind(
            "Split left",
            Split("left"),
            "cmd+shift+left",
            "ctrl+alt+shift+left",
        ),
        bind(
            "Split above",
            Split("up"),
            "cmd+shift+up",
            "ctrl+alt+shift+up",
        ),
        bind(
            "Toggle zoom",
            Action::Zoom,
            "cmd+shift+enter",
            "ctrl+alt+enter",
        ),
        bind(
            "Float pane",
            Action::Float,
            "cmd+alt+enter",
            "ctrl+alt+shift+enter",
        ),
        bind(
            "Minimize floating pane",
            Minimize(false),
            "cmd+alt+m",
            "ctrl+alt+shift+m",
        ),
        bind(
            "Minimize all floating panes",
            Minimize(true),
            "cmd+alt+shift+enter",
            "",
        ),
        bind(
            "Next pane",
            Action::Edit(Edit::NextPane),
            "cmd+]",
            "ctrl+shift+]",
        ),
        bind(
            "Previous pane",
            Action::Edit(Edit::PreviousPane),
            "cmd+[",
            "ctrl+shift+[",
        ),
        bind(
            "Focus pane left",
            Action::Edit(Edit::Direction("left")),
            "cmd+alt+left",
            "ctrl+alt+left",
        ),
        bind(
            "Focus pane right",
            Action::Edit(Edit::Direction("right")),
            "cmd+alt+right",
            "ctrl+alt+right",
        ),
        bind(
            "Focus pane up",
            Action::Edit(Edit::Direction("up")),
            "cmd+alt+up",
            "ctrl+alt+up",
        ),
        bind(
            "Focus pane down",
            Action::Edit(Edit::Direction("down")),
            "cmd+alt+down",
            "ctrl+alt+down",
        ),
        bind("Close pane", Action::Close, "cmd+w", "ctrl+shift+w"),
        bind(
            "Reopen last close",
            Action::Undo,
            "cmd+shift+t",
            "ctrl+shift+u",
        ),
        bind(
            "Enter Copy Mode",
            Open(CopyMode),
            "cmd+shift+c",
            "ctrl+shift+y",
        ),
        bind("Find in scrollback", Open(Find), "cmd+f", "ctrl+shift+f"),
        #[cfg(target_os = "macos")]
        bind("Quick Look", Open(QuickLook), "cmd+y", ""),
        bind("Find next", Action::FindNext, "cmd+g", ""),
        bind("Dismiss notice", Action::Dismiss, "cmd+shift+.", ""),
        bind("Diagnostics", Open(Diagnostics), "cmd+shift+,", ""),
        bind("Go to Directory", Open(Directory), "cmd+shift+g", ""),
        bind("Insert Path", Open(Insert), "ctrl+cmd+i", ""),
        bind("Insert File", Open(Upload), "", ""),
        bind(
            "Paste into terminal",
            Action::Paste,
            "cmd+v",
            "ctrl+shift+v",
        ),
        bind(
            "Jump to previous prompt",
            Scroll(Prompt(false)),
            "cmd+up",
            "",
        ),
        bind("Jump to next prompt", Scroll(Prompt(true)), "cmd+down", ""),
        bind("Scroll page up", Scroll(Page(false)), "cmd+pageup", ""),
        bind("Scroll page down", Scroll(Page(true)), "cmd+pagedown", ""),
        bind("Scroll to top", Scroll(Top), "cmd+home", ""),
        bind("Scroll to bottom", Scroll(Bottom), "cmd+end", ""),
        bind("Delete to start of line", Send("\x15"), "cmd+backspace", ""),
        bind("Beginning of line", Send("\x01"), "cmd+left", ""),
        bind("End of line", Send("\x05"), "cmd+right", ""),
        bind("Previous word", Send("\x1bb"), "alt+left", ""),
        bind("Next word", Send("\x1bf"), "alt+right", ""),
        bind("Larger text", Size(1), "cmd+= cmd+shift+=", "ctrl+shift+="),
        bind("Smaller text", Size(-1), "cmd+-", "ctrl+shift+-"),
        bind("Reset text size", Size(0), "cmd+0", "ctrl+shift+0"),
    ];
    ALL
}

pub(crate) fn number_key(n: usize) -> String {
    let modifier = if apple_keys() { "cmd" } else { "ctrl+shift" };
    format!("{modifier}+{n}")
}

pub fn register(ui: Ui, configured: &std::collections::BTreeSet<String>, many: bool) {
    let overrides = ui.overrides.get();
    let mut taken = configured
        .iter()
        .filter_map(|s| Keystroke::parse_with(s, apple_keys()).ok())
        .collect::<std::collections::HashSet<_>>();
    let mut bind = |key: &str, action: Action| {
        let Ok(chord) = Keystroke::parse_with(key, apple_keys()) else {
            return;
        };
        if chord.reserved(os()).is_some() || !taken.insert(chord) {
            return;
        }
        on_key_with(
            key,
            KeyOptions {
                repeat: matches!(
                    action,
                    Action::Send(_) | Action::Meta(_) | Action::Scroll(_)
                ),
                when: When::Always,
                over_focused: OverFocused::Always,
                ..Default::default()
            },
            move |_| {
                if ui.panel.get_untracked() == Panel::None && !ui.native_save.get_untracked() {
                    action.run(ui)
                }
            },
        )
    };
    for binding in bindings() {
        if !many
            && matches!(
                binding.action,
                Action::Edit(Edit::Direction(_) | Edit::NextPane | Edit::PreviousPane)
            )
        {
            continue;
        }
        for key in binding.keys(&overrides) {
            bind(key, binding.action);
        }
    }
    for i in 1..=9 {
        bind(&number_key(i), Action::Tab(i - 1));
    }
    // NSH leaves Option to the macOS input source by default. Only claim
    // printable keys in Meta mode, after the host and custom shortcuts.
    if apple_keys() && ui.settings.with(|s| s.terminal.option_as_alt) {
        for c in '!'..='~' {
            let Ok(key) = Keystroke::parse_with(&c.to_string(), true) else {
                continue;
            };
            if c.is_ascii_uppercase() {
                continue;
            }
            bind(&format!("alt+{key}"), Action::Meta(c));
            bind(
                &format!("alt+shift+{key}"),
                Action::Meta(nsh_core::keymap::shifted(c)),
            );
        }
        bind("alt+space", Action::Meta(' '));
    }
}
