//! The data every other module works on: a tree of folders with their sizes.
//!
//! These types are the contract between scanner, snapshot format and diff.

use std::cmp::Ordering;
use std::ffi::OsStr;
use std::fmt;
use std::path::MAIN_SEPARATOR;

/// Files at least this large (allocated bytes) get their own node.
/// Smaller files are summed up in their folder.
pub const LARGE_FILE: u64 = 1024 * 1024;

/// A file or folder name as raw bytes.
///
/// Unix names are stored unchanged. Windows names are stored as UTF-8, with
/// unpaired surrogates encoded the WTF-8 way, so no name is ever lost or
/// merged with another. Compare names as bytes, print them with `Display`,
/// which never lets control characters reach the terminal.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Name(Box<[u8]>);

impl Name {
    pub fn from_bytes(bytes: impl Into<Box<[u8]>>) -> Self {
        Name(bytes.into())
    }

    #[cfg(unix)]
    pub fn from_os(name: &OsStr) -> Self {
        use std::os::unix::ffi::OsStrExt;
        Name(name.as_bytes().into())
    }

    #[cfg(windows)]
    pub fn from_os(name: &OsStr) -> Self {
        use std::os::windows::ffi::OsStrExt;
        match name.to_str() {
            Some(s) => Name(s.as_bytes().into()),
            None => Self::from_wide(name.encode_wide()),
        }
    }

    /// Converts UTF-16, keeping unpaired surrogates as three-byte sequences.
    pub fn from_wide(units: impl IntoIterator<Item = u16>) -> Self {
        let mut out = Vec::new();
        for unit in char::decode_utf16(units) {
            match unit {
                Ok(c) => out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
                Err(e) => {
                    let u = e.unpaired_surrogate();
                    out.extend_from_slice(&[
                        0xE0 | (u >> 12) as u8,
                        0x80 | ((u >> 6) & 0x3F) as u8,
                        0x80 | (u & 0x3F) as u8,
                    ]);
                }
            }
        }
        Name(out.into())
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    /// The name for other programs, control characters included.
    pub fn to_lossy(&self) -> std::borrow::Cow<'_, str> {
        String::from_utf8_lossy(&self.0)
    }
}

impl From<&str> for Name {
    fn from(s: &str) -> Self {
        Name(s.as_bytes().into())
    }
}

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for c in String::from_utf8_lossy(&self.0).chars() {
            // Control characters could move the cursor or recolour the
            // terminal. Bidi overrides could disguise a path.
            let hidden = c.is_control()
                || matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}');
            fmt::Write::write_char(f, if hidden { '\u{FFFD}' } else { c })?;
        }
        Ok(())
    }
}

impl fmt::Debug for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}", self.to_string())
    }
}

/// Names from just below the scan root down to one entry. Empty is the root.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct RelPath(pub Vec<Name>);

impl RelPath {
    pub fn is_root(&self) -> bool {
        self.0.is_empty()
    }

    /// The path below `root` for other programs, not for the terminal.
    pub fn below(&self, root: &str) -> String {
        let mut out = root.to_owned();
        for name in &self.0 {
            if !out.ends_with(['/', MAIN_SEPARATOR]) {
                out.push(MAIN_SEPARATOR);
            }
            out.push_str(&name.to_lossy());
        }
        out
    }
}

impl fmt::Display for RelPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_root() {
            return f.write_str(".");
        }
        for (i, name) in self.0.iter().enumerate() {
            if i > 0 {
                write!(f, "{MAIN_SEPARATOR}")?;
            }
            write!(f, "{name}")?;
        }
        Ok(())
    }
}

/// Space used by some set of regular files.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Usage {
    /// Bytes occupied on disk. This is what every report ranks by.
    pub alloc: u64,
    /// Bytes a reader of the files would see.
    pub logical: u64,
    /// Number of files.
    pub files: u64,
}

