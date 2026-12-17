//! Explicitly selected local files. A server never supplies the source
//! paths. Hold open handles from preview through transfer so replacing a
//! pathname cannot quietly substitute a different file after confirmation.
use super::{Command, Error, Result, Sender, Worker, json, link, required};
use crate::rex::copy::Transfer;
use std::{
    fs::{File, OpenOptions},
    path::PathBuf,
    time::Duration,
};
use tokio::sync::oneshot;
use uuid::Uuid;

#[derive(Debug)]
struct Part {
    path: String,
    name: String,
    file: File,
    size: u64,
}

#[derive(Debug)]
pub struct Upload(Vec<Part>);

#[derive(Debug)]
pub struct Request {
    session: String,
    block: String,
    batch: String,
    index: usize,
    count: usize,
    part: Part,
    done: oneshot::Sender<Result<()>>,
}

fn check_count(n: usize) -> Result<()> {
    if !(1..=256).contains(&n) {
        return Err(Error::bad("Choose between 1 and 256 files."));
    }
    Ok(())
}

impl Upload {
    /// Only call with native file-drop events. Links received from a
    /// remote program always belong to the separate download flow.
    pub fn dropped(urls: &[String]) -> Result<Self> {
        check_count(urls.len())?;
        let paths = urls
            .iter()
            .map(|url| {
                let path = link::decode(url, 3 * 4096 + 8)?;
                #[cfg(windows)]
                let path = path.strip_prefix('/').unwrap_or(&path).replace('/', "\\");
                Ok(PathBuf::from(path))
            })
            .collect::<Result<_>>()?;
        Self::prepare(paths)
    }

    /// Blocking filesystem operations for a native picker or drop. Return
    /// all files for review or reject the selection as a whole.
    pub fn prepare(paths: Vec<PathBuf>) -> Result<Self> {
        check_count(paths.len())?;
        let mut files = Vec::with_capacity(paths.len());
        for path in paths {
            let text = path
                .to_str()
                .filter(|s| path.is_absolute() && s.len() <= 4096 && link::displayable(s))
                .ok_or_else(|| Error::bad("Use an absolute path with a displayable file name."))?;
            let name = path
                .file_name()
                .and_then(|s| s.to_str())
                .filter(|s| s.len() <= 240 && !s.contains([':', '\\']))
                .ok_or_else(|| Error::bad("The file name is unsupported."))?;
            if !path.symlink_metadata()?.is_file() {
                return Err(Error::bad(
                    "Choose regular files. Folders and links cannot be uploaded.",
                ));
            }
            let mut options = OpenOptions::new();
            options.read(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW);
            }
            let file = options.open(&path)?;
            let meta = file.metadata()?;
            if !meta.is_file() || meta.len() > 1 << 40 {
                return Err(Error::bad("Choose regular files up to 1 TiB each."));
            }
            files.push(Part {
                path: text.to_owned(),
                name: name.to_owned(),
                file,
                size: meta.len(),
            });
        }
        Ok(Self(files))
    }

    pub fn files(&self) -> impl Iterator<Item = (&str, u64)> {
        self.0.iter().map(|p| (p.path.as_str(), p.size))
    }

    /// Call after confirmation. The server inserts the paths together
    /// only after acknowledging every file. Dropping this future
    /// cancels the active stream and leaves unsent files unopened by it.
    pub async fn send(self, tx: Sender, session: String, block: String) -> Result<()> {
        let count = self.0.len();
        let batch = Uuid::new_v4().to_string();
        for (index, part) in self.0.into_iter().enumerate() {
            let (done, result) = oneshot::channel();
            tx.send(Command::Upload(Request {
                session: session.clone(),
                block: block.clone(),
                batch: batch.clone(),
                index,
                count,
                part,
                done,
            }))?;
            result
                .await
                .map_err(|_| Error::conflict("The upload was interrupted."))??;
        }
        Ok(())
    }
}

impl Worker {
    pub(super) async fn upload(&mut self, request: Request) -> Result<bool> {
        let Request {
            session,
            block,
            batch,
            index,
            count,
            part,
            mut done,
        } = request;
        if done.is_closed() {
            return Ok(false);
        }
        if self.board.identity.session != session
            || !self
                .board
                .focused()
                .is_some_and(|p| p.item.id == block && p.display.is_none())
        {
            let _ = done.send(Err(Error::conflict("The selected terminal changed.")));
            return Ok(false);
        }
        let reply = self
            .control
            .call(
                "com.superlogical.terminal.upload_begin",
                json!({
                    "session_id":session, "block_id":block, "args":{
                        "ref":format!("upload:{}",Uuid::new_v4()),"name":part.name,"size":part.size,
                        "batch":batch,"index":index,"count":count
                    }
                }),
            )
            .await;
        let ticket = match reply.and_then(|v| required(&v, "ticket").map(str::to_owned)) {
            Ok(ticket) => ticket,
            Err(e) => {
                let _ = done.send(Err(e.clone()));
                return if e.status >= 500 { Err(e) } else { Ok(false) };
            }
        };
        let route = self.control.terminal_route(&self.endpoint);
        self.streams.spawn(async move {
            let job = Transfer::Upload {
                file: part.file,
                size: part.size,
            };
            let transfer = route.save(&ticket, job);
            let result = tokio::select! {
                biased;
                _ = done.closed() => return None,
                r = tokio::time::timeout(Duration::from_secs(3600),transfer) =>
                    r.unwrap_or_else(|_| Err(Error::conflict("Upload timed out."))),
            };
            let _ = done.send(result);
            None
        });
        Ok(false)
    }
}
