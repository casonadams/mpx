use super::host::{Host, Notice, now};
use super::ownership::Action;
use super::{CONTROL, Error, MAX_MESSAGE, REVISION, Result, id, label, required, secret};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;
use tokio::time::Instant;

#[derive(Clone)]
pub(super) struct Connection {
    pub id: String,
    pub joined: BTreeSet<String>,
    pub all: Option<bool>,
    pub revision: u64,
}

impl Connection {
    pub fn accepts(&self, event: &Notice) -> bool {
        if let Some(target) = &event.target {
            return target.contains(&self.id);
        }
        if matches!(
            event.payload["type"].as_str(),
            Some("hosts_changed" | "keymap_changed")
        ) {
            return true;
        }
        if event.session.is_empty() {
            return self.all == Some(true);
        }
        self.joined.contains(&event.session) || self.all.is_some_and(|full| full || !event.block)
    }
    pub fn scope(&mut self, p: &Value) -> Result<()> {
        self.all = Some(match p.get("event_scope").and_then(Value::as_str) {
            Some("session") => false,
            Some("all") => true,
            _ => return Err(Error::bad("invalid event scope")),
        });
        Ok(())
    }
}

// The per-client handoff orders a fast reconnect behind the previous
// socket's loss notifications. Do not hold the client table while resizing.
struct Loss {
    at: String,
    until: Instant,
    // When the welcome itself was lost the client only knows this token.
    unconfirmed: Option<String>,
    released: tokio::sync::oneshot::Receiver<()>,
}

pub(super) struct Peer {
    pub inbox: std::sync::Arc<super::actions::Inbox>,
    pub actions: Value,
    pub scripts: std::sync::Arc<super::script::Scripts>,
    pub info: Value,
    pub principal: Value,
    pub connected_at: String,
    pub connection: Connection,
    token: String,
    lost: Option<Loss>,
}

impl Peer {
    pub fn summary(&self) -> Value {
        let mut client = json!({"client_id":self.connection.id,"info":self.info,"principal":self.principal,
            "connected_at":self.connected_at,"connection_state":if self.lost.is_some() {"lost"} else {"connected"}});
        if let Some(lost) = &self.lost {
            client["connection_lost_at"] = json!(lost.at);
        }
        if !self.connection.joined.is_empty() {
            client["session_ids"] = json!(self.connection.joined);
        }
        client
    }
}

#[derive(Default)]
pub(super) struct Clients {
    pub peers: BTreeMap<String, Peer>,
}

impl Clients {
    pub fn connected(&self) -> impl Iterator<Item = &Peer> {
        self.peers.values().filter(|p| p.lost.is_none())
    }

    pub fn find(&self, id: &str) -> Result<&Peer> {
        self.peers
            .get(id)
            .filter(|p| p.lost.is_none())
            .ok_or_else(|| Error::missing("client not found"))
    }
    fn update(&mut self, c: &Connection) -> Result<&mut Peer> {
        let peer = self
            .peers
            .get_mut(&c.id)
            .ok_or_else(|| Error::missing("client not found"))?;
        peer.connection.clone_from(c);
        Ok(peer)
    }
}

