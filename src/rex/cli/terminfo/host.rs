//! A host is exempt from the fallback only after an explicit, successful
//! install. Treat all names as data when generating Match patterns.
use super::{
    Account, Args, Error, Result, SOURCE, change, check_guard, guard, pretty, read, run_tool,
};
use crate::rex::remote;
use serde_json::{Value, json};
use std::process::Stdio;
use tokio::{io::AsyncWriteExt, process::Command, time::timeout};

fn valid(name: &str) -> Result<String> {
    if name.is_empty()
        || name.len() > 255
        || name.starts_with('-')
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-:".contains(&b))
    {
        return Err(Error::bad("expected a literal host name or IP address"));
    }
    Ok(name.to_ascii_lowercase())
}

pub(super) fn list(names: &[String]) -> Value {
    if names.is_empty() {
        Value::Null
    } else {
        json!(names)
    }
}

fn parse(source: &str) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for s in source
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with('#'))
    {
        out.push(valid(s)?);
    }
    Ok(out)
}

async fn install(a: &Args, dest: &str) -> Result<Vec<String>> {
    let uri = format!("ssh://{}", dest.strip_prefix("ssh://").unwrap_or(dest));
    let (target, path, name) = remote::destination(&uri)?;
    if !path.is_empty() {
        return Err(Error::bad("expected a destination without a socket path"));
    }
    let mut names = vec![valid(name)?];
    let mut opts = remote::ssh_options();
    for pair in a.command.chunks(2) {
        if pair.len() != 2 || !matches!(pair[0].as_str(), "-p" | "-i" | "-J" | "-l") {
            return Err(Error::bad(
                "use -p, -i, -J or -l with a separate value after --",
            ));
        }
        opts.extend_from_slice(pair);
    }
    opts.extend(["--".into(), format!("ssh://{target}")]);
    let info = run_tool(Command::new("ssh").arg("-G").args(&opts)).await?;
    if !info.status.success() {
        return Err(Error::bad("ssh rejected the destination"));
    }
    let text = String::from_utf8_lossy(&info.stdout);
    if let Some(resolved) = text.lines().find_map(|s| s.strip_prefix("hostname ")) {
        let name = valid(resolved)?;
        if !names.contains(&name) {
            names.push(name);
        }
    }
    timeout(a.timeout()?, async {
        let mut ssh = Command::new("ssh")
            .args(opts)
            .arg("umask 077 && tic -x -o \"$HOME/.terminfo\" -")
            .kill_on_drop(true)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        ssh.stdin
            .take()
            .unwrap()
            .write_all(SOURCE.as_bytes())
            .await?;
        if !ssh.wait().await?.success() {
            return Err(Error::internal(
                "remote install failed. Check SSH login, tic and xterm-256color on the destination",
            ));
        }
        Ok(names)
    })
    .await
    .map_err(|_| Error::internal("remote terminfo install timed out"))?
}

impl Account {
    pub(super) fn names(&self) -> Result<Vec<String>> {
        parse(&read(&self.hosts)?.unwrap_or_default())
    }

    pub(super) async fn host(&self, a: &Args) -> Result<i32> {
        let previous = read(&self.hosts)?;
        let mut names = parse(previous.as_deref().unwrap_or_default())?;
        let cmd = a.word(2);
        if a.flag("dry-run") || a.flag("entry-only") {
            return Err(Error::bad("unexpected flag for terminfo host"));
        }
        if cmd != "install" && !a.command.is_empty() {
            return Err(Error::bad("unexpected SSH arguments"));
        }
        match (cmd, a.words.len()) {
            ("ls" | "list", 3) => (),
            ("forget" | "install", 4) => {
                let dest = a.required(3)?;
                let old_guard = read(&self.guard)?;
                if old_guard.as_ref().is_some_and(|s| *s != guard(&names)) {
                    return Err(Error::conflict("SSH guard managed outside mpx"));
                }
                if cmd == "forget" {
                    let host = valid(dest)?;
                    names.retain(|name| *name != host);
                } else {
                    for name in install(a, dest).await? {
                        if !names.contains(&name) {
                            names.push(name);
                        }
                    }
                }
                let body = guard(&names);
                let next = names.iter().map(|s| format!("{s}\n")).collect::<String>();
                if old_guard.is_some() {
                    check_guard(&body, false).await?;
                }
                change(&self.hosts, previous.as_deref(), Some(&next))?;
                if old_guard.is_some()
                    && let Err(e) = change(&self.guard, old_guard.as_deref(), Some(&body))
                {
                    change(&self.hosts, Some(&next), previous.as_deref())?;
                    return Err(e);
                }
            }
            _ => {
                return Err(Error::bad(
                    "expected terminfo host ls, install DESTINATION or forget HOST",
                ));
            }
        }
        if a.flag("json") {
            pretty(&json!({"file":self.hosts,"hosts":list(&names)}))?
        } else {
            for name in names {
                println!("{name}")
            }
        }
        Ok(0)
    }
}
