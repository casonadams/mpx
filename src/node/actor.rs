//! The pane actor: sole owner of a pane's process handle, output, screen, subscribers
//! and waiters. Message handlers run synchronously without waiting on readers or the session.
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use tokio::sync::mpsc::UnboundedReceiver;
use tokio::time::Instant;

#[cfg(unix)]
use super::direct_render::DirectRender;
use super::input_gate::InputGate;
use super::pacing::{Inflight, Pacing};
use super::pane::{
    InputBuild, LogQuery, Notifier, PaneCtx, PaneMsg, PaneNotice, PaneQuery, Reply,
    SavedScrollback, TermView, render_logs,
};
use super::process::{self, foreground_name as fg_name};
use super::pty::PtyTerminal;
use super::sink::Sink;
use super::sleep_until_opt;
use super::waits::{self, Cond, Observed};
use super::{Process, SpawnSpec, now_ms};
use crate::buffer::{PlainStream, RING_CAPACITY, RingBuffer, Utf8Stream, lossy};
use crate::protocol::{
    NodeInfo, NodeState, PaneId, ResizeSource, Response, StreamEvent, TerminalOp, WaitOutcome,
};
use crate::rex::program::{Change, Records};
use crate::stall::{is_slow, warn_if_slow};
use crate::vt::capture::{CaptureSpec, capture_pane_text};
use crate::vt::continuation::Continuation;
use crate::vt::keyframe::keyframe;
use crate::vt::{Report, VtScreen};

mod replay;

const ATTACHED_OUTPUT_BUDGET: usize = 2 * 1024;

/// Saving rewrites the whole saved tail, so output must grow it by this fraction (1 in N) before a
/// save is due: a pane that prints steadily is not rewritten in full on every flush.
const SAVE_AFTER_GROWTH: u64 = 8;
/// How long output of any size may wait to be saved.
const SAVE_AFTER_MS: u64 = 30_000;

/// Whether `new_bytes` of output written `age_ms` ago since the last save are due to be saved,
/// when `saved_tail` bytes are what a save writes.
pub fn scrollback_save_due(new_bytes: u64, saved_tail: u64, age_ms: u64) -> bool {
    new_bytes >= saved_tail / SAVE_AFTER_GROWTH || age_ms >= SAVE_AFTER_MS
}

const PROBE_EVERY: Duration = Duration::from_millis(250);
const EXITED: &str = "Node has exited";
/// Most recent bytes of text a `Match` waiter searches, at least. The text is trimmed back to this
/// once it reaches twice as much, so the trimming moves memory once per this much output.
const MAX_MATCH_TEXT: usize = 256 * 1024;

struct Waiter {
    cond: Cond,
    /// Recent plain output since the request, independent of the live screen.
    text: String,
    /// Whether `text` changed since the last search.
    unsearched: bool,
    plain: PlainStream,
    deadline: Option<Instant>,
    reply: Option<Reply<WaitOutcome>>,
}

impl Waiter {
    fn feed(&mut self, bytes: &[u8]) {
        if matches!(self.cond, Cond::Match(_)) {
            self.plain.feed(bytes, &mut self.text);
            self.unsearched = true;
            if self.text.len() >= 2 * MAX_MATCH_TEXT {
                let len = self.text.len();
                let cut = (len - MAX_MATCH_TEXT..=len)
                    .find(|&i| self.text.is_char_boundary(i))
                    .unwrap_or(len);
                self.text.drain(..cut);
            }
        }
    }

    fn outcome<'a>(
        &mut self,
        obs: &Observed,
        screen: impl FnOnce() -> &'a str,
    ) -> Option<WaitOutcome> {
        if matches!(self.cond, Cond::Match(_)) {
            if !self.unsearched {
                return None;
            }
            self.unsearched = false;
            // A prompt may be completed in place, even across a wait
            // request. Keep the terminal's line breaks out of the byte
            // stream and look at the current display on a stream miss.
            if !self.text.is_empty()
                && let Some(found) = waits::satisfied(&self.cond, obs, &self.text)
            {
                return Some(found);
            }
            return waits::satisfied(&self.cond, obs, screen());
        }
        waits::satisfied(&self.cond, obs, &self.text)
    }
}

/// Retained output replayed into a screen with scrollback, and the offset it has consumed up to.
struct Replay {
    screen: VtScreen,
    fed: u64,
}

