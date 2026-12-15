//! File picker results must preserve the requested path, including symlinks.
//! Missing and inaccessible directories are navigable states on the client.
use crate::rex::{Error, Result, copy, flag};
use serde_json::{Value, json};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

pub(super) async fn list(cwd: Option<String>, home: &Path, args: &Value) -> Result<Value> {
    let base = cwd.as_deref().map(Path::new).unwrap_or(home);
    let path = copy::path(base, home, args["path"].as_str().unwrap_or_default())?;
    let path: PathBuf = path.components().collect();
    let home = home.to_owned();
    let prefix = args["prefix"].as_str().unwrap_or_default().to_lowercase();
    let files = flag(args, "files", false)?;
    let limit = args["limit"].as_i64().filter(|n| *n > 0).unwrap_or(2000) as usize;
    tokio::task::spawn_blocking(move || {
        let (status, entries, truncated) = match read(&path, &prefix, files, limit) {
            Ok((entries, more)) => ("ok", entries, more),
            Err(e) => {
                let status = match e.kind() {
                    ErrorKind::NotFound => "missing",
                    ErrorKind::NotADirectory => "not_dir",
                    ErrorKind::PermissionDenied => "denied",
                    _ => return Err(e.into()),
                };
                (status, Vec::new(), false)
            }
        };
        Ok(json!({"status":status,"path":path,"home":home,"entries":entries,"truncated":truncated}))
    })
    .await
    .map_err(|e| Error::internal(e.to_string()))?
}

fn read(path: &Path, prefix: &str, files: bool, limit: usize) -> io::Result<(Vec<Value>, bool)> {
    let mut entries = Vec::new();
    let mut budget = 960 * 1024;
    for entry in std::fs::read_dir(path)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !prefix.is_empty() && !name.to_lowercase().starts_with(prefix) {
            continue;
        }
        let kind = entry.file_type()?;
        let dir = if kind.is_symlink() {
            // Skip dangling links. Preserve a valid link's displayed name.
            let Ok(target) = std::fs::metadata(entry.path()) else {
                continue;
            };
            target.is_dir()
        } else {
            kind.is_dir()
        };
        if !dir && !files {
            continue;
        }
        // Include JSON overhead and worst-case string escaping in the limit.
        let cost = 48 + name.len() * 6;
        if entries.len() == limit || budget < cost {
            return Ok((entries, true));
        }
        budget -= cost;
        let mut item = json!({"name":name});
        if !dir {
            item["file"] = json!(true)
        }
        if kind.is_symlink() {
            item["symlink"] = json!(true)
        }
        entries.push(item);
    }
    Ok((entries, false))
}
