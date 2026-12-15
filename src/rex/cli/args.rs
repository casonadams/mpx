use super::{Error, Result};
use std::collections::BTreeMap;
use std::time::Duration;

/// Rex accepts persistent flags on either side of a subcommand. Stop
/// parsing at -- so even flags which happen to name the server are literal.
#[derive(Default, Debug)]
pub struct Args {
    pub words: Vec<String>,
    pub command: Vec<String>,
    pub flags: BTreeMap<String, Vec<String>>,
    shorthand: BTreeMap<&'static str, char>,
    /// The rex executable and mpx rex use the account server for hosts.
    pub(super) rex: bool,
    pub(crate) account: Vec<super::Endpoint>,
}

const SWITCHES: &[&str] = &[
    "user",
    "json",
    "help",
    "quiet",
    "short",
    "all",
    "verbose",
    "autostart",
    "keep-open",
    "restore",
    "exit-empty",
    "focus",
    "interactive",
    "wait",
    "trim",
    "unwrap",
    "no-fs",
    "no-prompt",
    "project",
    "dry-run",
    "entry-only",
    "system",
    "force",
    "session-naming",
    "feature-session-naming",
    "if-idle",
    "discard",
    "on",
    "off",
    "wrap",
    "recursive",
    "progress",
    "version",
    "login",
    "fail-fast",
    "follow",
    "detached-log",
];
const VALUES: &[&str] = &[
    "agent",
    "session",
    "server",
    "block",
    "window",
    "client",
    "timeout",
    "color",
    "listen",
    "extra-listen",
    "config",
    "state-dir",
    "socket-mode",
    "shell",
    "label",
    "env",
    "cwd",
    "action",
    "format",
    "ratio",
    "split",
    "before",
    "after",
    "index",
    "to",
    "direction",
    "icon",
    "max-sessions",
    "max-windows",
    "max-panes",
    "max-blocks",
    "endpoint",
    "for",
    "args",
    "request",
    "eval",
    "origin",
    "lines",
    "log-level",
    "log-format",
    "log-max-size",
];

fn unknown_short(c: char) -> Error {
    Error::bad(format!(
        "unknown shorthand flag: {c:?} in -{}",
        c.escape_default()
    ))
}

fn short(c: u8) -> Result<&'static str> {
    Ok(match c {
        b's' => "session",
        b'S' => "server",
        b'b' => "block",
        b'w' => "window",
        b'C' => "client",
        b'c' => "cwd",
        b'h' => "help",
        b'v' => "verbose",
        b'A' => "all",
        b'q' => "quiet",
        b'r' => "recursive",
        b'a' => "action",
        b'e' => "eval",
        b'n' => "lines",
        _ => return Err(unknown_short(c.into())),
    })
}

impl Args {
    /// Rex endpoints are inherited only by the explicit compatibility
    /// commands. A plain mpx window inside a Rex pane stays local.
    pub(crate) fn server_override(&self) -> Option<String> {
        let value = |name| std::env::var(name).ok().filter(|s| !s.is_empty());
        value("MPX_REX_SERVER").or_else(|| self.rex.then(|| value("REX_SERVER")).flatten())
    }

    /// Native Shell may add platform flags. Consume only the options
    /// belonging to the desktop launcher, preserving each argv boundary.
    pub fn desktop(args: impl IntoIterator<Item = String>) -> Result<Self> {
        let mut args = args.into_iter();
        let mut options = vec!["gui".to_owned()];
        let mut account = Vec::new();
        while let Some(arg) = args.next() {
            if matches!(arg.as_str(), "-S" | "--server" | "-s" | "--session") {
                options.push(arg);
                options.extend(args.next());
            } else if let Some(uri) = arg.strip_prefix("--mpx-account-endpoint=") {
                account.push(super::Endpoint::parse(uri)?);
            } else if arg.starts_with("--autostart=")
                || arg.starts_with("--server=")
                || arg.starts_with("--session=")
            {
                options.push(arg);
            }
        }
        let mut parsed = Self::parse(&options)?;
        parsed.account = account;
        Ok(parsed)
    }

