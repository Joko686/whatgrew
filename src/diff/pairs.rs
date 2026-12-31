//! Finds vanished and appeared entries that are really one entry: moved,
//! replaced by the next version, or grown past the size of a file node.

use std::collections::{BTreeMap, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};

use super::ledger::{Ledger, Told};
use super::{ChangeKind, DeltaNode, Side};
use crate::model::{Flags, Kind, LARGE_FILE, Name, Usage};

fn only_side(node: &DeltaNode) -> Option<Side> {
    node.before.xor(node.after)
}

/// Moves of at least 1 MiB. The content is at the new place what it was at the
/// old one, so together they change nothing and both are settled.
pub fn settle_moves(ledger: &mut Ledger) {
    let nodes = ledger.nodes;
    let candidate = |i: usize| ledger.one_sided(i) && !ledger.settled(i);
    let exists = |side: fn(&DeltaNode) -> Option<Side>| {
        nodes.iter().enumerate().any(|(i, n)| side(n).is_some() && candidate(i))
    };
    if !exists(|n| n.before) || !exists(|n| n.after) {
        return;
    }

    // A fingerprint of everything below each entry, its own name left out.
    let mut print = vec![0u64; nodes.len()];
    let mut found: HashMap<_, [(usize, usize); 2]> = HashMap::new();
    for i in (1..nodes.len()).rev() {
        let Some(side) = only_side(&nodes[i]).filter(|_| candidate(i)) else { continue };
        let own = side.own;
        let hash = hash((print[i], nodes[i].kind, own.alloc, own.logical, own.files, side.flags.0));
        print[i] = hash;
        let parent = nodes[i].parent as usize;
        print[parent] = self::hash((print[parent], &nodes[i].name, hash));
        let total = side.total;
        if total.alloc >= LARGE_FILE {
            let key = (total.alloc, total.logical, total.files, hash);
            let (count, at) =
                &mut found.entry(key).or_default()[usize::from(nodes[i].after.is_some())];
            *count += 1;
            *at = i;
        }
    }
    let mut moves: Vec<_> = found
        .into_values()
        .filter(|[old, new]| old.0 == 1 && new.0 == 1)
        .map(|[old, new]| (old.1, new.1))
        .collect();
    // Outer folders first: what is inside them moved along.
    moves.sort_unstable();
    for (old, new) in moves {
        if !ledger.settled(old) && !ledger.settled(new) && same_content(ledger, old, new) {
            ledger.settle(old);
            ledger.settle(new);
            ledger.moves.push((old, new));
        }
    }
}

fn hash(value: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

fn same_content(ledger: &Ledger, old: usize, new: usize) -> bool {
    let (a, b) = (ledger.subtree(old), ledger.subtree(new));
    a.len() == b.len()
        && a.zip(b).all(|(i, j)| {
            let (x, y) = (&ledger.nodes[i], &ledger.nodes[j]);
            let below =
                i == old || x.name == y.name && x.parent as usize - old == y.parent as usize - new;
            below && x.kind == y.kind && only_side(x) == only_side(y)
        })
}

/// Looks at the entries that appeared in or vanished from each folder that
/// exists in both trees.
pub fn settle_siblings(ledger: &mut Ledger) {
    let mut events: Vec<(u32, usize)> = (1..ledger.nodes.len())
        .filter(|&i| ledger.one_sided(i) && !ledger.settled(i))
        .map(|i| (ledger.nodes[i].parent, i))
        .filter(|&(parent, _)| !ledger.one_sided(parent as usize))
        .collect();
    events.sort_unstable();
    for group in events.chunk_by(|a, b| a.0 == b.0) {
        let folder = group[0].0 as usize;
        let (mut gone, mut new): (Vec<usize>, Vec<usize>) =
            group.iter().map(|&(_, i)| i).partition(|&i| ledger.nodes[i].after.is_none());
        settle_replaced(ledger, folder, &mut gone, &mut new);
        let files = |list: &[usize]| -> Vec<usize> {
            list.iter().copied().filter(|&i| ledger.nodes[i].kind == Kind::File).collect()
        };
        recognise_crossed(ledger, folder, &files(&gone), &files(&new));
    }
}

/// `log.1` made way for `log.2`: only the net change counts, as a change of the
/// folder. Removes the pairs from both lists.
fn settle_replaced(
    ledger: &mut Ledger,
    folder: usize,
    gone: &mut Vec<usize>,
    new: &mut Vec<usize>,
) {
    if gone.is_empty() || new.is_empty() {
        return;
    }
    let mut series: BTreeMap<(bool, Vec<u8>), [Vec<usize>; 2]> = BTreeMap::new();
    for (side, list) in [&*gone, &*new].into_iter().enumerate() {
        for &i in list {
            let node = &ledger.nodes[i];
            let key = (node.kind == Kind::File, series_name(&node.name));
            series.entry(key).or_default()[side].push(i);
        }
    }
    let mut paired = Vec::new();
    for lists in series.values_mut() {
        // Within a series, the longer number is the higher one.
        for list in lists.iter_mut() {
            list.sort_by_key(|&i| {
                let name = ledger.nodes[i].name.as_bytes();
                (name.len(), name)
            });
        }
        // The latest of both sides belong together. What is left over was
        // added or removed for real.
        let [old, new] = lists;
        paired.extend(old.iter().rev().copied().zip(new.iter().rev().copied()));
    }
    for &(old, new) in &paired {
        let net = ledger.open[old] + ledger.open[new];
        (ledger.open[old], ledger.open[new]) = (0, 0);
        if folder != 0 {
            ledger.open[folder] += net;
            continue;
        }
        // The root has no row, so the entry itself has to say it.
        let (at, kind) =
            if net < 0 { (old, ChangeKind::Vanished) } else { (new, ChangeKind::Appeared) };
        ledger.open[at] = net;
        let before = ledger.nodes[old].before_total();
        let after = ledger.nodes[new].after_total();
        ledger.told.insert(at, Told { kind, before, after });
    }
    let paired: std::collections::HashSet<usize> =
        paired.into_iter().flat_map(|(old, new)| [old, new]).collect();
    gone.retain(|i| !paired.contains(i));
    new.retain(|i| !paired.contains(i));
}

/// The name with every number, UUID and long hexadecimal word replaced by the
/// same byte. Names of one series are equal after that.
fn series_name(name: &Name) -> Vec<u8> {
    const PLACE: u8 = 0;
    let bytes = name.as_bytes();
    let length = |from: usize, belongs: fn(&u8) -> bool| {
        bytes[from..].iter().take_while(|b| belongs(b)).count()
    };
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let word = length(i, u8::is_ascii_alphanumeric);
        if word == 0 {
            out.push(bytes[i]);
            i += 1;
            continue;
        }
        let text = &bytes[i..i + word];
        let hex = text.iter().all(u8::is_ascii_hexdigit);
        if hex && bytes.get(i..i + 36).is_some_and(is_uuid) {
            out.push(PLACE);
            i += 36;
        } else if hex && word >= 8 && text.iter().any(u8::is_ascii_digit) {
            out.push(PLACE);
            i += word;
        } else {
            let end = i + word;
            while i < end {
                let digits = length(i, u8::is_ascii_digit);
                out.push(if digits > 0 { PLACE } else { bytes[i] });
                i += digits.max(1);
            }
        }
    }
    out
}

