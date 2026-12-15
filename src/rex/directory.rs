//! The account's Rex host directory. Entries are opaque data to the
//! server. They are never dialed or imported into the device's SSH
//! profiles by a server event.
mod config;
use super::{
    Error, Result,
    host::{Host, now},
    id, required,
};
pub(super) use config::configure;
use serde::{Deserialize, Serialize, Serializer, ser::SerializeMap};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeSet, HashMap},
    path::{Path, PathBuf},
};
use uuid::Uuid;

fn normalize(mut host: Value, previous: &[Value]) -> Result<Value> {
    let key = match host.get("id") {
        None => id("host"),
        Some(v)
            if v.as_str().is_some_and(|id| {
                id.strip_prefix("host:")
                    .is_some_and(|s| Uuid::try_parse(s).is_ok())
            }) =>
        {
            v.as_str().unwrap().to_owned()
        }
        _ => return Err(Error::bad("invalid host ID")),
    };
    let label = required(&host, "label")?;
    if label.trim() != label || label.chars().count() > 64 || label.contains(char::is_control) {
        return Err(Error::bad("invalid host label"));
    }
    for name in ["icon", "host_id", "added_from"] {
        if !host[name].is_null() && !host[name].is_string() {
            return Err(Error::bad(format!("expected a string for {name}")));
        }
    }
    let endpoints = host["endpoints"]
        .as_array()
        .filter(|a| !a.is_empty() && a.len() <= 32)
        .ok_or_else(|| Error::bad("expected host endpoints"))?;
    for endpoint in endpoints {
        let address = endpoint
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= 2048 && !s.contains(char::is_control))
            .ok_or_else(|| Error::bad("invalid endpoint"))?;
        if address.starts_with("ssh://") {
            super::remote::ssh_args(address, false)?;
        }
    }
    let folded = label.to_lowercase();
    if previous.iter().any(|h| {
        h["id"] != key
            && h["label"]
                .as_str()
                .is_some_and(|s| s.to_lowercase() == folded)
    }) {
        return Err(Error::conflict(format!("host {label:?} already exists")));
    }
    host["id"] = json!(key);
    let map = host.as_object_mut().unwrap();
    map.remove("source");
    map.remove("updated_at");
    if let Some(old) = previous.iter().find(|e| e["id"] == key) {
        host["updated_at"] = old["updated_at"].clone();
        if &host == old {
            return Ok(host);
        }
    }
    host["updated_at"] = json!(now());
    Ok(host)
}

#[derive(Serialize, Deserialize, Default)]
struct Stored {
    hosts: Vec<Value>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    removed: BTreeSet<String>,
}

impl Stored {
    fn read(path: &Path) -> Result<Self> {
        let Some(bytes) = super::persist::read(path)? else {
            return Ok(Self::default());
        };
        let value: Value = serde_json::from_slice(&bytes)?;
        Ok(match value {
            Value::Array(hosts) => Self {
                hosts,
                ..Self::default()
            },
            v => serde_json::from_value(v)?,
        })
    }

