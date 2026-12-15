use super::{Args, Control, Error, Result, lookup, split};
use crate::rex::required;
use serde_json::{Value, json};

pub(super) async fn focus(a: &Args, c: &mut Control, n: usize) -> Result<i32> {
    let resource = a.word(0);
    let q = if matches!(resource, "window" | "block") {
        a.word(n)
    } else {
        a.required(n)?
    };
    if a.words.len() > n + 1 {
        return Err(Error::bad("expected one focus target"));
    }
    let navigation = match (resource, q) {
        ("window", "next") => Some("session.focus_next_window"),
        ("window", "prev") => Some("session.focus_previous_window"),
        ("focus", "next") => Some("session.focus_next_pane"),
        ("focus", "prev") => Some("session.focus_previous_pane"),
        ("focus", "left" | "right" | "up" | "down") => Some("session.focus_direction"),
        _ => None,
    };
    let (method, p) = match navigation {
        Some(method) => {
            let sid = lookup::session(a, c, None).await?;
            lookup::attach(c, &sid).await?;
            let mut p = json!({"session_id":sid,"wrap":a.flag("wrap")});
            if method == "session.focus_direction" {
                p["direction"] = json!(q);
            }
            (method, p)
        }
        _ => {
            let kinds: &[&str] = match a.word(0) {
                "window" => &["window"],
                "block" => &["block"],
                _ => &["block", "window"],
            };
            let p = lookup::pick(a, c, kinds, q).await?;
            let method = if p["block_id"].is_string() {
                "session.focus_block"
            } else {
                "session.focus_window"
            };
            (method, p)
        }
    };
    c.call(method, p).await?;
    Ok(0)
}

pub(super) async fn arrange(a: &Args, c: &mut Control, cmd: &str, n: usize) -> Result<i32> {
    let args = &a.words[n..];
    let target = match (cmd, args) {
        ("move", [_, _]) | ("zoom" | "resize", []) => None,
        ("move", [b, _, _]) | ("zoom" | "resize", [b]) | ("swap", [b, _]) => Some(b.as_str()),
        _ => return Err(Error::bad(format!("invalid arguments for {cmd}"))),
    };
    let mut p = lookup::block(a, c, target).await?;
    let method = match cmd {
        "zoom" => {
            if a.flag("on") && a.flag("off") {
                return Err(Error::bad("--on and --off conflict"));
            }
            if a.flag("on") || a.flag("off") {
                p["zoom"] = json!(a.flag("on"))
            }
            "session.zoom_block"
        }
        "resize" => {
            let view = c
                .call("session.view", json!({"session_id":p["session_id"]}))
                .await?;
            p = resize_request(
                &view,
                required(&p, "block_id")?,
                a.get("ratio")
                    .ok_or_else(|| Error::bad("expected --ratio PCT"))?,
                a.get("direction"),
            )?;
            "session.resize_pane"
        }
        _ => {
            let other = lookup::resolve(a, c, &["block"], args.last().unwrap()).await?;
            if other["session_id"] != p["session_id"] {
                return Err(Error::bad("blocks must share a session"));
            }
            if cmd == "swap" {
                p["other_block_id"] = other["block_id"].clone();
                "session.swap_blocks"
            } else {
                p["anchor_block_id"] = other["block_id"].clone();
                split(&mut p, &args[args.len() - 2], a.get("ratio"))?;
                "session.move_block"
            }
        }
    };
    c.call(method, p).await?;
    Ok(0)
}

/// The closest split of the requested orientation determines the pair of
/// opposite leaves passed to session.resize_pane.
pub fn resize_request(view: &Value, id: &str, pct: &str, direction: Option<&str>) -> Result<Value> {
    fn find<'a>(node: &'a Value, id: &str, axis: Option<&str>) -> Option<(&'a Value, bool)> {
        let s = node.get("split")?;
        for (side, before) in [("before", true), ("after", false)] {
            if let Some(found) = find(&s[side], id, axis) {
                return Some(found);
            }
            if axis.is_none_or(|axis| axis == s["direction"]) && contains(&s[side], id) {
                return Some((s, before));
            }
        }
        None
    }
    fn contains(node: &Value, id: &str) -> bool {
        node["block_id"] == id
            || node
                .get("split")
                .is_some_and(|s| contains(&s["before"], id) || contains(&s["after"], id))
    }
    fn leaf(mut node: &Value) -> Result<&str> {
        while let Some(s) = node.get("split") {
            node = &s["before"]
        }
        required(node, "block_id")
    }
    let pct = pct
        .parse::<u32>()
        .ok()
        .filter(|n| (1..100).contains(n))
        .ok_or_else(|| Error::bad("expected 1 to 99"))?;
    let (s, before) = view["windows"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|w| w["layers"].as_array().into_iter().flatten())
        .find_map(|l| find(&l["layout"], id, direction))
        .ok_or_else(|| Error::missing("split not found"))?;
    Ok(
        json!({"session_id":view["session_id"],"direction":s["direction"],
        "before_block_id":leaf(&s["before"])?,"after_block_id":leaf(&s["after"])?,
        "ratio":f64::from(if before{pct}else{100-pct})/100.}),
    )
}

pub(super) async fn reorder(a: &Args, c: &mut Control, kind: &str) -> Result<i32> {
    let positions = ["before", "after", "index"]
        .into_iter()
        .filter(|k| a.get(k).is_some())
        .count();
    if positions > 1 || (positions == 0 && a.get("to").is_none()) {
        return Err(Error::bad("choose one position, or use --to SESSION"));
    }
    if a.flag("focus") && a.get("to").is_none() {
        return Err(Error::bad("--focus requires --to"));
    }
    let mut p = lookup::pick(
        a,
        c,
        &[kind],
        a.words
            .get(2)
            .map(String::as_str)
            .or_else(|| a.get(kind))
            .unwrap_or(""),
    )
    .await?;
    let (collection, method, rows) = if let Some(to) = a.get("to") {
        if kind != "window" {
            return Err(Error::bad("--to expects a window"));
        }
        let sid = lookup::session(a, c, Some(to)).await?;
        let destination = lookup::attach(c, &sid).await?;
        p["to_session_id"] = json!(sid);
        p["focus"] = json!(a.flag("focus"));
        ("windows", "session.transfer_window", destination)
    } else if kind == "window" {
        (
            "windows",
            "session.move_window",
            c.call("session.view", json!({"session_id":p["session_id"]}))
                .await?,
        )
    } else {
        (
            "sessions",
            "session.move",
            c.call("session.list", json!({})).await?,
        )
    };
    let key = format!("{kind}_id");
    let ids: Vec<_> = rows[collection]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| r[&key].as_str())
        .filter(|id| *id != p[&key])
        .collect();
    let index = if positions == 0 {
        ids.len()
    } else if let Some(index) = a.get("index") {
        index
            .parse::<usize>()
            .ok()
            .and_then(|i| i.checked_sub(1))
            .ok_or_else(|| Error::bad("expected a one-based index"))?
    } else {
        let q = a.get("before").or_else(|| a.get("after")).unwrap();
        let scope = rows["session_id"].as_str().or_else(|| a.get("session"));
        let t = lookup::resolve_in(a, c, &[kind], q, scope).await?;
        if t[&key] == p[&key] {
            return Ok(0);
        }
        ids.iter()
            .position(|id| *id == t[&key])
            .ok_or_else(|| Error::missing("destination not found"))?
            + usize::from(a.get("after").is_some())
    };
    if let Some(id) = ids.get(index) {
        p[format!("before_{key}")] = json!(id)
    }
    c.call(method, p).await?;
    Ok(0)
}