/// Facts about a pane's foreground process.
struct Probed {
    at: Instant,
    pid: Option<u32>,
    foreground: Option<String>,
    comm: Option<String>,
    cwd: Option<String>,
    tty: Option<String>,
}

pub struct PaneActor {
    /// Output chunks its reader handed over and this actor has yet to process.
    inflight: Arc<Inflight>,
    name: String,
    id: PaneId,
    pty: bool,
    command: String,
    pid: Option<u32>,
    spawn_cwd: Option<String>,
    started_ms: u64,
    generation: u64,
    process: Option<Box<dyn Process>>,
    /// Terminal control while a PTY process runs; `None` for task panes and after exit.
    terminal: Option<PtyTerminal>,
    /// Holds input until the pane's first output has been handled (see `InputGate`).
    input_gate: InputGate,
    ring: RingBuffer,
    /// Scrollback lines a plain capture keeps (tmux `history-limit`).
    scrollback: usize,
    screen: VtScreen,
    #[cfg(unix)]
    direct: Option<Box<DirectRender>>,
    program: Option<Box<Records>>,
    resume_due: Option<Instant>,
    resume_token: Option<String>,
    utf8: Utf8Stream,
    last_output_ms: u64,
    /// Size the retained output was last replayed from before a resize that changed the grid size.
    resized_from: Option<(usize, usize)>,
    /// Output offset where the last resize that changed the grid size happened: the retained output
    /// before it is replayed at `resized_from`, the output after it at the new size.
    resized_at: Option<u64>,
    /// The retained output replayed with scrollback; `None` until first needed and after a resize.
    replay: Option<Box<Replay>>,
    /// End offset and original height of each retained run between resizes.
    heights: Vec<(u64, usize)>,
    /// Output offset up to which the retained output was last handed out to be saved.
    saved_at: u64,
    /// When that happened.
    saved_ms: u64,
    probed: Option<Probed>,
    /// `None` while running, `Some(code)` once exited.
    exit: Option<Option<i32>>,
    notify: Notifier,
    /// Whether session-wide subscribers exist; output is relayed to the session only then.
    relay: Arc<AtomicBool>,
    pacing: Arc<Pacing>,
    subs: Vec<Sink>,
    waiters: Vec<Waiter>,
    kill_waiters: Vec<Reply<()>>,
}

impl PaneActor {
    pub fn new(
        spec: &SpawnSpec,
        process: Box<dyn Process>,
        terminal: Option<PtyTerminal>,
        ctx: PaneCtx,
    ) -> Self {
        Self::build(spec, Some(process), terminal, ctx)
    }

    pub(super) fn display(spec: &SpawnSpec, ctx: PaneCtx) -> Self {
        Self::build(spec, None, None, ctx)
    }

    fn build(
        spec: &SpawnSpec,
        process: Option<Box<dyn Process>>,
        terminal: Option<PtyTerminal>,
        ctx: PaneCtx,
    ) -> Self {
        let pty = terminal.is_some();
        let command = if spec.args.is_empty() {
            spec.command.clone()
        } else {
            format!("{} {}", spec.command, spec.args.join(" "))
        };
        static GENERATION: AtomicU64 = AtomicU64::new(1);
        let started_ms = now_ms();
        let mut ring = RingBuffer::for_scrollback(spec.scrollback);
        let mut screen = VtScreen::live(spec.size.0.max(1).into(), spec.size.1.max(1).into());
        screen.set_cell_size(spec.cell);
        ring.write(&spec.restored);
        screen.feed(&spec.restored);
        // Restored screen queries belonged to the previous process.
        let _ = screen.take_responses();
        if pty {
            screen.listen_reports()
        }
        Self {
            inflight: Arc::default(),
            name: spec.name.clone(),
            id: spec.id,
            pty,
            command,
            pid: process.as_ref().and_then(|p| p.pid()),
            spawn_cwd: spec.cwd.clone(),
            started_ms,
            generation: GENERATION.fetch_add(1, Ordering::Relaxed),
            process,
            terminal,
            input_gate: InputGate::default(),
            ring,
            scrollback: spec.scrollback,
            screen,
            program: None,
            resume_due: None,
            resume_token: spec
                .env
                .iter()
                .find(|(key, _)| key == "OSC7577_TOKEN")
                .map(|(_, v)| v.clone()),
            #[cfg(unix)]
            direct: None,
            utf8: Utf8Stream::default(),
            last_output_ms: started_ms,
            replay: None,
            heights: Vec::new(),
            saved_at: 0,
            saved_ms: started_ms,
            resized_from: None,
            resized_at: None,
            probed: None,
            exit: None,
            notify: ctx.notify,
            relay: ctx.relay,
            pacing: ctx.pacing,
            subs: Vec::new(),
            waiters: Vec::new(),
            kill_waiters: Vec::new(),
        }
    }

