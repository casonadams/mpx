//! Output pacing: pane readers wait while an attached terminal is behind on output already sent to
//! it, so a flood runs at the speed the terminal can show it, as it would in a real terminal,
//! instead of piling up in front of everything else (a keystroke's echo in another pane included).
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use super::now_ms;
use super::sink::{Feed, Step};
use crate::stall::{is_slow, warn_if_slow};

/// Events queued to one terminal beyond which pane readers wait.
pub const PACE_HIGH: usize = 64;
/// A terminal that has sent nothing for this long is not waited for: a stopped or hung client
/// must never freeze the panes.
pub const PACE_STUCK_MS: u64 = 1_000;
const PACE_POLL: Duration = Duration::from_micros(250);
const PACE_POLL_MAX: Duration = Duration::from_millis(4);

/// How long a blocked reader sleeps before its `attempt`th re-check: it starts at `PACE_POLL` and
/// doubles up to `PACE_POLL_MAX`, so a long stall costs few wakeups and a short one little latency.
pub fn poll_delay(attempt: u32) -> Duration {
    PACE_POLL
        .saturating_mul(1u32.checked_shl(attempt).unwrap_or(u32::MAX))
        .min(PACE_POLL_MAX)
}

/// Output events the session may have waiting in its mailbox from its panes. Beyond this, panes
/// that outrun a stalled session drop output and report `Lagged` once, which makes subscribers
/// re-read the retained output instead of the daemon queueing it without bound.
pub const RELAY_QUEUE: usize = 4096;

/// Output chunks a pane may have read but not yet parsed. Its reader waits beyond this, so a flood
/// runs at the speed the daemon parses it and requests to the pane (input, Ctrl-C, kill) never
/// queue behind megabytes of unparsed output.
pub const PANE_INFLIGHT: usize = 64;

/// Whether a pane reader with `unparsed` chunks waiting should wait before reading more.
pub fn pane_full(unparsed: usize) -> bool {
    unparsed >= PANE_INFLIGHT
}

/// Output chunks a pane's reader handed over that its actor has not processed yet.
#[derive(Debug, Default)]
pub struct Inflight(
    AtomicUsize,
    // No lock or reference-count traffic on readers that never move.
    std::sync::OnceLock<Mutex<Arc<Pacing>>>,
);

impl Inflight {
    pub(super) fn moved(&self, target: Arc<Pacing>) {
        let lock = self.1.get_or_init(|| Mutex::new(target.clone()));
        *lock.lock().unwrap_or_else(|e| e.into_inner()) = target;
    }

    pub(super) fn destination(&self) -> Option<Arc<Pacing>> {
        self.1
            .get()
            .map(|p| p.lock().unwrap_or_else(|e| e.into_inner()).clone())
    }

    /// A chunk is about to be handed to the actor.
    pub fn add(&self) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }

    /// The actor processed a chunk.
    pub fn done(&self) {
        let _ = self
            .0
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1));
    }

    pub fn full(&self) -> bool {
        pane_full(self.0.load(Ordering::Relaxed))
    }

    /// Blocks the calling reader thread while the actor is behind.
    pub fn wait_for_room(&self) {
        for attempt in 0.. {
            if !self.full() {
                return;
            }
            std::thread::sleep(poll_delay(attempt));
        }
    }

    /// `wait_for_room` for readers running on the async runtime.
    pub async fn wait_for_room_async(&self) {
        while self.full() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    }
}

/// Whether a terminal with `queued` events waiting, last progressing at `progress_ms`, should hold
/// pane readers back at `now_ms`.
pub fn holds(queued: usize, progress_ms: u64, now_ms: u64) -> bool {
    queued > PACE_HIGH && now_ms.saturating_sub(progress_ms) < PACE_STUCK_MS
}

/// Events delivered to one terminal's queue and not yet written to its socket.
#[derive(Debug, Default)]
pub struct Backlog {
    queued: AtomicUsize,
    progress_ms: AtomicU64,
    /// The terminal is gone. Its sink may outlive it until the next event, which a paused pane
    /// would never produce, so closing must release the readers at once.
    closed: AtomicBool,
}

impl Backlog {
    /// One more event waits for the terminal, queued at `now_ms`. The first event of an empty
    /// backlog starts its progress clock, so a terminal idle before a burst is waited for, and is
    /// given up on only once it has not progressed for `PACE_STUCK_MS` since.
    pub fn queued(&self, now_ms: u64) {
        if self.queued.fetch_add(1, Ordering::Relaxed) == 0 {
            self.progress_ms.store(now_ms, Ordering::Relaxed);
        }
    }

    /// One event reached the terminal's socket at `now_ms`.
    pub fn sent(&self, now_ms: u64) {
        let _ = self
            .queued
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1));
        self.progress_ms.store(now_ms, Ordering::Relaxed);
    }

    /// The terminal's subscription ended.
    pub fn close(&self) {
        self.closed.store(true, Ordering::Relaxed);
    }

    /// Events queued and not yet sent.
    pub fn len(&self) -> usize {
        self.queued.load(Ordering::Relaxed)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn holds(&self, now_ms: u64) -> bool {
        !self.closed.load(Ordering::Relaxed)
            && holds(
                self.queued.load(Ordering::Relaxed),
                self.progress_ms.load(Ordering::Relaxed),
                now_ms,
            )
    }
}

