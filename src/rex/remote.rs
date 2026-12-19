//! Control client for local IPC and explicitly selected SSH hosts. The SSH
//! transport never accepts a shell command from a peer or a saved host label.
mod addresses;
pub use addresses::ConnectionAddress;
#[cfg(unix)]
pub use addresses::tailscale_ips;
mod interactive;
pub(super) use interactive::Progress;
mod ordered;
use super::{CONTROL, Error, MAX_MESSAGE, REVISION, Result};
use crate::ipc::{self, AsyncStream};
use futures_util::{SinkExt, StreamExt};
pub(super) use ordered::{INPUT_WINDOW, RESIZE, WRITE};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::io::{self, AsyncReadExt};
use tokio::process::{Child, Command};
use tokio::time::timeout;
use tokio_tungstenite::{
    WebSocketStream, client_async_with_config,
    tungstenite::{
        Message,
        client::IntoClientRequest,
        http::{HeaderValue, header},
        protocol::{CloseFrame, WebSocketConfig, frame::coding::CloseCode},
    },
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Endpoint {
    Local(String),
    Ssh(String),
    /// Chosen on this device only. Endpoint URIs never include this setting.
    SshWithAgent(String, AgentSocket),
}

/// A local OpenSSH agent. Never interpolate this path into ssh_config,
/// the remote helper's command line or another user's saved endpoint.
#[derive(Clone, PartialEq, Eq)]
pub struct AgentSocket(String);

impl std::fmt::Debug for AgentSocket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AgentSocket(..)")
    }
}

impl AgentSocket {
    pub fn parse(path: &str) -> Result<Self> {
        if !Path::new(path).is_absolute() || path.len() > 4096 || path.contains(char::is_control) {
            return Err(Error::bad("Enter the full path to the SSH agent socket."));
        }
        Ok(Self(path.to_owned()))
    }

    /// Use a process-local environment variable so spaces and percent
    /// signs in a socket name stay literal. OpenSSH handles key selection.
    pub fn client(&self) -> Command {
        let mut client = Command::new("ssh");
        client
            .arg("-oIdentityAgent=SSH_AUTH_SOCK")
            .env("SSH_AUTH_SOCK", &self.0);
        client
    }

    pub fn apply(&self, endpoints: &mut [Endpoint]) {
        for ep in endpoints {
            if let Endpoint::Ssh(uri) | Endpoint::SshWithAgent(uri, _) = ep {
                *ep = Endpoint::SshWithAgent(std::mem::take(uri), self.clone());
            }
        }
    }
}

/// A suggested login for this machine. The phone may need a different
/// hostname or port, for example when connecting through a VPN.
#[cfg(unix)]
pub fn local_ssh_target() -> String {
    let host = crate::format::host_name();
    // SAFETY: getuid takes no arguments and always returns the caller's uid.
    match crate::account::username(unsafe { libc::getuid() }) {
        Some(user) => format!("{user}@{host}"),
        None => host,
    }
}

impl Endpoint {
    pub fn is_ssh(&self) -> bool {
        matches!(self, Self::Ssh(_) | Self::SshWithAgent(..))
    }

    /// A local tunnel can also be a Unix socket. Only share a path which
    /// the connected server confirms is one of its own listeners.
    pub fn is_local_listener(&self, status: &Value) -> bool {
        if !matches!(self, Self::Local(_)) {
            return false;
        }
        let uri = self.uri();
        status["listeners"]
            .as_array()
            .is_some_and(|listeners| listeners.iter().any(|l| l["endpoint"] == uri))
    }

    /// Pin Rex to this Unix socket. With only a hostname, the SSH login's
    /// default rex command can select or start a different server.
    /// Unix clients forward explicit sockets without a remote helper; Windows
    /// clients currently require the remote Rex helper.
    pub fn phone_address(&self, target: &str) -> Result<String> {
        let Self::Local(socket) = self else {
            return Err(Error::bad("Use the socket on the SSH host"));
        };
        if !socket.starts_with('/')
            || socket.len() < 2
            || socket.ends_with('/')
            || socket.split('/').any(|part| matches!(part, "." | ".."))
        {
            return Err(Error::bad(
                "A Unix socket with an absolute path is required",
            ));
        }
        let target = target.trim();
        let target = target.strip_prefix("ssh://").unwrap_or(target);
        if target.contains('/') {
            return Err(Error::bad("Enter the SSH login and host without a path"));
        }
        let uri = format!("ssh://{target}{socket}");
        destination(&uri)?;
        Ok(uri)
    }

    /// An address given directly on the command line, or None for a saved name.
    pub fn direct(s: &str) -> Result<Option<Self>> {
        if s.contains("://") || Path::new(s).is_absolute() {
            Self::parse(s).map(Some)
        } else if s.contains([':', '@']) {
            Self::parse(&format!("ssh://{s}")).map(Some)
        } else {
            Ok(None)
        }
    }

