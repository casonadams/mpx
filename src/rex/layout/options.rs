//! Parse terminal launch options before the layout transaction can allocate a PTY.
use super::{Error, Result, string};
use crate::protocol::PaneStartup;
use serde_json::{Value, json};

/// Both the control API and terminal stream report the grid. Older hosts
/// can omit both pixel fields. In a stream that leaves the last value intact.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalSize {
    pub cols: u16,
    pub rows: u16,
    pub cell: Option<(u16, u16)>,
}

impl TerminalSize {
    pub fn parse(v: &Value, column_key: &str) -> Result<Self> {
        let n = |key: &str| {
            if v[key].is_null() {
                return Err(Error::bad(format!("missing {key}")));
            }
            v[key]
                .as_u64()
                .and_then(|v| u16::try_from(v).ok())
                .filter(|&x| x != 0)
                .ok_or_else(|| Error::bad(format!("invalid {key}")))
        };
        let (cols, rows) = (n(column_key)?, n("rows")?);
        if cols > 1000 || rows > 1000 {
            return Err(Error::bad("terminal dimensions must be between 1 and 1000"));
        }
        let cell = match (v["cell_width_px"].is_null(), v["cell_height_px"].is_null()) {
            (true, true) => None,
            (false, false) => Some((n("cell_width_px")?, n("cell_height_px")?)),
            _ => {
                return Err(Error::bad(
                    "cell_width_px and cell_height_px must be provided together",
                ));
            }
        };
        Ok(Self { cols, rows, cell })
    }
}

fn rgb(s: &str) -> Option<[u8; 3]> {
    let s = s.strip_prefix('#').unwrap_or(s);
    if s.len() != 6 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let [_, r, g, b] = u32::from_str_radix(s, 16).ok()?.to_be_bytes();
    Some([r, g, b])
}

/// Keep the original spelling on the wire, and give the terminal only
/// numeric colors. Input has already passed the public theme validator.
pub(crate) fn resolved_theme(input: &Value) -> std::sync::Arc<crate::vt::Theme> {
    let mut theme = crate::vt::Theme {
        colors: ["foreground", "background", "cursor"].map(|key| input[key].as_str().and_then(rgb)),
        ..Default::default()
    };
    if let Some(entries) = input["palette"].as_array() {
        for entry in entries {
            if let Some((index, color)) = entry.as_str().and_then(|s| s.split_once('='))
                && let (Ok(index), Some(color)) = (index.parse(), rgb(color))
            {
                theme.palette.insert(index, color);
            }
        }
    }
    theme.light = input["scheme"]
        .as_str()
        .map_or_else(|| theme.light_background(), |s| s == "light");
    theme.into()
}

/// Build only the named fields understood by terminal clients. Arbitrary
/// caller data must never become a terminal control message.
pub fn theme(input: &Value) -> Result<Value> {
    if !input.is_object() {
        return Err(Error::bad("expected theme object"));
    }
    let mut theme = json!({"type":"theme"});
    for key in ["foreground", "background", "cursor", "scheme"] {
        if let Some(value) = input.get(key) {
            let s = value
                .as_str()
                .ok_or_else(|| Error::bad("expected theme string"))?;
            if s.is_empty() {
                continue;
            }
            if (key == "scheme" && !matches!(s, "dark" | "light"))
                || (key != "scheme" && rgb(s).is_none())
            {
                return Err(Error::bad(format!("invalid {key}")));
            }
            theme[key] = value.clone();
        }
    }
    if !input["palette"].is_null() {
        let palette = input["palette"]
            .as_array()
            .filter(|a| a.len() <= 256)
            .ok_or_else(|| Error::bad("invalid palette"))?;
        for entry in palette {
            let (index, color) = entry
                .as_str()
                .and_then(|s| s.split_once('='))
                .ok_or_else(|| Error::bad("expected index=RRGGBB"))?;
            if index.parse::<u8>().is_err() || rgb(color).is_none() {
                return Err(Error::bad("invalid palette change"));
            }
        }
        theme["palette"] = input["palette"].clone();
    }
    Ok(theme)
}

pub(super) fn startup(opts: &Value) -> Result<PaneStartup> {
    let exit = &opts["exit"];
    if !exit.is_null() && !exit.is_object() {
        return Err(Error::bad("expected exit options"));
    }
    let threshold = match &exit["quick_exit_threshold_ms"] {
        Value::Null => 250,
        n => n
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(|| Error::bad("invalid quick_exit_threshold_ms"))?,
    };
    let mut start = PaneStartup {
        quick_exit_threshold_ms: threshold,
        ..Default::default()
    };
    if !opts["path_prepend"].is_null() {
        for dir in opts["path_prepend"]
            .as_array()
            .ok_or_else(|| Error::bad("path_prepend requires a list"))?
        {
            let dir = string(dir, "directory")?;
            if dir.is_empty() {
                return Err(Error::bad("empty path_prepend directory"));
            }
            start.path_prepend.push(dir);
        }
        crate::daemon::plan::prepend_path(&start.path_prepend, None).map_err(Error::bad)?;
    }
    Ok(start)
}

pub(super) fn environment(vars: &Value, start: &mut PaneStartup) -> Result<Vec<(String, String)>> {
    let mut env = Vec::new();
    if vars.is_null() {
        return Ok(env);
    }
    for (name, value) in vars
        .as_object()
        .ok_or_else(|| Error::bad("env must be an object"))?
    {
        if name.is_empty() || name.contains(['=', '\0']) {
            return Err(Error::bad("invalid environment name"));
        }
        let text = match value {
            Value::String(_) => Some(string(value, "environment value")?),
            Value::Number(n) => Some(n.to_string()),
            Value::Bool(false) | Value::Null => None,
            _ => {
                return Err(Error::bad(
                    "expected an environment string, number, false or null",
                ));
            }
        };
        if matches!(
            name.to_ascii_uppercase().as_str(),
            "REX_BLOCK"
                | "OSC7577_TOKEN"
                | "REX_SERVER"
                | "MPX_REX_SERVER"
                | "MPX_SESSION"
                | "MPX_PANE"
                | "MPX_PANE_ID"
                | "MPX_ENDPOINT"
                | "TERM"
                | "PWD"
                | "SHELL"
                | "TMUX"
                | "TMUX_PANE"
        ) {
            continue;
        }
        match text {
            Some(v) => env.push((name.clone(), v)),
            None => start.unset.push(name.clone()),
        }
    }
    Ok(env)
}
