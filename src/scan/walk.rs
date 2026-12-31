//! Visits every folder below the root with several threads.
//!
//! Folders to read wait in one shared stack. A worker takes one, lists it
//! without holding the lock, and then adds what it found to the shared state,
//! so the lock is taken once per folder and not once per file.

use std::cmp::Ordering;
use std::collections::HashSet;
use std::ffi::OsString;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;

use super::hardlinks::{Candidates, FileId, add_file, compare_paths};
use super::{Progress, ScanOptions, sys};
use crate::model::{DiskSpace, Flags, Kind, LARGE_FILE, Name, ScanStats, Tree, TreeBuilder, Usage};

/// How many folders stay open so that their subfolders can be opened relative
/// to them. macOS allows only 256 open files by default. Beyond the limit,
/// folders are opened by path, which works just as well but slower.
const MAX_OPEN: usize = 64;

/// Measured on trees of 100,000 files with 3 to 16 processors. The number does
/// not depend on them: the threads mostly wait for the system or the disk.
/// More bring nothing, and fewer take twice as long if nothing is cached.
const DEFAULT_THREADS: usize = 12;

/// What [`sys::Lister`] found in one folder.
#[derive(Default)]
pub struct Found {
    /// Files too small for a node of their own, summed up.
    pub small: Usage,
    pub large: Vec<(Name, Usage)>,
    pub candidates: Candidates,
    pub folders: Vec<SubFolder>,
    pub flags: Flags,
    pub stats: ScanStats,
    /// Everything seen, for the progress display.
    pub seen: Usage,
}

pub struct SubFolder {
    pub name: OsString,
    pub label: Name,
    /// Not all file systems have ids.
    pub id: Option<FileId>,
    pub enter: Enter,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Enter {
    Yes,
    /// Something is mounted here. It may show folders that also appear at
    /// another path, so it has to wait until those have been read.
    Mount,
    /// Leave it empty in the tree.
    No(Flags),
}

impl Found {
    /// Adds a regular file. `id` is given if it may have further names.
    pub fn file(&mut self, name: &[u8], id: Option<FileId>, usage: Usage) {
        self.seen.add(usage);
        if let Some(id) = id {
            self.candidates.push(name, id, usage);
        } else if usage.alloc >= LARGE_FILE {
            self.large.push((Name::from_bytes(name), usage));
        } else {
            self.small.add(usage);
        }
    }
}

/// A folder whose subfolders wait to be read.
pub struct Folder<'a> {
    /// Kept open if not too many others are.
    pub dir: Option<sys::Dir>,
    pub path: OsString,
    open: &'a AtomicUsize,
}

impl<'a> Folder<'a> {
    fn new(dir: sys::Dir, path: OsString, open: &'a AtomicUsize) -> Self {
        let keep = open.fetch_add(1, Relaxed) < MAX_OPEN;
        if !keep {
            open.fetch_sub(1, Relaxed);
        }
        Folder { dir: keep.then_some(dir), path, open }
    }
}

impl Drop for Folder<'_> {
    fn drop(&mut self) {
        if self.dir.is_some() {
            self.open.fetch_sub(1, Relaxed);
        }
    }
}

/// A folder to read. `node` is its own node, or for a mount point the one of
/// the folder around it.
struct Pending<'a> {
    node: u32,
    parent: Arc<Folder<'a>>,
    name: OsString,
    label: Name,
}

impl Pending<'_> {
    fn path(&self) -> OsString {
        sys::join(&self.parent.path, &self.name)
    }
}

struct State<'a> {
    waiting: Vec<Pending<'a>>,
    /// Workers that are reading a folder and may add to `waiting`.
    busy: usize,
    idle: usize,
    mounts: Vec<Pending<'a>>,
    visited: Vec<FileId>,
    tree: TreeBuilder,
    candidates: Candidates,
    stats: ScanStats,
}

struct Walk<'a> {
    state: Mutex<State<'a>>,
    changed: Condvar,
    open: &'a AtomicUsize,
    progress: &'a Progress,
    cross: bool,
    threads: usize,
}

