//! Short-lived control connections only. A background tray never attaches
//! to a session, competes for terminal dimensions, or keeps a PTY alive.
use super::sessions;
use mpx::rex::{
    cli::{self, Args},
    remote::{Control, Endpoint},
};
use serde_json::json;

mod review;
pub use review::Review;
const CHANGED: &str = "The server or its sessions changed. Refresh and try again.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Running {
    instance: String,
    host: String,
    api: u64,
    restartable: bool,
    pub sessions: u64,
    pub version: String,
}

pub(super) type Status = Option<Result<Option<Running>, String>>;

pub(super) fn title(status: &Status) -> String {
    match status {
        None => "Checking local server…".into(),
        Some(Ok(None)) => "Local server stopped".into(),
        Some(Ok(Some(s))) => format!("mpx {} running · {}", s.version, sessions(s.sessions)),
        Some(Err(_)) => "Local server unavailable".into(),
    }
}

impl Running {
    pub(super) fn stop_label(&self) -> String {
        match self.sessions {
            0 => "Disconnect Clients and Stop".into(),
            n => format!("Stop and End {}", sessions(n)),
        }
    }
}

#[derive(Clone, Debug)]
pub enum Request {
    Inspect,
    Start,
    Stop(Running),
    Confirmed(Review),
}

/// Only an explicit Start or confirmed Restart can launch a process.
pub async fn manage(local: Endpoint, action: Request) -> Result<Option<Running>, String> {
    let restart = match &action {
        Request::Confirmed(plan) if plan.restart => Some(plan.server.clone()),
        _ => None,
    };
    let outcome = execute(&local, action).await?;
    if let Some(old) = restart {
        return review::restart(&local, &old).await;
    }
    Ok(outcome)
}

async fn execute(local: &Endpoint, action: Request) -> Result<Option<Running>, String> {
    let Some(mut control) = open(local, matches!(action, Request::Start)).await? else {
        return if matches!(action, Request::Confirmed(_)) {
            Err(CHANGED.into())
        } else {
            Ok(None)
        };
    };
    let result = request(&mut control, local, action).await;
    control.close().await;
    result
}

async fn open(local: &Endpoint, start: bool) -> Result<Option<Control>, String> {
    if !matches!(local, Endpoint::Local(_)) {
        return Err("Choose a local mpx server".into());
    }
    let timeout = if start { "6s" } else { "2s" };
    let args = Args::parse(&[
        format!("--server={}", local.uri()),
        format!("--timeout={timeout}"),
        "server".into(),
        if start { "start" } else { "status" }.into(),
    ])
    .map_err(|e| e.message)?;
    match cli::open(&args, std::slice::from_ref(local), "cli", start).await {
        Ok((control, _)) => Ok(Some(control)),
        Err(e) if !start && e.code == "socket_unavailable" => Ok(None),
        Err(e) => Err(e.message),
    }
}

async fn request(
    control: &mut Control,
    local: &Endpoint,
    action: Request,
) -> Result<Option<Running>, String> {
    let running = inspect(control, local).await?;
    match action {
        Request::Stop(expected) if running == expected => (),
        Request::Confirmed(plan) if plan.server == running => {
            if Review::read(control, local, running, plan.restart).await? != plan {
                return Err(CHANGED.into());
            }
        }
        Request::Stop(_) | Request::Confirmed(_) => return Err(CHANGED.into()),
        _ => return Ok(Some(running)),
    }
    control
        .call("server.stop", json!({}))
        .await
        .map_err(|e| e.message)?;
    Ok(None)
}

async fn inspect(control: &mut Control, local: &Endpoint) -> Result<Running, String> {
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
    Ok(Running {
        host: status["host_id"]
            .as_str()
            .filter(|id| !id.is_empty())
            .ok_or("Missing host identity")?
            .to_owned(),
        api: status["api_revision"]
            .as_u64()
            .ok_or("Missing server API version")?,
        restartable: status["mpx_desktop_restart"].as_bool() == Some(true),
        instance: status["instance_id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or("Missing server identity")?
            .to_owned(),
        sessions: status["session_count"]
            .as_u64()
            .ok_or("Missing session count")?,
        version: version.into(),
    })
}
