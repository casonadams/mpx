//! One-use data tickets and byte-exact reconnection. Each registry belongs
//! to one server and is bounded independently of the socket backlog.
use super::{Error, Result, TERMINAL, secret};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use bytes::Bytes;
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::oneshot;

pub const RETENTION: Duration = Duration::from_secs(60);
const MAX_TICKETS: usize = 4096;
const MAX_STREAMS: usize = 1024;
// A single WebSocket frame per stream at most, including control bytes.
const REPLAY: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub user: u32,
    pub client: String,
    pub session: String,
    pub block: String,
    pub data_ref: String,
    pub protocol: Option<String>,
}

type Token = [u8; 16];

struct Ticket {
    source: Source,
    until: Instant,
    file: Option<super::copy::Transfer>,
}

struct Slot {
    source: Source,
    unconfirmed: Option<Token>,
    nonce: u64,
    sent: u64,
    tail: VecDeque<u8>,
    cursor: Option<u64>,
    display: Display,
    until: Option<Instant>,
    cancel: oneshot::Sender<Cancel>,
}

pub enum Cancel {
    Replaced,
    Restarted,
}

/// State immediately after the last byte counted on the wire. A PTY byte
/// position alone cannot tell us about a resize or an exited program.
#[derive(Clone, Default)]
pub(super) struct Display {
    pub generation: u64,
    pub size: (u16, u16),
    pub cell: (u16, u16),
    pub theme: Option<Arc<Value>>,
    pub exited: bool,
    pub boundary: Boundary,
}

#[derive(Default)]
pub struct Streams {
    tickets: HashMap<Token, Ticket>,
    live: HashMap<Token, Slot>,
    ended: Ended,
}

/// A recent, known token for a closed stream means "start over" (3).
/// Unknown credentials and credentials issued to another UID return 1.
/// Keep only the small lookup keys, never the stream data.
#[derive(Default)]
struct Ended(VecDeque<(Token, u32, Instant)>);

impl Ended {
    fn record(&mut self, token: Token, slot: &Slot, now: Instant) {
        if slot.source.data_ref != "terminal" {
            return;
        }
        for key in [Some(token), slot.unconfirmed].into_iter().flatten() {
            if self.0.len() == MAX_STREAMS {
                self.0.pop_front();
            }
            self.0.push_back((key, slot.source.user, now + RETENTION));
        }
    }

    fn reason(&self, key: Token, user: u32, now: Instant) -> Reject {
        if self
            .0
            .iter()
            .any(|&(k, u, until)| k == key && u == user && now < until)
        {
            Reject::Lost
        } else {
            Reject::Unknown
        }
    }
}

pub struct Channel {
    pub source: Source,
    pub nonce: u64,
    pub welcome: [u8; 32],
    pub(super) file: Option<super::copy::Transfer>,
    pub(super) reflow: bool,
    pub offset: Option<u64>,
    pub(super) display: Display,
    /// Bytes already counted on the wire but not received before disconnect.
    pub replay: Bytes,
    pub cancelled: oneshot::Receiver<Cancel>,
    token: Token,
}

#[derive(Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Reject {
    Unknown = 1,
    Duplicate = 2,
    Lost = 3,
    Limit = 4,
    Malformed = 5,
    Internal = 6,
    Protocol = 7,
}

impl Streams {
    fn expire(&mut self, now: Instant) {
        while self
            .ended
            .0
            .front()
            .is_some_and(|&(_, _, until)| until <= now)
        {
            self.ended.0.pop_front();
        }
        self.tickets.retain(|_, t| t.until > now);
        self.live
            .retain(|_, s| s.until.is_none_or(|expiry| expiry > now));
    }

    pub fn issue(&mut self, source: Source, now: Instant) -> Result<Value> {
        self.prepare(source, now, None)
    }

