//! Process evidence for a resume decision. A token authenticates the
//! reporting pane. It does not identify the executable or its ancestors.
use crate::node::process;
use crate::protocol::NodeInfo;
use std::path::{Path, PathBuf};

pub(super) struct Foreground {
    pub pid: u32,
    pub argv: Vec<String>,
    pub file: PathBuf,
    pub cwd: PathBuf,
    pub wrapped: bool,
    pub search: Option<Vec<PathBuf>>,
}

pub(super) fn allowed() -> bool {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    // SAFETY: these calls only return the current process's user IDs.
    unsafe {
        libc::geteuid() != 0 && libc::getuid() == libc::geteuid()
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    false
}

fn executable(pid: u32) -> Option<PathBuf> {
    let (file, uid) = crate::rex::terminal::process::executable(pid);
    let (file, uid) = (file?, uid?);
    #[cfg(unix)]
    // SAFETY: geteuid only reports the current effective user.
    if uid != unsafe { libc::geteuid() } {
        return None;
    }
    #[cfg(not(unix))]
    let _ = uid;
    file.canonicalize().ok()
}

// Read only the launch search path. Never copy the rest of a terminal's
// environment into records, diagnostics, snapshots or messages.
fn search_path(pid: u32) -> Option<Vec<PathBuf>> {
    #[cfg(target_os = "macos")]
    let bytes = process::arguments(pid)?;
    #[cfg(target_os = "macos")]
    let env = process::procargs_environment(&bytes)?;
    #[cfg(target_os = "linux")]
    let bytes = {
        use std::io::Read;
        let mut bytes = Vec::new();
        std::fs::File::open(format!("/proc/{pid}/environ"))
            .ok()?
            .take(2 * 1024 * 1024)
            .read_to_end(&mut bytes)
            .ok()?;
        bytes
    };
    #[cfg(target_os = "linux")]
    let env = bytes.as_slice();
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        use std::os::unix::ffi::OsStrExt;
        let path = env
            .split(|b| *b == 0)
            .find_map(|s| s.strip_prefix(b"PATH="))?;
        Some(
            std::env::split_paths(std::ffi::OsStr::from_bytes(path))
                .filter(|p| p.is_absolute())
                .collect(),
        )
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = pid;
        None
    }
}

pub(super) fn posix_shell(shell: &str) -> bool {
    matches!(
        Path::new(shell).file_name().and_then(|n| n.to_str()),
        Some("bash" | "sh" | "zsh" | "dash" | "ash" | "ksh" | "mksh" | "oksh" | "pdksh" | "yash")
    )
}

// Stop at the PTY child. Restarting a program underneath a different
// wrapper could omit a sandbox, privilege boundary or environment.
fn lineage(pid: u32, root: u32, program: &Path) -> Option<()> {
    for pid in crate::rex::terminal::process::ancestors(pid, root)? {
        let ancestor = executable(pid)?;
        let is_shell = (posix_shell(ancestor.to_str()?) || ancestor.ends_with("fish"))
            && ancestor.parent().is_some_and(|dir| {
                [
                    "/bin",
                    "/usr/bin",
                    "/usr/local/bin",
                    "/opt/homebrew/bin",
                    "/run/current-system/sw/bin",
                ]
                .iter()
                .any(|p| dir == Path::new(p))
                    || dir.starts_with("/nix/store")
                    || dir.starts_with("/opt/homebrew/Cellar")
            });
        if ancestor != program && !is_shell {
            return None;
        }
    }
    Some(())
}

impl Foreground {
    pub fn inspect(info: &NodeInfo) -> Option<Self> {
        if !allowed() || !info.pty {
            return None;
        }
        let pid = info.foreground_pid.or(info.pid)?;
        let actual = executable(pid)?;
        let wrapped = lineage(pid, info.pid?, &actual).is_none();
        let mut argv = process::identity(pid).argv;
        let search = search_path(pid);
        let cwd = PathBuf::from(process::cwd_of(pid)?);
        if !cwd.is_absolute() || argv.is_empty() {
            return None;
        }
        let file = if process::is_runtime(actual.file_name()?.to_str()?)
            && argv.get(1).is_some_and(|s| Path::new(s).is_absolute())
        {
            // A launcher such as node passes an absolute script name.
            let script = Path::new(&argv[1]).canonicalize().ok()?;
            argv.remove(0);
            script
        } else {
            actual.clone()
        };
        if executable(pid)? != actual {
            return None;
        }
        Some(Self {
            pid,
            argv,
            file,
            cwd,
            wrapped,
            search,
        })
    }
}