    pub fn parse(address: &str) -> Result<Self> {
        if address.starts_with("ssh://") {
            ssh_args(address, true)?;
            return Ok(Self::Ssh(address.into()));
        }
        #[cfg(unix)]
        let local = address.strip_prefix("unix://").unwrap_or(address);
        #[cfg(windows)]
        let local = address.strip_prefix("npipe://").unwrap_or(address);
        if !std::path::Path::new(local).is_absolute() || local.contains(char::is_control) {
            return Err(Error::bad(
                "expected a local socket or ssh://[user@]host[:port]",
            ));
        }
        ipc::check_endpoint(local)?;
        Ok(Self::Local(local.into()))
    }

    pub fn uri(&self) -> String {
        match self {
            Self::Ssh(s) | Self::SshWithAgent(s, _) => s.clone(),
            Self::Local(path) if cfg!(windows) => format!("npipe://{path}"),
            Self::Local(path) => format!("unix://{path}"),
        }
    }

    pub async fn dial(&self, autostart: bool) -> Result<Transport> {
        self.dial_channel(autostart, None).await
    }

    async fn dial_channel(
        &self,
        autostart: bool,
        mux: Option<(&Channels, bool)>,
    ) -> Result<Transport> {
        match self {
            Self::Local(path) => Transport::local(path).await.map_err(|error| {
                use std::io::ErrorKind;
                match error.kind() {
                    ErrorKind::NotFound | ErrorKind::ConnectionRefused => Error {
                        status: 503,
                        code: "socket_unavailable",
                        message: "No server at this address. Check the server or tunnel.".into(),
                    },
                    ErrorKind::PermissionDenied => {
                        Error::internal("Access denied. Check the account and socket permissions.")
                    }
                    _ => error.into(),
                }
            }),
            Self::Ssh(address) | Self::SshWithAgent(address, _) => {
                #[cfg(unix)]
                if !destination(address)?.1.is_empty() {
                    let forward = SshSocket::open(self, Duration::from_secs(9)).await?;
                    let mut transport = Transport::local(forward.path()).await?;
                    transport.forward = Some(forward);
                    return Ok(transport);
                }
                let args = channel_args(address, autostart, mux)?;
                let home = mux.map(|(m, _)| m.home.clone()).unwrap_or_default();
                let agent = match self {
                    Self::SshWithAgent(_, agent) => Some(agent.clone()),
                    _ => None,
                };
                Transport::ssh(SshLaunch { args, home, agent })
            }
        }
    }
}

const NO_REX: &str =
    "The remote shell cannot find rex on PATH or in ~/.local/bin. Install the mpx rex entry point.";

/// Return only a fixed explanation. Even a seemingly innocuous SSH
/// error may include terminal escapes, paths or credential details.
pub fn ssh_diagnostic(bytes: &[u8]) -> &'static str {
    let s = String::from_utf8_lossy(&bytes[..bytes.len().min(8192)]).to_ascii_lowercase();
    if s.contains("identification has changed")
        || s.contains("host key for") && s.contains("has changed")
    {
        "SSH host key changed. Verify the host with its administrator before reconnecting."
    } else if s.contains("host key verification") || s.contains("strict checking") {
        "Unknown SSH host key. Verify and enroll it with OpenSSH first."
    } else if s.contains("permission denied") || s.contains("authentication failed") {
        "SSH key authentication failed. Check the account and public key."
    } else if s.contains("could not resolve")
        || s.contains("refused")
        || s.contains("timed out")
        || s.contains("unreachable")
        || s.contains("no route")
    {
        "SSH host unreachable. Check the destination, port and network."
    } else if s.contains("rex: command not found")
        || s.contains("command not found: rex")
        || s.contains("rex: not found")
        || s.contains("rex: no such file")
    {
        NO_REX
    } else if s.contains("server is not running") || s.contains("no rex server is running") {
        "The remote server is not running. Select the host to start it."
    } else {
        "SSH connection ended before the Rex handshake. Check the remote helper and API revision."
    }
}

/// Separate the host from the optional absolute socket path. SSH joins its
/// remote argv with spaces before invoking the login shell, so the only
/// interpolated value is constrained to a portable path alphabet.
pub fn ssh_args(uri: &str, autostart: bool) -> Result<Vec<String>> {
    channel_args(uri, autostart, None)
}

// Each interactive workspace has its own ephemeral OpenSSH master, scoped
// to one validated destination. Never adopt a user's existing master. That
// connection could have different host checks or forwarding permissions.
struct Channels {
    socket: Option<(tempfile::TempDir, String)>,
    home: Arc<AtomicBool>,
}

