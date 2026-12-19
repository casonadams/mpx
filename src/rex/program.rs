//! Per-PTY program status, resume reports and program-originated clipboard writes.
//! Only the pane actor consumes these. Querying state never writes to the PTY.
use crate::vt::Report;
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, STANDARD_NO_PAD},
};
use indexmap::IndexMap;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    sync::atomic::{AtomicU64, Ordering},
};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

const MAX_STATUS: usize = 64;
const MAX_RESUME: usize = 8;
const CLIP_TTL_MS: u64 = 60_000;

// Distinguishes status events across actor replacement within this server process.
static STATUS_REVISION: AtomicU64 = AtomicU64::new(1);

pub type Change = (&'static str, Value);

pub struct Records {
    status: IndexMap<String, Value>,
    status_revision: u64,
    resume: IndexMap<u32, Hint>,
    clipboard: Option<(u64, String)>,
    serial: u64,
    title: Option<Value>,
    pwd: Option<Value>,
}

impl Default for Records {
    fn default() -> Self {
        Self {
            status: IndexMap::new(),
            status_revision: STATUS_REVISION.fetch_add(1, Ordering::Relaxed),
            resume: IndexMap::new(),
            clipboard: None,
            serial: 0,
            title: None,
            pwd: None,
        }
    }
}

struct Hint {
    time: u64,
    record: Option<Value>,
    started: Option<String>,
}

fn pair(item: &str) -> Option<(&str, &str)> {
    let (k, v) = item.split_once('=')?;
    valid_pair(k, v)
}

fn valid_pair<'a>(k: &'a str, v: &'a str) -> Option<(&'a str, &'a str)> {
    (!k.is_empty()
        && k.bytes().all(|b| b.is_ascii_lowercase())
        && v.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.,+/=-".contains(&b)))
    .then_some((k, v))
}

fn segment(s: &str) -> bool {
    (1..=32).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.+-".contains(&b))
}

fn decode(data: &[u8]) -> Option<String> {
    let engine = if data.ends_with(b"=") {
        STANDARD
    } else {
        STANDARD_NO_PAD
    };
    String::from_utf8(engine.decode(data).ok()?).ok()
}

fn field(s: &str, limit: usize) -> Option<String> {
    if s.len() > limit.div_ceil(3) * 4 {
        return None;
    }
    let value = decode(s.as_bytes())?;
    (value.len() <= limit && !value.chars().any(char::is_control)).then_some(value)
}

fn timestamp(ms: u64) -> String {
    OffsetDateTime::from_unix_timestamp_nanos(i128::from(ms) * 1_000_000)
        .ok()
        .and_then(|t| t.format(&Rfc3339).ok())
        .unwrap_or_default()
}

/// Parse a whole status report before updating anything, including clear requests.
fn status(body: &[u8], ms: u64) -> Option<(&str, Value)> {
    if body.len() > 4088 {
        return None;
    }
    let mut id = "";
    let mut record = json!({"updated_at":timestamp(ms)});
    for item in std::str::from_utf8(body).ok()?.split(':') {
        let Some((key, value)) = item
            .split_once('=')
            .and_then(|(k, v)| valid_pair(k.trim(), v.trim()))
        else {
            continue;
        };
        if key.len() > 16 {
            return None;
        }
        match key {
            "id" => {
                if value.len() > 128
                    || value.split('/').count() > 8
                    || !value.split('/').all(segment)
                {
                    return None;
                }
                id = value;
                record[key] = json!(value);
            }
            "msg" | "title" => {
                record[key] = json!(field(value, if key == "title" { 192 } else { 2048 })?)
            }
            "state" | "kind" | "app" | "progress" => record[key] = json!(value),
            _ => (),
        }
    }
    let state = record["state"].as_str()?;
    let busy = matches!(state, "working" | "blocked");
    let blocked = state == "blocked";
    if !busy && !matches!(state, "idle" | "error" | "done" | "clear") {
        return None;
    }
    if !blocked
        || !matches!(
            record["kind"].as_str(),
            Some("auth" | "permission" | "question")
        )
    {
        record.as_object_mut()?.remove("kind");
    }
    if !record["app"].as_str().is_some_and(segment) {
        record.as_object_mut()?.remove("app");
    }
    if let Some(p) = record.as_object_mut()?.remove("progress")
        && busy
        && let Some(s) = p.as_str()
        && s.bytes().all(|b| b.is_ascii_digit())
        && let Ok(percent) = s.parse::<u8>()
        && percent <= 100
    {
        record["progress"] = json!(percent);
    }
    Some((id, record))
}

fn report_owner(mut payload: Value, owner: Option<(u32, &str)>) -> Value {
    if let Some((pid, name)) = owner {
        payload["owner"] = json!({"pid":pid,"name":name});
    }
    payload
}

impl Records {
    fn next_status_revision(&mut self) -> u64 {
        self.status_revision = STATUS_REVISION.fetch_add(1, Ordering::Relaxed);
        self.status_revision
    }

    fn removed(&mut self, ids: Vec<String>, reason: &str) -> Change {
        let revision = self.next_status_revision();
        (
            "program_status_removed",
            json!({"ids":ids,"reason":reason,"status_revision":revision}),
        )
    }

    fn effective(&self, id: &str) -> Value {
        let mut record = self.status[id].clone();
        let mut parent = id;
        loop {
            if let Some(v) = self.status.get(parent)
                && let Some(app) = v.get("app")
            {
                record["effective_app"] = app.clone();
                break;
            }
            if parent.is_empty() {
                break;
            }
            parent = parent.rsplit_once('/').map_or("", |p| p.0);
        }
        record
    }

    pub fn status(&self) -> Value {
        json!({"records":self.status.keys().map(|id|self.effective(id)).collect::<Vec<_>>(),"status_revision":self.status_revision})
    }

    fn clear_where(&mut self, reason: &str, clear: impl Fn(&str, &Value) -> bool) -> Vec<Change> {
        let mut ids = Vec::new();
        self.status.retain(|id, r| {
            let remove = clear(id, r);
            if remove {
                ids.push(id.clone());
            }
            !remove
        });
        if ids.is_empty() {
            Vec::new()
        } else {
            vec![self.removed(ids, reason)]
        }
    }

    pub fn title(&self) -> Value {
        self.title.clone().unwrap_or_else(|| json!({"title":""}))
    }

    pub fn pwd(&self) -> Value {
        self.pwd.clone().unwrap_or_else(|| json!({}))
    }

    pub fn apply(&mut self, report: Report, ms: u64, owner: Option<(u32, &str)>) -> Vec<Change> {
        let single = match report {
            Report::Title(title) => {
                self.title = Some(report_owner(json!({"title":title}), owner));
                ("title_changed", self.title())
            }
            Report::Directory(pwd) => {
                self.pwd = Some(report_owner(json!({"pwd":pwd}), owner));
                ("pwd_changed", self.pwd())
            }
            Report::Notification { title, body } => {
                if title.len() + body.len() > 4096
                    || title.contains(char::is_control)
                    || body.contains(char::is_control)
                {
                    return Vec::new();
                }
                ("desktop_notification", json!({"title":title,"body":body}))
            }
            Report::Bell => ("bell", json!({})),
            Report::Progress { state, percent } => {
                let mut event = json!({"state":state});
                if let Some(n) = percent {
                    event["progress"] = json!(n)
                }
                ("progress_report", event)
            }
            Report::Prompt => return self.clear_working("prompt"),
            Report::Reset => {
                self.title = None;
                self.pwd = None;
                return self.clear_where("reset", |_, _| true);
            }
            Report::Status(bytes) => return self.update(&bytes, ms, owner),
            Report::Clipboard(bytes) => return self.copied(&bytes, ms),
            Report::Resume(_) => return Vec::new(), // Requires separate verification.
        };
        vec![single]
    }

    fn clear_working(&mut self, reason: &str) -> Vec<Change> {
        self.clear_where(reason, |_, r| {
            matches!(r["state"].as_str(), Some("working" | "blocked"))
        })
    }

    fn update(&mut self, bytes: &[u8], ms: u64, owner: Option<(u32, &str)>) -> Vec<Change> {
        let Some((id, rec)) = status(bytes, ms) else {
            return Vec::new();
        };
        if rec["state"] == "clear" {
            return self.clear_where("clear", |k, _| {
                id.is_empty() || k == id || k.strip_prefix(id).is_some_and(|s| s.starts_with('/'))
            });
        }
        let rec = report_owner(rec, owner);
        self.status.shift_remove(id);
        let mut events = Vec::new();
        if self.status.len() >= MAX_STATUS
            && let Some((gone, _)) = self.status.shift_remove_index(0)
        {
            events.push(self.removed(vec![gone], "evicted"))
        }
        self.status.insert(id.to_owned(), rec);
        let revision = self.next_status_revision();
        events.push((
            "program_status_changed",
            json!({"id":id,"record":self.effective(id),"reason":"report","status_revision":revision}),
        ));
        events
    }

    fn copied(&mut self, bytes: &[u8], ms: u64) -> Vec<Change> {
        if bytes.len() > 1024 * 1024 {
            return Vec::new();
        }
        let Some(text) = decode(bytes) else {
            return Vec::new();
        };
        self.serial = self.serial.saturating_add(1);
        let mut payload = json!({"id":self.serial,"bytes":text.len()});
        if text.len() <= 4096 {
            payload["text"] = json!(text)
        }
        self.clipboard = Some((ms, text));
        vec![("clipboard_written", payload)]
    }

    pub fn clipboard(
        &mut self,
        ms: u64,
        id: Option<u64>,
        offset: usize,
        max: usize,
    ) -> Option<Value> {
        let (then, s) = self.clipboard.as_ref()?;
        if ms.saturating_sub(*then) > CLIP_TTL_MS {
            self.clipboard = None;
            return None;
        }
        if id.is_some_and(|n| n != 0 && n != self.serial) {
            return None;
        }
        let rest = s.get(offset.min(s.len())..)?;
        let data = super::terminal::chunk(
            rest,
            if max == 0 {
                960 * 1024
            } else {
                max.min(960 * 1024)
            },
        );
        Some(json!({"id":self.serial,"data":data,"total":s.len(),"eof":data.len()==rest.len()}))
    }
}

const TOKEN: &str = "OSC7577_TOKEN";

/// Configure the transient launch environment after constructing the durable spawn
/// options. A token belongs to exactly one process tree, even on respawn.
pub(crate) fn environment(
    vars: &mut Vec<(String, String)>,
    removed: &mut Vec<String>,
    restore: bool,
) -> Result<(), String> {
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    vars.retain(|(key, _)| key != TOKEN);
    removed.push(TOKEN.into());
    if restore && vars.iter().any(|(k, _)| k == "REX_BLOCK") {
        let value = URL_SAFE_NO_PAD.encode(super::secret().map_err(|e| e.to_string())?);
        vars.push((TOKEN.into(), value));
    }
    Ok(())
}

fn envelope<'a>(
    body: &'a [u8],
    token: &str,
    now: u64,
) -> Option<(u32, u64, HashMap<&'a str, &'a str>)> {
    if body.len() > 16 * 1024 || !(22..=64).contains(&token.len()) {
        return None;
    }
    let (body, mac) = std::str::from_utf8(body).ok()?.rsplit_once(":mac=")?;
    if mac.len() != 64 {
        return None;
    }
    let hash = Sha256::new()
        .chain_update(body)
        .chain_update(b":")
        .chain_update(token)
        .finalize();
    let expected = format!("{hash:x}");
    if mac
        .bytes()
        .zip(expected.bytes())
        .fold(0u8, |d, (a, b)| d | (a ^ b))
        != 0
    {
        return None;
    }
    let mut fields = HashMap::new();
    for item in body.split(':') {
        let (k, v) = pair(item)?;
        if k == "mac" || fields.insert(k, v).is_some() {
            return None;
        }
    }
    let number = |k: &str| {
        let v = *fields.get(k)?;
        if v.starts_with('0') || !v.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        v.parse::<u64>().ok()
    };
    let time = number("time")?;
    if time.abs_diff(now) > 60 {
        return None;
    }
    let pid = u32::try_from(number("pid")?).ok()?;
    if let Some(need) = fields.get("need")
        && !need.split(',').all(|k| {
            matches!(
                k,
                "pid" | "mac" | "time" | "argv" | "cwd" | "clear" | "need"
            )
        })
    {
        return None;
    }
    Some((pid, time, fields))
}

