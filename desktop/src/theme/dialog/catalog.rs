//! Each section has one implementation, shared by normal navigation,
//! Settings search and the command palette. Mount only matching sections.
use super::{Page::*, *};

struct Topic {
    page: Page,
    title: &'static str,
    terms: &'static str,
    render: fn(Ui) -> View,
}

const fn topic(
    page: Page,
    title: &'static str,
    terms: &'static str,
    render: fn(Ui) -> View,
) -> Topic {
    Topic {
        page,
        title,
        terms,
        render,
    }
}

const TOPICS: &[Topic] = &[
    topic(
        General,
        "Startup and configuration",
        "app version copy path folder reload login launch start hidden background global shortcut tray menu bar server",
        general,
    ),
    topic(
        Integrations,
        "Coding Agents",
        "integrate with available agents claude code codex opencode pi agent behavior skill guide startup hooks let agents name sessions setup remove preview",
        agents::page,
    ),
    topic(
        Notifications,
        "Activity",
        "program position priority session show tabs idle reports terminal messages working blocked paused errors done tasks background alerts request attention badge dock icon play sounds volume",
        notifications,
    ),
    topic(
        Notifications,
        "System Notifications",
        "macos notification center show system notifications banners terminal notifications messages OSC 9 777 preview privacy permissions",
        system_notifications,
    ),
    topic(
        Server,
        "Local server",
        "installed version api start stop restart running sessions refresh status copy rex ssh address phone socket",
        server,
    ),
    topic(
        Interface,
        "Appearance",
        "system light dark color scheme",
        scheme,
    ),
    topic(
        Interface,
        "Window",
        "interface style materials glass classic window transparency background blur",
        materials,
    ),
    topic(
        Interface,
        "Toolbar",
        "layout tab position top left right hover always hidden numbered tabs show terminal dimensions working directories sidebar text size width",
        toolbar,
    ),
    topic(
        Interface,
        "Panes",
        "style density compact comfortable pane headers hover hidden horizontal vertical padding",
        panes,
    ),
    topic(
        Interface,
        "Splits & focus",
        "autobalance balance panes on split and close focus follows mouse",
        splits_focus,
    ),
    topic(
        Interface,
        "Active panes",
        "highlight active pane edges border color opacity animate fade",
        active_panes,
    ),
    topic(
        Interface,
        "Animation",
        "animation style snappy natural off reduce motion",
        animation,
    ),
    topic(
        Interface,
        "Inactive panes",
        "dim inactive content surface opacity",
        inactive_panes,
    ),
    topic(
        Interface,
        "Padding",
        "fill with program colors include pane header",
        padding,
    ),
    topic(
        Interface,
        "Keyboard and Trackpad",
        "vim motions list search fields use gestures pinch zoom show hide sidebar option swipe",
        keyboard_and_trackpad,
    ),
    topic(
        Interface,
        "Floating panes",
        "minimized windows corner position",
        floating_panes,
    ),
    topic(
        Interface,
        "Tabs and icons",
        "show tab icons sidebar top fill tab bar equally available space use color shell icon theme accent",
        tab_style,
    ),
    topic(
        Interface,
        "Closing tabs",
        "closing last tab keep session close pane undo close time limit reopen",
        closing,
    ),
    topic(
        Interface,
        "Quick Terminal",
        "window global shortcut host hide when focus is lost pin edge top left bottom right screen display width height appearance style match workspace custom toolbar pane compact comfortable transparency material classic glass",
        quick,
    ),
    topic(
        Themes,
        "Color themes",
        "light dark mode palette extended tint match interface import ghostty iterm walh toml picker custom new theme edit duplicate copy live preview ansi background foreground cursor selection",
        themes,
    ),
    topic(
        Terminal,
        "Typography",
        "change font family size monospaced fallback line height spacing",
        typography,
    ),
    topic(
        Terminal,
        "Cursor",
        "style shape block bar underline blink interval speed override program force",
        cursor,
    ),
    topic(Terminal, "Selection", "copy on select clipboard", selection),
    topic(
        Terminal,
        "Cursor appearance",
        "adjust thickness rounded corners",
        cursor_appearance,
    ),
    topic(
        Terminal,
        "Text and color",
        "bold bright colors render italic improve text contrast force theme palette",
        text_and_color,
    ),
    topic(
        Terminal,
        "Keyboard",
        "show key sequence hints option alt special characters",
        keyboard,
    ),
    topic(
        Terminal,
        "Integrated path browser",
        "show recently used paths remember history files folder directory",
        integrated_path_browser,
    ),
    topic(
        Terminal,
        "Titles",
        "prefer generated titles foreground program shell",
        titles,
    ),
    topic(
        Terminal,
        "New Sessions",
        "local shell launch default folder directory path startup command executable arguments",
        local_defaults,
    ),
    topic(
        Shortcuts,
        "Keyboard shortcuts",
        "bind keys edit filter remap reset defaults",
        shortcuts::page,
    ),
    topic(
        Hosts,
        "Remote Hosts",
        "ssh saved host add edit forget address connect disconnect reconnect phone show sessions from all hosts picker",
        hosts,
    ),
    topic(
        Hosts,
        "SSH agent",
        "system custom socket path keys identity authentication",
        ssh_agent,
    ),
];

fn topics(ui: Ui) -> impl Iterator<Item = &'static Topic> {
    TOPICS
        .iter()
        .filter(move |t| t.title != "Quick Terminal" || ui.app.is_some())
        .filter(|t| !matches!(t.title, "System Notifications" | "Window") || apple_keys())
        .filter(|t| cfg!(unix) || !matches!(t.title, "New Sessions" | "SSH agent"))
}

fn matching(ui: Ui, query: &str) -> impl Iterator<Item = &'static Topic> {
    let query = query.trim().to_lowercase();
    topics(ui).filter(move |t| {
        let text = format!("settings {} {} {}", t.page.label(), t.title, t.terms).to_lowercase();
        query.split_whitespace().all(|term| text.contains(term))
    })
}

pub(crate) fn matches(ui: Ui, query: &str) -> impl Iterator<Item = (Page, &'static str)> {
    matching(ui, query).map(|t| (t.page, t.title))
}

pub(super) fn body(ui: Ui, selected: Page, query: &str) -> View {
    let mut content = view().gap(px(15.));
    if query.trim().is_empty() {
        for topic in topics(ui).filter(|t| t.page == selected) {
            content = content.child((topic.render)(ui));
        }
        return content;
    }
    let mut matches = matching(ui, query).peekable();
    if matches.peek().is_none() {
        return content.child(hint("No matching settings. Try another word."));
    }
    let mut page = None;
    for topic in matches {
        if page != Some(topic.page) {
            page = Some(topic.page);
            content = content.child(
                text(topic.page.label())
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(paint(ACCENT)),
            );
        }
        content = content.child((topic.render)(ui));
    }
    content
}
