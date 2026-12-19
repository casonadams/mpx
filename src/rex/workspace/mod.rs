//! Shared, transport-independent client for the desktop and terminal UIs.
//! Each open workspace owns one ordered control socket. Per-pane byte
//! streams have independent bounded queues and die with their subscription.
mod actions;
mod activity;
pub use activity::{Activity, Foreground, Notice, Progress, Report};
mod form;
pub use form::{Dialog, Form, UndoTime};
mod launch;
mod layout;
pub use layout::{LayoutAction, LayoutSelection};
mod link;
mod upload;
pub use upload::Upload;
pub mod palette;
mod pointer;
mod question;
pub(super) use link::Links;
pub use link::{Link, OpenLink};
pub use pointer::{PointerGrid, Wheel};
pub use question::{Answers, Question};
mod queue;
mod shortcuts;
pub use launch::{Launch, Listing};
pub use shortcuts::{KeyState, Shortcuts, Stroke, stroke_name};
mod frames;
pub use frames::{Frame, Frames, TerminalView, Viewport};
mod view;
mod watch;
pub use actions::{Edit, Target, client_actions};
pub use view::{Board, Divider, Identity, Item, Layer, Location, Overview, Pane};
pub(crate) use view::{Visibility, visibility};

pub(super) const INPUT_LIMIT: usize = 128 * 1024;

use super::{
    Error, Result, SHELL, cli,
    remote::{Control, Endpoint, Reconnect},
    required,
};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Instant;
use tokio::sync::mpsc;

pub type Output = mpsc::Receiver<Result<Frame>>;

#[derive(Debug)]
pub enum Command {
    Refresh,
    Detach,
    Undo,
    Layout {
        selection: Box<LayoutSelection>,
        destination: String,
        undo: UndoTime,
    },
    Select(String),
    New(String),
    /// An explicit desktop creation with per-device terminal options.
    /// Never forward these to a remote connection or a local tunnel.
    NewLocal {
        label: String,
        options: Value,
    },
    Upload(upload::Request),
    /// An explicit desktop browse request. A dismissed picker drops its
    /// receiver, so directory names never enter the shared view or logs.
    ListDirectory {
        session: String,
        block: String,
        path: String,
        files: bool,
        reply: tokio::sync::oneshot::Sender<Result<Value>>,
    },
    Request {
        session: String,
        method: &'static str,
        payload: Value,
    },
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    LocalDisplay {
        session: String,
        block: String,
        ready: tokio::sync::oneshot::Sender<Option<tokio::net::UnixStream>>,
    },
    Watch {
        session: String,
        block: String,
        output: mpsc::Sender<Result<Frame>>,
    },
}

/// Focus state for a mounted terminal. Only applications that requested
/// DEC 1004 participate. The server reconciles reports across clients.
#[derive(Default)]
pub struct FocusReport(Option<bool>);

impl FocusReport {
    pub fn update(
        &mut self,
        session: &str,
        block: &str,
        requested: bool,
        active: bool,
    ) -> Option<Command> {
        if !requested {
            self.0 = None;
            return None;
        }
        if self.0.replace(active) == Some(active) {
            return None;
        }
        let action = if active { "in" } else { "out" };
        Some(Command::Request {
            session: session.into(),
            method: "block.event",
            payload: json!({"block_id":block,"event":{"type":"focus","payload":{"action":action}}}),
        })
    }
}

#[derive(Debug)]
pub enum Update {
    State(Box<Board>),
    Warning(String),
    Open(OpenLink),
    Question(Question),
    QuestionEnded,
    Disconnected(String, Option<Reconnect>),
}

#[derive(Clone, Debug)]
pub struct Sender {
    tx: mpsc::Sender<Command>,
    split_balance: Arc<AtomicBool>,
}

impl Sender {
    /// A bounded input queue for a workspace worker. Embedded clients can
    /// drive the same command / update interface without a network listener.
    pub fn channel() -> (Self, mpsc::Receiver<Command>) {
        let (tx, rx) = mpsc::channel(128);
        (
            Self {
                tx,
                split_balance: Arc::new(AtomicBool::new(true)),
            },
            rx,
        )
    }

    pub fn set_split_balance(&self, enabled: bool) {
        self.split_balance.store(enabled, Ordering::Relaxed);
    }

