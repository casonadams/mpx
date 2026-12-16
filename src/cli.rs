use std::path::PathBuf;

use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};
use tracing_subscriber::fmt::writer::BoxMakeWriter;

use crate::session_log::{self, SessionLog};

mod buffers;
mod clients;
mod environment;
mod hooks;
mod panes;
pub mod panic_log;
pub mod render;
mod resolve;
mod sessions;
mod windows;
pub use buffers::{capture_line, capture_spec};

pub use resolve::{
    DEFAULT_SESSION, LEGACY_DEFAULT_SESSION, Resolved, nested_attach_refused, next_free_session,
    parse_env_pairs, resolve, resolve_idempotency_key, wait_condition, wait_exit_code,
};
pub use sessions::{RestoreOutcome, apply_key, daemon_args, restore_session, run_cli};
pub use windows::{
    PaneCommands, PaneMoveCommands, ResizeCommands, RespawnCommands, WindowCommands,
    WindowLinkCommands, WindowOrderCommands,
};

/// Process entry point behind the `mpx` binary: tracing, clap parsing and dispatch.
/// Returns the process exit code.
pub fn main_entry(argv: Vec<String>) -> i32 {
    main_entry_with_gui(argv, |args| {
        crate::rex::cli::desktop(&args, &std::env::current_exe()?)
    })
}

/// Share command parsing, account routing, and exit codes with a native
/// executable that can open a workspace itself. The launcher may retain
/// the parsed arguments and start its main loop after Tokio has exited.
pub fn main_entry_with_gui(
    argv: Vec<String>,
    mut gui: impl FnMut(crate::rex::cli::Args) -> Result<i32, crate::rex::Error>,
) -> i32 {
    // One thread: mpx's work is actors passing messages, and with a worker pool every message
    // between them became a cross-thread wakeup. A flood cost the daemon and the TUI 40% more CPU.
    match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime.block_on(entry(argv, &mut gui)),
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

/// A daemon with logging on logs at `info`, everything else at `error`. Logs go to `log` when
/// given (the session log, for a daemon whose stderr is no terminal), else to stderr.
fn init_tracing(verbose: bool, log: Option<SessionLog>) {
    let level = if verbose {
        tracing_subscriber::filter::LevelFilter::INFO
    } else {
        tracing_subscriber::filter::LevelFilter::ERROR
    };
    let filter = tracing_subscriber::EnvFilter::builder()
        .with_default_directive(level.into())
        .from_env_lossy();
    let to_file = log.is_some();
    let writer = match log {
        Some(log) => BoxMakeWriter::new(log),
        None => BoxMakeWriter::new(std::io::stderr),
    };
    let _ = tracing_subscriber::fmt()
        .with_writer(writer)
        .with_env_filter(filter)
        .with_ansi(!to_file && std::io::IsTerminal::is_terminal(&std::io::stderr()))
        .try_init();
}

async fn entry(mut argv: Vec<String>, gui: crate::rex::cli::GuiLauncher<'_>) -> i32 {
    if crate::rex::cli::browser(&argv) {
        argv.insert(1, "open".into());
        return crate::rex::cli::main(&argv[1..], true, gui).await;
    }
    if let Some(args) = crate::rex::cli::arguments(&argv) {
        let rex = argv.get(1).is_some_and(|s| s == "rex")
            || std::path::Path::new(&argv[0])
                .file_stem()
                .is_some_and(|name| name.eq_ignore_ascii_case("rex"));
        return crate::rex::cli::main(args, rex, gui).await;
    }
    let cli = match Cli::parse_process(argv) {
        Ok(cli) => cli,
        Err(e) => {
            let code = e.exit_code();
            let _ = e.print();
            return code;
        }
    };
    match run_process(cli).await {
        Ok(code) => code,
        Err(message) => {
            eprintln!("{message}");
            1
        }
    }
}

/// `run_cli` for the `mpx` process itself. With the config's `logging` on, its logs and panics go
/// to the session's log; a daemon whose stderr is no terminal logs there instead of to stderr,
/// which then is that log already.
async fn run_process(cli: Cli) -> Result<i32, String> {
    let (command, target) = sessions::prepare(cli)?;
    let log = session_log::enabled_log_path(target.config.logging, &target.state_dir)
        .map(SessionLog::new);
    let terminal = std::io::IsTerminal::is_terminal(&std::io::stderr());
    let daemon = matches!(command, Commands::Session(SessionCommands::Daemon));
    let to_log = (daemon && !terminal).then(|| log.clone()).flatten();
    init_tracing(daemon && log.is_some(), to_log);
    if let Some(log) = log {
        panic_log::install_panic_log(log, terminal);
    }
    sessions::dispatch(command, target).await
}

pub type Cli = Arguments<Commands>;

impl Cli {
    /// Most invocations need only the session or window command group. Let
    /// clap build just that part of the grammar. Fall back to the full tree
    /// for help, errors, and when a flag value looked like a command name.
    pub fn parse_process(argv: Vec<String>) -> Result<Self, clap::Error> {
        if let Some(daemon) = sessions::daemon_process(&argv) {
            return Ok(daemon);
        }
        let name = argv.iter().skip(1).find(|s| Commands::has_subcommand(s));
        let parser = match name {
            None => Some(Arguments::<SessionCommands>::command()),
            Some(s) if SessionCommands::has_subcommand(s) => {
                Some(Arguments::<SessionCommands>::command())
            }
            Some(s) if WindowCommands::has_subcommand(s) => {
                Some(Arguments::<WindowCommands>::command())
            }
            _ => None,
        };
        if let Some(parser) = parser
            && let Ok(mut m) = parser.try_get_matches_from(&argv)
        {
            return Self::from_arg_matches_mut(&mut m);
        }
        Self::try_parse_from(argv)
    }
}

#[derive(Parser, Debug)]
#[command(
    name = "mpx",
    about = "Simple, performant process and stream multiplexer",
    after_help = "Shared workspaces\n  mpx tui [-S HOST] [-s SESSION]    Connect from a terminal\n  mpx gui [-S HOST] [-s SESSION]    Open the Native Shell app\n  mpx server --help                Run the shared server\n  mpx rex --help                   Show Rex commands and API tools",
    version
)]
pub struct Arguments<C: Subcommand> {
    /// Session name (default: $MPX_SESSION, then "0")
    #[arg(short, long, global = true)]
    pub session: Option<String>,

