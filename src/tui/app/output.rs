use std::io::{self, BufWriter, Stdout, Write, stdout};
#[cfg(unix)]
use std::time::Duration;

use crate::tui::terminal::TerminalGuard;
#[cfg(unix)]
use crate::tui::terminal::TerminalWriter;

pub(super) enum Output {
    Blocking(BufWriter<Stdout>),
    #[cfg(unix)]
    Nonblocking(TerminalWriter),
}

impl Output {
    pub(super) fn open() -> io::Result<Self> {
        #[cfg(unix)]
        if let Some(writer) = TerminalWriter::stdout()? {
            return Ok(Self::Nonblocking(writer));
        }
        Ok(Self::Blocking(BufWriter::with_capacity(
            64 * 1024,
            stdout(),
        )))
    }

    pub(super) fn nonblocking(&self) -> bool {
        match self {
            Self::Blocking(_) => false,
            #[cfg(unix)]
            Self::Nonblocking(_) => true,
        }
    }

    pub(super) fn pending(&self) -> bool {
        match self {
            Self::Blocking(_) => false,
            #[cfg(unix)]
            Self::Nonblocking(writer) => writer.pending(),
        }
    }

    pub(super) async fn writable(&self) -> io::Result<()> {
        #[cfg(unix)]
        if let Self::Nonblocking(writer) = self
            && writer.pending()
        {
            return writer.writable().await;
        }
        std::future::pending().await
    }

    pub(super) fn take_error(&mut self) -> Option<io::Error> {
        match self {
            Self::Blocking(_) => None,
            #[cfg(unix)]
            Self::Nonblocking(writer) => writer.take_error(),
        }
    }

    pub(super) async fn restore(&mut self, guard: &TerminalGuard) -> io::Result<()> {
        match (self, guard) {
            (Self::Blocking(_), _) => Ok(()),
            #[cfg(unix)]
            (Self::Nonblocking(writer), guard) => {
                writer.take_error();
                let result = tokio::time::timeout(Duration::from_millis(200), async {
                    guard.leave_on(writer)?;
                    writer.drain().await
                })
                .await
                .unwrap_or_else(|_| {
                    Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "terminal did not drain",
                    ))
                });
                if result.is_err() {
                    writer.discard_terminal_output()?;
                }
                result
            }
        }
    }
}

impl Write for Output {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        match self {
            Self::Blocking(writer) => writer.write(bytes),
            #[cfg(unix)]
            Self::Nonblocking(writer) => writer.write(bytes),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Blocking(writer) => writer.flush(),
            #[cfg(unix)]
            Self::Nonblocking(writer) => writer.flush(),
        }
    }
}
