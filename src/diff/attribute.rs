use super::{Change, ChangeKind, DeltaNode, DeltaTree, DiffOptions, Report, Scope};
use crate::model::{Kind, RelPath};

/// Picks the entries that explain the difference.
///
/// Works from the leaves up: an entry gets a row as soon as the change that no
/// row below it explains reaches the threshold. What stays below the threshold
/// is handed to the parent, so many small changes surface in the closest
/// folder that holds enough of them.
pub fn attribute(tree: &DeltaTree, options: &DiffOptions) -> Report {
    let nodes = &tree.nodes;
    let min = options.min.max(1);
    // Change at and below each node that no row explains yet.
    let mut open: Vec<i64> = nodes.iter().map(DeltaNode::own_delta).collect();
    let mut has_rows = vec![false; nodes.len()];
    let mut picked = Vec::new();
    for i in (1..nodes.len()).rev() {
        let node = &nodes[i];
        let parent = node.parent as usize;
        let one_sided = node.before.is_none() || node.after.is_none();
        let parent_one_sided = nodes[parent].before.is_none() || nodes[parent].after.is_none();
        // A new or removed folder is one event: report it at its top.
        let defer = one_sided && parent_one_sided && parent != 0;
        if open[i].unsigned_abs() >= min && !defer {
            picked.push((i, open[i], if has_rows[i] { Scope::Rest } else { Scope::Whole }));
            has_rows[parent] = true;
        } else {
            open[parent] = open[parent].saturating_add(open[i]);
            has_rows[parent] |= has_rows[i];
        }
    }
    picked.sort_by_key(|&(i, delta, _)| (std::cmp::Reverse(delta.unsigned_abs()), i));
    let elsewhere = picked.iter().skip(options.top).fold(open[0], |sum, p| sum + p.1);
    picked.truncate(options.top);

    let changes = picked.into_iter().map(|(i, delta, scope)| {
        let node = &nodes[i];
        let kind = match (node.before, node.after) {
            (None, _) => ChangeKind::Appeared,
            (_, None) => ChangeKind::Vanished,
            _ if delta < 0 => ChangeKind::Shrank,
            _ => ChangeKind::Grew,
        };
        Change {
            path: tree.path(i),
            node: node.kind,
            kind,
            scope,
            delta,
            before: node.before_total(),
            after: node.after_total(),
            moved_from: None::<RelPath>,
            cause: None,
        }
    });
    debug_assert!(nodes.first().is_none_or(|root| root.kind == Kind::Dir));
    Report {
        before: nodes[0].before_total(),
        after: nodes[0].after_total(),
        changes: changes.collect(),
        uncertain: Vec::new(),
        elsewhere,
    }
}
