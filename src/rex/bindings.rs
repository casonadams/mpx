//! Stack client defaults, server and per-client scripts, then overrides.
//! A removal only affects layers below it. Unrecognized physical keys
//! remain opaque so older servers can serve newer clients.
use super::{Error, Result, help, required};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};

pub fn canonical(key: &str) -> String {
    if key.contains('>') || key.contains(char::is_whitespace) {
        return key.to_owned();
    }
    let mut parts = key.split('+').collect::<Vec<_>>();
    let last = parts.pop().unwrap_or_default();
    if last.is_empty() {
        return key.into();
    }
    let mut mask = 0;
    for part in parts {
        mask |= match part.to_ascii_lowercase().as_str() {
            "control" | "ctrl" => 1,
            "option" | "alt" => 2,
            "shift" => 4,
            "cmd" | "command" | "super" | "meta" => 8,
            _ => return key.into(),
        };
    }
    let mut s = String::new();
    for (bit, prefix) in [(1, "ctrl+"), (2, "alt+"), (4, "shift+"), (8, "cmd+")] {
        if mask & bit != 0 {
            s += prefix
        }
    }
    if last.starts_with('[') && last.ends_with(']') {
        return s + last;
    }
    let lower = last.to_ascii_lowercase();
    if super::input::key_event(&lower, "press").is_err() {
        return key.into();
    }
    s + match lower.as_str() {
        "return" => "enter",
        "esc" => "escape",
        v => v,
    }
}

pub fn sequence(input: &Value) -> Result<Vec<String>> {
    let keys = input
        .as_array()
        .filter(|v| !v.is_empty() && v.len() <= 32)
        .ok_or_else(|| Error::bad("expected a nonempty key sequence"))?;
    keys.iter()
        .map(|v| {
            v.as_str()
                .filter(|s| !s.is_empty() && s.len() <= 128)
                .map(canonical)
                .ok_or_else(|| Error::bad("invalid key"))
        })
        .collect()
}

fn mode(v: &Value) -> Result<Option<&str>> {
    let Some(m) = v.get("mode") else {
        return Ok(None);
    };
    let name = m
        .as_str()
        .filter(|s| {
            !s.is_empty()
                && *s != "root"
                && s.len() <= 128
                && s.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
        })
        .ok_or_else(|| Error::bad("invalid mode name"))?;
    Ok(Some(name))
}

fn items<'a>(v: &'a Value, k: &str) -> Result<&'a [Value]> {
    match &v[k] {
        Value::Null => Ok(&[]),
        Value::Array(a) if a.len() <= 4096 => Ok(a),
        _ => Err(Error::bad(format!("invalid {k} list"))),
    }
}

#[derive(Default)]
struct Stack {
    bindings: Vec<Value>,
    modes: BTreeMap<String, Value>,
    diagnostics: Vec<Value>,
}

impl Stack {
    fn declare(&mut self, name: &str) -> &mut Value {
        self.modes
            .entry(name.into())
            .or_insert_with(|| json!({"name":name,"exclusive":false}))
    }

    fn layer(&mut self, layer: &Value, source: Option<&str>, defaults: bool) -> Result<()> {
        if self.bindings.len() + items(layer, "bindings")?.len() > 4096 {
            return Err(Error::bad("too many bindings"));
        }
        for r in items(layer, "removals")? {
            let mode = mode(r)?;
            let whole = mode.is_some() && (r["keys"].is_null() || r["keys"] == json!([]));
            if whole {
                if !r["action"].is_null() {
                    return Err(Error::bad("cannot remove a mode and action together"));
                }
                self.modes.remove(mode.unwrap());
                self.bindings.retain(|b| b["mode"] != r["mode"]);
                continue;
            }
            let seq = sequence(&r["keys"])?;
            let keys = json!(seq);
            let count = self.bindings.len();
            self.bindings.retain(|b| {
                b["mode"] != r["mode"]
                    || b["keys"] != keys
                    || (!r["action"].is_null() && b["action"] != r["action"])
            });
            if let Some(name) = mode.filter(|_| r["action"].is_null()) {
                let m = self.declare(name);
                if m["blocked"].is_null() {
                    m["blocked"] = json!([])
                }
                let list = m["blocked"].as_array_mut().unwrap();
                if !list.contains(&keys) {
                    list.push(keys)
                }
            } else if !defaults && count == self.bindings.len() {
                let key = seq.join(" ");
                self.diagnostics.push(
                    json!({"severity":"warning","source":source.or_else(||r["source"].as_str()),
                    "message":format!("nothing is bound to {key:?}"),"key":key}),
                );
            }
        }
        for m in items(layer, "modes")? {
            let name = required(m, "name")?;
            mode(&json!({"mode":name}))?;
            let dest = self.declare(name);
            for k in ["exclusive", "title", "timeout_ms"] {
                if !m[k].is_null() {
                    dest[k] = m[k].clone()
                }
            }
        }
        for b in items(layer, "bindings")? {
            let mut item = json!({"keys":sequence(&b["keys"])?,"action":required(b,"action")?,
                "source":source.or_else(||b["source"].as_str()).unwrap_or("init.lua")});
            if let Some(m) = mode(b)? {
                self.declare(m);
                item["mode"] = json!(m)
            }
            for k in ["args", "when", "repeat", "description"] {
                if !b[k].is_null() {
                    item[k] = b[k].clone()
                }
            }
            self.bindings.push(item);
        }
        self.diagnostics
            .extend_from_slice(items(layer, "diagnostics")?);
        Ok(())
    }

