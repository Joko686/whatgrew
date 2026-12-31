//! Counts files with several names once, at the path that sorts first.

use std::cmp::Ordering;

use crate::model::{Kind, LARGE_FILE, Name, TreeBuilder, Usage};

/// Two names with the same id belong to the same file or folder.
pub type FileId = (u64, u64);

/// Files that may have further names below the root.
///
/// On Windows that is every file, because a directory listing does not tell
/// the number of links. So this is kept small: 48 bytes and the name.
#[derive(Default)]
pub struct Candidates {
    files: Vec<Candidate>,
    names: Vec<u8>,
}

struct Candidate {
    id: FileId,
    alloc: u64,
    logical: u64,
    name_start: usize,
    name_len: u32,
    folder: u32,
}

impl Candidates {
    /// Adds a file. Its folder is set by [`Candidates::append`].
    pub fn push(&mut self, name: &[u8], id: FileId, usage: Usage) {
        self.files.push(Candidate {
            id,
            alloc: usage.alloc,
            logical: usage.logical,
            name_start: self.names.len(),
            name_len: name.len() as u32,
            folder: TreeBuilder::ROOT,
        });
        self.names.extend_from_slice(name);
    }

    /// Moves the files of one folder over.
    pub fn append(&mut self, folder: u32, other: &mut Candidates) {
        let shift = self.names.len();
        self.names.append(&mut other.names);
        let moved = other.files.drain(..);
        self.files.extend(moved.map(|f| Candidate {
            name_start: f.name_start + shift,
            folder,
            ..f
        }));
    }

    /// Adds every file to the tree once and returns how many names were left
    /// over. `exact` is asked for the size of a file whose names disagree.
    pub fn count(mut self, tree: &mut TreeBuilder, exact: impl Fn(FileId) -> Option<Usage>) -> u64 {
        self.files.sort_unstable_by_key(|f| f.id);
        let mut further_names = 0;
        for group in self.files.chunk_by(|a, b| a.id == b.id) {
            let mut first = &group[0];
            for other in &group[1..] {
                let a = (first.folder, self.name(first));
                if compare_paths(tree, a, (other.folder, self.name(other))) == Ordering::Greater {
                    first = other;
                }
            }
            further_names += group.len() as u64 - 1;

            let mut usage = Usage { alloc: first.alloc, logical: first.logical, files: 1 };
            if group.iter().any(|f| (f.alloc, f.logical) != (first.alloc, first.logical)) {
                usage = exact(first.id).unwrap_or(usage);
            }
            add_file(tree, first.folder, self.name(first), usage);
        }
        further_names
    }

    fn name(&self, file: &Candidate) -> &[u8] {
        &self.names[file.name_start..][..file.name_len as usize]
    }
}

pub fn add_file(tree: &mut TreeBuilder, folder: u32, name: &[u8], usage: Usage) {
    if usage.alloc >= LARGE_FILE {
        tree.add(folder, Name::from_bytes(name), Kind::File, usage);
    } else {
        tree.node_mut(folder).own.add(usage);
    }
}

/// Compares two paths, each given as folder and name, name by name.
pub fn compare_paths(tree: &mut TreeBuilder, a: (u32, &[u8]), b: (u32, &[u8])) -> Ordering {
    if a.0 == b.0 {
        return a.1.cmp(b.1);
    }
    let (above_a, above_b) = (ancestors(tree, a.0), ancestors(tree, b.0));
    let shared = above_a.iter().zip(&above_b).take_while(|(x, y)| x == y).count();
    let mut next = |above: &[u32], name: &[u8]| match above.get(shared) {
        Some(&folder) => tree.node_mut(folder).name.clone(),
        None => Name::from_bytes(name),
    };
    next(&above_a, a.1).cmp(&next(&above_b, b.1))
}

/// The folders from the root down to `folder`, both included.
fn ancestors(tree: &mut TreeBuilder, mut folder: u32) -> Vec<u32> {
    let mut path = vec![folder];
    while folder != TreeBuilder::ROOT {
        folder = tree.node_mut(folder).parent;
        path.push(folder);
    }
    path.reverse();
    path
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usage(alloc: u64) -> Usage {
        Usage { alloc, logical: alloc, files: 1 }
    }

    #[test]
    fn first_path_by_name_wins() {
        // Neither the order of discovery nor the depth decides, only names.
        let mut tree = TreeBuilder::new();
        let b = tree.add(0, "b".into(), Kind::Dir, Usage::default());
        let deep = tree.add(b, "x".into(), Kind::Dir, Usage::default());
        let b_dash = tree.add(0, "b-".into(), Kind::Dir, Usage::default());
        let mut all = Candidates::default();
        for (folder, name) in [(0, "c"), (b_dash, "a"), (b, "y"), (deep, "z")] {
            let mut found = Candidates::default();
            found.push(name.as_bytes(), (1, 1), usage(LARGE_FILE));
            all.append(folder, &mut found);
        }
        assert_eq!(all.count(&mut tree, |_| None), 3);
        let tree = tree.finish();
        assert_eq!(tree.total(), usage(LARGE_FILE));
        let file = tree.nodes().iter().position(|n| n.kind == Kind::File).unwrap();
        assert_eq!(tree.path(file).0, ["b".into(), "x".into(), "z".into()]);
    }

    #[test]
    fn disagreeing_sizes_are_looked_up() {
        let mut tree = TreeBuilder::new();
        let mut all = Candidates::default();
        all.push(b"a", (1, 1), usage(1));
        all.push(b"b", (1, 1), usage(2));
        all.push(b"c", (1, 2), usage(4));
        assert_eq!(all.count(&mut tree, |id| (id == (1, 1)).then(|| usage(LARGE_FILE))), 1);
        let tree = tree.finish();
        assert_eq!(tree.nodes()[1].name, "a".into());
        assert_eq!(tree.total(), Usage { files: 2, ..usage(LARGE_FILE + 4) });
    }
}
