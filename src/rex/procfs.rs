//! Linux process metadata relative to a supplied procfs mount. Keep reads
//! bounded, including when a process is disappearing during a status check.
use std::io::{self, Read};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// Resolve the executable and the owner of the process directory. An
/// account may be allowed to see either one independently.
pub fn executable(root: &Path, pid: u32) -> (Option<PathBuf>, Option<u32>) {
    let dir = root.join(pid.to_string());
    (
        std::fs::read_link(dir.join("exe")).ok(),
        dir.metadata().ok().map(|m| m.uid()),
    )
}

/// Return one extra child so the caller can flag a truncated 64-process job.
pub fn children(root: &Path, pid: u32) -> io::Result<Vec<u32>> {
    let mut text = String::new();
    let file = std::fs::File::open(root.join(format!("{pid}/task/{pid}/children")))?;
    file.take(1024).read_to_string(&mut text)?;
    Ok(text
        .split_ascii_whitespace()
        .filter_map(|s| s.parse().ok())
        .take(65)
        .collect())
}

/// Skip the external query only when we know all descriptors are non-sockets.
/// Truncation, missing permissions or a race closing a descriptor are unknown.
pub fn may_have_sockets(root: &Path, pid: u32) -> bool {
    let Ok(mut fds) = std::fs::read_dir(root.join(format!("{pid}/fd"))) else {
        return true;
    };
    fds.by_ref().take(128).any(|entry| {
        entry
            .and_then(|e| std::fs::read_link(e.path()))
            .map_or(true, |target| {
                target
                    .as_os_str()
                    .as_encoded_bytes()
                    .starts_with(b"socket:[")
            })
    }) || fds.next().is_some()
}

/// Field 22 of /proc/<pid>/stat is the process start in clock ticks.
/// The name in parentheses can contain spaces, closing parentheses or
/// non-UTF-8 bytes, so find its final delimiter before counting fields.
pub fn start_ticks(root: &Path, pid: u32) -> Option<u64> {
    stat(root, pid, 19)
}

pub fn parent(root: &Path, pid: u32) -> Option<u32> {
    u32::try_from(stat(root, pid, 1)?).ok()
}

fn stat(root: &Path, pid: u32, field: usize) -> Option<u64> {
    let mut data = Vec::new();
    std::fs::File::open(root.join(pid.to_string()).join("stat"))
        .ok()?
        .take(4096)
        .read_to_end(&mut data)
        .ok()?;
    let end = data.iter().rposition(|&b| b == b')')?;
    let ticks = data[end + 1..]
        .split(u8::is_ascii_whitespace)
        .filter(|s| !s.is_empty())
        .nth(field)?;
    std::str::from_utf8(ticks).ok()?.parse().ok()
}
