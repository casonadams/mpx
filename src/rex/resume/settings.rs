//! Resolve ordered rex.set calls into both the configuration report and
//! the actual policy. Never advertise a rule we could not compile.
use super::Rule;
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Default)]
struct Entry {
    source: String,
    value: Value,
    edits: BTreeMap<String, Value>,
    last: String,
}

impl Entry {
    fn change(&mut self, key: &str, member: &str, source: &str, value: &Value) {
        self.last = source.into();
        if member.is_empty() {
            self.source = source.into();
            self.value = value.clone();
            self.edits.clear();
            return;
        }
        if !self.value.is_object() {
            self.value = json!({});
            self.source = source.into();
            self.edits.clear();
        }
        let mut edit = json!({"key":key,"source":source});
        let (target, name) = match member.split_once('.') {
            Some((group, name)) if matches!(group, "flags" | "env") => {
                if !self.value[group].is_object() {
                    self.value[group] = json!({})
                }
                (&mut self.value[group], name)
            }
            _ => {
                let prefix = format!("{key}.");
                self.edits.retain(|k, _| !k.starts_with(&prefix));
                (&mut self.value, member)
            }
        };
        if value == false && name != "detect" {
            edit["removed"] = json!(true);
            target.as_object_mut().unwrap().remove(name);
        } else if member.starts_with("flags.") && value.is_string() && target[name].is_object() {
            // A policy-only change keeps the previous value count.
            let flag = &mut target[name];
            let slot = if flag.get("action").is_some() {
                "action"
            } else {
                "1"
            };
            flag[slot] = value.clone();
        } else {
            target[name] = value.clone();
        }
        self.edits.insert(key.into(), edit);
    }
}

fn diagnostic(issues: &mut Vec<Value>, severity: &str, source: &str, message: &str) {
    issues.push(json!({"source":source,"severity":severity,"message":message}));
}

struct Config {
    entries: BTreeMap<String, Entry>,
    diagnostics: Vec<Value>,
    defaults: Option<Value>,
}

impl Config {
    fn apply(&mut self, item: &Value) {
        let key = item["key"].as_str().unwrap_or("");
        let source = item["source"].as_str().unwrap_or("init.lua");
        let value = &item["value"];
        if key == "resume.defaults" {
            if !value.is_boolean() {
                diagnostic(
                    &mut self.diagnostics,
                    "error",
                    source,
                    "resume.defaults requires a boolean",
                );
            } else {
                self.defaults = Some(item.clone())
            }
            return;
        }
        let Some(path) = key.strip_prefix("resume.trust.") else {
            diagnostic(
                &mut self.diagnostics,
                "warning",
                source,
                &format!("unknown setting {key:?}"),
            );
            return;
        };
        let (name, member) = path.split_once('.').unwrap_or((path, ""));
        if name.is_empty() || name.len() > 128 || name.contains(char::is_control) {
            return diagnostic(&mut self.diagnostics, "error", source, "invalid rule name");
        }
        if member.is_empty() && !(value.is_object() || value == false) {
            return diagnostic(
                &mut self.diagnostics,
                "error",
                source,
                &format!("{key} requires a rule or false"),
            );
        }
        self.entries
            .entry(name.into())
            .or_default()
            .change(key, member, source, value);
    }
}

pub(crate) fn configure(layer: &mut Value) -> Vec<Rule> {
    // Public Rex 1.0.1 config-check defaults. Keep option arities with
    // their policy to avoid treating a flag's operand as a new switch.
    let defaults: BTreeMap<String, Value> =
        serde_json::from_str(include_str!("defaults.json")).expect("invalid built-in rules");
    let mut config = Config {
        entries: defaults
            .into_iter()
            .map(|(name, value)| {
                (
                    name,
                    Entry {
                        source: "default".into(),
                        value,
                        ..Default::default()
                    },
                )
            })
            .collect(),
        diagnostics: layer["diagnostics"]
            .take()
            .as_array()
            .cloned()
            .unwrap_or_default(),
        defaults: None,
    };
    for item in layer["changes"].take().as_array().into_iter().flatten() {
        config.apply(item);
    }
    let disabled = config.defaults.as_ref().filter(|d| d["value"] == false);
    let mut settings = config.defaults.iter().cloned().collect::<Vec<_>>();
    let mut removed = Vec::new();
    let mut rules = Vec::new();
    let mut effective = Vec::new();
    let mut omitted = Vec::new();
    for (name, entry) in config.entries {
        let key = format!("resume.trust.{name}");
        let source = entry.source;
        let builtin = source == "default";
        let changes = entry.edits.into_values().collect::<Vec<_>>();
        if entry.value == false {
            removed.push(json!({"key":key,"source":source}));
            omitted.push(json!({"name":name,"source":source,"reason":"removed"}));
            continue;
        }
        if !builtin || !changes.is_empty() {
            let mut setting = json!({"key":key,"value":entry.value,"source":source});
            if !changes.is_empty() {
                setting["members"] = json!(changes)
            }
            settings.push(setting);
        }
        if let Some(off) = disabled.filter(|_| builtin) {
            if !changes.is_empty() {
                diagnostic(
                    &mut config.diagnostics,
                    "warning",
                    &entry.last,
                    &format!("{key} is disabled by resume.defaults"),
                );
            }
            omitted.push(json!({"name":name,"source":off["source"],"reason":"defaults_off"}));
            continue;
        }
        match Rule::compile(&name, &entry.value) {
            Ok(rule) => {
                let mut item = json!({"name":name,"source":source,"rule":entry.value});
                if builtin {
                    item["built_in"] = json!(true)
                }
                if !changes.is_empty() {
                    item["changes"] = json!(changes)
                }
                if !rule.env.is_empty() {
                    item["kept_env"] = json!(rule.env)
                }
                effective.push(item);
                rules.push(rule);
            }
            Err(reason) => {
                diagnostic(
                    &mut config.diagnostics,
                    "warning",
                    &entry.last,
                    &format!("{key} ignored · {reason}"),
                );
                omitted.push(json!({"name":name,"reason":"mistake","source":entry.last}));
            }
        }
    }
    layer["settings"] = Value::Array(settings);
    layer["removed_settings"] = Value::Array(removed);
    layer["resume_rules"] = Value::Array(effective);
    layer["resume_rules_omitted"] = Value::Array(omitted);
    layer["diagnostics"] = Value::Array(config.diagnostics);
    rules
}
