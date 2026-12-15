//! Consecutive keystrokes and pane resizes can share an SSH round trip.
//! Only pipeline operations the host promises to process in receive order.
//! Store receipt metadata only. There is never any input to replay.
use super::{Control, Error, Result, read, response};
use serde_json::Value;
use tokio::time::{Instant, timeout_at};

pub(crate) const INPUT_WINDOW: usize = 8;
pub(crate) const WRITE: &str = "com.superlogical.terminal.write";
pub(crate) const RESIZE: &str = "com.superlogical.terminal.resize";
const SMALL_WRITE: usize = 4096;

pub(super) struct Receipt {
    id: String,
    expected: Expected,
    due: Instant,
}

#[derive(Clone, Copy)]
enum Expected {
    Written(usize),
    Resized,
}

impl Expected {
    fn check(self, reply: Result<Value>) -> Result<()> {
        match self {
            Self::Written(n) => {
                if reply?["bytes_written"].as_u64() != Some(n as u64) {
                    return Err(Error::internal("incomplete input acknowledgement"));
                }
            }
            Self::Resized => match reply {
                // A pane may disappear between layout and its size report.
                Err(e) if e.status == 404 => (),
                Ok(v) if v.is_object() => (),
                Err(e) => return Err(e),
                _ => return Err(Error::internal("invalid resize acknowledgement")),
            },
        }
        Ok(())
    }
}

impl Control {
    pub(in crate::rex) async fn terminal(&mut self, method: &str, payload: Value) -> Result<()> {
        let limits = &self.welcome["limits"];
        let window = limits["mpx_ordered_input"]
            .as_u64()
            .unwrap_or(0)
            .min(INPUT_WINDOW as u64) as usize;
        let (expected, allowed) = match method {
            WRITE => {
                let n = payload["args"]["data"]
                    .as_str()
                    .map_or(usize::MAX, str::len);
                (Expected::Written(n), n <= SMALL_WRITE)
            }
            RESIZE => (Expected::Resized, limits["mpx_ordered_resize"] == true),
            _ => return Err(Error::internal("invalid terminal request")),
        };
        // Large pastes and all ordinary Rex calls wait for their responses.
        if window < 2 || !allowed {
            return expected.check(self.call(method, payload).await);
        }
        while self.receipts.len() >= window {
            self.consume_receipt().await?;
        }
        let due = self
            .receipts
            .front()
            .map_or_else(|| Instant::now() + self.timeout, |r| r.due);
        let id = timeout_at(due, self.request(method, payload))
            .await
            .map_err(|_| Error::internal("terminal request timed out, delivery unknown"))??;
        self.receipts.push_back(Receipt {
            id,
            expected,
            due: Instant::now() + self.timeout,
        });
        Ok(())
    }

    // Cancellation-safe in the workspace select loop. The fixed deadline
    // survives intervening events and partial WebSocket frames.
    pub(super) async fn terminal_response(&mut self) -> Result<Option<Value>> {
        let next = &self.receipts[0];
        let msg = timeout_at(next.due, read(&mut self.socket))
            .await
            .map_err(|_| {
                Error::internal("terminal acknowledgement timed out, delivery unknown")
            })??;
        if msg["type"] == "event" {
            return Ok(Some(msg));
        }
        next.expected.check(response(msg, &next.id)).map_err(|e| {
            let operation = match next.expected {
                Expected::Written(_) => "input",
                Expected::Resized => "resize",
            };
            Error::internal(format!("{operation} failed: {}", e.message))
        })?;
        self.receipts.pop_front();
        Ok(None)
    }

    async fn consume_receipt(&mut self) -> Result<()> {
        if let Some(event) = self.terminal_response().await? {
            self.queue_event(event)?
        }
        Ok(())
    }

    pub(super) async fn drain_terminal(&mut self) -> Result<()> {
        while !self.receipts.is_empty() {
            self.consume_receipt().await?
        }
        Ok(())
    }
}
