//! Terminal capabilities. Merely starting the server must not execute
//! ssh, parse a user's Match exec directives, or install anything.
mod files;
mod host;
mod system;
pub use system::{SystemTerminfo, system_guard_active};

use super::{Args, Error, Result, pretty};
use files::{COMMENT, change, find, guard, include, read};
use serde_json::{Value, json};
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{process::Command, time::timeout};

const SOURCE: &str = include_str!("terminfo/xterm-rex.src");
const FALLBACK: &str = "xterm-256color";
const TERM: &str = "xterm-rex";
const SYSTEM_GUARD: &str = "/etc/ssh/ssh_config.d/50-rex.conf";

struct Account {
    home: PathBuf,
    directory: PathBuf,
    config: PathBuf,
    guard: PathBuf,
    hosts: PathBuf,
}

fn mode() -> Result<String> {
    let v = env::var("REX_TERM").unwrap_or_default();
    if v.len() > 96
        || v.starts_with('-')
        || !v
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._+".contains(&b))
    {
        return Err(Error::bad("REX_TERM must name a terminal type"));
    }
    Ok(v)
}

impl Account {
    fn new(home: &Path) -> Self {
        let base = env::var_os(if cfg!(windows) {
            "APPDATA"
        } else {
            "XDG_CONFIG_HOME"
        })
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join(".config"))
        .join("rex");
        Self {
            home: home.into(),
            directory: home.join(".terminfo"),
            config: home.join(".ssh/config"),
            guard: base.join("ssh_config"),
            hosts: base.join("terminfo-hosts"),
        }
    }

    fn ready(&self) -> bool {
        let Ok(line) = include(&self.guard) else {
            return false;
        };
        let Ok(Some(cfg)) = read(&self.config) else {
            return false;
        };
        if !cfg.starts_with(&format!("{COMMENT}\n{line}\n")) {
            return false;
        }
        let Ok(names) = self.names() else {
            return false;
        };
        read(&self.guard).is_ok_and(|s| s.as_deref() == Some(&guard(&names)))
    }

    fn search(&self) -> Vec<PathBuf> {
        let mut paths = Vec::new();
        if let Some(p) = env::var_os("TERMINFO")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
        {
            paths.push(p);
        }
        paths.push(self.directory.clone());
        if let Some(raw) = env::var_os("TERMINFO_DIRS") {
            paths.extend(env::split_paths(&raw).filter(|p| p.is_absolute()));
        }
        paths.extend(
            [
                "/etc/terminfo",
                "/lib/terminfo",
                "/usr/share/terminfo",
                "/usr/lib/terminfo",
                "/usr/local/share/terminfo",
            ]
            .map(PathBuf::from),
        );
        paths
    }

    fn status(&self) -> Result<Value> {
        let mode = mode()?;
        let paths = self.search();
        let entry = paths.iter().find_map(|dir| find(dir));
        let names = self.names()?;
        let existing = read(&self.guard)?;
        let ours = existing.as_deref() == Some(&guard(&names));
        let ready = self.ready();
        let system_ready = system_guard_active(Path::new("/"), &self.home);
        let (auto, why) = if entry.is_none() {
            (
                FALLBACK,
                "the xterm-rex entry is not installed on this host",
            )
        } else if !ready && system_ready {
            (TERM, "the entry and system SSH guard are installed")
        } else if !ready {
            (FALLBACK, "the account SSH guard is not active")
        } else {
            (TERM, "the entry and the account SSH guard are installed")
        };
        let (term, reason) = if mode.is_empty() || mode == "auto" {
            (auto, why)
        } else {
            (mode.as_str(), "REX_TERM names this entry")
        };
        let home_only = entry
            .as_ref()
            .is_some_and(|p| p.starts_with(&self.directory))
            && !paths
                .iter()
                .any(|p| p != &self.directory && find(p).is_some());
        let system = Path::new(SYSTEM_GUARD).is_file();
        let ssh = env::var_os("PATH").and_then(|p| {
            env::split_paths(&p)
                .map(|d| d.join(if cfg!(windows) { "ssh.exe" } else { "ssh" }))
                .find(|p| p.is_file())
        });
        let mut value = json!({
            "term":term,"reason":reason,"entry":entry.unwrap_or_default(),"searched":paths,
            "guard_file":self.guard,"guard_file_state":if ours{"managed"}else if existing.is_some(){"external"}else{"missing"},
            "include_line":if ready{"present"}else{"added"},
            "ssh_client":ssh.unwrap_or_default(),"ssh_version":"","ssh_supports_setenv":if ours{json!(true)}else{Value::Null},
            "system_guard_file":SYSTEM_GUARD,"system_guard_state":if system{"present"}else{"missing"},
            "system_guard_defers_to":self.home.join(".config/rex/ssh_config"),
            "hosts_file":self.hosts,"hosts":host::list(&names),"downgrade_in_effect":ready || system_ready,
            "downgrade_unconditional":false,"guard_works_alone":ours,"external_guard_in_effect":Value::Null,
            "entry_home_only":home_only,"auto_term":auto,"auto_reason":why,"mode":mode,
            "conclusion":if auto==TERM{"Ready to use xterm-rex".to_owned()}else{format!("Not ready. {why}.")}
        });
        if auto != TERM {
            value["fix"] = json!("rex terminfo setup");
        }
        Ok(value)
    }

    async fn setup(&self, a: &Args) -> Result<Value> {
        let remove = a.word(1) == "remove";
        let entry_only = a.flag("entry-only");
        let dry = a.flag("dry-run");
        if remove && entry_only {
            return Err(Error::bad("--entry-only is for terminfo setup"));
        }
        let mut report = json!({});
        if dry {
            report["dry_run"] = json!(true);
        }
        if !remove {
            let state = install(&self.directory, dry, false).await?;
            report["entry"] = json!({"status":state,"directory":self.directory});
        }
        if entry_only {
            return Ok(report);
        }
        let original = read(&self.config)?;
        let previous = read(&self.guard)?;
        let line = include(&self.guard)?;
        let prefix = format!("{COMMENT}\n{line}\n");
        let before = original.as_deref().unwrap_or("");
        let managed = before.contains(&prefix);
        let body = guard(&self.names()?);
        if previous.as_ref().is_some_and(|s| s != &body)
            || (!managed && before.lines().any(|s| s.trim() == line))
        {
            return Err(Error::conflict(
                "SSH guard is managed outside mpx. Keep it and use terminfo setup --entry-only",
            ));
        }
        let (include_state, guard_state) = if remove {
            if !dry {
                let after = before.replacen(&prefix, "", 1);
                if managed {
                    change(&self.config, original.as_deref(), Some(&after))?;
                }
                change(&self.guard, previous.as_deref(), None)?;
            }
            (
                if managed { "removed" } else { "absent" },
                if previous.is_some() {
                    "removed"
                } else {
                    "absent"
                },
            )
        } else {
            if managed && !before.starts_with(&prefix) {
                return Err(Error::conflict("mpx SSH include has been moved"));
            }
            if !dry {
                check_guard(&body, false).await?;
                change(&self.guard, previous.as_deref(), Some(&body))?;
                if !managed {
                    let next = format!("{prefix}{before}");
                    change(&self.config, original.as_deref(), Some(&next))?;
                }
            }
            (
                if managed { "present" } else { "added" },
                if previous.is_some() {
                    "unchanged"
                } else {
                    "written"
                },
            )
        };
        report["guard"] = json!({"path":self.guard,"status":guard_state});
        report["include"] = json!({"config_file":self.config,"status":include_state,"comment_line":COMMENT,"include_line":line});
        Ok(report)
    }
}

