//! The session's log file: what the session's daemon logs, slow steps of its attached TUIs and
//! panics of every mpx process for the session, in one line format. Several processes append to
//! it, so each append checks its size and starts a new file past `MAX_LOG_BYTES`.
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use tracing::Level;
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::fmt::format::Writer;
use tracing_subscriber::fmt::time::{FormatTime, SystemTime};

/// Size past which the log is moved to `daemon.log.1` (replacing the one before) and restarted.
pub const MAX_LOG_BYTES: u64 = 10 * 1024 * 1024;

/// The log file in a session's state directory.
pub fn log_path(state_dir: &Path) -> PathBuf {
    state_dir.join("daemon.log")
}

/// The log file when the config's `logging` is `enabled`, else none.
pub fn enabled_log_path(enabled: bool, state_dir: &Path) -> Option<PathBuf> {
    enabled.then(|| log_path(state_dir))
}

/// Where a full log is moved: `daemon.log.1` beside it.
pub fn rotated_path(log: &Path) -> PathBuf {
    let mut name = log.as_os_str().to_owned();
    name.push(".1");
    PathBuf::from(name)
}

/// Moves `log` to `rotated_path(log)` when it holds `max` bytes or more. Returns whether it did.
/// A log another process just moved is not an error.
pub fn rotate_if_full(log: &Path, max: u64) -> io::Result<bool> {
    let len = match std::fs::metadata(log) {
        Ok(meta) => meta.len(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    if len < max {
        return Ok(false);
    }
    match std::fs::rename(log, rotated_path(log)) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

/// One log line as the daemon's own logger writes it: time, level, target, then `message`.
pub fn format_line(level: Level, target: &str, message: &str) -> io::Result<String> {
    let mut stamp = String::new();
    SystemTime
        .format_time(&mut Writer::new(&mut stamp))
        .map_err(io::Error::other)?;
    Ok(format!("{stamp} {level:>5} {target}: {message}\n"))
}

/// A session's log file.
#[derive(Debug, Clone)]
pub struct SessionLog {
    path: PathBuf,
    max_bytes: u64,
}

impl SessionLog {
    pub fn new(path: PathBuf) -> Self {
        Self::with_max_bytes(path, MAX_LOG_BYTES)
    }

    /// A log that rotates at `max_bytes` instead of `MAX_LOG_BYTES`.
    pub fn with_max_bytes(path: PathBuf, max_bytes: u64) -> Self {
        Self { path, max_bytes }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Appends `message` as one line from `target` at `level`.
    pub fn append(&self, level: Level, target: &str, message: &str) -> io::Result<()> {
        self.append_bytes(format_line(level, target, message)?.as_bytes())
    }

    /// Appends `bytes`, already formatted, in one write.
    pub fn append_bytes(&self, bytes: &[u8]) -> io::Result<()> {
        rotate_if_full(&self.path, self.max_bytes)?;
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?
            .write_all(bytes)
    }
}

/// One `tracing` event on its way to the log: collected, then appended in one write when the
/// formatter is done with it.
pub struct Entry<'a> {
    log: &'a SessionLog,
    buf: Vec<u8>,
}

impl Write for Entry<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.buf.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for Entry<'_> {
    fn drop(&mut self) {
        if !self.buf.is_empty() {
            let _ = self.log.append_bytes(&self.buf);
        }
    }
}

impl<'a> MakeWriter<'a> for SessionLog {
    type Writer = Entry<'a>;

    fn make_writer(&'a self) -> Entry<'a> {
        Entry {
            log: self,
            buf: Vec::new(),
        }
    }
}
