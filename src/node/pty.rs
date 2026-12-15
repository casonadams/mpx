use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;

use super::pacing::{Inflight, Pacing};
use super::pane::PaneMsg;
use super::{NodeError, Process, SpawnSpec};

/// openpty(3) is not safe to call from several threads at once on macOS: overlapping calls fail
/// now and then with errno -6. Panes open their PTYs one at a time.
static OPEN_PTY: Mutex<()> = Mutex::new(());

/// How long a killed pane may take to exit after its SIGHUP before its process group gets SIGKILL.
#[cfg(unix)]
const KILL_GRACE: Duration = Duration::from_secs(1);

type Master = Arc<Mutex<Option<Box<dyn MasterPty + Send>>>>;

pub struct PtyNode {
    stdin_tx: mpsc::UnboundedSender<Vec<u8>>,
    master: Master,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
    pid: Option<u32>,
    /// Set once the child has been reaped.
    #[cfg(unix)]
    exited: Arc<AtomicBool>,
}

/// Terminal-side control of a PTY (window size, foreground process), held by its pane actor.
#[derive(Clone)]
pub struct PtyTerminal {
    master: Master,
}

impl PtyTerminal {
    /// Read the current line discipline from the master, including changes
    /// made by raw-mode editors and password prompts.
    #[cfg(unix)]
    pub fn input_mode(&self) -> Option<(bool, bool, bool)> {
        let flags = self.with_master(|m| m.get_termios())?.local_flags.bits();
        Some((
            flags & libc::ECHO != 0,
            flags & libc::ICANON != 0,
            flags & libc::ISIG != 0,
        ))
    }

    #[cfg(not(unix))]
    pub fn input_mode(&self) -> Option<(bool, bool, bool)> {
        None
    }

    pub fn resize(&self, cols: u16, rows: u16, cell: Option<(u16, u16)>) {
        let (w, h) = cell.unwrap_or_default();
        if let Some(master) = self
            .master
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            let _ = master.resize(PtySize {
                rows: rows.max(1),
                cols: cols.max(1),
                pixel_width: cols.max(1).saturating_mul(w),
                pixel_height: rows.max(1).saturating_mul(h),
            });
        }
    }

    /// Runs `f` on the master while it is open; `None` once the PTY is closed.
    #[cfg(unix)]
    fn with_master<T>(&self, f: impl FnOnce(&(dyn MasterPty + Send)) -> Option<T>) -> Option<T> {
        let master = self.master.lock().unwrap_or_else(|e| e.into_inner());
        f(&**master.as_ref()?)
    }

    /// Process group leader of the terminal, i.e. the program the user is running in it.
    #[cfg(unix)]
    pub fn foreground_pid(&self) -> Option<u32> {
        let leader = self.with_master(|m| m.process_group_leader())?;
        u32::try_from(leader).ok().filter(|p| *p > 0)
    }

    /// Device name of the terminal without `/dev/` (e.g. `ttys004`).
    #[cfg(unix)]
    pub fn tty_name(&self) -> Option<String> {
        self.with_master(|m| m.tty_name()?.file_name()?.to_str().map(str::to_string))
    }

    #[cfg(not(unix))]
    pub fn tty_name(&self) -> Option<String> {
        None
    }

    #[cfg(not(unix))]
    pub fn foreground_pid(&self) -> Option<u32> {
        None
    }
}