    pub(super) fn prepare(
        &mut self,
        source: Source,
        now: Instant,
        file: Option<super::copy::Transfer>,
    ) -> Result<Value> {
        self.expire(now);
        if file.is_some() && self.tickets.values().filter(|t| t.file.is_some()).count() >= 64 {
            return Err(Error::conflict("too many pending file transfers"));
        }
        if self.tickets.len() >= MAX_TICKETS {
            return Err(Error::conflict("too many outstanding tickets"));
        }
        if source.data_ref.is_empty()
            || source.data_ref.len() > 128
            || !source.data_ref.bytes().all(|b| {
                b.is_ascii_alphanumeric() || b"._-".contains(&b) || (file.is_some() && b == b':')
            })
            || source.protocol.as_deref().is_some_and(|s| {
                s.is_empty()
                    || s.len() > 128
                    || !s
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            })
        {
            return Err(Error::bad("invalid data reference or protocol"));
        }
        let key = secret()?;
        self.tickets.insert(
            key,
            Ticket {
                source,
                until: now + RETENTION,
                file,
            },
        );
        Ok(json!({"ticket":URL_SAFE_NO_PAD.encode(key),"expires_in_ms":RETENTION.as_millis()}))
    }

    pub fn open(
        &mut self,
        hello: &[u8],
        user: u32,
        now: Instant,
    ) -> std::result::Result<Channel, Reject> {
        self.open_for(hello, user, now, TERMINAL)
    }
    pub(super) fn open_for(
        &mut self,
        hello: &[u8],
        user: u32,
        now: Instant,
        protocol: &str,
    ) -> std::result::Result<Channel, Reject> {
        self.expire(now);
        let mut file = None;
        let mut tail = VecDeque::new();
        let mut replay = Bytes::new();
        let mut display = Display::default();
        let key: Token = hello
            .get(1..17)
            .ok_or(Reject::Malformed)?
            .try_into()
            .unwrap();
        let (source, nonce, sent, cursor) = match hello[0] {
            1 => {
                let ticket = self.tickets.remove(&key).ok_or(Reject::Unknown)?;
                let source = ticket.source;
                file = ticket.file;
                if source.user != user {
                    return Err(Reject::Unknown);
                }
                // Both terminal transports consume the same one-use ticket.
                // Resume tokens are only accepted on the Rex transport.
                let expected = if protocol == super::REFLOW {
                    TERMINAL
                } else {
                    protocol
                };
                if (protocol == super::copy::PROTOCOL) != file.is_some()
                    || source.protocol.as_deref().is_some_and(|s| s != expected)
                {
                    return Err(Reject::Protocol);
                }
                if let Some((&old, slot)) = self.live.iter().find(|(_, s)| {
                    s.source.client == source.client
                        && s.source.session == source.session
                        && s.source.block == source.block
                        && s.source.data_ref == source.data_ref
                }) {
                    if slot.until.is_none() {
                        return Err(Reject::Duplicate);
                    }
                    // A fresh ticket discards a waiting stream for the same
                    // client and block. Its old token must not take over later.
                    self.ended.record(old, slot, now);
                    self.live.remove(&old);
                }
                if self.live.len() >= MAX_STREAMS {
                    return Err(Reject::Limit);
                }
                let nonce = getrandom::u64().map_err(|_| Reject::Internal)?.max(1);
                (source, nonce, 0, None)
            }
            2 if protocol == TERMINAL => {
                let count = u64::from_le_bytes(
                    hello
                        .get(17..25)
                        .ok_or(Reject::Malformed)?
                        .try_into()
                        .unwrap(),
                );
                let current = if self.live.contains_key(&key) {
                    key
                } else {
                    self.live
                        .iter()
                        .find_map(|(&k, s)| (s.unconfirmed == Some(key)).then_some(k))
                        .ok_or_else(|| self.ended.reason(key, user, now))?
                };
                let slot = self
                    .live
                    .get(&current)
                    .filter(|s| s.source.user == user)
                    .ok_or(Reject::Unknown)?;
                let gap = slot.sent.saturating_sub(count);
                if count > slot.sent || gap > slot.tail.len() as u64 || slot.cursor.is_none() {
                    let reason = if count > slot.sent {
                        Reject::Malformed
                    } else {
                        Reject::Lost
                    };
                    self.ended.record(current, slot, now);
                    let slot = self.live.remove(&current).unwrap();
                    let _ = slot.cancel.send(Cancel::Replaced);
                    return Err(reason);
                }
                let slot = self.live.remove(&current).unwrap();
                let _ = slot.cancel.send(Cancel::Replaced);
                display = slot.display;
                tail = slot.tail;
                if gap > 0 {
                    let start = tail.len() - gap as usize;
                    replay = Bytes::copy_from_slice(&tail.make_contiguous()[start..]);
                }
                (slot.source, slot.nonce, slot.sent, slot.cursor)
            }
            _ => return Err(Reject::Malformed),
        };
        let token = secret().map_err(|_| Reject::Internal)?;
        let mut welcome = [0u8; 32];
        welcome[0] = 0x81;
        welcome[1..17].copy_from_slice(&token);
        if protocol != super::REFLOW {
            welcome[20..24].copy_from_slice(&(RETENTION.as_millis() as u32).to_le_bytes());
        }
        welcome[24..].copy_from_slice(&nonce.to_le_bytes());
        let (cancel, cancelled) = oneshot::channel();
        self.live.insert(
            token,
            Slot {
                source: source.clone(),
                unconfirmed: (hello[0] == 2).then_some(key),
                nonce,
                sent,
                tail,
                cursor,
                display: display.clone(),
                until: None,
                cancel,
            },
        );
        Ok(Channel {
            source,
            nonce,
            welcome,
            file,
            reflow: protocol == super::REFLOW,
            offset: cursor,
            display,
            replay,
            cancelled,
            token,
        })
    }

