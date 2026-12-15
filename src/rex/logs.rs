//! Local server lifecycle diagnostics. No shell output, request bodies,
//! command lines, remote errors or credentials belong in this log.
use super::{Error, Result, cli::Args, host::now};
use crate::store;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions, TryLockError},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    time::Duration,
};

pub(super) fn path(state: &Path, endpoint: &str) -> PathBuf {
    let hash = Sha256::digest(endpoint.as_bytes());
    state.join("servers").join(format!("{hash:x}.log"))
}

fn open(path: &Path, write: bool) -> Result<File> {
    match fs::symlink_metadata(path) {
        Ok(m) if !m.is_file() => return Err(Error::bad("server log must be a regular file")),
        Ok(m) => store::check_private_file(path, &m)?,
        Err(e) if write && e.kind() == io::ErrorKind::NotFound => (),
        Err(e) => {
            return Err(Error::internal(format!(
                "opening detached server log {}: {e}",
                path.display()
            )));
        }
    }
    let mut opts = OpenOptions::new();
    opts.read(true).append(write).create(write);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = opts.open(path)?;
    let metadata = file.metadata()?;
    store::check_private_file(path, &metadata)?;
    if !metadata.is_file() {
        return Err(Error::bad("invalid server log"));
    }
    Ok(file)
}

fn max_bytes(raw: &str) -> Result<u64> {
    let raw = raw.trim();
    let end = raw.bytes().take_while(u8::is_ascii_digit).count();
    let factor = match raw[end..].trim().to_ascii_lowercase().as_str() {
        "" | "b" => 1,
        "ki" | "kib" => 1024,
        "mi" | "mib" => 1024 * 1024,
        "gi" | "gib" => 1024 * 1024 * 1024,
        "k" | "kb" => 1000,
        "m" | "mb" => 1_000_000,
        "g" | "gb" => 1_000_000_000,
        _ => return Err(Error::bad("invalid log size unit")),
    };
    raw[..end]
        .parse::<u64>()
        .ok()
        .and_then(|n| n.checked_mul(factor))
        .ok_or_else(|| Error::bad("invalid --log-max-size"))
}

pub(super) struct Log {
    path: Option<PathBuf>,
    max: u64,
    json: bool,
    level: tracing::Level,
    // Followers watch this lock instead of making a stream of connections,
    // which would keep an idle server alive. The log itself can be rotated.
    _lock: Option<File>,
}

impl Log {
    pub fn new(a: &Args, state: &Path, endpoint: &str) -> Result<Self> {
        let json = match a.get("log-format").unwrap_or("text") {
            "text" => false,
            "json" => true,
            _ => return Err(Error::bad("expected --log-format text or json")),
        };
        let level =
            match a
                .get("log-level")
                .unwrap_or(if a.flag("verbose") { "debug" } else { "info" })
            {
                "debug" => tracing::Level::DEBUG,
                "info" => tracing::Level::INFO,
                "warn" => tracing::Level::WARN,
                "error" => tracing::Level::ERROR,
                _ => {
                    return Err(Error::bad(
                        "expected --log-level debug, info, warn or error",
                    ));
                }
            };
        let max = max_bytes(a.get("log-max-size").unwrap_or("50MiB"))?;
        let path = a.flag("detached-log").then(|| path(state, endpoint));
        Ok(Self {
            path,
            max,
            json,
            level,
            _lock: None,
        })
    }

    pub fn start(&mut self) -> Result<()> {
        if let Some(path) = &self.path {
            let parent = path.parent().unwrap();
            if parent.is_symlink() {
                return Err(Error::bad("refusing linked server log directory"));
            }
            store::create_private_dir(parent)?;
            let lock = open(&path.with_extension("lock"), true)?;
            lock.try_lock()
                .map_err(|_| Error::conflict("server log already in use"))?;
            self._lock = Some(lock);
            open(path, true)?;
        }
        self.write(tracing::Level::INFO, "server starting")?;
        Ok(())
    }

    pub fn filename(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn event(&self, level: tracing::Level, message: &'static str) {
        // A rotated log or a full disk cannot stop running PTYs.
        let _ = self.write(level, message);
    }

    fn write(&self, level: tracing::Level, message: &'static str) -> Result<()> {
        if level > self.level {
            return Ok(());
        }
        let level = level.as_str().to_ascii_lowercase();
        let pid = std::process::id();
        let mut line = if self.json {
            serde_json::json!({"time":now(),"level":level,"msg":message,"command":"rex server run","pid":pid}).to_string()
        } else {
            format!("{} {level} {message} pid={pid}", now())
        };
        line.push('\n');
        if let Some(path) = &self.path {
            let mut file = open(path, true)?;
            if self.max > 0 && file.metadata()?.len().saturating_add(line.len() as u64) > self.max {
                file.set_len(0)?;
            }
            file.write_all(line.as_bytes())?;
        } else {
            io::stderr().write_all(line.as_bytes())?;
        }
        Ok(())
    }
}

/// Find the tail without reading a multi-gigabyte file into memory.
fn tail(file: &mut File, len: u64, mut lines: usize) -> Result<u64> {
    let mut end = len;
    let mut buf = [0; 8192];
    while end != 0 {
        let start = end.saturating_sub(buf.len() as u64);
        let bytes = &mut buf[..(end - start) as usize];
        file.seek(SeekFrom::Start(start))?;
        file.read_exact(bytes)?;
        for i in (0..bytes.len()).rev() {
            let next = start + i as u64 + 1;
            if bytes[i] == b'\n' && next < len {
                lines -= 1;
                if lines == 0 {
                    return Ok(next);
                }
            }
        }
        end = start;
    }
    Ok(0)
}

pub(super) async fn show(a: &Args, path: &Path) -> Result<i32> {
    if a.flag("all") && a.get("lines").is_some() {
        return Err(Error::bad("choose either --all or --lines"));
    }
    let lines = a
        .get("lines")
        .unwrap_or("200")
        .parse::<usize>()
        .ok()
        .filter(|n| *n > 0)
        .ok_or_else(|| Error::bad("--lines must be greater than zero"))?;
    let mut file = open(path, false)?;
    let mut offset = if a.flag("all") {
        0
    } else {
        let len = file.metadata()?.len();
        tail(&mut file, len, lines)?
    };
    let mut lock = a
        .flag("follow")
        .then(|| open(&path.with_extension("lock"), false))
        .transpose()?;
    let mut stdout = io::stdout();
    loop {
        let running = if let Some(l) = &mut lock {
            match l.try_lock_shared() {
                Ok(()) => false,
                Err(TryLockError::WouldBlock) => true,
                Err(TryLockError::Error(e)) => return Err(e.into()),
            }
        } else {
            false
        };
        let len = file.metadata()?.len();
        if len < offset {
            offset = 0
        }
        file.seek(SeekFrom::Start(offset))?;
        offset += io::copy(&mut (&mut file).take(len - offset), &mut stdout)?;
        stdout.flush()?;
        if !running {
            return Ok(0);
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        match fs::symlink_metadata(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            result => {
                let meta = result?;
                #[cfg(unix)]
                let replaced = {
                    use std::os::unix::fs::MetadataExt;
                    meta.ino() != file.metadata()?.ino()
                };
                #[cfg(not(unix))]
                let replaced = meta.created().ok() != file.metadata()?.created().ok();
                if replaced {
                    file = open(path, false)?;
                    offset = 0;
                }
            }
        }
    }
}
