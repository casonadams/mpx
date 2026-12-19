pub mod channels;
mod clients;
#[cfg(unix)]
pub(crate) mod direct_render;
mod dispatch;
pub mod hooks;
pub mod idempotency;
pub mod plan;
mod session;
mod shell;
pub mod snapshot;
mod stores;

use futures_util::StreamExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::{Semaphore, mpsc, oneshot, watch};
use tokio_util::codec::{Framed, LinesCodec};
use tracing::{error, info};

use crate::config::Config;
use crate::ipc::{AsyncStream, IpcListener};
use crate::node::now_ms;
use crate::node::pacing::{Backlog, CloseOnDrop, Pacing};
use crate::node::pane::{PaneHandle, ask_actor};
use crate::node::sink::Sink;
use crate::protocol::{DaemonMessage, Request, Response, ScriptRequest, StreamEvent, ViewerResize};
use crate::wire;
use idempotency::Claim;
pub(crate) use session::exchange::{Landing, Parked};
use session::{Filter, HookMsg, Origin, SessionMsg, Subscription, ViewerSizeRequest};

pub(super) const KILL_GRACE: Duration = Duration::from_secs(2);
pub(super) const SESSION_GONE: &str = "Session is unavailable";

/// Standalone tmux sessions and shared workspaces have different
/// window zoom rules. Only the latter may opt out of persistence.
pub(crate) enum SessionMode {
    Native,
    Shared {
        durable: bool,
        restore: crate::rex::resume::Restore,
    },
}

pub struct DaemonState {
    tx: mpsc::UnboundedSender<SessionMsg>,
    /// Shared with the session's pane readers: attached terminals' backlogs pace their output.
    pacing: Arc<Pacing>,
    shutdown: watch::Sender<bool>,
    #[cfg(unix)]
    render_terminal: Semaphore,
}

impl DaemonState {
    /// Starts a session whose durable state lives in `state_dir`. Pipes are loaded and, when
    /// configured, the last saved snapshot is restored before this returns.
    pub async fn new(
        session: String,
        endpoint: String,
        config: Config,
        state_dir: PathBuf,
    ) -> Arc<Self> {
        Self::boot(session, endpoint, config, state_dir, SessionMode::Native).await
    }

    pub(crate) async fn boot(
        session: String,
        endpoint: String,
        config: Config,
        state_dir: PathBuf,
        mode: SessionMode,
    ) -> Arc<Self> {
        let (tx, rx) = mpsc::unbounded_channel();
        let (ready, ready_rx) = oneshot::channel();
        let (shutdown, _) = watch::channel(false);
        let pacing = Arc::new(Pacing::default());
        let boot = session::Boot {
            mode,
            session,
            endpoint,
            config,
            state_dir,
            tx: tx.clone(),
            ready,
            pacing: Arc::clone(&pacing),
        };
        tokio::spawn(session::run(boot, rx));
        let _ = ready_rx.await;
        Arc::new(Self {
            tx,
            pacing,
            shutdown,
            #[cfg(unix)]
            render_terminal: Semaphore::new(1),
        })
    }

    async fn ask<T>(
        &self,
        make: impl FnOnce(oneshot::Sender<T>) -> SessionMsg,
    ) -> Result<T, String> {
        ask_actor(&self.tx, SESSION_GONE, make).await
    }

    /// Process requests from the local server through the same dispatcher as
    /// socket clients. Shutdown normally signals the accept loop after replying.
    pub(crate) async fn request(self: &Arc<Self>, req: Request) -> Response {
        let shutdown = matches!(req, Request::Shutdown);
        let response = dispatch::dispatch(self, req).await;
        if shutdown {
            self.request_shutdown();
        }
        response
    }

    /// Keep the same bounded feed and replay boundary as socket observers.
    pub(crate) async fn observe(
        &self,
        pane: Option<(String, u64)>,
    ) -> Result<mpsc::Receiver<StreamEvent>, String> {
        let (sink, rx) = Sink::channel(None);
        if let Some((name, since)) = pane {
            self.subscribe_node(name, Some(since), sink).await?;
        } else {
            self.subscribe(
                Subscription {
                    filter: Filter::Structure,
                    client: None,
                    exclusive: false,
                    hangup: false,
                },
                sink,
            )
            .await?;
        }
        Ok(rx)
    }

