//! One nonblocking master per PTY. Its reader, writer and reaper run on
//! the daemon's reactor. No dedicated threads or periodic idle polling.
use super::pacing::{Inflight, Pacing};
use super::pane::PaneMsg;
use super::{NodeError, Process, SpawnSpec};
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::{ffi::OsStrExt, process::ExitStatusExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;
use tokio::io::unix::AsyncFd;
use tokio::process::{Child, Command};
use tokio::runtime::{Handle, Runtime};
use tokio::sync::{mpsc, oneshot};
use tokio::time::timeout;

type Master = AsyncFd<File>;
const GRACE: Duration = Duration::from_secs(1);

pub struct PtyNode {
    pid: u32,
    input: mpsc::Sender<Vec<u8>>,
    pending: Arc<Mutex<usize>>,
    kill: Mutex<Option<oneshot::Sender<()>>>,
    terminal: PtyTerminal,
}

/// Terminal ioctls use a weak reference. Keeping an exited pane in the
/// scrollback must not keep its device or its foreground job alive.
#[derive(Clone)]
pub struct PtyTerminal {
    master: Weak<Master>,
    name: Option<String>,
}

fn size(cols: u16, rows: u16, cell: Option<(u16, u16)>) -> libc::winsize {
    let (w, h) = cell.unwrap_or_default();
    libc::winsize {
        ws_row: rows.max(1),
        ws_col: cols.max(1),
        ws_xpixel: cols.max(1).saturating_mul(w),
        ws_ypixel: rows.max(1).saturating_mul(h),
    }
}

impl PtyTerminal {
    pub fn resize(&self, cols: u16, rows: u16, cell: Option<(u16, u16)>) {
        if let Some(fd) = self.master.upgrade() {
            // SAFETY: fd owns a live master and winsize is initialized.
            unsafe { libc::ioctl(fd.as_raw_fd(), libc::TIOCSWINSZ, &size(cols, rows, cell)) };
        }
    }

    pub fn foreground_pid(&self) -> Option<u32> {
        let fd = self.master.upgrade()?;
        // SAFETY: the Arc keeps fd open through the query.
        u32::try_from(unsafe { libc::tcgetpgrp(fd.as_raw_fd()) })
            .ok()
            .filter(|p| *p != 0)
    }

    pub fn input_mode(&self) -> Option<(bool, bool, bool)> {
        let fd = self.master.upgrade()?;
        let mut attrs = std::mem::MaybeUninit::<libc::termios>::uninit();
        // SAFETY: tcgetattr fills attrs on success. fd stays open throughout.
        let flags = unsafe {
            if libc::tcgetattr(fd.as_raw_fd(), attrs.as_mut_ptr()) != 0 {
                return None;
            }
            attrs.assume_init().c_lflag
        };
        Some((
            flags & libc::ECHO != 0,
            flags & libc::ICANON != 0,
            flags & libc::ISIG != 0,
        ))
    }

    pub fn tty_name(&self) -> Option<String> {
        self.name.clone()
    }
}

// Darwin's openpty performs an additional device lookup. The master
// already provides the slave path and the slave opens with kernel termios
// defaults. Acquire the controlling terminal only in the child, after setsid.
#[cfg(target_os = "macos")]
fn open_pty(window: libc::winsize) -> io::Result<(File, File, Option<String>)> {
    // SAFETY: each successful open transfers one new descriptor to a File
    // immediately, including all error paths during initialization.
    unsafe {
        let fd = libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY);
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let master = File::from_raw_fd(fd);
        if libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) < 0
            || libc::grantpt(fd) != 0
            || libc::unlockpt(fd) != 0
        {
            return Err(io::Error::last_os_error());
        }
        // TIOCPTYGNAME copies 128 bytes, including the terminating NUL.
        let mut buf = [0u8; 128];
        if libc::ioctl(fd, libc::TIOCPTYGNAME as _, buf.as_mut_ptr()) != 0 {
            return Err(io::Error::last_os_error());
        }
        let name = std::ffi::CStr::from_bytes_until_nul(&buf).map_err(io::Error::other)?;
        let peer = libc::open(
            name.as_ptr(),
            libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC | libc::O_NOFOLLOW,
        );
        if peer < 0 {
            return Err(io::Error::last_os_error());
        }
        let slave = File::from_raw_fd(peer);
        if libc::ioctl(peer, libc::TIOCSWINSZ, &window) != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok((master, slave, name.to_str().ok().map(str::to_owned)))
    }
}

