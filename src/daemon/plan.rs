//! Decisions behind starting a node.

use crate::node::process::basename;
use crate::protocol::PaneId;

/// Identity of a pane as seen by the process it starts.
#[derive(Debug, Clone, Copy)]
pub struct PaneIdentity<'a> {
    pub endpoint: &'a str,
    pub session: &'a str,
    pub name: &'a str,
    pub id: PaneId,
}

/// Requested name, or `<command basename>-<n>` when none was requested: the first `n` from `id`
/// that `taken` does not claim, since a restored pane keeps its saved name while ids start over.
pub fn spawn_name(
    requested: &str,
    command: &str,
    id: PaneId,
    taken: impl Fn(&str) -> bool,
) -> String {
    if !requested.is_empty() {
        return requested.to_string();
    }
    let base = basename(command);
    (id..)
        .map(|n| format!("{base}-{n}"))
        .find(|name| !taken(name))
        .expect("an unbounded range has a free name")
}

/// Names must be non-empty and must not look like `%N` pane references.
pub fn validate_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name.starts_with('%') {
        return Err(format!("Invalid node name '{}'", name));
    }
    Ok(())
}

/// Selects the configured shell, a suitable inherited shell, or the account's login shell.
pub fn default_shell(configured: Option<&str>, env_shell: Option<&str>) -> String {
    configured
        .filter(|shell| !shell.is_empty())
        .or_else(|| env_shell.filter(|shell| usable_shell(shell)))
        .map(str::to_owned)
        .or_else(|| crate::account::login_shell().filter(|shell| usable_shell(shell)))
        .unwrap_or_else(|| fallback_shell().to_owned())
}

fn usable_shell(shell: &str) -> bool {
    #[cfg(unix)]
    {
        use rustix::fs::{Access, access};
        let path = std::path::Path::new(shell);
        path.is_absolute() && path.is_file() && access(path, Access::EXEC_OK).is_ok()
    }
    #[cfg(not(unix))]
    {
        !shell.is_empty()
    }
}

/// Last resort when no default shell can be determined.
pub fn fallback_shell() -> &'static str {
    if cfg!(windows) {
        "powershell.exe"
    } else {
        "/bin/sh"
    }
}

/// Program and arguments for a pane started without a command: `default-command` run through the
/// default shell with `-c`, or the default shell alone.
pub fn default_argv(
    shell: Option<&str>,
    env_shell: Option<&str>,
    command: Option<&str>,
) -> (String, Vec<String>) {
    let shell = default_shell(shell, env_shell);
    match command {
        Some(command) => (shell, vec!["-c".to_string(), command.to_string()]),
        None => (shell, Vec::new()),
    }
}

/// Pane whose live working directory a new node inherits: none for a plain spawn, the split
/// target when given, otherwise the focused pane.
pub fn cwd_anchor<'a>(
    is_spawn: bool,
    split_target: Option<&'a str>,
    focused: Option<&'a str>,
) -> Option<&'a str> {
    if is_spawn {
        None
    } else {
        split_target.or(focused)
    }
}

/// Environment for a pane: identity variables, then the spawn's own env (which wins on conflicts).
pub fn pane_env(pane: &PaneIdentity, extra: &[(String, String)]) -> Vec<(String, String)> {
    let mut env = vec![
        ("MPX_ENDPOINT".to_string(), pane.endpoint.to_string()),
        ("MPX_SESSION".to_string(), pane.session.to_string()),
        ("MPX_PANE".to_string(), pane.name.to_string()),
        ("MPX_PANE_ID".to_string(), format!("%{}", pane.id)),
    ];
    env.extend(extra.iter().cloned());
    env
}

pub fn prepend_path(dirs: &[String], inherited: Option<&str>) -> Result<String, String> {
    let mut path: Vec<_> = dirs.iter().map(std::path::PathBuf::from).collect();
    if let Some(value) = inherited.filter(|p| !p.is_empty()) {
        path.extend(std::env::split_paths(value));
    }
    std::env::join_paths(path)
        .map_err(|e| e.to_string())?
        .into_string()
        .map_err(|_| "PATH must be UTF-8".to_string())
}