    /// Finish accepted input in order and let a healthy host distinguish
    /// an intentional detach from network loss. A stalled host cannot hold
    /// the UI open indefinitely.
    pub async fn detach(&self) {
        let _ = tokio::time::timeout(std::time::Duration::from_millis(550), async {
            let _ = self.tx.send(Command::Detach).await;
            self.tx.closed().await;
        })
        .await;
    }

    pub fn send(&self, command: Command) -> Result<()> {
        self.tx.try_send(command).map_err(|e| match e {
            mpsc::error::TrySendError::Full(_) => {
                Error::conflict("connection busy, input was not sent")
            }
            mpsc::error::TrySendError::Closed(_) => {
                Error::internal("disconnected, input was not sent")
            }
        })
    }

    pub fn call(&self, session: &str, method: &'static str, payload: Value) -> Result<()> {
        self.send(Command::Request {
            session: session.into(),
            method,
            payload,
        })
    }

    pub fn watch(&self, session: &str, block: &str) -> Result<Output> {
        let (output, rx) = mpsc::channel(16);
        self.send(Command::Watch {
            session: session.into(),
            block: block.into(),
            output,
        })?;
        Ok(rx)
    }

    pub fn input(&self, session: &str, block: &str, data: &str) -> Result<()> {
        if data.len() > INPUT_LIMIT {
            return Err(Error::bad("paste exceeds 128 KiB"));
        }
        self.call(
            session,
            super::remote::WRITE,
            json!({"block_id":block,"args":{"data":data}}),
        )
    }

    pub fn size(&self, session: &str, block: &str, cols: u32, rows: u32) -> Result<()> {
        self.size_with_cell(session, block, cols, rows, None)
    }

    /// Report the display's cell metrics when available. Omitting them
    /// leaves the session's measurements intact.
    pub fn size_with_cell(
        &self,
        session: &str,
        block: &str,
        cols: u32,
        rows: u32,
        cell: Option<(u16, u16)>,
    ) -> Result<()> {
        let mut args = json!({"columns":cols.clamp(1,1000),"rows":rows.clamp(1,1000)});
        if let Some((w, h)) = cell.filter(|(w, h)| *w > 0 && *h > 0) {
            args["cell_width_px"] = json!(w);
            args["cell_height_px"] = json!(h);
        }
        self.call(
            session,
            super::remote::RESIZE,
            json!({"block_id":block,"args":args}),
        )
    }
}

pub fn window(label: &str) -> Value {
    let mut w = json!({"layout":{"block":{"flavor":SHELL,"options":{}}}});
    if !label.trim().is_empty() {
        w["window_label"] = json!(label.trim())
    }
    w
}

pub fn split(block: &str, vertical: bool) -> Value {
    json!({"anchor_id":block,"direction":if vertical{"vertical"}else{"horizontal"},
        "side":"after","focus":true,"layout":{"block":{"flavor":SHELL,"options":{}}}})
}

enum Startup {
    Attach,
    Create(String),
    Quick,
}

pub struct Connect {
    pub endpoints: Vec<Endpoint>,
    pub pin: Option<Identity>,
    pub preferred: Option<String>,
    pub autostart: bool,
}

impl Connect {
    /// The receiver is also the cancellation handle, including during the
    /// handshake. Newly connected workspaces always get fresh input queues.
    pub fn start(self) -> (Sender, mpsc::Receiver<Update>) {
        self.start_resuming(None)
    }

    pub fn start_resuming(self, retry: Option<Reconnect>) -> (Sender, mpsc::Receiver<Update>) {
        self.start_with(Links::Web, retry, None)
    }

    /// Only opt into file requests on a device with a native Save dialog.
    pub fn start_desktop(self, retry: Option<Reconnect>) -> (Sender, mpsc::Receiver<Update>) {
        self.start_with(Links::Files, retry, None)
    }

    /// Select the dedicated quick terminal before publishing a board.
    /// Never expose the bootstrap session to keyboard input or resizes.
    pub fn start_quick(self) -> (Sender, mpsc::Receiver<Update>) {
        self.launch(Links::Files, None, Startup::Quick)
    }

    pub(super) fn start_with(
        self,
        links: Links,
        retry: Option<Reconnect>,
        create: Option<String>,
    ) -> (Sender, mpsc::Receiver<Update>) {
        self.launch(
            links,
            retry,
            create.map_or(Startup::Attach, Startup::Create),
        )
    }

