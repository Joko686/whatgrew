//! Reads the sizes of everything below a folder without changing anything.

mod hardlinks;

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use std::{fs, io};

use crate::model::{Flags, Kind, LARGE_FILE, Meta, Name, ScanStats, Snapshot, TreeBuilder, Usage};
use crate::{Error, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct ScanOptions {
    /// Number of worker threads. `None` picks a value for this machine.
    pub threads: Option<usize>,
    /// Also enter file systems mounted below the root.
    pub cross_file_systems: bool,
}

/// Live counters for a progress display, updated while [`scan`] runs.
#[derive(Debug, Default)]
pub struct Progress {
    pub files: AtomicU64,
    pub dirs: AtomicU64,
    pub bytes: AtomicU64,
}

/// Scans `root`, which must be an absolute path from [`canonical_root`].
///
/// Fails only if the root itself cannot be read. Anything unreadable below it
/// is flagged on its folder.
pub fn scan(root: &Path, options: &ScanOptions, progress: &Progress) -> Result<Snapshot> {
    let _ = options;
    let started = Instant::now();
    let created_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
    fs::read_dir(root).map_err(|e| Error::io("read", root, e))?;

    let mut stats = ScanStats::default();
    let mut builder = TreeBuilder::new();
    let mut open = vec![(TreeBuilder::ROOT, root.to_owned())];
    while let Some((id, dir)) = open.pop() {
        stats.dirs += 1;
        progress.dirs.fetch_add(1, Relaxed);
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => {
                let denied = e.kind() == io::ErrorKind::PermissionDenied;
                let flag = if denied { Flags::DENIED } else { Flags::INCOMPLETE };
                builder.node_mut(id).flags.insert(flag);
                continue;
            }
        };
        for entry in entries {
            let Ok((entry, meta)) = entry.and_then(|e| e.metadata().map(|m| (e, m))) else {
                builder.node_mut(id).flags.insert(Flags::INCOMPLETE);
                continue;
            };
            let name = Name::from_os(&entry.file_name());
            if meta.is_symlink() {
                stats.links += 1;
            } else if meta.is_dir() {
                let child = builder.add(id, name, Kind::Dir, Usage::default());
                open.push((child, entry.path()));
            } else if meta.is_file() {
                let usage = Usage { alloc: allocated(&meta), logical: meta.len(), files: 1 };
                progress.files.fetch_add(1, Relaxed);
                progress.bytes.fetch_add(usage.alloc, Relaxed);
                if usage.alloc >= LARGE_FILE {
                    builder.add(id, name, Kind::File, usage);
                } else {
                    builder.node_mut(id).own.add(usage);
                }
            }
        }
    }
    let meta = Meta {
        root: root.display().to_string(),
        created_ms,
        duration_ms: started.elapsed().as_millis() as u64,
        disk: None,
        stats,
    };
    Ok(Snapshot { meta, tree: builder.finish() })
}

#[cfg(unix)]
fn allocated(meta: &fs::Metadata) -> u64 {
    std::os::unix::fs::MetadataExt::blocks(meta).saturating_mul(512)
}

#[cfg(not(unix))]
fn allocated(meta: &fs::Metadata) -> u64 {
    meta.len()
}

/// Resolves what the user typed to the one path that names this folder, so
/// that `.` and the full path share their snapshots.
pub fn canonical_root(path: &Path) -> Result<std::path::PathBuf> {
    let full = fs::canonicalize(path).map_err(|e| Error::io("open", path, e))?;
    if !full.is_dir() {
        return Err(Error::Usage(format!("{} is not a folder", path.display())));
    }
    #[cfg(windows)]
    if let Some(text) = full.to_str() {
        // Drop the verbatim prefix that canonicalize adds.
        if let Some(share) = text.strip_prefix(r"\\?\UNC\") {
            return Ok(format!(r"\\{share}").into());
        }
        if let Some(plain) = text.strip_prefix(r"\\?\") {
            return Ok(plain.into());
        }
    }
    Ok(full)
}
