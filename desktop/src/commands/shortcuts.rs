//! Device-local overrides never change a server's bindings. Validate
//! incoming JSON and edits with the same parser used to register them.
use super::*;
use crate::preferences;
use std::{collections::BTreeMap, path::Path};

#[derive(Default, Clone, PartialEq, serde::Deserialize, serde::Serialize)]
pub(crate) struct Overrides(BTreeMap<String, String>);

pub(super) fn chord(key: &str) -> Option<Keystroke> {
    Keystroke::parse_with(key, apple_keys()).ok()
}

fn protected(key: Keystroke) -> bool {
    let native = if apple_keys() {
        "cmd+shift+w cmd+c cmd+v cmd+x cmd+a cmd+z cmd+shift+z ctrl+cmd+m"
    } else {
        "ctrl+alt+m"
    };
    native.split_whitespace().any(|k| chord(k) == Some(key))
        || (1..=9).any(|n| chord(&number_key(n)) == Some(key))
}

fn validate(key: &str) -> Result<Keystroke, String> {
    let key = chord(key).ok_or("Use a single key combination, such as Ctrl+Shift+L.")?;
    let modifiers = key.modifiers;
    if !(modifiers.cmd
        || modifiers.ctrl
        || modifiers.alt
        || matches!(key.key, nsh_core::keymap::Key::F(_)))
    {
        return Err("Include a modifier or use a function key.".into());
    }
    if key.reserved(os()).is_some() || protected(key) {
        return Err("Reserved for a system or application command.".into());
    }
    Ok(key)
}

impl Overrides {
    pub fn load(path: &Path) -> Self {
        let mut saved = preferences::read_limit::<Self>(path, 16384).unwrap_or_default();
        saved.0.retain(|name, key| {
            key.len() <= 64
                && bindings().iter().any(|b| b.name == name)
                && (key.is_empty() || validate(key).is_ok())
        });
        // A newly introduced default must not take a key the user already
        // assigned before that default existed.
        if !apple_keys() {
            saved.preserve_paste_assignment();
        }
        // A malformed file must never register the same shortcut twice.
        if saved
            .0
            .iter()
            .any(|(name, key)| chord(key).is_some_and(|k| saved.conflict(name, k).is_some()))
        {
            return Self::default();
        }
        saved
    }

    fn preserve_paste_assignment(&mut self) {
        const PASTE: &str = "Paste into terminal";
        let default = chord("ctrl+shift+v").expect("valid paste shortcut");
        if !self.0.contains_key(PASTE) && self.0.values().any(|key| chord(key) == Some(default)) {
            self.0.insert(PASTE.into(), String::new());
        }
    }

    fn conflict(&self, name: &str, key: Keystroke) -> Option<&'static str> {
        bindings()
            .iter()
            .find(|b| b.name != name && b.keys(self).any(|k| chord(k) == Some(key)))
            .map(|b| b.name)
    }

    pub fn global_key(&self, input: &str) -> Result<String, String> {
        let key = validate(input.trim())?;
        if let Some(other) = self.conflict("", key) {
            return Err(format!("Already assigned to {other}."));
        }
        Ok(key.to_string())
    }

    pub fn custom(&self, name: &str) -> bool {
        self.0.contains_key(name)
    }

    pub fn update(ui: Ui, name: &'static str, input: Option<&str>) -> Result<(), String> {
        let mut changed = ui.overrides.get_untracked();
        if name == crate::tray::QUICK {
            let app = ui
                .app
                .ok_or("Use the menu bar app for a global shortcut.")?;
            let raw = input.unwrap_or("");
            if raw.is_empty() {
                return app.clear_quick_key();
            }
            let key = changed.global_key(raw)?;
            if chord(&key).is_some_and(|k| Self::claimed(ui).contains(&k)) {
                return Err("Used by the connected host.".into());
            }
            app.register_quick(key);
            return Ok(());
        }
        if let Some(raw) = input {
            let value = if raw.is_empty() {
                String::new()
            } else {
                let key = validate(raw.trim())?;
                if Self::claimed(ui).contains(&key) {
                    return Err("Used by the connected host.".into());
                }
                key.to_string()
            };
            changed.0.insert(name.into(), value);
        } else {
            changed.0.remove(name);
        }
        let binding = bindings()
            .iter()
            .find(|b| b.name == name)
            .ok_or("Unknown command.")?;
        for k in binding.keys(&changed).filter_map(chord) {
            if ui
                .app
                .is_some_and(|app| chord(&app.saved_quick_key()) == Some(k))
            {
                return Err("Already assigned to Quick Terminal.".into());
            }
            if let Some(other) = changed.conflict(name, k) {
                return Err(format!("Already assigned to {other}."));
            }
        }
        ui.options
            .with(|o| preferences::save(&o.font_path.with_file_name("shortcuts.json"), &changed))
            .map_err(|e| format!("Could not save shortcuts ({e})."))?;
        ui.overrides.set(changed);
        Ok(())
    }

    pub fn claimed(ui: Ui) -> Vec<Keystroke> {
        if !ui.connected() {
            return Vec::new();
        }
        ui.board.with(|b| {
            b.shortcuts
                .keys(&Default::default())
                .iter()
                .filter_map(|s| chord(s))
                .collect()
        })
    }
}

impl Binding {
    pub fn keys<'a>(&self, overrides: &'a Overrides) -> impl Iterator<Item = &'a str> {
        let default = if apple_keys() { self.mac } else { self.other };
        overrides
            .0
            .get(self.name)
            .map_or(default, String::as_str)
            .split_whitespace()
    }

    pub fn label(&self, ui: Ui, claimed: &[Keystroke]) -> String {
        ui.overrides.with(|s| {
            self.keys(s)
                .filter_map(chord)
                .filter(|k| !claimed.contains(k))
                .map(|k| k.label(os(), apple_keys()))
                .collect::<Vec<_>>()
                .join("   ")
        })
    }

    pub fn claimed(&self, ui: Ui, claimed: &[Keystroke]) -> bool {
        ui.overrides
            .with(|s| self.keys(s).filter_map(chord).any(|k| claimed.contains(&k)))
    }
}
