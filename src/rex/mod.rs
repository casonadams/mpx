//! Rex control and data protocols over the user's local IPC transport.
//! A remote peer reaches the same endpoint via SSH stdio. No TCP listener.
mod actions;
pub mod bindings;
pub mod cli;
pub mod copy;
pub mod data;
mod directory;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod display;
mod edit;
mod events;
pub mod format;
pub mod help;
mod host;
pub mod hosts;
pub mod input;
mod layers;
pub mod layout;
mod logs;
mod monitor;
pub mod onboarding;
pub mod ownership;
mod peers;
mod persist;
pub mod ports;
#[cfg(unix)]
pub mod procfs;
pub mod program;
pub mod prompt;
pub mod remote;
pub mod resume;
mod rpc;
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub mod runtime;
pub mod script;
mod server;
mod session;
mod sessions;
pub mod snapshot;
mod stream;
pub mod targets;
mod terminal;
mod transfer;
pub mod tui;
mod undo;
pub mod workspace;
pub use host::{Limits, ServerOptions};
pub use rpc::build_info;
use serde::Serialize;
use serde_json::Value;
pub use server::serve;
use uuid::Uuid;

pub const REVISION: u64 = 31;
const DEFAULT_CELL: (u16, u16) = (8, 16);
pub const CONTROL: &str = "rex.control.v1";
pub const TERMINAL: &str = "rex.data.terminal.v1";
// Opt-in workspace stream. An empty binary message precedes a fresh
// checkpoint. A dropped stream always starts over with a new ticket.
const REFLOW: &str = "mpx.data.terminal.v1";
pub const CREATOR: &str = "com.superlogical.terminal";
pub const SHELL: &str = "com.superlogical.terminal.shell";
pub const MAX_MESSAGE: usize = 1 << 20;
type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, Serialize, thiserror::Error)]
#[error("{message}")]
pub struct Error {
    pub code: &'static str,
    pub status: u16,
    pub message: String,
}

impl Error {
    fn bad(message: impl Into<String>) -> Self {
        Self {
            code: "bad_request",
            status: 400,
            message: message.into(),
        }
    }
    fn missing(message: impl Into<String>) -> Self {
        Self {
            code: "not_found",
            status: 404,
            message: message.into(),
        }
    }
    fn conflict(message: impl Into<String>) -> Self {
        Self {
            code: "conflict",
            status: 409,
            message: message.into(),
        }
    }
    fn method(name: &str) -> Self {
        Self {
            code: "method_not_found",
            status: 404,
            message: format!("unknown method {name}"),
        }
    }
    fn internal(message: impl Into<String>) -> Self {
        Self {
            code: "internal",
            status: 500,
            message: message.into(),
        }
    }
}

impl From<String> for Error {
    fn from(message: String) -> Self {
        if message.contains("not found") {
            Self::missing(message)
        } else {
            Self::bad(message)
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::internal(e.to_string())
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Self::bad(e.to_string())
    }
}

fn id(kind: &str) -> String {
    format!("{kind}:{}", Uuid::now_v7())
}

fn secret() -> Result<[u8; 16]> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(|_| Error::internal("system random source unavailable"))?;
    Ok(bytes)
}

fn required<'a>(value: &'a Value, key: &str) -> Result<&'a str> {
    value[key]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| Error::bad(format!("{key} is required")))
}

fn flag(value: &Value, key: &str, fallback: bool) -> Result<bool> {
    match value.get(key) {
        None => Ok(fallback),
        Some(Value::Bool(b)) => Ok(*b),
        _ => Err(Error::bad(format!("{key} must be a boolean"))),
    }
}

fn label(value: &Value, key: &str, default: &str) -> Result<String> {
    match value.get(key) {
        None => Ok(default.into()),
        Some(Value::String(s)) if s.is_empty() => Ok(default.into()),
        Some(Value::String(s)) if s.len() <= 1024 && !s.contains(char::is_control) => Ok(s.clone()),
        _ => Err(Error::bad(format!("invalid {key}"))),
    }
}
