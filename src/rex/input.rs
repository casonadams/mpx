//! Rex uses physical key names plus optional composed text. Translate the
//! physical input using mpx's terminal-mode-aware key encoder.
use super::{Error, Result};
use crate::keys::PhysicalKey;
use serde_json::{Value, json};
mod pointer;
mod selection;
pub use pointer::{PointerRoute, mouse, mouse_in};
pub use selection::{Gesture, Selection};

const SPECIAL: &[(&str, &str)] = &[
    ("enter", "Enter"),
    ("escape", "Escape"),
    ("tab", "Tab"),
    ("backspace", "Backspace"),
    ("space", "Space"),
    ("arrow_up", "Up"),
    ("arrow_down", "Down"),
    ("arrow_left", "Left"),
    ("arrow_right", "Right"),
    ("home", "Home"),
    ("end", "End"),
    ("page_up", "PageUp"),
    ("page_down", "PageDown"),
    ("insert", "Insert"),
    ("delete", "Delete"),
    ("minus", "-"),
    ("equal", "="),
    ("slash", "/"),
    ("backslash", "\\"),
    ("bracket_left", "["),
    ("bracket_right", "]"),
    ("semicolon", ";"),
    ("quote", "'"),
    ("backquote", "\x60"),
    ("comma", ","),
    ("period", "."),
];

pub fn key(p: &Value) -> Result<PhysicalKey> {
    use serde::Deserialize;
    let report = PhysicalKey::deserialize(p).map_err(|_| Error::bad("invalid physical key"))?;
    if !report.valid() {
        return Err(Error::bad("invalid key name"));
    }
    Ok(report)
}

// CLI spellings describe US key positions. A native client supplies the
// actual keyboard layout, committed text and consumed modifiers instead.
fn shifted(c: char) -> char {
    const PLAIN: &str = "\x601234567890-=[]\\;',./";
    const SHIFTED: &[u8] = b"~!@#$%^&*()_+{}|:\"<>?";
    PLAIN
        .find(c)
        .map_or_else(|| c.to_ascii_uppercase(), |i| SHIFTED[i].into())
}

/// A command-line key binding. Parse the complete sequence before opening a
/// connection so a bad final chord can never send an earlier prefix.
#[derive(Debug)]
pub struct Chord {
    key: String,
    mods: String,
    printable: Option<char>,
}

impl Chord {
    pub fn parse(name: &str) -> Result<Self> {
        Self::parse_with(name, false)
    }

    fn parse_with(name: &str, physical: bool) -> Result<Self> {
        let error = |reason: String| Error::bad(format!("invalid key {name:?}: {reason}"));
        let mut rest = name.trim();
        if rest.is_empty() {
            return Err(error("key binding is empty".into()));
        }
        let mut flags = [false; 4];
        let mut base = None;
        loop {
            // A plus in key position is literal. It still requires a
            // separator on either side, e.g. "ctrl++" or "++ctrl".
            let (token, suffix) = if let Some(tail) = rest.strip_prefix('+') {
                ("+", tail)
            } else {
                rest.split_at(rest.find('+').unwrap_or(rest.len()))
            };
            let token = token.trim();
            let lower = token.to_ascii_lowercase();
            match lower.as_str() {
                "shift" => flags[0] = true,
                "control" | "ctrl" => flags[1] = true,
                "alt" | "opt" | "option" => flags[2] = true,
                "cmd" | "command" | "super" | "meta" | "win" | "windows" => flags[3] = true,
                _ if base.is_some() => {
                    return Err(error(format!("key binding {name:?} has multiple keys")));
                }
                s => {
                    base = Some(
                        position(s, physical)
                            .ok_or_else(|| error(format!("unknown key {token:?}")))?,
                    );
                }
            }
            if suffix.is_empty() {
                break;
            }
            rest = suffix
                .trim()
                .strip_prefix('+')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| error(format!("invalid key binding {name:?}")))?;
        }
        let (key, printable) =
            base.ok_or_else(|| error(format!("key binding {name:?} is missing a key")))?;
        let mods = ["shift", "ctrl", "alt", "super"]
            .into_iter()
            .zip(flags)
            .filter_map(|(m, on)| on.then_some(m))
            .collect::<Vec<_>>()
            .join("+");
        Ok(Self {
            key,
            mods,
            printable,
        })
    }

    pub fn report(&self, action: &str) -> Result<Value> {
        if !matches!(action, "press" | "repeat" | "release") {
            return Err(Error::bad(format!("unknown key action {action:?}")));
        }
        let (text, consumed) = match (self.printable, self.mods.as_str(), action) {
            (_, _, "release") => (String::new(), ""),
            (Some(c), "shift", _) => (shifted(c).to_string(), "shift"),
            (Some(c), "", _) => (c.to_string(), ""),
            _ => (String::new(), ""),
        };
        Ok(
            json!({"key":self.key,"action":action,"mods":self.mods,"consumed_mods":consumed,
            "text":text,"unshifted_codepoint":self.printable.map_or(0, u32::from),"composing":false}),
        )
    }
}

fn position(base: &str, physical: bool) -> Option<(String, Option<char>)> {
    let printable = match base {
        "space" => Some(' '),
        "plus" => Some('+'),
        s if s.len() == 1 => s.chars().next(),
        _ => None,
    };
    let key = match base {
        "+" | "plus" => "unidentified".into(),
        "esc" => "escape".into(),
        "page_up" | "page_down" => base.into(),
        "return" if physical => "enter".into(),
        "bspace" if physical => "backspace".into(),
        s if printable.is_some_and(|c| c.is_ascii_alphabetic()) => format!("key_{s}"),
        s if printable.is_some_and(|c| c.is_ascii_digit()) => format!("digit_{s}"),
        s => {
            if let Some((k, _)) = SPECIAL.iter().find(|(_, n)| n.eq_ignore_ascii_case(s)) {
                (*k).into()
            } else if let Some(n) = s
                .strip_prefix('f')
                .and_then(|v| v.parse::<u8>().ok())
                .filter(|v| (1..=25).contains(v))
            {
                format!("f{n}")
            } else if physical
                && crate::keys::physical_names()
                    .binary_search_by(|k| k.as_str().cmp(s))
                    .is_ok()
            {
                s.into()
            } else {
                return None;
            }
        }
    };
    Some((key, printable))
}

/// Keymaps can also use physical names from client.key.
pub fn key_event(name: &str, action: &str) -> Result<Value> {
    Chord::parse_with(name, true)?.report(action)
}