    async fn session_req(&self, req: Request) -> Response {
        match session::ask_req(&self.tx, Origin::Client, req).await {
            Ok(resp) => resp,
            Err(e) => Response::Error(e),
        }
    }

    /// Tells the session that an event happened, so the hooks of that event run.
    fn event(&self, event: &'static str) {
        let _ = self
            .tx
            .send(SessionMsg::Hook(HookMsg::Event { event, pane: None }));
    }

    fn session_tx(&self) -> &mpsc::UnboundedSender<SessionMsg> {
        &self.tx
    }

    async fn resize_viewer(
        &self,
        target: String,
        owner: String,
        change: ViewerResize,
        connection: Option<Arc<()>>,
    ) -> Response {
        let request = ViewerSizeRequest {
            target,
            owner,
            change,
            connection,
        };
        match self
            .ask(|reply| SessionMsg::ResizeViewer(request, reply))
            .await
        {
            Ok(Ok(size)) => Response::ViewerSize(size),
            Ok(Err(error)) | Err(error) => Response::Error(error),
        }
    }

    async fn lookup(&self, target: &str) -> Result<PaneHandle, String> {
        let target = target.to_string();
        self.ask(|reply| SessionMsg::Lookup { target, reply })
            .await?
    }

    async fn subscribe_node(
        &self,
        name: String,
        since: Option<u64>,
        sink: Sink,
    ) -> Result<(), String> {
        self.ask(|reply| SessionMsg::SubscribeNode {
            name,
            since,
            sink,
            reply,
        })
        .await?
    }

    async fn subscribe(&self, sub: Subscription, sink: Sink) -> Result<(), String> {
        self.ask(|reply| SessionMsg::Subscribe { sub, sink, reply })
            .await
    }

    async fn idem_begin(&self, key: &str) -> Result<Claim<Response>, String> {
        let key = key.to_string();
        self.ask(|reply| SessionMsg::IdemBegin { key, reply }).await
    }

    fn idem_finish(&self, key: &str, value: Response) {
        let _ = self.tx.send(SessionMsg::IdemFinish {
            key: key.to_string(),
            value: Box::new(value),
        });
    }

    fn idem_abandon(&self, key: &str) {
        let _ = self.tx.send(SessionMsg::IdemAbandon {
            key: key.to_string(),
        });
    }

    fn request_shutdown(&self) {
        self.shutdown.send_replace(true);
    }

    fn shutdown_signal(&self) -> watch::Receiver<bool> {
        self.shutdown.subscribe()
    }
}

async fn send_message<S: AsyncStream>(
    framed: &mut Framed<S, LinesCodec>,
    msg: &DaemonMessage,
) -> bool {
    let mut line = Vec::new();
    if push_json_line(&mut line, msg).is_err() {
        return false;
    }
    framed.get_mut().write_all(&line).await.is_ok()
}

/// Appends `msg` as one line of the JSON protocol.
fn push_json_line(buf: &mut Vec<u8>, msg: &DaemonMessage) -> serde_json::Result<()> {
    let start = buf.len();
    let written = serde_json::to_writer(&mut *buf, msg);
    if written.is_err() {
        buf.truncate(start);
        return written;
    }
    buf.push(b'\n');
    Ok(())
}

/// Acknowledges a subscription and forwards its events until the subscriber or the stream ends.
async fn stream_events<S: AsyncStream>(
    framed: &mut Framed<S, LinesCodec>,
    registered: Result<(), String>,
    mut rx: mpsc::Receiver<StreamEvent>,
    backlog: Option<Arc<Backlog>>,
    binary: bool,
) {
    let _release = CloseOnDrop(backlog.clone());
    if let Err(e) = registered {
        send_message(framed, &DaemonMessage::Response(Response::Error(e))).await;
        return;
    }
    let accepted = if binary {
        Response::BinaryStream
    } else {
        Response::Ok
    };
    if !send_message(framed, &DaemonMessage::Response(accepted)).await {
        return;
    }
    if binary {
        stream_batches(framed.get_mut(), &mut rx, backlog.as_deref(), push_frame).await;
    } else {
        stream_batches(
            framed.get_mut(),
            &mut rx,
            backlog.as_deref(),
            push_json_event,
        )
        .await;
    }
}