    fn launch(
        self,
        links: Links,
        retry: Option<Reconnect>,
        startup: Startup,
    ) -> (Sender, mpsc::Receiver<Update>) {
        let (sender, mut rx) = Sender::channel();
        let split_balance = Arc::clone(&sender.split_balance);
        let (updates, events) = mpsc::channel(32);
        tokio::spawn(async move {
            let retry =
                retry.filter(|r| self.pin.as_ref().is_some_and(|p| p.instance == r.instance));
            let connection = self
                .open(links, retry.as_ref(), &updates, split_balance)
                .await;
            let (error, retry) = match connection {
                Err(error) => (error, retry),
                Ok(mut worker) => {
                    let result = tokio::select! {
                        _ = updates.closed() => Ok(()),
                        result = worker.run(&mut rx, &updates, startup) => result,
                    };
                    worker.streams.abort_all();
                    let Err(error) = result else {
                        worker.control.close().await;
                        return;
                    };
                    worker.control.close_transport().await;
                    let retry = worker
                        .control
                        .reconnect(&worker.endpoint, &worker.board.identity.instance);
                    (error, retry)
                }
            };
            let _ = updates
                .send(Update::Disconnected(diagnostic(&error), retry))
                .await;
        });
        (sender, events)
    }

    async fn open(
        self,
        links: Links,
        retry: Option<&Reconnect>,
        updates: &mpsc::Sender<Update>,
        split_balance: Arc<AtomicBool>,
    ) -> Result<Worker> {
        let cancelled = || Error::internal("connection cancelled");
        let args = cli::Args::default();
        let dial = cli::open_with(
            &args,
            &self.endpoints,
            "app",
            self.autostart && self.pin.is_none(),
            retry,
        );
        let (mut control, endpoint) = tokio::select! {
            _ = updates.closed() => return Err(cancelled()),
            result = dial => result?,
        };
        let initial = tokio::select! {
            _ = updates.closed() => Err(cancelled()),
            result = self.bootstrap(&mut control, &endpoint, links) => result,
        };
        let (board, tickets) = match initial {
            Ok(pair) => pair,
            Err(error) => {
                // Bootstrap may already have attached us, even if the
                // selected session or server no longer matches.
                control.close().await;
                return Err(error);
            }
        };
        Ok(Worker {
            index_after: None,
            questions: question::Questions::new(updates.clone()),
            detached: false,
            split_balance,
            links,
            control,
            endpoint,
            tickets,
            board,
            streams: tokio::task::JoinSet::new(),
        })
    }

    async fn bootstrap(
        &self,
        control: &mut Control,
        endpoint: &Endpoint,
        links: Links,
    ) -> Result<(Board, watch::Tickets)> {
        let mut p = json!({"event_scope":"session","data_tickets":[{
            "creator_name":super::CREATOR, "data_ref_id":"terminal","subprotocol":super::TERMINAL
        }]});
        let resolved;
        let sid = if let Some(pin) = self.pin.as_ref() {
            // A saved address may now lead to another daemon. Check the
            // server before sending it a selected session ID. Check again
            // in the initial view before making any size or input requests.
            let status = control.call("server.status", json!({})).await?;
            if !pin.same_server(&Identity::from_status(&status)?) {
                return Err(Error::conflict(
                    "the host or session changed, select it again",
                ));
            }
            (!pin.session.is_empty()).then_some(pin.session.as_str())
        } else if let Some(query) = self.preferred.as_deref() {
            resolved = cli::session_target(control, query).await?;
            Some(resolved.as_str())
        } else {
            None
        };
        if let Some(id) = sid {
            p["preferred_session_id"] = json!(id)
        }
        let requested = Instant::now();
        let (result, shortcuts) = control.bootstrap(p, keymap_request(links)).await?;
        let mut board = Board::bootstrap(&result, self.pin.as_ref())?;
        if cfg!(unix) && endpoint.is_local_listener(&result["server_status"]) {
            board.local_listener = Some(endpoint.clone());
        }
        if sid.is_some_and(|id| id != board.identity.session) {
            return Err(Error::missing("the selected session is gone"));
        }
        board.shortcuts = std::sync::Arc::new(Shortcuts::read(&shortcuts));
        let tickets = watch::Tickets::read(&board, &result, requested);
        Ok((board, tickets))
    }
}

