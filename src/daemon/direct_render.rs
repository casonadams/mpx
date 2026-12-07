use std::sync::Arc;

use futures_util::StreamExt;
use tokio::sync::SemaphorePermit;
use tokio_util::codec::{Framed, LinesCodec};

use super::{DaemonState, send_message};
use crate::ipc::AsyncStream;
use crate::node::direct_render::DirectRender;
use crate::node::render_terminal::RenderTerminal;
use crate::protocol::{DaemonMessage, DirectRenderTarget, Response};

struct Lease<'a> {
    terminal: Arc<RenderTerminal>,
    _permit: SemaphorePermit<'a>,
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
    let lease = match start(state, target).await {
        Ok(lease) => lease,
        Err(err) => {
            send_message(framed, &DaemonMessage::Response(Response::Error(err))).await;
            return;
        }
    };
    if send_message(framed, &DaemonMessage::Response(Response::Ok)).await {
        // Any further message relinquishes the terminal; EOF does so without an acknowledgement.
        let pause = framed.next().await;
        drop(lease);
        if matches!(pause, Some(Ok(_))) {
            send_message(framed, &DaemonMessage::Response(Response::Ok)).await;
        }
    }
}

async fn start(state: &DaemonState, target: DirectRenderTarget) -> Result<Lease<'_>, String> {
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
    let permit = state
        .render_terminal
        .try_acquire()
        .map_err(|_| "Direct renderer is already attached")?;
    let terminal =
        RenderTerminal::open(&target.tty).map_err(|err| format!("Cannot open terminal: {err}"))?;
    terminal
        .check_size(width, height)
        .map_err(|err| format!("Terminal size changed: {err}"))?;
    let lease = Lease {
        terminal,
        _permit: permit,
    };
    for (name, rect, focused) in panes {
        let pane = state.lookup(&name).await?;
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
