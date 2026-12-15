//! Store only authorized, filtered argv. Pin the executable selected at
//! save time and consume the record before attempting a restart.
use super::{
    Plan, Rule,
    live::{self, Foreground},
};
use crate::{
    protocol::{NodeInfo, SpawnOpts},
    store::PaneSnapshot,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    rule: String,
    digest: String,
    argv: Vec<String>,
    dir: PathBuf,
    file: FileId,
    path: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct FileId {
    path: PathBuf,
    size: u64,
    stamp: (i64, i64),
    id: (u64, u64),
}

impl FileId {
    #[cfg(unix)]
    fn executable(path: &Path) -> Option<Self> {
        use std::os::unix::fs::MetadataExt;
        let path = path.canonicalize().ok()?;
        let m = path.metadata().ok()?;
        // SAFETY: geteuid only reports the caller's effective user ID.
        let uid = unsafe { libc::geteuid() };
        if !m.is_file()
            || m.mode() & 0o111 == 0
            || m.mode() & 0o6002 != 0
            || (m.uid() != uid && m.uid() != 0)
        {
            return None;
        }
        Some(Self {
            path,
            size: m.len(),
            stamp: (m.mtime(), m.mtime_nsec()),
            id: (m.dev(), m.ino()),
        })
    }
    #[cfg(not(unix))]
    fn executable(_: &Path) -> Option<Self> {
        None
    }
}

impl Plan {
    pub fn paths_valid(&self) -> bool {
        self.paths.iter().all(|(base, path)| {
            let (Ok(root), Ok(target)) = (base.canonicalize(), path.canonicalize()) else {
                return false;
            };
            target.starts_with(&root) && (base == path || target != root)
        })
    }
}

fn find(name: &str, search: &[PathBuf]) -> Option<(PathBuf, FileId)> {
    if Path::new(name).is_absolute() {
        return Some((name.into(), FileId::executable(Path::new(name))?));
    }
    if name.contains(['/', '\\']) {
        return None;
    }
    search.iter().filter(|p| p.is_absolute()).find_map(|dir| {
        let path = dir.join(name);
        let file = FileId::executable(&path)?;
        Some((path, file))
    })
}

impl Rule {
    fn authorize(
        &self,
        fg: &Foreground,
        report: Option<&[String]>,
        home: &Path,
        search: &[PathBuf],
    ) -> Result<Saved, &'static str> {
        if fg.wrapped {
            return Err("wrapped");
        }
        let plan = self.plan(&fg.argv, report, home, &fg.cwd)?;
        if !plan.paths_valid() {
            return Err("no_rule");
        }
        let (path, file) = find(&plan.argv[0], fg.search.as_deref().unwrap_or(search))
            .ok_or("program_not_found")?;
        if self.run.is_none() && file.path != fg.file {
            return Err("program_differs");
        }
        Ok(Saved {
            rule: self.name.clone(),
            digest: self.digest.clone(),
            argv: plan.argv,
            dir: fg.cwd.canonicalize().map_err(|_| "dir_not_allowed")?,
            file,
            path,
        })
    }
}

