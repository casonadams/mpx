//! Resolve a connection's keymap before any terminal encoding. Neither
//! backend runs script text or an OS command received from a server.
use super::{Board, Command, Error, Item, Result};
use crate::keys::{KeyCode, KeyEvent, KeyModifiers};
use crate::rex::{bindings, input};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shortcuts {
    entries: Vec<Binding>,
    modes: BTreeMap<String, Mode>,
    pub actions: Vec<Item>,
}

#[derive(Clone, Debug, PartialEq)]
struct Binding {
    keys: Vec<String>,
    mode: String,
    action: String,
    args: Value,
    repeat: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Mode {
    exclusive: bool,
    timeout: Option<Duration>,
    blocked: Vec<Vec<String>>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct KeyState {
    prefix: Vec<String>,
    mode: String,
    expires: Option<Instant>,
}

#[derive(Debug)]
pub enum Stroke {
    Pass,
    Consumed,
    Send(Command),
}

fn valid(s: &str) -> bool {
    !s.is_empty() && s.len() <= 128 && !s.contains(char::is_control)
}

impl Shortcuts {
    pub fn read(reply: &Value) -> Self {
        let array = |name: &str| reply[name].as_array().into_iter().flatten().take(4096);
        let mut map = Self::default();
        for m in array("modes") {
            let Some(name) = m["name"].as_str().filter(|k| valid(k)) else {
                continue;
            };
            let timeout = m["timeout_ms"]
                .as_u64()
                .filter(|n| *n != 0)
                .map(|n| Duration::from_millis(n.min(3600000)));
            let blocked = m["blocked"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|seq| bindings::sequence(seq).ok())
                .collect();
            map.modes.insert(
                name.into(),
                Mode {
                    exclusive: m["exclusive"] == true,
                    timeout,
                    blocked,
                },
            );
        }
        for b in array("bindings") {
            // A condition unknown to the client must not trigger an edit.
            if !b["when"].is_null() && b["when"] != true {
                continue;
            }
            let Ok(keys) = bindings::sequence(&b["keys"]) else {
                continue;
            };
            let Some(action) = b["action"].as_str().filter(|v| valid(v)) else {
                continue;
            };
            if keys
                .iter()
                .any(|key| input::key_event(key, "press").is_err())
            {
                continue;
            }
            let mode = b["mode"].as_str().unwrap_or_default().into();
            map.entries.push(Binding {
                keys,
                mode,
                action: action.into(),
                args: b["args"].clone(),
                repeat: b["repeat"] == true,
            });
        }
        for a in array("actions") {
            let Some(name) = a["name"].as_str().filter(|v| valid(v)) else {
                continue;
            };
            let label = a["title"].as_str().filter(|v| valid(v)).unwrap_or(name);
            map.actions.push(Item {
                id: name.into(),
                label: label.into(),
            })
        }
        map
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Bind only the possible continuations of the current chord in NSH.
    pub fn keys(&self, state: &KeyState) -> BTreeSet<String> {
        let mut keys = BTreeSet::new();
        for entry in &self.entries {
            if state.permits(self, &entry.mode)
                && entry.keys.starts_with(&state.prefix)
                && let Some(key) = entry.keys.get(state.prefix.len())
            {
                keys.insert(key.clone());
            }
        }
        if let Some(mode) = self.modes.get(&state.mode) {
            for blocked in &mode.blocked {
                if blocked.starts_with(&state.prefix)
                    && let Some(key) = blocked.get(state.prefix.len())
                {
                    keys.insert(key.clone());
                }
            }
        }
        if state.active() {
            keys.insert("escape".into());
        }
        keys
    }
}

impl KeyState {
    pub fn active(&self) -> bool {
        !self.mode.is_empty() || !self.prefix.is_empty()
    }
    pub fn deadline(&self) -> Option<Instant> {
        self.expires
    }
    pub fn label(&self) -> String {
        std::iter::once(self.mode.as_str())
            .filter(|m| !m.is_empty())
            .chain(self.prefix.iter().map(String::as_str))
            .collect::<Vec<_>>()
            .join(" ")
    }
    fn permits(&self, map: &Shortcuts, mode: &str) -> bool {
        mode == self.mode
            || (mode.is_empty() && !map.modes.get(&self.mode).is_some_and(|m| m.exclusive))
    }
    fn reset_prefix(&mut self, map: &Shortcuts, now: Instant) {
        self.prefix.clear();
        self.expires = map
            .modes
            .get(&self.mode)
            .and_then(|m| m.timeout)
            .map(|t| now + t)
    }

    /// A mode has priority over root bindings. A shorter key can shadow a
    /// longer sequence in a lower layer, as reported by client.keymap.
    fn lookup<'a>(&self, map: &'a Shortcuts) -> Option<&'a Binding> {
        let matching = |mode: &str| {
            map.entries
                .iter()
                .find(|b| b.mode == mode && b.keys.starts_with(&self.prefix))
        };
        if let Some(binding) = matching(&self.mode) {
            return Some(binding);
        }
        if self.mode.is_empty()
            || !self.permits(map, "")
            || map
                .modes
                .get(&self.mode)
                .is_some_and(|m| m.blocked.contains(&self.prefix))
        {
            return None;
        }
        matching("")
    }

    pub fn press(
        &mut self,
        board: &Board,
        key: &str,
        repeat: bool,
        now: Instant,
    ) -> Result<Stroke> {
        let map = &board.shortcuts;
        if map.is_empty() || board.identity.session.is_empty() {
            return Ok(Stroke::Pass);
        }
        if self.expires.is_some_and(|at| now >= at) {
            *self = Self::default()
        }
        let key = bindings::canonical(key);
        let escape = key == "escape" && self.active();
        self.prefix.push(key);
        let Some(binding) = self.lookup(map) else {
            self.reset_prefix(map, now);
            if escape {
                *self = Self::default();
                return Ok(Stroke::Consumed);
            }
            return Ok(Stroke::Pass);
        };
        if binding.keys.len() > self.prefix.len() {
            self.expires = Some(now + Duration::from_secs(2));
            return Ok(Stroke::Consumed);
        }
        self.reset_prefix(map, now);
        if repeat && !binding.repeat {
            return Ok(Stroke::Consumed);
        }
        match binding.action.as_str() {
            "client.mode.enter" => {
                let name = binding.args["name"].as_str().unwrap_or_default();
                if !map.modes.contains_key(name) {
                    return Err(Error::bad("unknown key mode"));
                }
                self.mode = name.into();
                self.reset_prefix(map, now);
            }
            "client.mode.exit" | "client.mode.leave" => *self = Self::default(),
            _ => return Ok(Stroke::Send(board.shortcut(binding, repeat)?)),
        }
        Ok(Stroke::Consumed)
    }
}

impl Board {
    pub fn same_key_target(&self, other: &Self) -> bool {
        self.identity == other.identity
            && self.client == other.client
            && self.focused().map(|p| &p.item.id) == other.focused().map(|p| &p.item.id)
            && std::sync::Arc::ptr_eq(&self.shortcuts, &other.shortcuts)
    }

