use super::edit::Creation;
use super::host::Host;
use super::persist::{Saved, valid_name};
use super::session::{Identity, Session};
use super::{Error, Result, label};
use crate::client::Client;
use crate::daemon::{self, DaemonState};
use crate::ipc::{self, IpcListener, SessionEndpoint};
use crate::protocol::StreamEvent;
use futures_util::{StreamExt, stream};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Mutex, mpsc};
use tokio::time::timeout;

type Observer = mpsc::Receiver<StreamEvent>;

impl Host {
    /// Each socket has one identity for its entire life. Discovery never
    /// starts a missing native session or sends a command to a stale socket.
    pub async fn discover(self: &Arc<Self>) {
        let _guard = self.creating.lock().await;
        let mut known = self.closed.lock().await.endpoints();
        for s in self.all().await {
            known.push(s.lock().await.endpoint.clone());
        }
        let natives = ipc::list_sessions(&self.opts.socket_dir)
            .into_iter()
            .filter(|native| {
                !known.contains(&native.endpoint) && native.endpoint != self.opts.listen
            });
        let mut probes = stream::iter(natives)
            .map(|native| {
                timeout(
                    Duration::from_millis(300),
                    self.connect(native, None, Identity::default()),
                )
            })
            .buffer_unordered(8);
        while let Some(result) = probes.next().await {
            if let Ok(Ok((session, observer))) = result {
                self.publish(session, observer).await;
            }
        }
    }

    async fn connect(
        &self,
        native: SessionEndpoint,
        daemon: Option<Arc<DaemonState>>,
        mut ids: Identity,
    ) -> Result<(Session, Observer)> {
        let (mut client, observer, expected) = if let Some(state) = daemon {
            let observer = state.observe(None).await?;
            (Client::local(state), observer, None)
        } else {
            let mut watch = Client::connect(&native.endpoint).await?;
            let instance = watch.session_tree().await?.instance;
            let observer = watch.watch_structure().await?;
            (
                Client::connect(&native.endpoint).await?,
                observer,
                Some(instance),
            )
        };
        let tree = client.session_tree().await?;
        if let Some(instance) = expected {
            if tree.instance != instance {
                return Err(Error::conflict("session changed during discovery"));
            }
        } else {
            // Restoring can allocate different native numbers. A saved name
            // is only matched here, on boot of the corresponding snapshot.
            for (name, pane) in &tree.panes {
                if let Some(b) = ids.blocks.get_mut(name) {
                    b.pane = *pane
                }
            }
        }
        Ok((
            Session::new(client, native, tree, self.host_id.clone(), ids),
            observer,
        ))
    }

    fn session_options(
        &self,
        saved: &Saved,
    ) -> Result<(
        crate::config::Config,
        std::path::PathBuf,
        daemon::SessionMode,
    )> {
        Ok(if let Some(native) = &saved.native {
            let config = match &native.config {
                Some(path) => crate::config::Config::load_file(path)?,
                None => crate::cli::load_config(None).map_err(Error::bad)?,
            };
            (
                config,
                native.state_dir.clone(),
                daemon::SessionMode::Native,
            )
        } else {
            let mut config = self.opts.config.clone();
            config.session.restore = self.opts.restore;
            config.resume.clear();
            config.window.renumber_windows = true;
            (
                config,
                self.session_dir(&saved.ids.id),
                daemon::SessionMode::Shared {
                    durable: self.opts.restore,
                    restore: super::resume::Restore {
                        rules: self.rules.subscribe(),
                        search: self.opts.search.clone(),
                        shell: self.opts.shell.clone(),
                        endpoint: self.opts.endpoint(),
                        home: self.opts.home.clone(),
                    },
                },
            )
        })
    }

