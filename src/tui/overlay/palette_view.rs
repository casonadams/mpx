//! Unified command palette: tabbed modal with instant fuzzy search across
//! commands, agents, sessions/panes, and help.
use std::io::{self, Write};

use crate::keys::{KeyCode, KeyEvent, KeyModifiers};

use crate::command::{Command, PaletteTab, PaneCommand, SessionCommand, WindowCommand};
use crate::layout::Rect;
use crate::tui::canvas::BoxRows;
use crate::tui::overlay::nav::{ListState, fuzzy_match, has_ctrl};
use crate::tui::overlay::tree_view::{
    TreePane, TreeSession, TreeWindow, load_session, load_sessions,
};
use crate::tui::overlay::widgets::{self, Span, Tone, fit, write_span_row};
use crate::tui::overlay::{HelpEntry, OverlayAction, OverlayCtx};
use crate::tui::prompt::PromptState;

#[cfg(unix)]
const HINTS: &str = "◄ ►/Tab: tabs  ▲ ▼: move  Enter: run  Ctrl-g: hosts  Esc: close";
#[cfg(not(unix))]
const HINTS: &str = "◄ ►/Tab: tabs  ▲ ▼/C-n/p: move  Enter: run  Esc: close";
/// Widest title column and shortcut column of a row; longer ones are cut with `…`.
const MAX_LABEL_WIDTH: usize = 30;
const MAX_SHORTCUT_WIDTH: usize = 16;

struct BuiltinEntry {
    cmd: &'static str,
    title: &'static str,
    shortcut: &'static str,
    desc: &'static str,
    command: Command,
}

static BUILTIN_ENTRIES: std::sync::LazyLock<Vec<BuiltinEntry>> = std::sync::LazyLock::new(|| {
    BUILTIN_COMMANDS
        .iter()
        .filter_map(|&(cmd, title, shortcut, desc)| {
            crate::command::parse(cmd).ok().map(|command| BuiltinEntry {
                cmd,
                title,
                shortcut,
                desc,
                command,
            })
        })
        .collect()
});

// One row per line: rustfmt would wrap each tuple over six lines.
#[rustfmt::skip]
pub const BUILTIN_COMMANDS: &[(&str, &str, &str, &str)] = &[
    ("new-window", "New Window", "c", "Create a new window in the active session"),
    ("split-window", "Split Horizontal", "\" or -", "Split the active pane horizontally"),
    ("split-window -h", "Split Vertical", "% or |", "Split the active pane vertically"),
    ("next-window", "Next Window", "n", "Select the next window"),
    ("previous-window", "Previous Window", "p", "Select the previous window"),
    ("last-window", "Last Window", "^", "Select the last active window"),
    ("select-pane -L", "Focus Left", "h / Left", "Move focus to the left pane"),
    ("select-pane -D", "Focus Down", "j / Down", "Move focus to the pane below"),
    ("select-pane -U", "Focus Up", "k / Up", "Move focus to the pane above"),
    ("select-pane -R", "Focus Right", "l / Right", "Move focus to the right pane"),
    ("next-pane", "Next Pane", "o / Tab", "Move focus to the next pane"),
    ("last-pane", "Last Pane", ";", "Move focus to the last active pane"),
    ("resize-pane -Z", "Toggle Zoom", "z", "Zoom or unzoom the active pane"),
    ("kill-pane", "Kill Pane", "x", "Close the active pane"),
    ("kill-window", "Kill Window", "&", "Close the active window and all its panes"),
    ("select-pane -m", "Mark Pane", "m", "Toggle the marked flag on the active pane"),
    ("select-pane -M", "Clear Mark", "M", "Clear the marked pane"),
    ("break-pane", "Break Pane", "!", "Break the active pane into a new window"),
    ("swap-pane", "Swap With Marked", "", "Swap active pane with the marked pane"),
    ("swap-pane -U", "Swap Pane Up", "{", "Swap active pane with the previous one"),
    ("swap-pane -D", "Swap Pane Down", "}", "Swap active pane with the next one"),
    ("next-layout", "Next Layout", "Space", "Cycle to the next layout arrangement"),
    ("select-layout -E", "Spread Layout Evenly", "E", "Evenly spread out all pane dimensions"),
    ("rotate-window", "Rotate Panes", "C-o", "Move every pane to the next position in the window"),
    ("rotate-window -D", "Rotate Panes Back", "M-o", "Move every pane to the previous position"),
    ("display-panes", "Show Pane Numbers", "q", "Show pane numbers; a digit selects that pane"),
    ("clock-mode", "Clock", "t", "Show a big clock in the active pane"),
    ("show-messages", "Message Log", "~", "Show the status messages shown so far"),
    ("list-buffers", "List Paste Buffers", "#", "List the session's paste buffers"),
    ("choose-buffer", "Choose Paste Buffer", "=", "Pick a paste buffer to paste or delete"),
    ("display-message", "Describe Pane", "i", "Show the session, window and pane in the status row"),
    ("suspend-client", "Suspend Client", "C-z", "Suspend mpx and return to the shell"),
    ("copy-mode -u", "Scrollback Page Up", "PageUp", "Enter copy mode one page up"),
    ("next-window -a", "Next Window With Alert", "M-n", "Select the next window with activity or a bell"),
    ("previous-window -a", "Previous Window With Alert", "M-p", "Select the previous window with activity or a bell"),
    ("copy-mode", "Copy / Scrollback Mode", "[", "Enter scrollback history and copy mode"),
    ("detach-client", "Detach Session", "d", "Detach the current client from the session"),
    ("next-session", "Next Session", ")", "Switch to the next active session"),
    ("prev-session", "Previous Session", "(", "Switch to the previous active session"),
    ("rename-session", "Rename Session", "$", "Rename the current session"),
    ("rename-window", "Rename Window", ",", "Rename the active window"),
    ("palette sessions", "Window / Session Tree", "s / w", "Open the sessions and panes palette tab"),
    ("palette help", "Keymap Help", "?", "Open the key bindings help palette tab"),
    ("choose-tree", "Window Tree (Deep)", "", "Open the classic sessions, windows, and panes tree"),
    ("list-keys", "Keymap Help (Deep)", "", "Open the classic key bindings cheat sheet"),
    ("command-prompt", "Command Prompt", ":", "Open the command prompt"),
    ("reload-config", "Reload Config", "r", "Re-read the config file without restarting"),
];

