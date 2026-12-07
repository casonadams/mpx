use std::io::Write;
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedReceiver;
use tracing::Level;

use super::daemon::collect_stream;
use super::direct::DirectDisplay;
use super::input::latest_of_run;
use super::log::{ExitReason, LOG_TARGET, attach_summary};
use super::output::Output;
use super::pacing::needs_redraw;
use super::signals::StopSignals;
use super::state::{App, AppOptions, Flow, StreamRx};
use crate::config::ExtendedKeys;
use crate::keys::Event;
use crate::node::sleep_until_opt;
use crate::protocol::StreamEvent;
use crate::stall::{Watchdog, WatchdogTimes};
use crate::tui::frame;
use crate::tui::job::Job;
use crate::tui::popup::{PopupEvent, next_event};
use crate::tui::render::HostColors;
use crate::tui::statusline;
use crate::tui::terminal::{
    Received, TerminalGuard, query_terminal, read_events, size, sync_mouse_capture,
};

/// Runs the attached TUI until detach, session end or no panes left.
pub async fn run_tui(endpoint: &str, session: &str, opts: AppOptions) -> Result<(), String> {
    let mut tui = Tui::attach(endpoint, session, opts).await?;
    let reason = loop {
        if let Some(reason) = tui.step().await {
            break reason;
        }
    };
    let stopped = tui.pause_direct().await;
    if let Err(err) = tui.out.restore(&tui.guard).await {
        tui.app
            .log_event(Level::WARN, &format!("restoring terminal: {err}"));
    }
    stopped.map_err(|err| err.to_string())?;
    tui.app
        .log_event(reason.level(), &format!("client exit: {reason}"));
    Ok(())
}

/// One wake-up of the event loop; handlers run after the select has released its borrows.
enum Wake {
    /// A terminal event and when the reader took it from the terminal.
    Input(Event, Instant),
    Stream(Option<(u64, StreamEvent)>),
    Writable,
    Tick,
    /// A delayed element is due: pane output's frame, the shortcut popup, or a sidebar switch.
    Due,
    /// A command that waited on the daemon finished.
    Job(Job),
    /// The command of the open popup produced output or ended.
    Popup(PopupEvent),
}

impl Wake {
    /// What handling the wake-up does, for the slow-step log.
    fn label(&self) -> &'static str {
        match self {
            Wake::Input(Event::Key(_), _) => "tui handling a key",
            Wake::Input(Event::Paste(_), _) => "tui handling a paste",
            Wake::Input(Event::Mouse(_), _) => "tui handling a mouse event",
            Wake::Input(..) => "tui handling a terminal event",
            Wake::Stream(_) => "tui handling pane output",
            Wake::Writable => "tui draining terminal output",
            Wake::Tick => "tui tick",
            Wake::Due => "tui deadline",
            Wake::Job(_) => "tui handling a command result",
            Wake::Popup(_) => "tui handling popup output",
        }
    }
}

/// Terminal input, with a run of queued mouse drags or resizes merged into the last one.
struct Input {
    rx: UnboundedReceiver<Received>,
    /// The event that ended the last merged run, handed out next.
    held: Option<Received>,
}

impl Input {
    /// Takes the held event, if any, without waiting: it then completes in the same poll, so
    /// `select!` never drops it. A merged run is stamped with when its first event was read.
    async fn recv(&mut self) -> Option<Received> {
        let first = match self.held.take() {
            Some(received) => received,
            None => self.rx.recv().await?,
        };
        let mut last_at = first.at;
        let (event, next) = latest_of_run(first.event, || {
            self.rx.try_recv().ok().map(|received| {
                last_at = received.at;
                received.event
            })
        });
        self.held = next.map(|event| Received { event, at: last_at });
        Some(Received {
            event,
            at: first.at,
        })
    }
}

/// The attached TUI: the app, its terminal and the buffers the event loop draws with.
struct Tui {
    // Fields drop in declaration order: the output flushes before the terminal guard restores
    // the screen, so `guard` stays last.
    out: Output,
    body: Vec<u8>,
    cursor: Vec<u8>,
    last_cursor: Vec<u8>,
    tick: tokio::time::Interval,
    keys: Input,
    stream: StreamRx,
    app: App,
    direct: DirectDisplay,
    guard: TerminalGuard,
    mouse_captured: bool,
    redraw: bool,
    watchdog: Option<Watchdog>,
    signals: StopSignals,
    /// Whether the attach summary has been logged; it waits for the first frame's layout.
    announced: bool,
}

