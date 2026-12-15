use std::any::Any;
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use tokio::io::AsyncWriteExt;
use tokio::net::UnixStream;
use tokio::sync::SemaphorePermit;
use tokio::time::timeout;
use tokio_util::codec::{Framed, LinesCodec};

use super::{DaemonState, send_message, session::SessionMsg};
use crate::ipc::{
    AsyncStream,
    terminal::{self, Loan, TIMEOUT},
};
use crate::keys::KeyPolicy;
use crate::node::direct_render::DirectRender;
use crate::node::render_terminal::RenderTerminal;
use crate::protocol::{DaemonMessage, DirectRenderTarget, PaneId, Request, Response};

struct Lease<'a> {
    terminal: Arc<RenderTerminal>,
    client: String,
    pane: PaneId,
    _permit: SemaphorePermit<'a>,
}

pub(super) struct Keys {
    pub client: String,
    // Native attachments use their registration time. A shared attachment
    // is checked against its live Rex control connection before activation.
    pub created_ms: Option<u64>,
    pub pane: PaneId,
    pub touch: bool,
    pub policy: KeyPolicy,
    pub bytes: Vec<u8>,
}

struct Keyboard {
    loan: Loan,
    allowed: String,
    policy: KeyPolicy,
    created_ms: Option<u64>,
    touched: Option<Instant>,
}

impl Drop for Lease<'_> {
    fn drop(&mut self) {
        self.terminal.revoke();
    }
}

pub(super) async fn serve<S: AsyncStream>(
    state: &DaemonState,
    framed: &mut Framed<S, LinesCodec>,
    target: DirectRenderTarget,
) {
    let started = match reserve(state) {
        Ok(permit) => start(state, target, permit, None).await,
        Err(e) => Err(e),
    };
    let lease = match started {
        Ok(lease) => lease,
        Err(err) => {
            send_message(framed, &DaemonMessage::Response(Response::Error(err))).await;
            return;
        }
    };
    if !send_message(framed, &DaemonMessage::Response(Response::Ok)).await {
        return;
    }
    let mut keyboard = None;
    loop {
        let line = tokio::select! {
            biased;
            line = framed.next() => match line {
                Some(Ok(line)) => line,
                _ => return,
            },
            input = next_input(&lease, keyboard.as_ref()), if keyboard.is_some() => {
                keyboard = match (keyboard.take(), input) {
                    (Some(k), Some(bytes)) => k.route(state, &lease, bytes).await,
                    _ => None,
                };
                continue;
            }
        };
        match serde_json::from_str(&line) {
            Ok(Request::Ping) => {
                let reply = if lease.terminal.running() {
                    Response::Pong
                } else {
                    Response::Error("renderer revoked".into())
                };
                if !send_message(framed, &DaemonMessage::Response(reply)).await {
                    return;
                }
            }
            Ok(Request::DirectKeys {
                allowed,
                policy,
                created_ms,
            }) if keyboard.is_none() => {
                let allowed_here = lease.terminal.running() && valid_keys(&allowed);
                let Ok(loan) = accept_keyboard(framed, &lease, allowed_here).await else {
                    return;
                };
                keyboard = loan.map(|loan| Keyboard {
                    loan,
                    allowed,
                    policy,
                    created_ms: Some(created_ms),
                    touched: None,
                });
            }
            _ => {
                // Relinquish both descriptors before the TUI enters a
                // prompt, switches sessions, or restores terminal modes.
                drop(keyboard);
                drop(lease);
                send_message(framed, &DaemonMessage::Response(Response::Ok)).await;
                return;
            }
        }
    }
}

fn valid_keys(allowed: &str) -> bool {
    !allowed.is_empty()
        && allowed.len() <= 95
        && allowed.bytes().all(|b| (b' '..=b'~').contains(&b))
}

async fn accept_keyboard<S: AsyncStream>(
    framed: &mut Framed<S, LinesCodec>,
    lease: &Lease<'_>,
    allowed: bool,
) -> Result<Option<Loan>, ()> {
    let reject = DaemonMessage::Response(Response::Error("keyboard unavailable".into()));
    let accepted = DaemonMessage::Response(Response::Ok);
    let local = (framed.get_ref() as &dyn Any).is::<UnixStream>();
    if !allowed || !local || !framed.read_buffer().is_empty() {
        return send_message(framed, &reject)
            .await
            .then_some(None)
            .ok_or(());
    }
    if !send_message(framed, &accepted).await {
        return Err(());
    }
    let socket = (framed.get_ref() as &dyn Any)
        .downcast_ref::<UnixStream>()
        .ok_or(())?;
    let loan = timeout(TIMEOUT, Loan::accept(socket, lease.terminal.display()))
        .await
        .map_err(|_| ())?
        .ok()
        .filter(|_| lease.terminal.running());
    let reply = if loan.is_some() { &accepted } else { &reject };
    send_message(framed, reply).await.then_some(loan).ok_or(())
}

async fn next_input(lease: &Lease<'_>, keyboard: Option<&Keyboard>) -> Option<Vec<u8>> {
    let keyboard = keyboard?;
    let mut buf = [0; terminal::CHUNK];
    tokio::select! {
        biased;
        () = lease.terminal.revoked() => None,
        n = terminal::read(&keyboard.loan.tty, &mut buf) => {
            let n = n.ok()?;
            (n != 0).then(|| buf[..n].to_vec())
        }
    }
}

