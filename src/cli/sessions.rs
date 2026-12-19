use std::path::{Path, PathBuf};
use std::time::Duration;

use super::buffers;
use super::environment;
use super::panes;
use super::render;
use super::resolve::{
    DEFAULT_SESSION, LEGACY_DEFAULT_SESSION, Resolved, load_config, nested_attach_refused,
    next_free_session, resolve, resolve_idempotency_key,
};
use super::{Cli, Commands, SessionCommands};
use crate::client::{Client, Handshake};
use crate::config::home_dir;
use crate::import_tmux::convert;
use crate::ipc;
use crate::session_log;
use crate::store;
use crate::tui::app::{AppOptions, AttachOpts};
use crate::tui::run_tui;
use crate::tui::status::{clock_hms, local_utc_offset};

const SHUTDOWN_POLLS: u32 = 20;

pub async fn run_cli(cli: Cli) -> Result<i32, String> {
    let (command, target) = prepare(cli)?;
    dispatch(command, target).await
}

/// The command to run and the session it runs against, from the command line, the environment and
/// the config file.
pub(super) fn prepare(cli: Cli) -> Result<(Commands, Resolved), String> {
    let mut target = resolve(
        cli.session.as_deref(),
        cli.endpoint.as_deref(),
        env_var("MPX_SESSION").as_deref(),
        env_var("MPX_ENDPOINT").as_deref(),
        &ipc::socket_dir(),
    );
    ipc::check_endpoint(&target.endpoint)?;
    target.idempotency_key = resolve_idempotency_key(cli.idempotency_key.as_deref());
    target.config = load_config(cli.config.as_deref())?;
    target.config_path = cli.config;
    if cli.no_restore {
        target.no_restore = true;
        target.config.session.restore = false;
    }
    match cli.state_dir {
        Some(dir) => target.state_dir = dir,
        None => adopt_legacy_state(&target),
    }
    let command = cli
        .command
        .unwrap_or(Commands::Session(SessionCommands::Attach {
            target: None,
            force: false,
            detach_others: false,
            exclusive: false,
            read_only: false,
        }));
    if cli.session.is_none()
        && matches!(
            command,
            Commands::Session(SessionCommands::NewSession { .. })
        )
    {
        target = numbered_session(&target);
    }
    Ok((command, target))
}

fn env_var(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|v| !v.is_empty())
}

/// The default session used to be called `main`: moves its saved state to the new name, unless a
/// daemon of the old name is still running (the two would then restore the same panes twice).
fn adopt_legacy_state(r: &Resolved) {
    let legacy_socket = ipc::endpoint_in(&r.socket_dir, LEGACY_DEFAULT_SESSION);
    if r.session == DEFAULT_SESSION && !std::path::Path::new(&legacy_socket).exists() {
        store::adopt_legacy_dir(&store::state_dir(), LEGACY_DEFAULT_SESSION, DEFAULT_SESSION);
    }
}

/// `r` retargeted at the lowest-numbered session that is neither running nor saved.
fn numbered_session(r: &Resolved) -> Resolved {
    let running = ipc::list_sessions(&r.socket_dir);
    let saved: Vec<String> = std::fs::read_dir(store::state_dir())
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    let taken = running
        .iter()
        .map(|s| s.name.as_str())
        .chain(saved.iter().map(String::as_str));
    target_resolved(r, &next_free_session(taken))
}

/// Starts a session that has no saved state to restore, then attaches to it unless `detach`.
async fn new_session(mut r: Resolved, detach: bool, force: bool) -> Result<i32, String> {
    if !matches!(probe(&r.endpoint).await, Probe::Down) {
        return Err(format!("duplicate session: {}", r.session));
    }
    r.no_restore = true;
    r.config.session.restore = false;
    if detach {
        ensure_client(&r).await?;
        return Ok(0);
    }
    attach(&r, None, force, AttachOpts::default()).await
}

