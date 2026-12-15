//! Terminal reports are plain text. They cannot write to a client's terminal,
//! clipboard or notification center. Show brief notices above persistent work.
use super::Board;
use crate::rex::CREATOR;
use indexmap::IndexMap;
use serde_json::Value;
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

#[derive(Default)]
struct Work {
    progress: Option<String>,
    records: IndexMap<String, String>,
}

#[derive(Default)]
pub struct Activity {
    session: String,
    work: HashMap<String, Work>,
    notice: Option<(String, String, Instant)>,
}

fn plain(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() && !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        .take(96)
        .collect()
}

fn summary(v: &Value) -> Option<String> {
    let state = match v["state"].as_str()? {
        "set" | "indeterminate" | "working" => "Working",
        "error" => "Error",
        "pause" => "Paused",
        "blocked" => "Blocked",
        "done" => "Done",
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
    }
    message.push_str(state);
    if let Some(n) = v["progress"].as_u64().filter(|&n| n <= 100) {
        message.push_str(&format!(" {n}%"));
    }
    Some(message)
}

impl Work {
    fn record(&mut self, p: &Value) {
        let Some(id) = p["id"].as_str().filter(|k| k.len() <= 256) else {
            return;
        };
        self.records.shift_remove(id);
        if let Some(text) = summary(&p["record"]) {
            if self.records.len() >= 64 {
                self.records.shift_remove_index(0);
            }
            self.records.insert(id.into(), text);
        }
    }

    fn text(&self) -> Option<&String> {
        self.progress
            .as_ref()
            .or_else(|| self.records.last().map(|(_, v)| v))
    }
}

impl Activity {
    /// Forget prior selections. Never let a stale report cross session or block boundaries.
    pub fn sync(&mut self, board: &Board) {
        if self.session != board.identity.session {
            self.session.clone_from(&board.identity.session);
            self.work.clear();
            self.notice = None;
            return;
        }
        let visible = |id: &str| board.panes.iter().any(|p| p.item.id == id);
        self.work.retain(|id, _| visible(id));
        if self.notice.as_ref().is_some_and(|(id, _, _)| !visible(id)) {
            self.notice = None;
        }
    }

    pub fn observe(&mut self, board: &Board, session: &str, event: &Value, now: Instant) {
        if session != self.session || event["creator_name"] != CREATOR {
            return;
        }
        let Some(id) = event["block_id"].as_str() else {
            return;
        };
        let Some(pane) = board.panes.iter().find(|p| p.item.id == id) else {
            return;
        };
        let p = &event["payload"];
        match event["name"].as_str() {
            Some("desktop_notification" | "bell") => {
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
                self.notice = Some((id.into(), text, now + Duration::from_secs(4)));
            }
            Some("progress_report") => {
                self.work.entry(id.into()).or_default().progress = summary(p)
            }
            Some("program_status_changed") => self.work.entry(id.into()).or_default().record(p),
            Some("program_status_removed") => {
                if let Some(work) = self.work.get_mut(id) {
                    for key in p["ids"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                    {
                        work.records.shift_remove(key);
                    }
                }
            }
            Some("child_exited") => {
                self.work.remove(id);
            }
            _ => (),
        }
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.notice.as_ref().map(|(_, _, at)| *at)
    }

    pub fn text(&mut self, board: &Board, now: Instant) -> &str {
        if self.deadline().is_some_and(|at| now >= at) {
            self.notice = None;
        }
        if let Some((_, text, _)) = &self.notice {
            return text;
        }
        board
            .focused()
            .and_then(|p| self.work.get(&p.item.id))
            .and_then(Work::text)
            .map_or("", String::as_str)
    }
}