impl Tui {
    /// Enters the terminal and attaches the app to the session.
    async fn attach(endpoint: &str, session: &str, opts: AppOptions) -> Result<Self, String> {
        let signals = StopSignals::install().map_err(|e| format!("signal handlers: {e}"))?;
        let out = Output::open().map_err(|err| format!("terminal output: {err}"))?;
        let mut guard =
            TerminalGuard::enter().map_err(|e| format!("Failed to enter raw mode: {e}"))?;
        let report = query_terminal(opts.config.style.dim_inactive);
        let (mut app, stream) = App::open(endpoint, session, opts).await?;
        if out.nonblocking() {
            guard.defer_restore();
        }
        let watchdog = app
            .log
            .clone()
            .map(|log| Watchdog::start(log, LOG_TARGET, WatchdogTimes::default()));
        app.canvas.set_lr_margins(report.margins);
        app.host.colors = HostColors::from_report(&report);
        app.host.original = app.host.colors;
        let mut tui = Self {
            out,
            body: Vec::with_capacity(64 * 1024),
            cursor: Vec::new(),
            last_cursor: Vec::new(),
            tick: tokio::time::interval(Duration::from_secs(1)),
            keys: Input {
                rx: read_events(),
                held: None,
            },
            stream,
            app,
            direct: DirectDisplay::new(),
            guard,
            mouse_captured: true,
            redraw: true,
            watchdog,
            signals,
            announced: false,
        };
        tui.sync_outer();
        Ok(tui)
    }

    /// One pass of the event loop: draw if due, wait for a wake-up, handle it. Returns why the
    /// loop should end, once it should.
    async fn step(&mut self) -> Option<ExitReason> {
        let redraw_pending = self.redraw && self.out.pending();
        if self.redraw
            && !self.out.pending()
            && let Err(reason) = self.draw().await
        {
            return Some(reason);
        }
        if let Some(err) = self.out.take_error() {
            return Some(ExitReason::TerminalGone(err));
        }
        if !self.announced {
            self.announce();
        }
        let wake = match self.wait().await {
            Ok(wake) => wake,
            Err(reason) => return Some(reason),
        };
        if matches!(wake, Wake::Writable)
            && let Err(err) = self.out.flush()
        {
            return Some(ExitReason::TerminalGone(err));
        }
        let output = matches!(wake, Wake::Stream(_) | Wake::Popup(_));
        let ticked = matches!(wake, Wake::Tick);
        if let Wake::Input(_, read_at) = &wake {
            self.app
                .log_if_slow("tui input waiting to be handled", read_at.elapsed());
        }
        let what = wake.label();
        let started = self.begin(what);
        let owned = self.direct.active();
        let flow = if owned {
            match self.handle_direct(wake).await {
                Ok(flow) => flow,
                Err(reason) => return Some(reason),
            }
        } else {
            self.handle(wake).await
        };
        self.end(what, started);
        if self.direct.active() {
            self.app.pacing.frame_due = None;
            self.redraw = false;
            return (flow == Flow::Quit).then_some(ExitReason::Left);
        }
        let reclaimed = owned;
        let started = self.begin("tui writing terminal modes");
        self.sync_outer();
        let suspended = self.suspend_if_requested().await;
        sync_mouse_capture(
            &mut self.out,
            self.app.config.mouse,
            &mut self.mouse_captured,
        );
        if suspended {
            self.end_quietly();
        } else {
            self.end("tui writing terminal modes", started);
        }
        if let Some(err) = self.out.take_error() {
            return Some(ExitReason::TerminalGone(err));
        }
        let forwarded = std::mem::take(&mut self.app.pacing.forwarded);
        self.redraw = needs_redraw(output, forwarded, self.app.pacing.frame_due, Instant::now())
            || suspended
            || self.app.outer.bell_pending;
        self.redraw |= reclaimed;
        if ticked
            && !reclaimed
            && self.app.live_message().is_none()
            && self.app.pacing.frame_due.is_none()
            && !statusline::status_due(
                self.app.config.status_interval,
                self.app.pacing.drawn_at,
                Instant::now(),
            )
        {
            self.redraw = false;
        }
        self.redraw |= redraw_pending;
        (flow == Flow::Quit).then_some(ExitReason::Left)
    }

