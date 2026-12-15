use super::{Args, Control, Error, Result};
use crate::rex::required;
use serde_json::{Value, json};

/// A block id from the shell is scoped to its original endpoint. Saved
/// profile names can be reassigned, so only accept a concrete address.
pub(super) fn ambient(a: &Args) -> Option<String> {
    let endpoint = a.server_override()?;
    if a.get("server").is_some_and(|s| s != endpoint)
        || std::env::var("REX_SERVER").is_ok_and(|source| !source.is_empty() && source != endpoint)
        || !matches!(crate::rex::remote::Endpoint::direct(&endpoint), Ok(Some(_)))
    {
        return None;
    }
    std::env::var("REX_BLOCK")
        .ok()
        .filter(|s| s.starts_with("block:") && s.len() > 6)
}

/// Explicit targets always precede process context. Never borrow an
/// ambient pane on a different host.
pub(super) async fn resolve(a: &Args, c: &mut Control, kinds: &[&str], q: &str) -> Result<Value> {
    resolve_in(a, c, kinds, q, a.get("session")).await
}

pub(super) async fn resolve_in(
    a: &Args,
    c: &mut Control,
    kinds: &[&str],
    q: &str,
    session: Option<&str>,
) -> Result<Value> {
    let mut p = json!({"kinds":kinds,"queries":[q]});
    if !kinds.contains(&"session") {
        if let Some(s) = session {
            p["scope"]["session"] = json!(s)
        }
        if kinds == ["block"]
            && let Some(w) = a.get("window")
        {
            p["scope"]["window"] = json!(w)
        }
    }
    if session.is_none()
        && a.get("window").is_none()
        && let Some(id) = ambient(a)
    {
        p["context"]["block_id"] = json!(id);
    }
    target(c, p, kinds, q).await
}

/// A workspace launch always names its session explicitly and must never
/// inherit a pane from the shell that launched it, even on the same host.
pub(crate) async fn session_target(c: &mut Control, q: &str) -> Result<String> {
    if q.trim().is_empty() {
        return Err(Error::bad("missing session"));
    }
    // The bootstrap reply must contain this exact ID. Looking up the same
    // canonical ID first would add a round trip and a race with deletion.
    if q.strip_prefix("session:")
        .is_some_and(|s| uuid::Uuid::try_parse(s).is_ok_and(|u| u.to_string() == s))
    {
        return Ok(q.into());
    }
    let t = target(
        c,
        json!({"kinds":["session"],"queries":[q]}),
        &["session"],
        q,
    )
    .await?;
    Ok(required(&t, "session_id")?.into())
}

async fn target(c: &mut Control, p: Value, kinds: &[&str], q: &str) -> Result<Value> {
    let mut r = c.call("target.resolve", p).await?;
    let hit = &mut r["results"][0];
    if hit["status"] == "resolved" {
        return Ok(hit["target"].take());
    }
    let what = match kinds {
        [k] => format!("{k} target"),
        [k, l] => format!("{k} or {l} target"),
        [k, l, m] => format!("{k}, {l}, or {m} target"),
        _ => "target".into(),
    };
    let query = if q.is_empty() {
        "default".into()
    } else {
        format!("{q:?}")
    };
    let issue = if hit["status"] == "ambiguous" {
        "is ambiguous"
    } else {
        "not found"
    };
    let mut msg = format!("{what} {query} {issue}");
    if let Some(reason) = hit["reason"].as_str() {
        msg.push_str(": ");
        msg.push_str(&super::output::clean(reason));
    }
    for choice in hit["candidates"].as_array().into_iter().flatten().take(20) {
        let Some(kind) = choice["kind"].as_str() else {
            continue;
        };
        let Some(id) = choice[format!("{kind}_id")].as_str() else {
            continue;
        };
        let short = id.get(id.len().saturating_sub(6)..).unwrap_or(id);
        let label = choice["label"].as_str().unwrap_or_default();
        let place = choice["where"].as_str().unwrap_or_default();
        let line = format!("  {label}  …{short}  {place}");
        msg.push('\n');
        msg.push_str(super::output::clean(&line).trim_end());
    }
    Err(Error::missing(msg))
}

