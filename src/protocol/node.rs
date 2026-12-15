use crate::keys::TermModes;
use crate::vt::capture::CaptureSpec;
use serde::{Deserialize, Serialize};

use super::PaneId;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeState {
    #[default]
    Running,
    Exited,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeInfo {
    pub name: String,
    pub id: PaneId,
    pub pid: Option<u32>,
    pub pty: bool,
    pub command: String,
    pub state: NodeState,
    pub exit_code: Option<i32>,
    pub cwd: Option<String>,
    /// Title set by the program via OSC 0/2.
    pub title: Option<String>,
    /// Name of the PTY foreground process (e.g. `claude` running inside `zsh`).
    pub foreground: Option<String>,
    /// Pid of the PTY foreground process group leader (absent from daemons that predate it).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub foreground_pid: Option<u32>,
    /// Device name of the pane's terminal without `/dev/`, e.g. `ttys004`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tty: Option<String>,
    pub started_ms: u64,
    pub last_output_ms: u64,
    /// Index of the window containing this pane, if it is laid out.
    pub window: Option<usize>,
    /// Input modes the program in a terminal pane has set (absent from daemons that predate it).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub modes: Option<TermModes>,
    /// The alternate screen is visible.
    #[serde(default)]
    pub alternate_screen: bool,
    /// Size (cols, rows) of a terminal pane's PTY (absent from daemons that predate it).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<(u16, u16)>,
    /// Size (cols, rows) the pane's retained output was replayed from before its last resize, when that
    /// differs from `size`: a fresh screen replays from it and resizes to `size` (absent from daemons that predate it).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resized_from: Option<(u16, u16)>,
    /// Offset in the pane's output where its last resize happened: output before it was written at `resized_from`, output after it at `size` (absent from daemons that predate it).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resized_at: Option<u64>,
    /// Column and row, zero-based, of a terminal pane's screen cursor (absent from daemons that predate it).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cursor: Option<(u16, u16)>,
    /// Scrollback lines a terminal pane's captures can reach (tmux `history_size`; absent from daemons that predate it).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub history_size: Option<usize>,
    /// Whether this pane is the marked pane in the session.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub marked: Option<bool>,
    /// Whether input to this pane is off (tmux `select-pane -d`): typed and sent keys are dropped.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input_off: Option<bool>,
}

impl NodeInfo {
    /// Running node with every optional field empty.
    pub fn new(name: String, pty: bool, command: String) -> Self {
        Self {
            name,
            pty,
            command,
            ..Self::default()
        }
    }

    pub fn is_running(&self) -> bool {
        self.state == NodeState::Running
    }

    pub fn pane_ref(&self) -> String {
        format!("%{}", self.id)
    }

    pub fn status_label(&self) -> String {
        match (self.state, self.exit_code) {
            (NodeState::Running, _) => "running".to_string(),
            (NodeState::Exited, Some(c)) => format!("exited ({})", c),
            (NodeState::Exited, None) => "exited".to_string(),
        }
    }
}

/// Content rendered by the client. These panes own a layout slot without
/// a child process, a PTY, or a stream of remote terminal bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DisplayPane {
    Welcome,
}

impl DisplayPane {
    /// Text fallback for clients without a walkthrough of their own.
    pub fn text(self) -> &'static str {
        match self {
            Self::Welcome => {
                "\r\n  Welcome to mpx\r\n\r\n  Open a new window to start a shell.\r\n\r\n  Terminal     Ctrl-b then c\r\n  Desktop      New window (+)\r\n\r\n  Open the Rex client for setup steps.\r\n"
            }
        }
    }
}

/// Additional launch options for workspace panes. Initial keystrokes only
/// travel on the live connection and are never part of a stored launch.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PaneStartup {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme: Option<std::sync::Arc<crate::vt::Theme>>,
    pub display: Option<DisplayPane>,
    pub unset: Vec<String>,
    pub path_prepend: Vec<String>,
    pub size: Option<(u16, u16)>,
    pub cell: Option<(u16, u16)>,
    pub quick_exit_threshold_ms: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SpawnOpts {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub startup: Option<Box<PaneStartup>>,
    pub name: String,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub pty: bool,
    pub cwd: Option<String>,
    #[serde(default)]
    pub env: Vec<(String, String)>,
    /// Keep the pane on screen after exit; `None` uses the daemon config default.
    pub remain_on_exit: Option<bool>,
}