    /// Draws the next frame, sending only what changed. Fails when nothing is left to show or
    /// the terminal can no longer be written to.
    async fn draw(&mut self) -> Result<(), ExitReason> {
        self.pause_direct().await?;
        let started = self.begin("tui preparing a frame");
        if !self.app.prepare_frame().await && !self.app.switch_after_destroy().await {
            self.end_quietly();
            return Err(ExitReason::NothingLeft);
        }
        self.end("tui preparing a frame", started);
        let started = self.begin("tui building a frame");
        self.body.clear();
        self.cursor.clear();
        let _ = frame::draw_body(&mut self.app, &mut self.body);
        let _ = frame::place_cursor(&self.app, &mut self.cursor);
        self.end("tui building a frame", started);
        let started = self.begin("tui writing a frame to the terminal");
        let bytes = self.body.len() + self.cursor.len();
        // A frame with no changes that leaves the cursor where it is would only be bytes for
        // the terminal to parse.
        let sent = if !self.body.is_empty() || self.cursor != self.last_cursor {
            let sent = frame::send(&mut self.out, &self.body, &self.cursor);
            std::mem::swap(&mut self.cursor, &mut self.last_cursor);
            sent
        } else {
            Ok(())
        };
        self.write_outer();
        self.end(
            &format!("tui writing a frame of {bytes} bytes to the terminal"),
            started,
        );
        self.app.drew(Instant::now());
        sent.map_err(ExitReason::TerminalGone)?;
        if self.out.pending() {
            return Ok(());
        }
        self.direct
            .start(&self.app)
            .await
            .map_err(ExitReason::TerminalGone)
    }

    /// `what` starts now: the watchdog reports it if it runs on.
    fn begin(&self, what: &'static str) -> Instant {
        if let Some(watchdog) = &self.watchdog {
            watchdog.enter(what);
        }
        Instant::now()
    }

    /// `what`, begun at `started`, ended: logged when it took long enough to notice.
    fn end(&mut self, what: &str, started: Instant) {
        self.end_quietly();
        self.app.log_if_slow(what, started.elapsed());
    }

    /// The running step ended without a duration worth logging (the shell had the terminal).
    fn end_quietly(&self) {
        if let Some(watchdog) = &self.watchdog {
            watchdog.leave();
        }
    }

    /// Logs what this client runs in, once its first frame has laid out the session.
    fn announce(&mut self) {
        self.announced = true;
        let term_program = std::env::var("TERM_PROGRAM").ok();
        let term = std::env::var("TERM").ok();
        let summary = attach_summary(
            env!("CARGO_PKG_VERSION"),
            term_program.as_deref(),
            term.as_deref(),
            size(),
            self.app.layout.tabs.len(),
            self.app.nodes.len(),
        );
        self.app.log_event(Level::INFO, &summary);
    }

    /// Waits for input, stream output, the tick or a delayed element coming due.
    async fn wait(&mut self) -> Result<Wake, ExitReason> {
        let popup = self.app.hud_deadline().filter(|_| !self.app.hud_visible());
        let due = [
            popup,
            self.app.pacing.frame_due,
            self.app.display_deadline(),
            self.app.sync_deadline(),
            self.app.message_deadline(),
        ]
        .into_iter()
        .flatten()
        .min()
        .filter(|_| !self.out.pending());
        tokio::select! {
            Some(event) = next_event(&mut self.app.mode) => Ok(Wake::Popup(event)),
            received = self.keys.recv() => received
                .map(|r| Wake::Input(r.event, r.at))
                .ok_or(ExitReason::InputClosed),
            item = self.stream.recv() => Ok(Wake::Stream(item)),
            result = self.out.writable() => result.map(|()| Wake::Writable).map_err(ExitReason::TerminalGone),
            _ = self.tick.tick() => Ok(Wake::Tick),
            _ = sleep_until_opt(due.map(tokio::time::Instant::from_std)) => Ok(Wake::Due),
            Some(job) = self.app.job_rx.recv() => Ok(Wake::Job(job)),
            name = self.signals.recv() => Err(ExitReason::Signal(name)),
        }
    }