pub struct Outcome {
    pub tree: Tree,
    pub stats: ScanStats,
    pub disk: Option<DiskSpace>,
}

pub fn walk(root: &Path, options: &ScanOptions, progress: &Progress) -> io::Result<Outcome> {
    let (dir, path) = sys::open_root(root)?;
    let disk = sys::disk_space(root, &dir);
    let open = AtomicUsize::new(0);
    let walk = Walk {
        state: Mutex::new(State {
            waiting: Vec::new(),
            busy: 0,
            idle: 0,
            mounts: Vec::new(),
            visited: Vec::new(),
            tree: TreeBuilder::new(),
            candidates: Candidates::default(),
            stats: ScanStats::default(),
        }),
        changed: Condvar::new(),
        open: &open,
        progress,
        cross: options.cross_file_systems,
        threads: options.threads.unwrap_or(DEFAULT_THREADS).max(1),
    };

    let mut volumes = vec![sys::Volume::of(&dir)];
    walk.lock().visited.extend(volumes[0].top);
    walk.volume(&volumes[0], &HashSet::new(), dir, path, TreeBuilder::ROOT);

    // Mounted file systems follow one at a time in the order of their paths.
    // Whichever folder can be reached twice is then always read at the same
    // of its paths, and one that contains itself is read once.
    let mut visited = HashSet::new();
    loop {
        let next = walk.lock().next_mount();
        let Some(mount) = next else { break };
        visited.extend(walk.lock().visited.drain(..));
        let opened = sys::open(&mount.parent, &mount.name, true);
        let volume = opened.as_ref().ok().map(sys::Volume::of);
        if volume.as_ref().and_then(|v| v.top).is_some_and(|id| visited.contains(&id)) {
            walk.lock().stats.links += 1;
            continue;
        }
        let path = mount.path();
        let node = walk.lock().tree.add(mount.node, mount.label, Kind::Dir, Usage::default());
        match (opened, volume) {
            (Ok(dir), Some(volume)) => {
                walk.lock().visited.extend(volume.top);
                walk.volume(&volume, &visited, dir, path, node);
                volumes.push(volume);
            }
            (Err(e), _) => walk.lock().tree.node_mut(node).flags.insert(flags_for(&e)),
            (Ok(_), None) => {}
        }
    }

    let mut state = walk.state.into_inner().unwrap_or_else(PoisonError::into_inner);
    let exact = |id| volumes.iter().find_map(|v| v.exact(id));
    state.stats.hardlinks = state.candidates.count(&mut state.tree, exact);
    Ok(Outcome { tree: state.tree.finish(), stats: state.stats, disk })
}

/// An entry that vanished between listing and opening is nothing special.
pub fn flags_for(error: &io::Error) -> Flags {
    match error.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => Flags::NONE,
        io::ErrorKind::PermissionDenied => Flags::DENIED,
        _ => Flags::INCOMPLETE,
    }
}

impl<'a> Walk<'a> {
    fn lock(&self) -> MutexGuard<'_, State<'a>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Reads everything below `dir` that is on the same volume.
    fn volume(
        &self,
        volume: &sys::Volume,
        visited: &HashSet<FileId>,
        dir: sys::Dir,
        path: OsString,
        node: u32,
    ) {
        // Many scans are of small folders, which are done before a thread
        // would have started.
        let mut worker = Worker {
            walk: self,
            volume,
            visited,
            lister: sys::Lister::new(),
            found: Found::default(),
        };
        let folder = worker.read(dir, path);
        self.lock().add(node, folder, &mut worker.found);
        let folders = self.lock().waiting.len();
        if folders == 0 {
            return;
        }
        thread::scope(|scope| {
            for _ in 1..self.threads {
                scope.spawn(|| {
                    Worker {
                        walk: self,
                        volume,
                        visited,
                        lister: sys::Lister::new(),
                        found: Found::default(),
                    }
                    .run()
                });
            }
            worker.run();
        });
    }
}

