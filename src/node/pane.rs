//! Public face of a pane: the handle that sessions hold and the messages its actor accepts.
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use tokio::sync::{mpsc, oneshot};

use super::actor::PaneActor;
use super::input_gate::InputGate;
use super::pacing::{Inflight, Pacing};
use super::pty::{PtyNode, PtyTerminal};
use super::sink::Sink;
use super::task::TaskNode;
use super::waits::Cond;
use super::{NodeError, Process, SpawnSpec};
use crate::buffer::{RingBuffer, lossy, strip_ansi};
use crate::keys::TermModes;
use crate::protocol::{NodeInfo, PaneId, ResizeSource, StreamEvent, WaitCondition, WaitOutcome};
use crate::vt::VtScreen;
use crate::vt::capture::CaptureSpec;

pub type Reply<T> = oneshot::Sender<T>;

/// A pane's newest retained output, from a line start, and the screen size (cols, rows) it was
/// written at: what a session snapshot saves as the pane's scrollback.
pub type SavedScrollback = (Vec<u8>, (u16, u16));

/// Builds input bytes from the pane's current terminal modes.
pub type InputBuild = Box<dyn FnOnce(&TermView) -> Vec<u8> + Send>;

pub struct TermView {
    pub pty: bool,
    pub modes: TermModes,
}

#[derive(Debug, Clone, Default)]
pub struct LogQuery {
    pub tail: Option<usize>,
    /// Render PTY output as plain text.
    pub plain: bool,
    /// Raw bytes from this absolute offset.
    pub since: Option<u64>,
    /// Raw bytes before this absolute offset, when set; `since` is then ignored.
    pub until: Option<u64>,
}

/// Text for `query` from a pane's retained output, plus the offset to pass as `since` next time.
/// `screen` is the pane's terminal, when it has one.
/// `scrollback` caps the history a plain render replays, in lines.
pub fn render_logs(
    ring: &RingBuffer,
    screen: Option<&VtScreen>,
    query: &LogQuery,
    scrollback: usize,
) -> (String, u64) {
    if let Some(until) = query.until {
        let text = lossy(ring.before(until));
        return (text, until);
    }
    match query.since {
        Some(offset) => {
            let (bytes, next) = ring.since(offset);
            let text = match screen {
                Some(_) if query.plain => strip_ansi(&bytes),
                _ => lossy(bytes),
            };
            (text, next)
        }
        None => {
            let rendered = screen.filter(|_| query.plain);
            (
                history_text(ring, rendered, query.tail, scrollback),
                ring.total_written(),
            )
        }
    }
}

fn history_text(
    ring: &RingBuffer,
    rendered: Option<&VtScreen>,
    tail: Option<usize>,
    scrollback: usize,
) -> String {
    match (rendered, tail) {
        (Some(vt), _) => {
            let grid = vt.grid();
            replay_text(ring.slices(), (grid.cols, grid.rows), tail, scrollback)
        }
        (None, Some(n)) => ring.tail_lines(n),
        (None, None) => ring.snapshot_str(),
    }
}

/// Retained output (as the ring's two slices) replayed into a fresh screen of `size` (cols, rows),
/// as plain text with scrollback of at most `scrollback` lines. The live screen keeps none, so
/// scrolled-off rows cost nothing at output rates; rendering them is paid only when a plain read
/// asks for them.
pub fn replay_text(
    output: (&[u8], &[u8]),
    size: (usize, usize),
    tail: Option<usize>,
    scrollback: usize,
) -> String {
    let mut screen = VtScreen::new(size.0, size.1);
    screen.grid_mut().set_history_limit(scrollback);
    screen.feed(output.0);
    screen.feed(output.1);
    screen.scrollback_text(tail)
}

