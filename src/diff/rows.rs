//! Chooses which entries get a row.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use super::DeltaNode;

/// An entry with the bytes its row stands for.
pub type Picked = (usize, i64);

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub min: u64,
    pub top: usize,
    /// Whether the root may have a row, too.
    pub root: bool,
}

/// Splits the sum of `open` into at most `top` rows and a remainder.
///
/// `open[i]` are the bytes that belong to node `i` itself. A row takes all
/// bytes at and below its entry that no deeper row took.
pub fn choose(nodes: &[DeltaNode], open: &[i64], limits: Limits) -> (Vec<Picked>, i64) {
    let (at, tree) = Sparse::new(nodes, open);
    let n = tree.open.len() as u128;
    // Ties in size are broken by position, so equal entries are not all kept
    // or all dropped together.
    let lowest = u128::from(limits.min.max(1)) * n;
    let mut rows = tree.rows(lowest, &limits);
    if rows.len() > limits.top {
        // Raise the threshold until the list fits. A search instead of small
        // steps, because both ends are known: too low, and higher than any sum.
        let all: u128 = tree.open.iter().map(|d| u128::from(d.unsigned_abs())).sum();
        let (mut low, mut high) = (lowest, (all + 1) * n);
        rows.clear();
        while high - low > 1 {
            let middle = low + (high - low) / 2;
            let candidate = tree.rows(middle, &limits);
            if candidate.len() > limits.top {
                low = middle;
            } else {
                high = middle;
                rows = candidate;
            }
        }
    }
    let rest = tree.open.iter().sum::<i64>() - rows.iter().map(|r| r.1).sum::<i64>();
    (rows.into_iter().map(|(i, delta)| (at[i] as usize, delta)).collect(), rest)
}

/// Only the entries that changed and the folders above them, so that repeated
/// passes do not depend on the size of the whole tree.
struct Sparse {
    parent: Vec<u32>,
    open: Vec<i64>,
}

impl Sparse {
    /// Also returns the original index of each entry.
    fn new(nodes: &[DeltaNode], open: &[i64]) -> (Vec<u32>, Sparse) {
        let mut needed: Vec<bool> = open.iter().map(|&d| d != 0).collect();
        needed[0] = true;
        for i in (1..nodes.len()).rev() {
            if needed[i] {
                needed[nodes[i].parent as usize] = true;
            }
        }
        let mut at = Vec::new();
        let mut index = vec![0u32; nodes.len()];
        let mut sparse = Sparse { parent: Vec::new(), open: Vec::new() };
        for i in (0..nodes.len()).filter(|&i| needed[i]) {
            index[i] = at.len() as u32;
            at.push(i as u32);
            sparse.parent.push(index[nodes[i].parent as usize]);
            sparse.open.push(open[i]);
        }
        (at, sparse)
    }

    /// The rows for one threshold, seen from the leaves up: what does not reach
    /// it is handed to the parent.
    fn rows(&self, threshold: u128, limits: &Limits) -> Vec<Picked> {
        let n = self.open.len();
        let mut sum = self.open.clone();
        let mut rows = Vec::new();
        for i in (0..n).rev() {
            let rank = u128::from(sum[i].unsigned_abs()) * n as u128 + (n - 1 - i) as u128;
            if rank >= threshold && (i != 0 || limits.root) {
                rows.push((i, sum[i]));
            } else if i != 0 {
                sum[self.parent[i] as usize] += sum[i];
            }
        }
        if rows.len() > limits.top { self.fold_crowds(rows, limits) } else { rows }
    }

    /// Drops rows that are lost in the crowd. If a folder has a row of its own
    /// and `top` rows like the smallest one inside could not explain as much,
    /// that one is just another of the many changes in this folder.
    ///
    /// Without this, a cache with hundreds of similar files would fill the list
    /// with the few that happen to be a little larger.
    fn fold_crowds(&self, rows: Vec<Picked>, limits: &Limits) -> Vec<Picked> {
        const NONE: u32 = u32::MAX;
        // For each entry, the row it belongs to.
        let mut owner = vec![NONE; self.open.len()];
        for (r, &(i, _)) in rows.iter().enumerate() {
            owner[i] = r as u32;
        }
        let mut around = vec![NONE; rows.len()];
        for i in 1..self.open.len() {
            let above = owner[self.parent[i] as usize];
            if owner[i] == NONE {
                owner[i] = above;
            } else {
                around[owner[i] as usize] = above;
            }
        }

        let mut delta: Vec<i64> = rows.iter().map(|r| r.1).collect();
        let mut kept = vec![true; rows.len()];
        let mut inside: Vec<Vec<Reverse<(u64, u32)>>> = vec![Vec::new(); rows.len()];
        // Rows are sorted deepest first, so a folder comes after all its rows.
        for r in 0..rows.len() {
            let mut heap = BinaryHeap::from(std::mem::take(&mut inside[r]));
            while let Some(&Reverse((size, smallest))) = heap.peek() {
                let folded = delta[r] + delta[smallest as usize];
                let crowd = u128::from(size) * (limits.top as u128)
                    < u128::from(delta[r].unsigned_abs())
                    && folded.unsigned_abs() >= limits.min.max(1);
                if !crowd {
                    break;
                }
                heap.pop();
                delta[r] = folded;
                kept[smallest as usize] = false;
                heap.extend(std::mem::take(&mut inside[smallest as usize]));
            }
            inside[r] = heap.into_vec();
            if around[r] != NONE {
                inside[around[r] as usize].push(Reverse((delta[r].unsigned_abs(), r as u32)));
            }
        }
        (0..rows.len()).filter(|&r| kept[r]).map(|r| (rows[r].0, delta[r])).collect()
    }
}