impl Channels {
    #[cfg(unix)]
    fn socket(root: &Path) -> Option<(tempfile::TempDir, String)> {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::Builder::new()
            .prefix("mpx-")
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir_in(root)
            .ok()?;
        let path = directory.path().join("ssh");
        let path = path.to_str()?;
        // Reserve space for ssh's temporary socket suffix. Reject tokens,
        // whitespace, environment expansion and relative config paths.
        if path.len() > 80
            || !path.starts_with('/')
            || !path
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"/._-".contains(&b))
        {
            return None;
        }
        Some((directory, path.to_owned()))
    }
}

pub(super) fn destination(uri: &str) -> Result<(&str, &str, &str)> {
    let rest = uri
        .strip_prefix("ssh://")
        .ok_or_else(|| Error::bad("expected ssh URI"))?;
    let (target, path) = rest.split_once('/').unwrap_or((rest, ""));
    if target.is_empty()
        || target.starts_with('-')
        || target.len() > 255
        || target.matches('@').count() > 1
        || !target
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-@[]:".contains(&b))
    {
        return Err(Error::bad("invalid SSH target"));
    }
    // A profile stores and displays this URI verbatim. Reject password
    // syntax before the address can reach the profile or the ssh argv.
    let host = if let Some((user, host)) = target.split_once('@') {
        if user.is_empty() || user.contains([':', '[', ']']) {
            return Err(Error::bad("use an SSH login name without a password"));
        }
        host
    } else {
        target
    };
    let (name, suffix) = if let Some(v) = host.strip_prefix('[') {
        let (ipv6, rest) = v
            .split_once(']')
            .ok_or_else(|| Error::bad("invalid SSH address"))?;
        if ipv6.parse::<std::net::Ipv6Addr>().is_err() {
            return Err(Error::bad("invalid IPv6 host"));
        }
        (ipv6, rest)
    } else {
        if host.contains(['[', ']']) {
            return Err(Error::bad("invalid SSH host"));
        }
        host.split_at(host.find(':').unwrap_or(host.len()))
    };
    if name.is_empty()
        || name.starts_with('-')
        || (!suffix.is_empty()
            && suffix
                .strip_prefix(':')
                .and_then(|n| n.parse::<u16>().ok())
                .is_none_or(|n| n == 0))
    {
        return Err(Error::bad("invalid SSH host or port"));
    }
    if path.len() > 255
        || !path
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/._-".contains(&b))
    {
        return Err(Error::bad("invalid SSH socket path"));
    }
    Ok((target, path, name))
}

pub(super) fn ssh_options() -> Vec<String> {
    channel_options(None)
}

fn channel_options(mux: Option<(&Channels, bool)>) -> Vec<String> {
    let mut args = [
        "-T",
        "-x",
        "-oBatchMode=yes",
        "-oPreferredAuthentications=publickey",
        "-oStrictHostKeyChecking=yes",
        "-oUpdateHostKeys=no",
        "-oForwardAgent=no",
        "-oClearAllForwardings=yes",
        "-oControlPersist=no",
        "-oPermitLocalCommand=no",
        "-oConnectTimeout=8",
        "-oServerAliveInterval=15",
        "-oServerAliveCountMax=3",
    ]
    .map(String::from)
    .to_vec();
    let mux = mux.and_then(|(c, primary)| Some((&c.socket.as_ref()?.1, primary)));
    let master = mux.is_some_and(|(_, primary)| primary);
    args.push(
        if master {
            "-oControlMaster=yes"
        } else {
            "-oControlMaster=no"
        }
        .into(),
    );
    args.push(format!(
        "-oControlPath={}",
        mux.map_or("none", |(path, _)| path.as_str())
    ));
    args
}

fn channel_args(uri: &str, autostart: bool, mux: Option<(&Channels, bool)>) -> Result<Vec<String>> {
    let (target, path, _) = destination(uri)?;
    let mut args = channel_options(mux);
    args.push("--".into());
    args.extend([format!("ssh://{target}"), "rex".into()]);
    if !path.is_empty() {
        args.extend(["-S".into(), format!("unix:///{path}")]);
    }
    args.push(format!("--autostart={autostart}"));
    args.extend(["__internal".into(), "dial-stdio".into()]);
    Ok(args)
}

/// An owned, private local forwarding socket for an explicit SSH socket URI.
/// Dropping this value terminates OpenSSH and removes the local socket.
#[cfg(unix)]
pub struct SshSocket {
    _child: Child,
    _directory: tempfile::TempDir,
    path: String,
}