    fn shortcut(&self, b: &Binding, repeat: bool) -> Result<Command> {
        let mut payload = json!({"action":b.action,"origin":"key"});
        if !b.args.is_null() {
            payload["args"] = b.args.clone()
        }
        if b.action == "client.key.forward" {
            let (key, prefix) = b.keys.split_last().expect("validated sequence");
            let event = input::key_event(key, if repeat { "repeat" } else { "press" })?;
            return Ok(self.target("client.key", json!({"key":event,"prefix":prefix})));
        }
        match self.perform(&payload) {
            Ok(command) => Ok(command),
            Err(e) if e.code == "not_found" => Ok(self.target("client.action", payload)),
            Err(e) => Err(e),
        }
    }

    fn target(&self, method: &'static str, mut payload: Value) -> Command {
        if let Some(pane) = self.focused() {
            payload["block_id"] = json!(pane.item.id)
        }
        Command::Request {
            session: self.identity.session.clone(),
            method,
            payload,
        }
    }

    pub fn configured_action(&self, name: &str) -> Result<Command> {
        if !self.shortcuts.actions.iter().any(|v| v.id == name) {
            return Err(Error::missing("configured action unavailable"));
        }
        Ok(self.target("client.action", json!({"action":name,"origin":"palette"})))
    }
}

/// Names used by client.keymap. A key already translated to uppercase
/// by the host still names the unshifted physical key.
pub fn stroke_name(key: KeyEvent) -> String {
    use KeyCode::*;
    let mut mods = key.modifiers;
    let name = match key.code {
        Char(' ') => "space",
        Char(c) => {
            if c.is_ascii_uppercase() {
                mods |= KeyModifiers::SHIFT
            }
            return modified(mods, &c.to_ascii_lowercase().to_string());
        }
        Enter => "enter",
        Esc => "escape",
        Tab => "tab",
        BackTab => {
            mods |= KeyModifiers::SHIFT;
            "tab"
        }
        Backspace => "backspace",
        Left => "left",
        Right => "right",
        Up => "up",
        Down => "down",
        Home => "home",
        End => "end",
        PageUp => "pageup",
        PageDown => "pagedown",
        Insert => "insert",
        Delete => "delete",
        F(n) => return modified(mods, &format!("f{n}")),
    };
    modified(mods, name)
}

fn modified(mods: KeyModifiers, name: &str) -> String {
    let mut s = String::new();
    for (flag, prefix) in [
        (KeyModifiers::CONTROL, "ctrl+"),
        (KeyModifiers::ALT, "alt+"),
        (KeyModifiers::SHIFT, "shift+"),
        (KeyModifiers::SUPER | KeyModifiers::META, "cmd+"),
    ] {
        if mods.intersects(flag) {
            s += prefix
        }
    }
    s + name
}
