//! File URLs travel from the CLI to one app. Their paths refer to the
//! server's filesystem. Never treat them as local launch or save targets.
use super::{Error, Link, Result};
use std::path::Path;

fn invalid() -> Error {
    Error::bad("expected a file:/// URL with an absolute UTF-8 path")
}

fn plain(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"-._~/:@!$&'()*+,;=".contains(&b)
}

fn encode(path: &Path) -> Result<String> {
    use std::fmt::Write;
    let name = path.to_str().ok_or_else(invalid)?;
    #[cfg(windows)]
    let name = {
        let path = name.strip_prefix(r"\\?\").unwrap_or(name);
        if !path.as_bytes().get(1).is_some_and(|b| *b == b':') {
            return Err(invalid());
        }
        format!("/{}", path.replace('\\', "/"))
    };
    let mut url = String::from("file://");
    for b in name.bytes() {
        if plain(b) {
            url.push(b as char)
        } else {
            write!(url, "%{b:02X}").unwrap()
        }
    }
    Ok(url)
}

impl Link {
    /// Explicit open arguments only. Relative paths resolve on the
    /// machine running the CLI. A file URL can name a server-only file.
    pub fn argument(input: &str, cwd: &Path) -> Result<Self> {
        if input.starts_with("file:") {
            return Self::from_file_url(input);
        }
        if !Path::new(input).is_absolute() && input.split('/').next().unwrap_or("").contains(':') {
            return Self::parse(input);
        }
        let path = cwd.join(input).canonicalize().map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                Error::missing("file does not exist")
            } else {
                Error::bad(format!("cannot resolve file: {e}"))
            }
        })?;
        if !path.is_file() {
            return Err(Error::bad("expected a regular file"));
        }
        Self::from_file_url(&encode(&path)?)
    }

    pub(super) fn from_file_url(url: &str) -> Result<Self> {
        let path = decode(url, 256)?;
        Ok(Self {
            url: url.into(),
            destination: url.into(),
            file: Some(path),
        })
    }

    /// A server-side source only. Use OpenLink::save with a destination
    /// the user explicitly chose on this device.
    pub fn file_source(&self) -> Option<&str> {
        self.file.as_deref()
    }
}

pub(in crate::rex::workspace) fn displayable(path: &str) -> bool {
    !path.chars().any(|c| {
        c.is_control()
            || matches!(
                c,
                '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
            )
    })
}

/// Decode a path without opening anything or choosing a filesystem.
pub(in crate::rex::workspace) fn decode(url: &str, limit: usize) -> Result<String> {
    let raw = url.strip_prefix("file://").ok_or_else(invalid)?;
    if !raw.starts_with('/') || url.len() > limit {
        return Err(invalid());
    }
    let mut bytes = raw.bytes();
    let mut decoded = Vec::with_capacity(raw.len());
    while let Some(b) = bytes.next() {
        if b == b'%' {
            let mut digit = || {
                let c = bytes.next().ok_or_else(invalid)? as char;
                c.to_digit(16).map(|n| n as u8).ok_or_else(invalid)
            };
            let value = digit()? * 16 + digit()?;
            if value == b'/' {
                return Err(invalid());
            }
            decoded.push(value);
        } else if plain(b) {
            decoded.push(b)
        } else {
            return Err(invalid());
        }
    }
    let path = String::from_utf8(decoded).map_err(|_| invalid())?;
    if path[1..].split('/').any(|s| matches!(s, "" | "." | ".."))
        || path.contains('\\')
        || !displayable(&path)
    {
        return Err(invalid());
    }
    Ok(path)
}
