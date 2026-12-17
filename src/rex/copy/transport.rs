//! Empty binary frames are half-closes. A receiver must see the sender's
//! EOF and a client must see the server's normal close before publishing.
use super::{Destination, Error, Inputs, Result};
use crate::ipc::AsyncStream;
use crate::rex::server::{close, send};
use bytes::{Buf, Bytes};
use futures_util::StreamExt;
use std::{
    fs::File,
    io::{self, Read, Write},
    path::PathBuf,
    time::Duration,
};
use tokio::{sync::mpsc, time::timeout};
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{Message, protocol::frame::coding::CloseCode},
};

pub(crate) enum Transfer {
    Send(Inputs),
    Upload { file: File, size: u64 },
    Download(File),
    Receive(Destination),
    Store { target: PathBuf, size: u64 },
}

struct Writer(mpsc::Sender<Bytes>);
impl Write for Writer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let n = bytes.len().min(64 * 1024);
        if n > 0 {
            self.0
                .blocking_send(Bytes::copy_from_slice(&bytes[..n]))
                .map_err(|_| io::Error::other("copy cancelled"))?;
        }
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct Reader {
    rx: mpsc::Receiver<Bytes>,
    chunk: Bytes,
    eof: bool,
}
impl Read for Reader {
    fn read(&mut self, dst: &mut [u8]) -> io::Result<usize> {
        if dst.is_empty() || self.eof {
            return Ok(0);
        }
        if self.chunk.is_empty() {
            self.chunk = self
                .rx
                .blocking_recv()
                .ok_or_else(|| io::Error::other("copy interrupted"))?;
            if self.chunk.is_empty() {
                self.eof = true;
                return Ok(0);
            }
        }
        let n = self.chunk.len().min(dst.len());
        dst[..n].copy_from_slice(&self.chunk[..n]);
        self.chunk.advance(n);
        Ok(n)
    }
}

fn write(mut transfer: Transfer, tx: mpsc::Sender<Bytes>) -> Result<()> {
    let mut out = io::BufWriter::with_capacity(64 * 1024, Writer(tx));
    match transfer {
        Transfer::Send(inputs) => inputs.write(&mut out)?,
        Transfer::Upload { file, size } => {
            // A growing log must not send bytes beyond the reviewed size.
            if io::copy(&mut file.take(size), &mut out)? != size {
                return Err(Error::conflict("File changed during upload."));
            }
        }
        Transfer::Download(ref mut f) => {
            io::copy(f, &mut out)?;
        }
        _ => return Err(Error::internal("invalid sending job")),
    }
    out.flush()?;
    Ok(())
}

fn receive(transfer: Transfer, rx: mpsc::Receiver<Bytes>, server: bool) -> Result<()> {
    let mut input = Reader {
        rx,
        chunk: Bytes::new(),
        eof: false,
    };
    match transfer {
        Transfer::Receive(dest) => dest.receive(input),
        Transfer::Store { target, size } => {
            let parent = target
                .parent()
                .ok_or_else(|| Error::bad("missing destination directory"))?;
            // Only server uploads live in our private staging area.
            // A client Save dialog selects a pre-existing user folder.
            if server {
                crate::store::create_private_dir(parent)?;
            }
            let mut out = tempfile::NamedTempFile::new_in(parent)?;
            if io::copy(&mut input.by_ref().take(size + 1), &mut out)? != size {
                return Err(Error::bad("file size mismatch"));
            }
            out.flush()?;
            out.persist_noclobber(target).map_err(|e| e.error)?;
            Ok(())
        }
        _ => Err(Error::internal("invalid receiving job")),
    }
}

async fn next<S: AsyncStream>(ws: &mut WebSocketStream<S>) -> Result<Message> {
    timeout(Duration::from_secs(60), async {
        while let Some(frame) = ws.next().await {
            match frame? {
                Message::Ping(_) | Message::Pong(_) => continue,
                m => return Ok(m),
            }
        }
        Err(Error::bad("copy interrupted"))
    })
    .await
    .map_err(|_| Error::bad("transfer timed out"))?
}

async fn chunk<S: AsyncStream>(ws: &mut WebSocketStream<S>) -> Result<Bytes> {
    match next(ws).await? {
        Message::Binary(b) => Ok(b),
        Message::Close(Some(f)) => Err(Error::bad(format!(
            "transfer ended early ({})",
            f.reason.replace(char::is_control, "")
        ))),
        _ => Err(Error::bad("expected file data")),
    }
}

async fn finished<S: AsyncStream>(ws: &mut WebSocketStream<S>) -> Result<()> {
    match next(ws).await? {
        Message::Close(Some(f)) if f.code == CloseCode::Normal => Ok(()),
        Message::Close(Some(f)) => Err(Error::bad(format!(
            "copy failed ({})",
            f.reason.replace(char::is_control, "")
        ))),
        _ => Err(Error::bad("missing successful transfer close")),
    }
}

pub(crate) async fn exchange<S: AsyncStream>(
    ws: &mut WebSocketStream<S>,
    job: Transfer,
    server: bool,
    progress: bool,
) -> Result<()> {
    let (tx, mut rx) = mpsc::channel(4);
    let mut total = 0u64;
    if matches!(
        job,
        Transfer::Send(_) | Transfer::Download(_) | Transfer::Upload { .. }
    ) {
        let writer = tokio::task::spawn_blocking(move || write(job, tx));
        while let Some(bytes) = rx.recv().await {
            total += bytes.len() as u64;
            send(ws, Message::Binary(bytes)).await?;
            if progress {
                eprint!("\rSent {total} bytes")
            }
        }
        writer
            .await
            .map_err(|_| Error::internal("file sender failed"))??;
        send(ws, Message::Binary(Bytes::new())).await?;
        if !chunk(ws).await?.is_empty() {
            return Err(Error::bad("unexpected file data"));
        }
        if !server {
            finished(ws).await?
        }
    } else {
        send(ws, Message::Binary(Bytes::new())).await?;
        let reader = tokio::task::spawn_blocking(move || receive(job, rx, server));
        loop {
            let data = chunk(ws).await?;
            let end = data.is_empty();
            total += data.len() as u64;
            if progress {
                eprint!("\rReceived {total} bytes")
            }
            if end && !server {
                finished(ws).await?
            }
            if tx.send(data).await.is_err() || end {
                break;
            }
        }
        drop(tx);
        reader
            .await
            .map_err(|_| Error::internal("file receiver failed"))??;
    }
    if progress {
        eprintln!()
    }
    Ok(())
}

pub(super) async fn finish<S: AsyncStream>(
    ws: &mut WebSocketStream<S>,
    result: Result<()>,
) -> Result<()> {
    let frame = match &result {
        Ok(()) => close(CloseCode::Normal, ""),
        Err(_) => close(CloseCode::Error, "file transfer failed"),
    };
    send(ws, frame).await?;
    result
}
