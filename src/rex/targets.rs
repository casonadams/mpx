//! Resolve CLI selectors consistently for all clients, including defaults,
//! ambiguous labels, and scoped completion.
use super::{Error, Result};
use serde_json::{Value, json};

#[derive(Default)]
pub struct Index {
    entries: Vec<Target>,
}

#[derive(Default)]
struct Target {
    kind: &'static str,
    id: String,
    label: String,
    session: String,
    window: String,
    position: usize,
    active: bool,
    app: bool,
    program: String,
    attached: Vec<String>,
}

fn field(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or_default().to_owned()
}

impl Index {
    /// Add a session view plus any blocks which have no window.
    pub fn add(&mut self, view: &Value, detached: &[Value]) {
        let session = field(view, "session_id");
        self.entries.push(Target {
            kind: "session",
            id: session.clone(),
            session: session.clone(),
            label: field(view, "label"),
            ..Target::default()
        });
        for (idx, w) in view["windows"].as_array().into_iter().flatten().enumerate() {
            let window = field(w, "window_id");
            self.entries.push(Target {
                kind: "window",
                id: window.clone(),
                label: field(w, "label"),
                session: session.clone(),
                window: window.clone(),
                position: idx + 1,
                active: view["active_window_id"] == window,
                ..Target::default()
            });
            for layer in w["layers"].as_array().into_iter().flatten() {
                for b in layer["blocks"].as_array().into_iter().flatten() {
                    self.entries.push(Target {
                        kind: "block",
                        id: field(b, "block_id"),
                        label: field(b, "label"),
                        session: session.clone(),
                        window: window.clone(),
                        position: idx + 1,
                        active: b["block_id"] == w["focused_block_id"],
                        ..Target::default()
                    });
                }
            }
        }
        for b in detached {
            self.entries.push(Target {
                kind: "block",
                id: field(b, "block_id"),
                label: field(b, "label"),
                session: session.clone(),
                ..Target::default()
            });
        }
    }

    pub fn client(&mut self, client_id: &str, info: &Value, attached: Vec<String>) {
        self.entries.push(Target {
            kind: "client",
            id: client_id.to_owned(),
            label: field(info, "label"),
            program: format!("{} {}", field(info, "name"), field(info, "version"))
                .trim()
                .into(),
            app: info["kind"] == "app",
            attached,
            ..Target::default()
        });
    }

