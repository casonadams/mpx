//! Finder drops and file pastes. Check only the access the daemon already
//! has. We do not redeem private macOS sandbox extensions or retain tokens.
use super::{Error, Result};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{fs, path::Path};

#[derive(Deserialize)]
struct Entry<'a> {
    #[serde(borrow)]
    path: Option<&'a str>,
    #[serde(borrow)]
    token: Option<&'a str>,
}

pub(in crate::rex) async fn check(p: &Value) -> Result<Value> {
    let entries = match &p["files"] {
        Value::Null => return Ok(json!({"files":[]})),
        Value::Array(entries) if entries.len() <= 256 => entries,
        _ => return Err(Error::bad("expected a list of at most 256 files")),
    };
    let requests = entries
        .iter()
        .map(|item| {
            let entry = Entry::deserialize(item)
                .map_err(|_| Error::bad("expected a file path and optional token"))?;
            Ok((
                entry.path.unwrap_or_default().to_owned(),
                entry.token.is_some_and(|s| !s.is_empty()),
            ))
        })
        .collect::<Result<Vec<_>>>()?;
    tokio::task::spawn_blocking(move || {
        let files: Vec<_> = requests
            .into_iter()
            .map(|(path, token)| {
                let file = Path::new(&path);
                let reason = if !file.is_absolute() {
                    "the path is not absolute"
                } else if readable(file) {
                    return json!({"path":path,"access":"readable"});
                } else if token {
                    "mpx cannot redeem macOS sandbox extension tokens"
                } else {
                    "the server cannot open this file"
                };
                json!({"path":path,"access":"denied","message":reason})
            })
            .collect();
        json!({"files":files})
    })
    .await
    .map_err(|_| Error::internal("file access check interrupted"))
}

fn readable(file: &Path) -> bool {
    #[cfg(windows)]
    if !matches!(file.components().next(),Some(std::path::Component::Prefix(p))
        if matches!(p.kind(), std::path::Prefix::Disk(_)))
    {
        return false;
    }
    let Ok(meta) = file.metadata() else {
        return false;
    };
    if meta.is_dir() {
        return fs::read_dir(file).is_ok();
    }
    if !meta.is_file() {
        return false;
    }
    let mut options = fs::OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // A concurrent rename must not block on a FIFO or acquire a tty.
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY);
    }
    options
        .read(true)
        .open(file)
        .and_then(|f| f.metadata())
        .is_ok_and(|m| m.is_file())
}
