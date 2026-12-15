//! Read the listening sockets of the selected terminal's own processes.
//! No connection attempts, network probes, PATH lookup or shell commands.
use super::terminal::process::describe;
use crate::protocol::{NodeInfo, NodeState};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    net::IpAddr,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct Listener {
    pub port: u16,
    pub address: IpAddr,
    pub pid: u32,
}

/// Decode numeric lsof fields. Reject established connections, named
/// services, stray process records and anything outside the PTY job.
pub fn listeners(fields: &str, pids: &[u32]) -> BTreeSet<Listener> {
    let mut result = BTreeSet::new();
    let mut owner = None;
    let mut family = "";
    for field in fields.lines().filter(|line| !line.is_empty()) {
        if let Some(s) = field.strip_prefix('p') {
            owner = s.parse::<u32>().ok().filter(|p| pids.contains(p));
            family = "";
        } else if let Some(s) = field.strip_prefix('t') {
            family = s;
        } else if let Some(pid) = owner
            && let Some((address, number)) =
                field.strip_prefix('n').and_then(|s| s.rsplit_once(':'))
            && let Ok(port) = number.parse::<u16>()
            && port != 0
        {
            let host = match (address, family) {
                ("*", "IPv4") => "0.0.0.0",
                ("*", "IPv6") => "::",
                _ => address
                    .strip_prefix('[')
                    .and_then(|s| s.strip_suffix(']'))
                    .unwrap_or(address),
            };
            if let Ok(address) = host.parse() {
                result.insert(Listener { pid, port, address });
            }
        }
    }
    result
}

#[derive(Default, Clone, Debug)]
pub(super) struct Report {
    seen: BTreeMap<Listener, String>,
    cache: Option<(Instant, Value)>,
}

impl Report {
    pub async fn refresh(&mut self, info: NodeInfo) -> Value {
        if info.state == NodeState::Exited || !info.pty || info.pid.is_none() {
            return empty("unsupported");
        }
        if let Some((at, last)) = &self.cache
            && at.elapsed() < Duration::from_millis(500)
        {
            return last.clone();
        }
        let value = match tokio::time::timeout(Duration::from_millis(400), self.query(info)).await {
            Ok(Some(value)) => value,
            Ok(None) => empty("unsupported"),
            Err(_) => empty("partial"),
        };
        self.cache = Some((Instant::now(), value.clone()));
        value
    }

    async fn query(&mut self, info: NodeInfo) -> Option<Value> {
        let (mut found, partial) = platform::read(&info).await?;
        let truncated = found.len() > 256;
        while found.len() > 256 {
            found.pop_last();
        }
        let owners = found.iter().map(|l| l.pid).collect::<BTreeSet<_>>();
        let processes = tokio::task::spawn_blocking(move || {
            owners
                .into_iter()
                .map(|pid| describe(&info, pid))
                .collect::<Vec<_>>()
        })
        .await
        .ok()?;
        self.seen.retain(|k, _| found.contains(k));
        let ports:Vec<_>=found.into_iter().map(|l|{
            let first=self.seen.entry(l).or_insert_with(super::host::now);
            json!({"port":l.port,"address":l.address,"protocol":"tcp","pid":l.pid,"first_seen_at":first})
        }).collect();
        let mut report =
            json!({"status":if partial{"partial"}else{"ok"},"ports":ports,"processes":processes});
        if truncated {
            report["truncated"] = json!(true)
        }
        Some(report)
    }
}

