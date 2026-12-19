//! Keep AppKit menu equivalents in sync with the workspace, including
//! when a host key sequence or a dialog owns the keyboard.
use crate::{
    commands::{self, Action},
    state::{Panel, Ui},
    theme::Page,
};
use mpx::rex::workspace::{Dialog, Edit as Change, LayoutAction};
use nsh_core::{
    desktop::{MenuRole, Shortcut},
    element::desktop::{self, MenuItem as Item},
    keymap::Keystroke,
    prelude::*,
};

#[derive(Clone, PartialEq)]
struct Context {
    overrides: commands::Overrides,
    modal: bool,
    connected: bool,
    session: bool,
    pane: bool,
    many: bool,
    tabs: bool,
    pane_destination: bool,
    sessions: bool,
    previous_session: bool,
    next_session: bool,
    siblings: bool,
    muted: bool,
    unread: bool,
    taken: Vec<Keystroke>,
}

impl Context {
    fn read(ui: Ui) -> Self {
        let prefix = ui.shortcut.get();
        ui.board.with(|b| Self {
            overrides: ui.overrides.get(),
            modal: ui.panel.get() != Panel::None
                || ui.native_save.get()
                || ui.filtering.get()
                || prefix.active(),
            connected: ui.connected(),
            session: b.selected().is_some(),
            pane: b.focused().is_some(),
            many: b.panes.len() > 1,
            tabs: LayoutAction::CloseOtherTabs.available(b),
            sessions: LayoutAction::MoveTab.available(b),
            previous_session: crate::navigation::adjacent_session(b, false).is_some(),
            next_session: crate::navigation::adjacent_session(b, true).is_some(),
            siblings: LayoutAction::CloseOtherPanes.available(b),
            pane_destination: LayoutAction::MovePane.available(b),
            muted: ui.marked(&b.active, true),
            unread: ui.marked(&b.active, false),
            taken: b
                .shortcuts
                .keys(&prefix)
                .iter()
                .filter(|_| ui.connected())
                .filter_map(|s| Keystroke::parse_with(s, true).ok())
                .collect(),
        })
    }

