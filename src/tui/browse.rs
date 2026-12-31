//! The merged tree, prepared for walking through it folder by folder.

use std::cmp::Reverse;
use std::collections::HashMap;

use crate::diff::{Change, DeltaTree};
use crate::model::{Flags, Kind, RelPath, Usage};

const ROOT: u32 = 0;

/// Finds the content of any folder without searching the tree.
pub struct Folders {
    delta: DeltaTree,
    /// `first[f]..first[f + 1]` are the children of `f` within `order`.
    first: Vec<u32>,
    /// All nodes but the root by parent, the largest change first.
    order: Vec<u32>,
    /// What the report found out about single entries.
    notes: HashMap<u32, Note>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub text: String,
    /// The entry only changed its place.
    pub moved: bool,
}

/// One row of an open folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    Entry(u32),
    /// The files directly in the folder that have no node of their own.
    SmallFiles,
}

/// What a row says, whichever kind it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Facts {
    pub name: String,
    pub delta: i64,
    /// `None` if there was nothing, or is nothing any more.
    pub before: Option<Usage>,
    pub after: Option<Usage>,
    pub note: Option<String>,
    /// False if the entry only moved, or if one scan could not read it.
    pub real: bool,
}

impl Folders {
    pub fn new(delta: DeltaTree, changes: &[Change]) -> Folders {
        let nodes = &delta.nodes;
        let mut first = vec![0u32; nodes.len() + 1];
        for node in nodes.iter().skip(1) {
            first[node.parent as usize + 1] += 1;
        }
        for i in 1..first.len() {
            first[i] += first[i - 1];
        }
        let mut next = first.clone();
        let mut order = vec![0u32; nodes.len().saturating_sub(1)];
        for (i, node) in nodes.iter().enumerate().skip(1) {
            let at = &mut next[node.parent as usize];
            order[*at as usize] = i as u32;
            *at += 1;
        }
        for range in first.windows(2) {
            order[range[0] as usize..range[1] as usize]
                .sort_by_key(|&i| Reverse(nodes[i as usize].delta().unsigned_abs()));
        }

        let mut folders = Folders { delta, first, order, notes: HashMap::new() };
        for change in changes {
            folders.note(change);
        }
        folders
    }

    fn note(&mut self, change: &Change) {
        let mut texts = Vec::new();
        if let Some(from) = &change.moved_from {
            texts.push(format!("likely moved from {from}"));
            if let Some(old) = self.find(from, change.node) {
                let text = format!("likely moved to {}", change.path);
                self.notes.insert(old, Note { text, moved: true });
            }
        }
        if let Some(cause) = change.cause {
            texts.push(format!("likely {}", cause.label));
        }
        if let Some(entry) = self.find(&change.path, change.node).filter(|_| !texts.is_empty()) {
            let note = Note { text: texts.join(", "), moved: change.moved_from.is_some() };
            self.notes.insert(entry, note);
        }
    }

    fn find(&self, path: &RelPath, kind: Kind) -> Option<u32> {
        let (last, parents) = path.0.split_last()?;
        let mut at = ROOT;
        for (name, kind) in
            parents.iter().map(|name| (name, Kind::Dir)).chain(std::iter::once((last, kind)))
        {
            at = *self.children(at).iter().find(|&&i| {
                let node = &self.delta.nodes[i as usize];
                node.kind == kind && node.name == *name
            })?;
        }
        Some(at)
    }

    fn children(&self, folder: u32) -> &[u32] {
        let at = folder as usize;
        &self.order[self.first[at] as usize..self.first[at + 1] as usize]
    }

