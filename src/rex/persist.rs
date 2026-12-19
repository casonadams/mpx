//! The native snapshot contains the process and layout. Store just the
//! mapping to public ids alongside it. Tickets and clients never go to disk.
use super::host::{Host, ServerOptions};
use super::session::{Identity, Session};
use super::{Error, Result};
use crate::store;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use uuid::Uuid;

#[derive(Serialize, Deserialize)]
pub(super) struct Saved {
    pub name: String,
    pub label: String,
    pub ids: Identity,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native: Option<NativeSettings>,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct NativeSettings {
    pub state_dir: PathBuf,
    pub config: Option<PathBuf>,
}

pub(super) fn valid_native_name(s: &str) -> bool {
    !s.trim().is_empty()
        && !matches!(s, "." | "..")
        && !s.contains(['/', '\\', ':'])
        && !s.chars().any(char::is_control)
}

pub(super) fn read(path: &Path) -> Result<Option<Vec<u8>>> {
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    if !meta.is_file() || meta.len() > 8 * 1024 * 1024 {
        return Err(Error::bad("invalid state file"));
    }
    store::check_private_file(path, &meta)?;
    Ok(Some(fs::read(path)?))
}

pub(super) fn host_id(opts: &ServerOptions) -> Result<String> {
    let path = opts.state_dir.join("rex").join("host-id");
    if let Some(id) = existing_id(&opts.state_dir.join("rex"))? {
        return Ok(id);
    }
    let id = Uuid::new_v4();
    store::write_atomic(&path, id.as_bytes())?;
    Ok(id.to_string())
}

pub(super) fn valid_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
}

impl Host {
    pub fn session_dir(&self, id: &str) -> PathBuf {
        session_dir(&self.opts.state_dir.join("rex"), id)
    }

    pub fn files(&self) -> Result<Vec<Saved>> {
        if !self.opts.restore {
            return Ok(Vec::new());
        }
        files(&self.opts.state_dir.join("rex"))
    }

    pub fn order_file(&self) -> PathBuf {
        self.opts.state_dir.join("rex/order.json")
    }

    fn saved_path(&self, id: &str) -> PathBuf {
        saved_path(&self.opts.state_dir.join("rex"), id)
    }

    pub async fn save(&self, s: &Session) -> Result<()> {
        if s.client.daemon().is_none() || !self.opts.restore {
            return Ok(());
        }
        let file = self.saved_path(&s.ids.id);
        let data = Saved {
            ids: s.ids.clone(),
            name: s.socket_name.clone(),
            label: s.tree.workspace.name.clone(),
            native: s.native.clone(),
        };
        tokio::task::spawn_blocking(move || -> Result<()> {
            store::write_atomic(&file, &serde_json::to_vec(&data)?)?;
            Ok(())
        })
        .await
        .map_err(|e| Error::internal(e.to_string()))?
    }

