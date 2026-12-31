//! Reads the sizes of everything below a folder without changing anything.

mod hardlinks;
#[cfg(unix)]
#[path = "unix.rs"]
mod sys;
#[cfg(windows)]
#[path = "windows.rs"]
mod sys;
mod walk;

use std::fs;
use std::path::Path;
use std::sync::atomic::AtomicU64;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use crate::model::{Meta, Snapshot};
use crate::{Error, Result};
use walk::{Outcome, walk};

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
    let started = Instant::now();
    let created_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
    let Outcome { tree, stats, disk } =
        walk(root, options, progress).map_err(|e| Error::io("read", root, e))?;
    let meta = Meta {
        root: root.display().to_string(),
        created_ms,
        duration_ms: started.elapsed().as_millis() as u64,
        disk,
        stats,
    };
    Ok(Snapshot { meta, tree })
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
