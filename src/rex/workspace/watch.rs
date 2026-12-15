use super::{Board, Error, Frame, Frames, Result};
use crate::rex::remote::TerminalRoute;
use serde_json::Value;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

// Rex can issue a ticket for each visible terminal with the initial view.
// A host picker may leave that view idle indefinitely, so consume each at
// most once, and use data.connect for later or expired subscriptions.
#[derive(Default)]
pub(super) struct Tickets {
    session: String,
    pending: HashMap<String, (String, Instant)>,
    claimed: bool,
}

impl Tickets {
    pub fn read(board: &Board, result: &Value, requested: Instant) -> Self {
        let session = &board.identity.session;
        let mut pending = HashMap::new();
        for entry in result["data_tickets"]
            .as_array()
            .into_iter()
            .flatten()
            .take(256)
        {
            if entry["session_id"] != *session || entry["data_ref_id"] != "terminal" {
                continue;
            }
            if let (Some(id), Some(ticket), Some(ttl)) = (
                entry["block_id"].as_str(),
                entry["ticket"].as_str(),
                entry["expires_in_ms"].as_u64(),
            ) && ticket.len() == 22
                && board
                    .panes
                    .iter()
                    .any(|p| p.display.is_none() && p.item.id == id)
            {
                let expires =
                    requested + Duration::from_millis(ttl.min(10_000).saturating_sub(1000));
                pending.insert(id.to_owned(), (ticket.to_owned(), expires));
            }
        }
        Self {
            session: session.clone(),
            pending,
            claimed: false,
        }
    }

    // The first subscription requests sizing for the visible group in a
    // single round trip. Merely browsing a host never claims its panes.
    pub fn claim<'a>(&mut self, board: &'a Board, id: &'a str) -> Option<Vec<&'a str>> {
        self.pending.retain(|key, (_, until)| {
            *until > Instant::now() && board.panes.iter().any(|p| p.item.id == *key)
        });
        if board.identity.session != self.session || !self.pending.contains_key(id) {
            return Some(vec![id]);
        }
        if self.claimed {
            return None;
        }
        self.claimed = true;
        Some(
            board
                .panes
                .iter()
                .filter(|p| self.pending.contains_key(&p.item.id))
                .map(|p| p.item.id.as_str())
                .collect(),
        )
    }

    pub fn take(&mut self, session: &str, id: &str) -> Option<String> {
        let (ticket, until) = self.pending.remove(id)?;
        (self.session == session && Instant::now() < until).then_some(ticket)
    }
}

pub(super) struct Subscription {
    pub session: String,
    pub block: String,
    pub output: mpsc::Sender<Result<Frame>>,
    pub retried: Option<Instant>,
}

impl Subscription {
    pub(super) async fn follow(
        mut self,
        route: TerminalRoute,
        ticket: String,
        limit: Duration,
    ) -> Option<Self> {
        let run = async {
            let mut data = tokio::select! {
                _ = self.output.closed() => return Ok(false),
                result = route.connect(&ticket, limit) => result?,
            };
            let mut decoder = Frames::new(data.nonce);
            let mut width = None;
            let initial = tokio::time::sleep(limit);
            tokio::pin!(initial);
            loop {
                let bytes = tokio::select! {
                    _=self.output.closed()=>{data.close().await;return Ok(false)}
                    _=&mut initial,if width.is_none()=>return Err(Error::internal("terminal snapshot timed out")),
                    chunk=data.next_chunk()=>match chunk? {
                        Some(bytes)=>bytes,
                        None=>return Ok(false),
                    },
                };
                if route.reflow && bytes.is_empty() {
                    // The message boundary is independent of VT syntax.
                    // A snapshot also carries any unfinished command.
                    if width.take().is_none() {
                        return Err(Error::bad("incomplete terminal snapshot"));
                    }
                    decoder = Frames::new(data.nonce);
                    initial.as_mut().reset(tokio::time::Instant::now() + limit);
                    continue;
                }
                for frame in decoder.push(bytes)? {
                    match &frame {
                        Frame::Snapshot(s) => width = Some(s.grid().cols as u16),
                        Frame::Resize(size) if width != Some(size.cols) => {
                            // The host reflows the PTY log on width changes.
                            // Refresh at a new byte offset and coalesce drag
                            // updates. Never retry input or change the session.
                            data.close().await;
                            tokio::time::sleep(Duration::from_millis(40)).await;
                            return Ok(true);
                        }
                        _ => (),
                    }
                    if self.output.send(Ok(frame)).await.is_err() {
                        return Ok(false);
                    }
                }
            }
        };
        match run.await {
            Ok(true) => Some(self),
            Ok(false) => None,
            // A rejected overlap or stale output cursor is recoverable on
            // this control connection. Never retry a write or switch hosts.
            Err(e)
                if matches!(e.code, "stream_retry" | "stream_pending")
                    && self
                        .retried
                        .is_none_or(|t| t.elapsed() >= Duration::from_secs(2)) =>
            {
                if e.code == "stream_pending" {
                    tokio::time::sleep(Duration::from_millis(40)).await;
                }
                self.retried = Some(Instant::now());
                Some(self)
            }
            Err(e) => {
                let _ = self.output.send(Err(e)).await;
                None
            }
        }
    }
}
