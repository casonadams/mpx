//! Edits are planned before any file is written. Each write replaces a
//! regular file atomically and refuses simultaneous or symlink changes.
use super::{Error, Result};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

const MARK: &str = "<!-- mpx rex agent guide -->";
const LIMIT: u64 = 4 * 1024 * 1024;

#[derive(Clone, Copy)]
pub(super) enum Kind {
    Skill,
    Hook,
}
impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Skill => "skill",
            Self::Hook => "hook",
        }
    }
}
pub(super) struct File {
    kind: Kind,
    path: PathBuf,
    previous: Option<String>,
    next: Option<String>,
}

fn read(path: &Path, kind: Kind) -> Result<Option<String>> {
    // Do not follow a repository's .agents, .claude or skills symlinks
    // outside the chosen tree.
    let depth = match kind {
        Kind::Skill => 4,
        Kind::Hook => 2,
    };
    for parent in path.ancestors().take(depth) {
        match parent.symlink_metadata() {
            Ok(m) if m.is_symlink() || (parent == path && !m.is_file()) => {
                return Err(Error::bad("refusing agent file link or special file"));
            }
            Ok(_) => (),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(e) => return Err(e.into()),
        }
    }
    let file = match fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let mut text = String::new();
    file.take(LIMIT + 1).read_to_string(&mut text)?;
    if text.len() as u64 > LIMIT {
        return Err(Error::bad("agent settings exceed 4 MiB"));
    }
    Ok(Some(text))
}

fn skill_text(naming: bool) -> String {
    format!(
        "---\nname: rex\ndescription: Operate Rex and mpx workspaces, terminals, tabs and panes.\n---\n{MARK}\n\nRead `mpx __internal skill --feature-session-naming={naming}` for commands and targeting rules.\n"
    )
}

fn hook(agent: &str, naming: bool) -> Value {
    let command =
        format!("mpx __internal session-start --agent={agent} --feature-session-naming={naming}");
    json!({"hooks":[{"type":"command","command":command}]})
}

impl File {
    pub fn load(path: &Path, kind: Kind) -> Result<Self> {
        let path = match kind {
            Kind::Skill => path.join("SKILL.md"),
            Kind::Hook => path.to_owned(),
        };
        let previous = read(&path, kind)?;
        Ok(Self {
            path,
            kind,
            next: previous.clone(),
            previous,
        })
    }

    pub fn naming(&self) -> bool {
        self.previous
            .as_deref()
            .is_some_and(|text| text.contains("--feature-session-naming=true"))
    }

    pub fn state(&self, agent: &str) -> &'static str {
        let Some(text) = self.previous.as_deref() else {
            return "missing";
        };
        match self.kind {
            Kind::Skill if text == skill_text(self.naming()) => "current",
            Kind::Skill if text.contains(MARK) => "outdated",
            Kind::Skill => "foreign",
            Kind::Hook => {
                let Ok(v) = serde_json::from_str::<Value>(text) else {
                    return "unreadable";
                };
                if v["hooks"]["SessionStart"]
                    .as_array()
                    .is_some_and(|entries| {
                        entries.contains(&hook(agent, true))
                            || entries.contains(&hook(agent, false))
                    })
                {
                    "current"
                } else {
                    "missing"
                }
            }
        }
    }

    pub fn skill(&mut self, remove: bool, force: bool, naming: bool) -> Result<&'static str> {
        let state = self.state("");
        if matches!(state, "foreign" | "outdated") {
            if remove {
                return Ok("skipped");
            }
            if !force {
                return Err(Error::bad(
                    "existing rex skill differs. Inspect it before using --force",
                ));
            }
        }
        self.next = (!remove).then(|| skill_text(naming));
        Ok(match (&self.previous, &self.next) {
            (None, None) => "absent",
            (None, Some(_)) => "created",
            (Some(_), None) => "removed",
            (a, b) if a == b => "current",
            _ => "updated",
        })
    }

    pub fn hook(&mut self, agent: &str, remove: bool, naming: bool) -> Result<&'static str> {
        let mut settings: Value = serde_json::from_str(self.previous.as_deref().unwrap_or("{}"))?;
        let object = settings
            .as_object_mut()
            .ok_or_else(|| Error::bad("expected an agent settings object"))?;
        let hooks = object
            .entry("hooks")
            .or_insert_with(|| json!({}))
            .as_object_mut()
            .ok_or_else(|| Error::bad("expected a hooks object"))?;
        let entries = hooks
            .entry("SessionStart")
            .or_insert_with(|| json!([]))
            .as_array_mut()
            .ok_or_else(|| Error::bad("expected a SessionStart array"))?;
        // Match a complete group. Never delete a user's extra commands.
        let enabled = hook(agent, true);
        let disabled = hook(agent, false);
        let found = entries.iter().position(|v| v == &enabled || v == &disabled);
        let change = match (remove, found) {
            (true, None) => return Ok("absent"),
            (true, Some(i)) => {
                entries.remove(i);
                if entries.is_empty() {
                    hooks.remove("SessionStart");
                }
                if hooks.is_empty() {
                    object.remove("hooks");
                }
                "removed"
            }
            (false, Some(i)) => {
                let new = hook(agent, naming);
                if entries[i] == new {
                    return Ok("current");
                }
                entries[i] = new;
                "updated"
            }
            (false, None) => {
                entries.push(hook(agent, naming));
                "created"
            }
        };
        self.next = Some(serde_json::to_string_pretty(&settings)? + "\n");
        Ok(change)
    }

    pub fn check(&self) -> Result<()> {
        if read(&self.path, self.kind)? != self.previous {
            return Err(Error::conflict("agent file changed while preparing update"));
        }
        Ok(())
    }

    pub fn change(&self) -> Option<(&'static str, &Path)> {
        if self.next == self.previous {
            return None;
        }
        let action = match (&self.previous, &self.next) {
            (None, _) => "Create",
            (_, None) => "Remove",
            _ => "Update",
        };
        Some((action, &self.path))
    }

    pub fn apply(self) -> Result<()> {
        if self.next == self.previous {
            return Ok(());
        }
        let Some(parent) = self.path.parent() else {
            return Err(Error::bad("invalid agent path"));
        };
        self.check()?;
        let Some(next) = self.next else {
            fs::remove_file(self.path.as_path())?;
            let _ = fs::remove_dir(parent);
            return Ok(());
        };
        fs::create_dir_all(parent)?;
        let mut file = tempfile::NamedTempFile::new_in(parent)?;
        file.write_all(next.as_bytes())?;
        file.as_file().sync_all()?;
        if self.previous.is_some() {
            file.persist(self.path).map_err(|e| e.error)?;
        } else {
            file.persist_noclobber(self.path).map_err(|e| e.error)?;
        }
        Ok(())
    }
}