impl Host {
    pub async fn hello(&self, hello: &Value, principal: Value) -> Result<(Connection, Value)> {
        if hello["type"] != "hello" {
            return Err(Error::bad("expected hello"));
        }
        let revision = hello["api_revision"].as_u64().unwrap_or(0).min(REVISION);
        if hello["api_min_revision"].as_u64().unwrap_or(0) > revision {
            return Err(Error::bad("incompatible api revision"));
        }
        let mut clients = self.clients.lock().await;
        if *self.stop.borrow() {
            return Err(Error::conflict("server is stopping"));
        }
        let token = URL_SAFE_NO_PAD.encode(secret()?);
        let request = hello["reconnect_token"].as_str();
        let old = clients
            .peers
            .iter()
            .find(|(_, p)| {
                p.lost.as_ref().is_some_and(|d| {
                    d.until > Instant::now()
                        && request
                            .is_some_and(|t| t == p.token || Some(t) == d.unconfirmed.as_deref())
                }) && p.principal["uid"] == principal["uid"]
            })
            .map(|(k, _)| k.clone());
        let evicted = if clients.peers.len() >= 1024 && old.is_none() {
            let oldest = clients
                .peers
                .iter()
                .filter_map(|(id, p)| Some((p.lost.as_ref()?.until, id.clone())))
                .min()
                .ok_or_else(|| Error::conflict("client limit reached"))?;
            clients.peers.remove(&oldest.1)
        } else {
            None
        };
        let resumed = old.is_some();
        let mut peer = if let Some(id) = old {
            clients.peers.remove(&id).expect("found above")
        } else {
            Peer {
                inbox: Default::default(),
                actions: json!([]),
                scripts: Default::default(),
                info: json!({}),
                principal: Value::Null,
                connected_at: now(),
                token: String::new(),
                lost: None,
                connection: Connection {
                    id: id("client"),
                    joined: BTreeSet::new(),
                    all: None,
                    revision,
                },
            }
        };
        peer.token = token;
        if resumed {
            peer.inbox = Default::default();
        }
        let lost = peer.lost.take();
        peer.principal = principal;
        peer.connection.revision = revision;
        for field in ["name", "kind", "version", "platform", "label"] {
            if let Some(s) = hello["client"][field].as_str() {
                let s = &s[..s.floor_char_boundary(s.len().min(256))];
                peer.info[field] = json!(s.replace(char::is_control, ""));
            }
        }
        let connection = peer.connection.clone();
        let mut c = json!({"id":connection.id,"reconnect_token":peer.token});
        if resumed {
            c["resumed"] = json!(true)
        }
        let mut welcome = json!({"type":"welcome","protocol":CONTROL,"client":c,
          "api_revision":revision,"api_server_revision":REVISION,"limits":{"max_message_bytes":MAX_MESSAGE}});
        // Only the mpx workspace clients use this extension. Input is
        // dispatched in receive order on this connection, and each request
        // still has its own ordinary revision-31 response.
        if hello["client"]["kind"] == "app" && hello["client"]["name"] == "mpx" {
            welcome["limits"]["mpx_ordered_input"] = json!(super::remote::INPUT_WINDOW);
            welcome["limits"]["mpx_ordered_resize"] = json!(true);
            welcome["limits"]["mpx_ordered_bootstrap"] = json!(true);
            welcome["limits"]["mpx_balanced_splits"] = json!(true);
            welcome["limits"]["mpx_reflow"] = json!(super::REFLOW);
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            if let Some(pid) = peer.principal["pid"].as_u64() {
                welcome["limits"]["mpx_local_render"] = json!({
                    "version":1, "client_pid":pid, "server_pid":std::process::id()
                });
            }
        }
        if !resumed {
            self.emit("", "client_joined", json!({"client":peer.summary()}));
        }
        let principal = peer.principal.clone();
        clients.peers.insert(connection.id.clone(), peer);
        drop(clients);
        if let Some(evicted) = evicted {
            self.retire(evicted).await;
        }
        if let Some(lost) = lost {
            let _ = lost.released.await;
            self.transition(&connection, &principal, Action::Restore, None)
                .await;
            self.observation.notify_one();
        }
        Ok((connection, welcome))
    }

    pub async fn subscribe(&self, c: &mut Connection, p: &Value) -> Result<()> {
        c.scope(p)?;
        self.clients.lock().await.update(c)?;
        self.observation.notify_one();
        Ok(())
    }

    pub async fn join(&self, c: &mut Connection, sid: &str) -> Result<Value> {
        let s = self.get(sid).await?;
        let s = s.lock().await;
        if s.hidden {
            return Err(Error::missing("session not found"));
        }
        if c.joined.insert(sid.to_owned()) {
            let mut clients = self.clients.lock().await;
            let peer = clients.update(c)?;
            self.observation.notify_one();
            self.event(sid, "client_connected", json!({"client_id":c.id,"principal":peer.principal,"connected_at":peer.connected_at}));
        }
        Ok(s.view())
    }

    pub async fn detach(&self, c: &mut Connection, sid: &str) -> Result<()> {
        if c.joined.remove(sid) {
            let principal = self.clients.lock().await.update(c)?.principal.clone();
            self.streams.lock().await.detach(&c.id, Some(sid));
            self.release(&c.id, sid, &principal, Action::Disconnect, None)
                .await;
            self.purge_closes(Some(&c.id), Some(sid)).await;
        }
        Ok(())
    }

    async fn release(
        &self,
        client: &str,
        sid: &str,
        principal: &Value,
        action: Action,
        at: Option<&str>,
    ) {
        if let Ok(s) = self.get(sid).await {
            let mut s = s.lock().await;
            s.gestures.remove(client);
            let mut payload = json!({"client_id":client,"principal":principal});
            if action != Action::Disconnect {
                payload["connection_state"] =
                    json!(if at.is_some() { "lost" } else { "connected" });
                if let Some(at) = at {
                    payload["connection_lost_at"] = json!(at);
                }
                self.event(sid, "client_connection_changed", payload.clone());
            }
            let _ = self.ownership(&mut s, client, &json!({}), action).await;
            if action == Action::Disconnect {
                self.event(sid, "client_disconnected", payload);
            }
        }
    }

