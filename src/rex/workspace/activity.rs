//! Terminal reports carry bounded plain text. The viewer decides which events
//! may appear outside the workspace.
use super::{Board, Identity};
use crate::rex::CREATOR;
use indexmap::IndexMap;
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

/// Ascending order is the order actions need attention in the sidebar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Progress {
    Error,
    Blocked,
    Paused,
    Working,
    Done,
    Idle,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub state: Progress,
    pub text: String,
}

/// A transient bell or program message tied to a visible terminal.
/// A repeated message gets a fresh deadline even if the text is identical.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub block: String,
    pub text: String,
    /// A BEL can show in the workspace without triggering an OSC alert.
    pub bell: bool,
    pub until: Instant,
}

/// Display-only metadata from existing process notifications. A reported
/// directory is never a local path to open or a target for server edits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Foreground {
    pub name: String,
    pub directory: String,
}

#[derive(Default)]
struct Work {
    loaded: bool,
    snapshot_revision: Option<u64>,
    foreground: Option<Foreground>,
    progress: Option<Report>,
    records: IndexMap<String, Report>,
}

#[derive(Default)]
pub struct Activity {
    identity: Identity,
    dirty: bool,
    work: HashMap<String, Work>,
    pending: Vec<String>,
    notice: Option<Notice>,
}

fn displayable(c: char) -> bool {
    !c.is_control()
        && !matches!(
            c,
            '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
        )
}

fn plain(text: &str) -> String {
    text.chars().filter(|&c| displayable(c)).take(96).collect()
}

fn summary(v: &Value) -> Option<Report> {
    let state = match v["state"].as_str()? {
        "set" | "indeterminate" | "working" => Progress::Working,
        "error" => Progress::Error,
        "pause" => Progress::Paused,
        "blocked" => Progress::Blocked,
        "done" => Progress::Done,
        "idle" => Progress::Idle,
        _ => return None,
    };
    let mut message = String::new();
    if let Some(name) = ["title", "effective_app", "app"]
        .iter()
        .filter_map(|key| v[key].as_str())
        .map(plain)
        .find(|s| !s.trim().is_empty())
    {
        message.push_str(&name);
        message.push_str(" · ");
    } else if state == Progress::Idle {
        return None;
    }
    message.push_str(&format!("{state:?}"));
    if let Some(n) = v["progress"].as_u64().filter(|&n| n <= 100) {
        message.push_str(&format!(" {n}%"));
    }
    Some(Report {
        state,
        text: message,
    })
}

impl Work {
    fn record(&mut self, id: Option<&str>, record: &Value) {
        let Some(id) = id.filter(|k| k.len() <= 256) else {
            return;
        };
        self.records.shift_remove(id);
        if let Some(text) = summary(record) {
            if self.records.len() >= 64 {
                self.records.shift_remove_index(0);
            }
            self.records.insert(id.into(), text);
        }
    }

    fn text(&self) -> Option<&Report> {
        self.progress.as_ref().or_else(|| {
            self.records
                .values()
                .rev()
                .find(|report| report.state != Progress::Idle)
        })
    }
}

impl Activity {
    /// Forget prior selections. Never let a stale report cross session or block boundaries.
    pub fn sync(&mut self, board: &Board) {
        self.dirty = true;
        if self.identity != board.identity {
            self.identity.clone_from(&board.identity);
            self.work.clear();
            self.notice = None;
        }
        self.pending.clear();
        self.pending
            .extend(board.locations.iter().rev().filter_map(|loc| {
                let id = &loc.item.id;
                (!self.work.get(id).is_some_and(|work| work.loaded)).then(|| id.clone())
            }));
        let visible = |id: &str| board.panes.iter().any(|p| p.item.id == id);
        if !self.work.is_empty() {
            let known = board
                .locations
                .iter()
                .map(|l| l.item.id.as_str())
                .chain(board.panes.iter().map(|p| p.item.id.as_str()))
                .collect::<HashSet<_>>();
            self.work.retain(|id, _| known.contains(id.as_str()));
        }
        if self
            .notice
            .as_ref()
            .is_some_and(|notice| !visible(&notice.block))
        {
            self.notice = None;
        }
    }

    pub(super) fn has_snapshot_request(&self) -> bool {
        !self.pending.is_empty()
    }

    pub(super) fn take_snapshot_request(&mut self) -> Option<String> {
        while let Some(block) = self.pending.pop() {
            if !self.work.get(&block).is_some_and(|work| work.loaded) {
                return Some(block);
            }
        }
        None
    }

