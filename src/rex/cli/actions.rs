//! Resolve an action once, then invoke it on the same control connection.
use super::{Args, Control, Error, Result, api, lookup, pretty};
use crate::rex::{required, script};
use serde_json::{Value, json};
use std::{io, path::Path};

pub fn arguments(words: &[String], schema: &Value) -> Result<Value> {
    let mut args = json!({});
    for word in words {
        let (key, raw) = word
            .split_once('=')
            .filter(|(k, _)| !k.is_empty())
            .ok_or_else(|| Error::bad("expected KEY=VALUE"))?;
        if args.get(key).is_some() {
            return Err(Error::bad(format!("duplicate argument {key}")));
        }
        let types = &schema["properties"][key]["type"];
        let accepts = |kind: &str| {
            types == kind
                || types
                    .as_array()
                    .is_some_and(|v| v.iter().any(|t| t == kind))
        };
        let v = if accepts("string") && !(raw == "null" && accepts("null")) {
            Value::String(raw.into())
        } else {
            serde_json::from_str(raw).unwrap_or_else(|_| Value::String(raw.into()))
        };
        let valid = types.is_null()
            || match &v {
                Value::Number(n) => {
                    accepts("number") || (accepts("integer") && (n.is_i64() || n.is_u64()))
                }
                Value::String(_) => accepts("string"),
                Value::Bool(_) => accepts("boolean"),
                Value::Array(_) => accepts("array"),
                Value::Object(_) => accepts("object"),
                Value::Null => accepts("null"),
            };
        if !valid {
            return Err(Error::bad(format!("expected {types} for {key}")));
        }
        args[key] = v;
    }
    Ok(args)
}

async fn list(c: &mut Control, client: Option<&str>) -> Result<Value> {
    let method = if client.is_some() {
        "client.inspect"
    } else {
        "client.keymap"
    };
    let p = client.map_or_else(|| json!({}), |id| json!({"client_id":id}));
    let mut reply = c.call(method, p).await?;
    // client.inspect nests its actions under the selected client.
    let actions = if reply.get("actions").is_some() {
        reply.get_mut("actions")
    } else {
        reply.get_mut("client").and_then(|v| v.get_mut("actions"))
    };
    let mut out = json!({});
    out["actions"] = actions.map(Value::take).unwrap_or_else(|| json!([]));
    Ok(out)
}

