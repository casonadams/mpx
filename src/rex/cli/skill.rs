//! Local agent integration. Reading the guide and the startup context
//! never contacts a server, including when the pane has been closed.
mod files;
use super::{Args, Error, Result, pretty};
use files::{File, Kind};
use serde_json::{Value, json};
use std::{
    env,
    path::{Path, PathBuf},
};

const GUIDE: &str = include_str!("agent-guide.md");
const NAMING: &str = "Use a short task label for a new session. For an existing task session, use rex session rename SESSION LABEL only after verifying its ID.";
const AGENTS: [&str; 4] = ["claude", "codex", "opencode", "pi"];

fn context(a: &Args, block: &str) -> String {
    let Some(id) = block
        .strip_prefix("block:")
        .and_then(|s| uuid::Uuid::parse_str(s).ok())
    else {
        return String::new();
    };
    let mut text = if a.get("agent") == Some("codex") {
        "A shared Codex process can serve several Rex terminals. Inherited pane information may be stale. Use explicit -s SESSION and -b BLOCK targets.".into()
    } else {
        format!(
            "This terminal's Rex block is block:{id}. Check the session and pane before sending input."
        )
    };
    text.push_str(" Run mpx skill show for the Rex CLI guide.");
    if a.enabled("feature-session-naming") {
        text.push(' ');
        text.push_str(NAMING);
    }
    text
}

struct Agent {
    id: &'static str,
    detected: bool,
    skill: PathBuf,
    hook: Option<PathBuf>,
}

fn paths(a: &Args) -> Result<Vec<Agent>> {
    let project = a.flag("project");
    let cwd = env::current_dir()?;
    let root = if project {
        cwd.ancestors()
            .find(|p| p.join(".git").exists())
            .unwrap_or(&cwd)
            .to_owned()
    } else {
        crate::config::home_dir()
            .filter(|p| p.is_absolute())
            .ok_or_else(|| Error::bad("missing home directory"))?
    };
    let folders = env::var_os("PATH").unwrap_or_default();
    let mut agents = Vec::new();
    for id in AGENTS {
        let override_key = match id {
            "claude" => "CLAUDE_CONFIG_DIR",
            "codex" => "CODEX_HOME",
            "opencode" => "OPENCODE_CONFIG_DIR",
            _ => "PI_CODING_AGENT_DIR",
        };
        let default = match id {
            "opencode" => ".config/opencode".into(),
            "pi" => ".pi/agent".into(),
            _ => format!(".{id}"),
        };
        let dir = if project {
            root.join(default)
        } else {
            env::var_os(override_key)
                .map(PathBuf::from)
                .filter(|d| d.is_absolute())
                .unwrap_or_else(|| root.join(default))
        };
        let program = format!("{id}{}", env::consts::EXE_SUFFIX);
        let detected = dir.is_dir()
            || env::split_paths(&folders)
                .any(|path| path.is_absolute() && path.join(&program).is_file());
        let skill = if id == "claude" {
            dir.join("skills/rex")
        } else {
            root.join(".agents/skills/rex")
        };
        let hook = match id {
            "claude" => Some(dir.join(if project {
                "settings.local.json"
            } else {
                "settings.json"
            })),
            "codex" if !project => Some(dir.join("hooks.json")),
            _ => None,
        };
        agents.push(Agent {
            id,
            detected,
            skill,
            hook,
        });
    }
    Ok(agents)
}

fn item(kind: Kind, path: Option<&Path>, agent: &str) -> Value {
    let Some(path) = path else {
        return json!({"kind":kind.name(),"state":"unsupported"});
    };
    let state = File::load(path, kind).map_or("unreadable", |file| file.state(agent));
    json!({"kind":kind.name(),"path":path,"state":state})
}

fn status(agents: &[Agent], scope: &str) -> Value {
    let rows: Vec<_> = agents
        .iter()
        .map(|agent| {
            let skill = item(Kind::Skill, Some(&agent.skill), agent.id);
            let hook = item(Kind::Hook, agent.hook.as_deref(), agent.id);
            json!({"id":agent.id,"detected":agent.detected,"items":[skill,hook]})
        })
        .collect();
    json!({"scope":scope,"harnesses":rows})
}