fn is_uuid(bytes: &[u8]) -> bool {
    bytes.iter().enumerate().all(|(i, b)| match i {
        8 | 13 | 18 | 23 => *b == b'-',
        _ => b.is_ascii_hexdigit(),
    })
}

/// A file that grows past [`LARGE_FILE`] gets a node, and leaves the sum of the
/// small files in its folder. Seen alone, that node looks like a new file. It
/// was there before if exactly as many small files are missing from the folder
/// as large ones appeared, and they were not larger than small files can be.
/// The same holds the other way round for files that shrank.
fn recognise_crossed(ledger: &mut Ledger, folder: usize, gone: &[usize], new: &[usize]) {
    let Some((before, after)) = ledger.both(folder) else { return };
    if before.flags != Flags::NONE || after.flags != Flags::NONE {
        return;
    }
    let (crossed, with, without) = match (gone, new) {
        ([], [_, ..]) => (new, before.own, after.own),
        ([_, ..], []) => (gone, after.own, before.own),
        _ => return,
    };
    let count = crossed.len() as u64;
    let small =
        with.alloc.checked_sub(without.alloc).zip(with.logical.checked_sub(without.logical));
    let Some((alloc, logical)) = small else { return };
    if with.files.checked_sub(without.files) != Some(count)
        || u128::from(alloc) >= u128::from(count) * u128::from(LARGE_FILE)
    {
        return;
    }
    let grew = gone.is_empty();
    // With several files only the sum of their small sizes is known. It stays
    // part of the folder's own change.
    let single = crossed.len() == 1;
    let small = if single {
        Usage { alloc, logical, files: 1 }
    } else {
        Usage { files: 1, ..Usage::default() }
    };
    for &file in crossed {
        let node = &ledger.nodes[file];
        let told = if grew {
            Told { kind: ChangeKind::Grew, before: small, after: node.after_total() }
        } else {
            Told { kind: ChangeKind::Shrank, before: node.before_total(), after: small }
        };
        ledger.told.insert(file, told);
        if single {
            let shift = if grew { -(alloc as i64) } else { alloc as i64 };
            ledger.open[file] += shift;
            ledger.open[folder] -= shift;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn series(a: &str, b: &str) -> bool {
        series_name(&a.into()) == series_name(&b.into())
    }

    #[test]
    fn recognises_a_series_of_names() {
        for (a, b) in [
            ("log.1", "log.2"),
            ("log.9", "log.10"),
            ("app-1.0.9", "app-1.1.0"),
            ("backup 2026-11-30.zip", "backup 2026-12-01.zip"),
            ("main.3f2a9c1b.js", "main.00d1e2f3.js"),
            ("0b9c1a52-93f0-4a57-8b0e-5a4b1f0c7d11", "ffffffff-0000-4a57-8b0e-000000000000"),
        ] {
            assert!(series(a, b), "{a} {b}");
        }
        for (a, b) in [
            ("photos", "videos"),
            ("log.1", "log.1.gz"),
            ("app-1.0", "app-1.0.1"),
            ("defaced", "effaced"),
            ("feedbeef", "deadbeef"),
            ("a1", "b1"),
            ("ä1", "ö1"),
        ] {
            assert!(!series(a, b), "{a} {b}");
        }
    }
}
