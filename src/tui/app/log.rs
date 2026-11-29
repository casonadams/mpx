//! What the app writes to the session's log: steps slow enough to notice and recoveries from
//! missed output.
use std::time::Duration;

use tracing::Level;

use super::state::App;
use crate::stall::record_if_slow;

/// Target of the TUI's lines in the session log.
pub const LOG_TARGET: &str = "mpx::tui";

/// Why the attached TUI stopped, for the session log.
#[derive(Debug)]
pub enum ExitReason {
    /// The user detached, or the session ended.
    Left,
    /// Every pane is gone and none is left to show.
    NothingLeft,
    /// The terminal's input ended: its connection or window is gone.
    InputClosed,
    /// Writing to the terminal failed: its connection or window is gone.
    TerminalGone(std::io::Error),
    /// The process was asked to stop, named by its signal.
    Signal(&'static str),
}

impl ExitReason {
    /// The log level the exit is worth: a client the terminal took away is a warning.
    pub fn level(&self) -> Level {
        match self {
            Self::Left | Self::NothingLeft => Level::INFO,
            _ => Level::WARN,
        }
    }
}

impl std::fmt::Display for ExitReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Left => write!(f, "detached"),
            Self::NothingLeft => write!(f, "no panes left to show"),
            Self::InputClosed => write!(f, "terminal input ended (connection or window gone)"),
            Self::TerminalGone(e) => write!(f, "writing to the terminal failed: {e}"),
            Self::Signal(name) => write!(f, "stopped by {name}"),
        }
    }
}

/// The line the TUI logs on attach, describing what it runs in.
pub fn attach_summary(
    version: &str,
    term_program: Option<&str>,
    term: Option<&str>,
    size: (u16, u16),
    windows: usize,
    panes: usize,
) -> String {
    format!(
        "attached: mpx {version}, terminal {} (TERM={}), {}x{}, {windows} windows, {panes} panes",
        term_program.unwrap_or("unknown"),
        term.unwrap_or("unset"),
        size.0,
        size.1,
    )
}

impl App {
    /// Appends `message` to the session log at `level`.
    pub fn log_event(&mut self, level: Level, message: &str) {
        let result = match &self.log {
            Some(log) => log.append(level, LOG_TARGET, message),
            None => return,
        };
        self.give_up_log_on(result);
    }

    /// Logs `what` when it took `took` or longer than `stall::SLOW_STEP`.
    pub fn log_if_slow(&mut self, what: &str, took: Duration) {
        let result = match &self.log {
            Some(log) => record_if_slow(log, LOG_TARGET, what, took),
            None => return,
        };
        self.give_up_log_on(result);
    }

    /// A log that cannot be written is reported once on the status row and then given up.
    fn give_up_log_on(&mut self, result: std::io::Result<()>) {
        if let Err(e) = result {
            self.log = None;
            self.say(format!("session log: {e}"));
        }
    }
}