    async fn transition(
        &self,
        c: &Connection,
        principal: &Value,
        action: Action,
        at: Option<&str>,
    ) {
        for sid in &c.joined {
            self.release(&c.id, sid, principal, action, at).await;
        }
    }

    async fn retire(&self, peer: Peer) {
        if let Some(lost) = peer.lost {
            let _ = lost.released.await;
        }
        let c = peer.connection;
        self.streams.lock().await.detach(&c.id, None);
        self.transition(&c, &peer.principal, Action::Disconnect, None)
            .await;
        self.purge_closes(Some(&c.id), None).await;
        self.emit("", "client_left", json!({"client_id":c.id}));
    }

    pub async fn leave(&self, c: Connection, graceful: bool, unconfirmed: Option<String>) {
        let mut clients = self.clients.lock().await;
        let Some(peer) = clients.peers.get_mut(&c.id) else {
            return;
        };
        peer.inbox.disconnect();
        self.prompts.disconnect(&c.id);
        if graceful
            || (peer.connection.joined.is_empty() && c.all.is_none() && peer.scripts.is_empty())
        {
            let peer = clients.peers.remove(&c.id).unwrap();
            drop(clients);
            self.retire(peer).await;
        } else {
            let (done, released) = tokio::sync::oneshot::channel();
            let at = now();
            let principal = peer.principal.clone();
            peer.lost = Some(Loss {
                at: at.clone(),
                until: Instant::now() + Duration::from_secs(60),
                unconfirmed,
                released,
            });
            drop(clients);
            self.client_expiration.notify_one();
            self.transition(&c, &principal, Action::Lost, Some(&at))
                .await;
            drop(done);
        }
        self.stop_if_empty().await;
    }

    /// A single idle timer expires lost clients even if nobody else connects.
    pub async fn expire_clients(&self) {
        loop {
            let next = self
                .clients
                .lock()
                .await
                .peers
                .values()
                .filter_map(|p| p.lost.as_ref().map(|l| l.until))
                .min();
            tokio::select! {
                _ = self.client_expiration.notified() => continue,
                _ = crate::node::sleep_until_opt(next) => (),
            }
            let now = Instant::now();
            let expired: Vec<_> = self
                .clients
                .lock()
                .await
                .peers
                .extract_if(.., |_, p| p.lost.as_ref().is_some_and(|d| d.until <= now))
                .map(|(_, p)| p)
                .collect();
            for peer in expired {
                self.retire(peer).await;
            }
            self.stop_if_empty().await;
        }
    }

    pub async fn client_method(&self, c: &Connection, method: &str, p: &Value) -> Result<Value> {
        let mut clients = self.clients.lock().await;
        match method {
            "client.reply" => {
                let peer = clients.find(&c.id)?;
                let id = required(p, "call_id")?;
                if id.starts_with("prompt-") {
                    self.prompts.reply(&c.id, id, p)
                } else {
                    peer.inbox.reply(p)
                }
            }
            "client.list" | "session.list_clients" => {
                let s = p["session_id"].as_str();
                let kinds = p["kinds"].as_array();
                let clients: Vec<_> = clients
                    .peers
                    .values()
                    .filter(|peer| {
                        s.is_none_or(|s| peer.connection.joined.contains(s))
                            && kinds.is_none_or(|list| {
                                list.is_empty() || list.contains(&peer.info["kind"])
                            })
                    })
                    .map(|peer| {
                        let mut summary = peer.summary();
                        if method == "session.list_clients"
                            && let Some(map) = summary.as_object_mut()
                        {
                            map.remove("session_ids");
                        }
                        summary
                    })
                    .collect();
                Ok(json!({"clients":clients}))
            }
            "client.inspect" => {
                let peer = clients
                    .peers
                    .get(required(p, "client_id")?)
                    .ok_or_else(|| Error::missing("client not found"))?;
                let mut reply = json!({"client":peer.summary()});
                if peer.actions.as_array().is_some_and(|a| !a.is_empty()) {
                    reply["actions"] = peer.actions.clone();
                }
                Ok(reply)
            }
            "client.set_label" => {
                let id = p["client_id"].as_str().unwrap_or(&c.id);
                let peer = clients
                    .peers
                    .get_mut(id)
                    .ok_or_else(|| Error::missing("client not found"))?;
                peer.info["label"] = json!(label(p, "label", "")?);
                let result = json!({"client":peer.summary()});
                self.emit("", "client_changed", result.clone());
                Ok(result)
            }
            _ => Err(Error::method(method)),
        }
    }
}
