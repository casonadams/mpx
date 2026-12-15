//! Client actions are ordered per destination. A long-running request
//! must not hold a session lock, starve the recipient's reply, or let
//! another authenticated client answer for the intended recipient.
use super::{
    CREATOR, Error, Result,
    host::{Host, Notice},
    peers::Connection,
    required,
    session::Session,
};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::sync::{Semaphore, oneshot};

type Pending = HashMap<String, oneshot::Sender<Result<Value>>>;

struct InFlight<'a> {
    inbox: &'a Inbox,
    id: String,
}

impl Drop for InFlight<'_> {
    fn drop(&mut self) {
        self.inbox.take(&self.id);
    }
}

pub(super) struct Inbox {
    slots: Semaphore,
    turn: tokio::sync::Mutex<()>,
    pending: Mutex<Pending>,
}

fn unavailable() -> Error {
    Error {
        status: 503,
        code: "client_unavailable",
        message: "client busy or disconnected".into(),
    }
}

impl Default for Inbox {
    fn default() -> Self {
        Self {
            slots: Semaphore::new(17),
            turn: Default::default(),
            pending: Mutex::default(),
        }
    }
}

impl Inbox {
    pub fn disconnect(&self) {
        self.slots.close();
        self.pending.lock().unwrap().clear();
    }

    fn take(&self, id: &str) -> Option<oneshot::Sender<Result<Value>>> {
        self.pending.lock().unwrap().remove(id)
    }

    pub fn reply(&self, p: &Value) -> Result<Value> {
        let id = required(p, "call_id")?;
        let answer = if let Some(e) = p.get("error").filter(|v| !v.is_null()) {
            if !p["result"].is_null() {
                return Err(Error::bad("expected result or error"));
            }
            let message = required(e, "message")?;
            let (code, status) = match required(e, "code")? {
                "refused" => ("refused", 403),
                "not_supported" => ("not_supported", 400),
                "not_found" => ("not_found", 404),
                "bad_request" => ("bad_request", 400),
                "timeout" => ("timeout", 504),
                "cancelled" => ("cancelled", 409),
                _ => ("internal", 500),
            };
            let message = if message.len() > 4096 {
                format!("{}…", &message[..message.floor_char_boundary(4093)])
            } else {
                message.into()
            };
            Err(Error {
                code,
                status,
                message,
            })
        } else {
            Ok(p["result"].clone())
        };
        self.take(id)
            .ok_or_else(|| Error::missing("no such pending call"))?
            .send(answer)
            .map_err(|_| Error::missing("call ended"))?;
        Ok(json!({}))
    }
}

fn action(p: &Value) -> Result<&str> {
    let name = required(p, "action")?;
    if name.len() > 256 || name.chars().any(char::is_control) {
        return Err(Error::bad("invalid action"));
    }
    if !p["args"].is_null() && !p["args"].is_object() {
        return Err(Error::bad("args must be an object"));
    }
    Ok(name)
}

impl Host {
    pub async fn perform(&self, caller: String, request: Value) -> (Value, Result<Value>) {
        let p = &request["payload"];
        let result = self.ask_client(&caller, p).await;
        let mut event = json!({"client_id":p["client_id"],"action":p["action"],"requester_id":caller,"ok":result.is_ok()});
        if let Err(e) = &result {
            event["error"] = json!(e.code)
        }
        self.emit("", "client_performed", event);
        (request["id"].clone(), result)
    }

    async fn ask_client(&self, caller: &str, p: &Value) -> Result<Value> {
        let name = action(p)?;
        let to = required(p, "client_id")?;
        let ms = match p.get("timeout_ms") {
            None => 10000,
            Some(v) => v
                .as_u64()
                .ok_or_else(|| Error::bad("invalid timeout_ms"))?
                .min(30000),
        };
        let (inbox, requester) = {
            let clients = self.clients.lock().await;
            let src = clients.find(caller)?;
            let dst = clients.find(to)?;
            if dst
                .actions
                .as_array()
                .is_some_and(|list| !list.is_empty() && !list.iter().any(|a| a["name"] == name))
            {
                return Err(Error {
                    status: 400,
                    code: "not_supported",
                    message: format!("client does not offer {name:?}"),
                });
            }
            (
                Arc::clone(&dst.inbox),
                json!({"client_id":caller,"principal":src.principal,"info":src.info}),
            )
        };
        let _slot = inbox.slots.try_acquire().map_err(|_| unavailable())?;
        let _turn = inbox.turn.lock().await;
        let mut payload = json!({"action":name,"origin":p["origin"].as_str().unwrap_or("api"),"requester":requester});
        for field in ["session_id", "block_id", "args"] {
            if !p[field].is_null() {
                payload[field] = p[field].clone()
            }
        }
        let result = self
            .deliver(to, &inbox, "client_perform_requested", payload, ms)
            .await?;
        Ok(json!({"result":result,"performed_by":to}))
    }

