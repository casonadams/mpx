use std::time::Duration;

use crate::{
    client::Client,
    protocol::PROTOCOL,
    rex::{
        hosts::Profile,
        remote::{Endpoint, SshSocket},
    },
};
use serde_json::json;
use tokio::time::timeout;

const LIMIT: Duration = Duration::from_secs(8);

pub(super) struct RemoteAttachment {
    pub(super) host: String,
    pub(super) local: (String, String),
    pub(super) local_client: (String, Option<u32>),
    pub(super) _tunnel: Box<SshSocket>,
}

#[derive(Clone)]
pub(super) struct RemoteChoice {
    pub(super) name: String,
    endpoint: Endpoint,
}

pub(super) struct RemoteConnection {
    pub(super) name: String,
    pub(super) tunnel: Box<SshSocket>,
}

pub(super) fn endpoint(input: &str) -> Result<Endpoint, String> {
    let parsed = Endpoint::parse(input).map_err(|e| e.to_string())?;
    if parsed.is_ssh() && authority(&parsed.uri()).is_some() {
        Ok(parsed)
    } else {
        Err("Use the full SSH address from mpx server status, including its socket path.".into())
    }
}

fn authority(uri: &str) -> Option<&str> {
    let (host, path) = uri.strip_prefix("ssh://")?.split_once('/')?;
    (!host.is_empty() && !path.is_empty()).then_some(host)
}

pub(super) async fn list(profile: Profile) -> Result<Vec<RemoteChoice>, String> {
    let mut last = None;
    for address in &profile.endpoints {
        let attempt = async {
            let endpoint = endpoint(address)?;
            let mut control = endpoint
                .dial(false)
                .await
                .map_err(|e| e.to_string())?
                .control(LIMIT, "cli")
                .await
                .map_err(|e| e.to_string())?;
            let reply = control.call("session.list", json!({})).await;
            control.close().await;
            let reply = reply.map_err(|e| e.to_string())?;
            let host = authority(address).ok_or("Expected a full SSH address")?;
            let sessions = reply["sessions"].as_array().ok_or("Invalid session list")?;
            let choices = sessions
                .iter()
                .filter_map(|session| {
                    let name = session["label"].as_str()?.to_owned();
                    let socket = session["mpx_native_socket"].as_str()?;
                    let uri = Endpoint::Local(socket.into()).phone_address(host).ok()?;
                    Some(RemoteChoice {
                        name,
                        endpoint: Endpoint::parse(&uri).ok()?,
                    })
                })
                .collect();
            Ok(choices)
        };
        match timeout(LIMIT, attempt).await {
            Ok(Ok(choices)) => return Ok(choices),
            Ok(Err(error)) => last = Some(error),
            Err(_) => last = Some("SSH connection timed out".into()),
        }
    }
    Err(last.unwrap_or_else(|| "No SSH address is configured for this host.".into()))
}

impl RemoteChoice {
    pub(super) async fn open(&self) -> Result<RemoteConnection, String> {
        timeout(LIMIT, async {
            let tunnel = SshSocket::open(&self.endpoint, LIMIT)
                .await
                .map_err(|e| e.to_string())?;
            let info = Client::connect(tunnel.path()).await?.info().await?;
            if info.protocol != PROTOCOL {
                return Err(format!(
                    "The remote mpx daemon uses protocol {}; this mpx uses {PROTOCOL}.",
                    info.protocol
                ));
            }
            if info.name != self.name {
                return Err(
                    "The remote session changed. Refresh the host and select it again.".into(),
                );
            }
            Ok(RemoteConnection {
                name: info.name,
                tunnel: Box::new(tunnel),
            })
        })
        .await
        .map_err(|_| "Opening the remote session timed out".to_owned())?
    }
}