    pub(super) async fn run(&mut self, mut rx: UnboundedReceiver<PaneMsg>) {
        let mut output_bytes = 0;
        loop {
            let mut yield_for_output = false;
            let wake = self.next_wake();
            #[cfg(unix)]
            let wake = wake
                .into_iter()
                .chain(self.direct.as_deref().and_then(DirectRender::wake_at))
                .min();
            tokio::select! {
                msg = rx.recv() => match msg {
                    Some(msg) => {
                        let kind = msg.kind();
                        let attached = self.pacing.has_terminal();
                        if !attached {
                            output_bytes = 0;
                        } else if let PaneMsg::Output(bytes) = &msg {
                            output_bytes += bytes.len();
                        }
                        let started = Instant::now();
                        self.handle(msg);
                        let took = started.elapsed();
                        if is_slow(took) {
                            warn_if_slow(&format!("pane {} {kind}", self.name), took);
                        }
                        if attached {
                            let queued = !rx.is_empty();
                            yield_for_output = queued && output_bytes >= ATTACHED_OUTPUT_BUDGET;
                            if yield_for_output || !queued {
                                output_bytes = 0;
                            }
                        }
                    }
                    None => break,
                },
                () = sleep_until_opt(wake) => self.on_timer(Instant::now()),
                ready = async {
                    #[cfg(unix)]
                    return DirectRender::ready(self.direct.as_deref()).await;
                    #[cfg(not(unix))]
                    std::future::pending::<std::io::Result<()>>().await
                } => {
                    #[cfg(unix)]
                    {
                        let result = ready.and_then(|turn| self.direct.as_mut().unwrap().resume(&mut self.screen, turn));
                        self.check_direct(result);
                    }
                    #[cfg(not(unix))]
                    let _ = ready;
                },
            }
            #[cfg(unix)]
            self.flush_direct().await;
            if yield_for_output {
                tokio::task::yield_now().await;
            }
        }
    }

    /// Counts processed output off `inflight`, which the pane's reader waits on.
    pub fn with_inflight(mut self, inflight: Arc<Inflight>) -> Self {
        self.inflight = inflight;
        self
    }

    /// Holds input until the pane's first output has been handled, then writes it after that
    /// output's replies.
    pub fn with_input_gate(mut self, gate: InputGate) -> Self {
        self.input_gate = gate;
        self
    }

    pub fn handle(&mut self, msg: PaneMsg) {
        match msg {
            PaneMsg::Move { id, ctx } => self.moved(id, *ctx),
            PaneMsg::Output(bytes) => {
                self.on_output(&bytes);
                self.inflight.done();
            }
            PaneMsg::Exited(code) => self.on_exit(code),
            PaneMsg::Query(query) => self.query(query),
            PaneMsg::Terminal { op, reply } => {
                let _ = reply.send(self.terminal_op(op));
            }
            PaneMsg::Input { build, reply } => {
                let _ = reply.send(self.input(build));
            }
            PaneMsg::Resize {
                cols,
                rows,
                source,
                reply,
            } => {
                let _ = reply.send(self.resize(cols, rows, source));
            }
            #[cfg(unix)]
            PaneMsg::DirectRender(renderer, reply) => {
                let accepted = self.exit.is_none() && renderer.fits(&self.screen);
                if accepted && !reply.is_closed() {
                    self.direct = Some(renderer);
                    self.render_direct();
                }
                let _ = reply.send(accepted);
            }
            PaneMsg::Kill { reply } => self.kill(reply),
            PaneMsg::Wait {
                cond,
                timeout,
                reply,
            } => self.add_waiter(cond, timeout, reply),
            PaneMsg::Subscribe { since, sink, reply } => {
                self.subscribe(since, sink);
                let _ = reply.send(());
            }
        }
    }