fn command(fields: &HashMap<&str, &str>) -> Option<Option<Value>> {
    let mut record = json!({"untrusted_reason":"no_rule"});
    if let Some(cwd) = fields.get("cwd") {
        let cwd = field(cwd, 4096)?;
        if !std::path::Path::new(&cwd).is_absolute() {
            return None;
        }
        record["cwd"] = json!(cwd);
    }
    if let Some(clear) = fields.get("clear") {
        return (*clear == "1" && !fields.contains_key("argv")).then_some(None);
    }
    let mut args = Vec::new();
    for arg in fields.get("argv")?.split(',') {
        if args.len() >= 256 {
            return None;
        }
        args.push(field(arg, 8192)?);
    }
    let exe = std::path::Path::new(args.first()?);
    if !exe.is_absolute() && (args[0].starts_with('-') || args[0].contains(['/', '\\'])) {
        return None;
    }
    record["program"] = json!(exe.file_name()?.to_str()?);
    record["command"] = json!(args);
    Some(Some(record))
}

impl Records {
    /// Register a signed hint. An accepted hint is never an instruction to execute it.
    /// Keep a timestamp even for a cleared hint so old reports cannot override it.
    pub fn resume(
        &mut self,
        body: &[u8],
        token: &str,
        ms: u64,
        owner: (u32, &str),
        shell: Option<u32>,
    ) -> Option<Change> {
        let (pid, time, fields) = envelope(body, token, ms / 1000)?;
        if (pid != owner.0 && Some(pid) != shell)
            || self.resume.get(&pid).is_some_and(|last| last.time > time)
        {
            return None;
        }
        let mut record = command(&fields)?;
        let reason = if record.is_some() { "report" } else { "clear" };
        if let Some(rec) = &mut record {
            rec["reported_at"] = json!(timestamp(time.saturating_mul(1000)));
            rec["owner"] = json!({"pid":pid,"name":if pid==owner.0{owner.1}else{""}});
        }
        self.resume.shift_remove(&pid);
        if self.resume.len() >= MAX_RESUME {
            self.resume.shift_remove_index(0);
        }
        self.resume.insert(
            pid,
            Hint {
                time,
                record,
                started: None,
            },
        );
        Some(self.resume_event(reason))
    }