    fn check(&mut self, actions: &[Value], defaults: &HashSet<&str>) {
        let mut first = BTreeMap::new();
        let mut warned = HashSet::new();
        for b in &self.bindings {
            let action = b["action"].as_str().unwrap();
            let keys = b["keys"].as_array().unwrap();
            let key = keys
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(" ");
            let index = (b["mode"].as_str(), keys[0].as_str());
            let top = first.entry(index).or_insert(b);
            let bottom = |v: &Value| defaults.contains(v["source"].as_str().unwrap_or_default());
            let issue = if (keys.len() == 1) != (top["keys"].as_array().unwrap().len() == 1) {
                if !warned.insert(index) || (bottom(b) && bottom(top)) {
                    continue;
                }
                format!("a higher binding shadows {key:?}")
            } else if action == "client.mode.enter"
                && !self
                    .modes
                    .contains_key(b["args"]["name"].as_str().unwrap_or_default())
            {
                "unknown mode".into()
            } else if !actions.is_empty()
                && action != "client.key.forward"
                && !actions.iter().any(|a| a["name"] == action)
            {
                format!("unknown action {action:?}")
            } else {
                continue;
            };
            let mut d = json!({"severity":"warning","source":b["source"],"action":action,"key":key,"message":issue});
            if !b["mode"].is_null() {
                d["mode"] = b["mode"].clone()
            }
            self.diagnostics.push(d);
        }
    }
}

/// Config and client layers have already been evaluated by the script
/// loader. No client may query or replace a different client's shortcuts.
pub fn resolve(p: &Value, config: &Value, client: &Value) -> Result<Value> {
    for_host(p, config, client, true)
}

pub(super) fn for_host(p: &Value, config: &Value, client: &Value, files: bool) -> Result<Value> {
    if p.get("client_id").is_some() || p.get("bindings").is_some() {
        return Err(Error::bad("provide defaults and overrides for this client"));
    }
    let mut stack = Stack::default();
    let mut names = HashSet::new();
    let mut defaults = HashSet::new();
    for group in ["defaults", "overrides"] {
        if group == "overrides" {
            stack.layer(config, None, false)?;
            stack.layer(client, None, false)?;
        }
        for layer in items(p, group)? {
            let name = required(layer, "name")?;
            if name.contains(':') || !names.insert(name) {
                return Err(Error::bad("invalid or duplicate layer name"));
            }
            if group == "defaults" {
                defaults.insert(name);
            }
            stack.layer(layer, Some(name), group == "defaults")?;
        }
    }
    stack.bindings.reverse();
    let mut result = help::keymap(files);
    let mut actions = items(config, "actions")?.to_vec();
    let configured = actions.len();
    actions.extend_from_slice(items(&result, "actions")?);
    let mut known = items(p, "actions")?.to_vec();
    if !known.is_empty() {
        known.extend_from_slice(&actions);
    }
    stack.check(&known, &defaults);
    match p["server_actions"].as_str() {
        Some("none") => {
            result.as_object_mut().unwrap().remove("actions");
        }
        Some("configured") => result["actions"] = json!(&actions[..configured]),
        _ => result["actions"] = Value::Array(actions),
    }
    result["bindings"] = Value::Array(stack.bindings);
    result["diagnostics"] = Value::Array(stack.diagnostics);
    if !stack.modes.is_empty() {
        result["modes"] = Value::Array(stack.modes.into_values().collect());
    }
    if config["config"].is_object() {
        result["config"] = config["config"].clone();
    }
    Ok(result)
}
