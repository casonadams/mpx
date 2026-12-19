use super::{Args, Error, Result};
use crate::ipc;
use crate::rex::{
    Limits, ServerOptions,
    remote::{Endpoint, Transport},
};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;
use tokio::time::{Instant, sleep};

pub fn default_endpoint(dir: &Path) -> Endpoint {
    #[cfg(unix)]
    let endpoint = dir
        .join("rex")
        .join("control")
        .to_string_lossy()
        .into_owned();
    #[cfg(windows)]
    let endpoint = ipc::endpoint_in(&dir.join("rex"), "control");
    Endpoint::Local(endpoint)
}

pub fn endpoints(a: &Args) -> Result<Vec<Endpoint>> {
    use crate::rex::hosts::Profiles;
    let fallback = a.server_override();
    let label = a
        .get("listen")
        .or(a.get("server"))
        .or(fallback.as_deref())
        .unwrap_or("Local");
    if let Some(ep) = Endpoint::direct(label)? {
        return Ok(vec![ep]);
    }
    if label.eq_ignore_ascii_case("local") {
        return Ok(vec![default_endpoint(&ipc::socket_dir())]);
    }
    Profiles::read(&Profiles::path())?.endpoints(label)
}

/// An explicit address or device profile always wins. Only a named
/// destination requested through the Rex entry point can consult home.
pub(super) enum Route {
    Direct(Vec<Endpoint>),
    Account(Vec<Endpoint>),
}

pub(super) async fn route(a: &Args) -> Result<Route> {
    match endpoints(a) {
        Err(error) if error.code == "not_found" && a.rex => {
            let fallback = a.server_override();
            let label = a.get("server").or(fallback.as_deref()).ok_or(error)?;
            super::hosts::home::resolve(a, label)
                .await
                .map(Route::Account)
        }
        result => result.map(Route::Direct),
    }
}

pub(super) async fn selected(a: &Args) -> Result<Vec<Endpoint>> {
    let (Route::Direct(endpoints) | Route::Account(endpoints)) = route(a).await?;
    Ok(endpoints)
}

/// Only try alternate transports before sending any application request.
pub async fn open(
    a: &Args,
    endpoints: &[Endpoint],
    kind: &str,
    allow_start: bool,
) -> Result<(super::Control, Endpoint)> {
    open_with(a, endpoints, kind, allow_start, None).await
}

pub(crate) async fn open_with(
    a: &Args,
    endpoints: &[Endpoint],
    kind: &str,
    allow_start: bool,
    resume: Option<&crate::rex::remote::Reconnect>,
) -> Result<(super::Control, Endpoint)> {
    let limit = a.timeout()?;
    let mut last = None;
    for ep in endpoints {
        let token = resume.and_then(|previous| previous.token_for(ep));
        let attempt = tokio::time::timeout(limit, async {
            #[cfg(unix)]
            if ep.is_ssh() && kind == "app" {
                return super::Control::group(
                    ep,
                    allow_start,
                    limit,
                    &std::env::temp_dir(),
                    kind,
                    token,
                )
                .await;
            }
            // A local socket in a host profile can be the entrance to
            // an existing tunnel. Starting a daemon there would silently
            // replace the intended host with a new local one.
            let fallback = a.server_override();
            let saved = a
                .get("listen")
                .or(a.get("server"))
                .or(fallback.as_deref())
                .is_some_and(|s| {
                    !s.eq_ignore_ascii_case("local")
                        && !s.contains("://")
                        && !Path::new(s).is_absolute()
                });
            let forwarded = matches!(ep, Endpoint::Local(_)) && (saved || endpoints.len() > 1);
            let transport = if allow_start && !forwarded {
                connect(a, ep).await?
            } else {
                ep.dial(false).await?
            };
            transport.resume_control(limit, kind, token).await
        })
        .await
        .unwrap_or_else(|_| Err(Error::internal("connection timed out")));
        match attempt {
            Ok(c) => return Ok((c, ep.clone())),
            Err(e) => last = Some(e),
        }
    }
    Err(last.unwrap_or_else(|| Error::bad("no endpoints")))
}

pub(super) struct Directories {
    pub state_dir: PathBuf,
    socket_dir: PathBuf,
    custom: bool,
}
pub(super) fn directories(a: &Args, endpoint: &Endpoint) -> Result<Directories> {
    let Endpoint::Local(listen) = endpoint else {
        return Err(Error::bad("expected a local server"));
    };
    let default = ipc::socket_dir();
    let custom = *endpoint != default_endpoint(&default);
    let directory = Path::new(listen)
        .parent()
        .ok_or_else(|| Error::bad("missing socket directory"))?;
    let socket_dir = if custom {
        let name = Path::new(listen)
            .file_name()
            .ok_or_else(|| Error::bad("missing socket name"))?
            .to_string_lossy();
        directory.join(format!(".{name}.mpx"))
    } else {
        default
    };
    let state_dir = a.get("state-dir").map(PathBuf::from).unwrap_or_else(|| {
        if custom {
            socket_dir.join("state")
        } else {
            crate::store::state_dir()
        }
    });
    Ok(Directories {
        socket_dir,
        state_dir,
        custom,
    })
}