/// Writes events until the subscriber leaves, every event already queued in one write. `encode`
/// appends one event to the batch.
async fn stream_batches<S: AsyncStream>(
    io: &mut S,
    rx: &mut mpsc::Receiver<StreamEvent>,
    backlog: Option<&Backlog>,
    encode: fn(&mut Vec<u8>, StreamEvent),
) {
    let mut buf = Vec::with_capacity(64 * 1024);
    let mut probe = [0u8; 64];
    loop {
        // A subscriber sends nothing after subscribing: input, or the end of its connection, means
        // it left, and the stream ends even when no event is due to show it.
        let first = tokio::select! {
            event = rx.recv() => match event {
                Some(event) => event,
                None => return,
            },
            read = io.read(&mut probe) => match read {
                Ok(0) | Err(_) => return,
                Ok(_) => continue,
            },
        };
        buf.clear();
        let mut count = 0;
        let mut next = Some(first);
        while let Some(event) = next.take() {
            encode(&mut buf, event);
            count += 1;
            if buf.len() < FRAME_BATCH {
                next = rx.try_recv().ok();
            }
        }
        if io.write_all(&buf).await.is_err() {
            return;
        }
        if let Some(backlog) = backlog {
            let now = now_ms();
            (0..count).for_each(|_| backlog.sent(now));
        }
    }
}

/// Bytes of frames gathered into one write while more events are already queued.
const FRAME_BATCH: usize = 256 * 1024;

/// Appends `event` as one line of JSON.
fn push_json_event(buf: &mut Vec<u8>, event: StreamEvent) {
    if let Err(e) = push_json_line(buf, &DaemonMessage::Event(event)) {
        error!("dropped an event that cannot be serialized: {}", e);
    }
}

/// Appends `event` as one frame: a big-endian u32 length, then its payload.
fn push_frame(buf: &mut Vec<u8>, event: StreamEvent) {
    let start = buf.len();
    buf.extend_from_slice(&[0; 4]);
    match wire::encode_event(&event, buf) {
        Ok(()) => {
            let len = (buf.len() - start - 4) as u32;
            buf[start..start + 4].copy_from_slice(&len.to_be_bytes());
        }
        Err(e) => {
            error!("dropped an event that cannot be framed: {}", e);
            buf.truncate(start);
        }
    }
}

/// Serves a `Subscribe` request for the rest of the connection.
async fn subscribe_node<S: AsyncStream>(
    state: &DaemonState,
    framed: &mut Framed<S, LinesCodec>,
    request: Request,
) {
    let Request::Subscribe {
        name,
        since,
        binary,
        active_window,
        layout,
        client,
        exclusive,
        hangup,
    } = request
    else {
        return;
    };
    let session_wide = Filter::subscriber(active_window, layout);
    let names_pane = name.is_some() || since.is_some();
    let terminal = !names_pane && active_window;
    let interactive = terminal && client.is_some();
    let backlog = terminal.then(|| state.pacing.track(now_ms()));
    let (sink, rx) = Sink::channel(backlog.clone());
    let registered = match (name, since) {
        _ if client.is_some() && names_pane => {
            Err("a client subscribes to the whole session".to_string())
        }
        (None, Some(_)) => Err("since requires a node name".to_string()),
        (Some(name), since) => state.subscribe_node(name, since, sink).await,
        (None, None) => {
            state
                .subscribe(
                    Subscription {
                        filter: session_wide,
                        client,
                        exclusive,
                        hangup,
                    },
                    sink,
                )
                .await
        }
    };
    let attached = terminal && registered.is_ok();
    if attached {
        state.event("client-attached");
    }
    {
        let _terminal = (interactive && attached).then(|| state.pacing.attach_terminal());
        stream_events(framed, registered, rx, backlog, binary).await;
    }
    if attached {
        state.event("client-detached");
    }
}

/// Runs a channel wait while the client stays connected. A client that closes its connection, or
/// sends anything more while it waits, gives the wait up, so no lock is handed to a client that is gone.
async fn wait_while_connected<S: AsyncStream>(
    state: &Arc<DaemonState>,
    framed: &mut Framed<S, LinesCodec>,
    req: Request,
) -> Option<Response> {
    tokio::select! {
        resp = dispatch::dispatch(state, req) => Some(resp),
        _ = framed.next() => None,
    }
}

struct ViewerConnection<'a> {
    state: &'a DaemonState,
    id: Option<Arc<()>>,
}

impl Drop for ViewerConnection<'_> {
    fn drop(&mut self) {
        if let Some(id) = self.id.take() {
            let _ = self.state.tx.send(SessionMsg::ResizeViewerClosed(id));
        }
    }
}

