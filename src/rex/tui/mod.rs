//! Server-backed TUI. Native, local-only attaches continue to use the
//! daemon's direct renderer. A remote pane can send VT bytes to this
//! screen model only, never terminal passthroughs or client commands.
mod dialogs;
mod input;
mod paint;
mod palette;
mod question;
mod run;
mod selection;

use super::{
    Error, Result,
    cli::Args,
    hosts::{Profile, Profiles},
    workspace::{Board, Command, Divider, FocusReport, Frame, KeyState, TerminalView},
};
use crate::{
    config::{Config, ModeKeys},
    keys::{KeyCode, KeyPolicy, KeySpec},
    layout::Rect,
    tui::{
        canvas::Canvas,
        copy::CopyState,
        keymap::{self, Keymap},
        render::{HostColors, PaneColors},
    },
    vt::VtScreen,
};
pub use run::{Console, run};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Idle,
    Checking,
    Available,
    Connecting,
    Online,
    Offline(String),
}

#[derive(Clone, Debug, Default)]
pub struct Peer {
    pub label: String,
    pub endpoints: Vec<String>,
    pub saved: bool,
    pub board: Board,
    pub phase: Phase,
    /// An explicit startup selector stays in force until it resolves or
    /// the user explicitly chooses to browse this host instead.
    pub preferred: Option<String>,
    pub retry: Option<super::remote::Reconnect>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub peer: String,
    pub label: String,
    pub session: Option<String>,
    pub window: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Prompt {
    Create(String),
    Workspace(std::sync::Arc<super::workspace::Form>),
    Address(Option<String>),
    Command,
    Forget(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mode {
    Picker,
    Palette(std::sync::Arc<[super::workspace::palette::Entry]>),
    Expired,
    Question,
    Links(std::sync::Arc<str>),
    Normal,
    Prefix,
    Copy,
    Help,
    Prompt(Prompt),
}

#[derive(Debug)]
pub enum Action {
    None,
    Quit,
    Discover,
    Reconnect(String),
    Select(Choice),
    Save(Option<String>, Profile),
    Forget(String),
    Send(String, Command),
    Write(String, String),
    Yank(String),
}

struct Surface {
    terminal: TerminalView,
    rect: Rect,
    stopped: bool,
    focus: FocusReport,
}

impl Surface {
    fn focus_changed(&mut self, session: &str, id: &str, active: bool) -> Option<Command> {
        let requested = !self.stopped && self.terminal.screen().modes().focus_events;
        self.focus.update(session, id, requested, active)
    }
}

pub struct App {
    pub mode: Mode,
    question: Option<(super::workspace::Question, super::workspace::Answers)>,
    pub peers: Vec<Peer>,
    pub current: String,
    pub notice: String,
    pub text: String,
    pub filter: String,
    pub searching: bool,
    pub index: usize,
    pub width: u16,
    pub height: u16,
    pub prefix: KeySpec,
    board: Board,
    shortcut: KeyState,
    policy: KeyPolicy,
    focus_events: bool,
    host_active: bool,
    /// Only keys sent to the currently focused pane may generate releases.
    held: HashSet<KeyCode>,
    panes: HashMap<String, Surface>,
    colors: PaneColors,
    canvas: Canvas,
    previous: String,
    drag: Option<(Divider, f32)>,
    last_resize: Option<(String, f32, std::time::Instant)>,
    copy: CopyState,
    last_copy: String,
    tables: Keymap,
    mode_keys: ModeKeys,
    wrap_search: bool,
    selecting: Option<(usize, usize)>,
}

impl App {
    pub fn new(config: &Config, profiles: Profiles, size: (u16, u16)) -> Result<Self> {
        let mut peers = vec![Peer {
            label: "Local".into(),
            ..Default::default()
        }];
        for p in profiles.available() {
            peers.push(Peer {
                label: p.label.clone(),
                endpoints: p.endpoints.clone(),
                saved: profiles.is_saved(&p.label),
                ..Default::default()
            })
        }
        let mut app = Self {
            mode: Mode::Picker,
            question: None,
            peers,
            current: "Local".into(),
            notice: String::new(),
            text: String::new(),
            filter: String::new(),
            searching: false,
            index: 0,
            width: 0,
            height: 0,
            prefix: KeySpec::parse(&config.prefix)?,
            board: Board::default(),
            shortcut: KeyState::default(),
            policy: KeyPolicy::of(config),
            focus_events: config.terminal.focus_events,
            host_active: true,
            held: HashSet::new(),
            panes: HashMap::new(),
            colors: PaneColors::new(&config.style, HostColors::default()),
            canvas: Canvas::default(),
            previous: String::new(),
            drag: None,
            last_resize: None,
            copy: CopyState::default(),
            last_copy: String::new(),
            tables: keymap::resolve(config)?,
            mode_keys: config.mode_keys,
            wrap_search: config.wrap_search,
            selecting: None,
        };
        app.resize(size);
        Ok(app)
    }

    pub fn peer(&self, label: &str) -> Option<&Peer> {
        self.peers.iter().find(|p| p.label == label)
    }

    pub fn choices(&self) -> Vec<Choice> {
        let mut result = Vec::new();
        let filter = self.filter.to_lowercase();
        for peer in &self.peers {
            let host = &peer.label;
            let matching = host.to_lowercase().contains(&filter);
            let mut entries = Vec::new();
            for s in &peer.board.sessions {
                let show = matching || s.label.to_lowercase().contains(&filter);
                if show {
                    entries.push(Choice {
                        peer: host.clone(),
                        label: s.label.clone(),
                        session: Some(s.id.clone()),
                        window: None,
                    });
                }
                if s.id == peer.board.identity.session {
                    for w in &peer.board.windows {
                        if show || w.label.to_lowercase().contains(&filter) {
                            entries.push(Choice {
                                peer: host.clone(),
                                label: w.label.clone(),
                                session: Some(s.id.clone()),
                                window: Some(w.id.clone()),
                            });
                        }
                    }
                }
            }
            if matching || !entries.is_empty() {
                result.push(Choice {
                    peer: host.clone(),
                    label: host.clone(),
                    session: None,
                    window: None,
                });
                result.extend(entries);
            }
        }
        result
    }

    pub fn board(&self) -> &Board {
        &self.board
    }

    pub fn online(&self) -> bool {
        self.peer(&self.current)
            .is_some_and(|p| p.phase == Phase::Online)
    }

    /// Leave a removed profile in the picker. A cached Local connection
    /// is not a selection and must never receive leftover input.
    fn unselect(&mut self) {
        self.current = "Local".into();
        self.mode = Mode::Picker;
        self.index = 0;
        self.searching = false;
        self.filter.clear();
        self.board = Board::default();
        self.shortcut = KeyState::default();
        self.held.clear();
        self.last_resize = None;
        self.selecting = None;
        self.drag = None;
        self.question = None;
        self.clear_panes();
    }

    fn clear_panes(&mut self) {
        self.copy = CopyState::default();
        self.last_copy.clear();
        self.panes.clear();
        self.previous.clear();
        self.notice.clear();
        self.canvas.invalidate();
    }

    pub fn view(&mut self, peer: &str, board: Board, activate: bool) -> bool {
        let Some(machine) = self.peers.iter_mut().find(|p| p.label == peer) else {
            return false;
        };
        machine.phase = Phase::Online;
        machine.preferred = None;
        machine.retry = None;
        machine.board = board.clone();
        // Browsing must never acquire size ownership, including on the
        // first host in the picker. Wait for an explicit selection.
        if !activate && (self.current != peer || self.board.identity.session.is_empty()) {
            return false;
        }
        if self.current != peer
            || !self.board.same_key_target(&board)
            || self.board.active != board.active
        {
            self.shortcut = KeyState::default();
            // Keep swallowing keystrokes intended for an open dialog.
            // Falling through to the new shell could execute the search.
            if matches!(
                self.mode,
                Mode::Palette(_) | Mode::Prompt(Prompt::Workspace(_) | Prompt::Command)
            ) {
                self.mode = Mode::Expired;
            }
        }
        let changed = self.current != peer
            || self.board.identity != board.identity
            || self.board.client != board.client;
        if changed
            || self.board.focused().map(|p| &p.item.id) != board.focused().map(|p| &p.item.id)
        {
            self.held.clear();
            self.last_resize = None;
            self.selecting = None;
            if matches!(self.mode, Mode::Copy | Mode::Links(_)) {
                self.mode = Mode::Normal;
            }
        }
        if changed {
            self.clear_panes();
        } else if self.board.active != board.active
            && board.windows.iter().any(|w| w.id == self.board.active)
        {
            self.previous = self.board.active.clone()
        }
        self.current = peer.into();
        if self.board.layers != board.layers
            || self
                .drag
                .as_ref()
                .is_some_and(|(d, _)| !board.dividers.contains(d))
        {
            self.drag = None;
        }
        self.board = board;
        if activate && self.mode != Mode::Expired {
            if self.mode == Mode::Question {
                self.close_question();
            } else {
                self.mode = Mode::Normal
            }
        }
        if self.board.identity.session.is_empty() && self.mode == Mode::Normal {
            self.mode = Mode::Picker
        }
        self.resize((self.width, self.height));
        true
    }

    pub fn resize(&mut self, size: (u16, u16)) {
        self.width = size.0.clamp(1, 1000);
        self.height = size.1.clamp(1, 1000);
        self.panes
            .retain(|k, _| self.board.panes.iter().any(|p| p.item.id == *k));
        for pane in &self.board.panes {
            let rect = region(pane.rect, self.width, self.height.saturating_sub(1));
            let surface = self
                .panes
                .entry(pane.item.id.clone())
                .or_insert_with(|| Surface {
                    terminal: TerminalView::new(rect.width, rect.height, TerminalView::SCROLLBACK),
                    rect,
                    stopped: false,
                    focus: FocusReport::default(),
                });
            if surface.rect != rect {
                if pane.focused {
                    self.selecting = None;
                }
                let grid = surface.terminal.screen().grid();
                let (cols, hist) = (grid.cols, grid.history_len());
                surface.terminal.fit(rect.width, rect.height);
                if pane.focused && self.mode == Mode::Copy {
                    let grid = surface.terminal.screen().grid();
                    selection::resized(&mut self.copy, &surface.terminal, hist, cols != grid.cols);
                }
                surface.rect = rect;
            }
        }
    }

    pub fn feed(&mut self, id: &str, bytes: &[u8]) {
        self.apply(id, Frame::Bytes(bytes::Bytes::copy_from_slice(bytes)));
    }

    pub fn apply(&mut self, id: &str, frame: Frame) {
        let Some(p) = self.panes.get_mut(id) else {
            return;
        };
        // Control can resume with the very same client and pane IDs.
        // Its fresh snapshot proves the replacement stream is ready.
        if matches!(frame, Frame::Snapshot(_)) {
            p.stopped = false;
        }
        if self.mode == Mode::Copy && self.board.focused().is_some_and(|b| b.item.id == id) {
            selection::update(&mut self.copy, &mut p.terminal, frame, &mut self.selecting);
        } else {
            p.terminal.apply(frame);
        }
    }

    pub fn screen(&self, id: &str) -> Option<(&VtScreen, Rect)> {
        self.panes.get(id).map(|p| (p.terminal.screen(), p.rect))
    }
}

/// Round shared edges only once. Leave one cell at interior right and
/// bottom edges for a divider, never an extra margin at the viewport edge.
pub fn region([x, y, w, h]: [f32; 4], width: u16, height: u16) -> Rect {
    let axis = |start: f32, len: f32, total: u16| {
        let scale = |v: f32| (v * total as f32).round().clamp(0., total as f32) as u16;
        let a = scale(start);
        let b = scale(start + len);
        (a, b.saturating_sub(a).saturating_sub(u16::from(b < total)))
    };
    let (x, w) = axis(x, w, width);
    let (y, h) = axis(y, h, height);
    Rect::new(x, y, w, h)
}
