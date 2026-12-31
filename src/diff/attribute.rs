use std::cmp::Reverse;

use super::ledger::{Ledger, Told, within_range};
use super::rows::{Limits, Picked, choose};
use super::{Change, ChangeKind, DeltaTree, DiffOptions, Report, Scope};
use super::{pairs, visibility};
use crate::model::RelPath;

/// Picks the entries that explain the difference. `docs/design.md` describes
/// the rules.
pub fn attribute(tree: &DeltaTree, options: &DiffOptions) -> Report {
    let tree = &*within_range(tree);
    let mut ledger = Ledger::new(tree);
    visibility::settle_unseen(&mut ledger);
    pairs::settle_moves(&mut ledger);
    visibility::settle_incomplete(&mut ledger);
    ledger.fold_events();
    pairs::settle_siblings(&mut ledger);

    let limits = Limits { min: options.min, top: options.top, root: false };
    let (mut changes, rest) = choose(ledger.nodes, &ledger.open, limits);
    let limits = Limits { root: true, ..limits };
    let (mut uncertain, uncertain_rest) = choose(ledger.nodes, &ledger.uncertain, limits);
    for rows in [&mut changes, &mut uncertain] {
        rows.sort_unstable_by_key(|&(i, delta)| (Reverse(delta.unsigned_abs()), i));
    }

    // A move changes nothing, so it only fills lines that are left over.
    let size = |&(old, _): &(usize, usize)| ledger.nodes[old].before_total().alloc;
    let mut moves = ledger.moves.clone();
    moves.retain(|m| size(m) >= options.min);
    moves.sort_unstable_by_key(|m| (Reverse(size(m)), m.0.min(m.1)));
    moves.truncate(options.top - changes.len());

    // Folders with another row somewhere below them.
    let mut around = vec![false; ledger.nodes.len()];
    let ends = moves.iter().flat_map(|&(old, new)| [old, new]);
    for row in changes.iter().chain(&uncertain).map(|r| r.0).chain(ends) {
        let mut i = row;
        while i != 0 {
            i = ledger.nodes[i].parent as usize;
            if std::mem::replace(&mut around[i], true) {
                break;
            }
        }
    }

    let row = |&(i, delta): &Picked, told: Option<Told>| {
        let node = &ledger.nodes[i];
        let kind = match (node.before, node.after) {
            (None, _) => ChangeKind::Appeared,
            (_, None) => ChangeKind::Vanished,
            _ if delta < 0 => ChangeKind::Shrank,
            _ => ChangeKind::Grew,
        };
        let sides = Told { kind, before: node.before_total(), after: node.after_total() };
        let Told { kind, before, after } = told.unwrap_or(sides);
        let whole = !around[i] && delta == super::signed_diff(before.alloc, after.alloc);
        Change {
            path: tree.path(i),
            node: node.kind,
            kind,
            scope: if whole { Scope::Whole } else { Scope::Rest },
            delta,
            before,
            after,
            moved_from: None::<RelPath>,
            cause: None,
        }
    };
    let moved = |&(old, new): &(usize, usize)| {
        let total = ledger.nodes[old].before_total();
        let told = Told { kind: ChangeKind::Appeared, before: total, after: total };
        Change { moved_from: Some(tree.path(old)), ..row(&(new, 0), Some(told)) }
    };
    let explained = changes.iter().map(|r| row(r, ledger.told.get(&r.0).copied()));
    Report {
        before: tree.nodes[0].before_total(),
        after: tree.nodes[0].after_total(),
        changes: explained.chain(moves.iter().map(moved)).collect(),
        uncertain: uncertain.iter().map(|r| row(r, None)).collect(),
        elsewhere: rest + uncertain_rest,
    }
}
