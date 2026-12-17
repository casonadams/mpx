//! The sole network boundary is the SSH server chosen by the operator.
//! Require a private socket directory and the same OS user on local IPC.
use super::host::Host;
mod control;
use super::{CONTROL, Error, MAX_MESSAGE, Result, ServerOptions, TERMINAL, help};
use crate::ipc::{AsyncStream, IpcListener};
use control::control;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::io::Cursor;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{self, AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use tokio::time::{Instant, timeout};
use tokio_tungstenite::tungstenite::{
    self, Message,
    handshake::server::{ErrorResponse, Request, Response},
    http::{HeaderValue, StatusCode, header},
    protocol::{CloseFrame, WebSocketConfig, frame::coding::CloseCode},
};
use tokio_tungstenite::{WebSocketStream, accept_hdr_async_with_config};

const HANDSHAKE: Duration = Duration::from_secs(5);
const SEND_TIMEOUT: Duration = Duration::from_secs(15);

impl From<tungstenite::Error> for Error {
    fn from(e: tungstenite::Error) -> Self {
        // No further requests are safe on a failed transport. A frame or
        // handshake error can also contain arbitrary remote text.
        Self::internal(match e {
            tungstenite::Error::Capacity(_) => "WebSocket message exceeds connection limits",
            tungstenite::Error::Protocol(_) => "WebSocket protocol error or connection reset",
            _ => "WebSocket connection closed",
        })
    }
}

#[cfg(unix)]
fn check_path(path: &std::path::Path) -> Result<()> {
    use std::os::unix::fs::MetadataExt;
    if !path.is_absolute() {
        return Err(Error::bad("a local socket must be an absolute path"));
    }
    let Some(parent) = path.parent() else {
        return Err(Error::bad("missing socket parent"));
    };
    match std::fs::symlink_metadata(parent) {
        Ok(m) if !m.is_dir() || m.uid() != unsafe { libc::getuid() } || m.mode() & 0o077 != 0 => {
            Err(Error::bad(format!(
                "socket directory {} must be private to the current user (0700)",
                parent.display()
            )))
        }
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

/// Run the local daemon until the stop request, the supplied shutdown signal,
/// or (when enabled) destruction of its last session.
pub async fn serve(opts: ServerOptions, until: impl Future<Output = ()>) -> Result<()> {
    serve_with_log(opts, until, None, false, false).await
}

pub(super) async fn serve_with_log(
    opts: ServerOptions,
    until: impl Future<Output = ()>,
    mut log: Option<super::logs::Log>,
    activated: bool,
    desktop_restart: bool,
) -> Result<()> {
    #[cfg(unix)]
    check_path(&opts.socket_dir.join("session"))?;
    let mut paths = std::collections::HashSet::new();
    for path in std::iter::once(&opts.listen).chain(&opts.extra_listen) {
        #[cfg(unix)]
        check_path(std::path::Path::new(path))?;
        crate::ipc::check_endpoint(path)?;
        if !paths.insert(std::path::Path::new(path)) {
            return Err(Error::bad("duplicate server endpoint"));
        }
    }
    let _lease = super::persist::try_lease(&opts.state_dir.join("rex"))?
        .ok_or_else(|| Error::conflict("server state directory is in use"))?;
    #[cfg(unix)]
    let listener = if activated {
        IpcListener::activated(&opts.listen)?
    } else {
        IpcListener::bind(&opts.listen)?
    };
    #[cfg(windows)]
    let listener = {
        if activated {
            return Err(Error::bad("systemd requires a Unix socket"));
        }
        IpcListener::bind(&opts.listen)?
    };
    // Bind every address before loading any sessions. If a later bind fails,
    // dropping the earlier listeners releases only sockets created here.
    let mut sockets = vec![listener];
    for path in &opts.extra_listen {
        sockets.push(IpcListener::bind(path)?);
    }
    let mut incoming = futures_util::stream::select_all(sockets.iter_mut().map(|socket| {
        Box::pin(futures_util::stream::unfold(socket, |socket| async move {
            Some((socket.accept().await, socket))
        }))
    }));
    if let Some(log) = &mut log {
        log.start()?;
    }
    let host = Host::new(opts, log, desktop_restart)?;
    // This sidecar is consumed only by a separate Rex CLI. A missing
    // runtime root, or an existing file we don't own, must not prevent
    // normal control calls and SSH sessions.
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    let _record = host.opts.runtime_dir.as_ref().and_then(|root| {
        super::runtime::Registration::publish(root, &host.opts.endpoint(), &host.instance)
            .inspect_err(|_| host.log(tracing::Level::WARN, "Rex runtime record unavailable"))
            .ok()
    });
    host.load().await?;
    host.log(tracing::Level::INFO, "server ready");
    let slots = Arc::new(Semaphore::new(256));
    let mut tasks = JoinSet::new();
    let mut stop = host.stop.subscribe();
    let observer = host.clone();
    let mut shutdown = stop.clone();
    tasks.spawn(async move {
        tokio::select! {
            _=observer.observe_terminals()=>(),
            _=shutdown.wait_for(|v| *v)=>(),
        }
    });
    let expiry = host.expire_closes();
    tokio::pin!(expiry);
    let clients = host.expire_clients();
    tokio::pin!(clients);
    tokio::pin!(until);
    loop {
        tokio::select! {
            _=&mut until => break,
            _=&mut expiry => break,
            _=&mut clients => break,
            _=async {let _=stop.wait_for(|v|*v).await;}=>break,
            Some(_)=tasks.join_next(),if !tasks.is_empty()=>(),
            Some(result)=incoming.next()=>{
                let stream = result?;
                let Ok(slot)=slots.clone().try_acquire_owned() else {host.log(tracing::Level::WARN,"connection limit reached"); continue};
                #[cfg(unix)]
                let principal = {
                    let Ok(cred) = stream.peer_cred() else {continue};
                    if cred.uid()!=unsafe {libc::getuid()} {continue}
                    json!({"kind":"peer","transport":"unix","display":format!("uid {}",cred.uid()),
                        "uid":cred.uid(),"gid":cred.gid(),"pid":cred.pid()})
                };
                #[cfg(windows)]
                let principal=json!({"kind":"peer","transport":"npipe","display":"local user"});
                host.log(tracing::Level::DEBUG,"local connection accepted");
                let host=host.clone();
                tasks.spawn(async move {
                    let _slot=slot;
                    if let Err(e)=connection(stream,host,principal).await {
                        tracing::debug!("client disconnected: {}",e.code);
                    }
                });
            }
        }
    }
    host.stop.send_replace(true);
    // Finish in-flight mutations before saving the final catalog.
    let _ = timeout(Duration::from_secs(3), async {
        while tasks.join_next().await.is_some() {}
    })
    .await;
    tasks.shutdown().await;
    host.shutdown().await;
    host.log(tracing::Level::INFO, "server stopped");
    Ok(())
}

async fn connection<S: AsyncStream>(stream: S, host: Arc<Host>, principal: Value) -> Result<()> {
    let (read, mut write) = io::split(stream);
    let mut read = BufReader::new(read);
    let mut request = Vec::new();
    let end = Instant::now() + HANDSHAKE;
    tokio::time::timeout_at(end, async {
        let mut rd = (&mut read).take(16 * 1024);
        while !request.ends_with(b"\r\n\r\n") {
            if rd.read_until(b'\n', &mut request).await? == 0 {
                return Err(Error::bad("invalid HTTP headers"));
            }
        }
        Result::<()>::Ok(())
    })
    .await
    .map_err(|_| Error::bad("HTTP timeout"))??;
    let text = std::str::from_utf8(&request).map_err(|_| Error::bad("invalid HTTP request"))?;
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    if let Some(header) = text.strip_prefix(super::display::PREFIX) {
        if !read.buffer().is_empty() {
            return Err(Error::bad("unexpected data after display request"));
        }
        let mut stream = read.into_inner().unsplit(write);
        let socket = (&mut stream as &mut dyn std::any::Any)
            .downcast_mut::<tokio::net::UnixStream>()
            .ok_or_else(|| Error::bad("display requires local IPC"))?;
        return super::display::serve(socket, &host, &principal, header).await;
    }
    let mut lines = text.lines();
    let mut start = lines.next().unwrap_or_default().split_ascii_whitespace();
    if start.next() != Some("GET")
        || lines.any(|l| {
            l.split_once(':')
                .is_some_and(|(k, _)| k.trim().eq_ignore_ascii_case("origin"))
        })
    {
        return http(
            &mut write,
            "403 Forbidden",
            "application/json",
            r#"{"error":"local clients only"}"#,
        )
        .await;
    }
    let path = start
        .next()
        .unwrap_or_default()
        .split('?')
        .next()
        .unwrap_or_default();
    let supported: &[&'static str] = match path {
        "/api/control" => &[CONTROL],
        "/api/data" => &[super::copy::PROTOCOL, TERMINAL, super::REFLOW],
        "/api/help" => {
            let mut document = host.help();
            document["http"] = super::help::http();
            return http(
                &mut write,
                "200 OK",
                "application/json",
                &document.to_string(),
            )
            .await;
        }
        "/llms.txt" => {
            return http(
                &mut write,
                "200 OK",
                "text/plain; charset=utf-8",
                &help::manual(),
            )
            .await;
        }
        "/llms.html" => {
            return http(
                &mut write,
                "200 OK",
                "text/html; charset=utf-8",
                &format!("<pre>{}</pre>", help::manual()),
            )
            .await;
        }
        _ => {
            return http(
                &mut write,
                "404 Not Found",
                "application/json",
                r#"{"error":"not found"}"#,
            )
            .await;
        }
    };
    let stream = io::join(Cursor::new(request).chain(read), write);
    let config = WebSocketConfig::default()
        .read_buffer_size(16 * 1024)
        .write_buffer_size(0)
        .max_frame_size(Some(MAX_MESSAGE))
        .max_message_size(Some(MAX_MESSAGE))
        .max_write_buffer_size(2 * MAX_MESSAGE);
    let mut protocol = "";
    let ws = tokio::time::timeout_at(
        end,
        accept_hdr_async_with_config(
            stream,
            |req: &Request, res: Response| negotiate(req, res, supported, &mut protocol),
            Some(config),
        ),
    )
    .await
    .map_err(|_| Error::bad("upgrade timeout"))??;
    if protocol == CONTROL {
        control(ws, host, principal).await
    } else {
        super::stream::serve(
            ws,
            host,
            protocol,
            principal["uid"].as_u64().unwrap_or_default() as u32,
        )
        .await
    }
}

async fn http(
    w: &mut (impl io::AsyncWrite + Unpin),
    status: &str,
    mime: &str,
    body: &str,
) -> Result<()> {
    let headers = format!(
        "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Type: {mime}\r\nContent-Length: {}\r\n\r\n",
        body.len()
    );
    timeout(SEND_TIMEOUT, async {
        w.write_all(headers.as_bytes()).await?;
        w.write_all(body.as_bytes()).await
    })
    .await
    .map_err(|_| Error::bad("send timeout"))??;
    Ok(())
}

// The WebSocket callback fixes the error response type.
#[allow(clippy::result_large_err)]
fn negotiate(
    req: &Request,
    mut res: Response,
    supported: &[&'static str],
    selected: &mut &'static str,
) -> std::result::Result<Response, ErrorResponse> {
    let requested = |protocol| {
        req.headers()
            .get_all(header::SEC_WEBSOCKET_PROTOCOL)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(','))
            .any(|s| s.trim() == protocol)
    };
    let Some(&protocol) = supported
        .iter()
        .find(|&&s| requested(s))
        .filter(|_| !req.headers().contains_key(header::ORIGIN))
    else {
        let mut error = ErrorResponse::new(Some("unsupported subprotocol".into()));
        *error.status_mut() = StatusCode::BAD_REQUEST;
        return Err(error);
    };
    *selected = protocol;
    res.headers_mut().insert(
        header::SEC_WEBSOCKET_PROTOCOL,
        HeaderValue::from_static(protocol),
    );
    Ok(res)
}

pub(super) fn keepalive() -> tokio::time::Interval {
    let period = Duration::from_secs(120);
    let mut timer = tokio::time::interval_at(Instant::now() + period, period);
    timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    timer
}

pub(super) async fn send<S: AsyncStream>(ws: &mut WebSocketStream<S>, msg: Message) -> Result<()> {
    timeout(SEND_TIMEOUT, ws.send(msg))
        .await
        .map_err(|_| Error::bad("client stalled"))??;
    Ok(())
}

pub(super) async fn first<S: AsyncStream>(ws: &mut WebSocketStream<S>) -> Result<Message> {
    timeout(HANDSHAKE, async {
        while let Some(msg) = ws.next().await {
            match msg? {
                Message::Ping(_) | Message::Pong(_) => continue,
                other => return Ok(other),
            }
        }
        Err(Error::bad("missing hello"))
    })
    .await
    .map_err(|_| Error::bad("hello timeout"))?
}

pub(super) fn close(code: CloseCode, reason: &'static str) -> Message {
    Message::Close(Some(CloseFrame {
        code,
        reason: reason.into(),
    }))
}
