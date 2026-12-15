//! A single scheduler for clients subscribed to terminal events. It sleeps
//! indefinitely with no subscribers. Process and socket lookups run outside
//! the session lock and are discarded if the block has since been replaced.
use super::host::{Host, SharedSession};
use super::session::Session;
use super::{CREATOR, ports, terminal::process};
use crate::protocol::NodeState;
use futures_util::{StreamExt, stream};
use serde_json::{Value, json};
use std::{collections::BTreeSet, sync::Arc, time::Duration};
use tokio::{sync::Mutex, time::Instant};

const START: Duration = Duration::from_millis(100);
const SECOND: Duration = Duration::from_secs(1);

#[derive(Clone, Debug)]
pub(super) struct Tracking {
    generation: u64,
    foreground: Value,
    force: bool,
    stopped: bool,
    due: Instant,
    interval: Duration,
    next_ports: Instant,
    ports_interval: Duration,
    last_ports: Option<Value>,
    pub ports: Arc<Mutex<ports::Report>>,
}

impl Default for Tracking {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            generation: 0,
            foreground: Value::Null,
            force: false,
            stopped: false,
            due: now + START,
            interval: START,
            next_ports: now + SECOND,
            ports_interval: SECOND,
            last_ports: None,
            ports: Default::default(),
        }
    }
}

impl Tracking {
    fn process(&mut self, host: &Host, sid: &str, bid: &str, foreground: Value) {
        if self.generation == 0 || self.force || foreground != self.foreground {
            self.foreground = foreground;
            self.generation += 1;
            self.force = false;
            self.interval = START;
            self.ports_interval = SECOND;
            let mut details = self.foreground.clone();
            details["generation"] = json!(self.generation);
            host.block_event(sid, bid, "process_changed", details);
        }
    }

    pub fn ended(&mut self, host: &Host, sid: &str, bid: &str) {
        self.stopped = true;
        if self.last_ports.take().is_some() {
            host.block_event(
                sid,
                bid,
                "ports_changed",
                json!({"status":"ok","ports":[],"processes":[]}),
            );
        }
    }

    pub fn restarted(&mut self, host: &Host, sid: &str, bid: &str) {
        self.ended(host, sid, bid);
        *self = Self {
            generation: self.generation,
            force: true,
            ..Self::default()
        };
        self.process(host, sid, bid, json!({"foreground":null}));
        host.observation.notify_one();
    }

    fn listeners(&mut self, host: &Host, sid: &str, bid: &str, report: Value) {
        let current = report["ports"]
            .as_array()
            .filter(|ports| !ports.is_empty())
            .map(|_| &report);
        if self.last_ports.as_ref() != current {
            self.last_ports = current.cloned();
            self.ports_interval = SECOND;
            host.block_event(sid, bid, "ports_changed", report);
        }
        self.next_ports = Instant::now() + self.ports_interval;
        self.ports_interval = (self.ports_interval * 2).min(SECOND * 120);
    }

    fn deadline(&self) -> Instant {
        self.due.min(self.next_ports)
    }
}

impl Host {
    pub fn block_event(&self, sid: &str, bid: &str, name: &str, payload: impl serde::Serialize) {
        self.event(
            sid,
            "block_event",
            json!({"block_id":bid,"creator_name":CREATOR,"name":name,"payload":payload}),
        );
    }

    pub fn started_blocks(&self, s: &mut Session) {
        for b in s.ids.blocks.values_mut() {
            if b.walkthrough.is_none() && b.tracking.is_none() {
                b.tracking.get_or_insert_default().process(
                    self,
                    &s.ids.id,
                    &b.id,
                    json!({"foreground":null}),
                );
                self.observation.notify_one();
            }
        }
    }