fn display(a: &Args, v: Value) -> Result<i32> {
    let bad = v["diagnostics"]
        .as_array()
        .is_some_and(|ds| ds.iter().any(|d| d["severity"] == "error"));
    if a.flag("json") {
        pretty(&v)?
    } else {
        for b in v["bindings"].as_array().into_iter().flatten() {
            let keys = b["keys"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(">");
            let prefix = b["mode"]
                .as_str()
                .map_or(String::new(), |m| format!("{m}/"));
            println!(
                "{:28} {:42} {}",
                format!("{prefix}{keys}"),
                required(b, "action")?,
                b["source"].as_str().unwrap_or("")
            );
        }
        if a.word(0) == "actions" {
            for action in v["actions"].as_array().into_iter().flatten() {
                let name = required(action, "name")?;
                let args = &action["args"];
                let keys = args["properties"]
                    .as_object()
                    .into_iter()
                    .flat_map(|m| m.keys())
                    .map(|k| {
                        if args["required"]
                            .as_array()
                            .is_some_and(|ks| ks.iter().any(|v| v == k))
                        {
                            k.clone()
                        } else {
                            format!("{k}?")
                        }
                    })
                    .collect::<Vec<_>>();
                println!(
                    "{name:48} {:24} {}",
                    keys.join(" "),
                    action["title"].as_str().unwrap_or("")
                );
            }
        }
        if a.word(0) == "config" {
            if a.word(1) == "check" {
                println!("path: {}", v["path"].as_str().unwrap_or(""));
                println!("exists: {}", if v["exists"] == true { "yes" } else { "no" });
                for name in [
                    "bindings",
                    "removals",
                    "modes",
                    "actions",
                    "settings",
                    "resume_rules",
                ] {
                    let count = v[name]
                        .as_u64()
                        .unwrap_or_else(|| v[name].as_array().map_or(0, Vec::len) as u64);
                    println!("{}: {count}", name.replace('_', " "));
                }
            } else {
                println!("generation: {}", v["generation"]);
            }
        }
        for d in v["diagnostics"].as_array().into_iter().flatten() {
            eprintln!(
                "{} {} {}",
                d["severity"].as_str().unwrap_or(""),
                d["source"].as_str().unwrap_or(""),
                d["message"].as_str().unwrap_or("")
            );
        }
    }
    Ok(i32::from(bad))
}

pub(super) fn check(a: &Args) -> Result<i32> {
    let path = a
        .get("config")
        .or_else(|| a.words.get(2).map(String::as_str))
        .map(Path::new);
    let path = path.map(Path::to_owned).or_else(script::default_path);
    let report = script::Scripts::initial(path.as_deref()).report();
    display(a, report)
}

async fn target(
    a: &Args,
    c: &mut Control,
    client: Option<&str>,
    name: &str,
    script: bool,
) -> Result<Value> {
    if a.get("block").is_some() || (!script && client.is_none() && name.contains('.')) {
        return lookup::block(a, c, None).await;
    }
    if a.get("session").is_none() && !script && client.is_some() {
        return Ok(json!({}));
    }
    let sid = match lookup::session(a, c, None).await {
        Ok(sid) => sid,
        // Server actions and scripts can run without an implicit session.
        Err(e) if a.get("session").is_none() && matches!(e.status, 400 | 404) => {
            return Ok(json!({}));
        }
        Err(e) => return Err(e),
    };
    let view = lookup::attach(c, &sid).await?;
    let mut target = json!({"session_id":sid});
    if let Some(window) = view["windows"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|w| w["window_id"] == view["active_window_id"])
        && window["focused_block_id"].is_string()
    {
        target["block_id"] = window["focused_block_id"].clone()
    }
    Ok(target)
}

async fn action_arguments(
    a: &Args,
    c: &mut Control,
    client: Option<&str>,
    name: &str,
    params: &[String],
    script: bool,
) -> Result<Value> {
    if let Some(args) = a.get("args") {
        if !params.is_empty() {
            return Err(Error::bad("use --args or KEY=VALUE"));
        }
        return api::object(Some(args));
    }
    if params.is_empty() || script {
        return arguments(params, &Value::Null);
    }
    let actions = list(c, client).await?;
    let schema = actions["actions"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|item| item["name"] == name)
        .map(|item| &item["args"])
        .unwrap_or(&Value::Null);
    arguments(params, schema)
}

pub(super) async fn run(a: &Args, c: &mut Control) -> Result<i32> {
    if a.word(0) == "keymap" {
        let request = a.get("request").map(|file| {
            if file == "-" {
                "-".into()
            } else {
                format!("@{file}")
            }
        });
        return display(
            a,
            c.call("client.keymap", api::object(request.as_deref())?)
                .await?,
        );
    }
    if a.word(0) == "config" {
        if a.word(1) != "reload" {
            return Err(Error::bad("expected config check or reload"));
        }
        return display(a, c.call("server.config_reload", json!({})).await?);
    }
    let client = lookup::client(a, c).await?;
    if a.word(0) == "actions" {
        return display(a, list(c, client.as_deref()).await?);
    }
    let (name, params) = if a.get("eval").is_some() {
        ("inline.lua", &a.words[1..])
    } else {
        (a.required(1)?, &a.words[2..])
    };
    let script = match a.get("eval") {
        Some(code) => Some(code.into()),
        None if name == "-" => Some(api::read_text(io::stdin().lock())?),
        None if name.ends_with(".lua") || name.contains('/') => {
            Some(api::read_text(std::fs::File::open(name)?)?)
        }
        _ => None,
    };
    let args = action_arguments(a, c, client.as_deref(), name, params, script.is_some()).await?;
    let origin = a.get("origin").unwrap_or("cli");
    if !matches!(origin, "key" | "palette" | "api" | "cli") {
        return Err(Error::bad("invalid action origin"));
    }
    let mut request = target(a, c, client.as_deref(), name, script.is_some()).await?;
    request["origin"] = json!(origin);
    if let Some(id) = &client {
        request["client_id"] = json!(id)
    }
    let (result, code) = if let Some(source) = script {
        request["args"] = args;
        super::scripts::run(a, c, name, &source, &request).await?
    } else {
        if a.get("action").is_some() {
            return Err(Error::bad("--action requires a Lua script"));
        }
        request["action"] = json!(name);
        if !params.is_empty() || a.get("args").is_some() {
            request["args"] = args
        }
        let method = if client.is_some() {
            "client.perform"
        } else {
            "client.action"
        };
        let mut reply = c.call(method, request).await.map_err(|e| {
            if e.code == "not_found" && method == "client.action" {
                if e.message.contains("defines no action")
                    || e.message.contains("unknown server action")
                    || e.message.contains("unknown block action")
                {
                    Error::internal(format!(
                        "no action named {name:?}. Run \"rex actions\" to list them."
                    ))
                } else {
                    Error::internal(e.message)
                }
            } else {
                e
            }
        })?;
        (reply["result"].take(), 0)
    };
    if a.flag("json") {
        pretty(&result)?
    } else if let Some(s) = result.as_str() {
        println!("{s}")
    } else if !result.is_null() && result != json!({}) {
        println!("{result}")
    }
    Ok(code)
}
