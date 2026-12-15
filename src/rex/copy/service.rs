use super::{CREATOR, Counts, Destination, Error, FLAVOR, Inputs, PROTOCOL, Result, Transfer};
use crate::ipc::AsyncStream;
use crate::rex::{
    data::{Channel, Source},
    flag,
    host::Host,
    id, label,
    peers::Connection,
    required,
    session::Session,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tokio_tungstenite::{WebSocketStream, tungstenite::Message};
use uuid::Uuid;

struct FsBlock {
    base: PathBuf,
    label: String,
}

struct Batch {
    start: Instant,
    paths: Vec<Option<PathBuf>>,
    pending: BTreeMap<String, usize>,
}

#[derive(Default)]
pub(crate) struct Storage {
    blocks: BTreeMap<String, FsBlock>,
    batches: BTreeMap<(String, String, String), Batch>,
}

impl Storage {
    pub fn len(&self) -> usize {
        self.blocks.len()
    }
    pub fn contains(&self, id: &str) -> bool {
        self.blocks.contains_key(id)
    }
    pub fn list<'a>(&'a self, host: &'a str) -> impl Iterator<Item = Value> + 'a {
        self.blocks.iter().map(move |(id, b)| {
            json!({"block_id":id,"creator_name":CREATOR,"flavor":FLAVOR,
            "label":b.label,"placement":"detached","host_id":host})
        })
    }

    fn reserve(&mut self, source: &Source, args: &Value) -> Result<()> {
        self.batches
            .retain(|_, b| b.start.elapsed() < Duration::from_secs(3600));
        let (batch, index, count) = match args.get("batch") {
            None if args.get("index").is_none() && args.get("count").is_none() => {
                (source.data_ref.as_str(), 0, 1)
            }
            _ => {
                let id = required(args, "batch")?;
                let count = args["count"].as_u64().unwrap_or(0);
                let index = args["index"].as_u64().unwrap_or(0);
                if id.len() > 128 || index >= count || count > 256 {
                    return Err(Error::bad("invalid upload batch"));
                }
                (id, index as usize, count as usize)
            }
        };
        if self.batches.len() >= 256 {
            return Err(Error::conflict("too many upload batches"));
        }
        let key = (source.client.clone(), source.block.clone(), batch.into());
        let batch = self.batches.entry(key).or_insert_with(|| Batch {
            start: Instant::now(),
            paths: vec![None; count],
            pending: Default::default(),
        });
        if batch.paths.len() != count
            || batch.paths[index].is_some()
            || batch.pending.contains_key(&source.data_ref)
            || batch.pending.values().any(|i| *i == index)
        {
            return Err(Error::conflict("inconsistent upload batch"));
        }
        batch.pending.insert(source.data_ref.clone(), index);
        Ok(())
    }

    fn complete(&mut self, src: &Source, path: PathBuf) -> Result<Option<String>> {
        let key = self
            .batches
            .iter()
            .find(|((c, id, _), b)| {
                c == &src.client && id == &src.block && b.pending.contains_key(&src.data_ref)
            })
            .map(|(k, _)| k.clone())
            .ok_or_else(|| Error::missing("batch no longer available"))?;
        let batch = self.batches.get_mut(&key).unwrap();
        let index = batch.pending.remove(&src.data_ref).unwrap();
        batch.paths[index] = Some(path);
        if batch.paths.iter().any(Option::is_none) {
            return Ok(None);
        }
        let batch = self.batches.remove(&key).unwrap();
        let mut quoted = Vec::new();
        for path in batch.paths.into_iter().flatten() {
            let p = path.to_string_lossy();
            if p.contains(char::is_control) {
                return Err(Error::bad("invalid upload path"));
            }
            quoted.push(format!("'{}'", p.replace('\'', "'\\''")));
        }
        Ok(Some(quoted.join(" ")))
    }
}

pub(crate) fn action<'a>(method: &'a str, p: &'a Value) -> Option<&'a str> {
    let name = match method {
        "block.method" => p["method"].as_str()?,
        v => v
            .strip_prefix("com.superlogical.terminal.")
            .or_else(|| v.strip_prefix("com.superlogical.fs."))?,
    };
    matches!(name, "upload_begin" | "download_begin").then_some(name)
}

impl Host {
    pub fn fs_block(&self, s: &mut Session, p: &Value, total: usize) -> Result<Value> {
        if self.opts.no_fs {
            return Err(Error::missing("file transfer is disabled"));
        }
        self.opts.limits.check(0, 0, 0, total + 1)?;
        let dir = p["options"]["working_dir"].as_str().unwrap_or("~");
        let base = super::path(&self.opts.home, &self.opts.home, dir)?;
        if !base.is_dir() {
            return Err(Error::missing("working directory missing"));
        }
        let id = id("block");
        let block = FsBlock {
            base,
            label: label(p, "label", "Files")?,
        };
        s.files.blocks.insert(id.clone(), block);
        self.event(&s.ids.id, "block_created", json!({"block_id":id}));
        Ok(json!({"block_id":id,"revision":s.ids.revision}))
    }

    pub async fn file_method(&self, s: &mut Session, p: &Value, method: &str) -> Result<Value> {
        let bid = required(p, "block_id")?;
        let summary = || s.files.list(&s.host).find(|v| v["block_id"] == bid);
        match method {
            "session.describe_block" => {
                let mut api = json!({});
                super::describe(&mut api, false);
                Ok(json!({"block":summary(),"api":api}))
            }
            "session.set_block_label" => {
                s.files.blocks.get_mut(bid).unwrap().label = label(p, "label", "")?;
                self.event(
                    &s.ids.id,
                    "block_label_changed",
                    json!({"block_id":bid,"label":p["label"]}),
                );
                Ok(json!({"block_id":bid,"revision":s.ids.revision}))
            }
            "block.close" => {
                s.files.blocks.remove(bid);
                self.streams.lock().await.drop_block(&s.ids.id, bid);
                self.event(&s.ids.id, "block_closed", json!({"block_id":bid}));
                Ok(json!({"block_id":bid,"revision":s.ids.revision}))
            }
            _ => Err(Error::method(method)),
        }
    }

    pub async fn begin_transfer(
        &self,
        c: &Connection,
        method: &str,
        p: &Value,
        name: &str,
    ) -> Result<Value> {
        if self.opts.no_fs {
            return Err(Error::missing("file transfer is disabled"));
        }
        let sid = required(p, "session_id")?;
        let bid = required(p, "block_id")?;
        let args = &p["args"];
        let reference = required(args, "ref")?;
        let prefix = if name == "download_begin" {
            "download:"
        } else {
            "upload:"
        };
        if !reference
            .strip_prefix(prefix)
            .is_some_and(|s| Uuid::parse_str(s).is_ok_and(|u| u.to_string() == s))
        {
            return Err(Error::bad("invalid file transfer reference"));
        }
        let shared = self.attached(c, sid).await?;
        let (base, archive) = {
            let mut s = shared.lock().await;
            if let Some(block) = s.files.blocks.get(bid) {
                (block.base.clone(), true)
            } else {
                let target = s.block(bid)?.target();
                let cwd = s
                    .client
                    .status(&target)
                    .await?
                    .cwd
                    .map(PathBuf::from)
                    .unwrap_or_else(|| self.opts.home.clone());
                (cwd, false)
            }
        };
        if method != "block.method" && method.starts_with(CREATOR) != archive {
            return Err(Error::method(method));
        }
        let args_copy = args.clone();
        let home = self.opts.home.clone();
        let uploads = self.opts.state_dir.join("rex/uploads");
        let download = prefix == "download:";
        let (job, mut metadata) = tokio::task::spawn_blocking(move || {
            prepare(&base, &home, &uploads, archive, download, &args_copy)
        })
        .await
        .map_err(|_| Error::internal("could not prepare copy"))??;
        let Some(job) = job else { return Ok(metadata) };
        let user = self.clients.lock().await.find(&c.id)?.principal["uid"]
            .as_u64()
            .unwrap_or_default() as u32;
        let source = Source {
            user,
            client: c.id.clone(),
            session: sid.into(),
            block: bid.into(),
            data_ref: reference.into(),
            protocol: Some(PROTOCOL.into()),
        };
        let mut s = shared.lock().await;
        if archive && !s.files.contains(bid) {
            return Err(Error::missing("file block closed"));
        }
        if !archive {
            s.block(bid)?;
            if !download {
                s.files.reserve(&source, args)?
            }
        }
        let ticket = self
            .streams
            .lock()
            .await
            .prepare(source, Instant::now(), Some(job))?;
        metadata["ticket"] = ticket["ticket"].clone();
        metadata["expires_in_ms"] = ticket["expires_in_ms"].clone();
        Ok(metadata)
    }
}

fn prepare(
    base: &Path,
    home: &Path,
    uploads: &Path,
    archive: bool,
    download: bool,
    args: &Value,
) -> Result<(Option<Transfer>, Value)> {
    match (archive, download) {
        (true, true) => {
            let files: Vec<String> = serde_json::from_value(args["paths"].clone())?;
            let paths = files
                .iter()
                .map(|s| super::path(base, home, s))
                .collect::<Result<Vec<_>>>()?;
            let inputs = Inputs::collect(&paths, flag(args, "recursive", false)?, true)?;
            let counts = inputs.counts;
            Ok((Some(Transfer::Send(inputs)), json!(counts)))
        }
        (true, false) => {
            let counts: Counts = serde_json::from_value(args.clone())?;
            let dest = Destination::new(
                super::path(base, home, args["path"].as_str().unwrap_or(""))?,
                counts,
            )?;
            let reply = json!({"path":dest.path});
            Ok((Some(Transfer::Receive(dest)), reply))
        }
        (false, true) => {
            let path = super::path(base, home, required(args, "path")?)?;
            if !fs::metadata(&path)?.is_file() {
                return Err(Error::bad("expected a regular file"));
            }
            let mut opts = fs::OpenOptions::new();
            opts.read(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.custom_flags(libc::O_NONBLOCK);
            }
            let file = opts.open(&path)?;
            let meta = file.metadata()?;
            if !meta.is_file() {
                return Err(Error::bad("expected a regular file"));
            }
            let modified = time::OffsetDateTime::from(meta.modified()?)
                .format(&time::format_description::well_known::Rfc3339)
                .map_err(|_| Error::bad("invalid timestamp"))?;
            let version = version(&meta, &modified);
            let mut v = json!({"path":path,"name":path.file_name().and_then(|n|n.to_str()),"size":meta.len(),"modified_at":modified,"version":version});
            if args["if_none_match"] == version {
                v["not_modified"] = json!(true);
                return Ok((None, v));
            }
            Ok((Some(Transfer::Download(file)), v))
        }
        (false, false) => {
            let size = args["size"]
                .as_u64()
                .filter(|n| *n <= 1 << 40)
                .ok_or_else(|| Error::bad("invalid file size"))?;
            let name = required(args, "name")?
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or("")
                .replace(char::is_control, "");
            if name.len() > 240 || matches!(name.as_str(), "" | "." | "..") || name.contains(':') {
                return Err(Error::bad("invalid file name"));
            }
            let target = uploads.join(Uuid::new_v4().to_string()).join(name);
            Ok((Some(Transfer::Store { target, size }), json!({})))
        }
    }
}

fn version(meta: &fs::Metadata, modified: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    hash.update(modified);
    hash.update(meta.len().to_le_bytes());
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        for n in [
            meta.dev(),
            meta.ino(),
            meta.ctime() as u64,
            meta.ctime_nsec() as u64,
        ] {
            hash.update(n.to_le_bytes());
        }
    }
    format!("{:x}", hash.finalize())
}

pub(crate) async fn serve<S: AsyncStream>(
    ws: &mut WebSocketStream<S>,
    host: &Host,
    c: &mut Channel,
    job: Transfer,
) -> Result<()> {
    let session = host.get(&c.source.session).await?;
    let id = &c.source.block;
    {
        let s = session.lock().await;
        if !s.files.contains(id) {
            s.block(id)?;
        }
    }
    let paste = match &job {
        Transfer::Store { target, .. } => Some(target.clone()),
        _ => None,
    };
    crate::rex::server::send(ws, Message::binary(c.welcome.to_vec())).await?;
    let result = async {
        tokio::select! {
            r=super::exchange(ws,job,true,false)=>r?,
            _=&mut c.cancelled=>return Err(Error::conflict("file transfer cancelled")),
        }
        if let Some(path) = paste {
            let mut s = session.lock().await;
            let target = s.block(id)?.target();
            if let Some(text) = s.files.complete(&c.source, path)? {
                s.client.paste(&target, &text, false).await?
            }
        }
        Ok(())
    }
    .await;
    super::transport::finish(ws, result).await
}
