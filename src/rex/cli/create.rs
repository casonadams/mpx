use super::{Args, Control, Error, Result, lookup, pretty, wait};
use crate::rex::{SHELL, required};
use serde_json::{Value, json};

pub fn options(a: &Args) -> Result<Value> {
    let mut opts = json!({});
    if a.get("shell") == Some("none")
        && (a.command.is_empty() || a.flag("interactive") || a.flag("login"))
    {
        return Err(Error::bad("--shell=none requires a direct command"));
    }
    if !a.command.is_empty() {
        opts["command"] = json!(a.command)
    }
    if let Some(shell) = a.get("shell") {
        opts["shell"] = json!(shell);
        if shell == "none" {
            opts["login"] = json!(false)
        }
    }
    if let Some(cwd) = a.get("cwd") {
        opts["cwd"] = json!(cwd)
    }
    if a.flag("keep-open") {
        opts["exit"]["on_completion"] = json!(false)
    }
    if a.flag("interactive") {
        opts["interactive"] = json!(true)
    }
    if a.get("login").is_some() {
        opts["login"] = json!(a.flag("login"))
    }
    for (name, value) in environment(a)? {
        opts["env"][name] = Value::String(value);
    }
    Ok(opts)
}

pub(super) fn environment(a: &Args) -> Result<Vec<(String, String)>> {
    a.flags
        .get("env")
        .into_iter()
        .flatten()
        .map(|pair| {
            let (name, literal) = pair
                .split_once('=')
                .map_or((pair.as_str(), None), |(k, v)| (k, Some(v)));
            if name.is_empty() || name.contains(char::is_control) {
                return Err(Error::bad("invalid environment name"));
            }
            let value = match literal {
                Some(value) => value.to_owned(),
                None => {
                    std::env::var(name).map_err(|_| Error::bad(format!("{name} is not set")))?
                }
            };
            Ok((name.to_owned(), value))
        })
        .collect()
}

pub fn split(p: &mut Value, side: &str, ratio: Option<&str>) -> Result<()> {
    let (direction, before) = match side {
        "above" => ("vertical", true),
        "below" => ("vertical", false),
        "left" => ("horizontal", true),
        "right" => ("horizontal", false),
        _ => return Err(Error::bad("expected left, right, above or below")),
    };
    if let Some(ratio) = ratio {
        let percent = ratio
            .parse::<u32>()
            .ok()
            .filter(|n| (1..100).contains(n))
            .ok_or_else(|| Error::bad("ratio must be an integer from 1 to 99"))?;
        p["ratio"] = json!(f64::from(if before { percent } else { 100 - percent }) / 100.);
    }
    p["direction"] = json!(direction);
    p["side"] = json!(if before { "before" } else { "after" });
    Ok(())
}

pub(super) async fn create(a: &Args, c: &mut Control, kind: &str, n: usize) -> Result<i32> {
    let is_split = kind == "split" || (kind == "run" && a.get("split").is_some());
    if kind == "run" && a.command.is_empty() {
        return Err(Error::bad("expected run -- COMMAND"));
    }
    if a.words.len() > n + usize::from(matches!(kind, "new" | "window" | "block")) {
        return Err(Error::bad("unexpected argument, put the command after --"));
    }
    if !is_split && (a.get("ratio").is_some() || a.get("block").is_some()) {
        return Err(Error::bad("--block and --ratio require a split"));
    }
    let opts = options(a)?;
    let mut block = json!({"flavor":SHELL,"options":opts});
    if let Some(label) = a.get("label") {
        block["label"] = json!(label)
    }
    let mut p = json!({"layout":{"block":block}});
    let label = match kind {
        "new" => a.get("window"),
        "window" => a.words.get(n).map(String::as_str),
        _ => None,
    };
    if let Some(label) = label {
        p["window_label"] = json!(label)
    }
    if kind == "new" {
        let mut s = json!({"initial_windows":[p]});
        if let Some(label) = a.words.get(n) {
            s["label"] = json!(label)
        }
        let result = c.call("session.create", s).await?;
        if a.flag("json") {
            pretty(&result)?
        } else {
            println!("{}", required(&result, "session_id")?)
        }
        return Ok(0);
    }
    let (sid, method) = if is_split {
        split(&mut p, a.get("split").unwrap_or("right"), a.get("ratio"))?;
        let anchor = lookup::block(a, c, None).await?;
        p["anchor_id"] = anchor["block_id"].clone();
        (
            required(&anchor, "session_id")?.to_owned(),
            "session.new_split",
        )
    } else {
        let sid = lookup::session(a, c, None).await?;
        lookup::attach(c, &sid).await?;
        let method = if kind == "block" {
            let flavor = a.required(n)?;
            p = block;
            if flavor != "shell" {
                p["flavor"] = json!(flavor)
            }
            "session.new_block"
        } else {
            "session.new_window"
        };
        (sid, method)
    };
    if kind != "block" {
        p["focus"] = json!(a.enabled("focus"))
    }
    p["session_id"] = json!(sid);
    let result = c.call(method, p).await?;
    let bid = result["block_ids"][0]
        .as_str()
        .or_else(|| result["block_id"].as_str())
        .ok_or_else(|| Error::internal("missing created block id"))?;
    if a.flag("json") {
        pretty(&result)?
    } else if kind == "window" {
        println!("{}", required(&result, "window_id")?)
    } else {
        println!("{bid}")
    }
    if a.flag("wait") {
        wait::for_target(a, c, json!({"session_id":sid,"block_id":bid}), false).await
    } else {
        Ok(0)
    }
}
