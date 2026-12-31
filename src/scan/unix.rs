//! Lists folders with `readdir` and examines entries with `lstat`, both
//! relative to the open folder. All sizes are what `du` counts.
//!
//! `rustix` wraps the system calls safely and is part of the program anyway.

use std::ffi::{CStr, OsStr, OsString};
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

use rustix::fs::{self, AtFlags, CWD, FileType, Mode, OFlags, Stat};
use rustix::io::Errno;

use super::hardlinks::FileId;
use super::walk::{Enter, Folder, Found, SubFolder, flags_for};
use crate::model::{DiskSpace, Flags, Name, Usage};

/// The longest path that a single system call takes, with room for the final
/// zero. Linux allows 4096 bytes, macOS 1024.
const MAX_PATH: usize = 1000;

pub struct Dir(fs::Dir);

pub fn open_root(root: &Path) -> io::Result<(Dir, OsString)> {
    let path = root.as_os_str().to_owned();
    Ok((open_path(&path)?, path))
}

/// Opens a subfolder, but not the target of a link that replaced it.
pub fn open(parent: &Folder, name: &OsStr, _mount: bool) -> io::Result<Dir> {
    match &parent.dir {
        Some(dir) => open_at(dir.0.fd()?, name.as_bytes(), OFlags::RDONLY),
        None => open_path(&join(&parent.path, name)),
    }
}

/// Opens a path of any length by walking down in steps that the system takes.
fn open_path(path: &OsStr) -> io::Result<Dir> {
    let mut rest = path.as_bytes();
    let mut above: Option<OwnedFd> = None;
    while rest.len() > MAX_PATH {
        let Some(end) = rest[..MAX_PATH].iter().rposition(|&b| b == b'/').filter(|&i| i > 0) else {
            return Err(Errno::NAMETOOLONG.into());
        };
        let from = above.as_ref().map_or(CWD, AsFd::as_fd);
        above = Some(open_fd(from, &rest[..end], search_only())?);
        rest = &rest[end + 1..];
    }
    open_at(above.as_ref().map_or(CWD, AsFd::as_fd), rest, OFlags::RDONLY)
}

/// Passing through a folder does not need the right to list it.
fn search_only() -> OFlags {
    #[cfg(target_os = "linux")]
    return OFlags::PATH;
    #[cfg(not(target_os = "linux"))]
    OFlags::RDONLY
}

fn open_at(from: impl AsFd, path: &[u8], access: OFlags) -> io::Result<Dir> {
    Ok(Dir(fs::Dir::new(open_fd(from, path, access)?)?))
}

fn open_fd(from: impl AsFd, path: &[u8], access: OFlags) -> io::Result<OwnedFd> {
    let flags = access | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    rustix::io::retry_on_intr(|| fs::openat(&from, path, flags, Mode::empty())).map_err(|e| {
        // A link took the place of the folder.
        if e == Errno::LOOP { Errno::NOTDIR.into() } else { e.into() }
    })
}

pub fn join(folder: &OsStr, name: &OsStr) -> OsString {
    let mut path = OsString::with_capacity(folder.len() + 1 + name.len());
    path.push(folder);
    if !folder.as_bytes().ends_with(b"/") {
        path.push("/");
    }
    path.push(name);
    path
}

pub fn disk_space(_: &Path, dir: &Dir) -> Option<DiskSpace> {
    let info = fs::fstatvfs(dir.0.fd().ok()?).ok()?;
    let bytes = |blocks: u64| blocks.saturating_mul(info.f_frsize);
    Some(DiskSpace { total: bytes(info.f_blocks), free: bytes(info.f_bfree) })
}

pub struct Volume {
    device: Option<u64>,
    /// The folder that the volume was entered at.
    pub top: Option<FileId>,
    /// Where macOS shows the volume with the user's data a second time. The
    /// first time is through "firmlinks" such as `/Users`, and both places
    /// claim to be on the same device as `/`.
    data: Option<FileId>,
}

impl Volume {
    pub fn of(dir: &Dir) -> Volume {
        let top = dir.0.fd().and_then(fs::fstat).ok().map(|stat| file_id(&stat));
        let data = if cfg!(target_os = "macos") {
            fs::lstat("/System/Volumes/Data").ok().map(|stat| file_id(&stat))
        } else {
            None
        };
        Volume { device: top.map(|t| t.0), top, data }
    }

    /// All names of a file have the same size here. If they do not, then the
    /// file changed during the scan and any answer is as good.
    pub fn exact(&self, _: FileId) -> Option<Usage> {
        None
    }
}

