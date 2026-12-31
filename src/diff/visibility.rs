//! Separates real changes from folders that only one of the scans could read.

use super::ledger::Ledger;
use crate::model::{Flags, Kind};

fn unseen(flags: Flags) -> bool {
    flags.contains(Flags::DENIED) || flags.contains(Flags::OTHER_FS)
}

/// A folder that only one scan could enter: nothing below it can be compared.
pub fn settle_unseen(ledger: &mut Ledger) {
    let mut i = 0;
    while i < ledger.nodes.len() {
        let changed = ledger.both(i).is_some_and(|(b, a)| unseen(b.flags) != unseen(a.flags));
        if changed {
            ledger.uncertain[i] = ledger.settle(i);
            i = ledger.subtree(i).end;
        } else {
            i += 1;
        }
    }
}

/// A folder that one scan read only in part. What this scan did find is real,
/// so it can only be wrong in one direction: files it does not mention may have
/// been there. If a folder is incomplete in both scans, most likely the same
/// entries are missing twice, and the difference counts.
pub fn settle_incomplete(ledger: &mut Ledger) {
    for i in 0..ledger.nodes.len() {
        let Some((before, after)) = ledger.both(i) else { continue };
        let partial = |flags: Flags| flags.contains(Flags::INCOMPLETE);
        if partial(before.flags) == partial(after.flags)
            || ledger.nodes[i].kind != Kind::Dir
            || ledger.settled(i)
        {
            continue;
        }
        let after_is_partial = partial(after.flags);
        let missing: Vec<usize> = ledger
            .children(i)
            .filter(|&c| {
                let node = &ledger.nodes[c];
                if after_is_partial { node.after.is_none() } else { node.before.is_none() }
            })
            .collect();
        for child in missing {
            ledger.uncertain[i] += ledger.settle(child);
        }
        let own = ledger.open[i];
        if (own < 0) == after_is_partial {
            ledger.uncertain[i] += own;
            ledger.open[i] = 0;
        }
    }
}