pub(super) async fn client(a: &Args, c: &mut Control) -> Result<Option<String>> {
    let env = if a.get("server").is_none() {
        std::env::var("REX_CLIENT").ok()
    } else {
        None
    };
    let Some(q) = a.get("client").or(env.as_deref()).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let target = resolve(a, c, &["client"], q).await?;
    Ok(Some(required(&target, "client_id")?.to_owned()))
}

pub(super) async fn attach(c: &mut Control, sid: &str) -> Result<Value> {
    let mut result = c.call("session.attach", json!({"session_id":sid})).await?;
    Ok(result["view"].take())
}

pub(super) async fn session(a: &Args, c: &mut Control, query: Option<&str>) -> Result<String> {
    let q = query.or_else(|| a.get("session")).unwrap_or("");
    let t = resolve(a, c, &["session"], q).await?;
    Ok(required(&t, "session_id")?.to_owned())
}

pub(super) async fn pick(a: &Args, c: &mut Control, kinds: &[&str], q: &str) -> Result<Value> {
    let t = resolve(a, c, kinds, q).await?;
    attach(c, required(&t, "session_id")?).await?;
    let mut ids = json!({"session_id":t["session_id"]});
    let key = format!("{}_id", required(&t, "kind")?);
    ids[&key] = t[&key].clone();
    Ok(ids)
}

pub(super) async fn block(a: &Args, c: &mut Control, query: Option<&str>) -> Result<Value> {
    pick(
        a,
        c,
        &["block"],
        query.or_else(|| a.get("block")).unwrap_or(""),
    )
    .await
}

/// The short method belongs to this particular block. Resolve it against
/// the advertised API before dispatching. A dotted name must never turn
/// a block command into an arbitrary control RPC.
pub(super) async fn check_method(c: &mut Control, ids: &Value, name: &str) -> Result<()> {
    let info = c.call("session.describe_block", ids.clone()).await?;
    let block = &info["block"];
    if block["block_id"] != ids["block_id"] {
        return Err(Error::internal("unexpected block in server response"));
    }
    let methods = info["api"]["methods"]
        .as_object()
        .ok_or_else(|| Error::internal("missing block API"))?;
    if !methods.contains_key(name) || name.contains('.') {
        let id = super::output::id(&ids["block_id"], true);
        let mut names = methods
            .keys()
            .map(|k| super::output::clean(k))
            .collect::<Vec<_>>();
        names.sort_unstable();
        names.truncate(128);
        return Err(Error::internal(format!(
            "block {id} has no method {name:?}; methods: {}",
            names.join(", ")
        )));
    }
    Ok(())
}

pub(super) async fn terminal_call(
    c: &mut Control,
    ids: &Value,
    name: &str,
    args: Value,
) -> Result<Value> {
    c.call(
        &format!("{}.{name}", crate::rex::CREATOR),
        json!({"session_id":ids["session_id"],"block_id":ids["block_id"],"args":args}),
    )
    .await
}

pub(super) async fn capture(c: &mut Control, ids: &Value, a: &Args) -> Result<String> {
    let args = json!({"format":a.get("format").unwrap_or("text"),"trim":a.flag("trim"),"unwrap":a.flag("unwrap"),"max_bytes":983040});
    let mut chunk = terminal_call(c, ids, "format", args).await?;
    let mut text = chunk["content"].as_str().unwrap_or_default().to_owned();
    while chunk["id"].as_u64().is_some()
        && chunk["eof"] != true
        && chunk["total"]
            .as_u64()
            .is_some_and(|n| n > text.len() as u64)
    {
        let args = json!({"id":chunk["id"],"offset":text.len(),"max_bytes":983040});
        chunk = terminal_call(c, ids, "blob_read", args).await?;
        text.push_str(required(&chunk, "data")?);
        if text.len() > 64 * 1024 * 1024 {
            return Err(Error::bad("capture too large"));
        }
    }
    if a.flag("trim") {
        text.truncate(text.trim_end_matches(['\n', '\r']).len())
    }
    Ok(text)
}
