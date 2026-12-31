use std::cmp::Ordering;

use super::signed_diff;
use crate::model::{Flags, Kind, Name, RelPath, Tree, Usage, sibling_order};

/// An entry as one of the two scans saw it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Side {
    /// See [`crate::model::Node::own`].
    pub own: Usage,
    /// The entry with everything below it.
    pub total: Usage,
    pub flags: Flags,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeltaNode {
    pub name: Name,
    /// Always lower than the node's own index. The root is its own parent.
    pub parent: u32,
    pub kind: Kind,
    /// `None` if the entry did not exist in that scan. At least one side is set.
    pub before: Option<Side>,
    pub after: Option<Side>,
}

impl DeltaNode {
    pub fn before_total(&self) -> Usage {
        self.before.map(|s| s.total).unwrap_or_default()
    }

    pub fn after_total(&self) -> Usage {
        self.after.map(|s| s.total).unwrap_or_default()
    }

    /// Change in allocated bytes, everything below included.
    pub fn delta(&self) -> i64 {
        signed_diff(self.before_total().alloc, self.after_total().alloc)
    }

    /// Change of the files that have no node of their own.
    pub fn own_delta(&self) -> i64 {
        let own = |s: Option<Side>| s.map_or(0, |s| s.own.alloc);
        signed_diff(own(self.before), own(self.after))
    }
}

/// Two trees laid over each other, in the same order as [`Tree`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeltaTree {
    pub nodes: Vec<DeltaNode>,
}

impl DeltaTree {
    pub fn merge(before: &Tree, after: &Tree) -> DeltaTree {
        let sides = [View::new(before), View::new(after)];
        let [old, new] = &sides;
        let mut old_at = vec![0u32; old.tree.nodes().len()];
        let mut new_at = vec![0u32; new.tree.nodes().len()];
        let mut nodes = Vec::with_capacity(old_at.len().max(new_at.len()));

        let (mut i, mut j) = (0, 0);
        loop {
            let (a, b) = (old.tree.nodes().get(i), new.tree.nodes().get(j));
            // Both trees are in depth-first order. The deeper head still
            // belongs to a folder the other side has already left, and heads
            // of equal depth are siblings.
            let order = match (a, b) {
                (None, None) => break,
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (Some(a), Some(b)) => new.depth[j].cmp(&old.depth[i]).then(sibling_order(a, b)),
            };
            let at = nodes.len() as u32;
            let (from, parent) = if order == Ordering::Greater {
                (&new.tree.nodes()[j], new_at[new.tree.nodes()[j].parent as usize])
            } else {
                (&old.tree.nodes()[i], old_at[old.tree.nodes()[i].parent as usize])
            };
            let mut node = DeltaNode {
                name: from.name.clone(),
                parent,
                kind: from.kind,
                before: None,
                after: None,
            };
            if order != Ordering::Greater {
                node.before = Some(old.side(i));
                old_at[i] = at;
                i += 1;
            }
            if order != Ordering::Less {
                node.after = Some(new.side(j));
                new_at[j] = at;
                j += 1;
            }
            nodes.push(node);
        }
        DeltaTree { nodes }
    }

    /// The entries directly inside a folder.
    pub fn children(&self, index: usize) -> impl Iterator<Item = usize> + '_ {
        // Everything below the folder follows it, and nothing else in between.
        let below = self.nodes.iter().enumerate().skip(index + 1);
        below
            .take_while(move |(_, n)| n.parent as usize >= index)
            .filter(move |(_, n)| n.parent as usize == index)
            .map(|(i, _)| i)
    }

    /// The index of an entry. A folder and a file can have the same path if one
    /// replaced the other.
    pub fn find(&self, path: &RelPath, kind: Kind) -> Option<usize> {
        let mut at = 0;
        for (depth, name) in path.0.iter().enumerate() {
            let last = depth + 1 == path.0.len();
            let wanted = if last { kind } else { Kind::Dir };
            at = self
                .children(at)
                .find(|&i| self.nodes[i].name == *name && self.nodes[i].kind == wanted)?;
        }
        Some(at)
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
}