    /// An action can ask its own initiating connection to call another
    /// server it explicitly advertised. No network address is accepted here.
    pub(super) async fn relay(
        &self,
        caller: &str,
        server: &str,
        method: &str,
        args: &Value,
    ) -> Result<Value> {
        let inbox = self.clients.lock().await.find(caller)?.inbox.clone();
        let mut payload = json!({"server":server,"method":method});
        if !args.is_null() {
            payload["args"] = args.clone();
        }
        self.deliver(caller, &inbox, "client_call_requested", payload, 10000)
            .await
    }

    async fn deliver(
        &self,
        to: &str,
        inbox: &Inbox,
        event: &str,
        mut payload: Value,
        ms: u64,
    ) -> Result<Value> {
        static CALL: AtomicU64 = AtomicU64::new(1);
        let pending_call = InFlight {
            inbox,
            id: CALL.fetch_add(1, Ordering::Relaxed).to_string(),
        };
        payload["call_id"] = json!(pending_call.id);
        if payload.to_string().len() > super::MAX_MESSAGE - 128 {
            return Err(Error::bad("client request too large"));
        }
        let (tx, rx) = oneshot::channel();
        {
            let mut pending = inbox.pending.lock().unwrap();
            if inbox.slots.is_closed() {
                return Err(unavailable());
            }
            pending.insert(pending_call.id.clone(), tx);
        }
        let _ = self.events.send(Arc::new(Notice {
            target: Some(vec![to.into()]),
            session: String::new(),
            block: false,
            payload: json!({"type":event,"payload":payload}),
        }));
        let result = tokio::time::timeout(Duration::from_millis(ms), rx).await;
        result
            .map_err(|_| Error {
                code: "timeout",
                status: 504,
                message: "client did not reply in time".into(),
            })?
            .map_err(|_| unavailable())?
    }

    pub async fn block_action(&self, c: &Connection, s: &mut Session, p: &Value) -> Result<Value> {
        let name = action(p)?;
        if name.starts_with("com.superlogical.onboarding.") {
            let mut req = p.clone();
            if req["block_id"].is_null() {
                req["block_id"] = json!(s.active_block()?.id);
            }
            let result = self.onboarding(s, name, &req).await?;
            return Ok(json!({"result":result,"client_actions":[]}));
        }
        if !name.starts_with(&format!("{CREATOR}.")) {
            return Err(Error::missing("unknown server action"));
        }
        if matches!(name.strip_prefix(CREATOR), Some(".clear" | ".reset")) && !p["args"].is_null() {
            return Err(Error::bad("this action has fixed arguments"));
        }
        let mut req = p.clone();
        if req["block_id"].is_null() {
            req["block_id"] = json!(s.active_block()?.id);
        }
        let result = self.terminal(c, s, name, &req).await.map_err(|e| {
            if e.code == "method_not_found" {
                Error::missing("unknown block action")
            } else {
                e
            }
        })?;
        Ok(json!({"result":result,"client_actions":[]}))
    }
}

/// One server process serves a single OS principal on its private socket.
#[derive(Default)]
pub(super) struct History {
    cursor: u64,
    entries: VecDeque<(u64, String, String, String)>,
}

impl History {
    pub fn record(&mut self, s: &Session, previous: Option<String>) {
        let Ok(b) = s.active_block() else { return };
        if previous.is_none() || previous.as_ref() == Some(&b.id) {
            return;
        }
        let Some(window) = s.window_id(b) else { return };
        self.cursor += 1;
        self.entries
            .push_front((self.cursor, s.ids.id.clone(), window.into(), b.id.clone()));
        self.entries.truncate(512);
    }
}

impl Host {
    pub async fn reverse(&self, c: &Connection, p: &Value) -> Result<Value> {
        if let Some(sid) = p["session_id"].as_str() {
            self.attached(c, sid).await?;
        }
        let before = match p.get("cursor") {
            Some(v) => v
                .as_u64()
                .ok_or_else(|| Error::bad("expected a numeric cursor"))?,
            None => u64::MAX,
        };
        let eligible = |k: &str, value: &String| {
            p[k].as_str().is_none_or(|s| s == value)
                && p[format!("not_{k}")].as_str().is_none_or(|s| s != value)
        };
        let entries: Vec<_> = self
            .focus
            .lock()
            .await
            .entries
            .iter()
            .filter(|(n, s, w, _)| {
                *n < before && eligible("session_id", s) && eligible("window_id", w)
            })
            .cloned()
            .collect();
        for (cursor, sid, wid, bid) in entries {
            let Ok(shared) = self.get(&sid).await else {
                continue;
            };
            let mut s = shared.lock().await;
            let Ok(b) = s.block(&bid) else { continue };
            if s.window_id(b) != Some(&wid) || s.active_block().is_ok_and(|v| v.id == bid) {
                continue;
            }
            let version = s.ids.revision;
            s.edit("session.focus_block", &json!({"block_id":bid}))
                .await?;
            if s.ids.revision != version {
                self.changed(&mut s).await;
            }
            return Ok(
                json!({"reversed":true,"cursor":cursor,"session_id":sid,"window_id":wid,"block_id":bid}),
            );
        }
        Ok(json!({"reversed":false}))
    }
}
