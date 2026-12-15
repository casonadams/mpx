//! One interaction model for the NSH and terminal clients. Keep the
//! question's response channel bound to the control connection that sent it.
use super::{Control, Error, Result, Update, required};
use crate::rex::{
    prompt::{Kind, Prompt},
    remote::Progress,
};
use serde_json::{Value, json};
use std::{collections::BTreeSet, sync::Arc, time::Duration};
use tokio::{
    sync::{mpsc, oneshot},
    time::{Instant, timeout_at},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answers {
    pub prompt: Arc<Prompt>,
    pub text: String,
    rows: Vec<usize>,
    checked: BTreeSet<usize>,
    pub cursor: usize,
}

impl Answers {
    pub fn new(prompt: Arc<Prompt>) -> Self {
        let checked = prompt
            .items
            .iter()
            .enumerate()
            .filter_map(|(i, item)| item.selected.then_some(i))
            .collect();
        let mut out = Self {
            text: String::new(),
            checked,
            rows: Vec::new(),
            cursor: 0,
            prompt,
        };
        out.edit(out.prompt.value.clone());
        out
    }

    pub fn edit(&mut self, mut text: String) {
        text.retain(|c| !c.is_control());
        text.truncate(text.floor_char_boundary(16384));
        let search = text.trim().to_lowercase();
        self.text = text;
        self.cursor = 0;
        self.rows.clear();
        for (i, item) in self.prompt.items.iter().enumerate() {
            if search.is_empty()
                || [&item.title, &item.subtitle, &item.detail]
                    .iter()
                    .any(|s| s.to_lowercase().contains(&search))
            {
                self.rows.push(i);
            }
        }
    }

    pub fn len(&self) -> usize {
        self.rows.len() + usize::from(self.prompt.allow_other && !self.text.trim().is_empty())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn step(&mut self, by: isize) {
        self.cursor = self
            .cursor
            .saturating_add_signed(by)
            .min(self.len().saturating_sub(1));
    }

    pub fn row(&self, at: usize) -> Option<String> {
        if at >= self.len() {
            return None;
        }
        let Some(&index) = self.rows.get(at) else {
            return Some(format!("Use “{}”", self.text));
        };
        let item = &self.prompt.items[index];
        let mut label = if !self.prompt.multiple {
            String::new()
        } else if self.checked.contains(&index) {
            "[x] ".into()
        } else {
            "[ ] ".into()
        };
        label.push_str(&item.title);
        for detail in [&item.subtitle, &item.detail] {
            if !detail.is_empty() {
                label.push_str("  ·  ");
                label.push_str(detail);
            }
        }
        Some(label)
    }

    pub fn toggle(&mut self) {
        if self.prompt.multiple
            && let Some(index) = self.rows.get(self.cursor)
            && !self.checked.remove(index)
        {
            self.checked.insert(*index);
        }
    }

    pub fn selection(&self) -> Option<Value> {
        if self.prompt.multiple {
            let ids = self
                .checked
                .iter()
                .map(|i| &self.prompt.items[*i].id)
                .collect::<Vec<_>>();
            Some(json!({"ids":ids}))
        } else if let Some(index) = self.rows.get(self.cursor) {
            Some(json!({"ids":[self.prompt.items[*index].id]}))
        } else if self.prompt.kind == Kind::Input
            || self.prompt.allow_other && self.cursor < self.len()
        {
            Some(json!({"text":self.text}))
        } else {
            None
        }
    }
}

#[derive(Debug)]
pub struct Question {
    pub action: String,
    pub prompt: Arc<Prompt>,
    send: oneshot::Sender<Value>,
    expires: Instant,
}

impl Question {
    pub fn active(&self) -> bool {
        !self.send.is_closed() && Instant::now() < self.expires
    }

    pub fn respond(self, result: Value) -> Result<()> {
        self.prompt.answer(&result)?;
        if self.active() && self.send.send(result).is_ok() {
            Ok(())
        } else {
            Err(Error::conflict("question is no longer active"))
        }
    }

    pub fn cancel(self) {
        let _ = self.respond(json!({"cancelled":true}));
    }
}

struct Open {
    id: String,
    received: oneshot::Receiver<Value>,
    expires: Instant,
}

pub(super) struct Questions {
    open: Option<Open>,
    updates: mpsc::Sender<Update>,
}

impl Questions {
    pub fn new(updates: mpsc::Sender<Update>) -> Self {
        Self {
            open: None,
            updates,
        }
    }

    async fn dismiss(&mut self) {
        self.open = None;
        let _ = self.updates.send(Update::QuestionEnded).await;
    }

    pub async fn receive(&mut self, event: &Value) -> Result<Option<Value>> {
        let p = &event["payload"];
        let id = required(p, "call_id")?;
        // A workspace only authorizes one connection. Answer immediately so
        // the server can finish the action without waiting for a timeout.
        if event["type"] == "client_call_requested" {
            return Ok(Some(json!({"call_id":id,"error":{
                "code":"refused","message":"cross-host calls are disabled"
            }})));
        }
        if event["type"] == "client_prompt_ended" {
            if self.open.as_ref().is_some_and(|q| q.id == id) {
                self.dismiss().await;
            }
            return Ok(None);
        }
        let spec = &p["prompt"];
        let prompt = Prompt::read(spec["kind"].as_str().unwrap_or(""), spec);
        let ms = p["timeout_ms"]
            .as_u64()
            .filter(|n| (1..=3_600_000).contains(n));
        let action = p["action"].as_str().unwrap_or("Server action");
        if self.open.is_some()
            || action.len() > 256
            || action.contains(char::is_control)
            || prompt.is_err()
            || ms.is_none()
        {
            return Ok(Some(unsupported(id)));
        }
        let expires = Instant::now() + Duration::from_millis(ms.unwrap());
        let (send, received) = oneshot::channel();
        self.open = Some(Open {
            id: id.into(),
            received,
            expires,
        });
        let question = Question {
            action: action.into(),
            prompt: Arc::new(prompt?),
            send,
            expires,
        };
        self.updates
            .send(Update::Question(question))
            .await
            .map_err(|_| Error::internal("workspace closed"))?;
        Ok(None)
    }

    pub async fn decision(&mut self) -> Option<Value> {
        let Some(q) = &mut self.open else {
            return std::future::pending().await;
        };
        let result = timeout_at(q.expires, &mut q.received).await;
        let id = self.open.take()?.id;
        match result {
            Ok(Ok(v)) => Some(json!({"call_id":id,"result":v})),
            Ok(Err(_)) => Some(unsupported(&id)),
            Err(_) => {
                self.dismiss().await;
                None
            }
        }
    }

    pub async fn action(&mut self, control: &mut Control, payload: Value) -> Result<Value> {
        let mut action = control.action(payload).await?;
        let updates = self.updates.clone();
        loop {
            let reply = tokio::select! {
                _=updates.closed()=>return Err(Error::internal("workspace closed")),
                reply=self.decision()=>reply,
                progress=action.next()=>match progress?{
                    Progress::Request(event)=>self.receive(&event).await?,
                    Progress::Completed(v)=>return Ok(v),
                },
            };
            if let Some(p) = reply {
                action.reply(p).await?;
            }
        }
    }
}

fn unsupported(id: &str) -> Value {
    json!({"call_id":id,"error":{"code":"not_supported","message":"client cannot present this prompt"}})
}

impl super::Worker {
    pub(super) async fn reply(&mut self, response: Option<Value>) -> Result<bool> {
        if let Some(p) = response
            && let Err(e) = self.control.call("client.reply", p).await
            && e.status != 404
        {
            return Err(e);
        }
        Ok(false)
    }
}