    pub fn parse(args: &[String]) -> Result<Self> {
        let mut parsed = Self::default();
        let mut it = args.iter();
        while let Some(arg) = it.next() {
            // Unknown private hooks can have their own private flags.
            if parsed.word(0) == "__internal"
                && parsed.words.len() == 2
                && !super::guide::HELPERS
                    .iter()
                    .any(|(key, _)| *key == parsed.word(1))
                && !matches!(arg.as_str(), "--help" | "-h")
            {
                continue;
            }
            if arg == "--" {
                let sub = if matches!(parsed.word(0), "session" | "window" | "block") {
                    1
                } else {
                    0
                };
                if matches!(parsed.word(sub), "new" | "run" | "split")
                    || (parsed.word(0) == "server" && parsed.word(1) == "install")
                    || (parsed.word(0) == "terminfo"
                        && parsed.word(1) == "host"
                        && parsed.word(2) == "install")
                {
                    parsed.command.extend(it.cloned());
                } else {
                    parsed.words.extend(it.cloned());
                }
                break;
            }
            if let Some(name) = arg.strip_prefix("--") {
                let (key, value) = name
                    .split_once('=')
                    .map_or((name, None), |(k, v)| (k, Some(v)));
                parsed.option(key, value, &mut it)?;
            } else if arg.starts_with('-') && arg != "-" {
                let mut flags = &arg[1..];
                while !flags.is_empty() {
                    let key = short(flags.as_bytes()[0])?;
                    parsed
                        .shorthand
                        .entry(key)
                        .or_insert(flags.as_bytes()[0].into());
                    flags = &flags[1..]; // successful short names are ASCII
                    if let Some(value) = flags.strip_prefix('=') {
                        parsed.option(key, Some(value), &mut it)?;
                        break;
                    }
                    if SWITCHES.contains(&key) {
                        parsed.option(key, None, &mut it)?;
                    } else {
                        parsed.option(key, (!flags.is_empty()).then_some(flags), &mut it)?;
                        break;
                    }
                }
            } else {
                parsed.words.push(arg.clone());
            }
        }
        if parsed.flag("system")
            && (parsed.word(0) != "terminfo" || !matches!(parsed.word(1), "setup" | "remove"))
        {
            return Err(Error::bad("--system is for terminfo setup or remove"));
        }
        if parsed.shorthand.contains_key("all") && !matches!(parsed.word(0), "window" | "block") {
            return Err(unknown_short('A'));
        }
        if let Some(color) = parsed.get("color")
            && !matches!(color, "auto" | "always" | "never")
        {
            return Err(Error::bad(format!(
                "invalid argument {color:?} for \"--color\" flag: invalid color mode {color:?} (want auto, always, or never)"
            )));
        }
        Ok(parsed)
    }

    pub(super) fn unknown(&self, key: &str) -> Error {
        match self.shorthand.get(key) {
            Some(&c) => unknown_short(c),
            None => Error::bad(format!("unknown flag: --{}", super::output::clean(key))),
        }
    }

