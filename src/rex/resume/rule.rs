//! Compile settings once at configuration load. An unrecognized option
//! invalidates its whole rule so a typo cannot relax a restriction.
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::Path;

type Check<T> = Result<T, &'static str>;

#[derive(Debug)]
pub(super) enum Word {
    Literal(Vec<String>),
    Uuid(String),
    Id(String),
    Name(String),
    Under(String),
    Any,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Arity {
    Count(usize),
    Optional,
    Many,
}

#[derive(Debug)]
pub(super) struct Flag {
    pub keep: bool,
    pub arity: Arity,
}

#[derive(Debug)]
pub struct Rule {
    pub name: String,
    pub detect: bool,
    pub(super) digest: String,
    pub(super) programs: Vec<String>,
    pub(super) words: Vec<Word>,
    pub(super) flags: Option<BTreeMap<String, Flag>>,
    pub(super) except: Vec<String>,
    pub(super) dirs: Vec<String>,
    pub(super) env: Vec<String>,
    pub(super) run: Option<Vec<String>>,
}

fn strings(v: &Value) -> Check<Vec<String>> {
    let word = |v: &Value| {
        v.as_str()
            .filter(|s| !s.is_empty() && !s.contains(char::is_control))
            .map(str::to_owned)
            .ok_or("expected a nonempty string")
    };
    if let Some(list) = v.as_array().filter(|a| !a.is_empty() && a.len() <= 256) {
        list.iter().map(word).collect()
    } else {
        Ok(vec![word(v)?])
    }
}

fn directory(s: &str) -> bool {
    (Path::new(s).is_absolute()
        || s == "~"
        || s.starts_with("~/")
        || cfg!(windows) && s.starts_with("~\\"))
        && !Path::new(s)
            .components()
            .any(|c| c == std::path::Component::ParentDir)
}

fn program(s: &str) -> bool {
    !s.starts_with('-') && (Path::new(s).is_absolute() || !s.contains(['/', '\\']))
}

fn word(v: &Value, detect: bool) -> Check<Word> {
    let Some(o) = v.as_object() else {
        return strings(v).map(Word::Literal);
    };
    let prefix = v["prefix"].as_str().unwrap_or_default().to_string();
    if o.keys()
        .any(|k| !matches!(k.as_str(), "match" | "prefix" | "dir"))
        || (o.contains_key("prefix") && !v["prefix"].is_string())
        || prefix.contains(char::is_control)
    {
        return Err("invalid command matcher");
    }
    match v["match"].as_str() {
        Some("any") if detect && o.len() == 1 => Ok(Word::Any),
        Some("under") if !o.contains_key("prefix") => v["dir"]
            .as_str()
            .filter(|d| directory(d))
            .map(|s| Word::Under(s.into()))
            .ok_or("match.under needs an absolute directory"),
        Some("uuid") if !o.contains_key("dir") => Ok(Word::Uuid(prefix)),
        Some("name") if !o.contains_key("dir") => Ok(Word::Name(prefix)),
        Some("id") if !o.contains_key("dir") => Ok(Word::Id(prefix)),
        _ => Err("unknown or inapplicable command matcher"),
    }
}

fn flag(v: &Value) -> Check<Option<Flag>> {
    let action = if let Some(o) = v.as_object() {
        if o.keys()
            .any(|s| !matches!(s.as_str(), "1" | "action" | "values"))
            || o.contains_key("1") && o.contains_key("action")
        {
            return Err("invalid flag definition");
        }
        o.get("1").unwrap_or(&v["action"])
    } else {
        v
    };
    if action == "refuse" || action == false {
        return Ok(None);
    }
    if action != "keep" && action != "drop" {
        return Err("expected keep, drop or refuse");
    }
    let arity = match &v["values"] {
        Value::Null => Arity::Count(0),
        n if n == "optional" => Arity::Optional,
        n if n == "many" => Arity::Many,
        n => Arity::Count(
            n.as_u64()
                .filter(|n| *n <= 256)
                .ok_or("invalid flag value count")? as usize,
        ),
    };
    Ok(Some(Flag {
        keep: action == "keep",
        arity,
    }))
}

fn flags(v: &Value) -> Check<Option<BTreeMap<String, Flag>>> {
    if v.is_null() || v == false {
        return Ok(None);
    }
    let mut flags = BTreeMap::new();
    for (k, value) in v.as_object().ok_or("flags must be a table")? {
        if !k.starts_with('-')
            || matches!(k.as_str(), "-" | "--")
            || k.contains(char::is_whitespace)
            || k.contains('=')
        {
            return Err("invalid flag name");
        }
        if let Some(f) = flag(value)? {
            flags.insert(k.clone(), f);
        }
    }
    Ok(Some(flags))
}

impl Rule {
    pub(super) fn compile(name: &str, v: &Value) -> Check<Self> {
        let members = v.as_object().ok_or("expected a rule")?;
        if members.keys().any(|k| {
            !matches!(
                k.as_str(),
                "command" | "run" | "flags" | "detect" | "except" | "env" | "dir"
            )
        }) {
            return Err("unknown rule member");
        }
        let detect = match v.get("detect") {
            None => false,
            Some(v) => v.as_bool().ok_or("detect must be a boolean")?,
        };
        let command = v["command"]
            .as_array()
            .filter(|a| !a.is_empty() && a.len() <= 256)
            .ok_or("expected a command array")?;
        let programs = strings(&command[0])?;
        if !programs.iter().all(|p| program(p)) {
            return Err("expected a program name or absolute path");
        }
        let words = command[1..]
            .iter()
            .map(|w| word(w, detect))
            .collect::<Check<_>>()?;
        let dirs = if v["dir"].is_null() || v["dir"] == false {
            vec![]
        } else {
            strings(&v["dir"])?
        };
        if !dirs.iter().all(|d| directory(d)) {
            return Err("dir must be absolute or start with ~/");
        }
        let except = if v["except"].is_null() || v["except"] == false {
            vec![]
        } else {
            strings(&v["except"])?
        };
        let flags = flags(&v["flags"])?;
        if !except.is_empty()
            && (flags.is_none()
                || except
                    .iter()
                    .any(|s| s.starts_with('-') || s.contains(char::is_whitespace)))
        {
            return Err("except requires flags and plain subcommand names");
        }
        let mut env = Vec::new();
        if !v["env"].is_null() && v["env"] != false {
            for (k, value) in v["env"]
                .as_object()
                .ok_or("expected an environment table")?
            {
                if k.is_empty()
                    || !k.bytes().all(|b| b == b'_' || b.is_ascii_alphanumeric())
                    || !matches!(value.as_str(), Some("keep" | "drop"))
                {
                    return Err("invalid environment rule");
                }
                if value == "keep" {
                    env.push(k.clone())
                }
            }
        }
        let run = if v["run"].is_null() {
            None
        } else {
            let run = strings(&v["run"])?;
            if !detect || !v["run"].is_array() || !program(&run[0]) {
                return Err("run requires detect and a fixed command array");
            }
            Some(run)
        };
        Ok(Self {
            name: name.into(),
            digest: format!("{:x}", Sha256::digest(v.to_string().as_bytes())),
            detect,
            programs,
            words,
            flags,
            except,
            dirs,
            env,
            run,
        })
    }
}
