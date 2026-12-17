//! The server owns only sessions it started. Existing mpx daemons are
//! discovered on demand and remain independent of the server lifetime.
use indexmap::IndexMap;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::{Mutex, RwLock, broadcast, watch};
use uuid::Uuid;

use super::session::Session;
use super::{Error, REVISION, Result};
use crate::config::Config;

#[derive(Clone)]
pub struct ServerOptions {
    /// Local filesystem socket or pipe, without a URI scheme.
    pub listen: String,
    /// Additional private endpoints for the same host, in command-line order.
    pub extra_listen: Vec<String>,
    /// Optional XDG runtime root for the Rex CLI's local process record.
    pub runtime_dir: Option<PathBuf>,
    pub socket_dir: PathBuf,
    pub state_dir: PathBuf,
    pub config: Config,
    pub shell: String,
    pub restore: bool,
    pub exit_empty: bool,
    pub limits: Limits,
    pub no_fs: bool,
    pub script_path: Option<PathBuf>,
    pub home: PathBuf,
    /// Executable search path for resume rules, in server lookup order.
    pub search: Arc<[PathBuf]>,
}

/// Resource limits apply to requests that would allocate new processes.
/// A zero disables the corresponding policy limit. Frame and layout
/// validation still apply independently of these options.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub sessions: usize,
    pub windows: usize,
    pub panes: usize,
    pub blocks: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            sessions: 64,
            windows: 64,
            panes: 64,
            blocks: 1024,
        }
    }
}

impl Limits {
    pub fn check(
        &self,
        sessions: usize,
        windows: usize,
        panes: usize,
        blocks: usize,
    ) -> Result<()> {
        for (count, limit, kind) in [
            (sessions, self.sessions, "session"),
            (windows, self.windows, "window"),
            (panes, self.panes, "pane"),
            (blocks, self.blocks, "block"),
        ] {
            if limit != 0 && count > limit {
                return Err(Error::conflict(format!("{kind} limit reached ({limit})")));
            }
        }
        Ok(())
    }
}

impl ServerOptions {
    pub fn endpoint(&self) -> String {
        if cfg!(windows) {
            format!("npipe://{}", self.listen)
        } else {
            format!("unix://{}", self.listen)
        }
    }
}

pub(super) type SharedSession = Arc<Mutex<Session>>;

pub(super) struct Host {
    pub opts: ServerOptions,
    desktop_restart: bool,
    log: Option<super::logs::Log>,
    pub instance: String,
    pub host_id: String,
    pub started: String,
    pub sessions: RwLock<IndexMap<String, SharedSession>>,
    pub creating: Mutex<()>,
    pub created: Mutex<crate::daemon::idempotency::IdemCache<Result<Value>>>,
    pub directory_lock: Mutex<()>,
    pub scripts: RwLock<Arc<super::script::Scripts>>,
    pub rules: watch::Sender<Arc<[super::resume::Rule]>>,
    pub events: broadcast::Sender<Arc<Notice>>,
    pub stop: watch::Sender<bool>,
    pub clients: Mutex<super::peers::Clients>,
    pub prompts: super::prompt::Router,
    pub streams: Mutex<super::data::Streams>,
    pub focus: Mutex<super::actions::History>,
    pub closed: Mutex<super::undo::History>,
    pub expiration: tokio::sync::Notify,
    pub client_expiration: tokio::sync::Notify,
    pub observation: tokio::sync::Notify,
}

pub(super) struct Notice {
    pub target: Option<Vec<String>>,
    pub session: String,
    pub block: bool,
    pub payload: Value,
}

pub(super) fn now() -> String {
    time::OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .expect("current timestamp")
}

