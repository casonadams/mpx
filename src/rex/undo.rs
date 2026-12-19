//! A close belongs to the requesting client. A parked process continues
//! running but has no addressable pane, owner, saved layout or data ticket.
//! A hidden session retains its daemon, outside the discoverable catalog.
use super::host::{Host, SharedSession};
use super::peers::Connection;
use super::session::Session;
use super::transfer::Contents;
use super::{Error, Result, flag, required};
use crate::daemon::Parked;
use serde_json::{Value, json};
use std::collections::VecDeque;
use tokio::time::{Duration, Instant, sleep_until};

const LIFETIME: Duration = Duration::from_secs(60);

fn lifetime(p: &Value) -> Result<Duration> {
    match p.get("mpx_undo_ms") {
        None => Ok(LIFETIME),
        Some(value) => value
            .as_u64()
            .filter(|ms| (1..=60_000).contains(ms))
            .map(Duration::from_millis)
            .ok_or_else(|| Error::bad("mpx_undo_ms must be between 1 and 60000")),
    }
}

struct Close {
    owner: String,
    sid: String,
    until: Instant,
    kind: Kind,
}

enum Kind {
    Panes(Parked, Box<Contents>),
    Session {
        shared: SharedSession,
        endpoint: String,
        index: usize,
        blocks: usize,
    },
}

#[derive(Default)]
pub(super) struct History(VecDeque<Close>);

impl History {
    pub fn endpoints(&self) -> Vec<String> {
        self.0
            .iter()
            .filter_map(|c| match &c.kind {
                Kind::Session { endpoint, .. } => Some(endpoint.clone()),
                _ => None,
            })
            .collect()
    }
    pub fn block_count(&self) -> usize {
        self.0
            .iter()
            .map(|c| match &c.kind {
                Kind::Session { blocks, .. } => *blocks,
                Kind::Panes(_, contents) => contents.blocks.len(),
            })
            .sum()
    }
    pub fn session_count(&self) -> usize {
        self.0
            .iter()
            .filter(|c| matches!(c.kind, Kind::Session { .. }))
            .count()
    }
    fn drain(&mut self, filter: impl Fn(&Close) -> bool) -> Vec<Close> {
        let (released, keep) = std::mem::take(&mut self.0).into_iter().partition(filter);
        self.0 = keep;
        released.into()
    }
}

fn missing() -> Error {
    Error::missing("nothing to reopen")
}

fn answer(s: &Session) -> Value {
    let mut answer = json!({"session_id":s.ids.id});
    if let Some(wid) = s.active_window_id() {
        answer["window_id"] = json!(wid);
    }
    if let Ok(b) = s.active_block() {
        answer["block_id"] = json!(b.id);
    }
    answer
}

impl Host {
    async fn hold(&self, c: &Connection, sid: &str, lifetime: Duration, kind: Kind) {
        self.closed.lock().await.0.push_back(Close {
            owner: c.id.clone(),
            sid: sid.to_owned(),
            kind,
            until: Instant::now() + lifetime,
        });
        self.expiration.notify_one();
    }

    pub(super) async fn forget_clients(&self, sid: &str) {
        for peer in self.clients.lock().await.peers.values_mut() {
            peer.connection.joined.remove(sid);
        }
    }

    async fn free(&self, items: Vec<Close>) {
        for close in items {
            match close.kind {
                Kind::Session { shared, .. } => {
                    let _ = shared.lock().await.client.shutdown().await;
                }
                Kind::Panes(held, contents) => {
                    drop(held);
                    if self.sessions.read().await.contains_key(&close.sid) {
                        for b in contents.blocks {
                            self.event(&close.sid, "block_closed", json!({"block_id":b.id}));
                        }
                    }
                }
            }
        }
    }

    pub(super) async fn purge_closes(&self, owner: Option<&str>, session: Option<&str>) {
        let release = self.closed.lock().await.drain(|item| {
            owner.is_none_or(|v| v == item.owner) && session.is_none_or(|v| v == item.sid)
        });
        self.free(release).await;
    }