    fn entries(&self, ui: Ui) -> Vec<Item> {
        use crate::panes::Scroll::{Bottom, Page as PageBy, Prompt, Top};
        use Action::*;
        use MenuRole as Role;
        use Panel::*;
        let sep = Item::separator;
        let role = Item::role;
        let connected = self.connected;
        let session = self.session && connected;
        let pane = self.pane && session;
        let action = |name: &str, a: Action, enabled: bool| {
            let enabled = enabled && !self.modal;
            let mut item = Item::new(name).disabled(!enabled).on_select(move || {
                if ui.panel.get_untracked() == Panel::None
                    && !ui.native_save.get_untracked()
                    && !ui.filtering.get_untracked()
                {
                    a.run(ui);
                }
            });
            if enabled
                && let Some(key) = commands::bindings()
                    .iter()
                    .find(|b| b.action == a)
                    .and_then(|b| b.keys(&self.overrides).next())
                && let Ok(chord) = Keystroke::parse_with(key, true)
                && !self.taken.contains(&chord)
                // AppKit ignores Shift on unshifted punctuation in a menu
                // equivalent. Leave those keys to the NSH keymap, or
                // Dismiss Notice (⇧⌘.) also steals Toggle Activity (⌘.).
                && !(chord.modifiers.shift && matches!(chord.key,
                    nsh_core::keymap::Key::Char(c) if c.is_ascii_punctuation() || c.is_ascii_digit()))
                && Shortcut::parse(key, false).is_ok()
            {
                item = item.shortcut(key);
            }
            item
        };
        vec![
            Item::submenu(
                "mpx",
                [
                    role(Role::About),
                    action("Settings…", Open(Settings(Page::Interface)), true),
                    action("Diagnostics…", Open(Diagnostics), true),
                    action("Dismiss Notice", Dismiss, true),
                    sep(),
                    role(Role::Hide),
                    role(Role::HideOthers),
                    role(Role::ShowAll),
                    sep(),
                    role(Role::Quit),
                ],
            ),
            Item::submenu(
                "File",
                [
                    action("New Window", NewWindow, ui.app.is_some()),
                    action("New Session…", Open(Ask(Dialog::NewSession)), connected),
                    action("New Session on Host…", Open(OnHost), true),
                    action("New Tab", NewTab, connected),
                    action("New Named Tab…", Open(Ask(Dialog::NewWindow)), session),
                    action("Rename Session…", Open(Ask(Dialog::RenameSession)), session),
                    action("New Floating Pane", Action::Edit(Change::NewLayer), pane),
                    sep(),
                    action("Add SSH Host…", Open(AddHost), true),
                    action("Connect Phone…", Open(Phone), true),
                    if connected {
                        action("Disconnect Host", Disconnect, true)
                    } else {
                        action("Reconnect Host", Reconnect, true)
                    },
                    sep(),
                    action("Reopen Last Close", Undo, connected),
                    action(
                        if pane { "Close Pane…" } else { "Close" },
                        Action::Close,
                        true,
                    ),
                    action("Close Tab…", Open(Ask(Dialog::CloseWindow)), session),
                    action("End Session…", Open(Ask(Dialog::EndSession)), session),
                    role(Role::Close)
                        .label("Close Window")
                        .shortcut("cmd+shift+w"),
                ],
            ),
            Item::submenu(
                "Edit",
                [
                    role(Role::Undo),
                    role(Role::Redo),
                    sep(),
                    role(Role::Cut),
                    role(Role::Copy),
                    if pane && !self.modal {
                        action("Paste", Paste, true)
                    } else {
                        role(Role::Paste)
                    },
                    role(Role::SelectAll),
                    sep(),
                    action("Copy Block ID", CopyId, pane),
                    action("Enter Copy Mode", Open(CopyMode), pane),
                    action("Find…", Open(Find), pane),
                    action("Find Next", FindNext, pane),
                    #[cfg(target_os = "macos")]
                    action("Quick Look…", Open(QuickLook), pane),
                    action("Review Links…", Open(Links), pane),
                    action("Insert Path…", Open(Insert), pane),
                    action("Insert File…", Open(Upload), pane),
                ],
            ),
            Item::submenu(
                "View",
                [
                    action("Command Palette…", Open(Palette), true),
                    action("Toggle Sidebar", Sidebar, true),
                    action("Toggle Activity", Action::Activity, true),
                    action("Filter Tabs", Filter, true),
                    action("Switch Tab Layout", Layout, true),
                    action("Reveal Toolbar", Reveal(false), true),
                    action("Reveal Pane Header", Reveal(true), pane),
                    sep(),
                    action("Themes…", Open(ThemePicker), true),
                    action("Import Theme File…", ImportTheme, true),
                    action("Switch Appearance Mode", SwitchMode, true),
                    action("Terminal Font…", Open(Font), true),
                    action("Larger Text", Size(1), true),
                    action("Smaller Text", Size(-1), true),
                    action("Reset Text Size", Size(0), true),
                    sep(),
                    role(Role::ToggleFullScreen),
                ],
            ),
            Item::submenu(
                "Go",
                [
                    action("Go to Anything…", Open(Jump), true),
                    action("Go to Directory…", Open(Directory), pane),
                    action("Change Session…", Open(Switch), true),
                    action("Find Sessions on All Hosts…", Open(Sessions), true),
                    action("Refresh Sessions", Refresh, connected),
                    sep(),
                    action("Jump to Previous Prompt", Scroll(Prompt(false)), pane),
                    action("Jump to Next Prompt", Scroll(Prompt(true)), pane),
                    action("Scroll Page Up", Scroll(PageBy(false)), pane),
                    action("Scroll Page Down", Scroll(PageBy(true)), pane),
                    action("Scroll to Top", Scroll(Top), pane),
                    action("Scroll to Bottom", Scroll(Bottom), pane),
                    sep(),
                    action("Navigate Back", Navigate(false), session),
                    action("Navigate Forward", Navigate(true), session),
                    action("Next Session", CycleSession(true), session),
                    action("Previous Session", CycleSession(false), session),
                    action("Next Tab", Action::Edit(Change::NextWindow), session),
                    action(
                        "Previous Tab",
                        Action::Edit(Change::PreviousWindow),
                        session,
                    ),
                    action(
                        "Next Pane",
                        Action::Edit(Change::NextPane),
                        pane && self.many,
                    ),
                    action(
                        "Previous Pane",
                        Action::Edit(Change::PreviousPane),
                        pane && self.many,
                    ),
                ],
            ),
            Item::submenu(
                "Pane",
                [
                    action("Split Best Fit", Split("auto"), pane),
                    action("Split Right", Split("right"), pane),
                    action("Split Below", Split("down"), pane),
                    action("Split Left", Split("left"), pane),
                    action("Split Above", Split("up"), pane),
                    sep(),
                    action("Toggle Zoom", Zoom, pane),
                    action("Balance Panes", Balance, pane && self.many),
                    action("Fit Terminal to This Device", Fit, pane),
                    action("Float Pane", Float, pane),
                    action("Minimize Floating Pane", Minimize(false), pane),
                    action("Minimize All Floating Panes", Minimize(true), session),
                    sep(),
                    action("Rename Pane…", Open(Ask(Dialog::RenamePane)), pane),
                    action("Move Pane to New Tab", BreakPane, pane && self.siblings),
                    action(
                        "Move Pane to Tab…",
                        Open(Organize(LayoutAction::MovePane)),
                        pane && self.pane_destination,
                    ),
                    action(
                        "Close Other Panes…",
                        Open(Organize(LayoutAction::CloseOtherPanes)),
                        pane && self.siblings,
                    ),
                ],
            ),
            Item::submenu(
                "Tab",
                [
                    action("Rename Tab…", Open(Ask(Dialog::RenameWindow)), session),
                    action("Move Tab Backward", MoveTab(false), session),
                    action("Move Tab Forward", MoveTab(true), session),
                    action(
                        "Move Tab to New Window…",
                        Open(Organize(LayoutAction::MoveTabToWindow)),
                        session && ui.app.is_some(),
                    ),
                    action(
                        "Move Tab to Previous Session",
                        Transfer(false),
                        session && self.previous_session,
                    ),
                    action(
                        "Move Tab to Next Session",
                        Transfer(true),
                        session && self.next_session,
                    ),
                    action(
                        "Move Tab to Session…",
                        Open(Organize(LayoutAction::MoveTab)),
                        session && self.sessions,
                    ),
                    action(
                        "Close Other Tabs…",
                        Open(Organize(LayoutAction::CloseOtherTabs)),
                        session && self.tabs,
                    ),
                    sep(),
                    action(
                        if self.muted { "Unmute Tab" } else { "Mute Tab" },
                        Mark(true),
                        session,
                    ),
                    action(
                        if self.unread {
                            "Mark as Read"
                        } else {
                            "Mark as Unread"
                        },
                        Mark(false),
                        session,
                    ),
                ],
            ),
            Item::submenu(
                "Window",
                [
                    role(Role::Minimize),
                    role(Role::Zoom),
                    sep(),
                    Item::new("Quick Terminal")
                        .disabled(self.modal || ui.app.is_none())
                        .on_select(move || {
                            if let Some(app) = ui.app {
                                app.toggle_quick();
                            }
                        }),
                ],
            ),
        ]
    }
}

pub(crate) fn install(ui: Ui) {
    if !apple_keys() {
        return;
    }
    let context = computed(move || Context::read(ui));
    let window = desktop::current_window();
    effect(move || {
        if ui.app.is_none_or(|app| app.owns_menu(window.id())) {
            desktop::set_application_menu(context.with(|state| state.entries(ui)));
        }
    });
}
