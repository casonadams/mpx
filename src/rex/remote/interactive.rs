//! An action can ask an app a question on the same control connection.
//! Keep the action receipt separate from prompt acknowledgements, which
//! may arrive before or after it. Unrelated events retain their FIFO order.
use super::{Control, Error, Result, read, response};
use serde_json::Value;
use std::time::Duration;
use tokio::time::{Instant, timeout, timeout_at};

pub(in crate::rex) struct Action<'a> {
    control: &'a mut Control,
    id: String,
    receipt: Option<Result<Value>>,
    replies: Vec<String>,
    due: Instant,
}

pub(in crate::rex) enum Progress {
    Request(Value),
    Completed(Value),
}

impl Control {
    pub(in crate::rex) async fn action(&mut self, payload: Value) -> Result<Action<'_>> {
        let due = Instant::now() + self.timeout;
        let id = timeout_at(due, async {
            self.drain_terminal().await?;
            self.request("client.action", payload).await
        })
        .await
        .map_err(|_| Error::internal("action timed out, delivery unknown"))??;
        Ok(Action {
            control: self,
            id,
            receipt: None,
            replies: Vec::new(),
            due,
        })
    }
}

impl Action<'_> {
    pub async fn reply(&mut self, payload: Value) -> Result<()> {
        if self.replies.len() >= 16 {
            return Err(Error::internal("too many unanswered prompts"));
        }
        let id = timeout(
            self.control.timeout,
            self.control.request("client.reply", payload),
        )
        .await
        .map_err(|_| Error::internal("prompt reply timed out"))??;
        self.replies.push(id);
        self.due = Instant::now() + self.control.timeout;
        Ok(())
    }

    pub async fn next(&mut self) -> Result<Progress> {
        loop {
            if self.replies.is_empty()
                && let Some(result) = self.receipt.take()
            {
                return result.map(Progress::Completed);
            }
            let mut frame = timeout_at(self.due, read(&mut self.control.socket))
                .await
                .map_err(|_| Error::internal("action timed out, outcome unknown"))??;
            if frame["type"] == "event" {
                let event = &mut frame["payload"];
                match event["type"].as_str() {
                    Some(
                        "client_call_requested" | "client_prompt_requested" | "client_prompt_ended",
                    ) => {
                        let delay = event["payload"]["timeout_ms"]
                            .as_u64()
                            .unwrap_or(0)
                            .min(3_600_000);
                        self.due =
                            Instant::now() + self.control.timeout + Duration::from_millis(delay);
                        return Ok(Progress::Request(event.take()));
                    }
                    _ => self.control.queue_event(frame)?,
                }
            } else if let Some(index) = self.replies.iter().position(|s| frame["id"] == s.as_str())
            {
                let id = self.replies.swap_remove(index);
                // Another app can win in the interval between the local
                // keystroke and the server receiving this reply.
                if let Err(e) = response(frame, &id)
                    && e.status != 404
                {
                    return Err(Error::internal(e.message));
                }
            } else if self.receipt.is_none() {
                if frame["type"] != "response" || frame["id"] != self.id {
                    return Err(Error::internal("unexpected action response"));
                }
                self.receipt = Some(response(frame, &self.id));
                self.due = Instant::now() + self.control.timeout;
            } else {
                return Err(Error::internal("duplicate action response"));
            }
        }
    }
}