#[cfg(unix)]
impl SshSocket {
    pub async fn open(endpoint: &Endpoint, limit: Duration) -> Result<Self> {
        let (uri, agent) = match endpoint {
            Endpoint::Ssh(uri) => (uri, None),
            Endpoint::SshWithAgent(uri, agent) => (uri, Some(agent)),
            Endpoint::Local(_) => return Err(Error::bad("An SSH socket address is required")),
        };
        let (target, remote, _) = destination(uri)?;
        if remote.is_empty() {
            return Err(Error::bad("An explicit SSH socket path is required"));
        }
        timeout(limit, async {
            // A short, private path is necessary for Unix-domain socket limits.
            let (directory, control) = Channels::socket(Path::new("/tmp"))
                .ok_or_else(|| Error::internal("Cannot create a private SSH socket directory"))?;
            let path = directory
                .path()
                .join("forward")
                .to_string_lossy()
                .into_owned();
            let mut args = ssh_options();
            // The master must clear configured forwards. Request our forward
            // separately: ClearAllForwardings also clears command-line -L.
            for arg in &mut args {
                if arg == "-oControlMaster=no" {
                    *arg = "-oControlMaster=yes".into();
                } else if arg == "-oControlPath=none" {
                    *arg = format!("-oControlPath={control}");
                }
            }
            args.extend([
                "-oForkAfterAuthentication=no".into(),
                "-N".into(),
                "--".into(),
                format!("ssh://{target}"),
            ]);
            let mut child = agent
                .map_or_else(|| Command::new("ssh"), AgentSocket::client)
                .args(args)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .kill_on_drop(true)
                .spawn()?;
            let mut stderr = child.stderr.take().unwrap();
            let diagnostics = tokio::spawn(async move {
                let mut sample = Vec::new();
                let _ = (&mut stderr).take(8192).read_to_end(&mut sample).await;
                let reason = ssh_diagnostic(&sample);
                let _ = io::copy(&mut stderr, &mut io::sink()).await;
                reason
            });
            loop {
                if child.try_wait()?.is_some() {
                    let reason = timeout(Duration::from_millis(150), diagnostics)
                        .await
                        .ok()
                        .and_then(|r| r.ok())
                        .unwrap_or_else(|| ssh_diagnostic(&[]));
                    return Err(Error::internal(reason));
                }
                use std::os::unix::fs::FileTypeExt;
                if std::fs::symlink_metadata(&control)
                    .is_ok_and(|metadata| metadata.file_type().is_socket())
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            // Do not load user configuration a second time: the authenticated
            // master already applied it, and this request must add only -L.
            let mut request = Command::new("ssh")
                .args([
                    "-F",
                    "/dev/null",
                    "-S",
                    &control,
                    "-O",
                    "forward",
                    "-L",
                    &format!("{path}:/{remote}"),
                    "--",
                    &format!("ssh://{target}"),
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .kill_on_drop(true)
                .spawn()?;
            if !request.wait().await?.success() {
                return Err(Error::internal("SSH could not forward the remote socket"));
            }
            Ok(Self {
                _child: child,
                _directory: directory,
                path,
            })
        })
        .await
        .map_err(|_| Error::internal("SSH socket forwarding timed out"))?
    }

    pub fn path(&self) -> &str {
        &self.path
    }
}

#[cfg(unix)]
type ForwardOwner = SshSocket;
#[cfg(windows)]
type ForwardOwner = ();

struct SshLaunch {
    args: Vec<String>,
    home: Arc<AtomicBool>,
    agent: Option<AgentSocket>,
}

pub struct Transport {
    pub stream: Box<dyn AsyncStream>,
    // Keep the process alive only as long as this connection.
    child: Option<Child>,
    diagnostics: Option<tokio::task::JoinHandle<&'static str>>,
    retry: Option<SshLaunch>,
    forward: Option<ForwardOwner>,
}

type Socket = WebSocketStream<Box<dyn AsyncStream>>;

/// In-memory client credential for one verified route. Never serialize it
/// with profiles, expose it in diagnostics, or try it on a fallback host.
#[derive(Clone)]
pub struct Reconnect {
    endpoint: Endpoint,
    pub(super) instance: String,
    token: String,
}

impl std::fmt::Debug for Reconnect {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Reconnect(..)")
    }
}

impl Reconnect {
    pub(super) fn token_for(&self, endpoint: &Endpoint) -> Option<&str> {
        (endpoint == &self.endpoint).then_some(&self.token)
    }
}

pub struct Control {
    socket: Socket,
    _child: Option<Child>,
    _forward: Option<ForwardOwner>,
    pub welcome: Value,
    serial: u64,
    cli: bool,
    events: VecDeque<Value>,
    receipts: VecDeque<ordered::Receipt>,
    pub timeout: Duration,
    channels: Option<Arc<Channels>>,
}

impl Transport {
    fn ssh(mut launch: SshLaunch) -> Result<Self> {
        // OpenSSH executes the fixed command in the remote login shell.
        // Probe exactly one alternate executable, only after a failure
        // before HELLO. Never derive a command from stderr or a host label.
        let alternate = launch.home.load(Ordering::Relaxed);
        if alternate {
            let executable = launch
                .args
                .iter_mut()
                .find(|s| *s == "rex")
                .expect("fixed SSH command");
            *executable = "~/.local/bin/rex".into();
        }
        let mut child = launch
            .agent
            .as_ref()
            .map_or_else(|| Command::new("ssh"), AgentSocket::client)
            .args(&launch.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        let stream = io::join(child.stdout.take().unwrap(), child.stdin.take().unwrap());
        let mut errors = child.stderr.take().unwrap();
        // A login shell and the remote helper can both write to
        // stderr. Never print that byte stream on the local TTY.
        let diagnostics = tokio::spawn(async move {
            let mut sample = Vec::new();
            let _ = (&mut errors).take(8192).read_to_end(&mut sample).await;
            let reason = ssh_diagnostic(&sample);
            // Continue draining without accumulating an unbounded
            // diagnostic, even if the server remains connected.
            let _ = io::copy(&mut errors, &mut io::sink()).await;
            reason
        });
        Ok(Transport {
            stream: Box::new(stream),
            child: Some(child),
            diagnostics: Some(diagnostics),
            retry: (!alternate).then_some(launch),
            forward: None,
        })
    }

    pub(super) async fn local(path: &str) -> std::io::Result<Self> {
        Ok(Self {
            stream: Box::new(ipc::connect_stream(path).await?),
            child: None,
            diagnostics: None,
            retry: None,
            forward: None,
        })
    }

    async fn upgrade(
        mut self,
        path: &str,
        protocol: &'static str,
    ) -> Result<(Socket, Option<Child>, Option<ForwardOwner>)> {
        loop {
            let mut req = format!("ws://localhost/api/{path}").into_client_request()?;
            req.headers_mut().insert(
                header::SEC_WEBSOCKET_PROTOCOL,
                HeaderValue::from_static(protocol),
            );
            let config = WebSocketConfig::default()
                .read_buffer_size(16384)
                .write_buffer_size(0)
                .max_frame_size(Some(MAX_MESSAGE))
                .max_message_size(Some(MAX_MESSAGE));
            let (socket, response) =
                match client_async_with_config(req, self.stream, Some(config)).await {
                    Ok(connection) => connection,
                    Err(error) => {
                        if let Some(errors) = self.diagnostics {
                            let reason = timeout(Duration::from_millis(150), errors)
                                .await
                                .ok()
                                .and_then(|r| r.ok())
                                .unwrap_or_else(|| ssh_diagnostic(&[]));
                            if reason == NO_REX
                                && let Some(launch) = self.retry
                                && let Some(child) = &mut self.child
                                && let Ok(Ok(status)) =
                                    timeout(Duration::from_millis(150), child.wait()).await
                                && status.code() == Some(127)
                            {
                                launch.home.store(true, Ordering::Relaxed);
                                self = Self::ssh(launch)?;
                                continue;
                            }
                            return Err(Error::internal(reason));
                        }
                        return Err(error.into());
                    }
                };
            if response
                .headers()
                .get(header::SEC_WEBSOCKET_PROTOCOL)
                .is_none_or(|s| s != protocol)
            {
                return Err(Error::bad("server selected the wrong protocol"));
            }
            return Ok((socket, self.child, self.forward));
        }
    }
    pub async fn control(self, duration: Duration, kind: &str) -> Result<Control> {
        self.resume_control(duration, kind, None).await
    }

    /// A control reconnect recovers the client and its claims. It never
    /// restores the old request queue or resends unacknowledged writes.
    pub async fn resume_control(
        self,
        duration: Duration,
        kind: &str,
        token: Option<&str>,
    ) -> Result<Control> {
        let (mut socket, child, forward) = self.upgrade("control", CONTROL).await?;
        let mut hello = json!({"type":"hello","api_revision":REVISION,
            "client":{"kind":kind,"name":"mpx","platform":std::env::consts::OS,"version":env!("CARGO_PKG_VERSION")}});
        if let Some(token) = token {
            hello["reconnect_token"] = json!(token);
        }
        socket.send(Message::text(hello.to_string())).await?;
        let welcome = read(&mut socket).await?;
        if welcome["type"] != "welcome" || welcome["protocol"] != CONTROL {
            return Err(Error::bad("invalid server welcome"));
        }
        Ok(Control {
            socket,
            _child: child,
            _forward: forward,
            welcome,
            timeout: duration,
            serial: 0,
            cli: kind == "cli",
            events: VecDeque::new(),
            receipts: VecDeque::new(),
            channels: None,
        })
    }
}

async fn read(socket: &mut Socket) -> Result<Value> {
    while let Some(msg) = socket.next().await {
        match msg? {
            Message::Text(s) => {
                return serde_json::from_str(&s)
                    .map_err(|_| Error::internal("invalid control message"));
            }
            Message::Ping(_) | Message::Pong(_) => continue,
            _ => break,
        }
    }
    Err(Error::internal("control connection closed"))
}

impl Control {
    pub fn reconnect(&self, endpoint: &Endpoint, instance: &str) -> Option<Reconnect> {
        let token = self.welcome["client"]["reconnect_token"].as_str()?;
        if token.is_empty() || token.len() > 256 || token.contains(char::is_control) {
            return None;
        }
        Some(Reconnect {
            endpoint: endpoint.clone(),
            instance: instance.to_owned(),
            token: token.into(),
        })
    }

    #[cfg(unix)]
    pub(super) async fn group(
        endpoint: &Endpoint,
        start: bool,
        limit: Duration,
        root: &Path,
        kind: &str,
        token: Option<&str>,
    ) -> Result<Self> {
        let channels = Arc::new(Channels {
            socket: Channels::socket(root),
            home: Arc::default(),
        });
        let transport = endpoint
            .dial_channel(start, Some((&channels, true)))
            .await?;
        let mut control = transport.resume_control(limit, kind, token).await?;
        control.channels = Some(channels);
        Ok(control)
    }

    pub(super) fn terminal_route(&self, ep: &Endpoint) -> TerminalRoute {
        TerminalRoute {
            ep: ep.clone(),
            channels: self.channels.clone(),
            reflow: self.welcome["limits"]["mpx_reflow"] == super::REFLOW,
        }
    }

    #[cfg(unix)]
    pub(super) async fn relay(&self, ep: &Endpoint) -> Result<Transport> {
        ep.dial_channel(false, self.channels.as_deref().map(|c| (c, false)))
            .await
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    pub(super) async fn display(&mut self, endpoint: &Endpoint) -> Option<tokio::net::UnixStream> {
        // This is also an ordering barrier. Don't let a newly borrowed
        // keyboard overtake a queued write or an unacknowledged paste.
        let render = &self.welcome["limits"]["mpx_local_render"];
        if render["version"] != 1
            || render["client_pid"] != std::process::id()
            || !self.receipts.is_empty()
            || !self.events.is_empty()
        {
            return None;
        }
        let control: &dyn std::any::Any = self.socket.get_ref().as_ref();
        let local = control.downcast_ref::<tokio::net::UnixStream>()?;
        let pid = u32::try_from(render["server_pid"].as_u64()?).ok()?;
        timeout(
            Duration::from_millis(35),
            super::display::connect(endpoint, local, pid),
        )
        .await
        .ok()?
    }

    pub async fn call(&mut self, method: &str, payload: Value) -> Result<Value> {
        timeout(self.timeout, self.exchange(method, payload))
            .await
            .map_err(|_| Error::internal("request timed out, its outcome is unknown"))?
    }

    async fn request(&mut self, method: &str, payload: Value) -> Result<String> {
        #[derive(serde::Serialize)]
        struct Request<'a> {
            r#type: &'static str,
            id: &'a str,
            method: &'a str,
            payload: Value,
        }
        self.serial += 1;
        let id = format!("control-{}", self.serial);
        let request = Request {
            r#type: "request",
            id: &id,
            method,
            payload,
        };
        self.socket
            .send(Message::text(serde_json::to_string(&request)?))
            .await?;
        Ok(id)
    }

    fn queue_event(&mut self, v: Value) -> Result<()> {
        if self.events.len() >= 512 {
            return Err(Error::internal("client event backlog exceeded"));
        }
        self.events.push_back(v);
        Ok(())
    }

    async fn exchange(&mut self, method: &str, payload: Value) -> Result<Value> {
        self.drain_terminal().await?;
        let id = self.request(method, payload).await?;
        self.reply(&id).await
    }

    /// Independent, connection-local setup calls. Only use the joint
    /// deadline when the server guarantees both replies in request order.
    /// A failure during bootstrap closes the whole connection.
    pub(super) async fn bootstrap(
        &mut self,
        session: Value,
        keys: Value,
    ) -> Result<(Value, Value)> {
        if self.welcome["limits"]["mpx_ordered_bootstrap"] != true {
            return Ok((
                self.call("session.bootstrap", session).await?,
                self.call("client.keymap", keys).await?,
            ));
        }
        timeout(self.timeout, async {
            let view = self.request("session.bootstrap", session).await?;
            let shortcuts = self.request("client.keymap", keys).await?;
            Ok((self.reply(&view).await?, self.reply(&shortcuts).await?))
        })
        .await
        .map_err(|_| Error::internal("workspace setup timed out"))?
    }

    async fn reply(&mut self, id: &str) -> Result<Value> {
        loop {
            let v = read(&mut self.socket).await?;
            if v["type"] == "event" {
                self.queue_event(v)?;
            } else {
                return response(v, id).map_err(|mut e| {
                    if self.cli {
                        e.message = format!("stream response {id:?} failed: {}", e.message);
                    }
                    e
                });
            }
        }
    }

    pub(super) fn queued_events(&self) -> impl Iterator<Item = &Value> {
        self.events.iter()
    }

    pub async fn next_event(&mut self) -> Result<Value> {
        if let Some(v) = self.events.pop_front() {
            return Ok(v);
        }
        loop {
            if self.receipts.is_empty() {
                return read(&mut self.socket).await;
            }
            if let Some(v) = self.terminal_response().await? {
                return Ok(v);
            }
        }
    }

    pub async fn close(&mut self) {
        let _ = timeout(Duration::from_millis(250), self.drain_terminal()).await;
        self.close_transport().await;
    }

    /// After an invalid receipt the queue is unusable. Close immediately
    /// if the socket still works, without waiting on further receipts.
    pub(super) async fn close_transport(&mut self) {
        let _ = timeout(Duration::from_millis(250), async {
            self.socket
                .close(Some(CloseFrame {
                    code: CloseCode::Normal,
                    reason: "".into(),
                }))
                .await?;
            // A pipe write only hands bytes to OpenSSH. Wait for the peer's
            // acknowledgement before dropping the kill-on-drop child.
            if self._child.is_some() {
                while let Some(Ok(message)) = self.socket.next().await {
                    if message.is_close() {
                        break;
                    }
                }
            }
            Ok::<_, tokio_tungstenite::tungstenite::Error>(())
        })
        .await;
    }
}

fn response(mut v: Value, id: &str) -> Result<Value> {
    if v["type"] != "response" || v["id"] != id {
        return Err(Error::internal("unexpected response"));
    }
    if let Some(e) = v.get("error").filter(|v| !v.is_null()) {
        let message: String = e["message"]
            .as_str()
            .unwrap_or("method failed")
            .chars()
            .filter(|c| !c.is_control())
            .take(280)
            .collect();
        let code = e["code"]
            .as_str()
            .filter(|v| v.len() < 64 && v.bytes().all(|b| b == b'_' || b.is_ascii_lowercase()))
            .unwrap_or("internal");
        let status = e["status"]
            .as_u64()
            .filter(|v| (400..600).contains(v))
            .unwrap_or(500) as u16;
        return Err(Error {
            status,
            code: match code {
                "bad_request" => "bad_request",
                "conflict" => "conflict",
                "not_found" => "not_found",
                "method_not_found" => "method_not_found",
                "session_not_found" => "session_not_found",
                "client_unavailable" => "client_unavailable",
                "refused" => "refused",
                "not_supported" => "not_supported",
                "timeout" => "timeout",
                _ => "internal",
            },
            message: format!("{message} (status={status} code={code})"),
        });
    }

    Ok(v.get_mut("payload").map(Value::take).unwrap_or_default())
}

/// A ticket belongs to the authenticated control connection. The data
/// transport has an independent read budget and never carries user input.
pub struct Data {
    socket: Socket,
    _child: Option<Child>,
    _forward: Option<ForwardOwner>,
    pub nonce: u64,
    pub received: u64,
    token: [u8; 16],
}

/// A single attempt to reopen a terminal after losing its transport.
/// Retain in memory only, together with the corresponding terminal state.
pub struct Suspended {
    token: [u8; 16],
    received: u64,
}

impl Suspended {
    pub async fn resume(self, ep: &Endpoint, limit: Duration) -> Result<Data> {
        let mut bytes = vec![2];
        bytes.extend(self.token);
        bytes.extend(self.received.to_le_bytes());
        Data::open(ep, bytes, self.received, limit, super::TERMINAL, None).await
    }
}

impl Control {
    pub async fn ticket(&mut self, session: &str, block: &str, reference: &str) -> Result<String> {
        let p = json!({"session_id":session,"block_id":block,"data_ref_id":reference,"subprotocol":super::TERMINAL});
        let result = self.call("data.connect", p).await?;
        Ok(super::required(&result, "ticket")?.to_owned())
    }
}

pub(super) struct TerminalRoute {
    ep: Endpoint,
    channels: Option<Arc<Channels>>,
    pub(super) reflow: bool,
}

impl TerminalRoute {
    pub(super) async fn save(&self, ticket: &str, job: super::copy::Transfer) -> Result<()> {
        Data::connect_protocol(
            &self.ep,
            ticket,
            Duration::from_secs(9),
            super::copy::PROTOCOL,
            self.channels.as_deref(),
        )
        .await?
        .transfer(job, false)
        .await
    }

    pub(super) async fn connect(&self, ticket: &str, limit: Duration) -> Result<Data> {
        Data::connect_protocol(
            &self.ep,
            ticket,
            limit,
            if self.reflow {
                super::REFLOW
            } else {
                super::TERMINAL
            },
            self.channels.as_deref(),
        )
        .await
    }
}

impl Data {
    pub async fn connect(ep: &Endpoint, ticket: &str, limit: Duration) -> Result<Self> {
        Self::connect_protocol(ep, ticket, limit, super::TERMINAL, None).await
    }
    async fn connect_protocol(
        ep: &Endpoint,
        ticket: &str,
        limit: Duration,
        protocol: &'static str,
        channels: Option<&Channels>,
    ) -> Result<Self> {
        use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
        let mut bytes = vec![1];
        let token = URL_SAFE_NO_PAD
            .decode(ticket)
            .ok()
            .filter(|v| v.len() == 16)
            .ok_or_else(|| Error::bad("invalid stream ticket"))?;
        bytes.extend(token);
        Self::open(ep, bytes, 0, limit, protocol, channels).await
    }

    pub fn suspend(self) -> Suspended {
        Suspended {
            token: self.token,
            received: self.received,
        }
    }

    pub async fn resume(self, ep: &Endpoint, limit: Duration) -> Result<Self> {
        self.suspend().resume(ep, limit).await
    }

    /// Open the byte stream of a file ticket. An empty frame finishes
    /// one direction. The peer's normal close acknowledges the transfer.
    pub async fn connect_bytes(ep: &Endpoint, ticket: &str, limit: Duration) -> Result<Self> {
        Self::connect_protocol(ep, ticket, limit, super::copy::PROTOCOL, None).await
    }

    pub async fn send_chunk(&mut self, data: bytes::Bytes) -> Result<()> {
        if data.len() > MAX_MESSAGE {
            return Err(Error::bad("data frame too large"));
        }
        self.socket.send(Message::Binary(data)).await?;
        Ok(())
    }

    pub(super) async fn copy(
        ep: &Endpoint,
        ticket: &str,
        limit: Duration,
        job: super::copy::Transfer,
        progress: bool,
    ) -> Result<()> {
        Self::connect_bytes(ep, ticket, limit)
            .await?
            .transfer(job, progress)
            .await
    }

    async fn transfer(mut self, job: super::copy::Transfer, progress: bool) -> Result<()> {
        let result = super::copy::exchange(&mut self.socket, job, false, progress).await;
        self.close().await;
        result
    }

    async fn open(
        ep: &Endpoint,
        hello: Vec<u8>,
        received: u64,
        limit: Duration,
        protocol: &'static str,
        channels: Option<&Channels>,
    ) -> Result<Self> {
        timeout(limit, async {
            // Some hosts limit SSH sessions per TCP connection. A separate
            // login is safe only before sending the single-use data ticket.
            let transport = ep.dial_channel(false, channels.map(|c| (c, false))).await?;
            let (mut socket, child, forward) = match transport.upgrade("data", protocol).await {
                Err(_) if channels.is_some_and(|c| c.socket.is_some()) => {
                    ep.dial(false).await?.upgrade("data", protocol).await?
                }
                result => result?,
            };
            let fresh = hello.first() == Some(&1) && protocol != super::copy::PROTOCOL;
            socket.send(Message::binary(hello)).await?;
            let Some(Ok(Message::Binary(w))) = socket.next().await else {
                return Err(Error::internal("data connection closed"));
            };
            if w.len() == 2 && w[0] == 0x82 {
                use super::data::Reject;
                // A tab switch may reach the server before its previous
                // channel has closed. Snapshot races also consume a ticket.
                // A resume or a file operation must never start over here.
                if fresh && (w[1] == Reject::Duplicate as u8 || w[1] == Reject::Lost as u8) {
                    return Err(Error {
                        code: "stream_pending",
                        status: 409,
                        message: "terminal needs a new data ticket".into(),
                    });
                }
                return Err(Error::conflict(format!(
                    "data handshake rejected ({})",
                    w[1]
                )));
            }
            if w.len() != 32 || w[0] != 0x81 {
                return Err(Error::bad("invalid data welcome"));
            }
            Ok(Self {
                socket,
                _child: child,
                _forward: forward,
                nonce: u64::from_le_bytes(w[24..32].try_into().unwrap()),
                received,
                token: w[1..17].try_into().unwrap(),
            })
        })
        .await
        .map_err(|_| Error::internal("data handshake timed out"))?
    }

    pub async fn next_chunk(&mut self) -> Result<Option<bytes::Bytes>> {
        while let Some(msg) = self.socket.next().await {
            match msg? {
                Message::Binary(bytes) => {
                    self.received = self
                        .received
                        .checked_add(bytes.len() as u64)
                        .ok_or_else(|| Error::bad("data offset overflow"))?;
                    return Ok(Some(bytes));
                }
                Message::Ping(_) | Message::Pong(_) => continue,
                Message::Close(Some(f)) if f.code == CloseCode::Again => {
                    return Err(Error {
                        code: "stream_retry",
                        status: 409,
                        message: "terminal needs a fresh snapshot".into(),
                    });
                }
                Message::Close(Some(f)) if !matches!(u16::from(f.code), 1000 | 4000) => {
                    return Err(Error::bad(format!(
                        "stream closed ({})",
                        f.reason.replace(char::is_control, "")
                    )));
                }
                Message::Close(_) => break,
                _ => return Err(Error::bad("unexpected terminal frame")),
            }
        }
        Ok(None)
    }

    pub async fn close(&mut self) {
        let _ = timeout(
            Duration::from_millis(250),
            self.socket.close(Some(CloseFrame {
                code: CloseCode::Normal,
                reason: "".into(),
            })),
        )
        .await;
    }
}