    fn merged(&self, layer: &Value) -> Result<Value> {
        let mut entries = self.hosts.clone();
        let mut ids = HashMap::new();
        let mut labels = HashMap::new();
        for saved in &self.hosts {
            ids.insert(required(saved, "id")?, saved);
            labels.insert(required(saved, "label")?.to_lowercase(), saved);
        }
        let mut diagnostics = layer["host_diagnostics"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        for entry in layer["hosts"].as_array().into_iter().flatten() {
            let key = required(entry, "id")?;
            if self.removed.contains(key) {
                continue;
            }
            let label = required(entry, "label")?.to_lowercase();
            if let Some(conflict) = ids.get(key).or_else(|| labels.get(&label)) {
                if let Some(at) = conflict["source"].as_str() {
                    diagnostics.push(json!({"severity":"warning","source":entry["source"],
                        "message":format!("host label or id already used by the entry at {at}")}));
                }
                continue;
            }
            ids.insert(key, entry);
            labels.insert(label, entry);
            entries.push(entry.clone());
        }
        entries.sort_by_cached_key(|e| e["label"].as_str().unwrap_or_default().to_lowercase());
        let bytes = serde_json::to_vec(&entries.iter().map(Wire).collect::<Vec<_>>())?;
        if bytes.len() + serde_json::to_vec(&diagnostics)?.len() > super::MAX_MESSAGE / 2 {
            return Err(Error::conflict("host directory too large"));
        }
        let mut view = json!({"hash":format!("{:x}",Sha256::digest(&bytes))});
        view["hosts"] = Value::Array(entries);
        if !diagnostics.is_empty() {
            view["diagnostics"] = Value::Array(diagnostics)
        }
        Ok(view)
    }

    fn edit(
        &mut self,
        method: &str,
        p: &Value,
        view: &Value,
        layer: &Value,
    ) -> Result<(Value, bool)> {
        let current = view["hosts"].as_array().unwrap();
        match method {
            "hosts.put" => {
                let item = normalize(p["host"].clone(), current)?;
                let key = required(&item, "id")?;
                let changed = if let Some(old) = self.hosts.iter_mut().find(|e| e["id"] == key) {
                    let changed = *old != item;
                    if changed {
                        *old = item.clone();
                    }
                    changed
                } else {
                    self.removed.remove(key);
                    self.hosts.push(item.clone());
                    true
                };
                Ok((json!({"host":item}), changed))
            }
            "hosts.remove" => {
                let key = required(p, "id")?;
                let removed = current.iter().any(|e| e["id"] == key);
                if removed {
                    self.hosts.retain(|e| e["id"] != key);
                    // Only hide declarations that actually exist at removal.
                    if layer["hosts"]
                        .as_array()
                        .is_some_and(|hosts| hosts.iter().any(|e| e["id"] == key))
                    {
                        self.removed.insert(key.to_owned());
                    }
                }
                Ok((json!({"removed":removed}), removed))
            }
            _ => Err(Error::method(method)),
        }
    }
}

// Hash the visible directory in the order of the fields on the Rex wire.
// Preserve unknown members when an older client edits a newer host record.
struct Wire<'a>(&'a Value);
impl Serialize for Wire<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        let fields = [
            "id",
            "label",
            "endpoints",
            "icon",
            "host_id",
            "added_from",
            "updated_at",
            "source",
        ];
        let mut map = s.serialize_map(None)?;
        for k in fields {
            if let Some(v) = self.0.get(k) {
                map.serialize_entry(k, v)?
            }
        }
        if let Some(others) = self.0.as_object() {
            for (k, v) in others {
                if !fields.contains(&k.as_str()) {
                    map.serialize_entry(k, v)?
                }
            }
        }
        map.end()
    }
}

impl Host {
    fn directory_file(&self) -> PathBuf {
        self.opts.state_dir.join("rex/hosts.json")
    }

    pub async fn reload_directory(&self, before: &Value, after: &Value) {
        if before["hosts"] == after["hosts"] {
            return;
        }
        let _guard = self.directory_lock.lock().await;
        if let Ok(saved) = Stored::read(&self.directory_file())
            && let (Ok(old), Ok(new)) = (saved.merged(before), saved.merged(after))
            && old["hash"] != new["hash"]
        {
            self.emit("", "hosts_changed", json!({"hash":new["hash"]}));
        }
    }
    pub async fn directory(&self, method: &str, p: &Value) -> Result<Value> {
        let scripts = self.scripts.read().await;
        let _guard = self.directory_lock.lock().await;
        let file = self.directory_file();
        let mut saved = Stored::read(&file)?;
        let view = saved.merged(&scripts.layer)?;
        if method == "hosts.list" {
            return Ok(view);
        }
        let (mut result, changed) = saved.edit(method, p, &view, &scripts.layer)?;
        let mut final_view = if changed {
            saved.merged(&scripts.layer)?
        } else {
            view
        };
        if changed {
            let bytes = serde_json::to_vec(&saved)?;
            if bytes.len() > super::MAX_MESSAGE {
                return Err(Error::conflict("host directory too large"));
            }
            crate::store::write_atomic(&file, &bytes)?;
            self.emit("", "hosts_changed", json!({"hash":final_view["hash"]}));
        }
        result["hash"] = final_view["hash"].take();
        Ok(result)
    }
}
