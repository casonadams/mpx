//! Device-local connection profiles. A saved endpoint is data, never a
//! fragment of an ssh command line. Reading the list does no network I/O.
use super::{Error, Result, remote::Endpoint};
use crate::store;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    pub label: String,
    pub endpoints: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub icon: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Profiles {
    pub hosts: Vec<Profile>,
    /// One read-only target chosen explicitly through the Rex CLI.
    /// Never load it from, or write it to, the device file.
    #[serde(skip)]
    pub account: Option<Profile>,
}

impl Profile {
    pub fn from_fields(label: &str, addresses: &str) -> Result<Self> {
        let endpoints = addresses
            .split(',')
            .map(|s| s.trim().to_string())
            .collect::<Vec<_>>();
        Self::new(label.trim(), &endpoints, "")
    }

    pub fn new(label: &str, addresses: &[String], icon: &str) -> Result<Self> {
        if label.is_empty()
            || label.len() > 96
            || label.trim() != label
            || label.chars().any(char::is_control)
            || label.contains(['/', ':', '\\', '@'])
            || label.starts_with('-')
            || label.eq_ignore_ascii_case("local")
        {
            return Err(Error::bad(
                "use a unique host label without an address, leading dash or control characters",
            ));
        }
        if addresses.is_empty() || addresses.len() > 8 {
            return Err(Error::bad("specify between one and eight endpoints"));
        }
        if icon.len() > 64 || icon.chars().any(char::is_control) {
            return Err(Error::bad("invalid icon"));
        }
        let mut endpoints = Vec::new();
        for addr in addresses {
            let ep = if addr.contains("://") || Path::new(addr).is_absolute() {
                Endpoint::parse(addr)?
            } else {
                Endpoint::parse(&format!("ssh://{addr}"))?
            };
            if !endpoints.contains(&ep.uri()) {
                endpoints.push(ep.uri())
            }
        }
        Ok(Self {
            label: label.into(),
            endpoints,
            icon: icon.into(),
        })
    }
}

impl Profiles {
    pub fn available(&self) -> impl Iterator<Item = &Profile> {
        self.account.iter().chain(&self.hosts)
    }

    pub fn is_saved(&self, label: &str) -> bool {
        self.hosts.iter().any(|p| p.label == label)
    }

    pub fn save(&mut self, previous: Option<&str>, mut profile: Profile) -> Result<()> {
        if let Some(old) = previous {
            profile.icon.clone_from(&self.get(old)?.icon);
        }
        self.put(previous, profile)
    }

    pub fn path() -> PathBuf {
        store::state_dir().join("peers").join("hosts.json")
    }

    pub fn parse(data: &[u8]) -> Result<Self> {
        let saved: Profiles = serde_json::from_slice(data)?;
        let mut profiles = Self::default();
        for p in saved.hosts {
            profiles.put(None, p)?;
        }
        Ok(profiles)
    }

    pub fn read(path: &Path) -> Result<Self> {
        let meta = match path.symlink_metadata() {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e.into()),
        };
        if !meta.is_file() || meta.len() > 1024 * 1024 {
            return Err(Error::bad("invalid saved hosts file"));
        }
        store::check_private_file(path, &meta)?;
        Self::parse(&std::fs::read(path)?)
    }

    /// Serialize edits between simultaneous desktop, TUI and CLI processes.
    pub fn change(path: &Path, update: impl FnOnce(&mut Self) -> Result<()>) -> Result<Self> {
        let dir = path
            .parent()
            .ok_or_else(|| Error::bad("no directory for host list"))?;
        store::create_private_dir(dir)?;
        let lock = std::fs::File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join("hosts.lock"))?;
        lock.try_lock().map_err(|e| match e {
            std::fs::TryLockError::WouldBlock => Error::conflict("host list is being edited"),
            std::fs::TryLockError::Error(e) => e.into(),
        })?;
        let result = Self::edit_locked(path, update);
        // A concurrent PTY fork can inherit this open file description until
        // exec. Dropping our file alone could keep the next editor locked out.
        lock.unlock()?;
        result
    }

    fn edit_locked(path: &Path, update: impl FnOnce(&mut Self) -> Result<()>) -> Result<Self> {
        let mut list = Self::read(path)?;
        update(&mut list)?;
        let bytes = serde_json::to_vec_pretty(&list)?;
        if bytes.len() > 1024 * 1024 {
            return Err(Error::bad("host list is too large"));
        }
        store::write_atomic(path, &bytes)?;
        Ok(list)
    }

    fn index(&self, label: &str) -> Result<usize> {
        let key = label.to_lowercase();
        self.hosts
            .iter()
            .position(|p| p.label.to_lowercase() == key)
            .ok_or_else(|| Error::missing(format!("unknown host {label:?}")))
    }

    pub fn get(&self, label: &str) -> Result<&Profile> {
        if let Some(entry) = &self.account
            && entry.label == label
        {
            return Ok(entry);
        }
        Ok(&self.hosts[self.index(label)?])
    }

    pub fn put(&mut self, previous: Option<&str>, p: Profile) -> Result<()> {
        let p = Profile::new(&p.label, &p.endpoints, &p.icon)?;
        let old = previous.map(|s| self.index(s)).transpose()?;
        if let Ok(idx) = self.index(&p.label)
            && Some(idx) != old
        {
            return Err(Error::conflict("host label already in use"));
        }
        if let Some(idx) = old {
            self.hosts[idx] = p
        } else if self.hosts.len() >= 128 {
            return Err(Error::bad("too many saved hosts"));
        } else {
            self.hosts.push(p)
        }
        Ok(())
    }

    pub fn remove(&mut self, label: &str) -> Result<()> {
        let idx = self.index(label)?;
        self.hosts.remove(idx);
        Ok(())
    }

    pub fn endpoints(&self, label: &str) -> Result<Vec<Endpoint>> {
        self.get(label)?
            .endpoints
            .iter()
            .map(|s| Endpoint::parse(s))
            .collect()
    }
}