pub(super) fn configure(home: &Path, terminal: &mut String) -> Result<()> {
    let selected = mode()?;
    if !selected.is_empty() && selected != "auto" {
        *terminal = selected;
    } else if terminal == FALLBACK {
        let account = Account::new(home);
        if (account.ready() || system_guard_active(Path::new("/"), home))
            && account.search().iter().any(|d| find(d).is_some())
        {
            *terminal = TERM.to_owned();
        }
    }
    Ok(())
}

fn tool(name: &str, system: bool) -> Command {
    if !system {
        return Command::new(name);
    }
    // A system install must never select a compiler or SSH binary
    // from the invoking user's PATH or load a private terminfo source.
    let mut cmd = Command::new(Path::new("/usr/bin").join(name));
    cmd.env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", "/");
    cmd
}

async fn install(directory: &Path, dry: bool, system: bool) -> Result<&'static str> {
    if find(directory).is_some() {
        return Ok("unchanged");
    }
    if dry {
        return Ok("would install");
    }
    let dir = tempfile::tempdir()?;
    let src = dir.path().join("mpx.src");
    fs::write(&src, SOURCE)?;
    let output = run_tool(
        tool("tic", system)
            .args(["-x", "-o"])
            .arg(dir.path())
            .arg(src),
    )
    .await?;
    if !output.status.success() {
        return Err(Error::internal(
            "tic could not compile xterm-rex. Check that xterm-256color is installed",
        ));
    }
    let result = find(dir.path())
        .ok_or_else(|| Error::internal("tic did not create a usable xterm-rex entry"))?;
    let dest = directory.join(
        result
            .strip_prefix(dir.path())
            .expect("entry in compiler output"),
    );
    files::install(&dest, &fs::read(result)?, system)?;
    Ok("installed")
}

