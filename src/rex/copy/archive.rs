use super::{Counts, Error, Result, check_entry, commit::Stage};
use filetime::FileTime;
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use tar::{EntryType, Header};

struct Source {
    path: PathBuf,
    name: PathBuf,
    metadata: fs::Metadata,
    link: Option<PathBuf>,
}

#[derive(Default)]
pub struct Inputs {
    entries: Vec<Source>,
    pub counts: Counts,
}

impl Inputs {
    pub fn collect(paths: &[PathBuf], recursive: bool, patterns: bool) -> Result<Self> {
        let mut roots = BTreeSet::new();
        let mut inputs = Self::default();
        for p in paths {
            let s = p.to_str().ok_or_else(|| Error::bad("invalid input path"))?;
            if patterns && s.contains(['*', '?', '[']) {
                let mut matched = false;
                for result in glob::glob(s).map_err(|e| Error::bad(e.to_string()))? {
                    let file = result.map_err(|e| Error::bad(e.to_string()))?;
                    inputs.root(&file, recursive, &mut roots)?;
                    matched = true;
                }
                if !matched {
                    return Err(Error::missing("no matching files"));
                }
            } else {
                inputs.root(p, recursive, &mut roots)?
            }
        }
        inputs.counts.validate()?;
        Ok(inputs)
    }

    fn root(&mut self, path: &Path, recursive: bool, roots: &mut BTreeSet<PathBuf>) -> Result<()> {
        let absolute = std::path::absolute(path)?;
        let name = absolute
            .file_name()
            .map(PathBuf::from)
            .ok_or_else(|| Error::bad("expected a named source"))?;
        if !roots.insert(name.clone()) {
            return Err(Error::bad("duplicate source name"));
        }
        let metadata = fs::metadata(&absolute)?;
        if !metadata.is_dir() && !metadata.is_file() {
            return Err(Error::bad("source is not a regular file or directory"));
        }
        if metadata.is_dir() && !recursive {
            return Err(Error::bad("copying a directory requires -r"));
        }
        self.walk(absolute, name, metadata)
    }

    fn walk(&mut self, path: PathBuf, name: PathBuf, metadata: fs::Metadata) -> Result<()> {
        check_entry(&name)?;
        let link = metadata
            .is_symlink()
            .then(|| fs::read_link(&path))
            .transpose()?;
        let dir = metadata.is_dir();
        if !dir && !metadata.is_file() && link.is_none() {
            return Ok(());
        }
        self.counts.account(
            &name,
            if metadata.is_file() {
                metadata.len()
            } else {
                0
            },
        )?;
        self.entries.push(Source {
            path: path.clone(),
            name: name.clone(),
            metadata,
            link,
        });
        if dir {
            for item in fs::read_dir(&path)? {
                let item = item?;
                self.walk(
                    item.path(),
                    name.join(item.file_name()),
                    fs::symlink_metadata(item.path())?,
                )?
            }
        }
        Ok(())
    }

    pub fn write(self, writer: impl Write) -> Result<()> {
        let mut tar = tar::Builder::new(writer);
        for source in self.entries {
            let mut header = Header::new_gnu();
            header.set_metadata_in_mode(&source.metadata, tar::HeaderMode::Deterministic);
            let time = FileTime::from(source.metadata.modified()?);
            let secs = time.unix_seconds().max(0) as u64;
            header.set_mtime(secs);
            if time.nanoseconds() > 0 {
                let ts = format!("{}.{:09}", secs, time.nanoseconds());
                tar.append_pax_extensions([("mtime", ts.as_bytes())])?;
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                header.set_mode(source.metadata.permissions().mode() & 0o777);
            }
            if let Some(link) = source.link {
                header.set_entry_type(EntryType::Symlink);
                header.set_size(0);
                tar.append_link(&mut header, source.name, link)?;
            } else if source.metadata.is_dir() {
                header.set_entry_type(EntryType::Directory);
                header.set_size(0);
                tar.append_data(&mut header, source.name, io::empty())?;
            } else {
                let f = File::open(&source.path)?;
                let meta = f.metadata()?;
                if !meta.is_file() || meta.len() != source.metadata.len() {
                    return Err(Error::conflict("source changed while copying"));
                }
                let mut data = f.take(meta.len());
                tar.append_data(&mut header, source.name, &mut data)?;
                if data.limit() != 0 {
                    return Err(Error::conflict("source truncated during copy"));
                }
            }
        }
        tar.finish()?;
        Ok(())
    }
}

pub struct Destination {
    pub path: PathBuf,
    pub counts: Counts,
    directory: bool,
}