    /// The largest change first. The rows add up to the change of the folder.
    pub fn rows(&self, folder: u32) -> Vec<Row> {
        let mut rows: Vec<Row> = self.children(folder).iter().map(|&i| Row::Entry(i)).collect();
        let node = &self.delta.nodes[folder as usize];
        if [node.before, node.after].iter().flatten().any(|s| s.own != Usage::default()) {
            let own = node.own_delta().unsigned_abs();
            let larger = |row: &Row| self.delta_of(folder, *row).unsigned_abs() >= own;
            rows.insert(rows.partition_point(larger), Row::SmallFiles);
        }
        rows
    }

    pub fn delta_of(&self, folder: u32, row: Row) -> i64 {
        match row {
            Row::Entry(i) => self.delta.nodes[i as usize].delta(),
            Row::SmallFiles => self.delta.nodes[folder as usize].own_delta(),
        }
    }

    pub fn facts(&self, folder: u32, row: Row) -> Facts {
        let index = match row {
            Row::SmallFiles => {
                let node = &self.delta.nodes[folder as usize];
                return Facts {
                    name: "(smaller files)".into(),
                    delta: node.own_delta(),
                    before: node.before.map(|s| s.own),
                    after: node.after.map(|s| s.own),
                    note: None,
                    real: true,
                };
            }
            Row::Entry(index) => index,
        };
        let node = &self.delta.nodes[index as usize];
        let slash = if node.kind == Kind::Dir { std::path::MAIN_SEPARATOR_STR } else { "" };
        let flags = |side: Option<crate::diff::Side>| side.map_or(Flags::NONE, |s| s.flags);
        let (before, after) = (flags(node.before), flags(node.after));
        let note = self.notes.get(&index);
        let missing = match (before.is_empty(), after.is_empty()) {
            (_, false) => Some(after.reason().to_owned()),
            (false, true) => Some(format!("{} before", before.reason())),
            (true, true) => None,
        };
        // An entry that exists only once has no second side to disagree with.
        let both = node.before.is_some() && node.after.is_some();
        Facts {
            name: format!("{}{slash}", node.name),
            delta: node.delta(),
            before: node.before.map(|s| s.total),
            after: node.after.map(|s| s.total),
            note: missing.or_else(|| note.map(|n| n.text.clone())),
            real: !note.is_some_and(|n| n.moved) && (!both || before == after),
        }
    }

    pub fn path(&self, folder: u32) -> RelPath {
        self.delta.path(folder as usize)
    }

    pub fn delta(&self, folder: u32) -> i64 {
        self.delta.nodes[folder as usize].delta()
    }

    pub fn is_folder(&self, index: u32) -> bool {
        self.delta.nodes[index as usize].kind == Kind::Dir
    }
}

/// The open folder and the marked row.
#[derive(Debug, Default)]
pub struct Browse {
    pub folder: u32,
    pub rows: Vec<Row>,
    pub cursor: usize,
    pub scroll: usize,
}

impl Browse {
    pub fn open(folders: &Folders, folder: u32) -> Browse {
        Browse { folder, rows: folders.rows(folder), cursor: 0, scroll: 0 }
    }

    /// Opens `path`, or the closest folder above it that exists.
    pub fn open_path(folders: &Folders, path: &RelPath) -> Browse {
        let mut names = path.0.clone();
        while !names.is_empty() {
            let path = RelPath(names);
            if let Some(folder) = folders.find(&path, Kind::Dir) {
                return Browse::open(folders, folder);
            }
            names = path.0;
            names.pop();
        }
        Browse::open(folders, ROOT)
    }

    pub fn enter(&mut self, folders: &Folders) {
        if let Some(&Row::Entry(index)) = self.rows.get(self.cursor)
            && folders.is_folder(index)
        {
            *self = Browse::open(folders, index);
        }
    }

    /// Goes up and marks the folder it came from.
    pub fn leave(&mut self, folders: &Folders) {
        if self.folder == ROOT {
            return;
        }
        let from = Row::Entry(self.folder);
        *self = Browse::open(folders, folders.delta.nodes[self.folder as usize].parent);
        self.cursor = self.rows.iter().position(|&row| row == from).unwrap_or(0);
    }