pub async fn handle_client<S: AsyncStream>(state: Arc<DaemonState>, stream: S) {
    let mut framed = Framed::with_capacity(stream, wire::line_codec(), wire::INITIAL_CAPACITY);
    let mut viewer = ViewerConnection {
        state: &state,
        id: None,
    };

    while let Some(line_res) = framed.next().await {
        let line = match line_res {
            Ok(l) => l,
            Err(e) => {
                error!("Error reading line from client: {}", e);
                break;
            }
        };

        if line.trim().is_empty() {
            continue;
        }

        let req: Request = match serde_json::from_str(&line) {
            Ok(r) => r,
            Err(e) => {
                let err = DaemonMessage::Response(Response::Error(format!(
                    "Invalid request JSON: {}",
                    e
                )));
                if !send_message(&mut framed, &err).await {
                    break;
                }
                continue;
            }
        };

        if !handle_request(&state, &mut framed, req, &mut viewer).await {
            break;
        }
    }
}

async fn handle_request<S: AsyncStream>(
    state: &Arc<DaemonState>,
    framed: &mut Framed<S, LinesCodec>,
    req: Request,
    viewer: &mut ViewerConnection<'_>,
) -> bool {
    #[cfg(unix)]
    if let Request::DirectRender(target) = req {
        Box::pin(direct_render::serve(state, framed, target)).await;
        return false;
    }
    if matches!(req, Request::Subscribe { .. }) {
        subscribe_node(state, framed, req).await;
        return false;
    }

    let shutdown = matches!(req, Request::Shutdown);
    let response = match req {
        Request::ResizeViewer {
            name,
            owner,
            change,
        } => {
            let connection = Arc::clone(viewer.id.get_or_insert_with(|| Arc::new(())));
            Some(
                state
                    .resize_viewer(name, owner, change, Some(connection))
                    .await,
            )
        }
        Request::Script(ScriptRequest::WaitFor { .. }) => {
            wait_while_connected(state, framed, req).await
        }
        req => Some(dispatch::dispatch(state, req).await),
    };
    let Some(response) = response else {
        return false;
    };
    if !send_message(framed, &DaemonMessage::Response(response)).await {
        return false;
    }
    if shutdown {
        state.request_shutdown();
    }
    !shutdown
}

/// Most clients one daemon serves at once; further connections wait in the socket backlog.
pub const MAX_CLIENTS: usize = 256;

/// Serves `endpoint` for `session` with `config`, keeping durable state under `state_dir`
/// (normally `store::session_dir(session)`).
pub async fn run_daemon(
    endpoint: &str,
    session: &str,
    state_dir: &Path,
    config: Config,
) -> std::io::Result<()> {
    run_daemon_with_limit(endpoint, session, state_dir, config, MAX_CLIENTS).await
}

/// `run_daemon` serving at most `max_clients` connections at once.
pub async fn run_daemon_with_limit(
    endpoint: &str,
    session: &str,
    state_dir: &Path,
    config: Config,
    max_clients: usize,
) -> std::io::Result<()> {
    let listener = IpcListener::bind(endpoint)?;
    info!("mpx daemon listening on {}", endpoint);
    let state = DaemonState::new(
        session.to_string(),
        endpoint.to_string(),
        config,
        state_dir.to_path_buf(),
    )
    .await;
    serve_bound(listener, state, max_clients).await;
    info!("mpx daemon on {} stopped", endpoint);
    Ok(())
}

/// Serve a socket reserved before starting the session. The host can run
/// multiple independent sessions without polling for their startup.
pub(crate) async fn serve_bound(
    listener: IpcListener,
    state: Arc<DaemonState>,
    max_clients: usize,
) {
    #[cfg(windows)]
    let mut listener = listener;
    let mut shutdown = state.shutdown_signal();

    let slots = Arc::new(Semaphore::new(max_clients));
    loop {
        let permit = tokio::select! {
            permit = Arc::clone(&slots).acquire_owned() => permit.expect("client slots are never closed"),
            _ = shutdown.wait_for(|stop| *stop) => break,
        };
        tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok(stream) => {
                    let state_clone = Arc::clone(&state);
                    tokio::spawn(async move {
                        handle_client(state_clone, stream).await;
                        drop(permit);
                    });
                }
                Err(e) => error!("Accept error: {}", e),
            },
            _ = shutdown.wait_for(|stop| *stop) => break,
        }
    }
}