#[cfg(target_os = "linux")]
fn open_pty(mut window: libc::winsize) -> io::Result<(File, File, Option<String>)> {
    let (mut master, mut slave) = (-1, -1);
    // SAFETY: openpty writes two distinct owned fds on success. Null
    // name requests no unbounded C string and null termios uses defaults.
    unsafe {
        if libc::openpty(
            &mut master,
            &mut slave,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            // glibc and musl take a const pointer, uClibc takes a mutable one.
            &raw mut window,
        ) != 0
        {
            return Err(io::Error::last_os_error());
        }
        let (master, slave) = (File::from_raw_fd(master), File::from_raw_fd(slave));
        for fd in [&master, &slave] {
            if libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) == -1 {
                return Err(io::Error::last_os_error());
            }
        }
        let mut buf = [0u8; 256];
        let result = libc::ttyname_r(slave.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len());
        let name = if result == 0 {
            std::ffi::CStr::from_bytes_until_nul(&buf)
                .ok()
                .and_then(|s| s.to_str().ok())
                .map(str::to_owned)
        } else {
            None
        };
        Ok((master, slave, name))
    }
}

// Keep PTY allocation and installation of CLOEXEC together in embedders.
fn pair(
    cols: u16,
    rows: u16,
    cell: Option<(u16, u16)>,
) -> io::Result<(File, File, Option<String>)> {
    static OPEN: Mutex<()> = Mutex::new(());
    let _guard = OPEN.lock().unwrap_or_else(|p| p.into_inner());
    let pair = open_pty(size(cols, rows, cell))?;
    let fd = pair.0.as_raw_fd();
    // SAFETY: the master is owned here. Only it is nonblocking.
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFL);
        if flags < 0 || libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) == -1 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(pair)
}

/// Rust opens files with CLOEXEC but an embedding application might
/// supply other descriptors. Enumerate before fork, without using a
/// directory iterator or an allocator in the child.
fn inherited() -> Vec<i32> {
    std::fs::read_dir("/dev/fd")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let fd = e.file_name().to_str()?.parse::<i32>().ok()?;
            // SAFETY: F_GETFD inspects only the fd number. Already closed
            // descriptors return -1 and need no action.
            (fd > 2 && unsafe { libc::fcntl(fd, libc::F_GETFD) } == 0).then_some(fd)
        })
        .collect()
}

/// Look up a bare command using the child's PATH and working directory.
/// A miss is left to execvp for its normal EACCES/ENOENT diagnostics.
/// Calling execve for each absent entry can be much slower than access,
/// particularly on macOS with a long development PATH.
fn executable(spec: &SpawnSpec, cwd: &Path) -> Option<PathBuf> {
    if spec.command.contains('/') || spec.command.is_empty() {
        return None;
    }
    let path = spec
        .env
        .iter()
        .rev()
        .find(|(key, _)| key == "PATH")
        .map(|(_, v)| v.into())
        .or_else(|| {
            if spec.env_remove.iter().any(|key| key == "PATH") {
                None
            } else {
                std::env::var_os("PATH")
            }
        })?;
    let base = std::path::absolute(cwd).ok()?;
    std::env::split_paths(&path)
        .map(|dir| base.join(dir).join(&spec.command))
        .find(|candidate| {
            let Ok(name) = std::ffi::CString::new(candidate.as_os_str().as_bytes()) else {
                return false;
            };
            // SAFETY: name is a live NUL-terminated path. The actual exec
            // still checks permissions and handles a concurrently changed file.
            (unsafe { libc::access(name.as_ptr(), libc::X_OK) == 0 }) && candidate.is_file()
        })
}

