//! Only manage our own include and guard. Never follow a symlink when
//! replacing a user's config, or normalize unrelated whitespace or options.
use super::{Error, Result};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

pub(super) const COMMENT: &str = "# Added by mpx terminfo setup. Remove with mpx terminfo remove.";
const LIMIT: u64 = 1024 * 1024;

pub(super) fn read(path: &Path) -> Result<Option<String>> {
    let meta = match path.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        other => other?,
    };
    if !meta.is_file() || meta.len() > LIMIT {
        return Err(Error::bad(format!(
            "expected a regular file under 1 MiB at {}",
            path.display()
        )));
    }
    let mut text = String::new();
    fs::File::open(path)?
        .take(LIMIT + 1)
        .read_to_string(&mut text)?;
    if text.len() as u64 > LIMIT {
        return Err(Error::bad("configuration is too large"));
    }
    Ok(Some(text))
}

fn parent(path: &Path, public: bool) -> Result<&Path> {
    let dir = path
        .parent()
        .filter(|d| d.is_absolute())
        .ok_or_else(|| Error::bad("expected an absolute path"))?;
    if dir.is_symlink() {
        return Err(Error::bad(format!(
            "refusing symlinked directory {}",
            dir.display()
        )));
    }
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(if public { 0o755 } else { 0o700 });
    }
    #[cfg(not(unix))]
    let _ = public;
    builder.create(dir)?;
    Ok(dir)
}

/// Write the compiler's *output* atomically. tic runs in a private
/// temporary directory and never receives the real output path.
pub(super) fn install(path: &Path, bytes: &[u8], public: bool) -> Result<()> {
    if path
        .parent()
        .and_then(Path::parent)
        .is_some_and(Path::is_symlink)
        || path.is_symlink()
    {
        return Err(Error::bad("refusing a symlink in the terminfo directory"));
    }
    let mut f = tempfile::NamedTempFile::new_in(parent(path, public)?)?;
    f.write_all(bytes)?;
    #[cfg(unix)]
    if public {
        use std::os::unix::fs::PermissionsExt;
        f.as_file()
            .set_permissions(fs::Permissions::from_mode(0o644))?;
    }
    f.persist_noclobber(path).map_err(|e| e.error)?;
    Ok(())
}

pub(super) fn change(path: &Path, previous: Option<&str>, next: Option<&str>) -> Result<()> {
    if previous == next {
        return Ok(());
    }
    let dir = parent(path, false)?;
    let staged = next
        .map(|s| -> Result<_> {
            let mut f = tempfile::NamedTempFile::new_in(dir)?;
            f.write_all(s.as_bytes())?;
            Ok(f)
        })
        .transpose()?;
    if read(path)?.as_deref() != previous {
        return Err(Error::conflict(format!(
            "{} changed during setup",
            path.display()
        )));
    }
    if let Some(f) = staged {
        if previous.is_some() {
            f.persist(path).map_err(|e| e.error)?;
        } else {
            f.persist_noclobber(path).map_err(|e| e.error)?;
        }
    } else {
        fs::remove_file(path)?;
    }
    Ok(())
}

pub(super) fn include(guard: &Path) -> Result<String> {
    let path = guard
        .to_str()
        .filter(|p| {
            guard.is_absolute()
                && !p
                    .chars()
                    .any(|c| c.is_control() || "\"\\$%*?[]".contains(c))
        })
        .ok_or_else(|| {
            Error::bad("configuration directory cannot be expressed as an SSH Include")
        })?;
    Ok(format!("Include \"{path}\""))
}

pub(super) fn guard(hosts: &[String]) -> String {
    let mut pattern = "*".to_owned();
    for name in hosts {
        pattern.push_str(",!");
        pattern.push_str(name)
    }
    format!(
        "# Managed by mpx terminfo setup\nMatch host {pattern} exec \"test x\\\"$TERM\\\" = xxterm-rex\"\n    SetEnv TERM=xterm-256color\nMatch all\n"
    )
}

/// Search only known directory layouts, accepting the two ncurses magic
/// values. A stale zero-length entry must not change a child's TERM.
pub(super) fn find(dir: &Path) -> Option<PathBuf> {
    ["x", "78"]
        .iter()
        .map(|sub| dir.join(sub).join("xterm-rex"))
        .find(|path| {
            let mut b = [0; 2];
            path.is_file()
                && fs::File::open(path)
                    .and_then(|mut f| f.read_exact(&mut b))
                    .is_ok()
                && matches!(u16::from_le_bytes(b), 0x11a | 0x21e)
        })
}
