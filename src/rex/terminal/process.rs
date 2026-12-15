//! Process metadata for a single pane. Arguments after argv[0] may contain
//! secrets, so only report the program identity and its working directory.
use crate::node::process::{cwd_of, identity};
use crate::protocol::{NodeInfo, NodeState};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub(super) fn report(info: &NodeInfo, home: &Path) -> Value {
    let mut payload = json!({"last_exit":null,"home":home});
    if info.state == NodeState::Exited {
        payload["last_exit"] = json!({"exit_code":info.exit_code.unwrap_or(-1)});
        return payload;
    }
    let mut fg = foreground(info);
    if let Some(pid) = info.pid {
        payload["child"] = if fg["foreground"]["pid"] == pid {
            fg["foreground"].clone()
        } else if let Some(root) = fg["ancestors"].as_array().and_then(|v| v.last()) {
            root.clone()
        } else {
            describe(info, pid)
        };
    }
    if !fg["ancestors"].is_null() {
        payload["ancestors"] = fg["ancestors"].take();
    }
    payload["foreground"] = fg["foreground"].take();
    payload
}

pub(in crate::rex) fn describe(info: &NodeInfo, pid: u32) -> Value {
    let who = identity(pid);
    let argv0 = who.argv.first().unwrap_or(&info.command);
    let (path, uid) = executable(pid);
    let path = path.as_deref().unwrap_or_else(|| Path::new(argv0));
    let name = who
        .comm
        .as_deref()
        .or_else(|| path.file_name()?.to_str())
        .unwrap_or(&info.command);
    let cwd = cwd_of(pid).or_else(|| info.cwd.clone());
    let invoked = if Path::new(argv0).is_absolute() {
        Path::new(argv0)
    } else {
        path
    };
    let mut value = json!({"pid":pid,"name":name,"argv0":argv0,
        "path":path,"invoked_path":invoked,"cwd":cwd});
    if crate::node::process::is_runtime(name)
        && let Some(script) = who.argv.get(1).filter(|s| Path::new(s).is_absolute())
    {
        value["script"] = json!(script);
    }
    if let Some(uid) = uid {
        value["user_id"] = json!(uid);
        #[cfg(unix)]
        if let Some(name) = username(uid) {
            value["user"] = json!(name)
        }
    }
    value
}

#[cfg(unix)]
pub(in crate::rex) fn username(uid: u32) -> Option<String> {
    let mut buf = [0u8; 16384];
    let mut pw = std::mem::MaybeUninit::<libc::passwd>::uninit();
    let mut result = std::ptr::null_mut();
    // SAFETY: getpwuid_r returns null or fills pw and its strings in buf.
    // Both live until the username has been copied.
    unsafe {
        if libc::getpwuid_r(
            uid,
            pw.as_mut_ptr(),
            buf.as_mut_ptr().cast(),
            buf.len(),
            &mut result,
        ) != 0
            || result.is_null()
            || (*result).pw_name.is_null()
        {
            return None;
        }
        Some(
            std::ffi::CStr::from_ptr((*result).pw_name)
                .to_string_lossy()
                .into_owned(),
        )
    }
}

pub(in crate::rex) fn executable(pid: u32) -> (Option<PathBuf>, Option<u32>) {
    #[cfg(target_os = "linux")]
    {
        crate::rex::procfs::executable(Path::new("/proc"), pid)
    }
    #[cfg(target_os = "macos")]
    {
        let mut path = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
        // SAFETY: the buffer is valid for its full length. Only inspect it on success.
        unsafe {
            let n = libc::proc_pidpath(pid as i32, path.as_mut_ptr().cast(), path.len() as u32);
            let path = (n > 0)
                .then(|| {
                    std::ffi::CStr::from_bytes_until_nul(&path)
                        .ok()?
                        .to_str()
                        .ok()
                        .map(PathBuf::from)
                })
                .flatten();
            let uid = crate::rex::runtime::bsd_info(pid).map(|info| info.pbi_uid);
            (path, uid)
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = pid;
        (None, None)
    }
}

fn parent(pid: u32) -> Option<u32> {
    #[cfg(target_os = "macos")]
    {
        Some(crate::rex::runtime::bsd_info(pid)?.pbi_ppid)
    }
    #[cfg(target_os = "linux")]
    {
        crate::rex::procfs::parent(Path::new("/proc"), pid)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = pid;
        None
    }
}

/// Walk at most 16 processes. Never return a partial chain that might
/// include unrelated parents if the foreground process was reparented.
pub(in crate::rex) fn ancestors(mut pid: u32, root: u32) -> Option<Vec<u32>> {
    let mut path = Vec::new();
    while pid != root {
        pid = parent(pid)?;
        if pid < 2 || path.len() >= 16 || path.contains(&pid) {
            return None;
        }
        path.push(pid);
    }
    Some(path)
}

pub(in crate::rex) fn foreground(info: &NodeInfo) -> Value {
    let mut payload = json!({"foreground":null});
    if let Some(pid) = info.foreground_pid.or(info.pid) {
        payload["foreground"] = describe(info, pid);
        if let Some(root) = info.pid.filter(|root| *root != pid)
            && let Some(parents) = ancestors(pid, root)
        {
            payload["ancestors"] =
                Value::Array(parents.into_iter().map(|p| describe(info, p)).collect());
        }
    }
    payload
}
