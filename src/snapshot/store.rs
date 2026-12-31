use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::format::{self, FormatError, HEADER_LIMIT, Header};
use crate::model::Snapshot;
use crate::{Error, Result};

const EXTENSION: &str = "wgs";

/// Added to the file name while a snapshot is being written.
const PART: &str = ".part";

/// Nobody writes a snapshot for that long, so what is older was left behind by
/// a crash.
const ABANDONED: Duration = Duration::from_secs(24 * 60 * 60);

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
        let bytes = format::encode(snapshot).map_err(|e| convert(&self.dir, e))?;
        create_private_dir(&self.dir).map_err(|e| Error::io("create", &self.dir, e))?;
        self.remove_abandoned();
        let stem = id_stem(snapshot.meta.created_ms);
        let mut denied = 0;
        for attempt in 0.. {
            let id = if attempt == 0 { stem.clone() } else { format!("{stem}-{attempt}") };
            let path = self.dir.join(format!("{id}.{EXTENSION}"));
            let part = self.dir.join(format!("{id}.{EXTENSION}{PART}"));
            if path.exists() {
                continue;
            }
            // Whoever creates the partial file owns the id until it is gone.
            let file = match create_private(&part) {
                Ok(file) => file,
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                // Windows says this while another process is removing the file.
                // In a folder without write access it would never end.
                Err(e) if e.kind() == io::ErrorKind::PermissionDenied && denied < 100 => {
                    denied += 1;
                    continue;
                }
                Err(e) => return Err(Error::io("write", &part, e)),
            };
            // Another process may have used the id and let go of it just before.
            if path.exists() {
                drop(file);
                let _ = fs::remove_file(&part);
                continue;
            }
            if let Err(e) = write_all(file, &bytes).and_then(|()| fs::rename(&part, &path)) {
                let _ = fs::remove_file(&part);
                return Err(Error::io("write", &path, e));
            }
            // Makes the new name survive a power failure, where that is possible.
            #[cfg(unix)]
            let _ = fs::File::open(&self.dir).and_then(|dir| dir.sync_all());
            return read_entry(&path);
        }
        unreachable!("the loop above only ends by returning")
    }

    /// Removes partial files that a crash left behind. A failure is no reason
    /// not to save.
    fn remove_abandoned(&self) {
        for file in fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let name = file.file_name();
            let ours =
                name.to_str().and_then(|n| n.strip_suffix(PART)).is_some_and(is_snapshot_name);
            let age = file.metadata().ok().filter(|m| m.is_file()).and_then(|m| m.modified().ok());
            if ours && age.and_then(|t| t.elapsed().ok()).is_some_and(|age| age > ABANDONED) {
                let _ = fs::remove_file(file.path());
            }
        }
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
            if path.extension().is_none_or(|e| e != EXTENSION) || path.is_dir() {
                continue;
            }
            match read_entry(&path) {
                Ok(e) if root.is_none_or(|r| r == e.header.meta.root) => listing.entries.push(e),
                Ok(_) => {}
                // Another process pruned it after the folder was listed.
                Err(Error::Io { source, .. }) if source.kind() == io::ErrorKind::NotFound => {}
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
    ///
    /// Damaged snapshots are neither removed nor counted, so the newest one that
    /// stays is an intact one.
    pub fn prune(&self, root: &str, keep: Keep, dry_run: bool) -> Result<Pruned> {
        let mut entries = self.list(Some(root))?.entries;
        entries.retain(|e| fs::read(&e.path).is_ok_and(|bytes| format::verify(&bytes).is_ok()));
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
                match fs::remove_file(&entry.path) {
                    // Another process was faster.
                    Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                    result => result.map_err(|e| Error::io("remove", &entry.path, e))?,
                }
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
    file.take(HEADER_LIMIT as u64).read_to_end(&mut bytes).map_err(failed)?;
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

/// The start of an id: seconds since 2025, nine digits until the year 2056.
///
/// Digits only, because `--since` reads `12d` as an age. The last three or four
/// are enough to tell the snapshots of one folder apart.
fn id_stem(created_ms: i64) -> String {
    const START_OF_2025: i64 = 1_735_689_600;
    format!("{:09}", (created_ms.div_euclid(1000) - START_OF_2025).max(0))
}

/// Whether a file name is one that [`Store::save`] could have chosen.
fn is_snapshot_name(name: &str) -> bool {
    let number = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let Some((id, EXTENSION)) = name.rsplit_once('.') else { return false };
    let (stem, attempt) = id.split_once('-').unwrap_or((id, "0"));
    stem.len() >= 9 && number(stem) && number(attempt)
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

/// Snapshots contain file names, so nobody else gets to read them.
///
/// On Windows files inherit the access rights of their folder. The default
/// folder is in the user's profile, which other users cannot read. A folder
/// chosen with `WHATGREW_DATA` keeps the rights it has.
fn create_private_dir(dir: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)?;
    #[cfg(unix)]
    close_to_others(dir)?;
    Ok(())
}

/// Takes the access of others away from a folder that existed before, but only
/// if nothing else is in it: `WHATGREW_DATA` may name a folder that is shared
/// for a reason. The snapshots in it are private either way.
#[cfg(unix)]
fn close_to_others(dir: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mode = fs::metadata(dir)?.permissions().mode();
    // A sticky folder such as /tmp belongs to everyone.
    if mode & 0o077 == 0 || mode & 0o1000 != 0 {
        return Ok(());
    }
    for file in fs::read_dir(dir)? {
        let name = file?.file_name();
        let name = name.to_str().unwrap_or_default();
        if !is_snapshot_name(name.strip_suffix(PART).unwrap_or(name)) {
            return Ok(());
        }
    }
    match fs::set_permissions(dir, fs::Permissions::from_mode(mode & !0o077)) {
        // Someone else's folder.
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => Ok(()),
        result => result,
    }
}

fn create_private(path: &Path) -> io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

fn write_all(mut file: fs::File, bytes: &[u8]) -> io::Result<()> {
    file.write_all(bytes)?;
    file.sync_all()
}