    pub fn search(&self, p: &Value, complete: bool) -> Result<Value> {
        let kinds = kinds(p)?;
        let ctx = &p["context"];
        let caller = self
            .entries
            .iter()
            .find(|t| t.kind == "block" && t.id == ctx["block_id"]);
        let sessions: Vec<_> = self
            .entries
            .iter()
            .filter(|t| t.kind == "session")
            .collect();
        let mut selected = caller.map(|b| b.session.as_str()).or_else(|| {
            ctx["session_id"]
                .as_str()
                .filter(|id| sessions.iter().any(|s| s.id == *id))
        });
        if kinds == ["client"] {
            selected = None;
        }
        let mut failure = None;
        if let Some(scope) = p["scope"].get("session") {
            let query = checked(scope)?;
            let found = self.matches(&sessions, query, true);
            if let [one] = found.as_slice() {
                selected = Some(&one.id);
            } else {
                failure = Some(("session", query, found));
            }
        }
        let mut candidates: Vec<_> = self
            .entries
            .iter()
            .filter(|t| {
                t.kind == "session"
                    || selected
                        .is_none_or(|id| t.session == id || t.attached.iter().any(|s| s == id))
            })
            .collect();
        if let Some(scope) = p["scope"].get("window") {
            let query = checked(scope)?;
            let windows: Vec<_> = candidates
                .iter()
                .copied()
                .filter(|t| t.kind == "window")
                .collect();
            let found = self.matches(&windows, query, false);
            if let [one] = found.as_slice() {
                candidates.retain(|t| t.window == one.id);
                selected = Some(&one.session);
            } else if failure.is_none() {
                failure = Some(("window", query, found));
            }
        }
        let many = selected.is_none() && sessions.len() > 1;
        let pool: Vec<_> = candidates
            .iter()
            .copied()
            .filter(|t| kinds.contains(&t.kind))
            .collect();
        if complete {
            let prefix = p.get("prefix").map(checked).transpose()?.unwrap_or("");
            if failure.is_some() {
                return Ok(json!({"completions":[]}));
            }
            return Ok(self.complete(&pool, &kinds, prefix, many));
        }
        let queries = p["queries"]
            .as_array()
            .filter(|a| !a.is_empty())
            .ok_or_else(|| Error::bad("queries must contain at least one query"))?;
        if queries.len() > 1024 {
            return Err(Error::bad("too many queries"));
        }
        let mut results = Vec::new();
        let mut count = 0;
        for query in queries {
            let q = checked(query)?;
            let mut item = json!({"query":query});
            let matches = if let Some((scope, name, matches)) = &failure {
                let issue = if matches.is_empty() {
                    "not found"
                } else {
                    "is ambiguous"
                };
                item["reason"] = json!(format!("{scope} scope: {scope} {name:?} {issue}"));
                matches.clone()
            } else if q.is_empty() {
                let default = ["client", "block", "window", "session"]
                    .into_iter()
                    .find(|k| kinds.contains(k))
                    .unwrap();
                defaults(
                    default,
                    &candidates,
                    selected,
                    ctx,
                    p["scope"].get("window").is_some(),
                )
            } else {
                self.matches(
                    &pool,
                    q,
                    kinds.contains(&"session") && !kinds.contains(&"block"),
                )
            };
            count += matches.len();
            if count > 4096 {
                return Err(Error::bad("too many target matches"));
            }
            if failure.is_none()
                && matches.len() != 1
                && let Some(why) = reason(&kinds, q, &matches, sessions.is_empty())
            {
                item["reason"] = json!(why);
            }
            match matches.as_slice() {
                [] => {
                    item["status"] = json!("not_found");
                }
                [one] => {
                    item["status"] = json!("resolved");
                    item["target"] = self.describe(one, many);
                }
                many_matches => {
                    item["status"] = json!("ambiguous");
                    item["candidates"] = Value::Array(
                        many_matches
                            .iter()
                            .map(|t| self.describe(t, many))
                            .collect(),
                    );
                }
            }
            results.push(item);
        }
        Ok(json!({"results":results}))
    }

