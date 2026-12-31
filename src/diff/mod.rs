//! Compares two trees and names the entries that explain the difference.

mod attribute;
mod ledger;
mod merge;
mod pairs;
mod rows;
mod visibility;

pub use attribute::attribute;
pub use merge::{DeltaNode, DeltaTree, Side};

use crate::cause::Cause;
use crate::model::{DiskSpace, Kind, Meta, RelPath, Skipped, Snapshot, Usage};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiffOptions {
    /// Changes below this many bytes never get a row of their own.
    pub min: u64,
    /// The most rows to report.
    pub top: usize,
}

impl Default for DiffOptions {
    fn default() -> Self {
        DiffOptions { min: 1024 * 1024, top: 10 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChangeKind {
    Grew,
    Shrank,
    /// The entry did not exist before.
    Appeared,
    /// The entry no longer exists.
    Vanished,
}

/// How much of the entry a row stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scope {
    /// The complete change of the entry and everything below it.
    Whole,
    /// Only the part that no other row covers: many small changes below this
    /// folder that are not worth a row each.
    Rest,
}

/// One row of the answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub path: RelPath,
    pub node: Kind,
    pub kind: ChangeKind,
    pub scope: Scope,
    /// Allocated bytes this row explains. With [`Scope::Rest`] this is less
    /// than `after - before`, because other rows explain the remainder.
    pub delta: i64,
    /// Size of the entry with everything below it.
    pub before: Usage,
    pub after: Usage,
    /// Where the entry most likely was before it was moved here.
    pub moved_from: Option<RelPath>,
    pub cause: Option<Cause>,
}

/// The answer to "what grew?".
///
/// The rows never overlap, and they always add up:
/// `net() == sum(changes) + sum(uncertain) + elsewhere`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub before: Usage,
    pub after: Usage,
    /// Largest effect first.
    pub changes: Vec<Change>,
    /// Differences that only exist because a folder could be read in one scan
    /// and not in the other. They say nothing about real growth.
    pub uncertain: Vec<Change>,
    /// Bytes that no row explains because each part is too small.
    pub elsewhere: i64,
}

impl Report {
    pub fn net(&self) -> i64 {
        signed_diff(self.before.alloc, self.after.alloc)
    }
}

/// A report together with the two scans it is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comparison {
    pub from: Meta,
    pub to: Meta,
    pub report: Report,
    /// Folders missing from the newer totals.
    pub skipped: Vec<Skipped>,
}

impl Comparison {
    pub fn new(from: &Snapshot, to: &Snapshot, options: &DiffOptions) -> Self {
        let mut report = attribute(&DeltaTree::merge(&from.tree, &to.tree), options);
        for change in report.changes.iter_mut().chain(&mut report.uncertain) {
            change.cause = crate::cause::guess(&to.meta.root, &change.path, change.node);
        }
        Comparison {
            from: from.meta.clone(),
            to: to.meta.clone(),
            report,
            skipped: to.tree.skipped(),
        }
    }

    /// Change of the free space on the volume, if both scans know it.
    pub fn free_delta(&self) -> Option<i64> {
        let free = |d: DiskSpace| d.free;
        Some(signed_diff(self.from.disk.map(free)?, self.to.disk.map(free)?))
    }
}

/// `after - before`, limited to the range of `i64`.
pub fn signed_diff(before: u64, after: u64) -> i64 {
    let diff = i128::from(after) - i128::from(before);
    diff.clamp(i64::MIN.into(), i64::MAX.into()) as i64
}