    fn moved(&mut self, id: PaneId, ctx: PaneCtx) {
        #[cfg(unix)]
        self.stop_direct();
        self.subs.clear();
        self.waiters.clear();
        self.id = id;
        self.notify = ctx.notify;
        self.relay = ctx.relay;
        self.inflight.moved(ctx.pacing.clone());
        self.pacing = ctx.pacing;
        self.saved_at = 0;
        // Exit might have raced the move or happened while held.
        if let Some(code) = self.exit {
            (self.notify)(PaneNotice::Exited {
                name: self.name.clone(),
                id,
                code,
            });
        }
    }

    fn query(&mut self, query: PaneQuery) {
        match query {
            PaneQuery::Info { full, reply } => {
                let _ = reply.send(self.info(full));
            }
            PaneQuery::Label(reply) => {
                let _ = reply.send(self.label());
            }
            PaneQuery::Logs { query, reply } => self.logs(query, reply),
            PaneQuery::Screen(reply) => {
                let _ = reply.send(self.screen.snapshot());
            }
            PaneQuery::Keyframe(reply) => {
                let grid = self.screen.grid();
                let size = (grid.cols as u16, grid.rows as u16);
                let mut frame = keyframe(grid);
                frame.push_str(Continuation::capture(&self.ring).as_str());
                let _ = reply.send((frame, self.ring.total_written(), size));
            }
            PaneQuery::TerminalSnapshot { cell, reply } => {
                let position = self.terminal_position();
                let pending = Continuation::capture(&self.ring);
                let (history, live) = self.replay();
                let snapshot =
                    crate::rex::snapshot::encode_at(live, history.grid(), cell, &pending);
                let _ = reply.send((snapshot, position));
            }
            PaneQuery::Capture { spec, reply } => {
                let _ = reply.send(self.capture(&spec));
            }
            PaneQuery::UnsavedScrollback { force, reply } => {
                let _ = reply.send(self.unsaved_scrollback(force));
            }
            PaneQuery::Cwd(reply) => {
                let _ = reply.send(self.cwd());
            }
        }
    }

    fn terminal_position(&self) -> crate::protocol::TerminalPosition {
        let grid = self.screen.grid();
        crate::protocol::TerminalPosition {
            generation: self.generation,
            oldest: self.ring.oldest_offset(),
            next: self.ring.total_written(),
            size: (grid.cols as u16, grid.rows as u16),
            resized_at: self.resized_at,
            boundary: crate::vt::continuation::Boundary::at(&self.ring),
        }
    }

    fn terminal_op(&mut self, op: TerminalOp) -> Response {
        match op {
            TerminalOp::Theme(input) => {
                let theme = match crate::rex::layout::theme(&input) {
                    Ok(v) => Arc::new(v),
                    Err(e) => return Response::Error(e.message),
                };
                self.set_theme(crate::rex::layout::resolved_theme(&theme));
                #[cfg(unix)]
                self.render_direct();
                self.subs.retain_mut(|sink| {
                    sink.push_with(|| StreamEvent::Themed {
                        name: self.name.clone(),
                        theme: theme.clone(),
                    })
                });
                Response::Ok
            }
            TerminalOp::Position => Response::TerminalPosition(self.terminal_position()),
            TerminalOp::Format(spec) => {
                let (history, live) = self.replay();
                match spec.render(history.grid(), live) {
                    Ok(text) => Response::Capture(text),
                    Err(message) => Response::Error(message),
                }
            }
            TerminalOp::Modes => {
                Response::TerminalReport(Some(crate::rex::format::modes(&self.screen)))
            }
            TerminalOp::Selection(selection) => {
                Response::TerminalReport(selection.resolve(self.screen.grid()))
            }
            TerminalOp::Title => {
                Response::TerminalReport(Some(self.program.get_or_insert_default().title()))
            }
            TerminalOp::Pwd => {
                Response::TerminalReport(Some(self.program.get_or_insert_default().pwd()))
            }
            TerminalOp::ProgramStatus => {
                Response::TerminalReport(Some(self.program.get_or_insert_default().status()))
            }
            TerminalOp::ProgramResume => {
                if self.resume_due.is_some() {
                    self.check_reports();
                }
                Response::TerminalReport(Some(self.program.as_deref().map_or_else(
                    || serde_json::json!({"records":[]}),
                    Records::resume_records,
                )))
            }
            TerminalOp::ClipboardRead { id, offset, max } => Response::TerminalReport(
                self.program
                    .as_mut()
                    .and_then(|p| p.clipboard(now_ms(), id, offset, max)),
            ),
            TerminalOp::InputMode => match self.terminal.as_ref().and_then(|t| t.input_mode()) {
                Some((echo, canonical, signals)) => Response::InputMode {
                    echo,
                    canonical,
                    signals,
                },
                None => Response::Error("terminal input mode unavailable".into()),
            },
            TerminalOp::Clear | TerminalOp::Reset => {
                self.on_output(if op == TerminalOp::Clear {
                    b"\x1b[2J\x1b[3J\x1b[H"
                } else {
                    b"\x1bc"
                });
                Response::Ok
            }
        }
    }