impl Keyboard {
    async fn route(
        mut self,
        state: &DaemonState,
        lease: &Lease<'_>,
        bytes: Vec<u8>,
    ) -> Option<Self> {
        if bytes
            .iter()
            .all(|b| (b' '..=b'~').contains(b) && self.allowed.as_bytes().contains(b))
        {
            let touch = self
                .touched
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(1));
            let keys = Box::new(Keys {
                client: lease.client.clone(),
                pane: lease.pane,
                created_ms: self.created_ms,
                policy: self.policy,
                bytes: bytes.clone(),
                touch,
            });
            match state
                .ask(|reply| SessionMsg::DirectKeys { keys, reply })
                .await
            {
                Ok(true) => {
                    if touch {
                        self.touched = Some(Instant::now());
                    }
                    return Some(self);
                }
                Err(_) => return None,
                // A shared workspace can be refocused by another client.
                // Never send stale input to the new active pane.
                Ok(false) if self.created_ms.is_none() => return None,
                Ok(false) => {}
            }
        }
        // Return the entire original read, including any prefix of an
        // escape sequence. The TUI finishes it using the same descriptor.
        drop(self.loan.tty);
        let _ = timeout(TIMEOUT, self.loan.fallback.write_all(&bytes)).await;
        None
    }
}

fn reserve(state: &DaemonState) -> Result<SemaphorePermit<'_>, String> {
    state
        .render_terminal
        .try_acquire()
        .map_err(|_| "Direct renderer is already attached".into())
}

async fn start<'a>(
    state: &'a DaemonState,
    target: DirectRenderTarget,
    permit: SemaphorePermit<'a>,
    keyboard: Option<&Loan>,
) -> Result<Lease<'a>, String> {
    let (width, height) = target.size;
    crate::clients::check_size(width, height)?;
    let mut panes = target.panes;
    panes.sort_unstable_by_key(|(_, rect, _)| rect.y);
    let mut bottom = 0;
    for (_, rect, _) in &panes {
        if rect.x != 0
            || rect.width != width
            || rect.height == 0
            || rect.y < bottom
            || rect.y.saturating_add(rect.height) > height
        {
            return Err("Direct rendering requires full-width, nonoverlapping panes".into());
        }
        bottom = rect.y + rect.height;
    }
    if panes.iter().filter(|(.., active)| *active).count() != 1 {
        return Err("Direct rendering requires one focused pane".into());
    }
    let terminal =
        RenderTerminal::open(&target.tty).map_err(|err| format!("Cannot open terminal: {err}"))?;
    if let Some(loan) = keyboard {
        loan.check_display(terminal.display())
            .map_err(|e| e.to_string())?;
    }
    terminal
        .check_size(width, height)
        .map_err(|err| format!("Terminal size changed: {err}"))?;
    let mut lease = Lease {
        terminal,
        client: target.tty.to_string_lossy().into_owned(),
        pane: 0,
        _permit: permit,
    };
    for (name, rect, focused) in panes {
        let pane = state.lookup(&name).await?;
        if focused {
            lease.pane = pane.id();
        }
        if !pane.pty()
            || !pane
                .direct_render(DirectRender::new(
                    Arc::clone(&lease.terminal),
                    rect,
                    focused,
                ))
                .await?
        {
            return Err(format!("Pane {name} is no longer at its displayed size"));
        }
    }
    if !lease.terminal.activate() {
        return Err("The renderer was revoked while attaching".into());
    }
    Ok(lease)
}

/// Temporary display for one verified, attached workspace client. The
/// native and workspace protocols use exactly the same PTY, renderer,
/// focus checks and keyboard fallback. Only the control lifetime differs.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) async fn workspace(
    state: &DaemonState,
    socket: &mut UnixStream,
    name: String,
    size: (u16, u16),
    allowed: String,
    policy: KeyPolicy,
) -> Result<(), String> {
    use std::os::fd::AsRawFd;
    use tokio::io::AsyncReadExt;
    if !valid_keys(&allowed) || size.1 < 2 {
        return Err("invalid display request".into());
    }
    let (lease, mut keyboard) = timeout(TIMEOUT, async {
        // Another viewer may already own the renderer. In that case the
        // new TUI keeps both its descriptors and its existing frame.
        let permit = reserve(state)?;
        socket.write_all(b"K").await.map_err(|e| e.to_string())?;
        let loan = Loan::receive(socket).await.map_err(|e| e.to_string())?;
        let tty = crate::clients::tty_path(loan.tty.get_ref().as_raw_fd())
            .ok_or("missing input terminal")?;
        let rect = crate::layout::Rect::new(0, 0, size.0, size.1 - 1);
        let target = DirectRenderTarget {
            tty: tty.into(),
            size,
            panes: vec![(name, rect, true)],
        };
        let lease = start(state, target, permit, Some(&loan)).await?;
        let keyboard = Keyboard {
            loan,
            allowed,
            policy,
            created_ms: None,
            touched: None,
        };
        Ok::<_, String>((lease, keyboard))
    })
    .await
    .map_err(|e| e.to_string())??;

    loop {
        let bytes = tokio::select! {
            biased;
            _ = socket.read_u8() => break,
            input = next_input(&lease,Some(&keyboard)) => input,
        };
        let Some(bytes) = bytes else { break };
        let Some(next) = keyboard.route(state, &lease, bytes).await else {
            break;
        };
        keyboard = next;
    }
    Ok(())
}