    /// A pong on the new connection proves its welcome was received.
    pub fn acknowledge(&mut self, channel: &Channel) {
        if let Some(slot) = self.live.get_mut(&channel.token) {
            slot.unconfirmed = None;
        }
    }

    pub(super) fn activate(&mut self, channel: &Channel) {
        if let Some(slot) = self.live.get_mut(&channel.token) {
            slot.display.generation = channel.display.generation;
        }
    }

    pub(super) fn restarted(&mut self, session: &str, block: &str, generation: u64) {
        let previous = self.live.extract_if(|_, slot| {
            slot.source.session == session
                && slot.source.block == block
                && slot.source.data_ref == "terminal"
                && slot.display.generation != 0
                && slot.display.generation != generation
        });
        let now = Instant::now();
        for (key, slot) in previous {
            self.ended.record(key, &slot, now);
            let _ = slot.cancel.send(Cancel::Restarted);
        }
    }

    /// Keep both counters. Snapshot and APC bytes advance only the wire
    /// position, never the source PTY cursor. A partial snapshot cannot resume.
    pub fn delivered(&mut self, channel: &Channel, bytes: &[u8], cursor: Option<u64>) {
        if let Some(slot) = self.live.get_mut(&channel.token) {
            slot.sent = slot.sent.saturating_add(bytes.len() as u64);
            let kept = &bytes[bytes.len().saturating_sub(REPLAY)..];
            let evict = (slot.tail.len() + kept.len()).saturating_sub(REPLAY);
            slot.tail.drain(..evict);
            slot.tail.extend(kept);
            slot.cursor = cursor;
            slot.display.clone_from(&channel.display);
        }
    }

    pub fn close(&mut self, channel: &Channel, now: Instant, retain: bool) {
        if !retain {
            if let Some(slot) = self.live.remove(&channel.token) {
                self.ended.record(channel.token, &slot, now);
            }
        } else if let Some(slot) = self.live.get_mut(&channel.token) {
            slot.until = Some(now + RETENTION)
        }
    }

    fn revoke(&mut self, cancel: bool, matches: impl Fn(&Source) -> bool) {
        self.tickets.retain(|_, t| !matches(&t.source));
        let now = Instant::now();
        for (key, slot) in self.live.extract_if(|_, slot| matches(&slot.source)) {
            self.ended.record(key, &slot, now);
            if cancel {
                let _ = slot.cancel.send(Cancel::Replaced);
            }
        }
    }

    pub(super) fn detach(&mut self, client: &str, session: Option<&str>) {
        self.revoke(true, |s| {
            s.client == client && session.is_none_or(|id| id == s.session)
        });
    }

    pub(super) fn drop_block(&mut self, session: &str, block: &str) {
        self.revoke(false, |s| s.session == session && s.block == block);
    }

    pub(super) fn drop_session(&mut self, id: &str) {
        self.revoke(false, |s| s.session == id);
    }
}

/// Application program command on a Rex terminal stream.
pub fn apc(nonce: u64, payload: &Value) -> Vec<u8> {
    format!("\x1b_rex1;{nonce};{payload}\x1b\\").into_bytes()
}

pub use crate::vt::continuation::Boundary;