    pub(super) fn set_theme(&mut self, theme: Arc<crate::vt::Theme>) {
        if let Some(report) = self.screen.set_theme(theme) {
            self.write_raw(report);
        }
    }

    fn on_output(&mut self, bytes: &[u8]) {
        self.screen.feed(bytes);
        #[cfg(unix)]
        self.render_direct();
        for reply in self.screen.take_responses() {
            self.write_raw(&reply);
        }
        if let Some(held) = self.input_gate.open() {
            self.write_raw(&held);
        }
        let _ = self.screen.take_passthroughs();
        let _ = self.screen.take_alerts();
        self.last_output_ms = now_ms();
        for report in self.screen.take_reports() {
            self.report(report);
        }
        self.emit_text(bytes);
        for waiter in &mut self.waiters {
            waiter.feed(bytes);
        }
        self.check_waiters();
    }

    #[cfg(unix)]
    fn render_direct(&mut self) {
        if let Some(renderer) = self.direct.as_mut() {
            let result = renderer.change(&mut self.screen);
            self.check_direct(result);
        }
    }

    #[cfg(unix)]
    async fn flush_direct(&mut self) {
        if let Some(renderer) = self.direct.as_mut() {
            let result = if renderer.wake_at().is_some_and(|at| at <= Instant::now()) {
                renderer.flush(&mut self.screen)
            } else {
                Ok(())
            };
            let result = match result {
                Err(err) => Err(err),
                Ok(()) => renderer.paint_unfocused(&mut self.screen).await,
            };
            self.check_direct(result);
        }
    }

    #[cfg(unix)]
    fn stop_direct(&mut self) {
        if let Some(renderer) = self.direct.take() {
            renderer.revoke();
        }
    }

    #[cfg(unix)]
    fn check_direct(&mut self, result: std::io::Result<()>) {
        if let Err(err) = result {
            tracing::debug!(%err, pane = %self.name, "Stopped direct terminal rendering");
            self.stop_direct();
        }
    }

    /// Decodes the chunk, logs the bytes of the characters it completes and emits their text. A
    /// character split across chunks is logged with the chunk that completes it, so every offset
    /// the log reports (reads, keyframes, resizes) falls between characters, as events' do.
    fn emit_text(&mut self, bytes: &[u8]) {
        let (data, complete) = self.utf8.decode(bytes);
        let offset = self.ring.total_written();
        self.ring.write(&complete);
        let next = self.ring.total_written();
        if !data.is_empty() && self.has_consumers() {
            let name = self.name.clone();
            self.emit(StreamEvent::Output {
                name,
                data: data.into(),
                offset,
                next,
            });
        }
    }

    fn report(&mut self, report: Report) {
        if self.program.is_none() && matches!(report, Report::Reset | Report::Prompt) {
            return;
        }
        if matches!(report, Report::Resume(_)) {
            // A new foreground job can report before a cached observation expires.
            self.probed = None;
        }
        let owner = if matches!(
            report,
            Report::Status(_) | Report::Resume(_) | Report::Title(_) | Report::Directory(_)
        ) {
            let p = self.probed();
            p.pid.map(|pid| {
                (
                    pid,
                    p.comm
                        .as_ref()
                        .or(p.foreground.as_ref())
                        .cloned()
                        .unwrap_or_default(),
                )
            })
        } else {
            None
        };
        let owner = owner.as_ref().map(|(pid, name)| (*pid, name.as_str()));
        if let Report::Resume(body) = report {
            if let (Some(token), Some(owner)) = (&self.resume_token, owner) {
                let program = self.program.get_or_insert_default();
                if let Some(change) =
                    program.resume(&body, token, self.last_output_ms, owner, self.pid)
                {
                    self.publish_reports(vec![change]);
                    self.check_reports();
                }
            }
            return;
        }
        let changes =
            self.program
                .get_or_insert_default()
                .apply(report, self.last_output_ms, owner);
        self.publish_reports(changes);
    }