#[derive(Debug, Clone, PartialEq)]
pub struct PaletteItem {
    pub title: String,
    pub subtitle: String,
    pub shortcut: Option<String>,
    pub badge: Option<Span>,
    pub actions: Vec<Command>,
}

pub struct PaletteView {
    pub tab: PaletteTab,
    pub prompt: PromptState,
    pub list: ListState,
    pub help_entries: Vec<HelpEntry>,
    pub current_session: String,
    pub sessions: Vec<TreeSession>,
    pub cached_items: Vec<PaletteItem>,
    pub initial_loaded: bool,
}

impl PaletteTab {
    pub fn next(self) -> Self {
        match self {
            Self::Commands => Self::Sessions,
            Self::Sessions => Self::Help,
            Self::Help => Self::Commands,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            Self::Commands => Self::Help,
            Self::Sessions => Self::Commands,
            Self::Help => Self::Sessions,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Commands => "Commands",
            Self::Sessions => "Sessions & Panes",
            Self::Help => "Help",
        }
    }
}

impl PaletteView {
    pub fn new(tab: PaletteTab, help_entries: Vec<HelpEntry>, current_session: &str) -> Self {
        let mut view = Self {
            tab,
            prompt: PromptState::default(),
            list: ListState::default(),
            help_entries,
            current_session: current_session.to_string(),
            sessions: Vec::new(),
            cached_items: Vec::new(),
            initial_loaded: false,
        };
        view.rebuild_items();
        view
    }

    /// The view with `query` typed into its filter prompt.
    pub fn with_query(mut self, query: &str) -> Self {
        for c in query.chars() {
            self.prompt.insert(c);
        }
        self.rebuild_items();
        self
    }

    pub fn rebuild_items(&mut self) {
        self.cached_items = self.compute_items();
    }

    /// Reloads the sessions: once when the palette opens, then only while the sessions tab, the one
    /// that lists them, is shown.
    pub async fn refresh(&mut self, ctx: &mut OverlayCtx<'_>) {
        if self.initial_loaded && self.tab != PaletteTab::Sessions {
            return;
        }
        let mut sessions = match ctx.remote_endpoint {
            Some(endpoint) => load_session(endpoint).await.into_iter().collect(),
            None => load_sessions(ctx.socket_dir).await,
        };
        sessions.sort_by_key(|s| s.name != self.current_session);
        self.sessions = sessions;
        self.initial_loaded = true;
        self.rebuild_items();
    }

    pub async fn follow_selection(&mut self) {}

    pub fn current_items(&self) -> Vec<PaletteItem> {
        if self.cached_items.is_empty() && self.prompt.text().is_empty() {
            self.compute_items()
        } else {
            self.cached_items.clone()
        }
    }

