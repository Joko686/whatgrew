//! The working state of the attribution.

use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Range;

use super::{ChangeKind, DeltaNode, DeltaTree, Side};
use crate::model::Usage;

/// Assigns every changed byte to one node.
///
/// The steps of the attribution only ever move amounts from one node to
/// another, or from `open` to `uncertain`. So whatever they conclude, the sum of
/// both stays the difference between the two trees.
pub struct Ledger<'a> {
    pub nodes: &'a [DeltaNode],
    /// For each node, the index after the last node below it.
    end: Vec<u32>,
    /// Bytes that belong to each node itself.
    pub open: Vec<i64>,
    /// Bytes that may be missing from only one of the scans.
    pub uncertain: Vec<i64>,
    /// Nodes that no later step may interpret.
    settled: Vec<bool>,
    /// What a row about a node says if its two sides alone would mislead.
    pub told: HashMap<usize, Told>,
    /// Pairs of old and new place.
    pub moves: Vec<(usize, usize)>,
}

#[derive(Clone, Copy, Debug)]
pub struct Told {
    pub kind: ChangeKind,
    pub before: Usage,
    pub after: Usage,
}

impl<'a> Ledger<'a> {
    pub fn new(tree: &'a DeltaTree) -> Self {
        let nodes = &tree.nodes[..];
        let mut end: Vec<u32> = (1..=nodes.len() as u32).collect();
        for i in (1..nodes.len()).rev() {
            let parent = nodes[i].parent as usize;
            end[parent] = end[parent].max(end[i]);
        }
        Ledger {
            nodes,
            end,
            open: nodes.iter().map(DeltaNode::own_delta).collect(),
            uncertain: vec![0; nodes.len()],
            settled: vec![false; nodes.len()],
            told: HashMap::new(),
            moves: Vec::new(),
        }
    }

    /// The node and everything below it.
    pub fn subtree(&self, i: usize) -> Range<usize> {
        i..self.end[i] as usize
    }

    pub fn children(&self, i: usize) -> impl Iterator<Item = usize> + '_ {
        let mut next = i + 1;
        std::iter::from_fn(move || {
            let child = next;
            (child < self.end[i] as usize).then(|| {
                next = self.end[child] as usize;
                child
            })
        })
    }

    /// Whether the entry exists in only one of the trees.
    pub fn one_sided(&self, i: usize) -> bool {
        self.both(i).is_none()
    }

    pub fn both(&self, i: usize) -> Option<(Side, Side)> {
        self.nodes[i].before.zip(self.nodes[i].after)
    }

    pub fn settled(&self, i: usize) -> bool {
        self.settled[i]
    }

    /// Takes all bytes at and below a node out of `open` and returns their sum.
    pub fn settle(&mut self, i: usize) -> i64 {
        let range = self.subtree(i);
        self.settled[range.clone()].fill(true);
        self.open[range].iter_mut().map(std::mem::take).sum()
    }

    /// A new or removed folder is one event, no matter what is inside.
    pub fn fold_events(&mut self) {
        for i in (1..self.nodes.len()).rev() {
            let parent = self.nodes[i].parent as usize;
            if self.open[i] != 0 && self.one_sided(i) && self.one_sided(parent) {
                self.open[parent] += std::mem::take(&mut self.open[i]);
            }
        }
    }
}

/// The tree with sizes that add up to at most `i64::MAX`, so that no sum of
/// differences can overflow. No disk gets near 8 EiB, but a snapshot file may
/// claim anything. Only what exceeds the limit is cut off.
pub fn within_range(tree: &DeltaTree) -> Cow<'_, DeltaTree> {
    const LIMIT: u64 = i64::MAX as u64;
    let root = &tree.nodes[0];
    if root.before_total().alloc <= LIMIT && root.after_total().alloc <= LIMIT {
        return Cow::Borrowed(tree);
    }
    let mut nodes = tree.nodes.clone();
    let sides: [fn(&mut DeltaNode) -> &mut Option<Side>; 2] = [|n| &mut n.before, |n| &mut n.after];
    for side in sides {
        let mut left = LIMIT;
        for side in nodes.iter_mut().filter_map(|n| side(n).as_mut()) {
            side.own.alloc = side.own.alloc.min(left);
            left -= side.own.alloc;
            side.total.alloc = side.own.alloc;
        }
        for i in (1..nodes.len()).rev() {
            let total = side(&mut nodes[i]).as_ref().map_or(0, |s| s.total.alloc);
            let parent = nodes[i].parent as usize;
            if let Some(s) = side(&mut nodes[parent]) {
                s.total.alloc += total;
            }
        }
    }
    Cow::Owned(DeltaTree { nodes })
}