fn keymap_request(links: Links) -> Value {
    let mut actions = client_actions();
    if links != Links::Decline {
        actions.as_array_mut().expect("action list").push(json!({
            "name":"client.url.open","title":"Ask to open a link","kind":"client",
            "args":{"type":"object","properties":{"url":{"type":"string"}},"required":["url"]}
        }));
    }
    json!({"actions":actions,"server_actions":"configured"})
}

struct Worker {
    index_after: Option<Instant>,
    questions: question::Questions,
    detached: bool,
    split_balance: Arc<AtomicBool>,
    links: Links,
    control: Control,
    endpoint: Endpoint,
    board: Board,
    tickets: watch::Tickets,
    streams: tokio::task::JoinSet<Option<watch::Subscription>>,
}

fn diagnostic(e: &Error) -> String {
    e.message
        .chars()
        .filter(|c| !c.is_control())
        .take(240)
        .collect()
}

impl Worker {
    async fn run(
        &mut self,
        rx: &mut mpsc::Receiver<Command>,
        out: &mpsc::Sender<Update>,
        startup: Startup,
    ) -> Result<()> {
        // The picker can request a new session on a listed host. Delay
        // the edit until bootstrap has verified that server's identity.
        // Publish only the requested workspace. A retry never repeats it.
        match startup {
            Startup::Attach => (),
            Startup::Create(label) => {
                self.command(Command::New(label)).await?;
            }
            Startup::Quick => {
                const NAME: &str = "quick-terminal";
                let mut matches = self.board.sessions.iter().filter(|s| s.label == NAME);
                let id = matches.next().map(|s| s.id.clone());
                if matches.next().is_some() {
                    return Err(Error::conflict(
                        "More than one session is named quick-terminal. Rename one before reopening Quick Terminal.",
                    ));
                }
                if let Some(id) = id {
                    if id != self.board.identity.session {
                        self.select(&id).await?;
                    }
                } else {
                    self.command(Command::New(NAME.into())).await?;
                }
            }
        }
        let mut changed = true;
        self.schedule_index();
        let mut pending = None;
        let mut activity = Activity::default();
        let mut activity_after = tokio::time::Instant::now();
        let mut opening = None;
        while !self.detached {
            if changed {
                activity.sync(&self.board);
            }
            changed |= activity.publish(&mut self.board, Instant::now());
            if changed
                && out
                    .send(Update::State(Box::new(self.board.clone())))
                    .await
                    .is_err()
            {
                return Ok(());
            }
            let expiry = activity.deadline();
            let index_after = self.index_after;
            let step = tokio::select! {
                _ = tokio::time::sleep_until(activity_after),
                    if activity.has_snapshot_request() && rx.is_empty() && pending.is_none() => {
                    let result = self.load_activity(&mut activity).await;
                    activity_after = tokio::time::Instant::now() + std::time::Duration::from_millis(5);
                    result
                },
                _ = async { if let Some(at) = index_after { tokio::time::sleep_until(at.into()).await } },
                    if index_after.is_some() && rx.is_empty() && pending.is_none() => self.index().await,
                _ = async { if let Some(at) = expiry { tokio::time::sleep_until(at.into()).await } },
                    if expiry.is_some() => Ok(false),
                reply = self.questions.decision() => self.reply(reply).await,
                decision = link::Pending::decision(&mut opening), if opening.is_some() =>
                    self.answer(&mut opening, decision).await,
                event = self.control.next_event() =>
                    self.event(&event?, &mut activity, &mut opening, out).await,
                command = queue::receive(rx, &mut pending) => match command {
                    None => return Ok(()),
                    Some(command) => self.command(command).await,
                },
                done = self.streams.join_next(), if !self.streams.is_empty() => match done {
                    Some(Ok(Some(sub))) => self.watch(sub, false).await,
                    Some(Err(e)) => Err(Error::internal(e.to_string())),
                    _ => Ok(false),
                },
            };
            changed = match step {
                Ok(changed) => changed,
                Err(e) if e.status >= 500 => return Err(e),
                Err(e) => {
                    if out.send(Update::Warning(diagnostic(&e))).await.is_err() {
                        return Ok(());
                    }
                    false
                }
            };
        }
        Ok(())
    }

