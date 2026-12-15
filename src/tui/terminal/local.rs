use std::fs::{File, OpenOptions};
use std::io;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::time::{Duration, Instant};

use tokio::io::{AsyncReadExt, unix::AsyncFd};
use tokio::net::UnixStream;
use tokio::signal::unix::{Signal, SignalKind, signal};

use super::{InputDecoder, Received, size};
use crate::ipc::terminal::{self, CHUNK};
use crate::keys::Event;

/// The native client and its local renderer take turns reading the
/// same terminal. Resizes always belong to the client process.
pub(super) struct Local {
    tty: AsyncFd<File>,
    returned: Option<UnixStream>,
    refused: bool,
    resize: Signal,
    decoder: InputDecoder,
    escape: Option<tokio::time::Instant>,
}

impl Local {
    pub(super) fn open(display: &Path) -> io::Result<Self> {
        let input =
            crate::clients::tty_path(libc::STDIN_FILENO).ok_or(io::ErrorKind::NotConnected)?;
        if Path::new(&input) != display {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY | libc::O_NOFOLLOW)
            .open(display)?;
        if !terminal::raw(&file) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        Ok(Self {
            tty: terminal::register(file)?,
            returned: None,
            refused: false,
            resize: signal(SignalKind::window_change())?,
            decoder: InputDecoder::default(),
            escape: None,
        })
    }

    pub(super) fn available(&self) -> bool {
        !self.refused && self.returned.is_none() && self.decoder.idle()
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    pub(super) async fn lend_display(&mut self, socket: &UnixStream) -> io::Result<()> {
        self.returned = Some(terminal::lend(socket, self.tty.get_ref()).await?);
        Ok(())
    }

    pub(super) async fn lend(
        &mut self,
        client: &mut crate::client::Client,
        created_ms: u64,
        allowed: String,
        policy: crate::keys::KeyPolicy,
    ) -> io::Result<()> {
        self.returned = client
            .direct_keys(self.tty.get_ref(), created_ms, allowed, policy)
            .await
            .map_err(io::Error::other)?;
        self.refused = self.returned.is_none();
        Ok(())
    }

    pub(super) fn pop(&mut self) -> Option<Received> {
        Some(Received {
            event: self.decoder.pop()?,
            at: Instant::now(),
        })
    }

    pub(super) async fn recv(&mut self) -> Option<Received> {
        let mut bytes = [0; CHUNK];
        loop {
            if let Some(event) = self.pop() {
                return Some(event);
            }
            tokio::select! {
                resized = self.resize.recv() => {
                    resized?;
                    let (w,h) = size();
                    return Some(Received {event:Event::Resize(w,h),at:Instant::now()});
                }
                () = crate::node::sleep_until_opt(self.escape) => {
                    self.decoder.finish_escape();
                    self.escape = None;
                }
                result = async {
                    match &mut self.returned {
                        Some(stream) => stream.read(&mut bytes).await,
                        None => terminal::read(&self.tty, &mut bytes).await,
                    }
                } => match result {
                    Ok(0) if self.returned.take().is_some() => continue,
                    Ok(0) => return None,
                    Ok(n) => {
                        self.decoder.push(&bytes[..n]).ok()?;
                        self.escape = self.decoder.escape_pending().then(|| {
                            tokio::time::Instant::now() + Duration::from_millis(12)
                        });
                    }
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(_) => return None,
                }
            }
        }
    }
}