    fn matches<'a>(&'a self, pool: &[&'a Target], q: &str, parent: bool) -> Vec<&'a Target> {
        if parent && q.starts_with("block:") {
            let session = self.entries.iter().find(|t| t.id == q).map(|t| &t.session);
            return pool
                .iter()
                .copied()
                .filter(|t| Some(&t.id) == session)
                .collect();
        }
        if [
            "session:", "window:", "block:", "client:", "split:", "layer:",
        ]
        .iter()
        .any(|k| q.starts_with(k))
        {
            return pool.iter().copied().filter(|t| t.id == q).collect();
        }
        let text = q.to_lowercase();
        let mut found: Vec<_> = pool
            .iter()
            .copied()
            .filter(|t| t.label.to_lowercase() == text)
            .collect();
        if found.is_empty()
            && let Ok(n) = q.parse::<usize>()
        {
            found.extend(
                pool.iter()
                    .copied()
                    .filter(|t| t.kind == "window" && t.position == n),
            );
        }
        if found.is_empty()
            && (4..=32).contains(&q.len())
            && q.bytes().all(|b| b.is_ascii_hexdigit())
        {
            found.extend(
                pool.iter()
                    .copied()
                    .filter(|t| t.id.replace('-', "").ends_with(&text)),
            );
        }
        found
    }

    fn describe(&self, t: &Target, many: bool) -> Value {
        let mut v = json!({"kind":t.kind,"label":t.label});
        v[format!("{}_id", t.kind)] = json!(t.id);
        if t.kind == "client" {
            v["where"] = json!(t.program);
            return v;
        }
        v["session_id"] = json!(t.session);
        let session_label = || {
            self.entries
                .iter()
                .find(|s| s.id == t.session)
                .map(|s| s.label.as_str())
                .unwrap_or("")
        };
        if t.kind == "window" {
            v["ordinal"] = json!(t.position);
            if many {
                v["where"] = json!(format!("in {}", session_label()))
            }
        }
        if t.kind == "block" {
            let mut place = if t.window.is_empty() {
                "detached".to_owned()
            } else {
                v["window_id"] = json!(t.window);
                format!("window {}", t.position)
            };
            if many {
                place.push_str(&format!(" of {}", session_label()))
            }
            v["where"] = json!(place);
        }
        v
    }

    fn complete(&self, pool: &[&Target], kinds: &[&str], prefix: &str, many: bool) -> Value {
        let prefix = prefix.to_lowercase();
        let mut items = Vec::new();
        for kind in kinds {
            for form in ["label", "ordinal", "id"] {
                let mut hits = Vec::new();
                for t in pool.iter().filter(|t| t.kind == *kind) {
                    let value = match form {
                        "label" if !t.label.is_empty() => t.label.clone(),
                        "ordinal" if t.kind == "window" => t.position.to_string(),
                        "id" => {
                            t.id.get(t.id.len().saturating_sub(6)..)
                                .unwrap_or("")
                                .to_owned()
                        }
                        _ => continue,
                    };
                    if value.to_lowercase().starts_with(&prefix) {
                        hits.push((value, *t))
                    }
                }
                if form == "ordinal" {
                    hits.sort_by_key(|(_, t)| t.position)
                } else {
                    hits.sort_by_cached_key(|(s, _)| s.to_lowercase())
                }
                items.extend(hits.into_iter().map(|(value, target)| {
                    json!({
                        "value":value,"form":form,"target":self.describe(target,many)
                    })
                }));
            }
        }
        json!({"completions":items})
    }
}

fn reason(kinds: &[&str], q: &str, matches: &[&Target], empty: bool) -> Option<String> {
    if q.is_empty() {
        return Some(
            match kinds {
                ["client"] if matches.is_empty() => "no app client is connected",
                ["client"] => "multiple app clients are connected",
                _ if empty => "no sessions",
                ["session"] => "multiple sessions are available",
                _ if matches.is_empty() => return None,
                _ => "multiple sessions are available. Pass -s to select one",
            }
            .into(),
        );
    }
    if !matches.is_empty() {
        return None;
    }
    match kinds {
        [a, b] => Some(format!("no {a} or {b} matched")),
        [a, b, c] => Some(format!("no {a}, {b}, or {c} matched")),
        _ => None,
    }
}

fn defaults<'a>(
    kind: &str,
    all: &[&'a Target],
    session: Option<&str>,
    ctx: &Value,
    scoped_window: bool,
) -> Vec<&'a Target> {
    let of_kind = |k: &'static str| all.iter().copied().filter(move |t| t.kind == k);
    if kind == "client" {
        if let Some(t) = of_kind("client").find(|t| t.id == ctx["client_id"]) {
            return vec![t];
        }
        return of_kind("client").filter(|t| t.app).collect();
    }
    let sessions: Vec<_> = of_kind("session")
        .filter(|t| session.is_none_or(|s| t.id == s))
        .collect();
    if kind == "session" || (!scoped_window && sessions.len() != 1) {
        return sessions;
    }
    let b = of_kind("block").find(|t| !scoped_window && t.id == ctx["block_id"]);
    if kind == "block"
        && let Some(t) = b
    {
        return vec![t];
    }
    let w = of_kind("window").find(|w| {
        scoped_window
            || b.filter(|b| !b.window.is_empty())
                .map_or(w.active, |b| w.id == b.window)
    });
    if kind == "window" {
        return w.into_iter().collect();
    }
    of_kind("block")
        .filter(|t| t.active && w.is_some_and(|w| w.id == t.window))
        .collect()
}

fn checked(v: &Value) -> Result<&str> {
    v.as_str()
        .filter(|s| !s.contains(char::is_control))
        .map(str::trim)
        .ok_or_else(|| Error::bad("invalid target text"))
}

fn kinds(p: &Value) -> Result<Vec<&str>> {
    let mut kinds = Vec::new();
    for v in p["kinds"].as_array().into_iter().flatten() {
        let k = checked(v)?;
        if !matches!(k, "session" | "window" | "block" | "client") || kinds.contains(&k) {
            return Err(Error::bad("unknown or duplicate kind"));
        }
        kinds.push(k);
    }
    if kinds.is_empty()
        || (kinds.contains(&"client") && kinds.len() != 1)
        || (kinds.contains(&"session") && p.get("scope").is_some())
        || (p["scope"].get("window").is_some() && kinds != ["block"])
    {
        return Err(Error::bad("invalid combination of kinds and scope"));
    }
    Ok(kinds)
}