    async fn load_activity(&mut self, activity: &mut Activity) -> Result<bool> {
        let Some(block) = activity.take_snapshot_request() else {
            return Ok(false);
        };
        let payload = json!({"session_id":self.board.identity.session,"block_id":block,"args":{}});
        let reply = match self
            .control
            .call("com.superlogical.terminal.program_status", payload)
            .await
        {
            Ok(reply) => reply,
            Err(e) if matches!(e.status, 400 | 403 | 404 | 405 | 501) => Value::Null,
            Err(e) => return Err(e),
        };
        activity.seed(block, &reply, self.control.queued_events());
        Ok(false)
    }

    async fn new_session(&mut self, label: &str, options: Value) -> Result<bool> {
        let mut first = window("Shell");
        first["layout"]["block"]["options"] = options;
        let p = json!({"label":label.trim(),"initial_windows":[first]});
        let result = self.control.call("session.create", p).await?;
        let sid = required(&result, "session_id")?;
        self.refresh().await?;
        self.select(sid).await
    }

    async fn command(&mut self, command: Command) -> Result<bool> {
        match command {
            Command::Detach => {
                self.detached = true;
                Ok(false)
            }
            Command::Refresh => {
                self.refresh().await?;
                self.view().await?;
                Ok(true)
            }
            Command::Select(sid) => self.select(&sid).await,
            Command::Upload(request) => self.upload(request).await,
            Command::ListDirectory {
                session,
                block,
                path,
                files,
                reply,
            } => {
                if reply.is_closed() {
                    return Ok(false);
                }
                if self.board.identity.session != session
                    || !self
                        .board
                        .focused()
                        .is_some_and(|p| p.item.id == block && p.display.is_none())
                {
                    let _ = reply.send(Err(Error::conflict("The selected terminal changed.")));
                    return Ok(false);
                }
                let payload = json!({"session_id":session,"block_id":block,
                    "args":{"path":path,"files":files,"limit":250}});
                let result = self
                    .control
                    .call("com.superlogical.terminal.list_dir", payload)
                    .await;
                if let Err(error) = &result
                    && error.status >= 500
                {
                    return Err(error.clone());
                }
                let _ = reply.send(result);
                Ok(false)
            }
            Command::Layout {
                selection,
                destination,
                undo,
            } => self.organize(*selection, &destination, undo).await,
            Command::Undo => {
                let opened = self.control.call("client.undo_close", json!({})).await?;
                let sid = required(&opened, "session_id")?;
                self.refresh().await?;
                self.select(sid).await
            }
            Command::New(label) => self.new_session(&label, json!({})).await,
            Command::NewLocal { label, options } => {
                if self.board.local_listener.as_ref() != Some(&self.endpoint) {
                    return Err(Error::conflict(
                        "Local terminal settings require a local server.",
                    ));
                }
                self.new_session(&label, options).await
            }
            Command::Request {
                session,
                method,
                mut payload,
            } => {
                if session.is_empty() || session != self.board.identity.session {
                    return Err(Error::conflict("session changed, action cancelled"));
                }
                if !payload.is_object() {
                    return Err(Error::bad("expected a request object"));
                }
                if method.starts_with("com.superlogical.terminal.")
                    && self
                        .board
                        .panes
                        .iter()
                        .any(|pane| pane.display.is_some() && payload["block_id"] == pane.item.id)
                {
                    return Ok(false);
                }
                if method == "session.new_split"
                    && (payload["ratio"].is_null() || payload["ratio"].as_f64() == Some(0.))
                    && !self.split_balance.load(Ordering::Relaxed)
                {
                    payload["ratio"] = json!(0.5);
                }
                payload["session_id"] = json!(session);
                if matches!(method, super::remote::WRITE | super::remote::RESIZE) {
                    self.control.terminal(method, payload).await?;
                    return Ok(false);
                }
                let reply = if method == "client.action"
                    && payload["action"].as_str().is_some_and(|s| !s.contains('.'))
                {
                    self.questions.action(&mut self.control, payload).await?
                } else {
                    match self.control.call(method, payload).await {
                        Err(e)
                            if method.starts_with("session.mpx_")
                                && e.code == "method_not_found" =>
                        {
                            return Err(Error::conflict(
                                "This action requires an updated mpx server on the selected host.",
                            ));
                        }
                        reply => reply?,
                    }
                };
                if matches!(method, "client.action" | "client.key")
                    && let Some(actions) =
                        reply["client_actions"].as_array().filter(|v| !v.is_empty())
                {
                    self.queued_actions(&session, actions).await?;
                    return Ok(true);
                }
                Ok(false)
            }
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            Command::LocalDisplay {
                session,
                block,
                ready,
            } => {
                let socket = if !ready.is_closed()
                    && self.board.identity.session == session
                    && self.board.focused().is_some_and(|p| p.item.id == block)
                {
                    self.control.display(&self.endpoint).await
                } else {
                    None
                };
                let _ = ready.send(socket);
                Ok(false)
            }
            Command::Watch {
                session,
                block,
                output,
            } => {
                self.watch(
                    watch::Subscription {
                        session,
                        block,
                        output,
                        retried: None,
                    },
                    true,
                )
                .await
            }
        }
    }

