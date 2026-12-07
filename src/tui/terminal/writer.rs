use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;

use tokio::io::{Interest, unix::AsyncFd};

const MAX_PENDING: usize = 8 * 1024 * 1024;
const WRITE_TURN: usize = 64 * 1024;

/// Keeps unwritten terminal bytes in order. `flush` attempts a bounded write turn; use
/// `drain` to wait until all buffered bytes have reached the descriptor.
pub struct TerminalWriter {
    fd: AsyncFd<File>,
    bytes: Vec<u8>,
    sent: usize,
    error: Option<io::Error>,
}

impl TerminalWriter {
    pub(in crate::tui) fn stdout() -> io::Result<Option<Self>> {
        let Some(path) = crate::clients::tty_path(libc::STDOUT_FILENO) else {
            return Ok(None);
        };
        let fd = OpenOptions::new()
            .write(true)
            .custom_flags(libc::O_NOCTTY | libc::O_NONBLOCK | libc::O_NOFOLLOW)
            .open(path)?;
        Self::new(fd).map(Some)
    }

    /// Takes ownership of a nonblocking descriptor registered on the current Tokio runtime.
    pub fn new(fd: File) -> io::Result<Self> {
        let flags = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_GETFL) };
        if flags == -1 {
            return Err(io::Error::last_os_error());
        }
        if flags & libc::O_NONBLOCK == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "output descriptor is blocking",
            ));
        }
        // SAFETY: the owned file keeps its descriptor until deregistration.
        let fd = unsafe { AsyncFd::register_with_interest(fd, Interest::WRITABLE)? };
        Ok(Self {
            fd,
            bytes: Vec::new(),
            sent: 0,
            error: None,
        })
    }

    pub fn pending(&self) -> bool {
        self.sent < self.bytes.len()
    }

    pub(in crate::tui) async fn writable(&self) -> io::Result<()> {
        let _guard = self.fd.writable().await?;
        Ok(())
    }

    pub async fn drain(&mut self) -> io::Result<()> {
        self.flush()?;
        while self.pending() {
            self.writable().await?;
            self.flush()?;
            tokio::task::yield_now().await;
        }
        Ok(())
    }

    pub(in crate::tui) fn take_error(&mut self) -> Option<io::Error> {
        self.error.take()
    }

    pub(in crate::tui) fn discard_terminal_output(&mut self) -> io::Result<()> {
        self.bytes.clear();
        self.sent = 0;
        // Darwin can wait on unread output during the final PTY slave close.
        if unsafe { libc::tcflush(self.fd.get_ref().as_raw_fd(), libc::TCOFLUSH) } == -1 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn check(&self) -> io::Result<()> {
        self.error.as_ref().map_or(Ok(()), |err| {
            Err(io::Error::new(err.kind(), err.to_string()))
        })
    }

    fn fail(&mut self, err: io::Error) -> io::Error {
        let forwarded = io::Error::new(err.kind(), err.to_string());
        self.error = Some(err);
        forwarded
    }
}

impl Write for TerminalWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.check()?;
        let pending = self.bytes.len() - self.sent;
        if bytes.len() > MAX_PENDING - pending {
            return Err(self.fail(io::Error::other(
                "terminal output exceeded the 8 MiB pending limit",
            )));
        }
        if self.bytes.len() + bytes.len() > MAX_PENDING {
            self.bytes.copy_within(self.sent.., 0);
            self.bytes.truncate(pending);
            self.sent = 0;
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.check()?;
        let end = (self.sent + WRITE_TURN).min(self.bytes.len());
        while self.sent < end {
            let bytes = &self.bytes[self.sent..end];
            match self
                .fd
                .try_io(Interest::WRITABLE, |mut file| file.write(bytes))
            {
                Ok(0) => return Err(self.fail(io::ErrorKind::WriteZero.into())),
                Ok(n) => self.sent += n,
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => break,
                Err(err) => return Err(self.fail(err)),
            }
        }
        if !self.pending() {
            self.sent = 0;
            self.bytes.clear();
        }
        Ok(())
    }
}
