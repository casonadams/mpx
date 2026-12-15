use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::sync::Arc;

use tokio::io::{Interest, unix::AsyncFd};
use tokio::sync::{Mutex, OwnedMutexGuard, watch};

use crate::layout::Rect;
use crate::vt::CursorShape;

pub(super) type Cursor = (Rect, usize, usize, Option<CursorShape>);
pub(super) type Turn = OwnedMutexGuard<Option<Cursor>>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum State {
    Pending,
    Active,
    Revoked,
}

pub(crate) struct RenderTerminal {
    tty: AsyncFd<File>,
    state: watch::Sender<State>,
    turn: Arc<Mutex<Option<Cursor>>>,
}

impl RenderTerminal {
    pub(crate) fn open(path: &Path) -> io::Result<Arc<Self>> {
        if !path.starts_with("/dev") || !path.is_absolute() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let tty = OpenOptions::new()
            .write(true)
            .custom_flags(libc::O_NOCTTY | libc::O_NONBLOCK | libc::O_NOFOLLOW)
            .open(path)?;
        // SAFETY: tty owns an open descriptor and geteuid has no preconditions.
        if unsafe { libc::isatty(tty.as_raw_fd()) != 1 || tty.metadata()?.uid() != libc::geteuid() }
        {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        // SAFETY: the owned file keeps the same nonblocking descriptor until deregistration.
        let tty = unsafe { AsyncFd::register_with_interest(tty, Interest::WRITABLE)? };
        Ok(Arc::new(Self {
            tty,
            state: watch::Sender::new(State::Pending),
            turn: Arc::new(Mutex::new(None)),
        }))
    }

    pub(crate) fn check_size(&self, width: u16, height: u16) -> io::Result<()> {
        let mut size = libc::winsize {
            ws_row: 0,
            ws_col: 0,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        // SAFETY: the descriptor remains open, and size is writable for TIOCGWINSZ.
        if unsafe { libc::ioctl(self.tty.get_ref().as_raw_fd(), libc::TIOCGWINSZ, &mut size) } != 0
        {
            return Err(io::Error::last_os_error());
        }
        if (size.ws_col, size.ws_row) != (width, height) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        Ok(())
    }

    pub(crate) fn revoke(&self) {
        self.state.send_replace(State::Revoked);
    }

    pub(crate) fn activate(&self) -> bool {
        self.state.send_if_modified(|state| {
            if *state != State::Pending {
                return false;
            }
            *state = State::Active;
            true
        })
    }

    pub(crate) fn running(&self) -> bool {
        self.state() == State::Active
    }

    pub(super) fn state(&self) -> State {
        *self.state.borrow()
    }

    pub(super) async fn started(&self) -> bool {
        self.state
            .subscribe()
            .wait_for(|state| *state != State::Pending)
            .await
            .is_ok_and(|state| *state == State::Active)
    }

    pub(crate) fn display(&self) -> &File {
        self.tty.get_ref()
    }

    pub(crate) async fn revoked(&self) {
        let _ = self
            .state
            .subscribe()
            .wait_for(|state| *state == State::Revoked)
            .await;
    }

    pub(super) fn try_turn(&self) -> Option<Turn> {
        Arc::clone(&self.turn).try_lock_owned().ok()
    }

    pub(super) async fn turn(&self) -> Turn {
        Arc::clone(&self.turn).lock_owned().await
    }

    pub(super) async fn writable(&self) -> io::Result<()> {
        let _ready = self.tty.writable().await?;
        Ok(())
    }

    pub(super) fn write(&self, bytes: &[u8]) -> io::Result<usize> {
        // Revocation waits for this nonblocking write before acknowledging the handoff.
        let state = self.state.borrow();
        if *state != State::Active {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        self.tty
            .try_io(Interest::WRITABLE, |mut tty| tty.write(bytes))
    }
}