struct View<'a> {
    tree: &'a Tree,
    totals: Vec<Usage>,
    depth: Vec<u32>,
}

impl<'a> View<'a> {
    fn new(tree: &'a Tree) -> Self {
        let mut depth = vec![0u32; tree.nodes().len()];
        for (i, node) in tree.nodes().iter().enumerate().skip(1) {
            depth[i] = depth[node.parent as usize] + 1;
        }
        View { tree, totals: tree.totals(), depth }
    }

    fn side(&self, i: usize) -> Side {
        let node = &self.tree.nodes()[i];
        Side { own: node.own, total: self.totals[i], flags: node.flags }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::TreeBuilder;

    /// Builds a tree from `a/b/c` paths. A trailing `!` makes it a file node.
    fn tree(entries: &[(&str, u64)]) -> Tree {
        let mut b = TreeBuilder::new();
        let mut known = std::collections::HashMap::new();
        for &(path, alloc) in entries {
            let mut parent = 0;
            let mut so_far = String::new();
            let last = path.split('/').count() - 1;
            for (depth, part) in path.split('/').enumerate() {
                so_far = format!("{so_far}/{part}");
                let own =
                    Usage { alloc: if depth == last { alloc } else { 0 }, ..Usage::default() };
                let kind = if part.ends_with('!') { Kind::File } else { Kind::Dir };
                parent = *known
                    .entry(so_far.clone())
                    .or_insert_with(|| b.add(parent, part.trim_end_matches('!').into(), kind, own));
            }
        }
        b.finish()
    }

    fn rows(t: &DeltaTree) -> Vec<(String, Option<u64>, Option<u64>)> {
        let slash = |p: RelPath| p.0.iter().map(|n| n.to_string()).collect::<Vec<_>>().join("/");
        let total = |s: Option<Side>| s.map(|s| s.total.alloc);
        (0..t.nodes.len())
            .map(|i| (slash(t.path(i)), total(t.nodes[i].before), total(t.nodes[i].after)))
            .collect()
    }

    #[test]
    fn lines_up_equal_paths() {
        let old = tree(&[("a/x", 1), ("c", 2), ("d/e/f", 4)]);
        let new = tree(&[("a", 8), ("b/y", 16), ("c/z", 32), ("d/e!", 64)]);
        let expected = [
            ("", Some(7), Some(120)),
            ("a", Some(1), Some(8)),
            ("a/x", Some(1), None),
            ("b", None, Some(16)),
            ("b/y", None, Some(16)),
            ("c", Some(2), Some(32)),
            ("c/z", None, Some(32)),
            ("d", Some(4), Some(64)),
            ("d/e", Some(4), None),
            ("d/e/f", Some(4), None),
            ("d/e", None, Some(64)),
        ];
        let expected: Vec<_> = expected.map(|(p, b, a)| (p.to_owned(), b, a)).into();
        assert_eq!(rows(&DeltaTree::merge(&old, &new)), expected);
    }

    #[test]
    fn finds_every_entry_by_its_path() {
        let old = tree(&[("a/x", 1), ("c", 2), ("d/e/f", 4)]);
        let new = tree(&[("a", 8), ("b/y", 16), ("c/z", 32), ("d/e!", 64)]);
        let merged = DeltaTree::merge(&old, &new);
        for i in 0..merged.nodes.len() {
            assert_eq!(merged.find(&merged.path(i), merged.nodes[i].kind), Some(i));
        }
        assert_eq!(merged.children(0).count(), 4);
        assert_eq!(merged.find(&RelPath(vec!["q".into()]), Kind::Dir), None);
    }

    #[test]
    fn parents_come_first() {
        let old = tree(&[("a/b/c", 1), ("b", 1)]);
        let new = tree(&[("a/a/c", 1), ("a/c", 1)]);
        let merged = DeltaTree::merge(&old, &new);
        for (i, node) in merged.nodes.iter().enumerate().skip(1) {
            assert!((node.parent as usize) < i);
            assert!(node.before.is_some() || node.after.is_some());
        }
    }
}