    fn option<'a>(
        &mut self,
        key: &str,
        value: Option<&'a str>,
        rest: &mut std::slice::Iter<'a, String>,
    ) -> Result<()> {
        let value = if SWITCHES.contains(&key) {
            match value.unwrap_or("true") {
                "1" | "t" | "T" | "true" | "True" | "TRUE" => "true",
                "0" | "f" | "F" | "false" | "False" | "FALSE" => "false",
                _ => return Err(Error::bad(format!("invalid boolean flag --{key}"))),
            }
        } else if VALUES.contains(&key) {
            value
                .or_else(|| rest.next().map(String::as_str))
                .ok_or_else(|| match self.shorthand.get(key) {
                    Some(c) => Error::bad(format!("flag needs an argument: {c:?} in -{c}")),
                    None => Error::bad(format!("flag needs an argument: --{key}")),
                })?
        } else {
            return Err(self.unknown(key));
        };
        if matches!(key, "timeout" | "for") {
            nanos(value).map_err(|why| Error::bad(format!(
                "invalid argument {value:?} for \"--{key}\" flag: time: {why} duration {value:?}"
            )))?;
        }
        self.flags
            .entry(key.to_owned())
            .or_default()
            .push(value.to_owned());
        Ok(())
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.flags.get(key)?.last().map(String::as_str)
    }
    pub fn flag(&self, key: &str) -> bool {
        self.get(key) == Some("true")
    }
    pub fn enabled(&self, key: &str) -> bool {
        self.get(key) != Some("false")
    }
    pub fn word(&self, index: usize) -> &str {
        self.words
            .get(index)
            .map(String::as_str)
            .unwrap_or_default()
    }
    pub fn required(&self, index: usize) -> Result<&str> {
        self.words
            .get(index)
            .map(String::as_str)
            .ok_or_else(|| Error::bad("missing argument"))
    }
    pub fn timeout(&self) -> Result<Duration> {
        let raw = self.get("timeout").unwrap_or("10s");
        let ns = nanos(raw).map_err(Error::bad)?;
        if ns <= 0 {
            return Err(Error {
                code: "server_unavailable",
                status: 503,
                message: format!("connection timed out after {raw}. Increase --timeout"),
            });
        }
        Ok(Duration::from_nanos(ns as u64))
    }

    /// Positive intervals for short-lived waits and scripts.
    pub fn duration(text: &str) -> Result<Duration> {
        let ns = nanos(text).map_err(Error::bad)?;
        if ns <= 0 {
            return Err(Error::bad("expected a positive duration"));
        }
        Ok(Duration::from_nanos(ns as u64))
    }
}

/// Rex duration flags use Go's compound time syntax. Each component
/// truncates its own fractional nanoseconds before addition.
fn nanos(text: &str) -> std::result::Result<i64, String> {
    let invalid = || "invalid".to_owned();
    let mut tail = text.strip_prefix(['+', '-']).unwrap_or(text);
    if tail == "0" {
        return Ok(0);
    }
    if tail.is_empty() {
        return Err(invalid());
    }
    let mut total = 0_i128;
    while !tail.is_empty() {
        let numeric = tail
            .find(|ch: char| !ch.is_ascii_digit() && ch != '.')
            .unwrap_or(tail.len());
        let (value, rest) = tail.split_at(numeric);
        let (whole, fraction) = value.split_once('.').unwrap_or((value, ""));
        if whole.is_empty() && fraction.is_empty() || fraction.contains('.') {
            return Err(invalid());
        }
        let end = rest
            .find(|ch: char| ch.is_ascii_digit() || ch == '.')
            .unwrap_or(rest.len());
        let (unit, next) = rest.split_at(end);
        let scale: i128 = match unit {
            "ns" => 1,
            "us" | "µs" | "μs" => 1_000,
            "ms" => 1_000_000,
            "s" => 1_000_000_000,
            "m" => 60_000_000_000,
            "h" => 3_600_000_000_000,
            "" => return Err("missing unit in".into()),
            _ => return Err(format!("unknown unit {unit:?} in")),
        };
        if !whole.is_empty() {
            total += i128::from(whole.parse::<u64>().map_err(|_| invalid())?) * scale;
        }
        if !fraction.is_empty() {
            let digits = &fraction[..fraction.len().min(19)];
            let n = digits.parse::<i128>().map_err(|_| invalid())?;
            total += n * scale / 10_i128.pow(digits.len() as u32);
        }
        if total > i128::from(i64::MAX) + 1 {
            return Err(invalid());
        }
        tail = next;
    }
    if text.starts_with('-') {
        total = -total;
    }
    total.try_into().map_err(|_| invalid())
}