/// Single replies read from the pane at one position in its output stream.
pub enum PaneQuery {
    Info {
        full: bool,
        reply: Reply<NodeInfo>,
    },
    Label(Reply<Option<String>>),
    Logs {
        query: LogQuery,
        reply: Reply<(String, u64)>,
    },
    Screen(Reply<String>),
    Keyframe(Reply<(String, u64, (u16, u16))>),
    TerminalSnapshot {
        cell: (u16, u16),
        reply: Reply<(Vec<u8>, crate::protocol::TerminalPosition)>,
    },
    Capture {
        spec: CaptureSpec,
        reply: Reply<String>,
    },
    /// `force` hands the output over even when too little arrived since the last save to be due.
    UnsavedScrollback {
        force: bool,
        reply: Reply<Option<SavedScrollback>>,
    },
    Cwd(Reply<Option<String>>),
}

/// Messages to a pane actor.
pub enum PaneMsg {
    /// Change the session receiving output and lifecycle events without
    /// disturbing the child, screen or the log.
    Move {
        id: PaneId,
        ctx: Box<PaneCtx>,
    },
    /// Output bytes from the PTY or task reader.
    Output(Vec<u8>),
    /// The child ended and its output drained.
    Exited(Option<i32>),
    Query(PaneQuery),
    Terminal {
        op: crate::protocol::TerminalOp,
        reply: Reply<crate::Response>,
    },
    Input {
        build: InputBuild,
        reply: Reply<Result<(), String>>,
    },
    Resize {
        cols: u16,
        rows: u16,
        source: Option<ResizeSource>,
        reply: Reply<Result<(), String>>,
    },
    #[cfg(unix)]
    DirectRender(Box<super::direct_render::DirectRender>, Reply<bool>),
    Kill {
        reply: Reply<()>,
    },
    Wait {
        cond: Cond,
        timeout: Option<Duration>,
        reply: Reply<WaitOutcome>,
    },
    Subscribe {
        since: Option<u64>,
        sink: Sink,
        reply: Reply<()>,
    },
}

impl PaneMsg {
    /// What the message asks of the pane, for the slow-step log.
    pub fn kind(&self) -> &'static str {
        match self {
            #[cfg(unix)]
            PaneMsg::DirectRender(..) => "attach terminal renderer",
            PaneMsg::Move { .. } => "move pane",
            PaneMsg::Output(_) => "parsing output",
            PaneMsg::Exited(_) => "handling its exit",
            PaneMsg::Terminal { .. } => "terminal control",
            PaneMsg::Query(query) => match query {
                PaneQuery::Info { .. } => "info",
                PaneQuery::Label(_) => "label",
                PaneQuery::Logs { .. } => "reading its log",
                PaneQuery::Screen(_) => "screen snapshot",
                PaneQuery::Keyframe(_) => "keyframe",
                PaneQuery::TerminalSnapshot { .. } => "terminal checkpoint",
                PaneQuery::Capture { .. } => "capture",
                PaneQuery::UnsavedScrollback { .. } => "handing out scrollback to save",
                PaneQuery::Cwd(_) => "working directory",
            },
            PaneMsg::Input { .. } => "input",
            PaneMsg::Resize { .. } => "resize",
            PaneMsg::Kill { .. } => "kill",
            PaneMsg::Wait { .. } => "wait",
            PaneMsg::Subscribe { .. } => "subscribe",
        }
    }
}

/// What a pane tells its session.
pub enum PaneNotice {
    /// An event for session-wide subscribers.
    Event(StreamEvent),
    /// The process ended. Sent before any waiter for the exit is resolved.
    Exited {
        name: String,
        id: PaneId,
        code: Option<i32>,
    },
}

/// Delivers pane notices to the owning session. Must not block.
pub type Notifier = Arc<dyn Fn(PaneNotice) + Send + Sync>;

/// What a pane needs from its session to start.
pub struct PaneCtx {
    pub notify: Notifier,
    /// Set while session-wide subscribers exist; events are relayed to the session only then.
    pub relay: Arc<AtomicBool>,
    /// Attached terminals' backlogs; the PTY reader waits while one is behind.
    pub pacing: Arc<Pacing>,
}

