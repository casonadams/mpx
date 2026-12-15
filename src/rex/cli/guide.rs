//! Local help and command discovery. A typo must never start a server or dial a peer.
use super::{Args, Error, Result};
use std::fmt::Write;

const GLOBAL: &str = "  -S, --server HOST       Saved name, unix:///path or ssh://user@host[:port]
  -C, --client CLIENT     Choose a client by label or ID
      --autostart=false   Require an existing server
      --timeout DURATION  Limit connection and request time (default 10s)
  -h, --help              Show command help";

const CREATE: &str = "  -c, --cwd DIR           Set the working directory
      --env NAME[=VALUE]  Copy or set a variable. Repeat for more variables
      --shell SHELL       Choose a login shell or use none for a direct command
      --interactive       Read the interactive shell startup files
      --keep-open         Keep the pane after the command exits
      --json              Print the created identifiers as JSON";

const SERVER: &str = "      --extra-listen ENDPOINT  Add a private local endpoint (repeatable)
      --state-dir DIR     Store session state in DIR
      --restore=false     Skip loading and saving sessions
      --config PATH       Load Rex Lua or mpx TOML configuration
      --exit-empty        Exit when no sessions or clients remain
      --no-fs             Disable file transfers
      --socket-mode MODE  Require owner-only access (0600)
      --max-sessions N    Limit sessions (default 64)
      --max-windows N     Limit windows per session (default 64)
      --max-panes N       Limit panes per window (default 64)
      --max-blocks N      Limit blocks across sessions (default 1024)
      --log-level LEVEL   debug, info, warn or error
      --log-format FORMAT text or json
      --log-max-size SIZE Clear the detached log at this size (default 50MiB, 0 disables)";

mod parameters;
use parameters::{COMMANDS, Command};

const BLOCK_ALIASES: &[&str] = &[
    "send", "send-key", "capture", "zoom", "move", "swap", "resize",
];

// Private hooks can be installed by a newer Rex. An unrecognized hook
// exits quietly like the reference CLI, without selecting or starting a server.
pub(super) const HELPERS: &[(&str, &str)] = &[
    ("session-start", "Print the local session hook"),
    ("skill", "Show the agent guide"),
    ("dial-stdio", "Connect one private stream over standard I/O"),
    ("autostart-status", "Print the connected server status"),
    (
        "ssh-tunnel",
        "Serve an SSH peer on a temporary private socket",
    ),
];

fn group(name: &str) -> bool {
    matches!(
        name,
        "session"
            | "window"
            | "block"
            | "client"
            | "server"
            | "api"
            | "hosts"
            | "config"
            | "skill"
            | "terminfo"
            | "__internal"
    )
}

fn command_name(a: &Args) -> String {
    let i = usize::from(a.word(0) == "help");
    let name = a.word(i);
    if !group(name) {
        return if name == "list" { "ls" } else { name }.into();
    }
    let sub = match (name, a.word(i + 1)) {
        ("api" | "hosts", "ls") => "list",
        ("api" | "hosts", s) => s,
        (_, "list") => "ls",
        (_, s) => s,
    };
    if sub.is_empty() {
        name.into()
    } else {
        format!("{name} {sub}")
    }
}

fn spec(name: &str) -> Result<&'static Command> {
    let key = name
        .strip_prefix("block ")
        .filter(|s| BLOCK_ALIASES.contains(s))
        .unwrap_or(name);
    COMMANDS.iter().find(|cmd| cmd.name == key).ok_or_else(|| {
        let (parent, verb) = name
            .split_once(' ')
            .filter(|(p, _)| group(p))
            .map_or(("rex".to_owned(), name), |(p, v)| (format!("rex {p}"), v));
        Error::bad(format!("unknown command {verb:?} for {parent:?}"))
    })
}

/// Return local help when requested. Check unknown verbs and server targets
/// before opening any transport or creating an on-demand daemon.
pub fn usage(a: &Args) -> Result<Option<String>> {
    let name = command_name(a);
    let help = a.flag("help") || a.word(0) == "help";
    if a.flag("version") && !help {
        return Ok(None);
    }
    if name.is_empty() {
        return Ok(Some(list(
            "",
            "rex [OPTIONS] COMMAND",
            "mpx shared workspaces",
        )));
    }
    if name == "__internal" || name.starts_with("__internal ") {
        let sub = name.strip_prefix("__internal ").unwrap_or("");
        if let Some((_, description)) = HELPERS.iter().find(|(key, _)| *key == sub) {
            return Ok(help.then(|| format!("{description}\n\n  rex {name}\n\n{GLOBAL}")));
        }
        if !help {
            return Ok(Some(String::new()));
        }
        let mut result =
            String::from("Local hooks and connection helpers\n\n  rex __internal COMMAND\n\n");
        for (helper, description) in HELPERS {
            let _ = writeln!(result, "  {helper:18} {description}");
        }
        let _ = write!(result, "\n{GLOBAL}");
        return Ok(Some(result));
    }
    let command = spec(&name)?;
    let (syntax, description) = (command.syntax, command.description);
    if group(&name) && (name != "hosts" || help) {
        return Ok(Some(list(
            &name,
            &format!("rex {name} {syntax}"),
            description,
        )));
    }
    if !help {
        command.check(a, &name)?;
        return Ok(None);
    }
    let mut out = format!("{description}\n\n  rex {name} {syntax}\n");
    for (key, short) in [("session", "-s"), ("window", "-w"), ("block", "-b")] {
        if command.accepts(key)
            && !(key == "window" && matches!(name.as_str(), "new" | "session new"))
        {
            let _ = writeln!(
                out,
                "  {short}, --{key} {}    Select the {key}",
                key.to_ascii_uppercase()
            );
        }
    }
    if matches!(name.as_str(), "run" | "split") {
        out.push_str("\nChoose --split left|right|above|below and --ratio PERCENT. Use -b BLOCK for the anchor.\nUse --label NAME to label the pane, --focus=false to keep focus, or --wait for the exit code.\n");
    }
    if matches!(
        name.as_str(),
        "new" | "session new" | "window new" | "block new" | "run" | "split"
    ) {
        let _ = writeln!(out, "\n{CREATE}");
    }
    if matches!(
        name.as_str(),
        "server run" | "server start" | "server install"
    ) {
        let _ = writeln!(out, "\n{SERVER}");
    }
    let _ = write!(out, "\n{GLOBAL}");
    Ok(Some(out))
}

fn list(group: &str, syntax: &str, title: &str) -> String {
    let mut out = format!("{title}\n\n  {syntax}\n\n");
    for item in COMMANDS {
        let (path, summary) = (item.name, item.description);
        let (parent, name) = path.split_once(' ').unwrap_or(("", path));
        let alias = group == "block" && parent.is_empty() && BLOCK_ALIASES.contains(&path);
        if group == parent || alias {
            let _ = writeln!(out, "  {name:14} {summary}");
        }
    }
    let _ = write!(out, "\n{GLOBAL}\n\nUse rex help COMMAND for details.");
    out
}