    /// Undo is ordered by close time. A shorter limit can preempt the
    /// current wait without changing the order of the history.
    pub(super) async fn expire_closes(&self) {
        loop {
            let next = self.closed.lock().await.0.iter().map(|c| c.until).min();
            if let Some(when) = next {
                tokio::select! {
                    _ = sleep_until(when) => (),
                    _ = self.expiration.notified() => continue,
                }
                let _guard = self.creating.lock().await;
                let release = self
                    .closed
                    .lock()
                    .await
                    .drain(|item| item.until <= Instant::now());
                self.free(release).await;
            } else {
                self.expiration.notified().await;
            }
        }
    }

    pub(super) async fn destroy_session(
        &self,
        c: &mut Connection,
        p: &Value,
        last_tab: bool,
    ) -> Result<Value> {
        let sid = required(p, "session_id")?;
        let lifetime = lifetime(p)?;
        let _guard = self.creating.lock().await;
        let shared = self.attached(c, sid).await?;
        let mut s = shared.lock().await;
        if last_tab {
            let window = required(p, "window_id")?;
            // An opt-in last-tab close must not affect new tabs, unplaced
            // processes or file blocks. Only the exact reviewed view qualifies.
            if p["revision"].as_u64() != Some(s.ids.revision)
                || s.active_window_id() != Some(window)
                || s.windows().len() != 1
                || s.pane_count(window) != s.ids.blocks.len()
                || s.files.len() != 0
                || (p.get("block_id").is_some()
                    && (s.ids.blocks.len() != 1
                        || s.active_block()?.id != required(p, "block_id")?))
            {
                return Err(Error::conflict(
                    "The session layout changed or other work is still running.",
                ));
            }
        }
        if !flag(p, "undoable", false)? || !c.joined.contains(sid) || s.windows().is_empty() {
            drop(s);
            let answer = self.destroy(sid).await?;
            self.purge_closes(None, Some(sid)).await;
            return Ok(answer);
        }
        self.forget(sid)?;
        let index = self
            .sessions
            .write()
            .await
            .shift_remove_full(sid)
            .ok_or_else(missing)?
            .0;
        s.hidden = true;
        if s.tree.viewer_resize {
            let s = &mut *s;
            for block in s.ids.blocks.values() {
                if let Some(owner) = block.claims.owner()
                    && let Err(error) = s
                        .client
                        .resize_viewer(
                            block.target(),
                            owner.into(),
                            crate::protocol::ViewerResize::Release,
                        )
                        .await
                {
                    tracing::warn!(session = sid, block = %block.id, %error, "could not release pane size");
                }
            }
        }
        for block in s.ids.blocks.values_mut() {
            block.claims = Default::default();
            block.desired.clear();
        }
        self.forget_clients(sid).await;
        c.joined.remove(sid);
        self.streams.lock().await.drop_session(sid);
        let release = self
            .closed
            .lock()
            .await
            .drain(|item| item.sid == sid && item.owner != c.id);
        self.free(release).await;
        self.hold(
            c,
            sid,
            lifetime,
            Kind::Session {
                shared: shared.clone(),
                endpoint: s.endpoint.clone(),
                index,
                blocks: s.ids.blocks.len() + s.files.len(),
            },
        )
        .await;
        self.emit(sid, "session_destroyed", json!({"session_id":sid}));
        Ok(json!({}))
    }

    async fn reopen_session(
        &self,
        sid: &str,
        shared: SharedSession,
        index: usize,
    ) -> Result<Value> {
        let mut s = shared.lock().await;
        s.refresh().await?;
        self.save(&s).await?;
        s.hidden = false;
        let mut sessions = self.sessions.write().await;
        let last = sessions.len();
        let position = index.min(last);
        sessions.shift_insert(position, sid.to_owned(), shared.clone());
        self.emit(sid, "session_created", json!({"session":s.summary()}));
        if let Some((before, _)) = sessions.get_index(position + 1) {
            self.emit(
                sid,
                "session_moved",
                json!({"session_id":sid,"before_session_id":before}),
            );
        }
        Ok(answer(&s))
    }

