//! Small device-local JSON files. Invalid or incomplete preferences should
//! never prevent opening a workspace, even after an interrupted write.
use serde::{Serialize, de::DeserializeOwned};
use std::{fs, io, path::Path};

pub fn read<T: DeserializeOwned>(path: &Path) -> Option<T> {
    read_limit(path, 4096)
}

pub fn read_limit<T: DeserializeOwned>(path: &Path, limit: u64) -> Option<T> {
    let meta = path.symlink_metadata().ok()?;
    if !meta.is_file() || meta.len() > limit {
        return None;
    }
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

pub fn save(path: &Path, value: &impl Serialize) -> io::Result<()> {
    let dir = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(dir)?;
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer(&mut file, value)?;
    file.persist(path)?;
    Ok(())
}
