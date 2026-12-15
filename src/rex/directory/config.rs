//! Hosts from init.lua are declarations. Stored edits and removals form
//! an overlay, so a reload never rewrites a user's configuration file.
use super::{Error, Result, normalize};
use serde_json::{Value, json};
use uuid::Uuid;

fn declaration(mut entry: Value) -> Result<Value> {
    let mut spec = entry["host"].take();
    let members = spec
        .as_object()
        .ok_or_else(|| Error::bad("expected a host table"))?;
    for key in members.keys() {
        if !matches!(
            key.as_str(),
            "id" | "label" | "endpoint" | "endpoints" | "icon"
        ) {
            return Err(Error::bad(format!("unknown member {key:?}")));
        }
    }
    if let Some(icon) = members.get("icon")
        && !icon
            .as_str()
            .is_some_and(|v| v.len() <= 256 && !v.contains(char::is_control))
    {
        return Err(Error::bad("invalid icon"));
    }
    if let Some(one) = spec.as_object_mut().unwrap().remove("endpoint") {
        if spec.get("endpoints").is_some() {
            return Err(Error::bad("expected one of endpoint or endpoints"));
        }
        spec["endpoints"] = json!([one]);
    }
    if spec.get("id").is_none() {
        let label = crate::rex::required(&spec, "label")?.to_lowercase();
        let id = Uuid::new_v5(&Uuid::NAMESPACE_URL, format!("rex:host:{label}").as_bytes());
        spec["id"] = json!(format!("host:{id}"));
    }
    let mut host = normalize(spec, &[])?;
    host.as_object_mut().unwrap().remove("updated_at");
    host["source"] = entry["source"].take();
    Ok(host)
}

pub(in crate::rex) fn configure(layer: &mut Value) {
    let mut hosts = vec![];
    let mut errors = Vec::new();
    if let Value::Array(entries) = layer["hosts"].take() {
        for entry in entries {
            let source = entry["source"].clone();
            match declaration(entry) {
                Ok(host)=>hosts.push(host),
                Err(e)=>errors.push(json!({"severity":"warning","source":source,"message":format!("rex.host: {}, so this host is ignored",e.message)}))
            }
        }
    }
    layer["hosts"] = Value::Array(hosts);
    if !errors.is_empty() {
        if let Some(issues) = layer["diagnostics"].as_array_mut() {
            issues.extend_from_slice(&errors)
        }
        layer["host_diagnostics"] = Value::Array(errors);
    }
}