    pub fn forget(&self, id: &str) -> Result<()> {
        if self.opts.restore {
            match fs::remove_file(self.saved_path(id)) {
                Ok(()) => (),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    }
}

fn session_dir(root: &Path, id: &str) -> PathBuf {
    root.join("sessions").join(store::component(id))
}

fn saved_path(root: &Path, id: &str) -> PathBuf {
    root.join("catalog")
        .join(format!("{}.json", store::component(id)))
}

fn directory(path: &Path) -> Result<bool> {
    match path.symlink_metadata() {
        Ok(m) if m.is_dir() => {
            store::check_private_file(path, &m)?;
            Ok(true)
        }
        Ok(_) => Err(Error::bad("expected a private session directory")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

fn files(root: &Path) -> Result<Vec<Saved>> {
    let dir = root.join("catalog");
    if !directory(&dir)? {
        return Ok(Vec::new());
    }
    let mut saved = Vec::new();
    for entry in fs::read_dir(&dir)? {
        let path = entry?.path();
        if path.extension().is_none_or(|s| s != "json") {
            continue;
        }
        let Some(data) = read(&path)? else { continue };
        let s: Saved = serde_json::from_slice(&data)?;
        if !(if s.native.is_some() {
            valid_native_name(&s.name)
        } else {
            valid_name(&s.name)
        }) || !s
            .ids
            .id
            .strip_prefix("session:")
            .is_some_and(|a| Uuid::parse_str(a).is_ok())
            || path != saved_path(root, &s.ids.id)
        {
            return Err(Error::bad("invalid saved session"));
        }
        saved.push(s);
    }
    let order: Vec<String> = read(&root.join("order.json"))?
        .map(|bytes| serde_json::from_slice(&bytes))
        .transpose()?
        .unwrap_or_default();
    // A newly created session may not have been present at the last
    // reorder. UUIDv7 orders the remainder by creation time.
    let ranks: std::collections::HashMap<_, usize> =
        order.iter().enumerate().map(|(i, id)| (id, i)).collect();
    saved.sort_by_key(|s| {
        (
            ranks.get(&s.ids.id).copied().unwrap_or(usize::MAX),
            s.ids.id.clone(),
        )
    });
    Ok(saved)
}

/// Exclude concurrent writers even when two different endpoints are given
/// the same state directory. A stop reply precedes the final snapshot.
pub(super) struct Lease(fs::File);

impl Drop for Lease {
    fn drop(&mut self) {
        // A concurrent PTY fork can hold a duplicate descriptor until
        // exec. Closing only our copy could block an immediate restart.
        let _ = self.0.unlock();
    }
}

pub(super) fn try_lease(root: &Path) -> Result<Option<Lease>> {
    if !directory(root)? {
        store::create_private_dir(root)?;
    }
    let mut options = fs::File::options();
    options.create(true).truncate(false).read(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    let path = root.join("sessions.lock");
    let lock = options.open(&path)?;
    store::check_private_file(&path, &lock.metadata()?)?;
    match lock.try_lock() {
        Ok(()) => Ok(Some(Lease(lock))),
        Err(fs::TryLockError::WouldBlock) => Ok(None),
        Err(fs::TryLockError::Error(e)) => Err(e.into()),
    }
}

pub(super) fn existing_id(root: &Path) -> Result<Option<String>> {
    if !directory(root)? {
        return Ok(None);
    }
    read(&root.join("host-id"))?
        .map(|bytes| {
            Uuid::from_slice(&bytes)
                .map(|u| u.to_string())
                .map_err(|_| Error::bad("invalid host id"))
        })
        .transpose()
}

/// Validate every catalog entry first. Only the files associated with
/// listed sessions may be unlinked. Leave profiles, logs, host identity,
/// native sessions and any unrelated content in the directory alone.
pub(super) fn discard(root: &Path, host: &str, _lease: &Lease) -> Result<()> {
    if existing_id(root)?.as_deref() != Some(host) {
        return Err(Error::conflict("server state directory changed"));
    }
    let mut targets = Vec::new();
    let mut empty = Vec::new();
    let sessions = directory(&root.join("sessions"))?;
    for saved in files(root)? {
        let id = &saved.ids.id;
        let dir = session_dir(root, id);
        if sessions && directory(&dir)? {
            let history = dir.join("scrollback");
            if directory(&history)? {
                for name in saved.ids.blocks.keys() {
                    targets.push(history.join(store::case_safe_component(name)));
                }
                empty.push(history);
            }
            targets.push(store::SnapshotStore::in_dir(&dir).path().to_owned());
            empty.push(dir);
        }
        targets.push(saved_path(root, id));
    }
    targets.push(root.join("order.json"));
    for path in &targets {
        if let Ok(meta) = path.symlink_metadata() {
            if !meta.is_file() {
                return Err(Error::conflict("unexpected saved session file"));
            }
            store::check_private_file(path, &meta)?;
        }
    }
    for path in targets {
        match fs::remove_file(path) {
            Ok(()) => (),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(e) => return Err(e.into()),
        }
    }
    for dir in empty {
        let _ = fs::remove_dir(dir);
    }
    Ok(())
}
