//! Panes. Each pane is an actor (`pane`) that owns its process handle, output buffer, screen,
//! agent state, subscribers and waiters. PTY and pipe drivers forward output and exits to
//! the actor. Linux and macOS use nonblocking PTYs on the existing event loop.
pub mod actor;
#[cfg(unix)]
pub(crate) mod direct_render;
pub mod input_gate;
pub mod pacing;
pub mod pane;
pub mod process;
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub mod pty;
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[path = "pty/unix.rs"]
pub mod pty;
#[cfg(unix)]
pub(crate) mod render_terminal;
pub mod sink;
pub mod task;
pub mod waits;

use std::time::{SystemTime, UNIX_EPOCH};
use thiserror::Error;

use crate::protocol::PaneId;

#[derive(Error, Debug)]
pub enum NodeError {
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Process not running")]
    NotRunning,
    #[error("Failed to write to stdin: {0}")]
    StdinFailed(String),
    #[error("Internal error: {0}")]
    Internal(String),
}

/// The waiter owns the child and reaps it. Subsequent stop requests are harmless.
fn request_stop(kill: &std::sync::Mutex<Option<tokio::sync::oneshot::Sender<()>>>) {
    if let Some(tx) = kill.lock().unwrap_or_else(|e| e.into_inner()).take() {
        let _ = tx.send(());
    }
}

/// Everything needed to start a node process.
#[derive(Debug, Clone)]
pub struct SpawnSpec {
    pub name: String,
    pub id: PaneId,
    pub command: String,
    pub args: Vec<String>,
    pub cwd: Option<String>,
    /// Extra environment, applied after the terminal defaults.
    pub env: Vec<(String, String)>,
    /// Inherited variables the child must not see; applied before `env`, so `env` wins.
    pub env_remove: Vec<String>,
    /// TERM exported to the child (tmux `default-terminal`).
    pub term: String,
    /// Scrollback lines a pane keeps for captures (tmux `history-limit`).
    pub scrollback: usize,
    /// Output the pane shows before its process writes: scrollback restored from a snapshot.
    pub restored: Vec<u8>,
    /// The pane's size (cols, rows) in its window's layout: the terminal starts at it, so the
    /// program never draws for a size it is about to leave.
    pub size: (u16, u16),
    /// Physical cell size when the display supplies pixel measurements.
    pub cell: Option<(u16, u16)>,
}

/// Resolves at `at`, or never without a deadline: a `select!` arm for an optional timer.
pub async fn sleep_until_opt(at: Option<tokio::time::Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// The process of a pane, as seen by its actor. Output and exit arrive through the pane mailbox.
pub trait Process: Send {
    fn pid(&self) -> Option<u32>;

    fn send_input(&self, data: &[u8]) -> Result<(), NodeError>;

    fn kill(&self) -> Result<(), NodeError>;
}
