use super::{Error, Job, MAX_MESSAGE, Machine, Result};
use crate::rex::{bindings, required, resume};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    io::Read,
    path::{Path, PathBuf},
};

#[derive(Default)]
pub struct Scripts {
    pub layer: Value,
    pub rules: std::sync::Arc<[resume::Rule]>,
    pub(super) machine: Option<Machine>,
}

impl Scripts {
    pub fn report(&self) -> Value {
        let layer = &self.layer;
        let mut value = json!({"path":layer["config"]["path"],"exists":layer["config"]["exists"],
            "settings_incomplete":layer["settings_incomplete"]==true});
        for field in ["bindings", "removals", "modes"] {
            value[field] = json!(layer[field].as_array().map_or(0, Vec::len));
        }
        for field in [
            "actions",
            "settings",
            "removed_settings",
            "resume_rules",
            "resume_rules_omitted",
            "diagnostics",
        ] {
            value[field] = layer[field]
                .as_array()
                .map_or_else(|| json!([]), |a| Value::Array(a.clone()));
        }
        value
    }

    pub fn is_empty(&self) -> bool {
        self.machine.is_none()
    }

    /// A broken init.lua must not prevent reconnecting to the host. Keep
    /// its diagnostics, but never activate a partially loaded trust policy.
    pub fn initial(path: Option<&Path>) -> Self {
        let mut config = json!({"path":path,"generation":1,"exists":false,"hash":""});
        match parse_config(path, &mut config) {
            Ok(scripts) => scripts,
            Err(e) => Self {
                layer: json!({"config":config, "settings_incomplete":true,
                    "diagnostics":[diagnostic(path, &e.message)]}),
                ..Self::default()
            },
        }
    }

    pub fn load(request: &Value) -> Result<Self> {
        if request.get("session_id").is_some() || request.get("client_id").is_some() {
            return Err(Error::bad("scripts apply only to this client"));
        }
        let sources = request["scripts"]
            .as_array()
            .filter(|a| a.len() <= 64)
            .ok_or_else(|| Error::bad("expected a list of scripts"))?;
        if sources.is_empty() {
            return Ok(Self {
                layer: json!({}),
                ..Default::default()
            });
        }
        let machine = Machine::new(&json!({}), false)?;
        let mut remaining = MAX_MESSAGE;
        for s in sources {
            let name = required(s, "name")?;
            let source = s["source"]
                .as_str()
                .ok_or_else(|| Error::bad("missing script source"))?;
            if name.len() > 256 || name.contains(char::is_control) {
                return Err(Error::bad("invalid script name"));
            }
            remaining = remaining
                .checked_sub(source.len())
                .ok_or_else(|| Error::bad("scripts too large"))?;
            machine.start(name, source)?.evaluate()?;
        }
        Self::finish(machine)
    }

    fn finish(machine: Machine) -> Result<Self> {
        let layer = machine.callback("layer", Value::Null)?.evaluate()?;
        bindings::resolve(&json!({}), &layer, &Value::Null)?;
        Ok(Self {
            layer,
            machine: Some(machine),
            ..Default::default()
        })
    }

    pub fn keys(&self) -> Vec<String> {
        self.layer["bindings"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|b| b["action"] == "client.key.forward")
            .filter_map(|b| bindings::sequence(&b["keys"]).ok().map(|s| s.join(">")))
            .collect()
    }

    pub fn contains(&self, name: &str) -> bool {
        self.layer["actions"]
            .as_array()
            .is_some_and(|a| a.iter().any(|v| v["name"] == name))
    }

    pub(super) fn invocation(&self, method: &str, p: Value) -> Result<Job> {
        self.machine
            .as_ref()
            .ok_or_else(|| Error::missing("no script loaded"))?
            .callback(method, p)
    }
}

/// Resolve the server's configuration on its own machine, never against
/// the working directory supplied by a remote request.
pub fn default_path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("REX_CONFIG").filter(|p| !p.is_empty()) {
        return Some(p.into());
    }
    let dir = std::env::var_os(if cfg!(windows) {
        "APPDATA"
    } else {
        "XDG_CONFIG_HOME"
    })
    .filter(|p| !p.is_empty())
    .map(PathBuf::from)
    .or_else(|| std::env::home_dir().map(|p| p.join(".config")))?;
    Some(dir.join("rex/init.lua"))
}

pub fn load_config(path: Option<&Path>, generation: u64) -> Result<Scripts> {
    let mut config = json!({"path":path,"generation":generation,"exists":false,"hash":""});
    parse_config(path, &mut config)
}

pub(super) fn diagnostic(path: Option<&Path>, message: &str) -> Value {
    let file = path
        .and_then(Path::file_name)
        .and_then(|n| n.to_str())
        .unwrap_or("init.lua");
    let first = message.lines().next().unwrap_or(message);
    let text = first
        .strip_prefix("runtime error: ")
        .or_else(|| first.strip_prefix("syntax error: "))
        .unwrap_or(first);
    if let Some((source, detail)) = text.split_once(": ")
        && let Some((name, line)) = source.rsplit_once(':')
        && name.ends_with(".lua")
        && line.parse::<u32>().is_ok()
    {
        return json!({"severity":"error","source":source,"message":detail});
    }
    json!({"severity":"error","source":file,"message":text})
}

fn parse_config(path: Option<&Path>, config: &mut Value) -> Result<Scripts> {
    let mut text = String::new();
    let exists = match path.map(std::fs::File::open).transpose() {
        Ok(Some(file)) => {
            config["exists"] = json!(true);
            file.take((MAX_MESSAGE + 1) as u64)
                .read_to_string(&mut text)?;
            if text.len() > MAX_MESSAGE {
                return Err(Error::bad("configuration too large"));
            }
            true
        }
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
        _ => false,
    };
    let mut scripts = if let Some(path) = path.filter(|_| exists) {
        config["hash"] = json!(format!("{:x}", Sha256::digest(text.as_bytes())));
        let name = path
            .file_name()
            .and_then(|p| p.to_str())
            .unwrap_or("init.lua");
        let machine = Machine::from_file(&json!({}), false, path, text.len())?;
        machine.start(name, &text)?.evaluate()?;
        Scripts::finish(machine)?
    } else {
        Scripts::default()
    };
    scripts.layer["config"] = config.take();
    scripts.rules = resume::configure(&mut scripts.layer).into();
    crate::rex::directory::configure(&mut scripts.layer);
    Ok(scripts)
}