    /// Daemon endpoint (default: $MPX_ENDPOINT when -s is not given, else the session socket)
    #[arg(long, global = true)]
    pub endpoint: Option<String>,

    /// Config file to load instead of the default location (tmux -f; give it before the command)
    #[arg(short = 'f', long = "config", value_name = "FILE")]
    pub config: Option<PathBuf>,

    /// Durable state directory of the daemon (default: the session's directory under the state dir)
    #[arg(long = "state-dir", global = true, value_name = "DIR")]
    pub state_dir: Option<PathBuf>,

    /// Start the session empty instead of restoring its saved layout (only when its daemon is not already running)
    #[arg(long = "no-restore", global = true)]
    pub no_restore: bool,

    /// Run the mutating request of this command at most once per KEY (safe retries)
    #[arg(long = "idempotency-key", global = true, value_name = "KEY")]
    pub idempotency_key: Option<String>,

    #[command(subcommand)]
    pub command: Option<C>,
}

/// Direction of `mpx split`: `h` puts the new pane side by side, `v` stacks it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum SplitDirection {
    H,
    V,
}

#[derive(Subcommand, Debug)]
#[command(defer = true)]
pub enum SessionCommands {
    /// Start the mpx background daemon
    Daemon,

    /// Recreate the session's windows, panes and agents from its last snapshot
    Restore,

    /// Print an mpx config.toml fragment converted from a tmux config (tmux.conf); writes no files
    #[command(name = "import-tmux")]
    ImportTmux {
        /// tmux config to convert (default: ~/.tmux.conf, then ~/.config/tmux/tmux.conf)
        file: Option<PathBuf>,
    },

    /// Stop the session's daemon (tmux kill-server)
    #[command(name = "kill-server", aliases = ["stop", "kill-session"])]
    KillServer,

    /// Attach the interactive full-screen TUI to a session
    Attach {
        /// Session to attach (tmux -t)
        #[arg(short = 't', long = "target")]
        target: Option<String>,

        /// Attach even when running inside an mpx pane
        #[arg(long)]
        force: bool,

        /// Detach the session's other clients first (tmux attach -d)
        #[arg(short = 'd', long = "detach-others")]
        detach_others: bool,

        /// Like -d, and on Unix send SIGHUP to the other clients' parent processes (tmux attach -x)
        #[arg(short = 'x', long = "exclusive")]
        exclusive: bool,

        /// Attach read-only: keys and paste do not reach the panes (tmux attach -r)
        #[arg(short = 'r', long = "read-only")]
        read_only: bool,
    },

    /// Create a new session, named by the next free number unless -s gives a name (tmux new-session)
    #[command(name = "new-session", alias = "new")]
    NewSession {
        /// Create the session without attaching to it
        #[arg(short = 'd', long = "detach")]
        detach: bool,

        /// Session group target: refused, sessions cannot share windows (tmux new-session -t)
        #[arg(short = 't', long = "group-target")]
        target: Option<String>,

        /// Attach even when running inside an mpx pane
        #[arg(long)]
        force: bool,
    },

    /// List sessions and their panes and windows
    #[command(name = "list-sessions", alias = "ls")]
    ListSessions {
        #[arg(long)]
        json: bool,
    },

    /// List panes (stream nodes) of the session
    #[command(name = "list-panes", aliases = ["list", "lsp"])]
    ListPanes {
        #[arg(long)]
        json: bool,
    },

    /// Exit 0 when the session's daemon answers, 1 otherwise
    HasSession {
        #[arg(short = 't', long = "target")]
        target: Option<String>,
    },