async fn run_tool(cmd: &mut Command) -> Result<std::process::Output> {
    Ok(timeout(
        Duration::from_secs(4),
        cmd.kill_on_drop(true).stdin(Stdio::null()).output(),
    )
    .await
    .map_err(|_| Error::internal("terminfo tool timed out"))??)
}

async fn check_guard(body: &str, system: bool) -> Result<()> {
    let mut file = tempfile::NamedTempFile::new()?;
    file.write_all(body.as_bytes())?;
    let dest = format!("{}.invalid", uuid::Uuid::new_v4());
    let out = run_tool(
        tool("ssh", system)
            .env("TERM", TERM)
            .env("SHELL", "/bin/sh")
            .args(["-G", "-T", "-F"])
            .arg(file.path())
            .arg(dest),
    )
    .await?;
    if !out.status.success()
        || !String::from_utf8_lossy(&out.stdout)
            .lines()
            .any(|s| s == "setenv TERM=xterm-256color")
    {
        return Err(Error::bad(
            "this OpenSSH client cannot apply the TERM guard. Use --entry-only or upgrade ssh",
        ));
    }
    Ok(())
}

pub(super) async fn run(a: &Args) -> Result<i32> {
    if a.word(1) != "host" && (a.words.len() != 2 || !a.command.is_empty()) {
        return Err(Error::bad("unexpected terminfo argument"));
    }
    if a.word(1) == "show" {
        print!("{SOURCE}");
        return Ok(0);
    }
    let report = if a.flag("system") {
        if a.flag("entry-only") {
            return Err(Error::bad("--system cannot be combined with --entry-only"));
        }
        let action = match a.word(1) {
            "remove" => SystemTerminfo::Remove,
            _ if cfg!(target_os = "macos") => {
                return Err(Error::internal(
                    "macOS has no writable system terminfo database. Run terminfo setup for your account",
                ));
            }
            _ if !cfg!(target_os = "linux") => {
                return Err(Error::internal("system terminfo setup requires Linux"));
            }
            _ => SystemTerminfo::Install,
        };
        action.apply(Path::new("/"), a.flag("dry-run")).await?
    } else {
        let account =
            Account::new(&env::home_dir().ok_or_else(|| Error::bad("cannot find home directory"))?);
        match a.word(1) {
            "host" => return account.host(a).await,
            "status" => account.status()?,
            _ => account.setup(a).await?,
        }
    };
    if a.flag("json") {
        pretty(&report)?;
    } else if a.word(1) == "status" {
        println!(
            "TERM={} ({})",
            report["term"].as_str().unwrap(),
            report["reason"].as_str().unwrap()
        );
        if let Some(fix) = report["fix"].as_str() {
            println!("To enable automatic selection, run {fix}")
        }
    } else {
        if a.flag("dry-run") {
            println!("Dry run. No files changed.")
        }
        for key in ["entry", "guard", "include", "system_guard"] {
            if let Some(s) = report[key]["status"].as_str() {
                println!("{key} {s}")
            }
        }
    }
    Ok(0)
}
