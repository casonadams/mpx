//! Machine-wide Linux installation. Never edit the administrator's
//! ssh_config or remove a drop-in supplied by another package.
use super::{Error, Result, SYSTEM_GUARD, check_guard, files, install, read};
use serde_json::{Value, json};
use std::path::Path;

const BODY: &str = r#"# Managed by mpx terminfo setup --system
Match host * exec "test x\"$TERM\" = xxterm-rex && ! test -f \"$HOME/.config/rex/ssh_config\""
    SetEnv TERM=xterm-256color
Match all
"#;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SystemTerminfo {
    Install,
    Remove,
}

impl SystemTerminfo {
    /// Apply to the filesystem root or to an absolute package staging
    /// directory. Removal leaves the entry for programs already using it.
    pub async fn apply(self, root: &Path, dry: bool) -> Result<Value> {
        if !root.is_absolute() {
            return Err(Error::bad("expected an absolute installation root"));
        }
        let path = root.join(SYSTEM_GUARD.trim_start_matches('/'));
        let previous = read(&path)?;
        if previous.as_deref().is_some_and(|p| p != BODY) {
            return Err(Error::conflict(format!(
                "{} is externally managed",
                path.display()
            )));
        }
        let mut report = json!({});
        if dry {
            report["dry_run"] = json!(true);
        }
        let status = match self {
            Self::Install => {
                let directory = root.join("usr/share/terminfo");
                let state = install(&directory, dry, true).await?;
                report["entry"] = json!({"status":state,"directory":directory});
                if previous.is_some() {
                    "unchanged"
                } else {
                    if !dry {
                        check_guard(BODY, true).await?;
                        files::install(&path, BODY.as_bytes(), true)?;
                    }
                    "written"
                }
            }
            Self::Remove if previous.is_some() => {
                if !dry {
                    files::change(&path, Some(BODY), None)?;
                }
                "removed"
            }
            Self::Remove => "absent",
        };
        report["system_guard"] = json!({"path":path, "status":status});
        Ok(report)
    }
}

/// Recognize our own unconditional drop-in without invoking ssh, reading
/// private keys or executing any Match directives at server startup.
pub fn system_guard_active(root: &Path, home: &Path) -> bool {
    if !root.is_absolute()
        || home.join(".config/rex/ssh_config").exists()
        || !matches!(read(&root.join(SYSTEM_GUARD.trim_start_matches('/'))),Ok(Some(text)) if text == BODY)
    {
        return false;
    }
    let Ok(Some(config)) = read(&root.join("etc/ssh/ssh_config")) else {
        return false;
    };
    for line in config.lines() {
        let mut fields = line
            .split('#')
            .next()
            .unwrap_or_default()
            .split_ascii_whitespace();
        let Some(key) = fields.next() else { continue };
        if key.eq_ignore_ascii_case("Host") || key.eq_ignore_ascii_case("Match") {
            break;
        }
        if key.eq_ignore_ascii_case("Include")
            && fields.any(|f| {
                matches!(
                    f.trim_matches('"'),
                    "/etc/ssh/ssh_config.d/*.conf" | "/etc/ssh/ssh_config.d/*" | SYSTEM_GUARD
                )
            })
        {
            return true;
        }
    }
    false
}
