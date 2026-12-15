//! Local grammar for the compatibility command. Validate selectors and
//! argument counts before opening a socket or starting any child process.
use super::{Args, Error, Result};

const GLOBAL: &str = "server client autostart timeout color verbose version help";
const CREATE: &str = "shell cwd interactive keep-open env login json";
const PANE: &str = "session window block";
const MANY: usize = usize::MAX;

use std::ops::RangeInclusive;

pub(super) struct Command {
    pub name: &'static str,
    pub syntax: &'static str,
    pub description: &'static str,
    count: RangeInclusive<usize>,
    options: [&'static str; 2],
}

const fn command(
    name: &'static str,
    count: RangeInclusive<usize>,
    options: [&'static str; 2],
    syntax: &'static str,
    description: &'static str,
) -> Command {
    Command {
        name,
        syntax,
        description,
        count,
        options,
    }
}

impl Command {
    pub(super) fn accepts(&self, key: &str) -> bool {
        self.options
            .iter()
            .chain([&GLOBAL])
            .any(|list| list.split_ascii_whitespace().any(|k| k == key))
    }

    pub(super) fn check(&self, args: &Args, name: &str) -> Result<()> {
        for key in args.flags.keys() {
            if self.accepts(key)
                || (matches!(name, "server run" | "server start")
                    && super::super::server::SERVER_FLAGS.contains(&key.as_str()))
            {
                continue;
            }
            return Err(args.unknown(key));
        }
        if args.get("json").is_some() && args.get("quiet").is_some() {
            let flags = if self.name == "api list" {
                "quiet json"
            } else {
                "json quiet"
            };
            return Err(Error::bad(format!(
                "if any flags in the group [{flags}] are set none of the others can be; [json quiet] were all set"
            )));
        }
        let start = name.split_ascii_whitespace().count();
        let count = args.words.len().saturating_sub(start);
        if name == "do" && count == 0 && args.get("eval").is_none() {
            return Err(Error::bad("requires an ACTION or a SCRIPT"));
        }
        if self.count.contains(&count) {
            return Ok(());
        }
        let (min, max) = (*self.count.start(), *self.count.end());
        let message = match (min, max) {
            _ if name == "cp" => "give at least one source and a destination".into(),
            (_, 0) => format!("unknown command {:?} for \"rex {name}\"", args.word(start)),
            (_, MANY) => format!("requires at least {min} arg(s), only received {count}"),
            (0, _) => format!("accepts at most {max} arg(s), received {count}"),
            _ if min == max => format!("accepts {min} arg(s), received {count}"),
            _ => format!("accepts between {min} and {max} arg(s), received {count}"),
        };
        Err(Error::bad(message))
    }
}

// Command path, positional argument count, common and specific flags,
// syntax and summary. Aliases share a single entry.
#[rustfmt::skip]
pub(super) const COMMANDS: &[Command] = &[
    command("new", 0..=1, [CREATE, "window"],
        "[LABEL] [--window LABEL] [-- COMMAND...]", "Create a session and its first window"),
    command("ls", 0..=0, ["", "json quiet short"],
        "[-q] [--short=false] [--json]", "List sessions"),
    command("run", 0..=0, [CREATE, "split ratio block session window label focus wait"],
        "[-s SESSION] [--split SIDE] [--wait] -- COMMAND...", "Run in a new window or split"),
    command("split", 0..=0, [CREATE, "split ratio block session window label focus wait"],
        "[-s SESSION] [-w WINDOW] [-b BLOCK] [--split SIDE] [-- COMMAND...]", "Split the selected pane"),
    command("send", 0..=1, [PANE, ""],
        "[TEXT]", "Write text or standard input to a terminal"),
    command("send-key", 1..=MANY, [PANE, "action"],
        "[--action press|release|repeat] KEY...", "Send named keys"),
    command("capture", 0..=0, [PANE, "format trim unwrap"],
        "[--format text|vt|html] [--trim] [--unwrap]", "Read the terminal contents"),
    command("kill", 1..=MANY, ["", ""],
        "SESSION...", "End the selected sessions"),
    command("cp", 2..=MANY, ["session", "recursive progress"],
        "[-r] [-s SESSION] SOURCE... DEST", "Copy files or trees using host:path or +block:path"),
    command("focus", 1..=1, ["session window", "wrap"],
        "TARGET|left|right|up|down|next|prev [--wrap]", "Focus a window or pane"),
    command("zoom", 0..=1, [PANE, "on off"],
        "[BLOCK] [--on|--off]", "Toggle or set pane zoom"),
    command("move", 2..=3, ["session window", "ratio"],
        "[BLOCK] SIDE ANCHOR [--ratio PERCENT]", "Place a pane beside another pane"),
    command("swap", 2..=2, ["session window", ""],
        "BLOCK OTHER", "Exchange the two panes"),
    command("resize", 0..=1, [PANE, "ratio direction"],
        "[BLOCK] --ratio PERCENT [--direction SIDE]", "Move a pane divider"),
    command("session", 0..=0, ["", ""],
        "COMMAND", "List, create, arrange or end sessions"),
    command("session new", 0..=1, [CREATE, "window"],
        "[LABEL] [--window LABEL] [-- COMMAND...]", "Create a session"),
    command("session ls", 0..=0, ["", "json quiet short"],
        "[-q] [--short=false] [--json]", "List sessions"),
    command("session inspect", 0..=1, ["", "json"],
        "[SESSION] [--json]", "Inspect a session and its clients"),
    command("session rename", 1..=2, ["", ""],
        "[SESSION] LABEL", "Change a session label"),
    command("session move", 0..=1, ["", "before after index"],
        "[SESSION] (--before ID|--after ID|--index N)", "Change session order"),
    command("session kill", 1..=MANY, ["", ""],
        "SESSION...", "End selected sessions"),
    command("window", 0..=0, ["", ""],
        "COMMAND", "Manage the tabs of a session"),
    command("window new", 0..=1, [CREATE, "session focus"],
        "[LABEL] [--focus=false] [-- COMMAND...]", "Open a new tab"),
    command("window ls", 0..=0, ["session", "all json quiet short"],
        "[-A] [-q] [--short=false] [--json]", "List windows"),
    command("window inspect", 0..=1, ["session", "json"],
        "[WINDOW] [--json]", "Show the layout and blocks of a window"),
    command("window focus", 0..=1, ["session", "wrap"],
        "[WINDOW|next|prev] [--wrap]", "Select a window"),
    command("window rename", 1..=2, ["session", ""],
        "[WINDOW] LABEL", "Change a window label"),
    command("window move", 0..=1, ["session", "before after index to focus"],
        "[WINDOW] (--before ID|--after ID|--index N|--to SESSION) [--focus=false]", "Reorder or transfer a window"),
    command("window close", 1..=MANY, ["session", ""],
        "WINDOW...", "End selected windows"),
    command("block", 0..=0, ["", ""],
        "COMMAND", "Inspect and control terminal panes"),
    command("block new", 1..=1, [CREATE, "session label"],
        "FLAVOR [--json] [-- COMMAND...]", "Create a block outside the layout"),
    command("block ls", 0..=0, ["session window", "all json quiet short"],
        "[-A] [-q] [--short=false] [--json]", "List blocks"),
    command("block inspect", 0..=1, ["session window", "json"],
        "[BLOCK] [--json]", "Inspect one block"),
    command("block focus", 0..=1, ["session window", ""],
        "[BLOCK]", "Focus one pane"),
    command("block types", 0..=0, ["", "json"],
        "[--json]", "List available block creators"),
    command("block call", 1..=2, [PANE, ""],
        "METHOD [JSON|-|@FILE]", "Invoke a block method"),
    command("block stream", 1..=2, ["session window", ""],
        "BLOCK [DATA_REF]", "Write the binary snapshot and live stream to stdout"),
    command("block rename", 1..=2, ["session window", ""],
        "[BLOCK] LABEL", "Change a block label"),
    command("block close", 1..=MANY, ["session window", ""],
        "BLOCK...", "End selected blocks"),
    command("client", 0..=0, ["", ""],
        "COMMAND", "Inspect connected clients"),
    command("client ls", 0..=0, ["session", "all json quiet short"],
        "[--all] [-s SESSION] [-q] [--short=false] [--json]", "List app clients or use --all for all clients"),
    command("client inspect", 0..=1, ["", "json"],
        "[CLIENT] [--json]", "Inspect one client"),
    command("api", 0..=0, ["", ""],
        "COMMAND", "Inspect and invoke server methods"),
    command("api list", 0..=0, ["", "quiet json"],
        "[-q] [--json]", "List methods and block types"),
    command("api describe", 1..=1, ["", "json"],
        "METHOD [--json]", "Show one method and its schema"),
    command("api call", 1..=2, ["session", ""],
        "[-s SESSION] METHOD [JSON|-|@FILE]", "Send an object as JSON, stdin or a file"),
    command("events", 0..=0, ["session", "all json"],
        "[--all] [-s SESSION] [--json]", "Follow server or session events"),
    command("wait", 1..=1, ["session window", "for json"],
        "TARGET [--for DURATION] [--json]", "Wait for a program, window or session to end"),
    command("actions", 0..=0, ["", "json"],
        "[--json]", "List server or client actions"),
    command("keymap", 0..=0, ["", "request json"],
        "[--request FILE] [--json]", "Show the active keymap"),
    command("do", 0..=MANY, ["", "args session block origin eval action all for fail-fast json"],
        "(ACTION|SCRIPT|-e CODE) [KEY=VALUE...] [--args JSON] [--action NAME] [--json]", "Perform an action or run a Lua script"),
    command("config", 0..=0, ["", ""],
        "COMMAND", "Check and reload the Lua configuration"),
    command("config check", 0..=1, ["", "config json"],
        "[PATH] [--json]", "Validate local configuration"),
    command("config reload", 0..=0, ["", "json"],
        "[--json]", "Reload the server configuration"),
    command("open", 1..=MANY, [PANE, ""],
        "URL_OR_FILE... [-C CLIENT] [-v]", "Ask an app to open a web or email link or save a file"),
    command("terminfo", 0..=0, ["", ""],
        "COMMAND", "Inspect or install the account's terminal capabilities"),
    command("terminfo status", 0..=0, ["", "json"],
        "[--json]", "Show the terminal type used by a new server"),
    command("terminfo setup", 0..=0, ["", "system dry-run entry-only json"],
        "[--entry-only | --system] [--dry-run] [--json]", "Install xterm-rex and an SSH guard"),
    command("terminfo remove", 0..=0, ["", "system dry-run json"],
        "[--system] [--dry-run] [--json]", "Remove the SSH guard and retain the terminfo entry"),
    command("terminfo show", 0..=0, ["", ""],
        "", "Print the terminfo source for tic -x"),
    command("terminfo host", 1..=2, ["", "json"],
        "ls [--json] | install DESTINATION | forget HOST", "Manage SSH host exceptions for xterm-rex"),
    command("skill", 0..=0, ["", ""],
        "COMMAND", "Manage the local agent guide and startup context"),
    command("skill show", 0..=0, ["", "agent feature-session-naming"],
        "", "Print instructions for terminal automation"),
    command("skill status", 0..=0, ["", "project json"],
        "[--project] [--json]", "Check the installed guide and hooks"),
    command("skill setup", 0..=0, ["", "project agent dry-run session-naming force json"],
        "[--agent AGENT] [--project] [--session-naming] [--dry-run] [--force] [--json]", "Install the guide and supported session hooks"),
    command("skill remove", 0..=0, ["", "project agent dry-run json"],
        "[--agent AGENT] [--project] [--dry-run] [--json]", "Remove mpx-managed guides and hooks"),
    command("hosts", 0..=0, ["", "json"],
        "[COMMAND] [--json]", "Manage saved connections"),
    command("hosts list", 0..=0, ["", "json"],
        "[--json]", "List saved hosts"),
    command("hosts add", 2..=MANY, ["", "icon json"],
        "LABEL ENDPOINT... [--icon ICON] [--json]", "Save a host and its routes in priority order"),
    command("hosts edit", 1..=1, ["", "label endpoint icon json"],
        "LABEL [--label NAME] [--endpoint ADDRESS] [--icon ICON]", "Edit a saved host"),
    command("hosts remove", 1..=1, ["", "json"],
        "LABEL [--json]", "Remove a saved host"),
    command("hosts check", 0..=MANY, ["", "json"],
        "[LABEL...] [--json]", "Check hosts without starting remote servers"),
    command("server", 0..=0, ["", ""],
        "COMMAND", "Run the local workspace server"),
    command("server run", 0..=0, ["", "listen detached-log"],
        "[--listen ENDPOINT]", "Serve in the foreground on a private local socket"),
    command("server start", 0..=0, ["", "listen env json"],
        "[--env NAME[=VALUE]] [--json]", "Start a background server or reuse a running one"),
    command("server install", 0..=0, ["", "user dry-run json"],
        "[--user] [--dry-run] [--json] [-- SERVER-FLAG...]", "Install socket activation in this systemd account. Use --user to skip lingering"),
    command("server uninstall", 0..=0, ["", "user dry-run json"],
        "[--user] [--dry-run] [--json]", "Stop the managed server and remove its account units. This ends running programs"),
    command("server status", 0..=0, ["", "json"],
        "[--json]", "Inspect an existing server"),
    command("server logs", 0..=0, ["", "state-dir all follow lines"],
        "[--state-dir DIR] [-n LINES | --all] [--follow]", "Read the local background server log"),
    command("server stop", 0..=0, ["", "state-dir if-idle discard"],
        "[--if-idle] [--discard] [--state-dir DIR]", "Stop a local server. --discard also deletes saved sessions after shutdown"),
    command("whoami", 0..=0, [PANE, "json"],
        "[--json]", "Show the connected account and current target"),
    command("tui", 0..=1, ["session", ""],
        "[-S HOST] [-s SESSION]", "Open the terminal workspace"),
    command("gui", 0..=1, ["session", ""],
        "[-S HOST] [-s SESSION]", "Open the Native Shell desktop app"),
    command("version", 0..=0, ["", "json"],
        "[--json]", "Show the mpx version and Rex API revision"),
    command("__internal", 0..=0, ["", ""],
        "COMMAND", "Helpers for SSH clients and local agent integrations"),
];