    fn publish_reports(&self, changes: Vec<Change>) {
        for (kind, payload) in changes {
            (self.notify)(PaneNotice::Event(StreamEvent::Reported {
                pane_id: self.id,
                name: self.name.clone(),
                kind: kind.into(),
                payload: Arc::new(payload),
            }));
        }
    }

    fn check_reports(&mut self) {
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        if let Some(program) = &mut self.program {
            let (watch, change) = program.check_owners(self.pid, crate::rex::runtime::start_id);
            self.resume_due = watch.then(|| Instant::now() + PROBE_EVERY);
            if let Some(change) = change {
                self.probed = None;
                self.publish_reports(vec![change]);
            }
        }
    }

    fn on_exit(&mut self, code: Option<i32>) {
        if self.exit.is_some() {
            return;
        }
        #[cfg(unix)]
        self.stop_direct();
        self.exit = Some(code);
        if let Some(program) = &mut self.program {
            let changes = program.exited();
            self.publish_reports(changes);
        }
        self.resume_token = None;
        self.resume_due = None;
        self.process = None;
        self.terminal = None;
        self.probed = None;
        let exit = StreamEvent::Exit {
            name: self.name.clone(),
            code,
        };
        self.subs.retain_mut(|sink| sink.push(exit.clone()));
        // Session first: the exit must be processed before any waiter for it is answered.
        (self.notify)(PaneNotice::Exited {
            name: self.name.clone(),
            id: self.id,
            code,
        });
        for reply in std::mem::take(&mut self.kill_waiters) {
            let _ = reply.send(());
        }
        self.check_waiters();
    }

    fn kill(&mut self, reply: Reply<()>) {
        if self.exit.is_some() {
            let _ = reply.send(());
            return;
        }
        self.kill_waiters.push(reply);
        if let Some(process) = &self.process {
            let _ = process.kill();
        } else {
            // A display-only pane has no waiter to report child termination.
            self.on_exit(None);
        }
    }

    fn write_raw(&self, data: &[u8]) {
        if let Some(process) = &self.process {
            let _ = process.send_input(data);
        }
    }

    fn input(&mut self, build: InputBuild) -> Result<(), String> {
        let process = self.process.as_ref().ok_or_else(|| EXITED.to_string())?;
        let view = TermView {
            pty: self.pty,
            modes: self.screen.modes(),
        };
        let Some(bytes) = self.input_gate.pass(build(&view)) else {
            return Ok(());
        };
        process.send_input(&bytes).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        if let Some(renderer) = self.direct.as_mut() {
            renderer.key_pressed();
        }
        Ok(())
    }

    fn resize(&mut self, cols: u16, rows: u16, source: Option<ResizeSource>) -> Result<(), String> {
        crate::clients::check_size(cols, rows)?;
        let grid = self.screen.grid();
        let from = (grid.cols, grid.rows);
        let to = (cols as usize, rows as usize);
        if from != to {
            #[cfg(unix)]
            self.stop_direct();
            self.record_height(from.1, to.1);
            if !self.screen.resize_in_place(to) {
                // Rebuilt from the newest `RING_CAPACITY` bytes of the retained output: the lines
                // reflow, or a grow pulls rows back from scrollback the live screen does not keep.
                // A longer log (kept for scrollback) would make every resize replay all of it.
                let log = self.ring.tail(RING_CAPACITY);
                let mut rebuilt = self.rebuild(&log, to, 0);
                std::mem::swap(self.screen.grid_mut(), rebuilt.grid_mut());
            }
            self.resized_from = Some(from);
            self.resized_at = Some(self.ring.total_written());
            self.replay = None;
        }
        if let Some(viewer) = &source {
            self.screen.set_cell_size(Some(viewer.cell));
        }
        // Each explicit viewer request has its own acknowledgement in the
        // data stream, even when the terminal is already the requested size.
        if from != to || source.is_some() {
            self.subs.retain_mut(|sink| {
                sink.push_with(|| StreamEvent::Resized {
                    name: self.name.clone(),
                    cols,
                    rows,
                    source: source.clone(),
                })
            });
        }
        if let Some(terminal) = &self.terminal {
            terminal.resize(cols, rows, self.screen.cell_size());
        }
        if let Some(report) = self.screen.in_band_size_report() {
            self.write_raw(&report);
        }
        Ok(())
    }