/// Closes a backlog when dropped, so a subscription that ends any way at all stops pacing.
pub struct CloseOnDrop(pub Option<Arc<Backlog>>);

impl Drop for CloseOnDrop {
    fn drop(&mut self) {
        if let Some(backlog) = &self.0 {
            backlog.close();
        }
    }
}

/// The backlogs of every attached terminal, shared by a session's pane readers, and the output
/// relayed to the session on its way to them.
#[derive(Debug, Default)]
pub struct Pacing {
    backlogs: Mutex<Vec<Weak<Backlog>>>,
    attached_terminals: AtomicUsize,
    relay: Backlog,
    relay_feed: Mutex<Feed>,
    /// When a slow hold was last logged: a flood to a slow terminal holds readers over and over.
    hold_logged_ms: AtomicU64,
}

/// Least time between two log lines about readers held back by a terminal that is behind.
const HOLD_LOG_EVERY_MS: u64 = 1_000;

/// Whether a reader held from `since_ms` to `now_ms` is worth a log line, given that the last one
/// was written at `logged_ms`.
pub fn hold_worth_logging(since_ms: u64, now_ms: u64, logged_ms: u64) -> bool {
    is_slow(Duration::from_millis(now_ms.saturating_sub(since_ms)))
        && now_ms.saturating_sub(logged_ms) >= HOLD_LOG_EVERY_MS
}

#[must_use]
pub struct TerminalAttachment<'a>(&'a Pacing);

impl Drop for TerminalAttachment<'_> {
    fn drop(&mut self) {
        self.0.attached_terminals.fetch_sub(1, Ordering::Relaxed);
    }
}

impl Pacing {
    pub fn attach_terminal(&self) -> TerminalAttachment<'_> {
        self.attached_terminals.fetch_add(1, Ordering::Relaxed);
        TerminalAttachment(self)
    }

    pub fn has_terminal(&self) -> bool {
        self.attached_terminals.load(Ordering::Relaxed) != 0
    }

    /// Starts tracking a terminal's backlog; it stops counting once the returned handle is dropped.
    pub fn track(&self, now_ms: u64) -> Arc<Backlog> {
        let backlog = Arc::new(Backlog::default());
        backlog.progress_ms.store(now_ms, Ordering::Relaxed);
        if let Ok(mut backlogs) = self.backlogs.lock() {
            backlogs.retain(|b| b.strong_count() > 0);
            backlogs.push(Arc::downgrade(&backlog));
        }
        backlog
    }

    /// Output relayed to the session and not yet passed on to its subscribers. The session handles
    /// one message at a time, so output waits there while it serves a slow request.
    pub fn relay(&self) -> &Backlog {
        &self.relay
    }

    /// What to do with an output event a pane is about to relay to the session: deliver it (counted
    /// in `relay`), drop it, or deliver `Lagged` in its place.
    pub fn offer_relay(&self, now_ms: u64) -> Step {
        let free = RELAY_QUEUE.saturating_sub(self.relay.len());
        let step = self
            .relay_feed
            .lock()
            .map_or(Step::Deliver, |mut feed| feed.step(free, RELAY_QUEUE));
        if step == Step::Deliver {
            self.relay.queued(now_ms);
        }
        step
    }

    /// Whether any live terminal, or the session relaying output to them, is behind and still
    /// catching up.
    pub fn congested(&self, now_ms: u64) -> bool {
        self.relay.holds(now_ms)
            || self.backlogs.lock().is_ok_and(|backlogs| {
                backlogs
                    .iter()
                    .filter_map(Weak::upgrade)
                    .any(|b| b.holds(now_ms))
            })
    }

    /// Blocks the calling reader thread while a terminal is behind.
    pub fn wait_for_room(&self) {
        let since = now_ms();
        for attempt in 0.. {
            if !self.congested(now_ms()) {
                break;
            }
            std::thread::sleep(poll_delay(attempt));
        }
        self.log_hold(since, now_ms());
    }

    /// `wait_for_room` for readers running on the async runtime.
    pub async fn wait_for_room_async(&self) {
        let since = now_ms();
        while self.congested(now_ms()) {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        self.log_hold(since, now_ms());
    }

    fn log_hold(&self, since_ms: u64, now_ms: u64) {
        let logged = self.hold_logged_ms.load(Ordering::Relaxed);
        if hold_worth_logging(since_ms, now_ms, logged)
            && self
                .hold_logged_ms
                .compare_exchange(logged, now_ms, Ordering::Relaxed, Ordering::Relaxed)
                .is_ok()
        {
            warn_if_slow(
                "pane output held for a terminal that is behind",
                Duration::from_millis(now_ms - since_ms),
            );
        }
    }
}