pub(super) async fn dispatch(command: Commands, r: Resolved) -> Result<i32, String> {
    match command {
        Commands::Clients(cmd) => super::clients::run(cmd, &r).await,
        Commands::Buffers(cmd) => buffers::run(cmd, &r).await,
        Commands::Environment(cmd) => environment::run(cmd, &r).await,
        Commands::Hooks(cmd) => super::hooks::run(cmd, &r).await,
        Commands::Session(cmd) => session_command(cmd, r).await,
        other => panes::run(other, &r).await,
    }
}

async fn session_command(command: SessionCommands, r: Resolved) -> Result<i32, String> {
    match command {
        SessionCommands::KillSession => kill_session(&r).await,
        SessionCommands::Attach {
            target,
            force,
            detach_others,
            exclusive,
            read_only,
        } => {
            let attach_opts = AttachOpts {
                exclusive: detach_others || exclusive,
                hangup: exclusive,
                read_only,
            };
            attach(&r, target, force, attach_opts).await
        }
        SessionCommands::NewSession {
            target: Some(group),
            ..
        } => Err(format!(
            "new-session -t {group}: session groups are not supported: each session owns its panes \
             and cannot share windows with another session"
        )),
        SessionCommands::NewSession { detach, force, .. } => new_session(r, detach, force).await,
        SessionCommands::ListSessions { json } => list_sessions(&r, json).await,
        SessionCommands::ListPanes { json } => list_panes(&r, json).await,
        SessionCommands::HasSession { target } => has_session(&r, target.as_deref()).await,
        SessionCommands::RenameSession { target, name } => {
            rename_session(&r, target.as_deref(), &name).await
        }
        SessionCommands::Restore => restore(&r).await,
        SessionCommands::ImportTmux { file } => import_tmux(file.as_deref()),
    }
}

/// Connects to the session, asking the server to open it if it does not exist yet.
pub async fn ensure_client(r: &Resolved) -> Result<Client, String> {
    match probe(&r.endpoint).await {
        Probe::Ready(client) => return Ok(client),
        Probe::Incompatible(pid) => return Err(incompatible(&r.endpoint, pid)),
        Probe::Down => {}
    }
    if r.endpoint != ipc::endpoint_in(&r.socket_dir, &r.session) {
        return Err(format!(
            "no session running at custom endpoint {}",
            r.endpoint
        ));
    }
    crate::rex::cli::open_native(r).await?;
    connect_running(&r.endpoint).await
}

/// Runs `call` on a client connected for the session. A failed call is reported as `cmd: error`;
/// a failure to connect is reported as is.
pub async fn daemon_call<T>(
    r: &Resolved,
    cmd: &str,
    call: impl AsyncFnOnce(&mut Client) -> Result<T, String>,
) -> Result<T, String> {
    let mut client = ensure_client(r).await?;
    call(&mut client).await.map_err(|e| format!("{cmd}: {e}"))
}

/// Connects to a running daemon without starting one.
pub async fn connect_running(endpoint: &str) -> Result<Client, String> {
    match probe(endpoint).await {
        Probe::Ready(client) => Ok(client),
        Probe::Incompatible(pid) => Err(incompatible(endpoint, pid)),
        Probe::Down => Err(format!("no server running on {endpoint}")),
    }
}

/// What answers on a session socket.
enum Probe {
    Ready(Client),
    /// A daemon from another mpx version, with its pid when known.
    Incompatible(Option<u32>),
    Down,
}

const PROBE_TIMEOUT: Duration = Duration::from_secs(2);

async fn probe(endpoint: &str) -> Probe {
    let probe_fut = async {
        let Ok(mut client) = Client::connect(endpoint).await else {
            return Probe::Down;
        };
        match client.handshake().await {
            Handshake::Compatible => Probe::Ready(client),
            Handshake::Incompatible { pid } => Probe::Incompatible(pid),
            Handshake::Gone => Probe::Down,
        }
    };
    tokio::time::timeout(PROBE_TIMEOUT, probe_fut)
        .await
        .unwrap_or(Probe::Down)
}

