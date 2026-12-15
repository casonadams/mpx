use super::{age, blocks, clean, headers, id, name, principal, table, value};
use crate::rex::{Error, Result};
use serde_json::Value;
use std::fmt::Write;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

fn session(v: &Value, now: OffsetDateTime) -> String {
    let windows = v["windows"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let mut out = format!(
        "session: {}\nlabel: {}\nactive-window: {}\nwindows: {}\nclients:\n",
        value(&v["session_id"]),
        value(&v["label"]),
        value(&v["active_window_id"]),
        windows.len()
    );
    for c in v["clients"].as_array().into_iter().flatten() {
        let _ = writeln!(
            out,
            "  {}  {}  {}",
            principal(&c["principal"]),
            age(c, now),
            value(&c["client_id"])
        );
    }
    let mut rows = vec![headers("WINDOW|LABEL|ACTIVE|FOCUSED BLOCK|BLOCKS")];
    for w in windows {
        rows.push(vec![
            value(&w["window_id"]),
            value(&w["label"]),
            (w["window_id"] == v["active_window_id"]).to_string(),
            value(&w["focused_block_id"]),
            blocks(w).count().to_string(),
        ]);
    }
    format!("{out}\n{}", table(rows))
}

fn window(v: &Value) -> String {
    let mut rows = vec![headers("BLOCK|LABEL|FLAVOR|FOCUSED")];
    for b in blocks(v) {
        rows.push(vec![
            value(&b["block_id"]),
            value(&b["label"]),
            value(&b["flavor"]),
            (v["focused_block_id"] == b["block_id"]).to_string(),
        ]);
    }
    format!(
        "window: {}\nsession: {}\nlabel: {}\nactive: {}\nfocused-block: {}\nzoomed-block: {}\nblocks: {}\n\n{}",
        value(&v["window_id"]),
        value(&v["session_id"]),
        value(&v["label"]),
        value(&v["active"]),
        value(&v["focused_block_id"]),
        value(&v["zoomed_block_id"]),
        rows.len() - 1,
        table(rows)
    )
}

fn block(v: &Value) -> String {
    let b = &v["block"];
    let mut methods = vec![headers("METHOD|DESCRIPTION")];
    for (k, m) in v["api"]["methods"].as_object().into_iter().flatten() {
        methods.push(vec![clean(k), value(&m["description"])]);
    }
    let mut events = vec![headers("EVENT")];
    for (k, _) in v["api"]["events"].as_object().into_iter().flatten() {
        events.push(vec![clean(k)]);
    }
    format!(
        "block: {}\nsession: {}\nlabel: {}\ncreator: {}\nflavor: {}\nhost: {}\nplacement: {}\nowner: {}\nwindow: {}\nmethods: {}\nevents: {}\n\n{}\n{}",
        value(&b["block_id"]),
        value(&v["session_id"]),
        value(&b["label"]),
        value(&b["creator_name"]),
        value(&b["flavor"]),
        value(&b["host_id"]),
        value(&b["placement"]),
        value(&b["owner_client_id"]),
        value(&b["window_id"]),
        methods.len() - 1,
        events.len() - 1,
        table(methods),
        table(events)
    )
}

fn client(v: &Value, now: OffsetDateTime) -> String {
    let c = &v["client"];
    let info = &c["info"];
    let sessions = c["session_ids"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|s| format!("…{}", id(s, true)))
        .collect::<Vec<_>>();
    let mut out = format!(
        "label:      {}\nclient:     {}\nkind:       {}\nplatform:   {}\nprincipal:  {}\nconnected:  {}\nstate:      {}\nsessions:   {}\nid:         {}\n",
        value(&info["label"]),
        name(info),
        value(&info["kind"]),
        value(&info["platform"]),
        principal(&c["principal"]),
        age(c, now),
        value(&c["connection_state"]),
        sessions.join(", "),
        value(&c["client_id"])
    );
    for action in v["actions"].as_array().into_iter().flatten() {
        let _ = writeln!(
            out,
            "  {}  {}",
            value(&action["name"]),
            value(&action["description"])
        );
    }
    out
}

fn types(v: &Value) -> String {
    let mut rows = vec![headers("FLAVOR|TITLE|DESCRIPTION")];
    for creator in v["creators"].as_array().into_iter().flatten() {
        for f in creator["flavors"].as_array().into_iter().flatten() {
            rows.push(vec![
                value(&f["flavor"]),
                value(&f["title"]),
                value(&f["description"]),
            ]);
        }
    }
    table(rows)
}

pub fn inspection(kind: &str, v: &Value, now: OffsetDateTime) -> Result<String> {
    Ok(match kind {
        "session" => session(v, now),
        "window" => window(v),
        "block" => block(v),
        "client" => client(v, now),
        "types" => types(v),
        _ => return Err(Error::bad("unknown resource")),
    })
}

pub(in crate::rex::cli) fn status(s: &Value, identity: Option<&Value>) -> String {
    let mut text = format!("you: {}", principal(&s["you"]));
    if let Some(user) = identity {
        let _ = write!(text, ", acting as {}", value(&user["account"]));
    }
    let _ = writeln!(text, "\nendpoint: {}", value(&s["endpoint"]));
    for l in s["listeners"].as_array().into_iter().flatten() {
        let primary = if l["primary"] == true {
            ", primary"
        } else {
            ""
        };
        let _ = writeln!(
            text,
            "listener: {} ({}, {}{primary})",
            value(&l["endpoint"]),
            value(&l["transport"]),
            value(&l["admission"])
        );
    }
    let started = s["started_at"]
        .as_str()
        .and_then(|v| OffsetDateTime::parse(v, &Rfc3339).ok())
        .and_then(|t| t.replace_nanosecond(0).ok())
        .and_then(|t| t.format(&Rfc3339).ok())
        .unwrap_or_else(|| value(&s["started_at"]));
    let rev = value(&s["api_revision"]);
    let min = s["api_min_revision"].as_u64().unwrap_or(0);
    let _ = writeln!(
        text,
        "pid: {}\ninstance: {}\nhost: {}\nstarted: {started}\nversion: {}\napi: revision {rev} (supports {min} to {rev})\nexit-empty: {}\nsessions: {}\ntailscale: {}",
        value(&s["pid"]),
        value(&s["instance_id"]),
        value(&s["host_id"]),
        value(&s["rex_version"]),
        value(&s["exit_empty"]),
        value(&s["session_count"]),
        value(&s["tailscale"]["state"])
    );
    if let Some(user) = identity {
        for k in ["session", "window", "block"] {
            let _ = writeln!(text, "{k}: {}", value(&user[format!("{k}_id")]));
        }
    }
    text
}
