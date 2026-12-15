//! The CLI and server use the same tar sender and receiver. Only a
//! complete, validated stream can promote staged data to its destination.
mod access;
mod archive;
mod commit;
mod service;
mod transport;
use super::{Error, Result};
pub(super) use access::check as check_access;
pub use archive::{Destination, Inputs};
use serde::{Deserialize, Serialize};
pub(super) use service::{Storage, action, serve};
use std::path::{Component, Path, PathBuf};
pub(super) use transport::{Transfer, exchange};

pub const PROTOCOL: &str = "rex.data.bytes.v1";
pub const CREATOR: &str = "com.superlogical.fs";
pub const FLAVOR: &str = "com.superlogical.fs.fs";

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    pub roots: u64,
    pub entries: u64,
    pub size: u64,
}

impl Counts {
    pub fn validate(self) -> Result<Self> {
        if self.roots == 0
            || self.entries < self.roots
            || self.entries > 100_000
            || self.size > 1 << 40
        {
            return Err(Error::bad("invalid or excessive transfer size"));
        }
        Ok(self)
    }

    fn account(&mut self, name: &Path, size: u64) -> Result<()> {
        self.entries += 1;
        self.roots += u64::from(name.components().count() == 1);
        self.size = self
            .size
            .checked_add(size)
            .ok_or_else(|| Error::bad("file size overflow"))?;
        self.validate().map(drop)
    }
}

pub fn path(base: &Path, home: &Path, s: &str) -> Result<PathBuf> {
    if s.contains('\0') {
        return Err(Error::bad("invalid file path"));
    }
    if s == "~" {
        return Ok(home.to_owned());
    }
    if let Some(relative) = s.strip_prefix("~/") {
        return Ok(home.join(relative));
    }
    #[cfg(windows)]
    let s = if s.starts_with('/') && s.as_bytes().get(2) == Some(&b':') {
        &s[1..]
    } else {
        s
    };
    Ok(if s.is_empty() {
        base.to_owned()
    } else {
        base.join(s)
    })
}

fn check_entry(path: &Path) -> Result<()> {
    let raw = path
        .to_str()
        .ok_or_else(|| Error::bad("non-UTF-8 file name"))?;
    if raw.is_empty()
        || raw.len() > 4096
        || raw.contains(['\\', '\0', ':'])
        || path.components().count() > 128
        || !path.components().all(|c| matches!(c, Component::Normal(_)))
    {
        return Err(Error::bad("invalid archive path"));
    }
    Ok(())
}

pub(super) fn definitions(terminal: bool) -> Vec<serde_json::Value> {
    use serde_json::json;
    let creator = if terminal { super::CREATOR } else { CREATOR };
    ["download_begin","upload_begin"].into_iter().map(|name|{
        let keys=match (terminal,name) {
            (false,"download_begin")=>"ref paths recursive?",
            (false,_)=>"ref path? roots entries size",
            (true,"download_begin")=>"ref path if_none_match?",
            (true,_)=>"ref name size batch? index? count?",
        };
        let reply=match (terminal,name) {
            (false,"download_begin") => "fs.download_begin",
            (false,_) => "fs.upload_begin",
            _ => name,
        };
        json!({"name":name,"description":if name=="upload_begin"{"Prepare a file upload."}else{"Prepare a file download."},
            "invoke":{"method":format!("{creator}.{name}")},"args_schema":super::help::schema(name,keys),"output_schema":super::help::output(reply)})
    }).collect()
}

pub(super) fn describe(api: &mut serde_json::Value, terminal: bool) {
    for method in definitions(terminal) {
        let name = method["name"].as_str().unwrap();
        api["methods"][name] = serde_json::json!({
            "description":method["description"],
            "input_schema":method["args_schema"],
            "output_schema":method["output_schema"]
        });
    }
}