/// The pixel size and pane owner at the instant a viewer requested a
/// resize. The next viewer may take over before a subscriber reads it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResizeSource {
    pub cell: (u16, u16),
    pub owner: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "method", content = "params")]
pub enum NodeRequest {
    Spawn(SpawnOpts),
    List,
    /// Read output. `since` is an absolute byte offset returned as `next` by a previous call; `until`
    /// instead reads the bytes before an offset (`next` is that offset).
    /// `plain` renders PTY scrollback as text (or strips escapes from a `since` delta).
    Logs {
        name: String,
        tail: Option<usize>,
        #[serde(default)]
        plain: bool,
        since: Option<u64>,
        until: Option<u64>,
    },
    /// Text to stdin.
    Send {
        name: String,
        data: String,
    },
    /// Terminal reports such as X10 mouse events can contain non-UTF-8
    /// bytes. Keep text on the compact string representation above.
    SendBytes {
        name: String,
        data: Vec<u8>,
    },
    /// Resolve physical keyboard events at the pane, against the input
    /// modes selected by the foreground application.
    SendPhysical {
        name: String,
        event: crate::keys::PhysicalInput,
    },
    /// tmux key names (`Enter`, `C-c`, `S-Tab`, `M-x`, `F5`); `literal` sends them as text.
    SendKeys {
        name: String,
        keys: Vec<String>,
        #[serde(default)]
        literal: bool,
    },
    /// Paste text (bracketed when the program enabled ?2004); `submit` presses Enter afterwards.
    Paste {
        name: String,
        text: String,
        #[serde(default)]
        submit: bool,
    },
    Kill {
        name: String,
    },
    Wait {
        name: String,
        condition: WaitCondition,
        timeout_ms: Option<u64>,
    },

    Screen {
        name: String,
    },
    /// The pane's live screen as the escape sequences that rebuild it, with the stream offset it
    /// is current to.
    Keyframe {
        name: String,
    },
    /// A Ghostty v1 checkpoint, with the size of one terminal cell in pixels.
    TerminalSnapshot {
        name: String,
        cell: (u16, u16),
    },
    Terminal {
        name: String,
        op: TerminalOp,
    },
    Status {
        name: String,
    },
    Cwd {
        name: String,
    },
    /// Captures a pane's screen and history as text (`capture-pane`).
    Capture {
        name: String,
        spec: CaptureSpec,
    },
    /// Resize the PTY of a pane (client viewport change).
    Resize {
        name: String,
        cols: u16,
        rows: u16,
        /// An ordinary grid resize keeps the last known cell dimensions.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source: Option<ResizeSource>,
    },
    /// Restarts a pane's process in place (tmux `respawn-pane`): the pane keeps its name and
    /// layout slot. `kill` stops a running process first. `cwd` and `command` (program, then its
    /// arguments) replace the pane's own for this and later respawns.
    Respawn {
        name: String,
        #[serde(default)]
        kill: bool,
        cwd: Option<String>,
        command: Option<Vec<String>>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WaitCondition {
    /// Process exit.
    Exit,
    /// No output for `quiet_ms` milliseconds.
    Idle { quiet_ms: u64 },
    /// Regex matched against plain text (current screen plus output produced after the request).
    Match { pattern: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WaitOutcome {
    /// False when the timeout elapsed first.
    pub satisfied: bool,
    pub exit_code: Option<i32>,
    pub matched: Option<String>,
}

/// Coordinates of a pane's replay buffer at a single actor turn.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct TerminalPosition {
    /// Unique within this daemon, including respawns of the same pane.
    pub generation: u64,
    pub oldest: u64,
    pub next: u64,
    pub size: (u16, u16),
    pub resized_at: Option<u64>,
    #[serde(default)]
    pub boundary: crate::vt::continuation::Boundary,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum TerminalOp {
    Theme(std::sync::Arc<serde_json::Value>),
    Position,
    Format(crate::rex::format::Capture),
    Modes,
    InputMode,
    Title,
    Pwd,
    ProgramStatus,
    ProgramResume,
    ClipboardRead {
        id: Option<u64>,
        offset: usize,
        max: usize,
    },
    Clear,
    Reset,
    Selection(crate::rex::input::Selection),
}
