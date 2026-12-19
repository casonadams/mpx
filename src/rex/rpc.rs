//! Dispatch a single ordered control request. The session lock protects its
//! revision and public ids, never another session's PTYs or data connection.
use super::data::Source;
use super::host::Host;
use super::peers::Connection;
use super::session::Session;
use super::{CREATOR, Error, REVISION, Result, flag, required, targets::Index};
use serde_json::{Value, json};
use std::{sync::Arc, time::Instant};

impl Host {
    pub async fn call(
        self: &Arc<Self>,
        c: &mut Connection,
        method: &str,
        payload: &Value,
    ) -> Result<Value> {
        use crate::daemon::idempotency::Claim;
        // Other clients can destroy an attached session. Destroy + undo
        // reuses its public id, but never the old attachment or ownership.
        if !c.joined.is_empty() {
            let clients = self.clients.lock().await;
            let active = &clients.find(&c.id)?.connection.joined;
            c.joined.retain(|sid| active.contains(sid));
        }
        if !matches!(
            method,
            "session.create"
                | "session.new_window"
                | "session.new_split"
                | "session.new_block"
                | "session.new_layer"
        ) || payload["idempotency_key"].is_null()
        {
            return self.execute(c, method, payload).await;
        }
        // Share only the result of explicitly keyed creation requests.
        // A dropped connection can never cause input to run a second time.
        let id = required(payload, "idempotency_key")?;
        if id.len() > 256 || id.contains(char::is_control) {
            return Err(Error::bad("invalid idempotency key"));
        }
        let sid = if method == "session.create" {
            ""
        } else {
            let sid = required(payload, "session_id")?;
            self.attached(c, sid).await?;
            sid
        };
        let key = format!("{method}\0{sid}\0{id}");
        let claim = self.created.lock().await.begin(&key, Instant::now());
        match claim {
            Claim::Cached(result) => result,
            Claim::Wait(rx) => rx
                .await
                .ok()
                .flatten()
                .ok_or_else(|| Error::internal("creation interrupted"))?,
            Claim::Busy => Err(Error::conflict("too many pending creations")),
            Claim::Run => {
                let result = self.execute(c, method, payload).await;
                self.created
                    .lock()
                    .await
                    .finish(&key, result.clone(), Instant::now());
                result
            }
        }
    }