    /// Apply a status snapshot, reconciling it with queued control events.
    pub fn seed<'a>(
        &mut self,
        block: String,
        reply: &Value,
        queued: impl Iterator<Item = &'a Value>,
    ) {
        // Versioned snapshots suppress older live transitions, including
        // events delayed in server forwarding. On older servers, queued
        // status events win because their snapshot ordering is unknown.
        // An exit has no status revision, so it always wins when queued.
        let revision = reply["status_revision"].as_u64();
        let raced = queued.into_iter().any(|v| {
            let event = &v["payload"];
            let payload = &event["payload"];
            let block_event = &payload["event"]["payload"];
            event["type"] == "session_event"
                && payload["session_id"] == self.identity.session
                && payload["event"]["type"] == "block_event"
                && block_event["block_id"] == block
                && block_event["creator_name"] == CREATOR
                && (block_event["name"] == "child_exited"
                    || (revision.is_none()
                        && matches!(
                            block_event["name"].as_str(),
                            Some("program_status_changed" | "program_status_removed")
                        )))
        });
        let work = self.work.entry(block).or_default();
        if work.loaded {
            return;
        }
        work.loaded = true;
        if raced {
            return;
        }
        work.snapshot_revision = revision;
        if let Some(records) = reply["records"].as_array() {
            work.records.clear();
            for record in records {
                work.record(record.get("id").map_or(Some(""), Value::as_str), record);
            }
            self.dirty = true;
        }
    }

    pub fn observe(&mut self, board: &Board, session: &str, event: &Value, now: Instant) {
        if self.identity != board.identity
            || session != self.identity.session
            || event["creator_name"] != CREATOR
        {
            return;
        }
        let Some(id) = event["block_id"].as_str() else {
            return;
        };
        let pane = board.panes.iter().find(|p| p.item.id == id);
        if pane.is_none() && !board.locations.iter().any(|l| l.item.id == id) {
            return;
        }
        let p = &event["payload"];
        match event["name"].as_str() {
            Some("desktop_notification" | "bell") => {
                let Some(pane) = pane else { return };
                let mut text = if event["name"] == "bell" {
                    "Bell".into()
                } else {
                    ["title", "body"]
                        .iter()
                        .filter_map(|key| p[key].as_str())
                        .map(plain)
                        .filter(|s| !s.trim().is_empty())
                        .collect::<Vec<_>>()
                        .join(" · ")
                };
                if text.is_empty() {
                    return;
                }
                if !pane.focused {
                    text = format!("{} · {text}", plain(&pane.item.label));
                }
                self.notice = Some(Notice {
                    block: id.into(),
                    text,
                    bell: event["name"] == "bell",
                    until: now + Duration::from_secs(4),
                });
            }
            Some("process_changed") => {
                let info = &p["foreground"];
                let process = info.as_object().map(|_| Foreground {
                    name: plain(info["name"].as_str().unwrap_or("")),
                    directory: info["cwd"]
                        .as_str()
                        .filter(|s| {
                            s.len() <= 4096 && s.starts_with('/') && s.chars().all(displayable)
                        })
                        .unwrap_or_default()
                        .into(),
                });
                self.work.entry(id.into()).or_default().foreground = process;
            }
            Some("progress_report") => {
                self.work.entry(id.into()).or_default().progress = summary(p)
            }
            Some("program_status_changed") => {
                let work = self.work.entry(id.into()).or_default();
                if p["status_revision"]
                    .as_u64()
                    .zip(work.snapshot_revision)
                    .is_some_and(|(event, snapshot)| event <= snapshot)
                {
                    return;
                }
                work.loaded = true;
                work.record(p["id"].as_str(), &p["record"]);
            }
            Some("program_status_removed") => {
                let work = self.work.entry(id.into()).or_default();
                if p["status_revision"]
                    .as_u64()
                    .zip(work.snapshot_revision)
                    .is_some_and(|(event, snapshot)| event <= snapshot)
                {
                    return;
                }
                work.loaded = true;
                for key in p["ids"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                {
                    work.records.shift_remove(key);
                }
            }
            Some("child_exited") => {
                let work = self.work.entry(id.into()).or_default();
                work.loaded = true;
                work.foreground = None;
                work.progress = None;
                work.records.clear();
            }
            _ => return,
        }
        self.dirty = true;
    }

    /// Publish at most one live status per pane. A blocking program must
    /// stay visible even if another program in that pane has made progress.
    pub fn publish(&mut self, board: &mut Board, now: Instant) -> bool {
        if self.identity != board.identity {
            self.sync(board);
        }
        let text = self.text(board, now);
        let mut changed = text != board.activity;
        if changed {
            board.activity = text.to_owned();
        }
        if board.notice != self.notice {
            board.notice.clone_from(&self.notice);
            changed = true;
        }
        if std::mem::take(&mut self.dirty) {
            let foreground = self
                .work
                .iter()
                .filter_map(|(id, work)| Some((id.clone(), work.foreground.clone()?)))
                .collect();
            if board.foreground != foreground {
                board.foreground = foreground;
                changed = true;
            }
            let reports = self
                .work
                .iter()
                .filter_map(|(id, work)| {
                    let report = work
                        .progress
                        .iter()
                        .chain(work.records.values().rev())
                        .min_by_key(|r| r.state)?;
                    Some((id.clone(), report.clone()))
                })
                .collect();
            if board.reports != reports {
                board.reports = reports;
                changed = true;
            }
        }
        changed
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.notice.as_ref().map(|notice| notice.until)
    }

    pub fn text(&mut self, board: &Board, now: Instant) -> &str {
        if self.deadline().is_some_and(|at| now >= at) {
            self.notice = None;
        }
        if let Some(notice) = &self.notice {
            return &notice.text;
        }
        board
            .focused()
            .and_then(|p| self.work.get(&p.item.id))
            .and_then(Work::text)
            .map_or("", |r| r.text.as_str())
    }
}
