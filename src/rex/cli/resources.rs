use super::{Args, Control, Error, Result, lookup, output};
use crate::rex::required;
use serde_json::{Value, json};

pub(super) async fn list(a: &Args, c: &mut Control, kind: &str) -> Result<i32> {
    let mut result = match kind {
        "session" => c.call("session.list", json!({})).await?,
        "client" => {
            let mut p = json!({});
            if a.get("session").is_some() {
                p["session_id"] = json!(lookup::session(a, c, None).await?)
            }
            if !a.flag("all") {
                p["kinds"] = json!(["app"])
            }
            c.call("client.list", p).await?
        }
        _ => panes(a, c, kind).await?,
    };
    if kind == "client" && !a.flag("json") {
        result["current_client_id"] = c.welcome["client"]["id"].clone();
    }
    output::list(kind, result, a)
}

async fn panes(a: &Args, c: &mut Control, kind: &str) -> Result<Value> {
    // With no target, Rex lists every available session. JSON represents
    // one session view and cannot be flattened into a table.
    let implicit = a.get("session").is_none() && lookup::ambient(a).is_none();
    if !a.flag("all") && !implicit {
        let sid = lookup::session(a, c, None).await?;
        return filtered(a, c, kind, &sid).await;
    }
    let listing = c.call("session.list", json!({})).await?;
    let sessions = listing["sessions"]
        .as_array()
        .ok_or_else(|| Error::internal("missing session list"))?;
    if !a.flag("all") && sessions.is_empty() {
        return Err(Error::missing(
            "session target default not found: no sessions",
        ));
    }
    if a.flag("json") && (a.flag("all") || sessions.len() > 1) {
        return Err(Error::bad(format!(
            "rex {kind} ls --json requires one session. Pass -s SESSION"
        )));
    }
    if let [one] = sessions.as_slice() {
        return filtered(a, c, kind, required(one, "session_id")?).await;
    }
    across_sessions(a, c, kind, sessions).await
}

async fn filtered(a: &Args, c: &mut Control, kind: &str, sid: &str) -> Result<Value> {
    let mut result = in_session(c, kind, sid, !a.flag("json")).await?;
    if kind == "block"
        && let Some(w) = a.get("window")
    {
        let target = lookup::resolve_in(a, c, &["window"], w, Some(sid)).await?;
        if let Some(rows) = result["blocks"].as_array_mut() {
            rows.retain(|b| b["window_id"] == target["window_id"])
        }
    }
    Ok(result)
}

async fn across_sessions(
    a: &Args,
    c: &mut Control,
    kind: &str,
    sessions: &[Value],
) -> Result<Value> {
    let window = if kind == "block"
        && let Some(w) = a.get("window")
    {
        Some(lookup::resolve(a, c, &["window"], w).await?)
    } else {
        None
    };
    let collection = if kind == "block" { "blocks" } else { "windows" };
    let mut rows = Vec::new();
    for session in sessions {
        let sid = required(session, "session_id")?;
        if window.as_ref().is_some_and(|w| w["session_id"] != sid) {
            continue;
        }
        let mut r = in_session(c, kind, sid, true).await?;
        let Value::Array(items) = r[collection].take() else {
            return Err(Error::internal("missing list entries"));
        };
        for (number, mut row) in items.into_iter().enumerate() {
            if window
                .as_ref()
                .is_some_and(|w| row["window_id"] != w["window_id"])
            {
                continue;
            }
            row["session_label"] = session["label"].clone();
            if kind == "window" {
                row["ordinal"] = json!(number + 1);
                row["active"] = json!(row["window_id"] == r["active_window_id"]);
            }
            rows.push(row);
        }
    }
    let mut result = json!({"session_count":sessions.len()});
    result[collection] = Value::Array(rows);
    Ok(result)
}

async fn in_session(c: &mut Control, kind: &str, sid: &str, text: bool) -> Result<Value> {
    let view = lookup::attach(c, sid).await?;
    if kind == "window" {
        return Ok(view);
    }
    let mut result = c
        .call("session.list_blocks", json!({"session_id":sid}))
        .await?;
    if text && let Some(blocks) = result["blocks"].as_array_mut() {
        for row in blocks {
            if let Some(index) = view["windows"]
                .as_array()
                .into_iter()
                .flatten()
                .position(|w| w["window_id"] == row["window_id"])
            {
                row["window_number"] = json!(index + 1);
            }
        }
    }
    Ok(result)
}

pub(super) async fn inspect(a: &Args, c: &mut Control, kind: &str) -> Result<i32> {
    let query = a
        .words
        .get(2)
        .map(String::as_str)
        .or_else(|| a.get(kind))
        .unwrap_or("");
    let t = lookup::resolve(a, c, &[kind], query).await?;
    if kind == "client" {
        let r = c
            .call("client.inspect", json!({"client_id":t["client_id"]}))
            .await?;
        return output::inspect(kind, r, a);
    }
    let sid = required(&t, "session_id")?;
    let mut view = lookup::attach(c, sid).await?;
    let view_active = view["active_window_id"].clone();
    let mut result = match kind {
        "session" => {
            let r = c
                .call("session.list_clients", json!({"session_id":sid}))
                .await?;
            view["clients"] = r["clients"].clone();
            view
        }
        "window" => view["windows"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|w| w["window_id"] == t["window_id"])
            .cloned()
            .ok_or_else(|| Error::missing("window not found"))?,
        _ => {
            c.call(
                "session.describe_block",
                json!({"session_id":sid,"block_id":t["block_id"]}),
            )
            .await?
        }
    };
    if kind == "window" && !a.flag("json") {
        result["active"] = json!(view_active == result["window_id"]);
    }
    result["session_id"] = json!(sid);
    output::inspect(kind, result, a)
}

pub(super) async fn rename(a: &Args, c: &mut Control, kind: &str) -> Result<i32> {
    let (target, label) = match &a.words[2..] {
        [name] => (a.get(kind).unwrap_or(""), name),
        [target, name] => (target.as_str(), name),
        _ => return Err(Error::bad("expected rename [TARGET] LABEL")),
    };
    let mut p = lookup::pick(a, c, &[kind], target).await?;
    p["label"] = json!(label);
    let method = match kind {
        "session" => "session.set_label",
        "window" => "session.set_window_label",
        _ => "session.set_block_label",
    };
    c.call(method, p).await?;
    Ok(0)
}

pub(super) async fn close(a: &Args, c: &mut Control, kind: &str, n: usize) -> Result<i32> {
    let method = match kind {
        "session" => "session.destroy",
        "window" => "session.close_window",
        _ => "block.close",
    };
    // Resolve the entire set before closing anything. A numbered window
    // can change its position as soon as its neighbour disappears.
    let mut requests = Vec::new();
    let mut targets: Vec<_> = a.words[n..].iter().map(String::as_str).collect();
    if targets.is_empty() {
        targets.push(
            a.get(kind)
                .ok_or_else(|| Error::bad("specify at least one target"))?,
        );
    }
    for q in targets {
        let ids = lookup::pick(a, c, &[kind], q).await?;
        if !requests.contains(&ids) {
            requests.push(ids)
        }
    }
    for p in requests {
        c.call(method, p).await?;
    }
    Ok(0)
}