    fn compute_items(&self) -> Vec<PaletteItem> {
        let query = self.prompt.text();
        match self.tab {
            PaletteTab::Commands => self.command_items(&query),
            PaletteTab::Sessions => self.session_items(&query),
            PaletteTab::Help => self.help_items(&query),
        }
    }

    fn command_items(&self, query: &str) -> Vec<PaletteItem> {
        let mut items = Vec::new();

        // If user typed an explicit raw command (e.g. starting with ':' or arbitrary valid command)
        let trimmed = query.trim_start_matches(':').trim();
        if !trimmed.is_empty()
            && let Ok(cmd) = crate::command::parse(trimmed)
            && !BUILTIN_COMMANDS.iter().any(|(cmd, ..)| *cmd == trimmed)
        {
            items.push(PaletteItem {
                title: format!("Run: {trimmed}"),
                subtitle: format!("Execute '{trimmed}'"),
                shortcut: None,
                badge: Some(Span::bold("EXEC", Tone::Accent)),
                actions: vec![cmd],
            });
        }

        for b in BUILTIN_ENTRIES.iter() {
            if query.is_empty()
                || fuzzy_match(query, b.title)
                || fuzzy_match(query, b.cmd)
                || fuzzy_match(query, b.desc)
                || fuzzy_match(query, b.shortcut)
            {
                items.push(PaletteItem {
                    title: b.title.to_string(),
                    subtitle: b.desc.to_string(),
                    shortcut: Some(b.shortcut.to_string()),
                    badge: None,
                    actions: vec![b.command.clone()],
                });
            }
        }

        items
    }

    fn session_items(&self, query: &str) -> Vec<PaletteItem> {
        let mut items = Vec::new();
        for session in &self.sessions {
            self.collect_session_items(session, query, &mut items);
        }
        items
    }

    fn collect_session_items(
        &self,
        session: &TreeSession,
        query: &str,
        items: &mut Vec<PaletteItem>,
    ) {
        for window in &session.windows {
            self.collect_window_item(session, window, query, items);
        }
    }

    fn collect_window_item(
        &self,
        session: &TreeSession,
        window: &TreeWindow,
        query: &str,
        items: &mut Vec<PaletteItem>,
    ) {
        let win_title = format!("{}: {}:{}", session.name, window.index, window.name);
        if query.is_empty()
            || fuzzy_match(query, &session.name)
            || fuzzy_match(query, &window.name)
            || fuzzy_match(query, &win_title)
        {
            let actions = if session.name != self.current_session {
                vec![
                    Command::Session(SessionCommand::SwitchSession {
                        name: session.name.clone(),
                    }),
                    Command::Window(WindowCommand::SelectWindow {
                        index: window.index,
                    }),
                ]
            } else {
                vec![Command::Window(WindowCommand::SelectWindow {
                    index: window.index,
                })]
            };

            let badge = if window.active && session.name == self.current_session {
                Some(Span::toned("current", Tone::Active))
            } else if window.active {
                Some(Span::dim("active"))
            } else {
                None
            };

            let count = window.panes.len();
            items.push(PaletteItem {
                title: win_title,
                subtitle: format!("{count} pane{}", if count == 1 { "" } else { "s" }),
                shortcut: Some(format!("{}:{}", session.name, window.index)),
                badge,
                actions,
            });
        }

        if window.panes.len() > 1 {
            for pane in &window.panes {
                collect_pane_row(&session.name, &window.name, pane, query, items);
            }
        }
    }
}

fn collect_pane_row(
    sess: &str,
    win: &str,
    pane: &TreePane,
    query: &str,
    items: &mut Vec<PaletteItem>,
) {
    let pane_title = format!("{sess}:{win}.{} (%{})", pane.name, pane.id);
    if query.is_empty()
        || fuzzy_match(query, &pane.name)
        || fuzzy_match(query, &pane.program)
        || fuzzy_match(query, &pane_title)
    {
        let target = format!("{sess}:{}", pane.name);
        items.push(PaletteItem {
            title: format!("  └ {}", pane.name),
            subtitle: pane.program.clone(),
            shortcut: Some(format!("%{}", pane.id)),
            badge: None,
            actions: vec![Command::Pane(PaneCommand::SelectPane {
                target,
                keep_zoom: false,
            })],
        });
    }
}

