//! Convert nested control events to the same Lua event table for rex.on
//! and rex.wait. Keep payload fields available directly and under payload.
use serde_json::{Value, json};

pub fn message(context: &Value, frame: &Value) -> Value {
    let mut context = context.clone();
    if !context.is_object() {
        context = json!({})
    }
    context["origin"] = json!("event");
    let mut ev = &frame["payload"];
    let mut sid = None;
    if ev["type"] == "session_event" {
        sid = ev["payload"]["session_id"].as_str();
        ev = &ev["payload"]["event"];
    }
    let kind = ev["type"].as_str().unwrap_or_default();
    let mut name = kind.to_string();
    let outer = &ev["payload"];
    let block = kind == "block_event";
    let payload = if block { &outer["payload"] } else { outer };
    let mut fields = payload.as_object().cloned().unwrap_or_default();
    fields.insert("type".into(), json!(kind));
    fields.insert("payload".into(), payload.clone());
    if block {
        if let (Some(creator), Some(event)) =
            (outer["creator_name"].as_str(), outer["name"].as_str())
        {
            let short = creator.strip_prefix("com.superlogical.").unwrap_or(creator);
            name = format!("{short}.{event}");
        }
        for key in ["creator_name", "name"] {
            fields.insert(key.into(), outer[key].clone());
        }
    }
    // Never inherit the initiating pane when a script is observing a different one.
    for key in ["session_id", "window_id", "block_id"] {
        let value = if key == "session_id" {
            sid.or_else(|| outer[key].as_str())
        } else {
            outer[key].as_str()
        };
        if let Some(value) = value {
            context[key] = json!(value);
            fields.insert(key.into(), json!(value));
        } else {
            context.as_object_mut().unwrap().remove(key);
        }
    }
    json!({"context":context,"name":name,"event":fields})
}
