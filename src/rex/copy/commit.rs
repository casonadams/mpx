//! No archive entry is ever extracted through a link. The staging tree
//! is private, and every parent entry must be a real, earlier directory.
use super::{Error, Result};
use filetime::FileTime;
use std::{
    collections::HashMap,
    fs, io,
    path::{Component, Path, PathBuf},
};

struct Move {
    from: PathBuf,
    to: PathBuf,
    backup: Option<PathBuf>,
}

pub(super) struct Stage {
    temp: tempfile::TempDir,
    base: PathBuf,
    directory: bool,
    /// None when already covered by a larger subtree promotion.
    parents: HashMap<PathBuf, Option<PathBuf>>,
    moves: Vec<Move>,
    attributes: Vec<(PathBuf, FileTime, u32)>,
}

fn existing(path: &Path) -> Result<Option<fs::Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(m) => Ok(Some(m)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

impl Stage {
    pub fn new(destination: &Path, directory: bool) -> Result<Self> {
        let base = if directory {
            destination
        } else {
            destination
                .parent()
                .ok_or_else(|| Error::bad("missing parent"))?
        };
        let mut builder = tempfile::Builder::new();
        builder.prefix(".mpx-copy-");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(fs::Permissions::from_mode(0o700));
        }
        let temp = builder.tempdir_in(base)?;
        fs::create_dir(temp.path().join("incoming"))?;
        fs::create_dir(temp.path().join("old"))?;
        Ok(Self {
            temp,
            base: destination.into(),
            directory,
            parents: HashMap::new(),
            moves: Vec::new(),
            attributes: Vec::new(),
        })
    }

    pub fn path(&mut self, name: &Path, dir: bool) -> Result<PathBuf> {
        let from = self.temp.path().join("incoming").join(name);
        let parent = name
            .parent()
            .ok_or_else(|| Error::bad("missing archive parent"))?;
        let leaf = name
            .file_name()
            .ok_or_else(|| Error::bad("missing archive file name"))?;
        let to = if parent.as_os_str().is_empty() {
            Some(if self.directory {
                self.base.join(name)
            } else {
                self.base.clone()
            })
        } else {
            self.parents
                .get(parent)
                .ok_or_else(|| Error::bad("archive parent is not a directory"))?
                .as_ref()
                .map(|p| p.join(leaf))
        };
        let mut children = None;
        if let Some(to) = to {
            let old = existing(&to)?;
            if old.as_ref().is_some_and(|m| {
                m.is_symlink() || (!m.is_dir() && !m.is_file()) || m.is_dir() != dir
            }) || to == self.temp.path()
            {
                return Err(Error::conflict(format!(
                    "conflicting destination {}",
                    to.display()
                )));
            }
            if old.is_some() && dir {
                children = Some(to)
            } else {
                let backup = old.map(|_| {
                    self.temp
                        .path()
                        .join("old")
                        .join(self.moves.len().to_string())
                });
                self.moves.push(Move {
                    from: from.clone(),
                    to,
                    backup,
                })
            }
        }
        if dir {
            self.parents.insert(name.to_owned(), children);
        }
        Ok(from)
    }

    pub fn attributes(&mut self, path: PathBuf, time: FileTime, mode: u32) {
        self.attributes.push((path, time, mode));
    }

    pub fn commit(self) -> Result<()> {
        let incoming = self.temp.path().join("incoming");
        for (path, time, mode) in self.attributes.iter().rev() {
            if self
                .parents
                .get(path.strip_prefix(&incoming).unwrap())
                .is_some_and(Option::is_some)
            {
                continue;
            }
            // std::fs::set_times for directories postdates our Rust 1.95 MSRV.
            #[allow(deprecated)]
            filetime::set_file_mtime(path, *time)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(path, fs::Permissions::from_mode(*mode))?;
            }
            #[cfg(not(unix))]
            let _ = mode;
        }
        for (i, m) in self.moves.iter().enumerate() {
            if let Err(e) = m.apply() {
                let mut failed = false;
                for prior in self.moves[..i].iter().rev() {
                    failed |= prior.undo().is_err();
                }
                if failed || m.backup.as_ref().is_some_and(|p| p.exists()) {
                    let saved = self.temp.keep();
                    return Err(Error::internal(format!(
                        "failed to restore a destination. Recovery files in {}",
                        saved.display()
                    )));
                }
                return Err(e.into());
            }
        }
        Ok(())
    }
}

impl Move {
    fn apply(&self) -> io::Result<()> {
        if let Some(backup) = &self.backup {
            if !self.to.symlink_metadata()?.is_file() {
                return Err(io::Error::other("destination changed"));
            }
            fs::rename(&self.to, backup)?
        } else if self.to.try_exists()? || self.to.is_symlink() {
            return Err(io::Error::other("destination changed"));
        }
        if let Err(e) = fs::rename(&self.from, &self.to) {
            if let Some(backup) = &self.backup {
                fs::rename(backup, &self.to)?
            }
            return Err(e);
        }
        Ok(())
    }

    fn undo(&self) -> io::Result<()> {
        fs::rename(&self.to, &self.from)?;
        if let Some(backup) = &self.backup {
            fs::rename(backup, &self.to)?
        }
        Ok(())
    }
}

pub(super) fn symlink(name: &Path, output: &Path, target: &Path) -> Result<()> {
    let mut depth = name.components().count().saturating_sub(2);
    for c in target.components() {
        match c {
            Component::Normal(_) => depth += 1,
            Component::CurDir => (),
            Component::ParentDir if depth > 0 => depth -= 1,
            _ => return Err(Error::bad("symlink escapes its source tree")),
        }
    }
    if name.components().count() < 2 || target.as_os_str().is_empty() {
        return Err(Error::bad("invalid archive symlink"));
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, output)?;
    #[cfg(windows)]
    std::os::windows::fs::symlink_file(target, output)?;
    Ok(())
}