    async fn start(&self, saved: Saved, fresh: bool) -> Result<(Session, Observer)> {
        let endpoint = ipc::endpoint_in(&self.opts.socket_dir, &saved.name);
        ipc::check_endpoint(&endpoint)?;
        let (mut config, dir, mode) = self.session_options(&saved)?;
        config.session.restore &= self.opts.restore && !fresh;
        let listener = IpcListener::bind(&endpoint)?;
        let state = DaemonState::boot(saved.label, endpoint.clone(), config, dir, mode).await;
        let task = tokio::spawn(daemon::serve_bound(
            listener,
            state.clone(),
            daemon::MAX_CLIENTS,
        ));
        let result = self
            .connect(
                SessionEndpoint {
                    name: saved.name,
                    endpoint,
                },
                Some(state),
                saved.ids,
            )
            .await;
        match result {
            Ok((mut session, observer)) => {
                session.native = saved.native;
                Ok((session, observer))
            }
            Err(error) => {
                task.abort();
                Err(error)
            }
        }
    }

    pub async fn load(self: &Arc<Self>) -> Result<()> {
        for saved in self.files()? {
            match self.start(saved, false).await {
                Ok((session, observer)) => self.publish(session, observer).await,
                Err(e) => tracing::warn!("could not restore mpx session: {e}"),
            }
        }
        self.discover().await;
        Ok(())
    }

    pub(super) async fn open_native(self: &Arc<Self>, p: &Value) -> Result<Value> {
        use super::persist::{NativeSettings, valid_native_name};
        use serde::Deserialize;

        let name = super::required(p, "name")?;
        let fresh = super::flag(p, "fresh", false)?;
        let native =
            NativeSettings::deserialize(&p["settings"]).map_err(|e| Error::bad(e.to_string()))?;
        if !valid_native_name(name)
            || !native.state_dir.is_absolute()
            || native.config.as_ref().is_some_and(|p| !p.is_absolute())
        {
            return Err(Error::bad("invalid native session name or settings path"));
        }
        let _guard = self.creating.lock().await;
        if *self.stop.borrow() {
            return Err(Error::conflict("server is stopping"));
        }
        let endpoint = ipc::endpoint_in(&self.opts.socket_dir, name);
        let all = self.all().await;
        for existing in &all {
            let session = existing.lock().await;
            if session.endpoint == endpoint {
                return if fresh {
                    Err(Error::conflict(format!(
                        "session '{name}' is already running"
                    )))
                } else {
                    Ok(json!({"session_id":session.ids.id}))
                };
            }
            if session
                .native
                .as_ref()
                .is_some_and(|s| s.state_dir == native.state_dir)
            {
                return Err(Error::conflict("session state directory is in use"));
            }
        }
        let count = all.len() + self.closed.lock().await.session_count() + 1;
        self.opts
            .limits
            .check(count, 0, 0, self.block_count().await)?;
        let saved = Saved {
            name: name.into(),
            label: name.into(),
            ids: Identity::default(),
            native: Some(native),
        };
        let (mut session, observer) = self.start(saved, fresh).await?;
        if let Err(e) = self.save(&session).await {
            let _ = session.client.shutdown().await;
            return Err(e);
        }
        let result = json!({"session_id":session.ids.id});
        self.publish(session, observer).await;
        Ok(result)
    }