    pub(super) async fn undo(&self, c: &Connection, p: &Value) -> Result<Value> {
        if p.get("client_id").is_some() {
            return Err(Error::bad("undo applies only to the calling client"));
        }
        let _guard = self.creating.lock().await;
        loop {
            let close = {
                let mut history = self.closed.lock().await;
                let pos = history
                    .0
                    .iter()
                    .rposition(|item| item.owner == c.id && item.until > Instant::now())
                    .ok_or_else(missing)?;
                history.0.remove(pos).expect("position found")
            };
            let sid = &close.sid;
            match close.kind {
                Kind::Session { shared, index, .. } => {
                    return self.reopen_session(sid, shared, index).await;
                }
                Kind::Panes(held, contents) => {
                    let Ok(shared) = self.get(sid).await else {
                        continue;
                    };
                    let mut s = shared.lock().await;
                    let before = s.active_block().ok().map(|b| b.id.clone());
                    let tree = s.local()?.receive(held, contents.restore(&s)).await?;
                    contents.install(&mut s, tree, Some(&c.id))?;
                    self.arrived(&s, &contents);
                    self.focus.lock().await.record(&s, before);
                    self.changed(&mut s).await;
                    return Ok(answer(&s));
                }
            }
        }
    }

    pub(super) async fn close_layout(
        &self,
        c: &Connection,
        p: &Value,
        method: &str,
    ) -> Result<Value> {
        let sid = required(p, "session_id")?;
        let lifetime = lifetime(p)?;
        let _guard = self.creating.lock().await;
        let shared = self.attached(c, sid).await?;
        let mut s = shared.lock().await;
        let undo = flag(p, "undoable", false)? && c.joined.contains(sid);
        let mut args = p.clone();
        let mut result = json!({});
        let (wid, only) = if method == "block.close" {
            let id = match (p["block_id"].as_str(), p["window_id"].as_str()) {
                (Some(bid), None) => bid,
                (None, Some(wid)) => s
                    .visible_focus(wid)
                    .and_then(|w| w.focused.as_ref())
                    .and_then(|name| s.ids.blocks.get(name))
                    .map(|b| b.id.as_str())
                    .ok_or_else(|| Error::missing("no focused block"))?,
                _ => return Err(Error::bad("send exactly one of block_id or window_id")),
            };
            if s.files.contains(id) {
                return self.file_method(&mut s, p, method).await;
            }
            let b = s.block(id)?;
            args["block_id"] = json!(b.id);
            result["block_id"] = json!(b.id);
            let Some(wid) = s.window_id(b) else {
                let response = s.edit(method, &args).await?;
                let id = required(&args, "block_id")?;
                self.streams.lock().await.drop_block(sid, id);
                self.event(sid, "block_closed", json!({"block_id":id}));
                self.changed(&mut s).await;
                return Ok(response);
            };
            if flag(p, "keep_last", false)? && s.pane_count(wid) <= 1 {
                return Err(Error::bad("cannot close the last block in the window"));
            }
            (wid, Some(b.name.as_str()))
        } else {
            let wid = p["window_id"]
                .as_str()
                .or_else(|| s.active_window_id())
                .ok_or_else(|| Error::missing("no active window"))?;
            args["window_id"] = json!(wid);
            (wid, None)
        };
        let contents = Contents::collect(&s, wid, only)?;
        let before = s.active_block().ok().map(|b| b.id.clone());
        let closed = if undo {
            let (tree, held) = s.local()?.park(contents.selection()).await?;
            s.apply(tree, Vec::new())?;
            self.departed(&s, &contents, true).await;
            self.hold(c, sid, lifetime, Kind::Panes(held, Box::new(contents)))
                .await;
            None
        } else {
            result = s.edit(method, &args).await?;
            Some(contents)
        };
        result["revision"] = json!(s.ids.revision);
        self.focus.lock().await.record(&s, before);
        self.changed(&mut s).await;
        if let Some(contents) = closed {
            self.departed(&s, &contents, false).await;
        }
        Ok(result)
    }
}