fn incompatible(endpoint: &str, pid: Option<u32>) -> String {
    let who = pid.map_or_else(String::new, |pid| format!(" (pid {pid})"));
    format!(
        "the mpx daemon on {endpoint}{who} is from an incompatible mpx version; \
         stop it using the mpx version that started it, then run mpx again"
    )
}

/// `mpx import-tmux`: prints the mpx config fragment for a tmux config; notes go to stderr.
fn import_tmux(file: Option<&Path>) -> Result<i32, String> {
    let path = match file {
        Some(path) => path.to_path_buf(),
        None => default_tmux_conf().ok_or("no tmux config found: pass FILE")?,
    };
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let converted = convert(&text);
    for note in &converted.notes {
        eprintln!("# {note}");
    }
    print!("{}", converted.toml);
    Ok(0)
}

/// `~/.tmux.conf`, else `$XDG_CONFIG_HOME/tmux/tmux.conf` (or `~/.config/tmux/tmux.conf`), whichever exists.
fn default_tmux_conf() -> Option<PathBuf> {
    let home = home_dir();
    let xdg = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .or_else(|| home.as_ref().map(|h| h.join(".config")));
    [
        home.as_ref().map(|h| h.join(".tmux.conf")),
        xdg.map(|x| x.join("tmux").join("tmux.conf")),
    ]
    .into_iter()
    .flatten()
    .find(|p| p.is_file())
}

async fn kill_session(r: &Resolved) -> Result<i32, String> {
    let shutdown_error = match probe(&r.endpoint).await {
        Probe::Ready(mut client) => client.shutdown().await.err(),
        Probe::Incompatible(pid) => return Err(incompatible(&r.endpoint, pid)),
        Probe::Down => return Err(format!("no session running on {}", r.endpoint)),
    };
    for _ in 0..SHUTDOWN_POLLS {
        if matches!(probe(&r.endpoint).await, Probe::Down) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    if matches!(probe(&r.endpoint).await, Probe::Down) {
        return Ok(0);
    }
    let reason = shutdown_error.map_or_else(String::new, |e| format!(": {e}"));
    Err(format!(
        "session on {} is still running{reason}",
        r.endpoint
    ))
}

/// Makes the next request of `client` idempotent under `key`, when a key was given.
pub fn apply_key(client: &mut Client, key: Option<&str>) {
    if let Some(key) = key {
        client.idempotency_key(key);
    }
}

/// What `restore_session` did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RestoreOutcome {
    /// The daemon already restored its snapshot at startup, at this Unix time in milliseconds.
    AlreadyRestored { restored_ms: u64 },
    /// The snapshot was replayed; the session now has these windows and panes.
    Restored { windows: usize, panes: usize },
}

/// Recreates the session from its snapshot, unless the daemon already did so when it started.
pub async fn restore_session(client: &mut Client) -> Result<RestoreOutcome, String> {
    let info = client.info().await?;
    if let Some(restored_ms) = info.restored_ms {
        return Ok(RestoreOutcome::AlreadyRestored { restored_ms });
    }
    client
        .restore()
        .await
        .map_err(|e| format!("Restore error: {e}"))?;
    let info = client.info().await?;
    Ok(RestoreOutcome::Restored {
        windows: info.windows,
        panes: info.panes,
    })
}

async fn restore(r: &Resolved) -> Result<i32, String> {
    let mut client = ensure_client(r).await?;
    match restore_session(&mut client).await? {
        RestoreOutcome::AlreadyRestored { restored_ms } => println!(
            "Session '{}' already restored from its snapshot at {}",
            r.session,
            clock_hms(restored_ms, local_utc_offset(restored_ms))
        ),
        RestoreOutcome::Restored { windows, panes } => println!(
            "Session '{}' restored: {windows} windows, {panes} panes",
            r.session
        ),
    }
    Ok(0)
}