pub(super) fn inspect(
    rules: &[Rule],
    home: &Path,
    search: &[PathBuf],
    info: &NodeInfo,
    records: &mut Value,
) -> Option<Saved> {
    let reports = records["records"].as_array_mut()?;
    let detect = rules.iter().any(|r| r.detect);
    if reports.is_empty() && !detect {
        return None;
    }
    let fg = Foreground::inspect(info)?;
    let active = reports.iter().position(|r| r["owner"]["pid"] == fg.pid);
    let report: Option<Vec<String>> = if let Some(index) = active {
        Some(serde_json::from_value(reports[index]["command"].clone()).ok()?)
    } else if detect {
        None
    } else {
        return None;
    };
    let program = report.as_ref().unwrap_or(&fg.argv).first()?;
    let mut candidates: Vec<_> = rules
        .iter()
        .filter(|r| r.detect == report.is_none() && r.choice(program).is_some())
        .collect();
    if candidates.is_empty() {
        return None;
    }
    // An explicit rule for an absolute path wins over its basename.
    candidates.sort_by_key(|r| !r.programs.contains(program));
    let index = match active {
        Some(index) => index,
        None => {
            let name = Path::new(program).file_name()?.to_str()?;
            reports.insert(0,json!({"source":"detected","owner":{"pid":fg.pid,"name":info.foreground.as_deref().unwrap_or(name)},
                "program":name,"cwd":fg.cwd,"reported_at":super::super::host::now(),"command":[name]}));
            0
        }
    };
    for hint in reports.iter_mut() {
        hint.as_object_mut()?.remove("chosen");
    }
    let record = &mut reports[index];
    if report.is_some() {
        record["chosen"] = json!(true);
        if record["cwd"].is_null() {
            record["cwd"] = json!(fg.cwd);
        } else if record["cwd"]
            .as_str()
            .and_then(|p| Path::new(p).canonicalize().ok())
            != fg.cwd.canonicalize().ok()
        {
            record["untrusted_reason"] = json!("cwd_differs");
            return None;
        }
    }
    let mut reason = "no_rule";
    for rule in candidates {
        match rule.authorize(&fg, report.as_deref(), home, search) {
            Ok(saved) => {
                record.as_object_mut()?.remove("untrusted_reason");
                record["chosen"] = json!(true);
                record["trusted"] = json!(true);
                record["rule"] = json!(rule.name);
                if report.is_none() {
                    record["command"] = json!(saved.argv);
                }
                if !Path::new(record["command"][0].as_str()?).is_absolute() {
                    record["program_path"] = json!(saved.path)
                }
                return Some(saved);
            }
            Err(e) if reason == "no_rule" => reason = e,
            Err(_) => (),
        }
    }
    record["untrusted_reason"] = json!(reason);
    None
}

impl Saved {
    pub(super) fn restart(&self, rules: &[Rule], home: &Path, cmd: &mut SpawnOpts) -> Option<()> {
        if !live::allowed()
            || !self.dir.is_dir()
            || !self.path.is_absolute()
            || FileId::executable(&self.path)? != self.file
        {
            return None;
        }
        let r = rules
            .iter()
            .find(|r| r.name == self.rule && r.digest == self.digest)?;
        if let Some(fixed) = &r.run {
            if fixed != &self.argv {
                return None;
            }
        } else {
            let plan = r
                .plan(
                    &self.argv,
                    (!r.detect).then_some(self.argv.as_slice()),
                    home,
                    &self.dir,
                )
                .ok()?;
            if plan.argv != self.argv || !plan.paths_valid() {
                return None;
            }
        }
        // Arguments are positional parameters, never interpolated script
        // text, terminal input or a line the child can edit or log in history.
        let mut args = if live::posix_shell(&cmd.command) {
            vec![
                "-l".into(),
                "-c".into(),
                r#""$@"; exec "$0" -l"#.into(),
                cmd.command.clone(),
            ]
        } else if Path::new(&cmd.command).ends_with("fish") {
            vec![
                "-l".into(),
                "-c".into(),
                "command $argv; exec $SHELL -l".into(),
                "--".into(),
            ]
        } else {
            return None;
        };
        args.push(self.path.to_str()?.to_owned());
        args.extend_from_slice(&self.argv[1..]);
        cmd.cwd = Some(self.dir.to_str()?.to_owned());
        cmd.args = args;
        Some(())
    }
}

pub(super) fn paths(pane: &PaneSnapshot, default: &[PathBuf]) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Some(start) = pane.startup.as_ref() {
        paths.extend(start.path_prepend.iter().map(PathBuf::from));
    }
    if let Some((_, path)) = pane.env.iter().rev().find(|(k, _)| k == "PATH") {
        paths.extend(std::env::split_paths(path));
    } else if !pane
        .startup
        .as_ref()
        .is_some_and(|s| s.unset.iter().any(|k| k == "PATH"))
    {
        paths.extend_from_slice(default);
    }
    paths
}
