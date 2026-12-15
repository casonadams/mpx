//! Hand off an already open local input device to a renderer. Never
//! open an input path supplied by another process. The second descriptor
//! carries back the first unhandled chunk. Its EOF returns read ownership.
use std::fs::File;
use std::io::{self, IoSlice, IoSliceMut};
use std::mem::MaybeUninit;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::MetadataExt;
use std::time::Duration;

use rustix::fs::{OFlags, fcntl_getfl};
use rustix::io::{FdFlags, fcntl_setfd};
use rustix::net::{
    RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, SendAncillaryBuffer,
    SendAncillaryMessage, SendFlags, SocketType, recvmsg, sendmsg, sockopt,
};
use rustix::termios::{LocalModes, tcgetattr};
use tokio::io::{Interest, unix::AsyncFd};
use tokio::net::UnixStream;

pub(crate) const CHUNK: usize = 4096;
pub(crate) const TIMEOUT: Duration = Duration::from_secs(1);
const SPACE: usize = rustix::cmsg_space!(ScmRights(2));

/// Called only after a positive reply on a dedicated render connection.
/// Send exactly one byte with the descriptors, outside the JSON codec.
pub(crate) async fn lend(socket: &UnixStream, tty: &File) -> io::Result<UnixStream> {
    let (reader, writer) = UnixStream::pair()?;
    let fds = [tty.as_fd(), writer.as_fd()];
    socket
        .async_io(Interest::WRITABLE, || {
            let mut space = [MaybeUninit::uninit(); SPACE];
            let mut control = SendAncillaryBuffer::new(&mut space);
            if !control.push(SendAncillaryMessage::ScmRights(&fds)) {
                return Err(io::ErrorKind::InvalidData.into());
            }
            let sent = sendmsg(
                socket,
                &[IoSlice::new(b"K")],
                &mut control,
                SendFlags::empty(),
            )?;
            if sent == 0 {
                return Err(io::ErrorKind::WriteZero.into());
            }
            Ok(())
        })
        .await?;
    Ok(reader)
}

fn receive(socket: &UnixStream) -> io::Result<[OwnedFd; 2]> {
    let mut space = [MaybeUninit::uninit(); SPACE];
    let mut control = RecvAncillaryBuffer::new(&mut space);
    let mut marker = [0u8];
    #[cfg(target_os = "linux")]
    let flags = RecvFlags::CMSG_CLOEXEC;
    #[cfg(not(target_os = "linux"))]
    let flags = RecvFlags::empty();
    let result = recvmsg(
        socket,
        &mut [IoSliceMut::new(&mut marker)],
        &mut control,
        flags,
    )?;
    if marker != *b"K"
        || result
            .flags
            .intersects(rustix::net::ReturnFlags::CTRUNC | rustix::net::ReturnFlags::TRUNC)
    {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut fds = Vec::new();
    for msg in control.drain() {
        if let RecvAncillaryMessage::ScmRights(rights) = msg {
            for fd in rights {
                fcntl_setfd(&fd, FdFlags::CLOEXEC)?;
                fds.push(fd);
            }
        }
    }
    fds.try_into()
        .map_err(|_| io::ErrorKind::InvalidData.into())
}

/// The TUI must have the same device on both ends and be in raw mode.
/// Never change the flags of a file description shared with a client.
pub(crate) fn raw(tty: &File) -> bool {
    tcgetattr(tty).is_ok_and(|attrs| {
        !attrs
            .local_modes
            .intersects(LocalModes::ICANON | LocalModes::ECHO | LocalModes::ISIG)
    })
}

pub(crate) struct Loan {
    pub tty: AsyncFd<File>,
    pub fallback: UnixStream,
}

pub(crate) fn register(file: File) -> io::Result<AsyncFd<File>> {
    // SAFETY: the File owns this nonblocking descriptor and remains
    // unchanged for the entire lifetime of the registration.
    Ok(unsafe { AsyncFd::register_with_interest(file, Interest::READABLE) }?)
}

pub(crate) async fn read(fd: &AsyncFd<File>, bytes: &mut [u8]) -> io::Result<usize> {
    use std::io::Read;
    fd.async_io(Interest::READABLE, |mut file| {
        // The attaching client owns raw mode. A stale descriptor must
        // never consume a line after the shell regains its terminal.
        if !raw(file) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        file.read(bytes)
    })
    .await
}

impl Loan {
    pub async fn accept(socket: &UnixStream, display: &File) -> io::Result<Self> {
        let loan = Self::receive(socket).await?;
        loan.check_display(display)?;
        Ok(loan)
    }

    pub(crate) fn check_display(&self, display: &File) -> io::Result<()> {
        let metadata = self.tty.get_ref().metadata()?;
        let expected = display.metadata()?;
        if metadata.rdev() != expected.rdev()
            || metadata.dev() != expected.dev()
            || metadata.ino() != expected.ino()
        {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(())
    }

    pub(crate) async fn receive(socket: &UnixStream) -> io::Result<Self> {
        let [input, fallback] = socket
            .async_io(Interest::READABLE, || receive(socket))
            .await?;
        let tty = File::from(input);
        let flags = fcntl_getfl(&tty)?;
        if !flags.contains(OFlags::NONBLOCK)
            || flags & OFlags::ACCMODE != OFlags::RDONLY
            || !raw(&tty)
            || !fcntl_getfl(&fallback)?.contains(OFlags::NONBLOCK)
            || sockopt::socket_type(&fallback)? != SocketType::STREAM
        {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let fallback = std::os::unix::net::UnixStream::from(fallback);
        if !fallback.peer_addr()?.is_unnamed() || !fallback.local_addr()?.is_unnamed() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(Self {
            tty: register(tty)?,
            fallback: UnixStream::from_std(fallback)?,
        })
    }
}