pub(super) fn extra_listen(a: &Args) -> Result<Vec<String>> {
    a.flags
        .get("extra-listen")
        .into_iter()
        .flatten()
        .map(|s| match Endpoint::parse(s)? {
            Endpoint::Local(path) => Ok(path),
            _ => Err(Error::bad("--extra-listen requires a local endpoint")),
        })
        .collect()
}

pub(super) fn limits(a: &Args) -> Result<Limits> {
    if a.get("socket-mode")
        .is_some_and(|v| !matches!(v, "0600" | "600"))
    {
        return Err(Error::bad("only owner-only sockets are supported"));
    }
    let max = |name: &str, default| -> Result<usize> {
        a.get(name).map_or(Ok(default), |n| {
            n.parse()
                .map_err(|_| Error::bad(format!("--{name} expects a non-negative integer")))
        })
    };
    let defaults = Limits::default();
    Ok(Limits {
        sessions: max("max-sessions", defaults.sessions)?,
        windows: max("max-windows", defaults.windows)?,
        panes: max("max-panes", defaults.panes)?,
        blocks: max("max-blocks", defaults.blocks)?,
    })
}

pub async fn run(a: &Args, endpoint: &Endpoint) -> Result<()> {
    let Endpoint::Local(listen) = endpoint else {
        return Err(Error::bad("server run requires a local socket"));
    };
    let Directories {
        socket_dir,
        state_dir,
        custom,
    } = directories(a, endpoint)?;
    let mut config = match a.get("config") {
        Some(path) if path.ends_with(".lua") => crate::config::Config::default(),
        Some(path) => crate::config::Config::load_file(Path::new(path))?,
        None if custom => crate::config::Config::default(),
        None => crate::cli::load_config(None).map_err(Error::bad)?,
    };
    let home = std::env::home_dir().unwrap_or(std::env::current_dir()?);
    super::terminfo::configure(&home, &mut config.session.default_terminal)?;
    let shell = crate::daemon::plan::default_shell(
        config.session.default_shell.as_deref(),
        std::env::var("SHELL").ok().as_deref(),
    );
    let opts = ServerOptions {
        listen: listen.clone(),
        search: std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .filter(|p| p.is_absolute())
            .collect(),
        extra_listen: extra_listen(a)?,
        runtime_dir: std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from),
        socket_dir,
        state_dir,
        config,
        shell,
        restore: a.enabled("restore"),
        exit_empty: a.flag("exit-empty"),
        no_fs: a.flag("no-fs"),
        home,
        script_path: match a.get("config") {
            Some(p) if p.ends_with(".lua") => Some(PathBuf::from(p)),
            Some(_) => None,
            None => crate::rex::script::default_path(),
        },
        limits: limits(a)?,
    };
    let log = crate::rex::logs::Log::new(a, &opts.state_dir, &opts.endpoint())?;
    let activated = std::env::var("LISTEN_PID").as_deref() == Ok(&std::process::id().to_string());
    if activated && std::env::var("LISTEN_FDS").as_deref() != Ok("1") {
        return Err(Error::bad("server expects exactly one activation socket"));
    }
    let restartable = a.desktop_restartable(activated);
    crate::rex::server::serve_with_log(opts, shutdown_signal(), Some(log), activated, restartable)
        .await
}

pub(super) async fn shutdown_signal() {
    #[cfg(unix)]
    if let Ok(mut term) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
    {
        tokio::select! {
            _=term.recv()=>(),
            _=tokio::signal::ctrl_c()=>(),
        }
        return;
    }
    let _ = tokio::signal::ctrl_c().await;
}

pub(super) const SERVER_FLAGS: &[&str] = &[
    "extra-listen",
    "config",
    "state-dir",
    "restore",
    "exit-empty",
    "no-fs",
    "socket-mode",
    "max-sessions",
    "max-windows",
    "max-panes",
    "max-blocks",
    "log-format",
    "log-level",
    "log-max-size",
    "verbose",
];

impl Args {
    /// A desktop launch can reproduce a detached server with the ordinary
    /// defaults. Do not silently drop restrictions or replace a service.
    pub fn desktop_restartable(&self, activated: bool) -> bool {
        !activated
            && self.word(0) == "server"
            && self.word(1) == "run"
            && self.flag("detached-log")
            && !SERVER_FLAGS.iter().any(|key| self.flags.contains_key(*key))
    }

