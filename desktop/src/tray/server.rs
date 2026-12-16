//! Short-lived control connections only. A background tray never attaches
//! to a session, competes for terminal dimensions, or keeps a PTY alive.
use mpx::rex::{
    cli::{self, Args},
    remote::{Control, Endpoint},
};
use serde_json::json;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Running {
    instance: String,
    pub sessions: u64,
    pub version: String,
}

#[derive(Clone, Debug)]
pub enum Request {
    Inspect,
    Start,
    Stop(Running),
}

/// Only Start may launch a server. A stale menu must never stop a replacement
/// server, a forwarded connection, or a different Rex installation.
pub async fn manage(local: Endpoint, action: Request) -> Result<Option<Running>, String> {
    if !matches!(local, Endpoint::Local(_)) {
        return Err("Choose a local mpx server".into());
    }
    let start = matches!(action, Request::Start);
    let timeout = if start { "6s" } else { "2s" };
    let args = Args::parse(&[
        format!("--server={}", local.uri()),
        format!("--timeout={timeout}"),
        "server".into(),
        if start { "start" } else { "status" }.into(),
    ])
    .map_err(|e| e.message)?;
    let mut control = match cli::open(&args, std::slice::from_ref(&local), "cli", start).await {
        Ok((control, _)) => control,
        Err(e) if !start && e.code == "socket_unavailable" => return Ok(None),
        Err(e) => return Err(e.message),
    };
    let result = request(&mut control, &local, action).await;
    control.close().await;
    result
}

async fn request(
    control: &mut Control,
    local: &Endpoint,
    action: Request,
) -> Result<Option<Running>, String> {
    let status = control
        .call("server.status", json!({}))
        .await
        .map_err(|e| e.message)?;
    if !local.is_local_listener(&status) {
        return Err("The server is not listening on this local address".into());
    }
    let version = control
        .call("server.version", json!({}))
        .await
        .map_err(|e| e.message)?;
    let version = version["rex_version"]
        .as_str()
        .and_then(|s| s.strip_prefix("mpx-"))
        .ok_or("This address is in use by another application")?;
    let running = Running {
        instance: status["instance_id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or("Missing server identity")?
            .to_owned(),
        sessions: status["session_count"]
            .as_u64()
            .ok_or("Missing session count")?,
        version: version.into(),
    };
    if let Request::Stop(expected) = action {
        if running != expected {
            return Err("The server or its sessions changed. Refresh and try again.".into());
        }
        control
            .call("server.stop", json!({}))
            .await
            .map_err(|e| e.message)?;
        return Ok(None);
    }
    Ok(Some(running))
}