    fn subscribe(&mut self, since: Option<u64>, mut sink: Sink) {
        if let Some(since) = since {
            let (bytes, next) = self.ring.since(since);
            if !bytes.is_empty() {
                let offset = next.saturating_sub(bytes.len() as u64);
                sink.push(StreamEvent::Output {
                    name: self.name.clone(),
                    data: lossy(bytes).into(),
                    offset,
                    next,
                });
            }
        }
        if let Some(code) = self.exit {
            sink.push(StreamEvent::Exit {
                name: self.name.clone(),
                code,
            });
        }
        self.subs.push(sink);
    }

    fn logs(&mut self, query: LogQuery, reply: Reply<(String, u64)>) {
        if self.pty && query.plain && query.since.is_none() && query.until.is_none() {
            let (history, live) = self.replay();
            let text = history.scrollback_text_over(live.grid(), query.tail);
            let _ = reply.send((text, self.ring.total_written()));
            return;
        }
        let screen = self.pty.then_some(&self.screen);
        let _ = reply.send(render_logs(&self.ring, screen, &query, self.scrollback));
    }

    /// The history and screen `capture-pane` reads from.
    fn capture(&mut self, spec: &CaptureSpec) -> String {
        let (history, live) = self.replay();
        capture_pane_text(history.grid(), live.grid(), spec)
    }

    /// The newest `RING_CAPACITY` bytes of output, from a line start, with the screen size, when
    /// output arrived since they were last handed out.
    fn unsaved_scrollback(&mut self, force: bool) -> Option<SavedScrollback> {
        let written = self.ring.total_written();
        let (new_bytes, age_ms) = (
            written - self.saved_at,
            now_ms().saturating_sub(self.saved_ms),
        );
        let saved_tail = self.ring.len().min(RING_CAPACITY) as u64;
        if new_bytes == 0 || !(force || scrollback_save_due(new_bytes, saved_tail, age_ms)) {
            return None;
        }
        self.saved_at = written;
        self.saved_ms = now_ms();
        let grid = self.screen.grid();
        let size = (grid.cols as u16, grid.rows as u16);
        Some((self.ring.line_tail(RING_CAPACITY), size))
    }

    fn info(&mut self, full: bool) -> NodeInfo {
        let (state, exit_code) = match self.exit {
            Some(code) => (NodeState::Exited, code),
            None => (NodeState::Running, None),
        };
        let (foreground, cwd, foreground_pid, tty) = if full {
            let probed = self.probed();
            (
                probed.foreground.clone(),
                probed.cwd.clone(),
                probed.pid,
                probed.tty.clone(),
            )
        } else {
            (None, None, None, None)
        };
        let modes = self.pty.then(|| self.screen.modes());
        let size = self.pty.then(|| {
            (
                self.screen.grid().cols as u16,
                self.screen.grid().rows as u16,
            )
        });
        let cursor = self.pty.then(|| {
            let at = self.screen.grid().cursor;
            (at.x as u16, at.y as u16)
        });
        let history_size = self
            .pty
            .then(|| self.screen.grid().rows_scrolled_off().min(self.scrollback));
        let resized_from = self
            .resized_from
            .map(|(cols, rows)| (cols as u16, rows as u16));
        NodeInfo {
            name: self.name.clone(),
            id: self.id,
            pid: self.pid,
            pty: self.pty,
            command: self.command.clone(),
            state,
            exit_code,
            cwd,
            title: self.screen.title().map(str::to_string),
            foreground,
            foreground_pid,
            tty,
            started_ms: self.started_ms,
            last_output_ms: self.last_output_ms,
            window: None,
            modes,
            alternate_screen: self.screen.grid().alternate_screen(),
            cursor,
            history_size,
            size,
            resized_from,
            input_off: None,
            marked: None,
            resized_at: self.resized_at,
        }
    }

    fn cwd(&self) -> Option<String> {
        self.fg_pid()
            .and_then(process::cwd_of)
            .or_else(|| self.spawn_cwd.clone())
    }

    fn label(&mut self) -> Option<String> {
        self.probed().foreground.clone()
    }