impl Host {
    pub fn log(&self, level: tracing::Level, message: &'static str) {
        if let Some(log) = &self.log {
            log.event(level, message)
        }
    }
    pub fn new(
        opts: ServerOptions,
        log: Option<super::logs::Log>,
        desktop_restart: bool,
    ) -> Result<Arc<Self>> {
        let host_id = super::persist::host_id(&opts)?;
        let scripts = super::script::Scripts::initial(opts.script_path.as_deref());
        Ok(Arc::new(Self {
            log,
            desktop_restart,
            rules: watch::channel(scripts.rules.clone()).0,
            scripts: RwLock::new(Arc::new(scripts)),
            opts,
            host_id,
            instance: Uuid::new_v4().to_string(),
            started: now(),
            sessions: RwLock::default(),
            creating: Mutex::new(()),
            created: Mutex::default(),
            directory_lock: Mutex::new(()),
            events: broadcast::channel(512).0,
            stop: watch::channel(false).0,
            clients: Mutex::default(),
            prompts: Default::default(),
            streams: Mutex::default(),
            focus: Mutex::default(),
            closed: Mutex::default(),
            expiration: tokio::sync::Notify::new(),
            client_expiration: tokio::sync::Notify::new(),
            observation: tokio::sync::Notify::new(),
        }))
    }

    pub async fn get(&self, id: &str) -> Result<SharedSession> {
        self.sessions
            .read()
            .await
            .get(id)
            .cloned()
            .ok_or_else(|| Error {
                code: "session_not_found",
                status: 404,
                message: "session not found".into(),
            })
    }
    pub async fn all(&self) -> Vec<SharedSession> {
        self.sessions.read().await.values().cloned().collect()
    }

    pub async fn list(&self) -> Vec<Value> {
        let mut sessions = Vec::new();
        for s in self.all().await {
            sessions.push(s.lock().await.summary());
        }
        sessions
    }

    pub async fn status(&self) -> Value {
        let (transport, admission) = if cfg!(windows) {
            ("npipe", "local")
        } else {
            ("unix", "peer_credentials")
        };
        let config = {
            let scripts = self.scripts.read().await;
            let info = &scripts.layer["config"];
            json!({"generation":info["generation"],"hash":info["hash"]})
        };
        let listeners:Vec<_> = std::iter::once(&self.opts.listen)
            .chain(&self.opts.extra_listen)
            .enumerate()
            .map(|(i,path)| {
                let mut listener=json!({"endpoint":format!("{transport}://{path}"),"addresses":[path],
                    "transport":transport,"admission":admission});
                if i==0 {listener["primary"]=json!(true);}
                listener
            }).collect();
        let mut status = json!({"pid":std::process::id(),"instance_id":self.instance,"host_id":self.host_id,"started_at":self.started,
            "exit_empty":self.opts.exit_empty,"session_count":self.sessions.read().await.len(),
            "tailscale":{"state":"disabled","allow_tailnet_members":false},"pairing":{"state":"off"},
            "api_revision":REVISION,"config":config,
            "listeners":listeners});
        if self.desktop_restart {
            status["mpx_desktop_restart"] = json!(true);
        }
        if let Some(path) = self.log.as_ref().and_then(|l| l.filename()) {
            status["log_path"] = json!(path)
        }
        status
    }

    pub fn emit(&self, session: &str, kind: &str, payload: Value) {
        let _ = self.events.send(Arc::new(Notice {
            target: None,
            session: session.into(),
            block: payload["event"]["type"] == "block_event",
            payload: json!({"type":kind,"payload":payload}),
        }));
    }

    pub fn event(&self, sid: &str, name: &str, payload: Value) {
        self.emit(
            sid,
            "session_event",
            json!({"session_id":sid,"event":{"type":name,"payload":payload}}),
        );
    }

    pub async fn changed(&self, session: &mut Session) {
        self.started_blocks(session);
        let next = super::events::Windows::read(session);
        session.announced.announce(next, self, &session.ids.id);
        self.event(
            &session.ids.id,
            "session_view_changed",
            json!({"revision":session.ids.revision}),
        );
        if let Err(e) = self.save(session).await {
            tracing::error!("saving session identity: {e}");
        }
    }
}