    /// Use the same state directory as the upcoming launch. A different
    /// host or a missing catalog cannot be restarted from this desktop.
    /// After a stop reply the old process may still hold the catalog lock.
    pub fn restart_ready(&self, endpoint: &Endpoint, host: &str, stopped: bool) -> Result<bool> {
        let root = directories(self, endpoint)?.state_dir.join("rex");
        if crate::rex::persist::existing_id(&root)?.as_deref() != Some(host) {
            return Err(Error::conflict(
                "The server uses a different state directory.",
            ));
        }
        Ok(!stopped || crate::rex::persist::try_lease(&root)?.is_some())
    }
}

fn launch(a: &Args, endpoint: &Endpoint, env: &[(String, String)]) -> Result<std::process::Child> {
    let exe = std::env::current_exe()?;
    let mut cmd = Command::new(&exe);
    cmd.args([
        "server",
        "run",
        "--listen",
        &endpoint.uri(),
        "--detached-log",
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::piped())
    .env_remove("REX_BLOCK")
    .env_remove("REX_CLIENT")
    .env_remove("MPX_REX_SERVER")
    .env_remove("REX_SERVER")
    .env_remove("MPX_SESSION")
    .env_remove("MPX_PANE")
    .env_remove("MPX_PANE_ID")
    .env_remove("MPX_ENDPOINT")
    .env_remove("TMUX");
    for &key in SERVER_FLAGS {
        for value in a.flags.get(key).into_iter().flatten() {
            cmd.arg(format!("--{key}={value}"));
        }
    }
    for (key, value) in env {
        cmd.env(key, value);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // SAFETY: setsid is async-signal-safe and this closure touches no
        // allocator, locks, or shared application state in the child.
        unsafe {
            cmd.pre_exec(|| {
                if libc::setsid() == -1 {
                    Err(std::io::Error::last_os_error())
                } else {
                    Ok(())
                }
            });
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0000_0208); // DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP
    }
    Ok(cmd.spawn()?)
}

pub(crate) async fn open_native(target: &crate::cli::Resolved) -> std::result::Result<(), String> {
    let local = default_endpoint(&target.socket_dir);
    let mut args = Args::default();
    if std::env::var("REX_AUTOSTART").as_deref() == Ok("0") {
        args.flags.insert("autostart".into(), vec!["false".into()]);
    }
    let state_dir = std::path::absolute(&target.state_dir).map_err(|e| e.to_string())?;
    let config = target
        .config_path
        .as_ref()
        .map(std::path::absolute)
        .transpose()
        .map_err(|e| e.to_string())?;
    let request = serde_json::json!({
        "name": target.session,
        "fresh": target.no_restore,
        "settings": {
            "state_dir": state_dir.to_str().ok_or("session state path is not UTF-8")?,
            "config": config.as_deref().map(|p| p.to_str().ok_or("session config path is not UTF-8")).transpose()?,
        },
    });
    let (mut control, _) = open(&args, &[local], "cli", true)
        .await
        .map_err(|e| e.message)?;
    let result = control.call("session.mpx_open_native", request).await;
    control.close().await;
    result.map(|_| ()).map_err(|e| {
        if e.code == "method_not_found" {
            "the running mpx server is too old to start native sessions; restart it with the new mpx build".into()
        } else {
            e.message
        }
    })
}

pub async fn connect(a: &Args, ep: &Endpoint) -> Result<Transport> {
    let start = a.word(0) == "server" && a.word(1) == "start";
    let env = if start {
        super::create::environment(a)?
    } else {
        Vec::new()
    };
    let autostart = start
        || (a.enabled("autostart")
            && !(a.word(0) == "server" && matches!(a.word(1), "status" | "stop")));
    match ep.dial(autostart).await {
        Ok(transport) => {
            if !env.is_empty() {
                let keys = env
                    .iter()
                    .map(|(k, _)| k.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                eprintln!(
                    "The server was not started by this process. Environment unchanged for {keys}."
                );
            }
            return Ok(transport);
        }
        Err(e) if e.code == "socket_unavailable" && !autostart => {
            let address = match ep {
                Endpoint::Local(path) => super::output::clean(path),
                _ => return Err(e),
            };
            let message =
                format!("no Rex server is running at {address}, and autostart is disabled");
            if a.word(0) == "server" || a.word(1) == "autostart-status" {
                return Err(Error::internal(format!(
                    "rex server is not running\n{message}"
                )));
            }
            if a.word(0) == "__internal" {
                return Err(Error::internal(message));
            }
            return Err(Error {
                code: "server_unavailable",
                status: 503,
                message,
            });
        }
        // Access errors must never trigger replacement of a live socket.
        Err(e) if e.code != "socket_unavailable" => return Err(e),
        Err(_) => (),
    }
    let mut child = launch(a, ep, &env)?;
    let deadline = Instant::now() + a.timeout()?.min(Duration::from_secs(10));
    loop {
        if let Ok(transport) = ep.dial(false).await {
            return Ok(transport);
        }
        if let Some(status) = child.try_wait()? {
            use std::io::Read;
            let mut diagnostic = String::new();
            if let Some(pipe) = child.stderr.take() {
                let _ = pipe.take(4096).read_to_string(&mut diagnostic);
            }
            return Err(Error::internal(format!(
                "could not start {} ({status}): {}",
                ep.uri(),
                diagnostic.trim()
            )));
        }
        if Instant::now() >= deadline {
            return Err(Error::internal(format!("timed out starting {}", ep.uri())));
        }
        sleep(Duration::from_millis(15)).await;
    }
}

// A peer can close while the SSH client still holds stdin open. Tokio's
// blocking stdin reader would then keep runtime shutdown waiting forever.
// This command owns stdin until process exit. Bound the relay independently
// of the remote socket's capacity and let the process exit on remote EOF.
pub(super) fn relay_input() -> Result<tokio::sync::mpsc::Receiver<std::io::Result<Vec<u8>>>> {
    use std::io::Read;
    let (tx, stdin) = tokio::sync::mpsc::channel::<std::io::Result<Vec<u8>>>(4);
    std::thread::Builder::new()
        .name("ssh-stdin".into())
        .spawn(move || {
            let mut input = std::io::stdin().lock();
            let mut buf = [0; 16384];
            loop {
                match input.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        if tx.blocking_send(Ok(buf[..n].to_vec())).is_err() {
                            break;
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(e) => {
                        let _ = tx.blocking_send(Err(e));
                        break;
                    }
                }
            }
        })?;
    Ok(stdin)
}

pub async fn dial(transport: Transport) -> Result<()> {
    use tokio::io::AsyncWriteExt;
    let mut stream = transport.stream;
    let (mut reader, mut writer) = tokio::io::split(&mut stream);
    let mut stdin = relay_input()?;
    let mut stdout = tokio::io::stdout();
    let upstream = async {
        while let Some(chunk) = stdin.recv().await {
            writer.write_all(&chunk?).await?;
        }
        writer.shutdown().await
    };
    let downstream = tokio::io::copy(&mut reader, &mut stdout);
    tokio::pin!(downstream);
    tokio::select! {
        r=&mut downstream=>{r?;}
        r=upstream=>{r?;downstream.await?;}
    }
    Ok(())
}

/// The standard stop RPC intentionally replies before shutdown. Wait for
/// the server's catalog lease rather than probing a socket that could be
/// owned by systemd and start a second process.
pub(super) async fn stop_and_discard(a: &Args, endpoints: &[Endpoint]) -> Result<i32> {
    use crate::rex::persist;
    use serde_json::json;
    use std::io::ErrorKind;
    let [ep @ Endpoint::Local(path)] = endpoints else {
        return Err(Error::bad("--discard requires a single local endpoint"));
    };
    let root = directories(a, ep)?.state_dir.join("rex");
    let limit = a.timeout()?;
    let transport = tokio::time::timeout(limit, Transport::local(path))
        .await
        .map_err(|_| Error::internal("connection timed out"))?;
    let running = match transport {
        Ok(t) => Some(t),
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused) => None,
        Err(e) => return Err(e.into()),
    };
    let Some(host) = persist::existing_id(&root)? else {
        if running.is_some() {
            return Err(Error::conflict(
                "missing mpx host identity, specify the server's --state-dir",
            ));
        }
        return Ok(0);
    };
    let mut stopping = false;
    if let Some(transport) = running {
        let mut c = tokio::time::timeout(limit, transport.control(limit, "cli"))
            .await
            .map_err(|_| Error::internal("server handshake timed out"))??;
        let status = c.call("server.status", json!({})).await?;
        if status["host_id"] != host {
            c.close().await;
            return Err(Error::conflict("--state-dir belongs to a different server"));
        }
        let result = c
            .call("server.stop", json!({"if_idle":a.flag("if-idle")}))
            .await;
        c.close().await;
        result?;
        stopping = true;
    }
    let start = Instant::now();
    let lease = loop {
        if let Some(guard) = persist::try_lease(&root)? {
            break guard;
        }
        if !stopping || start.elapsed() >= limit {
            return Err(Error::conflict(
                "state directory is still in use, saved sessions retained",
            ));
        }
        sleep(Duration::from_millis(12)).await;
    };
    persist::discard(&root, &host, &lease)?;
    Ok(0)
}
