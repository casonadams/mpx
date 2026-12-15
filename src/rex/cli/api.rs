use super::{Args, Control, Error, Result, lookup, output, pretty};
use serde_json::{Value, json};
use std::io::{self, IsTerminal, Read};

pub(super) fn read_text(reader: impl Read) -> Result<String> {
    let mut text = String::new();
    reader
        .take((crate::rex::MAX_MESSAGE + 1) as u64)
        .read_to_string(&mut text)?;
    if text.len() > crate::rex::MAX_MESSAGE {
        return Err(Error::bad("request too large"));
    }
    Ok(text)
}

pub(super) fn body(a: &Args, i: usize) -> Result<Value> {
    if a.words.len() > i + 1 {
        return Err(Error::bad("expected one JSON object"));
    }
    object(a.words.get(i).map(String::as_str))
}

pub(super) fn object(value: Option<&str>) -> Result<Value> {
    let (text, source) = match value {
        None => return Ok(json!({})),
        Some("-") => (read_text(io::stdin().lock())?, "stdin"),
        Some(file) if file.starts_with('@') => {
            (read_text(std::fs::File::open(&file[1..])?)?, "file")
        }
        Some(v) => (v.into(), "argument"),
    };
    let p: Value = serde_json::from_str(&text)?;
    if !p.is_object() {
        return Err(Error::bad(format!("JSON from {source} must be an object")));
    }
    Ok(p)
}

pub(super) fn result(v: &Value) -> Result<i32> {
    if io::stdout().is_terminal() {
        pretty(v)?
    } else {
        println!("{v}")
    }
    Ok(0)
}

fn session_id(id: &Value) -> Result<String> {
    let s = match id {
        Value::Null => "",
        Value::String(s) => s.as_str(),
        _ => return Err(Error::bad("session_id must be a string")),
    };
    let raw = s.strip_prefix("session:").ok_or_else(|| {
        Error::bad(format!(
            "invalid session_id: session ID must start with \"session:\": {s:?}"
        ))
    })?;
    let uuid = uuid::Uuid::try_parse(raw)
        .map_err(|e| Error::bad(format!("invalid session_id: invalid session ID UUID: {e}")))?;
    Ok(format!("session:{uuid}"))
}

async fn call(a: &Args, c: &mut Control) -> Result<i32> {
    let method = a.required(2)?;
    let mut p = body(a, 3)?;
    // A session_id in a raw request scopes the control stream, just
    // like -s. The server requires attachment even for read-only calls.
    let mut target = p.get("session_id").map(session_id).transpose()?;
    if a.get("session").is_some() {
        let sid = lookup::session(a, c, None).await?;
        if target.as_ref().is_some_and(|id| *id != sid) {
            return Err(Error::bad("conflicting session_id"));
        }
        target = Some(sid);
    }
    if let Some(sid) = target {
        if method != "session.attach" {
            lookup::attach(c, &sid).await?;
        }
        p["session_id"] = json!(sid);
    }
    let reply = c.call(method, p).await.map_err(|e| {
        // The CLI distinguishes malformed local JSON (usage) from
        // an API call accepted by the CLI but refused by the server.
        if e.code == "bad_request" {
            Error::internal(e.message)
        } else {
            e
        }
    })?;
    result(&reply)
}

fn methods(doc: &Value) -> impl Iterator<Item = &Value> {
    let blocks = doc["block_types"].as_array().into_iter().flatten();
    std::iter::once(doc)
        .chain(blocks)
        .flat_map(|group| group["methods"].as_array().into_iter().flatten())
}

fn describe(m: &Value) -> Result<()> {
    let input = if m.get("args_schema").is_some() {
        "args_schema"
    } else {
        "input_schema"
    };
    println!(
        "{}\n\nMethod: {}",
        output::clean(m["description"].as_str().unwrap_or_default()),
        output::clean(method_name(m))
    );
    for (key, label) in [(input, "Input schema"), ("output_schema", "Output schema")] {
        if let Some(schema) = m.get(key) {
            println!("\n{label}:");
            pretty(schema)?;
        }
    }
    Ok(())
}

pub(super) async fn api(a: &Args, c: &mut Control) -> Result<i32> {
    if a.word(1) == "call" {
        return call(a, c).await;
    }
    let mut doc = c.call("help.all", json!({})).await?;
    match a.word(1) {
        "ls" | "list" if a.flag("json") => {
            // On some servers help.all omits the HTTP routes that
            // Rex includes in the command line listing.
            if doc["http"].is_null() && doc.is_object() {
                doc["http"] = crate::rex::help::http();
            }
            pretty(&doc)?;
        }
        "ls" | "list" => {
            let mut entries = methods(&doc).collect::<Vec<_>>();
            entries.sort_by(|a, b| method_name(a).cmp(method_name(b)));
            for m in entries {
                let name = output::clean(method_name(m));
                if a.flag("quiet") {
                    println!("{name}");
                } else {
                    let details = output::clean(m["description"].as_str().unwrap_or_default());
                    println!("{name:44}  {details}");
                }
            }
        }
        "describe" => {
            let q = a.required(2)?;
            let m = methods(&doc).find(|m| method_name(m) == q).ok_or_else(|| {
                Error::missing(format!("API method {q:?} not found. Run rex api list"))
            })?;
            if a.flag("json") {
                pretty(m)?;
            } else {
                describe(m)?;
            }
        }
        _ => return Err(Error::bad("expected api call, list or describe")),
    }
    Ok(0)
}

fn method_name(m: &Value) -> &str {
    m["invoke"]["method"]
        .as_str()
        .or_else(|| m["name"].as_str())
        .unwrap_or_default()
}

pub(super) async fn identity(
    a: &Args,
    c: &mut Control,
    connected: &super::Endpoint,
) -> Result<i32> {
    let (s, mut you) = super::server_details(c, connected).await?;
    you["rex_version"] = s["rex_version"].clone();
    for k in [
        "host_id",
        "instance_id",
        "api_revision",
        "started_at",
        "pid",
        "exit_empty",
        "session_count",
        "tailscale",
    ] {
        you[k] = s[k].clone();
    }
    you["endpoint"] = s["endpoint"].clone();
    let target = if let Some(block) = a.get("block") {
        Some(lookup::resolve(a, c, &["block"], block).await?)
    } else if let Some(window) = a.get("window") {
        Some(lookup::resolve(a, c, &["window"], window).await?)
    } else if let Some(session) = a.get("session") {
        Some(lookup::resolve(a, c, &["session"], session).await?)
    } else if let Some(id) = lookup::ambient(a) {
        // A stale pane is no longer the caller's location, even when
        // the server now has only one pane left.
        lookup::resolve(a, c, &["block"], &id)
            .await
            .ok()
            .filter(|v| v["block_id"] == id)
    } else {
        None
    };
    if let Some(v) = target {
        for k in ["session_id", "window_id", "block_id"] {
            if v[k].is_string() {
                you[k] = v[k].clone()
            }
        }
    }
    if a.flag("json") {
        pretty(&you)?
    } else {
        print!("{}", output::status(&s, Some(&you)));
    }
    Ok(0)
}