struct Worker<'w, 'a> {
    walk: &'w Walk<'a>,
    volume: &'w sys::Volume,
    visited: &'w HashSet<FileId>,
    lister: sys::Lister,
    found: Found,
}

impl<'a> Worker<'_, 'a> {
    fn run(&mut self) {
        let mut state = self.walk.lock();
        loop {
            let Some(next) = state.waiting.pop() else {
                if state.busy == 0 {
                    self.walk.changed.notify_all();
                    return;
                }
                state.idle += 1;
                state = self.walk.changed.wait(state).unwrap_or_else(PoisonError::into_inner);
                state.idle -= 1;
                continue;
            };
            state.busy += 1;
            drop(state);

            let folder = match sys::open(&next.parent, &next.name, false) {
                Ok(dir) => self.read(dir, next.path()),
                Err(e) => {
                    self.found.flags.insert(flags_for(&e));
                    None
                }
            };
            // Closes the parent if this was its last subfolder.
            drop(next.parent);

            state = self.walk.lock();
            state.busy -= 1;
            state.add(next.node, folder, &mut self.found);
            for _ in 0..state.idle.min(state.waiting.len()) {
                self.walk.changed.notify_one();
            }
        }
    }

    /// Lists one folder into `found`.
    fn read(&mut self, mut dir: sys::Dir, path: OsString) -> Option<Arc<Folder<'a>>> {
        let found = &mut self.found;
        if let Err(e) = self.lister.list(&mut dir, self.volume, self.walk.cross, found) {
            found.flags.insert(flags_for(&e));
        }
        found.stats.dirs += 1;
        if !self.visited.is_empty() {
            let before = found.folders.len();
            found.folders.retain(|f| !f.id.is_some_and(|id| self.visited.contains(&id)));
            found.stats.links += (before - found.folders.len()) as u64;
        }
        let progress = self.walk.progress;
        progress.dirs.fetch_add(1, Relaxed);
        progress.files.fetch_add(found.seen.files, Relaxed);
        progress.bytes.fetch_add(found.seen.alloc, Relaxed);
        found.seen = Usage::default();
        (!found.folders.is_empty()).then(|| Arc::new(Folder::new(dir, path, self.walk.open)))
    }
}

impl<'a> State<'a> {
    /// Adds the content of one folder and leaves `found` empty.
    fn add(&mut self, node: u32, folder: Option<Arc<Folder<'a>>>, found: &mut Found) {
        let own = self.tree.node_mut(node);
        own.own.add(std::mem::take(&mut found.small));
        own.flags.insert(std::mem::take(&mut found.flags));
        for (name, usage) in found.large.drain(..) {
            add_file(&mut self.tree, node, name.as_bytes(), usage);
        }
        self.candidates.append(node, &mut found.candidates);
        let stats = std::mem::take(&mut found.stats);
        self.stats.dirs += stats.dirs;
        self.stats.links += stats.links;
        self.stats.cloud_only += stats.cloud_only;

        let Some(folder) = folder else { return };
        for sub in found.folders.drain(..) {
            let SubFolder { name, label, id, enter } = sub;
            let parent = folder.clone();
            match enter {
                Enter::Yes => {
                    self.visited.extend(id);
                    let node = self.tree.add(node, label, Kind::Dir, Usage::default());
                    self.waiting.push(Pending { node, parent, name, label: Name::default() });
                }
                Enter::Mount => self.mounts.push(Pending { node, parent, name, label }),
                Enter::No(flags) => {
                    let node = self.tree.add(node, label, Kind::Dir, Usage::default());
                    self.tree.node_mut(node).flags = flags;
                }
            }
        }
    }

    /// Takes out the mount point whose path sorts first.
    fn next_mount(&mut self) -> Option<Pending<'a>> {
        let mut first = 0;
        for i in 1..self.mounts.len() {
            let [a, b] = [i, first].map(|i| (self.mounts[i].node, self.mounts[i].label.as_bytes()));
            if compare_paths(&mut self.tree, a, b) == Ordering::Less {
                first = i;
            }
        }
        (!self.mounts.is_empty()).then(|| self.mounts.swap_remove(first))
    }
}
