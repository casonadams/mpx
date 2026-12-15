//! A separate connection to the same local server can borrow a terminal.
//! A display request carries no terminal path. Both sides bind the socket
//! to their existing control peer, then transfer descriptors with SCM_RIGHTS.
use super::{Error, Result, host::Host, remote::Endpoint};
use crate::keys::KeyPolicy;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::net::UnixStream;

pub(super) const PREFIX: &str = "MPX-RENDER/1 ";

#[derive(Deserialize, Serialize)]
pub(super) struct Request {
    pub instance: String,
    pub client: String,
    pub session: String,
    pub block: String,
    pub size: (u16, u16),
    pub allowed: String,
    pub policy: KeyPolicy,
}

/// Never give a descriptor to a tunnel, a named profile's replacement,
/// or another program that happens to implement the public Rex API.
pub(super) async fn connect(ep: &Endpoint, control: &UnixStream, pid: u32) -> Option<UnixStream> {
    let Endpoint::Local(path) = ep else {
        return None;
    };
    let peer = control.peer_cred().ok()?;
    if pid != u32::try_from(peer.pid()?).ok()? {
        return None;
    }
    #[cfg(target_os = "macos")]
    let image = super::terminal::process::executable(pid).0?;
    #[cfg(target_os = "linux")]
    let image = std::path::PathBuf::from(format!("/proc/{pid}/exe"));
    use std::os::unix::fs::MetadataExt;
    let file = std::fs::metadata(image).ok()?;
    let this = std::fs::metadata(std::env::current_exe().ok()?).ok()?;
    if (file.dev(), file.ino()) != (this.dev(), this.ino()) {
        return None;
    }
    let next = UnixStream::connect(path).await.ok()?;
    let check = next.peer_cred().ok()?;
    (peer.uid() == check.uid() && peer.pid() == check.pid()).then_some(next)
}

pub(super) async fn serve(
    socket: &mut UnixStream,
    host: &Host,
    principal: &Value,
    header: &str,
) -> Result<()> {
    let req: Request = serde_json::from_str(header)?;
    let mut events = host.events.subscribe();
    let mut stop = host.stop.subscribe();
    {
        let clients = host.clients.lock().await;
        let peer = clients.find(&req.client)?;
        if host.instance != req.instance
            || !principal["pid"].is_number()
            || *principal != peer.principal
            || peer.info["kind"] != "app"
            || peer.info["name"] != "mpx"
            || !peer.connection.joined.contains(&req.session)
        {
            return Err(Error::bad("display client changed"));
        }
    }
    let session = host.get(&req.session).await?;
    let (state, target) = {
        let session = session.lock().await;
        let block = session.active_block()?;
        if block.id != req.block || block.walkthrough.is_some() {
            return Err(Error::bad("display target changed"));
        }
        let state = session
            .client
            .daemon()
            .ok_or_else(|| Error::bad("external session"))?;
        (state.clone(), block.target())
    };
    let display = crate::daemon::direct_render::workspace(
        &state,
        socket,
        target,
        req.size,
        req.allowed,
        req.policy,
    );
    tokio::pin!(display);
    loop {
        tokio::select! {
            biased;
            _ = stop.wait_for(|v| *v) => break,
            event = events.recv() => {
                let Ok(event) = event else { break };
                if event.target.as_ref().is_some_and(|list| list.contains(&req.client))
                    || event.payload["type"] == "keymap_changed"
                    || (event.session == req.session && !event.block)
                    || (event.payload["type"] == "client_left" && event.payload["payload"]["client_id"] == req.client)
                {
                    break;
                }
            }
            result = &mut display => return result.map_err(Error::internal),
        }
    }
    Ok(())
}