    async fn execute(
        self: &Arc<Self>,
        c: &mut Connection,
        method: &str,
        payload: &Value,
    ) -> Result<Value> {
        let empty = json!({});
        let p = if payload.is_null() { &empty } else { payload };
        if !p.is_object() {
            return Err(Error::bad("expected an object"));
        }
        if let Some(action) = super::copy::action(method, p) {
            return self.begin_transfer(c, method, p, action).await;
        }
        match method {
            "hosts.list" | "hosts.put" | "hosts.remove" => self.directory(method, p).await,
            "server.status" => Ok(self.status().await),
            "server.version" => Ok(version()),
            // No supported, non-prompting provider of macOS privacy decisions.
            // An empty list is the protocol's "cannot determine" response.
            "server.apple.privacy_status" => Ok(json!({"services":[]})),
            "server.apple.grant_file_access" => {
                if self.opts.no_fs {
                    return Err(Error::missing("file access is disabled"));
                }
                super::copy::check_access(p).await
            }
            "server.whoami" => {
                let principal = self.clients.lock().await.find(&c.id)?.principal.clone();
                #[cfg(unix)]
                let account = principal["uid"]
                    .as_u64()
                    .and_then(|id| u32::try_from(id).ok())
                    .and_then(crate::account::username)
                    .unwrap_or_else(|| principal["uid"].to_string());
                #[cfg(windows)]
                let account = std::env::var("USERNAME").unwrap_or_default();
                Ok(json!({"principal":principal,"account":account}))
            }
            "server.stop" => {
                if flag(p, "if_idle", false)? {
                    self.stop_when_idle(1).await?;
                }
                Ok(json!({}))
            }
            "session.list" | "session.attach_all" => {
                if method == "session.attach_all" {
                    self.subscribe(c, p).await?;
                }
                self.discover().await;
                Ok(json!({"sessions":self.list().await}))
            }
            "session.bootstrap" => self.bootstrap(c, p).await,
            "session.create" => self.create_session(p).await,
            "session.mpx_open_native" => self.open_native(p).await,
            "session.move" => {
                let sid = required(p, "session_id")?;
                self.attached(c, sid).await?;
                self.reorder(sid, p).await
            }
            "session.new_window" | "session.new_split" | "session.new_block"
            | "session.new_layer" => {
                let sid = required(p, "session_id")?;
                // Serialize resource checks with creation, always before
                // acquiring an individual session. Input and streams for
                // other sessions do not wait for this gate.
                let _guard = self.creating.lock().await;
                let total = self.block_count().await;
                let shared = self.attached(c, sid).await?;
                let mut s = shared.lock().await;
                if method == "session.new_block" && p["flavor"] == super::copy::FLAVOR {
                    return self.fs_block(&mut s, p, total);
                }
                let plan = s.creation(method, p, &self.opts.endpoint(), &self.opts.shell)?;
                plan.check(&s, self.opts.limits, total)?;
                let before = s.active_block().ok().map(|b| b.id.clone());
                let result = s.create(plan).await?;
                self.started_blocks(&mut s);
                for id in result["block_ids"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .chain(result.get("block_id"))
                    .filter_map(Value::as_str)
                {
                    self.event(sid, "block_created", json!({"block_id":id}));
                    if c.joined.contains(sid) {
                        let block = s.block_mut(id)?;
                        block
                            .claims
                            .change(&c.id, super::ownership::Action::Request);
                        self.event(
                            sid,
                            "block_owner_changed",
                            json!({"block_id":id,"owner":c.id,"reason":"create"}),
                        );
                    }
                }
                self.focus.lock().await.record(&s, before);
                self.changed(&mut s).await;
                Ok(result)
            }
            "session.attach" => {
                let view = self.join(c, required(p, "session_id")?).await?;
                Ok(json!({"client_id":c.id,"view":view}))
            }
            "session.detach" => {
                self.detach(c, required(p, "session_id")?).await?;
                Ok(json!({}))
            }
            "target.resolve" | "target.complete" => {
                self.lookup(p, method == "target.complete").await
            }
            "client.list" | "client.inspect" | "client.set_label" | "client.reply" => {
                self.client_method(c, method, p).await
            }
            "client.keymap" => self.keymap(c, p).await,
            "client.set_script" => self.set_script(c, p).await,
            "server.config_reload" => self.reload_scripts().await,
            "client.action" if !required(p, "action")?.contains('.') => self.run_action(c, p).await,
            "client.key" => self.run_key(c, p).await,
            "focus_history.reverse" => self.reverse(c, p).await,
            "help.all" => Ok(self.help()),
            "block_creator.list" => Ok(self.creators()),
            "mpx.sessions" => self.endpoints().await,
            "session.destroy" => self.destroy_session(c, p, false).await,
            "session.mpx_close_last" => self.destroy_session(c, p, true).await,
            "session.transfer_window" => self.transfer_window(c, p).await,
            "client.undo_close" => self.undo(c, p).await,
            "block.close" | "session.close_window" => self.close_layout(c, p, method).await,
            _ if method.starts_with("session.")
                || method.starts_with("block.")
                || method.starts_with("com.superlogical.terminal.")
                || method.starts_with("com.superlogical.onboarding.")
                || matches!(method, "client.key" | "data.connect" | "client.action") =>
            {
                let sid = required(p, "session_id")?;
                let shared = self.attached(c, sid).await?;
                let mut s = shared.lock().await;
                self.session_method(c, &mut s, method, p).await
            }
            _ => Err(Error::method(method)),
        }
    }

    pub(super) async fn attached(
        &self,
        c: &Connection,
        sid: &str,
    ) -> Result<super::host::SharedSession> {
        let session = self.get(sid).await?;
        if c.all.is_none() && !c.joined.contains(sid) {
            return Err(Error::conflict("connection is not attached to the session"));
        }
        Ok(session)
    }

    async fn endpoints(&self) -> Result<Value> {
        let mut rows = Vec::new();
        for s in self.all().await {
            let s = s.lock().await;
            rows.push(json!({"session_id":s.ids.id,"endpoint":s.endpoint,"instance":s.tree.instance,"label":s.tree.workspace.name}));
        }
        Ok(json!({"sessions":rows}))
    }

    async fn lookup(self: &Arc<Self>, p: &Value, complete: bool) -> Result<Value> {
        self.discover().await;
        let mut index = Index::default();
        for s in self.all().await {
            let s = s.lock().await;
            let detached: Vec<_> = s
                .ids
                .blocks
                .values()
                .filter(|b| s.window_id(b).is_none())
                .map(|b| s.describe(b))
                .chain(s.files.list(&s.host))
                .collect();
            index.add(&s.view(), &detached);
        }
        for client in self.clients.lock().await.connected() {
            index.client(
                &client.connection.id,
                &client.info,
                client.connection.joined.iter().cloned().collect(),
            );
        }
        index.search(p, complete)
    }

    async fn session_method(
        &self,
        c: &Connection,
        s: &mut Session,
        method: &str,
        p: &Value,
    ) -> Result<Value> {
        if s.hidden {
            return Err(Error::missing("session not found"));
        }
        let sid = &s.ids.id;
        if p["block_id"]
            .as_str()
            .is_some_and(|id| s.files.contains(id))
        {
            return self.file_method(s, p, method).await;
        }
        let version = s.ids.revision;
        let before = method
            .starts_with("session.")
            .then(|| s.active_block().ok().map(|b| b.id.clone()))
            .flatten();
        let result = match method {
            "client.action" => return self.block_action(c, s, p).await,
            "session.view" => return Ok(s.view()),
            "session.help" => return Ok(self.help()),
            "session.list_clients" => return self.client_method(c, method, p).await,
            "session.list_blocks" => return Ok(json!({"blocks":s.list_blocks()})),
            "session.describe_block" => {
                let block = s.block(required(p, "block_id")?)?;
                let api = if block.walkthrough.is_some() {
                    super::onboarding::api()
                } else {
                    self.terminal_api()
                };
                return Ok(json!({"block":s.describe(block),"api":api}));
            }
            "session.own_block" | "session.disown_block" => {
                if !c.joined.contains(sid) {
                    return Err(Error::bad("join the session to claim a block"));
                }
                let action = if method == "session.own_block" {
                    super::ownership::Action::claim(p)?
                } else {
                    super::ownership::Action::Disown
                };
                return self.ownership(s, &c.id, p, action).await;
            }
            "data.connect" => {
                if !c.joined.contains(sid) {
                    return Err(Error::conflict("join the session to open data"));
                }
                let b = s.block(required(p, "block_id")?)?;
                if b.walkthrough.is_some() {
                    return Err(Error::bad("this block has no data stream"));
                }
                return self.ticket(c, sid, &b.id, p).await;
            }
            _ if method.starts_with("com.superlogical.onboarding.")
                || (method == "block.method"
                    && s.block(required(p, "block_id")?)?.walkthrough.is_some()) =>
            {
                return self.onboarding(s, method, p).await;
            }
            "client.key" | "block.event" | "block.method" => {
                return self.terminal(c, s, method, p).await;
            }
            _ if method.starts_with("com.superlogical.terminal.") => {
                return self.terminal(c, s, method, p).await;
            }
            "session.mpx_break_pane" => s.break_pane(p, self.opts.limits).await,
            "session.float_block"
            | "session.set_layer_state"
            | "session.close_layer"
            | "session.lower_layer"
            | "session.raise_layer"
            | "session.resize_layer" => s.layer_edit(method, p).await,
            _ => s.edit(method, p).await,
        };
        if s.ids.revision != version {
            self.focus.lock().await.record(s, before);
            self.changed(s).await;
        }
        result
    }

    async fn ticket(&self, c: &Connection, sid: &str, bid: &str, p: &Value) -> Result<Value> {
        let user = self.clients.lock().await.find(&c.id)?.principal["uid"]
            .as_u64()
            .unwrap_or_default() as u32;
        let source = Source {
            user,
            client: c.id.clone(),
            session: sid.into(),
            block: bid.into(),
            data_ref: required(p, "data_ref_id")?.into(),
            protocol: p["subprotocol"].as_str().map(String::from),
        };
        self.streams.lock().await.issue(source, Instant::now())
    }

    async fn bootstrap(self: &Arc<Self>, c: &mut Connection, p: &Value) -> Result<Value> {
        self.subscribe(c, p).await?;
        self.discover().await;
        let sessions = self.list().await;
        let mut result = json!({"client_id":c.id,"server_status":self.status().await,
            "attach_all":{"sessions":sessions},"selected_session":null});
        let explicit = p["attach_session_ids"].as_array();
        let mut attached = Vec::new();
        if let Some(ids) = explicit {
            for id in ids {
                let sid = id
                    .as_str()
                    .ok_or_else(|| Error::bad("invalid session id"))?;
                if let Some(s) = sessions.iter().find(|s| s["session_id"] == sid)
                    && !attached.contains(&s)
                {
                    attached.push(s);
                }
            }
        } else if let Some(s) = sessions
            .iter()
            .find(|s| s["session_id"] == p["preferred_session_id"])
            .or(sessions.first())
        {
            attached.push(s);
        }
        let filters = p["data_tickets"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        if filters.len() > 8 {
            return Err(Error::bad("too many ticket requests"));
        }
        for f in filters {
            required(f, "creator_name")?;
            required(f, "data_ref_id")?;
        }
        let mut joined = Vec::new();
        let mut tickets = Vec::new();
        for s in attached {
            let sid = required(s, "session_id")?;
            let view = self.join(c, sid).await?;
            if let Some(w) = view["windows"].as_array().and_then(|v| {
                v.iter()
                    .find(|w| w["window_id"] == view["active_window_id"])
            }) {
                for layer in w["layers"].as_array().into_iter().flatten() {
                    use super::workspace::{Visibility, visibility};
                    let visible = visibility(w, layer);
                    if matches!(visible, Visibility::Hidden) {
                        continue;
                    }
                    for b in layer["blocks"].as_array().into_iter().flatten() {
                        if b["creator_name"] != CREATOR
                            || matches!(visible,Visibility::Zoom(id) if b["block_id"]!=id)
                        {
                            continue;
                        }
                        for f in filters.iter().filter(|f| f["creator_name"] == CREATOR) {
                            let bid = required(b, "block_id")?;
                            let mut ticket = self.ticket(c, sid, bid, f).await?;
                            ticket["session_id"] = json!(sid);
                            ticket["block_id"] = json!(bid);
                            ticket["data_ref_id"] = f["data_ref_id"].clone();
                            if let Some(proto) = f.get("subprotocol") {
                                ticket["subprotocol"] = proto.clone()
                            }
                            tickets.push(ticket);
                        }
                    }
                }
            }
            joined.push(json!({"session":s,"view":view}));
        }
        if explicit.is_some() {
            result["attached_sessions"] = Value::Array(joined);
        } else if let Some(first) = joined.pop() {
            result["selected_session"] = first;
        }
        if !tickets.is_empty() {
            result["data_tickets"] = Value::Array(tickets);
        }
        Ok(result)
    }
}

pub(super) fn version() -> Value {
    build_info(
        option_env!("MPX_BUILD_COMMIT"),
        option_env!("MPX_BUILD_EPOCH"),
        option_env!("MPX_BUILD_DIRTY"),
    )
}

/// Both the command line and server report the same build metadata. An
/// unpublished checkout need not have a VCS id or a declared build time.
pub fn build_info(commit: Option<&str>, epoch: Option<&str>, dirty: Option<&str>) -> Value {
    use time::{OffsetDateTime, format_description::well_known::Rfc3339};
    let os = if cfg!(target_os = "macos") {
        "darwin"
    } else {
        std::env::consts::OS
    };
    let arch = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "amd64",
        v => v,
    };
    let mut info = json!({"rex_version":concat!("mpx-",env!("CARGO_PKG_VERSION")),"platform":format!("{os}_{arch}"),"api_revision":REVISION});
    if let Some(id) =
        commit.filter(|s| (7..=64).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        info["commit"] = json!(id);
        if let Some(dirty) = dirty.and_then(|s| s.parse::<bool>().ok()) {
            info["dirty"] = json!(dirty);
        }
    }
    if let Some(built) = epoch
        .and_then(|s| s.parse().ok())
        .and_then(|t| OffsetDateTime::from_unix_timestamp(t).ok())
        .and_then(|t| t.format(&Rfc3339).ok())
    {
        info["built_at"] = json!(built);
    }
    info
}
