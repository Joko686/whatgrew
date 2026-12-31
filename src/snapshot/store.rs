use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use super::format::{self, FormatError, Header};
use crate::model::Snapshot;
use crate::{Error, Result};

const EXTENSION: &str = "wgs";

/// The folder that holds whatgrew's own snapshots.
#[derive(Clone, Debug)]
pub struct Store {
    dir: PathBuf,
}

/// One stored snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// What `--since` accepts and `whatgrew list` prints.
    pub id: String,
    pub path: PathBuf,
    pub file_size: u64,
    pub header: Header,
}

#[derive(Debug, Default)]
pub struct Listing {
    /// Oldest first.
    pub entries: Vec<Entry>,
    /// Files that look like snapshots but cannot be read.
    pub damaged: Vec<Error>,
}

/// Which snapshots of one root survive a prune. The newest one always does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Keep {
    /// Keep at most this many.
    pub newest: Option<usize>,
    /// Keep only those created at or after this time.
    pub since_ms: Option<i64>,
}

#[derive(Debug, Default)]
pub struct Pruned {
    pub removed: Vec<Entry>,
    pub kept: usize,
}

impl Store {
    /// Uses `dir`, or `WHATGREW_DATA`, or the data folder of this user.
    /// Creates nothing until the first [`Store::save`].
    pub fn open(dir: Option<PathBuf>) -> Result<Store> {
        let dir = dir
            .or_else(|| std::env::var_os("WHATGREW_DATA").filter(|v| !v.is_empty()).map(Into::into))
            .or_else(default_dir)
            .ok_or_else(|| Error::Usage("no home folder found, set WHATGREW_DATA".into()))?;
        Ok(Store { dir })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Writes the snapshot completely or not at all.
    pub fn save(&self, snapshot: &Snapshot) -> Result<Entry> {
        create_private_dir(&self.dir).map_err(|e| Error::io("create", &self.dir, e))?;
        let bytes = format::encode(snapshot).map_err(|e| convert(&self.dir, e))?;
        let stem = format!("{:08x}-{}", root_key(&snapshot.meta.root), snapshot.meta.created_ms);
        for attempt in 0.. {
            let id = if attempt == 0 { stem.clone() } else { format!("{stem}-{attempt}") };
            let path = self.dir.join(format!("{id}.{EXTENSION}"));
            if path.exists() {
                continue;
            }
            let part = self.dir.join(format!("{id}.{}.part", std::process::id()));
            let written = write_private(&part, &bytes).and_then(|()| fs::rename(&part, &path));
            if let Err(e) = written {
                let _ = fs::remove_file(&part);
                return Err(Error::io("write", &path, e));
            }
            return read_entry(&path);
        }
        unreachable!("the loop above only ends by returning")
    }

    /// Lists the snapshots of `root`, or all of them.
    pub fn list(&self, root: Option<&str>) -> Result<Listing> {
        let mut listing = Listing::default();
        let files = match fs::read_dir(&self.dir) {
            Ok(files) => files,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(listing),
            Err(e) => return Err(Error::io("read", &self.dir, e)),
        };
        for file in files {
            let path = file.map_err(|e| Error::io("read", &self.dir, e))?.path();
            if path.extension().is_none_or(|e| e != EXTENSION) {
                continue;
            }
            match read_entry(&path) {
                Ok(e) if root.is_none_or(|r| r == e.header.meta.root) => listing.entries.push(e),
                Ok(_) => {}
                Err(e) => listing.damaged.push(e),
            }
        }
        listing.entries.sort_by(|a, b| {
            let key = |e: &Entry| (e.header.meta.created_ms, e.id.clone());
            key(a).cmp(&key(b))
        });
        Ok(listing)
    }

    pub fn load(&self, entry: &Entry) -> Result<Snapshot> {
        let bytes = fs::read(&entry.path).map_err(|e| Error::io("read", &entry.path, e))?;
        format::decode(&bytes).map_err(|e| convert(&entry.path, e))
    }

    /// Removes old snapshots of `root`. With `dry_run` it only reports them.
    pub fn prune(&self, root: &str, keep: Keep, dry_run: bool) -> Result<Pruned> {
        let entries = self.list(Some(root))?.entries;
        let count = entries.len();
        let mut pruned = Pruned::default();
        for (i, entry) in entries.into_iter().enumerate() {
            let newer = count - 1 - i;
            let surplus = keep.newest.is_some_and(|n| newer >= n);
            let old = keep.since_ms.is_some_and(|t| entry.header.meta.created_ms < t);
            if newer == 0 || !(surplus || old) {
                pruned.kept += 1;
                continue;
            }
            if !dry_run {
                fs::remove_file(&entry.path).map_err(|e| Error::io("remove", &entry.path, e))?;
            }
            pruned.removed.push(entry);
        }
        Ok(pruned)
    }
}

fn read_entry(path: &Path) -> Result<Entry> {
    let failed = |e| Error::io("read", path, e);
    let file = fs::File::open(path).map_err(failed)?;
    let file_size = file.metadata().map_err(failed)?.len();
    let mut bytes = Vec::new();
    file.take(format::HEADER_LIMIT as u64).read_to_end(&mut bytes).map_err(failed)?;
    let header = format::decode_header(&bytes).map_err(|e| convert(path, e))?;
    let id = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    Ok(Entry { id, path: path.to_owned(), file_size, header })
}

fn convert(path: &Path, error: FormatError) -> Error {
    match error {
        FormatError::Damaged(reason) => Error::Damaged { path: path.to_owned(), reason },
        FormatError::TooNew(version) => Error::TooNew { path: path.to_owned(), version },
        FormatError::TooLarge(what) => Error::Usage(what.into()),
    }
}

/// FNV-1a. Only groups file names, the header holds the real root.
fn root_key(root: &str) -> u32 {
    root.bytes().fold(0x811C_9DC5, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193))
}

fn default_dir() -> Option<PathBuf> {
    let env = |name| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    if cfg!(windows) {
        env("LOCALAPPDATA").map(|d| d.join("whatgrew"))
    } else if cfg!(target_os = "macos") {
        env("HOME").map(|d| d.join("Library/Application Support/whatgrew"))
    } else {
        let data = env("XDG_DATA_HOME").filter(|d| d.is_absolute());
        data.or_else(|| env("HOME").map(|d| d.join(".local/share"))).map(|d| d.join("whatgrew"))
    }
}

/// Snapshots contain file names, so nobody else gets to read them. On Windows
/// the folder inherits the user-only access rights of the profile.
fn create_private_dir(dir: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)
}

fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}