impl Usage {
    pub fn add(&mut self, other: Usage) {
        self.alloc = self.alloc.saturating_add(other.alloc);
        self.logical = self.logical.saturating_add(other.logical);
        self.files = self.files.saturating_add(other.files);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Dir,
    /// A single file of at least [`LARGE_FILE`] bytes.
    File,
}

/// Why the content of a folder is not, or not fully, part of the totals.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Flags(pub u8);

impl Flags {
    pub const NONE: Flags = Flags(0);
    /// The folder could not be opened for lack of permission.
    pub const DENIED: Flags = Flags(1);
    /// Listing failed part way, or some entries could not be examined.
    pub const INCOMPLETE: Flags = Flags(1 << 1);
    /// Another file system is mounted here and was not entered.
    pub const OTHER_FS: Flags = Flags(1 << 2);
    /// All bits a valid snapshot may contain.
    pub const ALL: Flags = Flags(0b111);

    pub fn contains(self, other: Flags) -> bool {
        self.0 & other.0 == other.0
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn insert(&mut self, other: Flags) {
        self.0 |= other.0;
    }

    pub fn reason(self) -> &'static str {
        if self.contains(Flags::DENIED) {
            "no access"
        } else if self.contains(Flags::INCOMPLETE) {
            "read only in part"
        } else if self.contains(Flags::OTHER_FS) {
            "other file system"
        } else {
            ""
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    pub name: Name,
    /// Index of the parent, always lower than the node's own index.
    /// The root is its own parent.
    pub parent: u32,
    pub kind: Kind,
    /// Dir: files directly inside that have no node of their own.
    /// File: the file itself.
    pub own: Usage,
    pub flags: Flags,
}

/// A scanned folder tree in one flat array.
///
/// Invariants, upheld by [`TreeBuilder`] and checked by [`Tree::from_nodes`]:
/// * node 0 is the root, a folder with an empty name;
/// * nodes are in depth-first order and siblings ascend strictly by
///   `(name, kind)`, so two trees can be merged in one linear pass;
/// * only folders have children.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tree {
    nodes: Vec<Node>,
}

impl Tree {
    /// Takes nodes from an untrusted source, such as a snapshot file.
    pub fn from_nodes(nodes: Vec<Node>) -> Result<Tree, &'static str> {
        let root = nodes.first().ok_or("no root folder")?;
        if root.parent != 0 || root.kind != Kind::Dir || !root.name.as_bytes().is_empty() {
            return Err("invalid root folder");
        }
        if nodes.len() > u32::MAX as usize {
            return Err("too many nodes");
        }
        // The path from the root to the previous node. Its next sibling, or
        // the next sibling of an ancestor, must follow in ascending order.
        let mut open: Vec<u32> = vec![0];
        for (i, node) in nodes.iter().enumerate().skip(1) {
            if node.name.as_bytes().is_empty() {
                return Err("empty name");
            }
            if node.flags.0 & !Flags::ALL.0 != 0 {
                return Err("unknown flags");
            }
            let mut previous = None;
            while open.last().is_some_and(|&top| top != node.parent) {
                previous = open.pop();
            }
            if open.is_empty() || nodes[node.parent as usize].kind != Kind::Dir {
                return Err("nodes out of order");
            }
            if previous.is_some_and(|p| sibling_order(&nodes[p as usize], node) != Ordering::Less) {
                return Err("siblings out of order");
            }
            open.push(i as u32);
        }
        Ok(Tree { nodes })
    }

    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    /// For each node, the usage of everything at and below it.
    pub fn totals(&self) -> Vec<Usage> {
        let mut totals: Vec<Usage> = self.nodes.iter().map(|n| n.own).collect();
        for i in (1..self.nodes.len()).rev() {
            let sum = totals[i];
            totals[self.nodes[i].parent as usize].add(sum);
        }
        totals
    }

    pub fn total(&self) -> Usage {
        let mut sum = Usage::default();
        self.nodes.iter().for_each(|n| sum.add(n.own));
        sum
    }

    /// The same folders and files, all of size zero. Comparing with it answers
    /// "where is the space now?" instead of "what grew?".
    pub fn emptied(&self) -> Tree {
        let empty = |n: &Node| Node { own: Usage::default(), ..n.clone() };
        Tree { nodes: self.nodes.iter().map(empty).collect() }
    }