fn child(spec: &SpawnSpec, slave: &File) -> io::Result<Child> {
    let dir = spec
        .cwd
        .as_deref()
        .map(Path::new)
        .filter(|dir| dir.is_dir());
    let home = spec
        .env
        .iter()
        .rev()
        .find(|(k, _)| k == "HOME")
        .map(|(_, v)| v.into())
        .or_else(std::env::home_dir);
    let dir = dir.or(home.as_deref()).unwrap_or_else(|| Path::new("/"));
    let path = executable(spec, dir);
    let mut cmd = Command::new(path.as_deref().unwrap_or_else(|| Path::new(&spec.command)));
    cmd.arg0(&spec.command);
    cmd.args(&spec.args)
        .stdin(slave.try_clone()?)
        .stdout(slave.try_clone()?)
        .stderr(slave.try_clone()?)
        .kill_on_drop(true)
        .env("TERM", &spec.term)
        .env("COLORTERM", "truecolor")
        .env_remove("TERM_SESSION_ID")
        .env("SHELL_SESSIONS_DISABLE", "1");
    for key in &spec.env_remove {
        cmd.env_remove(key);
    }
    cmd.envs(spec.env.iter().map(|(k, v)| (k, v)));
    cmd.current_dir(dir);
    let extra = inherited();
    // SAFETY: pre_exec runs after descriptors 0..=2 refer to the slave.
    // Only async-signal-safe setup is done before exec. The child must
    // own a session and its controlling tty for SIGWINCH and job control.
    unsafe {
        cmd.pre_exec(move || {
            for &fd in &extra {
                libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
            }
            for sig in [
                libc::SIGCHLD,
                libc::SIGHUP,
                libc::SIGINT,
                libc::SIGQUIT,
                libc::SIGTERM,
                libc::SIGALRM,
            ] {
                libc::signal(sig, libc::SIG_DFL);
            }
            let mut empty = std::mem::zeroed();
            libc::sigemptyset(&mut empty);
            if libc::sigprocmask(libc::SIG_SETMASK, &empty, std::ptr::null_mut()) < 0
                || libc::setsid() < 0
                || libc::ioctl(0, libc::TIOCSCTTY as _, 0) < 0
            {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    cmd.spawn()
}

impl PtyNode {
    pub fn spawn(
        spec: &SpawnSpec,
        out: mpsc::UnboundedSender<PaneMsg>,
        pacing: Arc<Pacing>,
        inflight: Arc<Inflight>,
    ) -> Result<Self, NodeError> {
        // Public synchronous callers can start a PTY outside a Tokio
        // context too. Only those callers need a shared background worker.
        static BACKGROUND: OnceLock<Runtime> = OnceLock::new();
        let handle = Handle::try_current().unwrap_or_else(|_| {
            BACKGROUND
                .get_or_init(|| {
                    tokio::runtime::Builder::new_multi_thread()
                        .worker_threads(1)
                        .enable_all()
                        .build()
                        .expect("start PTY reactor")
                })
                .handle()
                .clone()
        });
        let _context = handle.enter();
        let (fd, slave, name) = pair(spec.size.0, spec.size.1, spec.cell)?;
        // SAFETY: the File exclusively owns the nonblocking master and
        // is never moved out or replaced during registration.
        let master = Arc::new(unsafe { AsyncFd::register(fd) }.map_err(io::Error::from)?);
        let terminal = PtyTerminal {
            master: Arc::downgrade(&master),
            name,
        };
        let process = child(spec, &slave)
            .map_err(|e| NodeError::Internal(format!("Failed to spawn command in PTY: {e}")))?;
        let pid = process.id().ok_or(NodeError::NotRunning)?;
        let (input, writes) = mpsc::channel(256);
        let pending = Arc::new(Mutex::new(0));
        let count = Arc::clone(&pending);
        let (kill, shutdown) = oneshot::channel();
        tokio::spawn(async move {
            let reader = read_output(&master, &out, &pacing, &inflight);
            let writer = write_input(&master, writes, &count);
            let exit = wait(process, shutdown);
            tokio::pin!(reader, writer, exit);
            let (mut reading, mut writing) = (true, true);
            let status = loop {
                tokio::select! {
                    status=&mut exit=>break status,
                    _=&mut reader,if reading=>reading=false,
                    _=&mut writer,if writing=>writing=false,
                }
            };
            // Keeping the slave open until wait has returned prevents
            // losing final output on macOS. Descendants may still have
            // the slave open, so never wait for EOF indefinitely.
            drop(slave);
            if reading {
                let _ = timeout(Duration::from_millis(500), reader).await;
            }
            let _ = out.send(PaneMsg::Exited(status));
        });
        Ok(Self {
            pid,
            input,
            pending,
            kill: Mutex::new(Some(kill)),
            terminal,
        })
    }

    pub fn terminal(&self) -> PtyTerminal {
        self.terminal.clone()
    }
}

/// Every read copies just its initialized prefix into the pane's queue.
/// Borrow the scratch buffer only for the syscall and copy, never across
/// an await. Dormant shells then share the same 16 KiB on each reactor.
fn read_chunk(mut fd: &File) -> io::Result<Vec<u8>> {
    thread_local! {
        static SCRATCH: std::cell::RefCell<Box<[u8]>> =
            std::cell::RefCell::new(vec![0; 16384].into_boxed_slice());
    }
    SCRATCH.with_borrow_mut(|bytes| {
        let mut n = fd.read(bytes)?;
        if cfg!(target_os = "linux") {
            // Linux can return a few KiB even with another page already
            // waiting. Parse those pages together. Stop on a short read
            // so key echoes never wait for another write. This master is
            // nonblocking and the scratch buffer bounds the whole turn.
            let mut last = n;
            while last >= 2048 && n < bytes.len() {
                // A later WouldBlock or hangup must not discard the prefix.
                let Ok(more) = fd.read(&mut bytes[n..]) else {
                    break;
                };
                last = more;
                n += more;
            }
        }
        Ok(bytes[..n].to_vec())
    })
}

async fn read_output(
    master: &Arc<Master>,
    out: &mpsc::UnboundedSender<PaneMsg>,
    pacing: &Arc<Pacing>,
    inflight: &Arc<Inflight>,
) {
    let mut burst = (std::time::Instant::now(), 0u8);
    loop {
        let current = inflight.destination();
        current
            .as_deref()
            .unwrap_or(pacing)
            .wait_for_room_async()
            .await;
        inflight.wait_for_room_async().await;
        let Ok(mut ready) = master.readable().await else {
            break;
        };
        match ready.try_io(|fd| read_chunk(fd.get_ref())) {
            Ok(Ok(bytes)) if bytes.is_empty() => break,
            Ok(Ok(bytes)) => {
                let n = bytes.len();
                inflight.add();
                if out.send(PaneMsg::Output(bytes)).is_err() {
                    break;
                }
                // A PTY can wake the reactor for every short line. Forward
                // the first reads immediately. During a burst, give input
                // and the other panes a turn while the child fills the PTY.
                let now = std::time::Instant::now();
                if now.duration_since(burst.0) > Duration::from_millis(1) {
                    burst.1 = 0;
                }
                burst.0 = now;
                burst.1 = burst.1.saturating_add(1);
                if burst.1 >= 6 && n < 1024 {
                    drop(ready);
                    tokio::task::yield_now().await;
                    // Busy panes share this interval. Only pause for the
                    // remainder, below Tokio's millisecond timer resolution.
                    let remaining = Duration::from_micros(60).saturating_sub(now.elapsed());
                    if remaining >= Duration::from_micros(10) {
                        std::thread::sleep(remaining);
                    }
                }
            }
            Err(_) => (),
            Ok(Err(e)) if e.kind() == io::ErrorKind::Interrupted => (),
            Ok(Err(_)) => break,
        }
    }
}

async fn write_input(master: &Master, mut rx: mpsc::Receiver<Vec<u8>>, pending: &Mutex<usize>) {
    while let Some(bytes) = rx.recv().await {
        let mut rest = bytes.as_slice();
        while !rest.is_empty() {
            let Ok(mut ready) = master.writable().await else {
                return;
            };
            match ready.try_io(|fd| fd.get_ref().write(rest)) {
                Ok(Ok(0)) => return,
                Ok(Ok(n)) => rest = &rest[n..],
                Err(_) => (),
                Ok(Err(e)) if e.kind() == io::ErrorKind::Interrupted => (),
                Ok(Err(_)) => return,
            }
        }
        *pending.lock().unwrap_or_else(|p| p.into_inner()) -= 1;
    }
}

async fn wait(mut child: Child, kill: oneshot::Receiver<()>) -> Option<i32> {
    let status = tokio::select! {
        status=child.wait()=>status,
        _=kill=>{
            let pid=i32::try_from(child.id()?).ok()?;
            // SAFETY: only this future can reap the child, so its pid
            // cannot be reused between the signal and wait.
            unsafe { libc::kill(pid,libc::SIGHUP) };
            match timeout(GRACE,child.wait()).await{
                Ok(status)=>status,
                Err(_)=>{
                    // SAFETY: the child still owns this process group.
                    unsafe {libc::kill(-pid,libc::SIGKILL)};
                    child.wait().await
                }
            }
        }
    }
    .ok()?;
    status
        .code()
        .or_else(|| status.signal().map(|sig| 128 + sig))
}

impl Process for PtyNode {
    fn pid(&self) -> Option<u32> {
        Some(self.pid)
    }
    fn kill(&self) -> Result<(), NodeError> {
        crate::node::request_stop(&self.kill);
        Ok(())
    }
    fn send_input(&self, data: &[u8]) -> Result<(), NodeError> {
        if data.is_empty() {
            return Ok(());
        }
        // A normal key fits in one nonblocking write. Never bypass a
        // partial paste, including one already picked up by the writer.
        let mut pending = self.pending.lock().unwrap_or_else(|p| p.into_inner());
        let mut rest = data;
        if *pending == 0 {
            let master = self
                .terminal
                .master
                .upgrade()
                .ok_or(NodeError::NotRunning)?;
            match master.try_io(tokio::io::Interest::WRITABLE, |mut fd| fd.write(data)) {
                Ok(0) => return Err(NodeError::NotRunning),
                Ok(n) if n == data.len() => return Ok(()),
                Ok(n) => rest = &data[n..],
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock
                    ) => {}
                Err(e) => return Err(e.into()),
            }
        }
        self.input.try_send(rest.to_vec()).map_err(|e| match e {
            mpsc::error::TrySendError::Closed(_) => NodeError::NotRunning,
            mpsc::error::TrySendError::Full(_) => {
                NodeError::StdinFailed("PTY input queue full".into())
            }
        })?;
        *pending += 1;
        Ok(())
    }
}