/// The part of a `session:window.pane` target after its session, or the whole target without one.
pub fn strip_session(target: &str) -> &str {
    target.rsplit_once(':').map_or(target, |(_, rest)| rest)
}

pub(super) fn target_resolved(current: &Resolved, target: &str) -> Resolved {
    let endpoint = if target == current.session {
        current.endpoint.clone()
    } else {
        ipc::endpoint_in(&current.socket_dir, target)
    };
    let state_dir = if target == current.session {
        current.state_dir.clone()
    } else {
        store::session_dir(target)
    };
    Resolved {
        session: target.to_string(),
        endpoint,
        socket_dir: current.socket_dir.clone(),
        idempotency_key: None,
        config_path: current.config_path.clone(),
        config: current.config.clone(),
        state_dir,
        no_restore: current.no_restore,
    }
}

async fn attach(
    r: &Resolved,
    target: Option<String>,
    force: bool,
    attach_opts: AttachOpts,
) -> Result<i32, String> {
    if nested_attach_refused(env_var("MPX_ENDPOINT").is_some(), force) {
        return Err(
            "sessions should be nested with care, unset $MPX_ENDPOINT to force".to_string(),
        );
    }
    let target = match target {
        Some(t) => target_resolved(r, &t),
        None => r.clone(),
    };
    if target.no_restore && matches!(probe(&target.endpoint).await, Probe::Ready(_)) {
        return Err(format!(
            "session '{}' is already running; --no-restore only applies when it starts \
             (stop it first with `mpx kill-session -s {}`)",
            target.session, target.session
        ));
    }
    ensure_client(&target).await?;
    // Keep the terminal's frame buffers and event loop out of the
    // dispatch future used by every short command and idle daemon.
    Box::pin(run_tui(
        &target.endpoint,
        &target.session,
        AppOptions {
            attach: attach_opts,
            ..tui_options(&target)
        },
    ))
    .await?;
    Ok(0)
}

pub async fn has_session(r: &Resolved, target: Option<&str>) -> Result<i32, String> {
    let target = match target {
        Some(t) => target_resolved(r, strip_session(t)),
        None => r.clone(),
    };
    Ok(match probe(&target.endpoint).await {
        Probe::Down => 1,
        Probe::Ready(_) | Probe::Incompatible(_) => 0,
    })
}

async fn list_sessions(r: &Resolved, json: bool) -> Result<i32, String> {
    let infos = ipc::session_infos(&r.socket_dir).await;
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&infos).map_err(|e| e.to_string())?
        );
    } else {
        for info in &infos {
            println!(
                "{}: {} windows, {} panes ({})",
                info.name, info.windows, info.panes, info.endpoint
            );
        }
    }
    Ok(0)
}

async fn list_panes(r: &Resolved, json: bool) -> Result<i32, String> {
    let mut client = connect_running(&r.endpoint).await?;
    let nodes = client
        .list()
        .await
        .map_err(|e| format!("List error: {e}"))?;
    print!("{}", render::panes(&nodes, json)?);
    Ok(0)
}
async fn rename_session(r: &Resolved, target: Option<&str>, new_name: &str) -> Result<i32, String> {
    let resolved = match target {
        Some(t) => target_resolved(r, strip_session(t)),
        None => r.clone(),
    };
    let mut client = ensure_client(&resolved).await?;
    client
        .rename_session(new_name)
        .await
        .map_err(|e| format!("Rename session error: {e}"))?;
    Ok(0)
}
/// What the attached TUI needs from this invocation: its config, socket directory and the real terminal size.
pub fn tui_options(r: &Resolved) -> AppOptions {
    AppOptions {
        config: r.config.clone(),
        config_path: r.config_path.clone(),
        socket_dir: r.socket_dir.clone(),
        size: None,
        attach: AttachOpts::default(),
        client_name: None,
        log: session_log::enabled_log_path(r.config.logging, &r.state_dir),
    }
}