impl PtyNode {
    /// Starts the child on a PTY. Output and its exit are sent to `out`.
    pub fn spawn(
        spec: &SpawnSpec,
        out: mpsc::UnboundedSender<PaneMsg>,
        pacing: Arc<Pacing>,
        inflight: Arc<Inflight>,
    ) -> Result<Self, NodeError> {
        let pair = {
            let _one_at_a_time = OPEN_PTY.lock().unwrap_or_else(|e| e.into_inner());
            let (w, h) = spec.cell.unwrap_or_default();
            native_pty_system().openpty(PtySize {
                rows: spec.size.1.max(1),
                cols: spec.size.0.max(1),
                pixel_width: spec.size.0.max(1).saturating_mul(w),
                pixel_height: spec.size.1.max(1).saturating_mul(h),
            })
        }
        .map_err(|e| NodeError::Internal(format!("Failed to open PTY: {}", e)))?;

        let reader = pair
            .master
            .try_clone_reader()
            .map_err(|e| NodeError::Internal(format!("Failed to clone PTY reader: {}", e)))?;
        let writer = pair
            .master
            .take_writer()
            .map_err(|e| NodeError::Internal(format!("Failed to take PTY writer: {}", e)))?;

        let mut cmd = CommandBuilder::new(&spec.command);
        cmd.args(&spec.args);
        if let Some(dir) = &spec.cwd {
            cmd.cwd(dir);
        }
        cmd.env("TERM", &spec.term);
        cmd.env("COLORTERM", "truecolor");
        cmd.env_remove("TERM_SESSION_ID");
        cmd.env("SHELL_SESSIONS_DISABLE", "1");
        for key in &spec.env_remove {
            cmd.env_remove(key);
        }
        for (key, value) in &spec.env {
            cmd.env(key, value);
        }

        let mut child = pair
            .slave
            .spawn_command(cmd)
            .map_err(|e| NodeError::Internal(format!("Failed to spawn command in PTY: {}", e)))?;
        let pid = child.process_id();
        let killer = child.clone_killer();
        // The slave stays open until the child is reaped: closing it first can discard output the
        // reader has not consumed yet. The waiter releases it once the child has exited.
        let slave = pair.slave;

        let (stdin_tx, stdin_rx) = mpsc::unbounded_channel::<Vec<u8>>();
        spawn_writer(writer, stdin_rx);

        let exited = Arc::new(AtomicBool::new(false));
        let (eof_tx, eof_rx) = std::sync::mpsc::channel::<()>();
        {
            let out = out.clone();
            std::thread::spawn(move || {
                pump_output(reader, &out, &pacing, &inflight);
                let _ = eof_tx.send(());
            });
        }
        {
            let exited = Arc::clone(&exited);
            std::thread::spawn(move || {
                let code = child.wait().ok().map(|s| s.exit_code() as i32);
                exited.store(true, Ordering::SeqCst);
                drop(slave);
                // EOF follows the release of the slave once the reader has drained every byte.
                let _ = eof_rx.recv_timeout(Duration::from_millis(500));
                let _ = out.send(PaneMsg::Exited(code));
            });
        }

        Ok(Self {
            stdin_tx,
            master: Arc::new(Mutex::new(Some(pair.master))),
            killer: Mutex::new(killer),
            pid,
            #[cfg(unix)]
            exited,
        })
    }

    pub fn terminal(&self) -> PtyTerminal {
        PtyTerminal {
            master: Arc::clone(&self.master),
        }
    }
}

fn spawn_writer(mut writer: Box<dyn Write + Send>, mut rx: mpsc::UnboundedReceiver<Vec<u8>>) {
    std::thread::spawn(move || {
        while let Some(data) = rx.blocking_recv() {
            if writer
                .write_all(&data)
                .and_then(|()| writer.flush())
                .is_err()
            {
                break;
            }
        }
    });
}

/// A read this small means the program writes in pieces and the next one is already on its way:
/// pausing briefly lets them add up, so the reader makes far fewer reads and wake-ups. The chunk
/// is sent before the pause, so no output waits on it.
const SMALL_READ: usize = 1024;
const SETTLE: Duration = Duration::from_micros(40);

fn pump_output(
    mut reader: Box<dyn Read + Send>,
    out: &mpsc::UnboundedSender<PaneMsg>,
    pacing: &Pacing,
    inflight: &Inflight,
) {
    let mut chunk = [0u8; 4096];
    loop {
        let current = inflight.destination();
        current.as_deref().unwrap_or(pacing).wait_for_room();
        inflight.wait_for_room();
        match reader.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                inflight.add();
                if out.send(PaneMsg::Output(chunk[..n].to_vec())).is_err() {
                    break;
                }
                if n < SMALL_READ {
                    std::thread::sleep(SETTLE);
                }
            }
        }
    }
}

impl Process for PtyNode {
    fn pid(&self) -> Option<u32> {
        self.pid
    }

    fn send_input(&self, data: &[u8]) -> Result<(), NodeError> {
        self.stdin_tx
            .send(data.to_vec())
            .map_err(|_| NodeError::NotRunning)
    }

    fn kill(&self) -> Result<(), NodeError> {
        let mut killer = self.killer.lock().unwrap_or_else(|e| e.into_inner());
        killer.kill().map_err(NodeError::Io)?;
        #[cfg(unix)]
        if let Some(pid) = self.pid {
            escalate_kill(pid, Arc::clone(&self.exited));
        }
        Ok(())
    }
}

/// SIGKILLs the process group of the pane's child `pid` after `KILL_GRACE`, unless the child has
/// been reaped by then. The child leads its group: it was started in a new session.
#[cfg(unix)]
fn escalate_kill(pid: u32, exited: Arc<AtomicBool>) {
    std::thread::spawn(move || {
        std::thread::sleep(KILL_GRACE);
        if let Ok(pid) = libc::pid_t::try_from(pid)
            && !exited.load(Ordering::SeqCst)
        {
            // SAFETY: kill(2) only sends a signal; the child is unreaped, so its group still exists.
            unsafe { libc::kill(-pid, libc::SIGKILL) };
        }
    });
}
