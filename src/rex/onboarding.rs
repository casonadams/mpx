//! Walkthrough state belongs to a block. The Rex client owns the pages,
//! navigation and setup procedure. The server only remembers a step name.
use super::{Error, Result, host::Host, label, required, session::Session};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const CREATOR: &str = "com.superlogical.onboarding";
pub const FLAVOR: &str = "com.superlogical.onboarding.onboarding";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Walkthrough {
    pub generation: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub step: String,
}

impl Walkthrough {
    pub fn new(options: &Value) -> Result<Self> {
        if !options.is_null() && !options.is_object() {
            return Err(Error::bad("options must be an object"));
        }
        Ok(Self {
            step: label(options, "step", "")?,
            generation: 0,
        })
    }

    pub fn set(&mut self, args: &Value) -> Result<bool> {
        if args.get("step").is_none() {
            return Err(Error::bad("step is required"));
        }
        let step = label(args, "step", "")?;
        if step == self.step {
            return Ok(false);
        }
        self.generation = self
            .generation
            .checked_add(1)
            .ok_or_else(|| Error::conflict("step generation exhausted"))?;
        self.step = step;
        Ok(true)
    }
}

impl Host {
    pub async fn onboarding(&self, s: &mut Session, method: &str, p: &Value) -> Result<Value> {
        let id = required(p, "block_id")?;
        let state = s
            .block_mut(id)?
            .walkthrough
            .as_mut()
            .ok_or_else(|| Error::method(method))?;
        let method = if method == "block.method" {
            required(p, "method")?
        } else {
            method
                .strip_prefix("com.superlogical.onboarding.")
                .ok_or_else(|| Error::method(method))?
        };
        let previous = state.clone();
        let changed = match method {
            "state" => false,
            "set_step" => state.set(&p["args"])?,
            _ => return Err(Error::method(method)),
        };
        let reply = json!(state);
        if changed {
            if let Err(error) = self.save(s).await {
                s.block_mut(id)?.walkthrough = Some(previous);
                return Err(error);
            }
            self.event(
                &s.ids.id,
                "block_event",
                json!({"block_id":id,"creator_name":CREATOR,
                "name":"step_changed","payload":reply}),
            );
        }
        Ok(reply)
    }
}

fn output() -> Value {
    json!({"type":"object","properties":{"step":{"type":"string"},"generation":{"type":"integer","minimum":0}},"required":["generation"]})
}

pub(super) fn definitions() -> Vec<Value> {
    [
        ("set_step", "Change the current walkthrough step.", "step"),
        ("state", "Read the current walkthrough step.", ""),
    ]
    .into_iter()
    .map(|(name, text, keys)| {
        json!({"name":name,"description":text,"invoke":{"method":format!("{CREATOR}.{name}")},
            "args_schema":super::help::schema(name,keys),"output_schema":output()})
    })
    .collect()
}

pub(super) fn api() -> Value {
    let mut methods = json!({});
    for method in definitions() {
        methods[method["name"].as_str().unwrap()] = json!({"description":method["description"],
            "input_schema":method["args_schema"],"output_schema":method["output_schema"]});
    }
    json!({"methods":methods,"events":{"step_changed":output()}})
}

pub(super) fn creator(host: &str) -> Value {
    json!({"name":CREATOR,"title":"Onboarding","host_id":host,"description":"Walkthrough displayed by the client.",
        "flavors":[{"name":"onboarding","flavor":FLAVOR,"title":"Onboarding","description":"Follow the terminal setup guide.","options_schema":super::help::schema("onboarding","step?")}],
        "api":api()})
}
