//! Local discovery for an independently installed Rex command. Only
//! publish the current process, once its primary socket has been bound.
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};

#[cfg(target_os = "macos")]
pub(super) fn bsd_info(pid: u32) -> Option<libc::proc_bsdinfo> {
    let mut info = std::mem::MaybeUninit::<libc::proc_bsdinfo>::zeroed();
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as i32;
    // SAFETY: the kernel gets the exact size of a writable proc_bsdinfo
    // and we use it only when it wrote the entire record.
    unsafe {
        let n = libc::proc_pidinfo(
            pid as i32,
            libc::PROC_PIDTBSDINFO,
            0,
            info.as_mut_ptr().cast(),
            size,
        );
        (n == size).then(|| info.assume_init())
    }
}

pub(crate) fn start_id(pid: u32) -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let info = bsd_info(pid)?;
        Some(format!(
            "{}.{:06}",
            info.pbi_start_tvsec, info.pbi_start_tvusec
        ))
    }
    #[cfg(target_os = "linux")]
    super::procfs::start_ticks(Path::new("/proc"), pid).map(|value| value.to_string())
}

/// A server registration lives exactly as long as its listener.
pub struct Registration {
    path: PathBuf,
    file: fs::File,
}

impl Registration {
    /// Never change permissions on another installation's directories,
    /// follow symlinks in its tree, or replace a pre-existing record.
    pub fn publish(root: &Path, endpoint: &str, instance: &str) -> io::Result<Self> {
        let pid = std::process::id();
        let start =
            start_id(pid).ok_or_else(|| io::Error::other("process start time not available"))?;
        let bytes = serde_json::to_vec(&serde_json::json!({
            "endpoint":endpoint,"pid":pid,"instance_id":instance,"start_id":start,
        }))?;
        let mut dir = root.to_owned();
        let hash = format!("{:x}", Sha256::digest(endpoint.as_bytes()));
        for part in ["", "rex", "servers", &hash] {
            if !part.is_empty() {
                dir.push(part);
                match fs::DirBuilder::new().mode(0o700).create(&dir) {
                    Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
                    _ => (),
                }
            }
            let meta = fs::symlink_metadata(&dir)?;
            if !dir.is_absolute()
                || !meta.is_dir()
                || meta.uid() != unsafe { libc::getuid() }
                || meta.mode() & 0o022 != 0
            {
                return Err(io::Error::from(io::ErrorKind::PermissionDenied));
            }
        }
        let path = dir.join("runtime.json");
        let mut file = tempfile::NamedTempFile::new_in(&dir)?;
        file.write_all(&bytes)?;
        let file = file.persist_noclobber(&path)?;
        Ok(Self { path, file })
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        if let Ok(record) = self.file.metadata()
            && fs::symlink_metadata(&self.path)
                .is_ok_and(|m| (m.dev(), m.ino()) == (record.dev(), record.ino()))
        {
            let _ = fs::remove_file(&self.path);
        }
    }
}