    pub async fn create_session(self: &Arc<Self>, p: &Value) -> Result<Value> {
        let mut plans = Vec::new();
        if let Some(windows) = p.get("initial_windows").filter(|v| !v.is_null()) {
            let windows = windows
                .as_array()
                .ok_or_else(|| Error::bad("expected initial_windows array"))?;
            if windows.len() > 128 {
                return Err(Error::bad("too many initial windows"));
            }
            for window in windows {
                plans.push(Creation::window(
                    window,
                    &self.opts.endpoint(),
                    &self.opts.shell,
                )?);
            }
        }
        let _guard = self.creating.lock().await;
        if *self.stop.borrow() {
            return Err(Error::conflict("server is stopping"));
        }
        let adding = plans
            .iter()
            .map(|plan| plan.plan.blocks.len())
            .sum::<usize>();
        let panes = plans
            .iter()
            .map(|plan| plan.plan.blocks.len())
            .max()
            .unwrap_or(0);
        let sessions =
            self.sessions.read().await.len() + self.closed.lock().await.session_count() + 1;
        self.opts.limits.check(
            sessions,
            plans.len(),
            panes,
            self.block_count().await + adding,
        )?;
        let ids = Identity::default();
        let generated = format!("mpx-{}", &ids.id[ids.id.len() - 8..]);
        let label = label(p, "label", &generated)?;
        let ep = ipc::endpoint_in(&self.opts.socket_dir, &label);
        let name = if valid_name(&label)
            && ipc::check_endpoint(&ep).is_ok()
            && !ipc::list_sessions(&self.opts.socket_dir)
                .iter()
                .any(|s| s.name.eq_ignore_ascii_case(&label))
        {
            label.clone()
        } else {
            generated
        };
        let (mut session, observer) = self
            .start(
                Saved {
                    name,
                    label,
                    ids,
                    native: None,
                },
                false,
            )
            .await?;
        let mut windows = Vec::new();
        for creation in plans {
            match session.create(creation).await {
                Ok(w) => windows.push(w),
                Err(e) => {
                    let _ = session.client.shutdown().await;
                    return Err(e);
                }
            }
        }
        if let Err(e) = self.save(&session).await {
            let _ = session.client.shutdown().await;
            return Err(e);
        }
        let mut answer = json!({"session_id":session.ids.id});
        if !windows.is_empty() {
            answer["initial_windows"] = Value::Array(windows)
        }
        self.publish(session, observer).await;
        Ok(answer)
    }

    async fn publish(self: &Arc<Self>, mut s: Session, mut events: Observer) {
        self.started_blocks(&mut s);
        s.announced = super::events::Windows::read(&s);
        let id = s.ids.id.clone();
        let summary = s.summary();
        let shared = Arc::new(Mutex::new(s));
        self.sessions
            .write()
            .await
            .insert(id.clone(), shared.clone());
        self.emit(&id, "session_created", json!({"session":summary}));
        self.observation.notify_one();
        let weak = Arc::downgrade(self);
        let mut stop = self.stop.subscribe();
        tokio::spawn(async move {
            loop {
                let event = tokio::select! {
                    _=stop.changed()=>return,
                    next=events.recv()=>next,
                };
                let Some(host) = weak.upgrade() else { return };
                let Some(event) = event else { break };
                let mut s = shared.lock().await;
                if s.hidden {
                    continue;
                }
                let exited = match &event {
                    StreamEvent::Reported {
                        name,
                        pane_id,
                        kind,
                        payload,
                    } => {
                        let block = s
                            .ids
                            .blocks
                            .get(name)
                            .filter(|b| b.pane == *pane_id)
                            .or_else(|| {
                                s.retired
                                    .iter()
                                    .rev()
                                    .find(|b| b.name == *name && b.pane == *pane_id)
                            });
                        let Some(b) = block else { continue };
                        if kind == "program_resume_changed" {
                            let bid = b.id.clone();
                            let target = b.target();
                            let event = host
                                .resume_change(&mut s.client, target, payload.as_ref().clone())
                                .await;
                            host.block_event(&id, &bid, kind, event);
                            continue;
                        }
                        host.block_event(&id, &b.id, kind, payload.as_ref());
                        if kind != "child_exited" {
                            continue;
                        }
                        let bid = b.id.clone();
                        if let Ok(b) = s.block_mut(&bid)
                            && let Some(t) = &mut b.tracking
                        {
                            t.ended(&host, &id, &bid);
                        }
                        Some(bid)
                    }
                    // Explicit closes are reported by the editing operation.
                    // Native clients can also remove a pane independently.
                    StreamEvent::Exit { name, .. } => s.ids.blocks.get(name).map(|b| b.id.clone()),
                    StreamEvent::Respawned { name } => s.ids.blocks.get(name).map(|b| b.id.clone()),
                    StreamEvent::Layout | StreamEvent::Spawned { .. } | StreamEvent::Lagged => None,
                    _ => continue,
                };
                match s.refresh().await {
                    Ok(true) => host.changed(&mut s).await,
                    Ok(false) => (),
                    Err(_) => break,
                }
                // An exited pane keeps its native id on respawn. A new
                // program starts a new byte stream even at the same size.
                if let StreamEvent::Respawned { name } = &event
                    && let Some(b) = s.ids.blocks.get_mut(name)
                    && exited.as_ref() == Some(&b.id)
                {
                    let (target, bid) = (b.target(), b.id.clone());
                    if let Some(t) = b.tracking.as_mut() {
                        t.restarted(&host, &id, &bid);
                    }
                    if let Ok(at) = s.client.terminal_position(&target).await {
                        host.streams
                            .lock()
                            .await
                            .restarted(&id, &bid, at.generation);
                    }
                }
                if let Some(block) = exited
                    && s.block(&block).is_err()
                {
                    host.streams.lock().await.drop_block(&id, &block);
                    host.event(&id, "block_closed", json!({"block_id":block}));
                }
            }
            if let Some(host) = weak.upgrade()
                && !*host.stop.borrow()
            {
                host.removed(&id).await;
            }
        });
    }