/// Cheap, cloneable reference to a pane actor.
#[derive(Clone)]
pub struct PaneHandle {
    name: Arc<str>,
    id: PaneId,
    pid: Option<u32>,
    pty: bool,
    tx: mpsc::UnboundedSender<PaneMsg>,
}

const GONE: &str = "Node is unavailable";

/// Sends the message `make` builds around a reply channel and waits for the answer; `gone` is
/// the error once the actor has stopped.
pub async fn ask_actor<M, T>(
    tx: &mpsc::UnboundedSender<M>,
    gone: &str,
    make: impl FnOnce(Reply<T>) -> M,
) -> Result<T, String> {
    let (reply, rx) = oneshot::channel();
    tx.send(make(reply)).map_err(|_| gone.to_string())?;
    rx.await.map_err(|_| gone.to_string())
}

impl PaneHandle {
    pub(crate) fn move_to(&mut self, id: PaneId, ctx: PaneCtx) {
        self.id = id;
        let _ = self.tx.send(PaneMsg::Move {
            id,
            ctx: Box::new(ctx),
        });
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn id(&self) -> PaneId {
        self.id
    }

    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    pub fn pty(&self) -> bool {
        self.pty
    }

    async fn ask<T>(&self, make: impl FnOnce(Reply<T>) -> PaneMsg) -> Result<T, String> {
        ask_actor(&self.tx, GONE, make).await
    }

    async fn query<T>(&self, make: impl FnOnce(Reply<T>) -> PaneQuery) -> Result<T, String> {
        self.ask(|reply| PaneMsg::Query(make(reply))).await
    }

    #[cfg(unix)]
    pub(crate) async fn direct_render(
        &self,
        renderer: super::direct_render::DirectRender,
    ) -> Result<bool, String> {
        self.ask(|reply| PaneMsg::DirectRender(Box::new(renderer), reply))
            .await
    }

    pub async fn info(&self, full: bool) -> Result<NodeInfo, String> {
        self.query(|reply| PaneQuery::Info { full, reply }).await
    }

    /// Automatic window label: the foreground process name.
    pub async fn label(&self) -> Result<Option<String>, String> {
        self.query(PaneQuery::Label).await
    }

    pub async fn logs(&self, query: LogQuery) -> Result<(String, u64), String> {
        self.query(|reply| PaneQuery::Logs { query, reply }).await
    }

    pub async fn screen(&self) -> Result<String, String> {
        self.query(PaneQuery::Screen).await
    }

    /// The live screen as sequences that rebuild it, the stream offset they are current to and the
    /// screen's size.
    pub async fn keyframe(&self) -> Result<(String, u64, (u16, u16)), String> {
        self.query(PaneQuery::Keyframe).await
    }

    pub async fn terminal_snapshot(
        &self,
        cell: (u16, u16),
    ) -> Result<(Vec<u8>, crate::protocol::TerminalPosition), String> {
        self.query(|reply| PaneQuery::TerminalSnapshot { cell, reply })
            .await
    }

    pub async fn terminal(&self, op: crate::protocol::TerminalOp) -> crate::Response {
        self.ask(|reply| PaneMsg::Terminal { op, reply })
            .await
            .unwrap_or_else(crate::Response::Error)
    }

    pub async fn capture(&self, spec: CaptureSpec) -> Result<String, String> {
        self.query(|reply| PaneQuery::Capture { spec, reply }).await
    }

    /// The newest output, from a line start, and the screen size (cols, rows), when the pane wrote
    /// output since the last call; `None` when it wrote none.
    pub async fn unsaved_scrollback(&self, force: bool) -> Result<Option<SavedScrollback>, String> {
        self.query(|reply| PaneQuery::UnsavedScrollback { force, reply })
            .await
    }

    pub async fn cwd(&self) -> Result<Option<String>, String> {
        self.query(PaneQuery::Cwd).await
    }

    pub async fn input(&self, build: InputBuild) -> Result<(), String> {
        self.ask(|reply| PaneMsg::Input { build, reply }).await?
    }

    pub async fn resize(
        &self,
        cols: u16,
        rows: u16,
        source: Option<ResizeSource>,
    ) -> Result<(), String> {
        self.ask(|reply| PaneMsg::Resize {
            cols,
            rows,
            source,
            reply,
        })
        .await?
    }

    /// Starts a kill. The receiver resolves once the process has exited (immediately if it had).
    pub fn request_kill(&self) -> oneshot::Receiver<()> {
        let (reply, rx) = oneshot::channel();
        let _ = self.tx.send(PaneMsg::Kill { reply });
        rx
    }

    pub async fn wait(
        &self,
        condition: WaitCondition,
        timeout: Option<Duration>,
    ) -> Result<WaitOutcome, String> {
        let cond = Cond::from_condition(condition)?;
        self.ask(|reply| PaneMsg::Wait {
            cond,
            timeout,
            reply,
        })
        .await
    }

    /// Registers `sink` for this pane's events. With `since`, output from that offset is queued
    /// first. Ordered with the pane's other messages, so the registration is atomic with output.
    pub fn attach(&self, since: Option<u64>, sink: Sink) {
        let (reply, _ack) = oneshot::channel();
        let _ = self.tx.send(PaneMsg::Subscribe { since, sink, reply });
    }
}

/// Starts a process and its pane actor.
pub fn spawn(spec: SpawnSpec, pty: bool, ctx: PaneCtx) -> Result<PaneHandle, NodeError> {
    spawn_with_theme(spec, pty, ctx, None)
}

pub(crate) fn spawn_with_theme(
    spec: SpawnSpec,
    pty: bool,
    ctx: PaneCtx,
    theme: Option<Arc<crate::vt::Theme>>,
) -> Result<PaneHandle, NodeError> {
    let (tx, rx) = mpsc::unbounded_channel();
    let inflight = Arc::new(Inflight::default());
    let (process, terminal): (Box<dyn Process>, Option<PtyTerminal>) = if pty {
        let node = PtyNode::spawn(
            &spec,
            tx.clone(),
            Arc::clone(&ctx.pacing),
            Arc::clone(&inflight),
        )?;
        let terminal = node.terminal();
        (Box::new(node), Some(terminal))
    } else {
        let node = TaskNode::spawn(
            &spec,
            tx.clone(),
            Arc::clone(&ctx.pacing),
            Arc::clone(&inflight),
        )?;
        (Box::new(node), None)
    };
    let handle = PaneHandle {
        name: Arc::from(spec.name.as_str()),
        id: spec.id,
        pid: process.pid(),
        pty,
        tx,
    };
    let gate = if pty {
        InputGate::for_pty()
    } else {
        InputGate::default()
    };
    let mut actor = PaneActor::new(&spec, process, terminal, ctx)
        .with_inflight(inflight)
        .with_input_gate(gate);
    // The first PTY read can already contain a color query.
    if let Some(theme) = theme {
        actor.set_theme(theme);
    }
    // Borrow the captured state across awaits so the task needs only one copy.
    tokio::spawn(async move { actor.run(rx).await });
    Ok(handle)
}

/// Register a display-only layout slot. Its content comes from this build,
/// not from a remote client, an executable, or a previous pane's scrollback.
pub fn display(
    mut spec: SpawnSpec,
    display: crate::protocol::DisplayPane,
    ctx: PaneCtx,
) -> PaneHandle {
    let (tx, rx) = mpsc::unbounded_channel();
    spec.restored = display.text().as_bytes().to_vec();
    spec.scrollback = 0;
    let mut actor = PaneActor::display(&spec, ctx);
    let handle = PaneHandle {
        name: Arc::from(spec.name.as_str()),
        id: spec.id,
        pid: None,
        pty: false,
        tx,
    };
    tokio::spawn(async move { actor.run(rx).await });
    handle
}