    async fn handle(&mut self, wake: Wake) -> Flow {
        match wake {
            Wake::Input(event, _) => self.app.on_event(event).await,
            Wake::Stream(item) => {
                let flow = self.app.on_stream(item, &mut self.stream).await;
                flush_passthroughs(&mut self.out, &mut self.app.passthroughs);
                flow
            }
            Wake::Popup(event) => {
                self.app.on_popup(event);
                Flow::Continue
            }
            Wake::Writable => Flow::Continue,
            Wake::Tick => self.app.on_tick().await,
            Wake::Job(job) => self.app.finish_job(job).await,
            Wake::Due => {
                self.app.expire_panes(Instant::now());
                Flow::Continue
            }
        }
    }

    async fn handle_direct(&mut self, wake: Wake) -> Result<Flow, ExitReason> {
        if matches!(&wake, Wake::Input(Event::Key(key), _) if self.app.directly_forwarded_key(key))
        {
            let flow = self.handle(wake).await;
            if self.app.live_message().is_some() {
                self.pause_direct().await?;
            }
            return Ok(flow);
        }
        let Wake::Stream(item) = wake else {
            self.pause_direct().await?;
            return Ok(self.handle(wake).await);
        };
        let batch = collect_stream(item, &mut self.stream).await;
        if batch
            .iter()
            .any(|(_, event)| !matches!(event, StreamEvent::Output { .. }))
        {
            self.pause_direct().await?;
        }
        let flow = self.app.on_stream_batch(batch).await;
        if self.app.outer.bell_pending
            || !self.app.passthroughs.is_empty()
            || self.app.live_message().is_some()
        {
            self.pause_direct().await?;
        }
        flush_passthroughs(&mut self.out, &mut self.app.passthroughs);
        Ok(flow)
    }

    async fn pause_direct(&mut self) -> Result<(), ExitReason> {
        if self
            .direct
            .stop(&mut self.out)
            .await
            .map_err(ExitReason::TerminalGone)?
        {
            self.app.canvas.invalidate();
            self.last_cursor.clear();
        }
        Ok(())
    }

    /// Gives the terminal to the shell when `suspend-client` asked for it; returns whether it did.
    async fn suspend_if_requested(&mut self) -> bool {
        if self.out.pending() {
            return false;
        }
        let suspended = std::mem::take(&mut self.app.chrome.suspend_requested);
        if suspended {
            let _ = self.out.flush();
            let result = if self.out.nonblocking() {
                self.guard.suspend_background().await
            } else {
                self.guard.suspend()
            };
            if let Err(e) = result {
                self.app.say(format!("suspend-client: {e}"));
            }
            self.app.canvas.invalidate();
            self.app.layout.dirty = true;
            self.last_cursor.clear();
            self.mouse_captured = true;
        }
        suspended
    }

    /// Brings the outer terminal's focus reporting and keyboard protocol in line with the options.
    fn sync_outer(&mut self) {
        let keys = self.app.config.terminal.extended_keys != ExtendedKeys::Off;
        let _ = self
            .guard
            .sync(&mut self.out, self.app.config.terminal.focus_events, keys);
        let _ = self.out.flush();
    }

    /// Sends the outer terminal the title and bell that the frame just drew calls for.
    fn write_outer(&mut self) {
        if let Some(title) = self.app.outer_title() {
            let _ = self.guard.set_title(&mut self.out, &title);
        }
        if self.app.take_bell() {
            let _ = self.out.write_all(b"\x07");
        }
        let _ = self.out.flush();
    }
}

fn flush_passthroughs<W: Write>(out: &mut W, passthroughs: &mut Vec<Vec<u8>>) {
    if passthroughs.is_empty() {
        return;
    }
    for p in passthroughs.drain(..) {
        let _ = out.write_all(&p);
    }
    let _ = out.flush();
}