    fn hints(&self, include_command: bool) -> Vec<Value> {
        let mut records = Vec::new();
        for hint in self.resume.values().rev() {
            let Some(record) = &hint.record else { continue };
            let mut hint = if include_command {
                record.clone()
            } else {
                // Events are broadcast. Only an explicit request may receive
                // the command and arguments, which can contain secrets.
                let mut public = json!({});
                for key in ["owner", "program", "cwd", "reported_at", "untrusted_reason"] {
                    if let Some(field) = record.get(key) {
                        public[key] = field.clone();
                    }
                }
                public
            };
            if records.is_empty() {
                hint["chosen"] = json!(true);
            }
            records.push(hint);
        }
        records
    }

    fn resume_event(&self, reason: &str) -> Change {
        (
            "program_resume_changed",
            json!({"reason":reason,"records":self.hints(false)}),
        )
    }

    pub fn resume_records(&self) -> Value {
        json!({"records":self.hints(true)})
    }

    /// A foreground child can finish long before the shell exits. Remember
    /// its kernel start time so a recycled PID cannot inherit its report.
    /// Return whether any remaining child still needs observation.
    pub fn check_owners(
        &mut self,
        child: Option<u32>,
        mut start: impl FnMut(u32) -> Option<String>,
    ) -> (bool, Option<Change>) {
        let mut watching = false;
        let mut changed = false;
        for (pid, hint) in &mut self.resume {
            if Some(*pid) == child || hint.record.is_none() {
                continue;
            }
            let current = start(*pid);
            if current.is_none() || hint.started.is_some() && current != hint.started {
                hint.record = None;
                changed = true;
            } else {
                hint.started = current;
                watching = true;
            }
        }
        (watching, changed.then(|| self.resume_event("owner_exited")))
    }

    pub fn exited(&mut self) -> Vec<Change> {
        let mut events = self.clear_working("child_exited");
        let active = self.resume.values().any(|hint| hint.record.is_some());
        self.resume.clear();
        if active {
            events.push(self.resume_event("owner_exited"));
        }
        events
    }
}