#[allow(clippy::unnecessary_cast)] // The types differ between systems.
fn file_id(stat: &Stat) -> FileId {
    (stat.st_dev as u64, stat.st_ino as u64)
}

pub struct Lister;

impl Lister {
    pub fn new() -> Self {
        Lister
    }

    pub fn list(
        &mut self,
        dir: &mut Dir,
        volume: &Volume,
        cross: bool,
        found: &mut Found,
    ) -> io::Result<()> {
        while let Some(entry) = dir.0.read() {
            let entry = entry?;
            let name = entry.file_name();
            match entry.file_type() {
                _ if matches!(name.to_bytes(), b"." | b"..") => continue,
                FileType::RegularFile | FileType::Directory | FileType::Unknown => {}
                FileType::Symlink => {
                    found.stats.links += 1;
                    continue;
                }
                _ => continue,
            }
            match fs::statat(dir.0.fd()?, name, AtFlags::SYMLINK_NOFOLLOW) {
                Ok(stat) => examine(dir, name, &stat, volume, cross, found),
                Err(e) => {
                    // The folder may be readable while its entries are not.
                    if !flags_for(&e.into()).is_empty() {
                        found.flags.insert(Flags::INCOMPLETE);
                    }
                }
            }
        }
        Ok(())
    }
}

fn examine(dir: &Dir, name: &CStr, stat: &Stat, volume: &Volume, cross: bool, found: &mut Found) {
    let id = file_id(stat);
    match FileType::from_raw_mode(stat.st_mode) {
        FileType::Directory => {
            // Only folders are checked: overlay file systems report the
            // device of a lower layer for ordinary files.
            let other = volume.device.is_some_and(|d| d != id.0);
            let enter = if other && !cross {
                found.stats.links += 1;
                Enter::No(Flags::OTHER_FS)
            } else if other || Some(id) == volume.data || is_mount_point(dir, name) {
                Enter::Mount
            } else if is_dataless(stat) {
                Enter::No(Flags::NONE)
            } else {
                Enter::Yes
            };
            let name = OsStr::from_bytes(name.to_bytes());
            let label = Name::from_os(name);
            found.folders.push(SubFolder { name: name.to_owned(), label, id: Some(id), enter });
        }
        FileType::RegularFile => {
            let positive = |n: i64| u64::try_from(n).unwrap_or(0);
            let usage = Usage {
                alloc: positive(stat.st_blocks).saturating_mul(512),
                logical: positive(stat.st_size),
                files: 1,
            };
            found.stats.cloud_only += u64::from(is_dataless(stat));
            found.file(name.to_bytes(), (stat.st_nlink > 1).then_some(id), usage);
        }
        FileType::Symlink => found.stats.links += 1,
        _ => {}
    }
}

/// Tells whether another part of the same file system is mounted here, which
/// the device number does not show. Kernels before 5.8 do not know.
#[cfg(target_os = "linux")]
fn is_mount_point(dir: &Dir, name: &CStr) -> bool {
    use rustix::fs::{StatxAttributes, StatxFlags};
    let flags = AtFlags::SYMLINK_NOFOLLOW | AtFlags::NO_AUTOMOUNT | AtFlags::STATX_DONT_SYNC;
    dir.0
        .fd()
        .and_then(|fd| fs::statx(fd, name, flags, StatxFlags::empty()))
        .is_ok_and(|s| s.stx_attributes.contains(StatxAttributes::MOUNT_ROOT))
}

#[cfg(not(target_os = "linux"))]
fn is_mount_point(_: &Dir, _: &CStr) -> bool {
    false
}

/// Content that is in iCloud only. Listing such a folder would download its
/// list of files, so it must not even be opened.
#[cfg(target_os = "macos")]
fn is_dataless(stat: &Stat) -> bool {
    const SF_DATALESS: u32 = 0x4000_0000;
    stat.st_flags & SF_DATALESS != 0
}

#[cfg(not(target_os = "macos"))]
fn is_dataless(_: &Stat) -> bool {
    false
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn the_data_volume_waits_for_the_firmlinks() {
        let (mut dir, _) = open_root(Path::new("/System/Volumes")).unwrap();
        let volume = Volume::of(&dir);
        let mut found = Found::default();
        Lister::new().list(&mut dir, &volume, false, &mut found).unwrap();
        let data = found.folders.iter().find(|f| f.name == "Data").unwrap();
        assert!(data.enter == Enter::Mount);
    }
}