    fn add_waiter(&mut self, cond: Cond, timeout: Option<Duration>, reply: Reply<WaitOutcome>) {
        let deadline = timeout.map(|d| Instant::now() + d);
        self.waiters.push(Waiter {
            cond,
            text: String::new(),
            unsearched: true,
            plain: PlainStream::default(),
            deadline,
            reply: Some(reply),
        });
        self.check_waiters();
    }

    fn check_waiters(&mut self) {
        let screen = std::cell::OnceCell::new();
        self.settle_waiters(|waiter, obs, vt| {
            waiter.outcome(obs, || screen.get_or_init(|| vt.snapshot()))
        });
    }

    fn expire_waiters(&mut self, now: Instant) {
        self.settle_waiters(|waiter, obs, _| {
            waiter
                .deadline
                .is_some_and(|d| now >= d)
                .then(|| waits::timed_out(obs))
        });
    }

    /// Answers and drops each waiter for which `outcome` yields a result.
    fn settle_waiters(
        &mut self,
        mut outcome: impl FnMut(&mut Waiter, &Observed, &VtScreen) -> Option<WaitOutcome>,
    ) {
        if self.waiters.is_empty() {
            return;
        }
        let obs = self.observed();
        self.waiters
            .retain_mut(|waiter| match outcome(waiter, &obs, &self.screen) {
                Some(outcome) => {
                    if let Some(reply) = waiter.reply.take() {
                        let _ = reply.send(outcome);
                    }
                    false
                }
                None => true,
            });
    }

    fn observed(&self) -> Observed {
        Observed {
            now_ms: now_ms(),
            last_output_ms: self.last_output_ms,
            exit: self.exit,
        }
    }

    fn next_wake(&self) -> Option<Instant> {
        let mut due = self.waiters.iter().filter_map(|w| w.deadline).min();
        for w in &self.waiters {
            if let Some(t_ms) = w.cond.idle_due(self.last_output_ms) {
                due = soonest(due, Some(instant_at(t_ms)));
            }
        }
        soonest(due, self.resume_due)
    }

    pub fn on_timer(&mut self, now: Instant) {
        if self.resume_due.is_some_and(|when| when <= now) {
            self.check_reports();
        }
        self.expire_waiters(now);
        self.check_waiters();
    }

    /// The foreground process's facts, looked up at most once per `PROBE_EVERY`: each lookup is
    /// several system calls made on the thread that also processes the pane's output.
    fn probed(&mut self) -> &Probed {
        match self.probed.take() {
            Some(probed) if probed.at.elapsed() < PROBE_EVERY => self.probed.insert(probed),
            _ => {
                let probed = self.lookup();
                self.probed.insert(probed)
            }
        }
    }

    fn lookup(&self) -> Probed {
        let pid = self.fg_pid();
        let identity = pid.map(process::identity);
        Probed {
            at: Instant::now(),
            pid,
            foreground: identity.as_ref().and_then(fg_name),
            comm: identity.and_then(|id| id.comm),
            cwd: pid
                .and_then(process::cwd_of)
                .or_else(|| self.spawn_cwd.clone()),
            tty: self.terminal.as_ref().and_then(|t| t.tty_name()),
        }
    }

    fn fg_pid(&self) -> Option<u32> {
        self.process.as_ref()?;
        self.terminal
            .as_ref()
            .and_then(|t| t.foreground_pid())
            .or(self.pid)
    }

    fn emit(&mut self, event: StreamEvent) {
        let relay = self.relay.load(Ordering::Relaxed);
        let last = self.subs.len().checked_sub(1);
        let mut pending = Some(event);
        let mut index = 0;
        self.subs.retain_mut(|sink| {
            let owned = if !relay && Some(index) == last {
                pending.take()
            } else {
                pending.clone()
            };
            index += 1;
            owned.is_some_and(|event| sink.push(event))
        });
        if let Some(event) = pending.filter(|_| relay) {
            (self.notify)(PaneNotice::Event(event));
        }
    }

    fn has_consumers(&self) -> bool {
        !self.subs.is_empty() || self.relay.load(Ordering::Relaxed)
    }
}

fn soonest(a: Option<Instant>, b: Option<Instant>) -> Option<Instant> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (other, None) | (None, other) => other,
    }
}

fn instant_at(target_ms: u64) -> Instant {
    let now_ms = now_ms();
    let delta = Duration::from_millis(target_ms.saturating_sub(now_ms));
    Instant::now() + delta
}