fn empty(status: &str) -> Value {
    json!({"status":status,"ports":[],"processes":[]})
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
mod platform {
    use super::{BTreeSet, Listener, NodeInfo, listeners};
    #[cfg(target_os = "macos")]
    use std::io;
    use std::{path::Path, process::Stdio};
    use tokio::io::AsyncReadExt;

    // Check the kernel's session ID on each PID, even when it came from
    // a trusted daemon. A background process can detach with setsid().
    fn belongs(pid: u32, leader: u32) -> bool {
        // SAFETY: getsid reads the session ID of a positive kernel pid.
        pid > 1 && pid <= i32::MAX as u32 && unsafe { libc::getsid(pid as i32) } == leader as i32
    }

    #[cfg(target_os = "macos")]
    fn children(pid: u32) -> io::Result<Vec<u32>> {
        let mut ids = [0u32; 65];
        // SAFETY: ids is initialized and the buffer size is in bytes.
        let n = unsafe {
            libc::proc_listchildpids(
                pid as i32,
                ids.as_mut_ptr().cast(),
                std::mem::size_of_val(&ids) as i32,
            )
        };
        if n < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(ids.into_iter().filter(|id| *id != 0).collect())
    }

    fn job(leader: u32, foreground: Option<u32>) -> Option<(Vec<u32>, bool)> {
        if !belongs(leader, leader) {
            return None;
        }
        let mut ids = vec![leader];
        if let Some(pid) = foreground
            && pid != leader
            && belongs(pid, leader)
        {
            ids.push(pid)
        }
        let mut partial = false;
        let mut i = 0;
        while i < ids.len() {
            let pid = ids[i];
            i += 1;
            #[cfg(target_os = "macos")]
            let next = children(pid);
            #[cfg(target_os = "linux")]
            let next = crate::rex::procfs::children(Path::new("/proc"), pid);
            let Ok(children) = next else {
                partial = true;
                continue;
            };
            for child in children {
                if ids.len() >= 64 {
                    return Some((ids, true));
                }
                if !ids.contains(&child) && belongs(child, leader) {
                    ids.push(child)
                }
            }
        }
        Some((ids, partial))
    }

    // A plain shell typically has no sockets. Avoid launching a subprocess
    // for these jobs. Unknown or truncated descriptor tables still get
    // checked by lsof.
    #[cfg(target_os = "macos")]
    fn may_have_sockets(pid: u32) -> bool {
        let mut fds = [libc::proc_fdinfo {
            proc_fd: 0,
            proc_fdtype: 0,
        }; 128];
        let bytes = std::mem::size_of_val(&fds) as i32;
        // SAFETY: the byte count is the size of the initialized array.
        let n = unsafe {
            libc::proc_pidinfo(
                pid as i32,
                libc::PROC_PIDLISTFDS,
                0,
                fds.as_mut_ptr().cast(),
                bytes,
            )
        };
        n <= 0
            || n >= bytes
            || fds
                .iter()
                .any(|fd| fd.proc_fdtype == libc::PROX_FDTYPE_SOCKET as u32)
    }

    pub(super) async fn read(info: &NodeInfo) -> Option<(BTreeSet<Listener>, bool)> {
        let leader = info.pid?;
        let fg = info.foreground_pid;
        let (ids, partial) = tokio::task::spawn_blocking(move || {
            let (mut ids, partial) = job(leader, fg)?;
            #[cfg(target_os = "macos")]
            ids.retain(|pid| may_have_sockets(*pid));
            #[cfg(target_os = "linux")]
            ids.retain(|pid| crate::rex::procfs::may_have_sockets(Path::new("/proc"), *pid));
            Some((ids, partial))
        })
        .await
        .ok()??;
        if ids.is_empty() {
            return Some((BTreeSet::new(), partial));
        }
        let tool = ["/usr/sbin/lsof", "/usr/bin/lsof"]
            .into_iter()
            .find(|s| Path::new(s).is_file())?;
        let names = ids.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
        let mut proc = tokio::process::Command::new(tool)
            .env_clear()
            .args(["-nP", "-a", "-p", &names, "-iTCP", "-sTCP:LISTEN", "-Fptn"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .ok()?;
        let mut text = String::new();
        const LIMIT: u64 = 64 * 1024;
        proc.stdout
            .take()?
            .take(LIMIT)
            .read_to_string(&mut text)
            .await
            .ok()?;
        let full = text.len() as u64 == LIMIT;
        if !full {
            let exit = proc.wait().await.ok()?;
            if !matches!(exit.code(), Some(0 | 1)) {
                return None;
            }
        }
        let mut found = listeners(&text, &ids);
        found.retain(|l| belongs(l.pid, leader));
        Some((found, partial || full))
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod platform {
    use super::{BTreeSet, Listener, NodeInfo};
    pub(super) async fn read(_: &NodeInfo) -> Option<(BTreeSet<Listener>, bool)> {
        None
    }
}