fn manage(a: &Args, agents: &[Agent], scope: &str) -> Result<Value> {
    let remove = a.word(1) == "remove";
    let explicit = a.flags.get("agent");
    if let Some(ids) = explicit
        && ids.iter().any(|id| !AGENTS.contains(&id.as_str()))
    {
        return Err(Error::bad("expected --agent claude, codex, opencode or pi"));
    }
    let fallback = !remove && explicit.is_none() && !agents.iter().any(|h| h.detected);
    let targets: Vec<_> = agents
        .iter()
        .filter(|h| {
            explicit.map_or_else(
                || remove || h.detected || (fallback && h.id != "claude"),
                |ids| ids.iter().any(|id| id == h.id),
            )
        })
        .collect();
    let mut steps = Vec::new();
    let mut writes = Vec::new();
    let naming = a.get("session-naming").map(|_| a.flag("session-naming"));
    let mut installed = std::collections::BTreeMap::new();
    for h in &targets {
        if installed.contains_key(&h.skill) {
            continue;
        }
        let ids: Vec<_> = targets
            .iter()
            .filter(|a| a.skill == h.skill)
            .map(|a| a.id)
            .collect();
        let mut skill = File::load(&h.skill, Kind::Skill)?;
        let active = naming.unwrap_or_else(|| skill.naming());
        let change = skill.skill(remove, a.flag("force"), active)?;
        steps.push(json!({"kind":"skill","harnesses":ids,"path":h.skill,"change":change}));
        writes.push(skill);
        // Explicit CLI choices win. Without one, retain the existing
        // setting for each previously installed skill.
        installed.insert(h.skill.clone(), active);
    }
    for h in targets.iter().filter(|_| !fallback) {
        let mut step = json!({"kind":"hook","harnesses":[h.id]});
        if let Some(path) = &h.hook {
            let mut hook = File::load(path, Kind::Hook)?;
            step["path"] = json!(path);
            step["change"] = json!(hook.hook(h.id, remove, installed[&h.skill])?);
            writes.push(hook);
        } else {
            step["change"] = json!("skipped");
            step["reason"] = json!("No command hook for this agent and scope");
        }
        steps.push(step);
    }
    if !a.flag("dry-run") {
        for file in writes {
            file.apply()?;
        }
    }
    Ok(
        json!({"dry_run":a.flag("dry-run"),"scope":scope,"action":if remove{"remove"}else{"install"},"steps":steps}),
    )
}

fn show(v: Value) -> Result<i32> {
    if let Some(rows) = v["harnesses"].as_array() {
        for agent in rows {
            println!(
                "{:<10} skill {:<12} hook {}",
                agent["id"].as_str().unwrap(),
                agent["items"][0]["state"].as_str().unwrap(),
                agent["items"][1]["state"].as_str().unwrap()
            );
        }
    } else if let Some(steps) = v["steps"].as_array() {
        if v["dry_run"] == true {
            println!("Preview only");
        }
        for step in steps {
            let target = step["path"]
                .as_str()
                .or_else(|| step["reason"].as_str())
                .unwrap_or("");
            println!(
                "{:<10} {:<8} {}",
                step["change"].as_str().unwrap(),
                step["kind"].as_str().unwrap(),
                target.escape_default()
            );
        }
    }
    Ok(0)
}

pub(super) fn run(a: &Args) -> Result<i32> {
    if a.words.len() != 2 || !a.command.is_empty() {
        return Err(Error::bad("unexpected skill argument"));
    }
    match a.word(1) {
        "show" | "skill" => {
            println!("{GUIDE}");
            if a.enabled("feature-session-naming") {
                println!("{NAMING}")
            }
        }
        "session-start" => {
            let text = context(a, &env::var("REX_BLOCK").unwrap_or_default());
            if !text.is_empty() {
                println!("{text}")
            }
        }
        _ => {
            let agents = paths(a)?;
            let scope = if a.flag("project") { "project" } else { "user" };
            let result = if a.word(1) == "status" {
                status(&agents, scope)
            } else {
                manage(a, &agents, scope)?
            };
            if a.flag("json") {
                pretty(&result)?
            } else {
                return show(result);
            }
        }
    }
    Ok(0)
}