    /// Rename a session (tmux rename-session)
    #[command(name = "rename-session", alias = "rename")]
    RenameSession {
        /// Target session (defaults to current session)
        #[arg(short = 't', long = "target")]
        target: Option<String>,

        name: String,
    },
}

#[derive(Subcommand, Debug)]
#[command(defer = true)]
pub enum Commands {
    #[command(flatten)]
    Session(SessionCommands),

    /// Run a task or command in a managed stream node
    Run {
        /// Name of the stream node (defaults to command name)
        #[arg(short, long)]
        name: Option<String>,

        /// Run inside an interactive PTY instead of a raw pipe
        #[arg(long)]
        pty: bool,

        /// Working directory
        #[arg(long)]
        cwd: Option<String>,

        /// Extra environment variable K=V (repeatable)
        #[arg(long = "env", value_name = "K=V")]
        env: Vec<String>,

        /// Keep the pane on screen after the process exits
        #[arg(long)]
        remain: bool,

        /// Command to execute, then its arguments; options after the command are its own
        #[arg(
            required = true,
            trailing_var_arg = true,
            allow_hyphen_values = true,
            value_name = "COMMAND"
        )]
        argv: Vec<String>,
    },

    /// Read logs, send input, wait on, capture and kill nodes
    #[command(flatten)]
    Nodes(panes::NodeCommands),

    /// Split an existing pane and run a new command (`-h` is side by side as in tmux; use --help)
    #[command(disable_help_flag = true)]
    Split {
        /// Print help
        #[arg(long, action = clap::ArgAction::Help)]
        help: Option<bool>,

        /// Target pane to split (defaults to the focused pane)
        #[arg(short = 't', long = "target")]
        target: Option<String>,

        /// Name of the new stream node
        #[arg(short, long)]
        name: Option<String>,

        /// Split direction: h (side by side, the default) or v (stacked)
        #[arg(long, value_enum, default_value_t = SplitDirection::H)]
        direction: SplitDirection,

        /// Shorthand for --direction h (tmux -h)
        #[arg(short = 'h', conflicts_with = "vertical")]
        horizontal: bool,

        /// Shorthand for --direction v (tmux -v)
        #[arg(short = 'v')]
        vertical: bool,

        /// New pane size as a percentage of the target (tmux -l N%)
        #[arg(short = 'l', long = "size")]
        percent: Option<u8>,

        /// Extra environment variable K=V (repeatable)
        #[arg(long = "env", value_name = "K=V")]
        env: Vec<String>,

        /// Run inside an interactive PTY
        #[arg(long)]
        pty: bool,

        /// Do not focus the new pane (tmux -d)
        #[arg(short = 'd', long = "detach", alias = "no-focus")]
        detach: bool,

        /// Keep the window zoomed if it was zoomed (tmux -Z)
        #[arg(short = 'Z')]
        keep_zoom: bool,

        /// Command to execute, then its arguments; options after the command are its own
        #[arg(
            required = true,
            trailing_var_arg = true,
            allow_hyphen_values = true,
            value_name = "COMMAND"
        )]
        argv: Vec<String>,
    },

    /// Window commands (new-window, kill-window, rename-window, select-window, last-window)
    #[command(flatten)]
    Window(WindowCommands),

    /// Pane focus, marks, breaks and layouts (select-pane, last-pane, break-pane, select-layout)
    #[command(flatten)]
    Pane(PaneCommands),

    /// Moving panes (swap-pane, join-pane)
    #[command(flatten)]
    PaneMove(PaneMoveCommands),

    /// Resizing a pane (resize-pane)
    #[command(flatten)]
    Resize(ResizeCommands),

    /// Restarting processes (respawn-pane, respawn-window)
    #[command(flatten)]
    Respawn(RespawnCommands),

    /// Window order and unsupported window commands (rotate-window, swap-window, move-window, ...)
    #[command(flatten)]
    WindowOrder(WindowOrderCommands),

    /// Window links and window sizes (link-window, unlink-window, resize-window)
    #[command(flatten)]
    WindowLink(WindowLinkCommands),

    /// Focus a specific pane
    Focus {
        /// Name of the pane to focus
        name: String,
    },

    /// Get status and metadata for a specific node
    Status {
        /// Name of the node
        name: String,
    },

    /// Show calculated layout geometry for current terminal dimensions
    Layout {
        /// Screen width in columns (defaults to current terminal width or 80)
        #[arg(long)]
        width: Option<u16>,

        /// Screen height in rows (defaults to current terminal height or 24)
        #[arg(long)]
        height: Option<u16>,
    },

    /// Paste buffers and `capture-pane`
    #[command(flatten)]
    Buffers(buffers::BufferCommands),

    /// The session environment: set-environment and show-environment
    #[command(flatten)]
    Environment(environment::EnvCommands),

    /// Daemon-side commands: run-shell, if-shell, wait-for, set-hook and show-hooks
    #[command(flatten)]
    Hooks(hooks::HookCommands),

    /// Attached clients: list them, detach or redraw them, and switch them to another session
    #[command(flatten)]
    Clients(clients::ClientCommands),
}