    pub fn path(&self, index: usize) -> RelPath {
        let mut names = Vec::new();
        let mut i = index;
        while i != 0 {
            names.push(self.nodes[i].name.clone());
            i = self.nodes[i].parent as usize;
        }
        names.reverse();
        RelPath(names)
    }

    /// Folders whose content is missing from the totals.
    pub fn skipped(&self) -> Vec<Skipped> {
        let flagged = self.nodes.iter().enumerate().filter(|(_, n)| !n.flags.is_empty());
        flagged.map(|(i, n)| Skipped { path: self.path(i), flags: n.flags }).collect()
    }
}

/// The order of siblings in a [`Tree`].
pub fn sibling_order(a: &Node, b: &Node) -> Ordering {
    a.name.cmp(&b.name).then((a.kind as u8).cmp(&(b.kind as u8)))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skipped {
    pub path: RelPath,
    pub flags: Flags,
}

/// Collects nodes in any order, as long as parents come first, and sorts them
/// into a [`Tree`].
#[derive(Debug)]
pub struct TreeBuilder {
    nodes: Vec<Node>,
}

impl Default for TreeBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl TreeBuilder {
    pub const ROOT: u32 = 0;

    pub fn new() -> Self {
        let root = Node {
            name: Name::default(),
            parent: 0,
            kind: Kind::Dir,
            own: Usage::default(),
            flags: Flags::NONE,
        };
        TreeBuilder { nodes: vec![root] }
    }

    /// Adds a node and returns the handle that its children name as `parent`.
    ///
    /// # Panics
    /// If `parent` was not returned by this builder, or 2^32 nodes exist.
    pub fn add(&mut self, parent: u32, name: Name, kind: Kind, own: Usage) -> u32 {
        assert!((parent as usize) < self.nodes.len(), "unknown parent");
        let id = u32::try_from(self.nodes.len()).expect("more than 2^32 folders");
        self.nodes.push(Node { name, parent, kind, own, flags: Flags::NONE });
        id
    }

    pub fn node_mut(&mut self, id: u32) -> &mut Node {
        &mut self.nodes[id as usize]
    }

    /// Sorts the nodes. Two siblings with equal name and kind are the same entry
    /// listed twice, which a folder changing during the scan can cause. The
    /// second one is dropped with everything below it.
    pub fn finish(mut self) -> Tree {
        let count = self.nodes.len();
        let mut order: Vec<u32> = (1..count as u32).collect();
        order.sort_unstable_by(|&a, &b| {
            let (x, y) = (&self.nodes[a as usize], &self.nodes[b as usize]);
            x.parent.cmp(&y.parent).then_with(|| sibling_order(x, y)).then(a.cmp(&b))
        });
        // first[p]..first[p + 1] are the children of p within `order`.
        let mut first = vec![0u32; count + 1];
        for &i in &order {
            first[self.nodes[i as usize].parent as usize + 1] += 1;
        }
        for p in 0..count {
            first[p + 1] += first[p];
        }

        let mut out: Vec<Node> = Vec::with_capacity(count);
        // (node to emit, index of its parent in `out`)
        let mut stack = vec![(0u32, 0u32)];
        while let Some((id, parent)) = stack.pop() {
            let node = std::mem::replace(
                &mut self.nodes[id as usize],
                Node {
                    name: Name::default(),
                    parent: 0,
                    kind: Kind::Dir,
                    own: Usage::default(),
                    flags: Flags::NONE,
                },
            );
            let at = out.len() as u32;
            out.push(Node { parent, ..node });
            let children = first[id as usize] as usize..first[id as usize + 1] as usize;
            let mut kept: Option<u32> = None;
            let from = stack.len();
            for &child in &order[children] {
                if let Some(k) = kept {
                    let same = sibling_order(&self.nodes[k as usize], &self.nodes[child as usize]);
                    if same == Ordering::Equal {
                        self.nodes[k as usize].flags.insert(Flags::INCOMPLETE);
                        continue;
                    }
                }
                kept = Some(child);
                stack.push((child, at));
            }
            stack[from..].reverse();
        }
        Tree { nodes: out }
    }
}

/// Counters that explain a scan but are not part of any total.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct ScanStats {
    /// Folders read, the root included.
    pub dirs: u64,
    /// Symbolic links, junctions and mount points that were not followed.
    pub links: u64,
    /// Further names of files that were already counted under another name.
    pub hardlinks: u64,
    /// Cloud files whose content is not on this disk.
    pub cloud_only: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiskSpace {
    pub total: u64,
    pub free: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Meta {
    /// Absolute path of the scanned folder. Also the key snapshots are
    /// grouped by.
    pub root: String,
    /// Start of the scan, milliseconds since 1970 UTC.
    pub created_ms: i64,
    pub duration_ms: u64,
    /// Space on the volume that holds the root, if the system told us.
    pub disk: Option<DiskSpace>,
    pub stats: ScanStats,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub meta: Meta,
    pub tree: Tree,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(alloc: u64) -> Usage {
        Usage { alloc, logical: alloc, files: 1 }
    }

    #[test]
    fn builder_sorts_depth_first() {
        let mut b = TreeBuilder::new();
        let z = b.add(0, "z".into(), Kind::Dir, bytes(1));
        let a = b.add(0, "a".into(), Kind::Dir, bytes(2));
        b.add(z, "y".into(), Kind::File, bytes(4));
        b.add(a, "c".into(), Kind::Dir, bytes(8));
        b.add(a, "b".into(), Kind::Dir, bytes(16));
        let tree = b.finish();
        let paths: Vec<_> = (0..tree.nodes().len())
            .map(|i| tree.path(i).0.iter().map(Name::to_string).collect::<Vec<_>>().join("/"))
            .collect();
        assert_eq!(paths, ["", "a", "a/b", "a/c", "z", "z/y"]);
        assert_eq!(tree.totals()[1].alloc, 26);
        assert_eq!(tree.total().alloc, 31);
        assert_eq!(Tree::from_nodes(tree.nodes().to_vec()), Ok(tree));
    }

    #[test]
    fn duplicate_siblings_count_once() {
        let mut b = TreeBuilder::new();
        b.add(0, "a".into(), Kind::File, bytes(1));
        b.add(0, "a".into(), Kind::File, bytes(2));
        let tree = b.finish();
        assert_eq!(tree.nodes().len(), 2);
        assert_eq!(tree.total().alloc, 1);
        assert!(tree.nodes()[1].flags.contains(Flags::INCOMPLETE));
    }

    #[test]
    fn from_nodes_rejects_broken_trees() {
        let mut b = TreeBuilder::new();
        let a = b.add(0, "a".into(), Kind::Dir, bytes(1));
        b.add(a, "f".into(), Kind::File, bytes(1));
        b.add(0, "b".into(), Kind::Dir, bytes(1));
        let good = b.finish().nodes().to_vec();
        assert!(Tree::from_nodes(good.clone()).is_ok());
        assert!(Tree::from_nodes(vec![]).is_err());

        let broken = |change: fn(&mut Vec<Node>)| {
            let mut nodes = good.clone();
            change(&mut nodes);
            Tree::from_nodes(nodes)
        };
        assert!(broken(|n| n[1].parent = 1).is_err());
        assert!(broken(|n| n[1].parent = 900).is_err());
        assert!(broken(|n| n[3].parent = 2).is_err());
        assert!(broken(|n| n.swap(1, 3)).is_err());
        assert!(broken(|n| n[3].name = "a".into()).is_err());
        assert!(broken(|n| n[1].name = Name::default()).is_err());
        assert!(broken(|n| n[1].flags = Flags(128)).is_err());
    }

    #[test]
    fn names_never_emit_control_characters() {
        let evil = Name::from("a\u{1b}[31m\nb\u{202e}c");
        assert_eq!(evil.to_string(), "a\u{fffd}[31m\u{fffd}b\u{fffd}c");
        assert_eq!(Name::from_bytes(*b"\xff\xfe").to_string(), "\u{fffd}\u{fffd}");
    }

    #[test]
    fn unpaired_surrogates_stay_distinct() {
        let a = Name::from_wide([0xD800]);
        let b = Name::from_wide([0xD801]);
        assert_ne!(a, b);
        assert_eq!(Name::from_wide("ü🦀".encode_utf16()), Name::from("ü🦀"));
    }
}