    // An input that can start or suspend a job shortens the next check.
    // Starting a data stream requests a fresh report even if unchanged.
    pub fn check_soon(&self, s: &mut Session, bid: &str, stream: bool) {
        if let Ok(b) = s.block_mut(bid)
            && let Some(t) = &mut b.tracking
            && !t.stopped
        {
            let now = Instant::now();
            t.force |= stream;
            t.interval = START;
            t.due = t.due.min(if stream { now } else { now + START });
            t.next_ports = t.next_ports.min(now + SECOND);
            self.observation.notify_one();
        }
    }

    pub async fn observe_terminals(&self) {
        loop {
            let mut ids = BTreeSet::new();
            let mut all = false;
            for peer in self.clients.lock().await.connected() {
                all |= peer.connection.all == Some(true);
                ids.extend(peer.connection.joined.iter().cloned());
            }
            let sessions: Vec<_> = self
                .sessions
                .read()
                .await
                .iter()
                .filter(|(id, _)| all || ids.contains(*id))
                .map(|(_, s)| s.clone())
                .collect();
            let next = stream::iter(sessions)
                .map(|session| self.observe_session(session))
                .buffer_unordered(4)
                .filter_map(std::future::ready)
                .fold(None::<Instant>, |due, t| {
                    std::future::ready(Some(due.map_or(t, |d| d.min(t))))
                })
                .await;
            tokio::select! {
                _=self.observation.notified()=>(),
                _=crate::node::sleep_until_opt(next)=>(),
            }
        }
    }

    async fn observe_session(&self, session: SharedSession) -> Option<Instant> {
        let mut jobs = Vec::new();
        {
            let s = session.lock().await;
            if s.hidden {
                return None;
            }
            for b in s.ids.blocks.values() {
                if let Some(t) = &b.tracking
                    && !t.stopped
                    && t.deadline() <= Instant::now()
                {
                    jobs.push(b.id.clone());
                }
            }
        }
        for bid in jobs {
            self.observe_block(&session, &bid).await;
        }
        let s = session.lock().await;
        s.ids
            .blocks
            .values()
            .filter_map(|b| b.tracking.as_ref())
            .filter(|t| !t.stopped)
            .map(|t| t.deadline())
            .min()
    }

    async fn observe_block(&self, session: &SharedSession, bid: &str) -> Option<()> {
        let (info, run, check_ports) = {
            let mut s = session.lock().await;
            let b = s.block_mut(bid).ok()?;
            let target = b.target();
            let t = b.tracking.as_mut()?;
            let now = Instant::now();
            let check_ports = t.next_ports <= now;
            let run = t.ports.clone();
            t.interval = (t.interval * 2).min(SECOND * 5);
            t.due = now + t.interval;
            if check_ports {
                t.next_ports = now + SECOND;
            }
            (s.client.status(&target).await.ok()?, run, check_ports)
        };
        if info.state == NodeState::Exited {
            let mut s = session.lock().await;
            let sid = s.ids.id.clone();
            let t = s.block_mut(bid).ok()?.tracking.as_mut()?;
            if Arc::ptr_eq(&run, &t.ports) {
                t.ended(self, &sid, bid);
            }
            return None;
        }
        let foreground = tokio::task::spawn_blocking(move || {
            let foreground = process::foreground(&info);
            (foreground, info)
        })
        .await
        .ok()?;
        {
            let mut s = session.lock().await;
            let sid = s.ids.id.clone();
            let t = s.block_mut(bid).ok()?.tracking.as_mut()?;
            if t.stopped || !Arc::ptr_eq(&run, &t.ports) {
                return None;
            }
            t.process(self, &sid, bid, foreground.0);
        }
        if check_ports {
            let value = run.lock().await.refresh(foreground.1).await;
            let mut s = session.lock().await;
            let sid = s.ids.id.clone();
            let t = s.block_mut(bid).ok()?.tracking.as_mut()?;
            if !t.stopped && Arc::ptr_eq(&run, &t.ports) {
                t.listeners(self, &sid, bid, value);
            }
        }
        Some(())
    }
}