impl Destination {
    pub fn new(path: PathBuf, counts: Counts) -> Result<Self> {
        let counts = counts.validate()?;
        let path = std::path::absolute(path)?;
        let meta = match fs::symlink_metadata(&path) {
            Ok(m) => Some(m),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.into()),
        };
        let directory = meta.as_ref().is_some_and(fs::Metadata::is_dir);
        if meta.is_some_and(|m| !m.is_dir() && !m.is_file()) {
            return Err(Error::bad(
                "destination must be a directory or a regular file",
            ));
        }
        if !directory
            && (counts.roots > 1
                || path.to_string_lossy().ends_with(std::path::MAIN_SEPARATOR)
                || !path.parent().is_some_and(Path::is_dir))
        {
            return Err(Error::bad("expected an existing destination directory"));
        }
        Ok(Self {
            path,
            counts,
            directory,
        })
    }

    pub fn receive(self, reader: impl Read) -> Result<()> {
        let mut stage = Stage::new(&self.path, self.directory)?;
        let mut archive = tar::Archive::new(reader);
        let mut seen = Counts::default();
        let mut ext = Extensions::default();
        for item in archive.entries()?.raw(true) {
            let mut entry = item?;
            let kind = entry.header().entry_type();
            if kind.is_pax_local_extensions() || kind.is_gnu_longname() || kind.is_gnu_longlink() {
                if entry.size() > 65536 {
                    return Err(Error::bad("archive extension too large"));
                }
                let mut bytes = Vec::new();
                entry.read_to_end(&mut bytes)?;
                ext.add(kind, bytes)?;
                continue;
            }
            let name = ext.name.take().unwrap_or(entry.path()?.into_owned());
            check_entry(&name)?;
            let size = entry.size();
            if !kind.is_file() && size != 0 {
                return Err(Error::bad("unexpected archive entry data"));
            }
            seen.account(&name, size)?;
            if seen.entries > self.counts.entries
                || seen.roots > self.counts.roots
                || seen.size > self.counts.size
            {
                return Err(Error::bad("archive exceeds the declared transfer size"));
            }
            let time = ext.time.take().unwrap_or(FileTime::from_unix_time(
                i64::try_from(entry.header().mtime()?)
                    .map_err(|_| Error::bad("invalid file time"))?,
                0,
            ));
            let link = ext
                .link
                .take()
                .or(entry.link_name()?.map(|p| p.into_owned()));
            let output = stage.path(&name, kind.is_dir())?;
            if kind.is_file() {
                let mut f = File::create_new(&output)?;
                if io::copy(&mut entry, &mut f)? != size {
                    return Err(Error::bad("truncated file"));
                }
            } else if kind.is_dir() {
                fs::create_dir(&output)?
            } else if kind.is_symlink() {
                super::commit::symlink(
                    &name,
                    &output,
                    link.as_deref()
                        .ok_or_else(|| Error::bad("missing link target"))?,
                )?;
            } else {
                return Err(Error::bad("unsupported entry type"));
            }
            if !kind.is_symlink() {
                stage.attributes(output, time, entry.header().mode()? & 0o777)
            }
        }
        if seen != self.counts {
            return Err(Error::bad("incomplete archive"));
        }
        // The tar reader stops at the first end marker. Wait for the
        // second and the sender's explicit end-of-stream before committing.
        let mut tail = Vec::new();
        archive.into_inner().take(65537).read_to_end(&mut tail)?;
        if tail.len() < 512
            || tail.len() > 65536
            || !tail.len().is_multiple_of(512)
            || tail.iter().any(|b| *b != 0)
        {
            return Err(Error::bad("invalid or truncated tar trailer"));
        }
        stage.commit()
    }
}

#[derive(Default)]
struct Extensions {
    name: Option<PathBuf>,
    link: Option<PathBuf>,
    time: Option<FileTime>,
}
impl Extensions {
    fn add(&mut self, kind: EntryType, bytes: Vec<u8>) -> Result<()> {
        if kind.is_pax_local_extensions() {
            for ext in tar::PaxExtensions::new(&bytes) {
                let ext = ext?;
                let v = ext.value().map_err(|_| Error::bad("invalid PAX value"))?;
                match ext.key().unwrap_or_default() {
                    "mtime" => self.time = Some(timestamp(v)?),
                    "path" => self.name = Some(v.into()),
                    "linkpath" => self.link = Some(v.into()),
                    "size" => return Err(Error::bad("an alternate PAX size is unsupported")),
                    _ => {}
                }
            }
        } else {
            let path = String::from_utf8(bytes).map_err(|_| Error::bad("invalid GNU file name"))?;
            let field = if kind.is_gnu_longname() {
                &mut self.name
            } else {
                &mut self.link
            };
            *field = Some(path.trim_end_matches('\0').into())
        }
        Ok(())
    }
}

fn timestamp(v: &str) -> Result<FileTime> {
    let (whole, fraction) = v.split_once('.').unwrap_or((v, ""));
    let invalid = || Error::bad("invalid PAX modification time");
    if !fraction.bytes().all(|b| b.is_ascii_digit()) {
        return Err(invalid());
    }
    let mut nanos = fraction
        .bytes()
        .take(9)
        .fold(0u32, |a, b| 10 * a + u32::from(b - b'0'));
    nanos *= 10u32.pow(9 - fraction.len().min(9) as u32);
    let mut seconds = whole.parse::<i64>().map_err(|_| invalid())?;
    if whole.starts_with('-') && nanos != 0 {
        seconds = seconds.checked_sub(1).ok_or_else(invalid)?;
        nanos = 1_000_000_000 - nanos;
    }
    Ok(FileTime::from_unix_time(seconds, nanos))
}
