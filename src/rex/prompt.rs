//! Shared validation for Lua questions, protocol messages and answers.
//! Only an offered item ID may be returned, never a row index or title.
mod router;

use super::{Error, MAX_MESSAGE, Result, required};
pub(super) use router::Router;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::time::Duration;

#[derive(Clone, Debug, Default, Serialize, PartialEq, Eq)]
pub struct Item {
    pub id: String,
    pub title: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub subtitle: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub detail: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub icon: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub selected: bool,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Input,
    Pick,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Prompt {
    pub kind: Kind,
    pub title: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub placeholder: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub value: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub confirm: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub multiple: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub allow_other: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<Item>,
}

fn text(s: &str) -> Result<String> {
    if s.len() > 16_384 || s.contains(char::is_control) {
        return Err(Error::bad("expected a single line of text up to 16 KiB"));
    }
    Ok(s.into())
}

fn field(p: &Value, key: &str) -> Result<String> {
    match &p[key] {
        Value::Null => Ok(String::new()),
        Value::String(s) => text(s),
        _ => Err(Error::bad(format!("expected text for {key}"))),
    }
}

impl Prompt {
    pub fn read(kind: &str, p: &Value) -> Result<Self> {
        let kind = match kind {
            "input" => Kind::Input,
            "pick" => Kind::Pick,
            _ => return Err(Error::bad("unsupported prompt kind")),
        };
        let mut out = Self {
            kind,
            title: text(required(p, "title")?)?,
            placeholder: field(p, "placeholder")?,
            value: field(p, "value")?,
            confirm: field(p, "confirm")?,
            multiple: super::flag(p, "multiple", false)?,
            allow_other: super::flag(p, "allow_other", false)?,
            items: Vec::new(),
        };
        if kind == Kind::Input {
            if out.multiple || out.allow_other || !p["items"].is_null() {
                return Err(Error::bad("input prompts cannot have choices"));
            }
        } else {
            if out.multiple && out.allow_other {
                return Err(Error::bad("cannot combine multiple and allow_other"));
            }
            out.items = choices(&p["items"], out.multiple)?;
        }
        if serde_json::to_vec(&out)?.len() > MAX_MESSAGE - 1024 {
            return Err(Error::bad("prompt too large"));
        }
        Ok(out)
    }

    /// Normalize one of the three client result shapes for Lua. Returning
    /// an error leaves the call outstanding so the app can correct a reply.
    pub fn answer(&self, v: &Value) -> Result<Value> {
        if v.as_object().is_none_or(|o| o.len() != 1) {
            return Err(Error::bad("expected text, ids or cancellation"));
        }
        if v["cancelled"] == true {
            return Ok(json!({"why":"cancelled"}));
        }
        if let Some(s) = v["text"].as_str() {
            let s = text(s)?;
            return match self.kind {
                Kind::Input => Ok(json!({"value":s})),
                Kind::Pick if self.allow_other => Ok(json!({"value":{"text":s}})),
                _ => Err(Error::bad("expected an item selection")),
            };
        }
        let ids = v["ids"]
            .as_array()
            .filter(|a| {
                self.kind == Kind::Pick
                    && (self.multiple || a.len() == 1)
                    && a.len() <= self.items.len()
            })
            .ok_or_else(|| Error::bad("invalid selection"))?;
        let selected = ids.iter().filter_map(Value::as_str).collect::<HashSet<_>>();
        let values = self
            .items
            .iter()
            .filter(|i| selected.contains(i.id.as_str()))
            .map(|i| &i.id)
            .collect::<Vec<_>>();
        if values.len() != ids.len() {
            return Err(Error::bad("expected unique offered item IDs"));
        }
        if self.multiple {
            Ok(json!({"value":values}))
        } else {
            Ok(json!({"value":values[0]}))
        }
    }
}

fn choices(items: &Value, multiple: bool) -> Result<Vec<Item>> {
    let list = items
        .as_array()
        .filter(|a| a.len() <= 2000)
        .ok_or_else(|| Error::bad("expected up to 2000 items"))?;
    let mut seen = HashSet::new();
    let mut result = Vec::with_capacity(list.len());
    for entry in list {
        let id = if let Some(s) = entry.as_str() {
            s
        } else {
            required(entry, "id")?
        };
        if id.is_empty() || !seen.insert(id) {
            return Err(Error::bad("each item needs a unique ID"));
        }
        let selected = super::flag(entry, "selected", false)?;
        if selected && !multiple {
            return Err(Error::bad("selected requires multiple choices"));
        }
        let title = field(entry, "title")?;
        result.push(Item {
            id: text(id)?,
            title: if title.is_empty() { id.into() } else { title },
            subtitle: field(entry, "subtitle")?,
            detail: field(entry, "detail")?,
            icon: field(entry, "icon")?,
            selected,
        });
    }
    Ok(result)
}

pub fn timeout(value: &Value) -> Result<Duration> {
    let seconds = if value.is_null() {
        300.0
    } else {
        value
            .as_f64()
            .filter(|s| *s > 0. && *s <= 3600.)
            .ok_or_else(|| Error::bad("expected a timeout from 0 to 3600 seconds"))?
    };
    Ok(Duration::from_millis((seconds * 1000.).ceil() as u64))
}
