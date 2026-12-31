//! Scans generated folder trees and compares with what else can be known
//! about them. Cases that the system does not support print a note.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use whatgrew::model::{Flags, Kind, Name, Snapshot, Usage};
use whatgrew::scan::{Progress, ScanOptions, canonical_root, scan};

const MIB: usize = 1024 * 1024;

struct Sandbox {
    _temp: tempfile::TempDir,
    /// Taken literally on Windows, so that any name and length works.
    root: PathBuf,
}

impl Sandbox {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(temp.path()).unwrap().join("tree");
        fs::create_dir(&root).unwrap();
        Sandbox { _temp: temp, root }
    }

    fn path(&self, path: &str) -> PathBuf {
        path.split('/').fold(self.root.clone(), |p, name| p.join(name))
    }

    fn dir(&self, path: &str) -> PathBuf {
        let path = self.path(path);
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn write(&self, path: &str, len: usize) -> PathBuf {
        let path = self.path(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut file = File::create(&path).unwrap();
        file.write_all(&noise(len)).unwrap();
        // Some file systems only allocate blocks when the data is flushed.
        file.sync_all().unwrap();
        path
    }

    fn scan(&self) -> Snapshot {
        self.scan_with(&ScanOptions::default())
    }

    fn scan_with(&self, options: &ScanOptions) -> Snapshot {
        scan(&canonical_root(&self.root).unwrap(), options, &Progress::default()).unwrap()
    }
}

/// Random-looking content, so that compressing file systems keep its size.
fn noise(len: usize) -> Vec<u8> {
    let mut x = 0x9E37_79B9_7F4A_7C15u64;
    let mut bytes = Vec::with_capacity(len + 8);
    while bytes.len() < len {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        bytes.extend_from_slice(&x.to_le_bytes());
    }
    bytes.truncate(len);
    bytes
}

/// Usage and flags at a path, `None` if the tree has no such node.
fn at(snapshot: &Snapshot, path: &str) -> Option<(Kind, Usage, Flags)> {
    let wanted: Vec<Name> = path.split('/').filter(|p| !p.is_empty()).map(Name::from).collect();
    let tree = &snapshot.tree;
    let i = (0..tree.nodes().len()).find(|&i| tree.path(i).0 == wanted)?;
    Some((tree.nodes()[i].kind, tree.totals()[i], tree.nodes()[i].flags))
}

fn flags(snapshot: &Snapshot) -> Vec<(String, Flags)> {
    snapshot.tree.skipped().iter().map(|s| (s.path.to_string(), s.flags)).collect()
}

fn run(program: &str, args: &[&std::ffi::OsStr]) -> bool {
    Command::new(program).args(args).output().is_ok_and(|o| o.status.success())
}

/// A bit of everything that all systems support.
fn mixed_tree() -> Sandbox {
    let s = Sandbox::new();
    for i in 0..12 {
        for j in 0..6 {
            s.write(&format!("dir{i}/sub{j}/small"), 5_000 + 997 * i * j);
            s.write(&format!("dir{i}/sub{j}/ümläut 🦀"), 9_000);
        }
        s.write(&format!("dir{i}/large"), MIB + i * 100_000);
        s.write(&format!("dir{i}/empty"), 0);
        s.dir(&format!("dir{i}/no files"));
    }
    for i in 0..12 {
        let from = s.path(&format!("dir{i}/sub0/small"));
        fs::hard_link(from, s.path(&format!("dir{}/linked", (i * 5) % 12))).unwrap();
        let from = s.path(&format!("dir{i}/large"));
        fs::hard_link(from, s.path(&format!("dir{}/sub1/linked large", (i * 7) % 12))).unwrap();
    }
    s
}

#[test]
fn totals_match_an_independent_measurement() {
    let s = mixed_tree();
    let snapshot = s.scan();
    assert_eq!(snapshot.tree.total().files, 12 * (6 * 2 + 2));
    assert_eq!(snapshot.meta.stats.hardlinks, 24);
    assert_eq!(snapshot.meta.stats.dirs, 1 + 12 * 8);
    assert_eq!(flags(&snapshot), []);
    compare_independently(&s, snapshot.tree.total());
    let disk = snapshot.meta.disk.expect("space on the volume");
    assert!(disk.total > disk.free && disk.free > 0);
}

/// `du` counts folders and links too, so their blocks are added.
#[cfg(unix)]
fn compare_independently(s: &Sandbox, total: Usage) {
    use std::os::unix::fs::MetadataExt;
    let out = Command::new("du").arg("-skx").arg(&s.root).output().unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    let du: u64 = text.split_whitespace().next().unwrap().parse().unwrap();
    let mut blocks = fs::symlink_metadata(&s.root).unwrap().blocks();
    let mut open = vec![s.root.clone()];
    while let Some(dir) = open.pop() {
        for entry in fs::read_dir(dir).unwrap().map(Result::unwrap) {
            let meta = entry.metadata().unwrap();
            blocks += if meta.is_file() { 0 } else { meta.blocks() };
            if meta.is_dir() {
                open.push(entry.path());
            }
        }
    }
    assert_eq!((total.alloc + blocks * 512).div_ceil(1024), du);
}

/// `GetCompressedFileSizeW` does not round up to whole clusters.
#[cfg(windows)]
fn compare_independently(s: &Sandbox, total: Usage) {
    let cluster = windows::cluster_size(&s.root);
    let mut sum = Usage::default();
    let mut ids = std::collections::HashSet::new();
    let mut open = vec![s.root.clone()];
    while let Some(dir) = open.pop() {
        for entry in fs::read_dir(dir).unwrap().map(Result::unwrap) {
            let path = entry.path();
            if entry.file_type().unwrap().is_dir() {
                open.push(path);
            } else if ids.insert(windows::file_index(&path)) {
                sum.add(Usage {
                    alloc: windows::compressed_size(&path).next_multiple_of(cluster),
                    logical: fs::metadata(&path).unwrap().len(),
                    files: 1,
                });
            }
        }
    }
    assert_eq!(total, sum);
}

#[test]
fn any_number_of_threads_gives_the_same_tree() {
    let s = mixed_tree();
    let trees = [1, 2, 16, 1, 16].map(|threads| {
        let snapshot = s.scan_with(&ScanOptions { threads: Some(threads), ..Default::default() });
        (snapshot.tree, snapshot.meta.stats)
    });
    for tree in &trees[1..] {
        assert!(tree == &trees[0]);
    }
}

#[test]
fn progress_ends_at_what_was_seen() {
    let s = Sandbox::new();
    s.write("a/large", 2 * MIB);
    s.write("small", 5_000);
    let progress = Progress::default();
    let snapshot = scan(&canonical_root(&s.root).unwrap(), &Default::default(), &progress).unwrap();
    assert_eq!(progress.files.load(Relaxed), 2);
    assert_eq!(progress.dirs.load(Relaxed), 2);
    assert_eq!(progress.bytes.load(Relaxed), snapshot.tree.total().alloc);
}

#[test]
fn hard_links_count_at_the_first_path() {
    let s = Sandbox::new();
    let large = s.write("m/z", 2 * MIB);
    s.dir("m/a/b");
    s.dir("m-");
    for other in ["m/zz", "m/a/b/c", "m-/a", "n"] {
        fs::hard_link(&large, s.path(other)).unwrap();
    }
    let small = s.write("y/file", 6_000);
    s.dir("x/deep");
    fs::hard_link(&small, s.path("x/deep/file")).unwrap();
    fs::hard_link(&small, s.path("x/file")).unwrap();

    let snapshot = s.scan();
    assert_eq!(snapshot.meta.stats.hardlinks, 6);
    let (kind, usage, _) = at(&snapshot, "m/a/b/c").unwrap();
    assert_eq!((kind, usage.logical), (Kind::File, 2 * MIB as u64));
    assert_eq!(at(&snapshot, "x/deep").unwrap().1.logical, 6_000);
    assert_eq!(snapshot.tree.total().files, 2);
    assert_eq!(snapshot.tree.nodes().iter().filter(|n| n.kind == Kind::File).count(), 1);
}

/// On NTFS, a folder keeps the size that a file had when it was last changed
/// through the name in that folder.
#[test]
fn hard_links_agree_on_the_current_size() {
    let s = Sandbox::new();
    let small = s.write("b/small", 5_000);
    let grown = s.write("b/grown", 5_000);
    s.dir("a");
    fs::hard_link(&small, s.path("a/small")).unwrap();
    fs::hard_link(&grown, s.path("a/grown")).unwrap();
    for (path, len) in [(small, 60_000), (grown, 2 * MIB)] {
        let mut file = File::options().append(true).open(path).unwrap();
        file.write_all(&noise(len - 5_000)).unwrap();
        file.sync_all().unwrap();
    }
    let snapshot = s.scan();
    assert_eq!(at(&snapshot, "a").unwrap().1.logical, 60_000 + 2 * MIB as u64);
    assert_eq!(at(&snapshot, "a/grown").map(|n| n.0), Some(Kind::File));
    assert_eq!(at(&snapshot, "b").unwrap().1, Usage::default());
    assert_eq!(snapshot.tree, s.scan().tree);
}

#[test]
fn files_that_are_being_written_count_in_full() {
    let s = Sandbox::new();
    let mut new = File::create(s.path("new")).unwrap();
    s.write("old", 2 * MIB);
    let mut old = File::options().append(true).open(s.path("old")).unwrap();
    for file in [&mut new, &mut old] {
        file.write_all(&noise(3 * MIB)).unwrap();
    }
    let snapshot = s.scan();
    assert_eq!(at(&snapshot, "").unwrap().1.logical, 8 * MIB as u64);
}

#[test]
fn links_are_counted_and_not_followed() {
    let s = Sandbox::new();
    s.write("real/file", 5_000);
    s.dir("links");
    let (up, real) = (s.root.clone(), s.path("real"));
    #[cfg(unix)]
    let made = {
        use std::os::unix::fs::symlink;
        symlink("..", s.path("links/loop")).unwrap();
        symlink(up, s.path("links/up")).unwrap();
        symlink(&real, s.path("links/dir")).unwrap();
        symlink(real.join("file"), s.path("links/file")).unwrap();
        symlink("nowhere", s.path("links/broken")).unwrap();
        5
    };
    #[cfg(windows)]
    let made = {
        use std::os::windows::fs::{symlink_dir, symlink_file};
        let plain = |p: &Path| p.to_str().unwrap().trim_start_matches(r"\\?\").to_owned();
        for (link, target) in [("links/up", &up), ("links/dir", &real)] {
            let args = ["/c", "mklink", "/J", &plain(&s.path(link)), &plain(target)];
            assert!(run("cmd", &args.map(std::ffi::OsStr::new)), "cannot create a junction");
        }
        // A junction to nowhere must not count as a problem.
        s.dir("gone");
        let args = ["/c", "mklink", "/J", &plain(&s.path("links/broken")), &plain(&s.path("gone"))];
        assert!(run("cmd", &args.map(std::ffi::OsStr::new)));
        fs::remove_dir(s.path("gone")).unwrap();
        let symlinks = symlink_dir("..", s.path("links/loop"))
            .and_then(|()| symlink_file(real.join("file"), s.path("links/file")));
        match symlinks {
            Ok(()) => 5,
            Err(e) => {
                eprintln!("skipped: symbolic links need developer mode ({e})");
                3
            }
        }
    };
    let snapshot = s.scan();
    assert_eq!(snapshot.meta.stats.links, made);
    assert_eq!(snapshot.meta.stats.dirs, 3);
    assert_eq!(snapshot.tree.total().files, 1);
    assert_eq!(flags(&snapshot), []);
}

#[test]
fn sparse_files_count_what_they_occupy() {
    let s = Sandbox::new();
    let file = File::create(s.path("sparse")).unwrap();
    #[cfg(windows)]
    if !windows::set_sparse(&file) {
        return eprintln!("skipped: no sparse files here");
    }
    file.set_len(64 * MIB as u64).unwrap();
    {
        use std::io::{Seek, SeekFrom};
        let mut file = &file;
        file.seek(SeekFrom::Start(32 * MIB as u64)).unwrap();
        file.write_all(&noise(2 * MIB)).unwrap();
    }
    file.sync_all().unwrap();
    drop(file);
    let (kind, usage, _) = at(&s.scan(), "sparse").unwrap();
    assert_eq!((kind, usage.logical), (Kind::File, 64 * MIB as u64));
    assert!((2 * MIB as u64..4 * MIB as u64).contains(&usage.alloc), "{usage:?}");
}

#[test]
fn a_folder_without_access_is_flagged() {
    let s = Sandbox::new();
    s.write("open/file", 5_000);
    s.write("closed/file", 5_000);
    let _guard = Closed::new(s.path("closed"));
    if fs::read_dir(s.path("closed")).is_ok() {
        return eprintln!("skipped: this user can read everything");
    }
    let snapshot = s.scan();
    assert_eq!(flags(&snapshot), [("closed".into(), Flags::DENIED)]);
    assert_eq!(snapshot.tree.total().files, 1);

    let root = canonical_root(&s.path("closed")).unwrap();
    let error = scan(&root, &Default::default(), &Progress::default()).unwrap_err();
    assert!(error.to_string().starts_with("cannot read"), "{error}");
}

#[test]
fn a_missing_root_is_an_error() {
    let s = Sandbox::new();
    assert!(scan(&s.path("missing"), &Default::default(), &Progress::default()).is_err());
    let file = s.write("file", 1);
    assert!(scan(&file, &Default::default(), &Progress::default()).is_err());
}

/// A folder that cannot be listed until this is dropped.
struct Closed(PathBuf);

#[cfg(unix)]
impl Closed {
    fn new(path: PathBuf) -> Self {
        set_mode(&path, 0);
        Closed(path)
    }
}

#[cfg(unix)]
impl Drop for Closed {
    fn drop(&mut self) {
        set_mode(&self.0, 0o755);
    }
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

#[cfg(windows)]
impl Closed {
    fn new(path: PathBuf) -> Self {
        // S-1-1-0 is "Everyone" in any language.
        assert!(run("icacls", &[path.as_ref(), "/deny".as_ref(), "*S-1-1-0:(RD)".as_ref()]));
        Closed(path)
    }
}

#[cfg(windows)]
impl Drop for Closed {
    fn drop(&mut self) {
        run("icacls", &[self.0.as_ref(), "/remove:d".as_ref(), "*S-1-1-0".as_ref()]);
    }
}

#[cfg(unix)]
#[test]
fn entries_that_cannot_be_examined_are_flagged() {
    let s = Sandbox::new();
    s.write("listed/file", 5_000);
    // Names can be read, but nothing about the files behind them.
    set_mode(&s.path("listed"), 0o444);
    let blocked = fs::metadata(s.path("listed/file")).is_err();
    let snapshot = s.scan();
    set_mode(&s.path("listed"), 0o755);
    if !blocked {
        return eprintln!("skipped: this user can read everything");
    }
    assert_eq!(flags(&snapshot), [("listed".into(), Flags::INCOMPLETE)]);
}

#[test]
fn long_paths_and_deep_trees() {
    let s = Sandbox::new();
    let mut long = s.root.clone();
    // macOS takes no path of more than 1024 bytes.
    for _ in 0..if cfg!(target_os = "macos") { 6 } else { 12 } {
        long.push("a long name for a folder, repeated often ".repeat(3).trim_end());
        fs::create_dir(&long).unwrap();
    }
    fs::write(long.join("file"), noise(5_000)).unwrap();
    assert!(long.as_os_str().len() > 700);
    assert_eq!(s.scan().tree.total().files, 1);

    // Making and removing such a tree takes Windows a while.
    const DEPTH: usize = if cfg!(windows) { 400 } else { 3_000 };
    let s = Sandbox::new();
    // A second folder on each level keeps many folders waiting.
    make_deep(&s.root, DEPTH);
    let snapshot = s.scan();
    let root = s.root.clone();
    // `remove_dir_all` keeps every level open on Unix, `rm` does not.
    #[cfg(unix)]
    assert!(run("rm", &["-rf".as_ref(), root.as_ref()]));
    #[cfg(windows)]
    fs::remove_dir_all(root).unwrap();
    assert_eq!(flags(&snapshot), []);
    assert_eq!(snapshot.meta.stats.dirs, 1 + 2 * DEPTH as u64);
    assert_eq!(snapshot.tree.total().files, DEPTH as u64);
}

#[cfg(unix)]
fn make_deep(root: &Path, depth: usize) {
    use rustix::fs::{Mode, OFlags, mkdirat, openat};
    let mode = Mode::from_raw_mode(0o755);
    let mut dir = std::os::fd::OwnedFd::from(File::open(root).unwrap());
    for _ in 0..depth {
        for name in ["d", "e"] {
            mkdirat(&dir, name, mode).unwrap();
        }
        openat(&dir, "f", OFlags::CREATE | OFlags::WRONLY, mode).unwrap();
        dir = openat(&dir, "d", OFlags::RDONLY | OFlags::DIRECTORY, mode).unwrap();
    }
}

#[cfg(windows)]
fn make_deep(root: &Path, depth: usize) {
    let mut dir = root.as_os_str().to_owned();
    for _ in 0..depth {
        for name in [r"\e", r"\d"] {
            let mut path = dir.clone();
            path.push(name);
            fs::create_dir(path).unwrap();
        }
        let mut file = dir.clone();
        file.push(r"\f");
        File::create(file).unwrap();
        dir.push(r"\d");
    }
}

/// Names that are not text must neither get lost nor be mixed up.
#[test]
fn names_that_are_not_text() {
    use std::ffi::OsString;
    #[cfg(unix)]
    let names = {
        use std::os::unix::ffi::OsStringExt;
        [b"\xff".to_vec(), b"\xfe".to_vec(), b"line\nbreak".to_vec()].map(OsString::from_vec)
    };
    #[cfg(windows)]
    let names = {
        use std::os::windows::ffi::OsStringExt;
        let dot = "dot.".encode_utf16().collect::<Vec<_>>();
        [vec![0xD800], vec![0xD801, 0x61], dot].map(|n| OsString::from_wide(&n))
    };
    let s = Sandbox::new();
    for name in &names {
        let dir = s.root.join(name);
        if let Err(e) = fs::create_dir(&dir) {
            return eprintln!("skipped: this file system wants names to be text ({e})");
        }
        File::create(dir.join(name)).unwrap().write_all(&noise(2 * MIB)).unwrap();
    }
    let snapshot = s.scan();
    assert_eq!(flags(&snapshot), []);
    assert_eq!(snapshot.tree.total().files, 3);
    for name in names.iter().map(|n| Name::from_os(n)) {
        let count = snapshot.tree.nodes().iter().filter(|n| n.name == name).count();
        assert_eq!(count, 2, "{name:?}");
    }
}

#[test]
fn a_tree_that_changes_during_the_scan() {
    let s = Sandbox::new();
    for i in 0..40 {
        s.write(&format!("stable/{i}/file"), 5_000);
    }
    s.dir("busy");
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        for t in 0..2 {
            let (s, done) = (&s, &done);
            scope.spawn(move || {
                let mut i = 0;
                while !done.load(Relaxed) {
                    let dir = s.path(&format!("busy/{t}-{}", i % 7));
                    fs::create_dir_all(dir.join("sub")).unwrap();
                    fs::write(dir.join("sub/new"), noise(5_000)).unwrap();
                    fs::write(dir.join("empty"), b"").unwrap();
                    fs::remove_dir_all(&dir).unwrap();
                    i += 1;
                }
            });
        }
        let snapshots: Vec<_> = (0..60).map(|_| s.scan()).collect();
        done.store(true, Relaxed);
        for snapshot in snapshots {
            assert_eq!(at(&snapshot, "stable").unwrap().1.files, 40);
            assert_eq!(flags(&snapshot), []);
        }
    });
}

/// `/dev` holds devices and, on every common system, further mounts.
#[cfg(target_os = "linux")]
#[test]
fn other_file_systems_are_flagged() {
    let mounts = fs::read_to_string("/proc/self/mountinfo").unwrap();
    if !mounts.lines().any(|m| m.split(' ').nth(4) == Some("/dev/pts")) {
        return eprintln!("skipped: /dev/pts is not mounted");
    }
    let snapshot = scan(Path::new("/dev"), &Default::default(), &Progress::default()).unwrap();
    assert_eq!(at(&snapshot, "pts").unwrap().2, Flags::OTHER_FS);
}

/// Needs a kernel that lets ordinary users mount in a namespace of their own.
#[cfg(target_os = "linux")]
#[test]
fn bind_mounts_are_read_once() {
    let s = Sandbox::new();
    s.write("source/deep/file", 2 * MIB);
    for dir in ["a", "source/again", "z"] {
        s.dir(dir);
    }
    let script = r#"
        mount --bind source a && mount --bind source/deep z && mount --bind . source/again &&
        mount -t tmpfs none source/again/z && echo mounted >&2 && exec "$0" --json --no-save $1"#;
    let whatgrew = |option: &str| {
        let mut command = Command::new("unshare");
        command.args(["--user", "--map-root-user", "--mount", "sh", "-c", script]);
        command.args([env!("CARGO_BIN_EXE_whatgrew"), option]).current_dir(&s.root);
        command.env("WHATGREW_DATA", s._temp.path().join("data")).output().unwrap()
    };
    for option in ["", "--cross-file-systems"] {
        let out = whatgrew(option);
        let log = String::from_utf8_lossy(&out.stderr).into_owned();
        if !log.contains("mounted") {
            return eprintln!("skipped: no private mounts here ({})", log.trim());
        }
        let report: serde_json::Value = serde_json::from_slice(&out.stdout).expect(&log);
        let text = report.to_string();
        assert!(text.contains("2097152"), "{text}");
        assert!(!text.contains("4194304"), "counted twice: {text}");
    }
}

#[cfg(windows)]
mod windows {
    use std::fs::File;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::AsRawHandle;
    use std::path::Path;
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetCompressedFileSizeW, GetDiskFreeSpaceW,
        GetFileInformationByHandle,
    };
    use windows_sys::Win32::System::IO::DeviceIoControl;
    use windows_sys::Win32::System::Ioctl::{FSCTL_SET_COMPRESSION, FSCTL_SET_SPARSE};

    use super::*;

    pub fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain([0]).collect()
    }

    pub fn cluster_size(path: &Path) -> u64 {
        let mut path = wide(path);
        path.splice(path.len() - 1.., [u16::from(b'\\'), 0]);
        let (mut sectors, mut bytes, mut free, mut total) = (0, 0, 0, 0);
        // SAFETY: the path ends with a zero, the results are valid for writes.
        let ok = unsafe {
            GetDiskFreeSpaceW(path.as_ptr(), &mut sectors, &mut bytes, &mut free, &mut total)
        };
        assert_ne!(ok, 0);
        u64::from(sectors) * u64::from(bytes)
    }

    pub fn compressed_size(path: &Path) -> u64 {
        let mut high = 0;
        // SAFETY: the path ends with a zero.
        let low = unsafe { GetCompressedFileSizeW(wide(path).as_ptr(), &mut high) };
        u64::from(high) << 32 | u64::from(low)
    }

    pub fn file_index(path: &Path) -> (u32, u32) {
        let file = File::open(path).unwrap();
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: the handle is open, `info` is valid for writes.
        assert_ne!(unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) }, 0);
        (info.nFileIndexHigh, info.nFileIndexLow)
    }

    fn control(file: &File, code: u32, input: &[u8]) -> bool {
        let mut len = 0;
        // SAFETY: the handle is open, `input` is valid for its length.
        let ok = unsafe {
            DeviceIoControl(
                file.as_raw_handle(),
                code,
                input.as_ptr().cast(),
                input.len() as u32,
                null_mut(),
                0,
                &mut len,
                null_mut(),
            )
        };
        ok != 0
    }

    pub fn set_sparse(file: &File) -> bool {
        control(file, FSCTL_SET_SPARSE, &[])
    }

    #[test]
    fn compressed_files_count_what_they_occupy() {
        let s = Sandbox::new();
        let path = s.path("ntfs");
        let mut file = File::options().read(true).write(true).create_new(true).open(&path).unwrap();
        if !control(&file, FSCTL_SET_COMPRESSION, &1u16.to_le_bytes()) {
            return eprintln!("skipped: no compression on this file system");
        }
        file.write_all(&noise(2 * MIB)).unwrap();
        file.write_all(&vec![7; 8 * MIB]).unwrap();
        file.sync_all().unwrap();
        drop(file);
        let (_, usage, _) = at(&s.scan(), "ntfs").unwrap();
        assert_eq!(usage.logical, 10 * MIB as u64);
        assert_eq!(usage.alloc, compressed_size(&path));
        assert!(usage.alloc < 5 * MIB as u64);

        let packed = s.path("packed");
        fs::write(&packed, [noise(2 * MIB), vec![7; 8 * MIB]].concat()).unwrap();
        let plain = packed.to_str().unwrap().trim_start_matches(r"\\?\");
        if !run("compact", &["/c", "/exe:lzx", plain].map(std::ffi::OsStr::new))
            || compressed_size(&packed) > 5 * MIB as u64
        {
            return eprintln!("skipped: no packed programs on this system");
        }
        let (_, usage, _) = at(&s.scan(), "packed").unwrap();
        assert_eq!(usage.logical, 10 * MIB as u64);
        let cluster = cluster_size(&s.root);
        assert_eq!(
            usage.alloc.next_multiple_of(cluster),
            compressed_size(&packed).next_multiple_of(cluster)
        );
    }

    /// Acts as a cloud provider that counts what it is asked for.
    mod cloud {
        use std::process::Stdio;
        use std::sync::atomic::AtomicU32;
        use std::time::Duration;

        use windows_sys::Win32::Storage::CloudFilters::*;

        use super::*;

        static ASKED: AtomicU32 = AtomicU32::new(0);

        unsafe extern "system" fn asked(
            _: *const CF_CALLBACK_INFO,
            _: *const CF_CALLBACK_PARAMETERS,
        ) {
            ASKED.fetch_add(1, Relaxed);
        }

        struct SyncRoot {
            path: Vec<u16>,
            connection: Option<CF_CONNECTION_KEY>,
        }

        impl SyncRoot {
            fn new(path: &Path) -> Option<Self> {
                let path = wide(path);
                let text = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
                let (name, version) = (text("whatgrew test"), text("1"));
                let registration = CF_SYNC_REGISTRATION {
                    StructSize: size_of::<CF_SYNC_REGISTRATION>() as u32,
                    ProviderName: name.as_ptr(),
                    ProviderVersion: version.as_ptr(),
                    ProviderId: windows_sys::core::GUID::from_u128(
                        0x7d1c2f11_0011_0022_0102_030405060708,
                    ),
                    ..Default::default()
                };
                let policies = CF_SYNC_POLICIES {
                    StructSize: size_of::<CF_SYNC_POLICIES>() as u32,
                    Hydration: CF_HYDRATION_POLICY {
                        Primary: CF_HYDRATION_POLICY_FULL,
                        Modifier: CF_HYDRATION_POLICY_MODIFIER_NONE,
                    },
                    Population: CF_POPULATION_POLICY {
                        Primary: CF_POPULATION_POLICY_FULL,
                        Modifier: CF_POPULATION_POLICY_MODIFIER_NONE,
                    },
                    ..Default::default()
                };
                let flags = CF_REGISTER_FLAG_DISABLE_ON_DEMAND_POPULATION_ON_ROOT;
                // SAFETY: all strings and structs live until the call returns.
                let ok =
                    unsafe { CfRegisterSyncRoot(path.as_ptr(), &registration, &policies, flags) };
                (ok >= 0).then_some(SyncRoot { path, connection: None })
            }

            fn connect(&mut self) {
                let callback =
                    |kind| CF_CALLBACK_REGISTRATION { Type: kind, Callback: Some(asked) };
                let table = [
                    callback(CF_CALLBACK_TYPE_FETCH_DATA),
                    callback(CF_CALLBACK_TYPE_FETCH_PLACEHOLDERS),
                    CF_CALLBACK_REGISTRATION { Type: CF_CALLBACK_TYPE_NONE, Callback: None },
                ];
                let mut key = Default::default();
                // SAFETY: the table ends with the required empty entry.
                let ok = unsafe {
                    CfConnectSyncRoot(self.path.as_ptr(), table.as_ptr(), null(), 0, &mut key)
                };
                assert!(ok >= 0, "{ok:#x}");
                self.connection = Some(key);
            }

            fn add(&self, name: &str, size: Option<i64>) {
                let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
                let mut info = CF_PLACEHOLDER_CREATE_INFO {
                    RelativeFileName: name.as_ptr(),
                    FileIdentity: b"id".as_ptr().cast(),
                    FileIdentityLength: 2,
                    Flags: CF_PLACEHOLDER_CREATE_FLAG_MARK_IN_SYNC,
                    ..Default::default()
                };
                // Normal file or folder.
                info.FsMetadata.BasicInfo.FileAttributes = if size.is_some() { 0x80 } else { 0x10 };
                info.FsMetadata.FileSize = size.unwrap_or(0);
                // SAFETY: `info` and what it points to live until the call returns.
                let ok = unsafe {
                    CfCreatePlaceholders(self.path.as_ptr(), &mut info, 1, 0, null_mut())
                };
                assert!(ok >= 0, "{ok:#x}");
            }
        }

        impl Drop for SyncRoot {
            fn drop(&mut self) {
                // SAFETY: the key is valid, the path ends with a zero.
                unsafe {
                    if let Some(key) = self.connection {
                        CfDisconnectSyncRoot(key);
                    }
                    CfUnregisterSyncRoot(self.path.as_ptr());
                }
            }
        }

        #[test]
        fn cloud_files_are_counted_and_not_downloaded() {
            let s = Sandbox::new();
            let Some(mut cloud) = SyncRoot::new(&s.root) else {
                return eprintln!("skipped: no cloud file support here");
            };
            cloud.add("online", Some(50 * MIB as i64));
            cloud.add("empty online", Some(0));
            cloud.add("folder", None);
            s.write("local", 2 * MIB);
            cloud.connect();

            // A provider is not asked by its own process, so the scan has to
            // run in another one.
            let mut whatgrew = Command::new(env!("CARGO_BIN_EXE_whatgrew"));
            whatgrew.arg("--no-save").current_dir(&s.root).env("WHATGREW_DATA", s._temp.path());
            assert!(whatgrew.output().unwrap().status.success());
            assert_eq!(ASKED.load(Relaxed), 0, "the scan asked for content");

            // An ordinary program does ask, and waits for an answer.
            let mut dir = Command::new("cmd");
            dir.args(["/c", "dir", "folder"]).current_dir(&s.root).stdout(Stdio::null());
            let mut dir = dir.spawn().unwrap();
            for _ in 0..100 {
                if ASKED.load(Relaxed) > 0 {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            dir.kill().unwrap();
            dir.wait().unwrap();
            assert_ne!(ASKED.load(Relaxed), 0, "this test cannot tell");

            let snapshot = s.scan();
            assert_eq!(snapshot.meta.stats.cloud_only, 1);
            assert_eq!(snapshot.meta.stats.dirs, 2);
            assert_eq!(flags(&snapshot), []);
            let total = snapshot.tree.total();
            assert_eq!((total.alloc, total.logical), (2 * MIB as u64, 52 * MIB as u64));
        }
    }
}