    /// Keeps the cursor on a row and the row on the screen.
    pub fn show(&mut self, height: usize) {
        self.cursor = self.cursor.min(self.rows.len().saturating_sub(1));
        let last = self.rows.len().saturating_sub(height);
        let lowest = (self.cursor + 1).saturating_sub(height);
        self.scroll = self.scroll.min(last).clamp(lowest, self.cursor.max(lowest));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::testing::{names, pair};

    const MIB: u64 = 1 << 20;

    #[test]
    fn rows_are_sorted_and_add_up() {
        let pair = pair(
            &[("a/x", MIB), ("b", 9 * MIB), ("c", 5), ("", 100), ("gone/deep", 7 * MIB)],
            &[("a/x", 4 * MIB), ("b", 9 * MIB), ("c", 5), ("", 2 * MIB), ("new", 5 * MIB)],
        );
        let folders = &pair.folders;
        let rows = folders.rows(ROOT);
        assert_eq!(
            names(folders, ROOT),
            ["gone/", "new/", "a/", "(smaller files)", "b/", "c/"].map(String::from)
        );
        let sum: i64 = rows.iter().map(|&row| folders.delta_of(ROOT, row)).sum();
        assert_eq!(sum, folders.delta(ROOT));

        let gone = folders.facts(ROOT, rows[0]);
        assert!(gone.after.is_none() && gone.before.is_some());
    }

    #[test]
    fn walks_down_and_back() {
        let pair = pair(&[("a", MIB)], &[("a", 9 * MIB), ("b/c/d", 2 * MIB), ("b/e", 1)]);
        let mut at = Browse::open(&pair.folders, ROOT);
        at.cursor = 1;
        at.enter(&pair.folders);
        assert_eq!(pair.folders.path(at.folder).to_string(), "b");
        at.enter(&pair.folders);
        at.enter(&pair.folders);
        assert!(at.rows.contains(&Row::SmallFiles));
        at.enter(&pair.folders);
        assert_eq!(pair.folders.path(at.folder).0.len(), 3, "small files cannot be opened");
        for _ in 0..5 {
            at.leave(&pair.folders);
        }
        assert_eq!((at.folder, at.cursor), (ROOT, 1));
    }

    #[test]
    fn a_missing_path_opens_the_closest_folder() {
        let pair = pair(&[("a/b", MIB)], &[("a/b", MIB)]);
        let path = RelPath(["a", "b", "c", "d"].map(Into::into).into());
        let at = Browse::open_path(&pair.folders, &path);
        assert_eq!(pair.folders.path(at.folder).0.len(), 2);
        let path = RelPath(vec!["z".into()]);
        assert_eq!(Browse::open_path(&pair.folders, &path).folder, ROOT);
    }

    #[test]
    fn a_move_is_not_growth() {
        let pair = pair(&[("old/x", 5 * MIB), ("n", 1)], &[("new/x", 5 * MIB), ("n", 1)]);
        let rows = pair.folders.rows(ROOT);
        for &row in &rows[..2] {
            let facts = pair.folders.facts(ROOT, row);
            let place = if facts.after.is_some() { "from" } else { "to" };
            assert!(!facts.real, "{facts:?}");
            assert!(facts.note.unwrap().starts_with(&format!("likely moved {place}")));
        }
    }

    #[test]
    fn scrolls_only_as_far_as_needed() {
        let rows = (0..100).map(Row::Entry).collect();
        let mut at = Browse { rows, ..Browse::default() };
        at.cursor = 10;
        at.show(5);
        assert_eq!(at.scroll, 6);
        at.cursor = 8;
        at.show(5);
        assert_eq!(at.scroll, 6);
        at.cursor = 500;
        at.show(5);
        assert_eq!((at.cursor, at.scroll), (99, 95));
        at.show(200);
        assert_eq!(at.scroll, 0);
        at.show(0);
        Browse::default().show(5);
    }
}