    async fn removed(&self, id: &str) {
        let mut map = self.sessions.write().await;
        if map.shift_remove(id).is_some() {
            drop(map);
            self.forget_clients(id).await;
            self.streams.lock().await.drop_session(id);
            if let Err(e) = self.forget(id) {
                tracing::error!("{e}")
            }
            self.emit(id, "session_destroyed", json!({"session_id":id}));
            self.stop_if_empty().await;
        }
    }

    /// Hold admission and creation until publishing the stop decision.
    /// Otherwise a successful idle check could end a newly accepted session.
    pub async fn stop_when_idle(&self, allowed_clients: usize) -> Result<()> {
        let _guard = self
            .creating
            .try_lock()
            .map_err(|_| Error::conflict("server is in use"))?;
        if !self.sessions.read().await.is_empty() {
            return Err(Error::conflict("server has active sessions"));
        }
        let clients = self.clients.lock().await;
        if clients.connected().count() > allowed_clients {
            return Err(Error::conflict("server has connected clients"));
        }
        self.stop.send_replace(true);
        Ok(())
    }

    pub async fn stop_if_empty(&self) {
        if self.opts.exit_empty {
            let _ = self.stop_when_idle(0).await;
        }
    }

    pub async fn block_count(&self) -> usize {
        let mut count = 0;
        if self.opts.limits.blocks != 0 {
            count += self.closed.lock().await.block_count();
            for session in self.all().await {
                let s = session.lock().await;
                count += s.ids.blocks.len() + s.files.len();
            }
        }
        count
    }

    pub async fn reorder(&self, sid: &str, p: &Value) -> Result<Value> {
        let mut sessions = self.sessions.write().await;
        let from = sessions
            .get_index_of(sid)
            .ok_or_else(|| Error::missing("session not found"))?;
        let before = p["before_session_id"].as_str().filter(|v| !v.is_empty());
        let to = match before {
            None => sessions.len() - 1,
            Some(key) => {
                let pos = sessions
                    .get_index_of(key)
                    .ok_or_else(|| Error::missing("destination session not found"))?;
                pos - usize::from(from < pos)
            }
        };
        if from != to {
            if self.opts.restore {
                let mut ids: Vec<_> = sessions.keys().collect();
                let id = ids.remove(from);
                ids.insert(to, id);
                crate::store::write_atomic(&self.order_file(), &serde_json::to_vec(&ids)?)?;
            }
            sessions.move_index(from, to);
            let mut message = json!({"session_id":sid});
            if let Some(before) = before {
                message["before_session_id"] = json!(before);
            }
            self.emit(sid, "session_moved", message);
        }
        Ok(json!({}))
    }

    pub async fn destroy(&self, id: &str) -> Result<Value> {
        self.get(id).await?.lock().await.client.shutdown().await?;
        self.removed(id).await;
        Ok(json!({}))
    }

    pub async fn shutdown(&self) {
        self.stop.send_replace(true);
        self.purge_closes(None, None).await;
        let sessions = self.all().await;
        futures_util::future::join_all(sessions.into_iter().map(|s| async move {
            let mut s = s.lock().await;
            if s.client.daemon().is_some() {
                let _ = self.save(&s).await;
                let _ = s.client.shutdown().await;
            }
        }))
        .await;
    }
}