impl PaletteView {
    fn help_items(&self, query: &str) -> Vec<PaletteItem> {
        let mut items = Vec::new();
        for entry in &self.help_entries {
            if query.is_empty()
                || fuzzy_match(query, &entry.key)
                || fuzzy_match(query, &entry.command)
            {
                let actions = crate::command::parse(&entry.command)
                    .map_or_else(|_| Vec::new(), |cmd| vec![cmd]);
                items.push(PaletteItem {
                    title: entry.key.clone(),
                    subtitle: entry.command.clone(),
                    shortcut: None,
                    badge: None,
                    actions,
                });
            }
        }
        items
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> OverlayAction {
        if let Some(action) = self.handle_nav_key(key) {
            return action;
        }

        if self.handle_edit_key(key) {
            self.list.cursor = 0;
            self.rebuild_items();
        }

        OverlayAction::None
    }

    fn handle_nav_key(&mut self, key: KeyEvent) -> Option<OverlayAction> {
        let is_alt = key.modifiers.contains(KeyModifiers::ALT);
        #[cfg(unix)]
        if key.code == KeyCode::Char('g') && has_ctrl(key) {
            return Some(OverlayAction::Hosts);
        }
        if key.code == KeyCode::Esc || (key.code == KeyCode::Char('c') && has_ctrl(key)) {
            return Some(OverlayAction::Close);
        }
        if key.code == KeyCode::Enter {
            let action = self
                .cached_items
                .get(self.list.cursor)
                .filter(|item| !item.actions.is_empty())
                .map_or(OverlayAction::Close, |item| {
                    OverlayAction::Run(item.actions.clone())
                });
            return Some(action);
        }
        self.handle_direction_key(key, is_alt)
    }

    fn handle_direction_key(&mut self, key: KeyEvent, is_alt: bool) -> Option<OverlayAction> {
        let len = self.cached_items.len();
        match key.code {
            KeyCode::Down | KeyCode::Char('∆') => self.step_cursor(1, len),
            KeyCode::Char('n') if has_ctrl(key) => self.step_cursor(1, len),
            KeyCode::Char('j') if is_alt => self.step_cursor(1, len),

            KeyCode::Up | KeyCode::Char('˚') => self.step_cursor(-1, len),
            KeyCode::Char('p') if has_ctrl(key) => self.step_cursor(-1, len),
            KeyCode::Char('k') if is_alt => self.step_cursor(-1, len),

            KeyCode::Tab | KeyCode::Right => self.switch_tab(true),
            KeyCode::Char('l') if is_alt => self.switch_tab(true),

            KeyCode::BackTab | KeyCode::Left => self.switch_tab(false),
            KeyCode::Char('h') if is_alt => self.switch_tab(false),

            _ => None,
        }
    }

    fn step_cursor(&mut self, dir: i32, len: usize) -> Option<OverlayAction> {
        if dir > 0 {
            self.list.cursor = (self.list.cursor + 1).min(len.saturating_sub(1));
        } else {
            self.list.cursor = self.list.cursor.saturating_sub(1);
        }
        Some(OverlayAction::None)
    }

    fn switch_tab(&mut self, next: bool) -> Option<OverlayAction> {
        self.tab = if next {
            self.tab.next()
        } else {
            self.tab.prev()
        };
        self.list.cursor = 0;
        self.rebuild_items();
        Some(OverlayAction::None)
    }

    fn handle_edit_key(&mut self, key: KeyEvent) -> bool {
        match key.code {
            KeyCode::Backspace => {
                self.prompt.backspace();
                true
            }
            KeyCode::Char('w') if has_ctrl(key) => {
                self.prompt.delete_word();
                true
            }
            KeyCode::Char('u') if has_ctrl(key) => {
                self.prompt.clear();
                true
            }
            KeyCode::Char(c) if !has_ctrl(key) && !key.modifiers.contains(KeyModifiers::ALT) => {
                self.prompt.insert(c);
                true
            }
            _ => false,
        }
    }

    /// The palette's box: at most 86 by 26 cells, centered in `area`.
    pub fn box_area(area: Rect) -> Rect {
        let w = area.width.min(86);
        let h = area.height.min(26);
        let x = area.x + (area.width.saturating_sub(w)) / 2;
        let y = area.y + (area.height.saturating_sub(h)) / 2;
        Rect::new(x, y, w, h)
    }

    pub fn render<W: Write>(&self, out: &mut W, area: Rect) -> io::Result<()> {
        let mut cache = BoxRows::default();
        cache.begin(Self::box_area(area));
        self.render_cached(out, area, &mut cache)
    }

    pub(crate) fn render_cached<W: Write>(
        &self,
        out: &mut W,
        area: Rect,
        cache: &mut BoxRows,
    ) -> io::Result<()> {
        let area = Self::box_area(area);
        let body = widgets::inner(area);
        let width = usize::from(body.width);
        let show_items = body.height >= 4 && width >= 10;
        let tabs = show_items.then(|| self.tab_spans());
        let search = show_items.then(|| self.search_spans());
        let divider = show_items.then(|| [Span::dim("─".repeat(width))]);
        let computed;
        let items = if !show_items {
            &[][..]
        } else if self.cached_items.is_empty() && self.prompt.text().is_empty() {
            computed = self.compute_items();
            &computed
        } else {
            &self.cached_items
        };
        let range = self.list.window(
            self.list.cursor,
            items.len(),
            usize::from(body.height.saturating_sub(3)),
        );
        let (label, shortcut) = columns(items);
        widgets::paint_panel(out, cache, area, "mpx palette", HINTS, |out, row| {
            let spans = match row {
                0 => tabs.as_deref().unwrap_or_default(),
                1 => search.as_ref().map_or(&[][..], |spans| &spans[..]),
                2 => divider.as_ref().map_or(&[][..], |spans| &spans[..]),
                3 if show_items && items.is_empty() => {
                    return write_span_row(
                        out,
                        &[Span::dim("  No matching items found")],
                        false,
                        width,
                    );
                }
                _ if row - 3 < range.len() => {
                    let index = range.start + row - 3;
                    let selected = index == self.list.cursor;
                    let spans = item_spans(&items[index], selected, (label, shortcut), width);
                    return write_span_row(out, &spans, selected, width);
                }
                _ => &[],
            };
            write_span_row(out, spans, false, width)
        })
    }

    fn tab_spans(&self) -> Vec<Span> {
        let mut tab_spans = Vec::new();
        for t in [PaletteTab::Commands, PaletteTab::Sessions, PaletteTab::Help] {
            let count_label = match t {
                PaletteTab::Sessions if !self.sessions.is_empty() => {
                    format!(" ({})", self.sessions.len())
                }
                _ => String::new(),
            };
            let label = format!("{}{count_label}", t.label());
            if t == self.tab {
                tab_spans.push(Span::bold(format!("[ {label} ]"), Tone::Accent));
            } else {
                tab_spans.push(Span::dim(format!("  {label}  ")));
            }
            tab_spans.push(Span::plain(" "));
        }
        tab_spans
    }

    fn search_spans(&self) -> [Span; 3] {
        let search_text = self.prompt.text();
        [
            Span::bold(" > ", Tone::Accent),
            Span::plain(&search_text),
            Span::dim("_"),
        ]
    }
}

/// Widest title (with its badge) and widest `[shortcut]`, each capped, so rows line up in columns.
fn columns(items: &[PaletteItem]) -> (usize, usize) {
    let label = items
        .iter()
        .map(|i| lead_width(i) + i.title.chars().count())
        .max();
    let shortcut = items
        .iter()
        .filter_map(|i| i.shortcut.as_ref())
        .map(|sc| sc.chars().count() + 2)
        .max();
    (
        label.unwrap_or(0).min(MAX_LABEL_WIDTH),
        shortcut.unwrap_or(0).min(MAX_SHORTCUT_WIDTH),
    )
}

/// Width of the badge and the space after it; 0 without a badge.
fn lead_width(item: &PaletteItem) -> usize {
    item.badge
        .as_ref()
        .map_or(0, |b| b.text.chars().count() + 1)
}

fn item_spans(
    item: &PaletteItem,
    selected: bool,
    (label_w, shortcut_w): (usize, usize),
    width: usize,
) -> Vec<Span> {
    let mut row_spans = vec![if selected {
        Span::bold("▶ ", Tone::Accent)
    } else {
        Span::plain("  ")
    }];
    let lead = lead_width(item);
    if let Some(badge) = &item.badge {
        row_spans.push(badge.clone());
        row_spans.push(Span::plain(" "));
    }
    let title = fit(&item.title, label_w.saturating_sub(lead));
    row_spans.push(if selected {
        Span::bold(title, Tone::Accent)
    } else {
        Span::plain(title)
    });

    if shortcut_w > 0 {
        let shortcut = item
            .shortcut
            .as_ref()
            .map(|sc| format!("[{sc}]"))
            .unwrap_or_default();
        row_spans.push(Span::plain("  "));
        row_spans.push(Span::dim(fit(&shortcut, shortcut_w)));
    }
    if !item.subtitle.is_empty() {
        let separator = "  ·  ";
        let used: usize = row_spans.iter().map(|s| s.text.chars().count()).sum();
        let room = width.saturating_sub(used + separator.chars().count());
        let subtitle = if item.subtitle.chars().count() > room {
            fit(&item.subtitle, room)
        } else {
            item.subtitle.clone()
        };
        row_spans.push(Span::plain(separator));
        row_spans.push(Span::dim(subtitle));
    }
    row_spans
}