    // A server script can queue a bounded number of advertised workspace
    // actions. Re-resolve after each edit, within this one selected session.
    async fn queued_actions(&mut self, sid: &str, actions: &[Value]) -> Result<()> {
        if actions.len() > 32 {
            return Err(Error::bad("too many client actions"));
        }
        for item in actions {
            self.view().await?;
            if self.board.identity.session != sid {
                return Err(Error::conflict("session changed before a queued action"));
            }
            let Command::Request {
                method,
                mut payload,
                ..
            } = self.board.perform(item)?
            else {
                return Err(Error::bad("unavailable client action"));
            };
            payload["session_id"] = json!(sid);
            self.control.call(method, payload).await?;
        }
        self.view().await
    }

    async fn watch(&mut self, sub: watch::Subscription, claim: bool) -> Result<bool> {
        let Some(pane) = self.board.panes.iter().find(|p| p.item.id == sub.block) else {
            return Ok(false);
        };
        if sub.session != self.board.identity.session || sub.output.is_closed() {
            return Ok(false);
        }
        if let Some(display) = pane.display {
            self.streams.spawn(async move {
                let data = bytes::Bytes::from_static(display.text().as_bytes());
                let _ = sub.output.send(Ok(Frame::Bytes(data))).await;
                sub.output.closed().await;
                None
            });
            return Ok(false);
        }
        let request = claim
            .then(|| self.tickets.claim(&self.board, &sub.block))
            .flatten()
            .map(|blocks| json!({"session_id":sub.session,"block_ids":blocks,"mode":"request"}));
        let ticket = match self.tickets.take(&sub.session, &sub.block) {
            Some(ticket) => ticket,
            None => {
                self.control
                    .ticket(&sub.session, &sub.block, "terminal")
                    .await?
            }
        };
        // Read access comes from the ticket. Negotiate the data channel
        // while asking to size the pane. The control loop still waits for
        // that answer before it can send a resize or any keyboard input.
        let stream = self.streams.spawn(sub.follow(
            self.control.terminal_route(&self.endpoint),
            ticket,
            self.control.timeout,
        ));
        if let Some(payload) = request
            && let Err(error) = self.control.call("session.own_block", payload).await
        {
            stream.abort();
            return Err(error);
        }
        Ok(false)
    }

    async fn select(&mut self, sid: &str) -> Result<bool> {
        if !self.board.sessions.iter().any(|s| s.id == sid) {
            return Err(Error::missing("session unavailable"));
        }
        let result = self
            .control
            .call("session.attach", json!({"session_id":sid}))
            .await?;
        self.attached_view(sid, &result["view"]).await
    }

    async fn attached_view(&mut self, sid: &str, view: &Value) -> Result<bool> {
        let next = self.board.with_view(view)?;
        if next.identity.session != sid {
            return Err(Error::conflict("selected session changed"));
        }
        let old = &self.board.identity.session;
        if !old.is_empty() && old != sid {
            self.tickets = Default::default();
            let result = self
                .control
                .call("session.detach", json!({"session_id":old}))
                .await;
            if let Err(e) = result
                && e.status != 404
            {
                return Err(e);
            }
        }
        self.board = next;
        self.schedule_index();
        Ok(true)
    }

    async fn view(&mut self) -> Result<()> {
        let sid = &self.board.identity.session;
        if sid.is_empty() {
            return Ok(());
        }
        match self
            .control
            .call("session.view", json!({"session_id":sid}))
            .await
        {
            Ok(view) => {
                let next = self.board.with_view(&view)?;
                if &next.identity.session != sid {
                    return Err(Error::conflict("session identity changed"));
                }
                self.board = next;
            }
            Err(e) if e.status == 404 => self.refresh().await?,
            Err(e) => return Err(e),
        }
        Ok(())
    }

