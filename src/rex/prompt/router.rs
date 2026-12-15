//! A question outlives any one of the apps showing it. Register all
//! recipients before broadcasting so a fast reply can't race registration.
use super::{Error, Prompt, Result, required, timeout};
use crate::rex::host::{Host, Notice};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use tokio::sync::oneshot;
use tokio::time::Instant;

struct Question {
    apps: Vec<String>,
    prompt: Prompt,
    until: Instant,
    answer: Option<oneshot::Sender<Value>>,
}

impl Question {
    fn remove(&mut self, client: &str, reason: &str) {
        self.apps.retain(|id| id != client);
        if self.apps.is_empty()
            && let Some(tx) = self.answer.take()
        {
            let _ = tx.send(json!({"why":reason}));
        }
    }

    fn reply(&mut self, client: &str, p: &Value) -> Result<Value> {
        if self.answer.is_none()
            || !self.apps.iter().any(|id| id == client)
            || Instant::now() >= self.until
        {
            return Err(Error::missing("no such pending prompt"));
        }
        if !p["error"].is_null() {
            if p.get("result").is_some() {
                return Err(Error::bad("expected result or error"));
            }
            let code = required(&p["error"], "code")?;
            self.remove(
                client,
                match code {
                    "not_supported" => "unsupported",
                    "busy" => "busy",
                    _ => "failed",
                },
            );
        } else {
            let answer = self.prompt.answer(&p["result"])?;
            self.answer
                .take()
                .unwrap()
                .send(answer)
                .map_err(|_| Error::missing("prompt ended"))?;
            self.apps.retain(|id| id != client);
        }
        Ok(json!({}))
    }
}

#[derive(Default)]
pub(in crate::rex) struct Router(Mutex<BTreeMap<String, Question>>);

impl Router {
    pub fn disconnect(&self, client: &str) {
        for q in self.0.lock().unwrap().values_mut() {
            q.remove(client, "no_client");
        }
    }

    pub fn reply(&self, client: &str, id: &str, p: &Value) -> Result<Value> {
        let mut questions = self.0.lock().unwrap();
        questions
            .get_mut(id)
            .ok_or_else(|| Error::missing("no such pending prompt"))?
            .reply(client, p)
    }
}

/// A dropped request (including when the initiating socket closes) must
/// retire its call ID on every other device even if Lua never resumes.
struct Pending<'a> {
    host: &'a Host,
    id: String,
    reason: &'static str,
}

impl Drop for Pending<'_> {
    fn drop(&mut self) {
        let question = self.host.prompts.0.lock().unwrap().remove(&self.id);
        if let Some(q) = question
            && !q.apps.is_empty()
        {
            self.host.notify_apps(
                q.apps,
                "client_prompt_ended",
                json!({"call_id":self.id,"reason":self.reason}),
            );
        }
    }
}

impl Host {
    fn notify_apps(&self, apps: Vec<String>, kind: &str, payload: Value) {
        let _ = self.events.send(Arc::new(Notice {
            target: Some(apps),
            session: String::new(),
            block: false,
            payload: json!({"type":kind,"payload":payload}),
        }));
    }

    pub(in crate::rex) async fn prompt(&self, action: &str, request: &Value) -> Result<Value> {
        let options = &request["options"];
        let spec = Prompt::read(required(request, "kind")?, options)?;
        let duration = timeout(&options["timeout"])?;
        let mut pending = Pending {
            host: self,
            id: format!("prompt-{}", uuid::Uuid::new_v4()),
            reason: "cancelled",
        };
        let until = Instant::now() + duration;
        let (answer, rx) = oneshot::channel();
        {
            let clients = self.clients.lock().await;
            let mut questions = self.prompts.0.lock().unwrap();
            let mut reason = "no_client";
            let mut apps = Vec::new();
            for peer in clients
                .connected()
                .filter(|peer| peer.info["kind"] == "app")
            {
                if peer.connection.revision < 17 {
                    if reason == "no_client" {
                        reason = "unsupported";
                    }
                    continue;
                }
                let id = &peer.connection.id;
                if questions
                    .values()
                    .any(|q| q.answer.is_some() && q.apps.contains(id))
                {
                    reason = "busy";
                } else {
                    apps.push(id.clone());
                }
            }
            if apps.is_empty() {
                return Ok(json!({"why":reason}));
            }
            let payload = json!({"call_id":pending.id,"prompt":spec,"action":action,"timeout_ms":duration.as_millis()});
            questions.insert(
                pending.id.clone(),
                Question {
                    apps: apps.clone(),
                    prompt: spec,
                    until,
                    answer: Some(answer),
                },
            );
            self.notify_apps(apps, "client_prompt_requested", payload);
        }
        match tokio::time::timeout_at(until, rx).await {
            Ok(Ok(value)) => {
                pending.reason = "answered";
                Ok(value)
            }
            Ok(Err(_)) => Err(Error::internal("prompt ended")),
            Err(_) => {
                pending.reason = "timeout";
                Ok(json!({"why":"timeout"}))
            }
        }
    }
}
