//! Made-up snapshots for the tests of the view.

use super::browse::Folders;
use super::loader::{Loaded, Pair, Request};
use super::state::State;
use crate::diff::DiffOptions;
use crate::model::{Kind, LARGE_FILE, Meta, ScanStats, Snapshot, TreeBuilder, Usage};
use crate::report::Line;
use crate::snapshot::{Entry, Header};

pub const DAY: i64 = 86_400_000;

/// Paths like `a/b` are folders that hold `alloc` bytes of small files.
pub fn snapshot(created_ms: i64, folders: &[(&str, u64)]) -> Snapshot {
    let mut builder = TreeBuilder::new();
    let mut known = std::collections::HashMap::from([(String::new(), TreeBuilder::ROOT)]);
    for &(path, alloc) in folders {
        let mut at = TreeBuilder::ROOT;
        let mut so_far = String::new();
        for name in path.split('/').filter(|n| !n.is_empty()) {
            so_far = format!("{so_far}/{name}");
            let add = || builder.add(at, name.into(), Kind::Dir, Usage::default());
            at = *known.entry(so_far.clone()).or_insert_with(add);
        }
        let files = alloc.div_ceil(LARGE_FILE);
        builder.node_mut(at).own.add(Usage { alloc, logical: alloc, files });
    }
    let stats = ScanStats::default();
    let meta = Meta { root: "/home/demo".into(), created_ms, duration_ms: 1, disk: None, stats };
    Snapshot { meta, tree: builder.finish() }
}

pub fn pair(before: &[(&str, u64)], after: &[(&str, u64)]) -> Pair {
    let (from, to) = (snapshot(0, before), snapshot(DAY, after));
    Pair::new(Some(&from), &to, &DiffOptions::default())
}

pub fn entry(number: usize, snapshot: &Snapshot) -> Entry {
    let id = format!("00000000{number}");
    let header = Header { meta: snapshot.meta.clone(), total: snapshot.tree.total(), skipped: 0 };
    Entry { path: format!("{id}.wgs").into(), id, file_size: 100, header }
}

/// A state without a store behind it.
pub struct Bench {
    pub state: State,
    pub snapshots: Vec<Snapshot>,
}

impl Bench {
    pub fn new(root: &str, snapshots: Vec<Snapshot>) -> Bench {
        let entries = snapshots.iter().enumerate().map(|(i, s)| entry(i, s)).collect();
        let mut state = State::new(root, entries, &[]);
        state.resize(100, 30);
        Bench { state, snapshots }
    }

    pub fn answer(&self, request: Request) -> Loaded {
        let find = |entry: &Entry| &self.snapshots[entry.id.parse::<usize>().unwrap()];
        let from = request.from.as_ref().map(find);
        let pair = Pair::new(from, find(&request.to), &DiffOptions::default());
        Loaded { request, result: Ok(pair) }
    }

    /// Answers the current request.
    pub fn load(&mut self) {
        let loaded = self.answer(self.state.request());
        let _ = self.state.loaded(loaded).unwrap();
    }
}

pub fn plain(lines: &[Line]) -> Vec<String> {
    let text = |line: &Line| line.0.iter().map(|s| s.text.as_str()).collect::<String>();
    lines.iter().map(|line| text(line).trim_end().to_owned()).collect()
}

pub fn names(folders: &Folders, folder: u32) -> Vec<String> {
    let name = |row| folders.facts(folder, row).name.replace('\\', "/");
    folders.rows(folder).into_iter().map(name).collect()
}