    async fn refresh(&mut self) -> Result<()> {
        self.board
            .update_sessions(&self.control.call("session.list", json!({})).await?)?;
        self.schedule_index();
        Ok(())
    }

    // Coalesce structural events. Publish the active display first and
    // leave pending input and stream subscriptions ahead of this lookup.
    fn schedule_index(&mut self) {
        self.index_after = (self.links == Links::Files && self.board.sessions.len() > 1)
            .then(|| Instant::now() + std::time::Duration::from_millis(250));
    }

    async fn index(&mut self) -> Result<bool> {
        self.index_after = None;
        let request = json!({"kinds":["window","block"],"prefix":""});
        match self.control.call("target.complete", request).await {
            Ok(reply) => self.board.index_targets(&reply),
            // Older servers may not offer target completion.
            Err(e) if e.status < 500 => Ok(false),
            Err(e) => Err(e),
        }
    }

    async fn link_reply(&mut self, id: &str, opened: bool) -> Result<bool> {
        let reply = if opened {
            json!({"call_id":id,"result":{}})
        } else {
            json!({"call_id":id,"error":{"code":"refused","message":"client declined the link"}})
        };
        self.control.call("client.reply", reply).await?;
        Ok(false)
    }

    async fn perform(&mut self, p: &Value) -> Result<bool> {
        let call_id = required(p, "call_id")?;
        let result = match self.board.perform(p) {
            Ok(cmd) => self.command(cmd).await,
            Err(e) => Err(e),
        };
        let reply = match result {
            Ok(_) => json!({"call_id":call_id,"result":{}}),
            Err(e) if e.status >= 500 => return Err(e),
            Err(e) => json!({"call_id":call_id,"error":{"code":e.code,"message":diagnostic(&e)}}),
        };
        self.control.call("client.reply", reply).await?;
        Ok(false)
    }

    async fn event(
        &mut self,
        v: &Value,
        activity: &mut Activity,
        opening: &mut Option<link::Pending>,
        out: &mpsc::Sender<Update>,
    ) -> Result<bool> {
        let event = &v["payload"];
        let p = &event["payload"];
        match event["type"].as_str() {
            Some("client_call_requested" | "client_prompt_requested" | "client_prompt_ended") => {
                let reply = self.questions.receive(event).await?;
                self.reply(reply).await
            }
            Some("client_perform_requested") if p["action"] == "client.url.open" => {
                let id = required(p, "call_id")?;
                if opening.is_none()
                    && let Some(link) = p["args"]["url"]
                        .as_str()
                        .and_then(|url| self.links.incoming(url, &self.board))
                {
                    let (request, prompt) = link::Pending::new(id, link, &self.board);
                    *opening = Some(request);
                    out.send(Update::Open(prompt))
                        .await
                        .map_err(|_| Error::internal("workspace closed"))?;
                    Ok(false)
                } else {
                    self.link_reply(id, false).await
                }
            }
            Some("client_perform_requested") => self.perform(p).await,
            Some("keymap_changed") => {
                let reply = self
                    .control
                    .call("client.keymap", keymap_request(self.links))
                    .await?;
                self.board.shortcuts = std::sync::Arc::new(Shortcuts::read(&reply));
                Ok(true)
            }
            Some(
                "session_created"
                | "session_destroyed"
                | "session_order_changed"
                | "session_moved"
                | "session_label_changed",
            ) => {
                self.refresh().await?;
                Ok(true)
            }
            Some("session_event") if p["event"]["type"] == "block_event" => {
                if let Some(session) = p["session_id"].as_str() {
                    activity.observe(&self.board, session, &p["event"]["payload"], Instant::now());
                }
                Ok(false)
            }
            Some("session_event") if p["event"]["type"] == "session_view_changed" => {
                if p["session_id"] == self.board.identity.session {
                    let n = p["event"]["payload"]["revision"].as_u64();
                    if n.is_some_and(|n| n <= self.board.revision) {
                        return Ok(false);
                    }
                    self.view().await?;
                } else {
                    self.refresh().await?
                }
                Ok(true)
            }
            _ => Ok(false),
        }
    }
}
