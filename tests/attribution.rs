//! What a report says about typical changes, and what holds for all changes.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use proptest::prelude::*;
use proptest::sample::Index;
use whatgrew::diff::{Change, ChangeKind, DeltaTree, DiffOptions, Report, Scope, attribute};
use whatgrew::model::{Flags, Kind, LARGE_FILE, Name, RelPath, Tree, TreeBuilder, Usage};

const KIB: u64 = 1024;
const MIB: u64 = 1024 * KIB;
const GIB: u64 = 1024 * MIB;

/// Files by path, turned into a tree the way a scan does it.
#[derive(Clone, Default)]
struct Disk {
    files: BTreeMap<String, u64>,
    flags: BTreeMap<String, Flags>,
}

impl Disk {
    fn new(files: &[(&str, u64)]) -> Disk {
        files.iter().fold(Disk::default(), |disk, &(path, size)| disk.with(path, size))
    }

    fn with(mut self, path: &str, size: u64) -> Disk {
        self.files.insert(path.into(), size);
        self
    }

    fn without(mut self, start: &str) -> Disk {
        self.files.retain(|path, _| !path.starts_with(start));
        self
    }

    fn moved(self, from: &str, to: &str) -> Disk {
        let rename = |path: String| match path.strip_prefix(from) {
            Some(rest) => format!("{to}{rest}"),
            None => path,
        };
        let files = self.files.into_iter().map(|(path, size)| (rename(path), size)).collect();
        Disk { files, flags: self.flags }
    }

    fn flagged(mut self, folder: &str, flags: Flags) -> Disk {
        self.flags.insert(folder.into(), flags);
        self
    }

    fn tree(&self) -> Tree {
        let mut builder = TreeBuilder::new();
        let mut folders = HashMap::from([(String::new(), TreeBuilder::ROOT)]);
        let mut folder = |builder: &mut TreeBuilder, path: &str| {
            let mut at = TreeBuilder::ROOT;
            let mut so_far = String::new();
            for part in path.split('/').filter(|p| !p.is_empty()) {
                so_far = format!("{so_far}/{part}");
                at = *folders
                    .entry(so_far.clone())
                    .or_insert_with(|| builder.add(at, part.into(), Kind::Dir, Usage::default()));
            }
            at
        };
        for (path, &size) in &self.files {
            let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
            let parent = folder(&mut builder, parent);
            let usage = Usage { alloc: size, logical: size, files: 1 };
            if size >= LARGE_FILE {
                builder.add(parent, name.into(), Kind::File, usage);
            } else {
                builder.node_mut(parent).own.add(usage);
            }
        }
        for (path, &flags) in &self.flags {
            let at = folder(&mut builder, path);
            builder.node_mut(at).flags = flags;
        }
        builder.finish()
    }
}

fn report(before: &Disk, after: &Disk) -> Report {
    checked(&before.tree(), &after.tree(), &DiffOptions::default())
}

fn slashes(path: &RelPath) -> String {
    path.0.iter().map(Name::to_string).collect::<Vec<_>>().join("/")
}

/// The rows as short text.
fn told(rows: &[Change]) -> Vec<String> {
    let line = |c: &Change| {
        let kind = match c.kind {
            ChangeKind::Grew => "grew",
            ChangeKind::Shrank => "shrank",
            ChangeKind::Appeared => "new",
            ChangeKind::Vanished => "gone",
        };
        let rest = if c.scope == Scope::Rest { " rest" } else { "" };
        let from = c.moved_from.as_ref().map(|p| format!(" from {}", slashes(p)));
        let amount = if c.delta % MIB as i64 == 0 {
            format!("{:+} MiB", c.delta / MIB as i64)
        } else {
            format!("{:+} KiB", c.delta / KIB as i64)
        };
        format!("{amount} {kind} {}{rest}{}", slashes(&c.path), from.unwrap_or_default())
    };
    rows.iter().map(line).collect()
}

#[track_caller]
fn expect(before: &Disk, after: &Disk, rows: &[&str]) -> Report {
    let report = report(before, after);
    assert_eq!(told(&report.changes), rows);
    report
}

#[test]
fn npm_install_is_one_row() {
    let before = Disk::new(&[("shop/package.json", KIB), ("shop/src/index.js", 9 * KIB)]);
    let mut after = before.clone().with("shop/package-lock.json", 300 * KIB);
    for package in 0..200 {
        after = after.with(&format!("shop/node_modules/p{package}/index.js"), 100 * KIB);
    }
    after = after.with("shop/node_modules/esbuild/bin/esbuild", 12 * MIB);
    let report = expect(&before, &after, &["+32288 KiB new shop/node_modules"]);
    assert_eq!(report.elsewhere, 300 * KIB as i64);
}

/// Every shard grows by more than the minimum, a few of them by much more.
#[test]
fn browser_cache_is_one_row_and_hides_nothing_else() {
    let shard = |i: u64| format!("profile/cache/{i:02x}/entries");
    let mut before = Disk::new(&[("notes/todo.txt", KIB)]);
    let mut after = before.clone().with("notes/video.mp4", 3 * MIB);
    for i in 0..256 {
        before = before.with(&shard(i), 2 * MIB);
        after = after.with(&shard(i), (4 + (i % 7) * (i % 5)) * MIB);
    }
    let grown: u64 = (0..256).map(|i| 2 + (i % 7) * (i % 5)).sum();
    let cache = format!("+{grown} MiB grew profile/cache");
    expect(&before, &after, &[&cache, "+3 MiB new notes/video.mp4"]);
}

#[test]
fn one_growing_disk_image() {
    let before = Disk::new(&[("vm/linux/disk.vhdx", 40 * GIB), ("vm/linux/config", KIB)]);
    let after = before.clone().with("vm/linux/disk.vhdx", 47 * GIB);
    expect(&before, &after, &["+7168 MiB grew vm/linux/disk.vhdx"]);
}

#[test]
fn log_rotation_counts_only_the_net_change() {
    let before = Disk::new(&[("app/log/web.1", 50 * MIB), ("app/log/web.2", 51 * MIB)]);
    let after = before.clone().without("app/log/web.1").with("app/log/web.3", 54 * MIB);
    expect(&before, &after, &["+4 MiB grew app/log"]);

    // One more file than before is one more file.
    let after = after.with("app/log/web.4", 60 * MIB);
    expect(&before, &after, &["+54 MiB new app/log/web.3", "+10 MiB grew app/log rest"]);
}

#[test]
fn app_update_counts_only_the_net_change() {
    let before = Disk::new(&[("apps/app-1.0.9/app.exe", 80 * MIB), ("apps/app-1.0.9/x", KIB)]);
    let after = Disk::new(&[("apps/app-1.1.0/app.exe", 95 * MIB), ("apps/app-1.1.0/x", KIB)]);
    expect(&before, &after, &["+15 MiB grew apps"]);
    // Directly in the scanned folder, there is no other row to put it in.
    let top = |disk: &Disk| disk.clone().moved("apps/", "");
    let report = expect(&top(&before), &top(&after), &["+15 MiB new app-1.1.0"]);
    assert_eq!(report.changes[0].before.alloc, 80 * MIB + KIB);
    expect(&top(&after), &top(&before), &["-15 MiB gone app-1.1.0"]);
}

#[test]
fn unrelated_siblings_stay_separate() {
    let before = Disk::new(&[("media/holiday.mp4", 700 * MIB)]);
    let after = Disk::new(&[("media/birthday.mp4", 900 * MIB)]);
    let rows = ["+900 MiB new media/birthday.mp4", "-700 MiB gone media/holiday.mp4"];
    expect(&before, &after, &rows);
}

#[test]
fn moved_folder_is_not_growth() {
    let before = Disk::new(&[
        ("work/shop/data/a.bin", 80 * MIB),
        ("work/shop/readme", KIB),
        ("work/notes", KIB),
        ("downloads/x.iso", 5 * MIB),
    ]);
    let after = before.clone().moved("work/shop/", "archive/2026/shop/").with("new.iso", 9 * MIB);
    let rows = ["+9 MiB new new.iso", "+0 MiB new archive/2026/shop from work/shop"];
    let report = expect(&before, &after, &rows);
    let row = &report.changes[1];
    assert_eq!((row.before, row.after.alloc), (row.after, 80 * MIB + KIB));
    assert_eq!(report.elsewhere, 0);
}

#[test]
fn moving_out_of_a_deleted_folder() {
    let before = Disk::new(&[("old/keep/a.bin", 80 * MIB), ("old/junk.bin", 30 * MIB)]);
    let after = Disk::new(&[("keep/a.bin", 80 * MIB)]);
    expect(&before, &after, &["-30 MiB gone old rest", "+0 MiB new keep from old/keep"]);
}

#[test]
fn ambiguous_or_changed_content_did_not_move() {
    let before = Disk::new(&[("a/x.bin", 8 * MIB), ("b/y.bin", 8 * MIB), ("c/keep", 1)]);
    let after = Disk::new(&[("c/z.bin", 8 * MIB), ("c/keep", 1)]);
    let report = report(&before, &after);
    assert!(report.changes.iter().all(|c| c.moved_from.is_none()), "{report:?}");

    // Same total, different files.
    let before = Disk::new(&[("a/p/x.bin", 8 * MIB), ("a/p/y.bin", 2 * MIB), ("b/keep", 1)]);
    let after = Disk::new(&[("b/p/x.bin", 7 * MIB), ("b/p/y.bin", 3 * MIB), ("b/keep", 1)]);
    expect(&before, &after, &["-10 MiB gone a", "+10 MiB new b/p"]);
}

#[test]
fn file_that_outgrew_its_folder_is_not_new() {
    let before = Disk::new(&[("log/app.log", 900 * KIB), ("log/other.log", 10 * KIB)]);
    let after = before.clone().with("log/app.log", 5 * MIB);
    let report = expect(&before, &after, &["+4220 KiB grew log/app.log"]);
    assert_eq!(report.changes[0].before, Usage { alloc: 900 * KIB, logical: 900 * KIB, files: 1 });
    expect(&after, &before, &["-4220 KiB shrank log/app.log"]);

    // Nothing small disappeared, so this one is new.
    let after = before.clone().with("log/big.log", 5 * MIB);
    expect(&before, &after, &["+5 MiB new log/big.log"]);

    // Two at once: their former sizes are only known together.
    let after = before.clone().with("log/app.log", 5 * MIB).with("log/other.log", 4 * MIB);
    let rows = ["+5 MiB grew log/app.log", "+4 MiB grew log/other.log"];
    assert_eq!(expect(&before, &after, &rows).elsewhere, -910 * KIB as i64);
}

#[test]
fn new_folder_with_a_large_file_is_one_row() {
    let before = Disk::new(&[("a/keep", 1)]);
    let after = before.clone().with("a/new/deep/big.bin", 50 * MIB).with("a/new/small", 512 * KIB);
    expect(&before, &after, &["+51712 KiB new a/new"]);
    expect(&after, &before, &["-51712 KiB gone a/new"]);
}

#[test]
fn lost_access_is_not_shrinkage() {
    let before = Disk::new(&[("home/bob/a.bin", 70 * MIB), ("home/bob/b/c", KIB), ("x", KIB)]);
    let hidden = before.clone().without("home/bob");
    for flags in [Flags::DENIED, Flags::OTHER_FS] {
        let after = hidden.clone().flagged("home/bob", flags).with("y.bin", 2 * MIB);
        let report = expect(&before, &after, &["+2 MiB new y.bin"]);
        assert_eq!(told(&report.uncertain), ["-71681 KiB shrank home/bob"]);
        assert_eq!(report.elsewhere, 0);
    }
    // Without access in both scans there is nothing to be uncertain about.
    let denied = hidden.flagged("home/bob", Flags::DENIED);
    assert!(report(&denied, &denied.clone().with("y", 1)).uncertain.is_empty());
}

#[test]
fn incomplete_folder_only_hides_what_is_missing() {
    let before = Disk::new(&[
        ("db/one.bin", 10 * MIB),
        ("db/two.bin", 20 * MIB),
        ("db/sub/three.bin", 30 * MIB),
    ]);
    // `two` was not listed. The other changes were seen.
    let after = Disk::new(&[
        ("db/one.bin", 14 * MIB),
        ("db/sub/three.bin", 33 * MIB),
        ("db/four.bin", 7 * MIB),
    ])
    .flagged("db", Flags::INCOMPLETE);
    let rows = ["+7 MiB new db/four.bin", "+4 MiB grew db/one.bin", "+3 MiB grew db/sub/three.bin"];
    let there = expect(&before, &after, &rows);
    assert_eq!(told(&there.uncertain), ["-20 MiB shrank db rest"]);
    let back = report(&after, &before);
    assert_eq!(told(&back.uncertain), ["+20 MiB grew db rest"]);
    assert_eq!(back.changes[0].kind, ChangeKind::Vanished);
}

#[test]
fn equal_rows_fill_the_list() {
    let before = Disk::new(&[("keep", 1)]);
    let after = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l"]
        .iter()
        .fold(before.clone(), |disk, name| disk.with(&format!("{name}/file"), 5 * MIB));
    let report = report(&before, &after);
    assert_eq!(report.changes.len(), 10);
    assert_eq!(report.elsewhere, 10 * MIB as i64);
}

#[test]
fn smaller_culprits_fold_into_their_folder() {
    let mut after = Disk::new(&[("keep", 1), ("work/keep", 1), ("photos/keep", 1)]);
    let before = after.clone();
    for i in 0..9 {
        after = after.with(&format!("work/w{}", char::from(b'a' + i)), (100 << i) * MIB);
        after = after.with(&format!("photos/p{}", char::from(b'a' + i)), 20 * MIB);
    }
    let report = report(&before, &after);
    assert_eq!(report.changes.len(), 10);
    assert!(told(&report.changes).contains(&"+180 MiB grew photos".to_owned()), "{report:?}");
    assert_eq!(report.elsewhere, 0);
}

/// Checks everything that must hold for any two trees.
#[track_caller]
fn checked(before: &Tree, after: &Tree, options: &DiffOptions) -> Report {
    let report = attribute(&DeltaTree::merge(before, after), options);
    let rows = || report.changes.iter().chain(&report.uncertain);

    let sum: i128 = rows().map(|c| i128::from(c.delta)).sum();
    assert_eq!(i128::from(report.net()), sum + i128::from(report.elsewhere), "{report:?}");
    assert!(report.changes.len() <= options.top);
    assert!(report.uncertain.len() <= options.top);
    assert!(report.changes.is_sorted_by_key(|c| std::cmp::Reverse(c.delta.unsigned_abs())));

    let paths =
        |tree: &Tree| (0..tree.nodes().len()).map(|i| tree.path(i)).collect::<BTreeSet<_>>();
    let (old, new) = (paths(before), paths(after));
    for list in [&report.changes, &report.uncertain] {
        let distinct: BTreeSet<_> = list.iter().map(|c| (&c.path, c.node == Kind::File)).collect();
        assert_eq!(distinct.len(), list.len(), "{report:?}");
    }
    for c in rows() {
        assert!(old.contains(&c.path) || new.contains(&c.path), "{c:?}");
        if let Some(from) = &c.moved_from {
            assert!(c.delta == 0 && old.contains(from) && new.contains(&c.path), "{c:?}");
        } else {
            assert!(c.delta.unsigned_abs() >= options.min.max(1), "{c:?}");
        }
        if c.scope == Scope::Whole {
            assert_eq!(c.delta, c.after.alloc as i64 - c.before.alloc as i64, "{c:?}");
            let inside = |o: &&Change| {
                c.node == Kind::Dir && o.path != c.path && o.path.0.starts_with(&c.path.0)
            };
            assert_eq!(rows().find(inside), None, "inside {c:?}");
        }
    }
    assert!(report.changes.iter().all(|c| !c.path.is_root()));
    report
}

/// An entry that may exist in both trees, and may differ between them.
#[derive(Clone, Debug)]
struct Entry {
    parents: [Index; 2],
    name: &'static str,
    file: bool,
    own: [Usage; 2],
    flags: [Flags; 2],
    exists: [bool; 2],
}

fn usage(absurd: bool) -> BoxedStrategy<Usage> {
    let of = |alloc: u64, logical, files| Usage { alloc, logical, files };
    let common = prop_oneof![
        Just(of(0, 0, 0)),
        (0..5u64, 0..3u64).prop_map(move |(n, f)| of(n * MIB, n * MIB, f)),
        (0..3 * MIB, 0..4u64).prop_map(move |(n, f)| of(n, n, f)),
    ];
    if absurd {
        let huge =
            (any::<u64>(), any::<u64>(), any::<u64>()).prop_map(move |(a, b, c)| of(a, b, c));
        prop_oneof![common, huge].boxed()
    } else {
        common.boxed()
    }
}

fn entry(absurd: bool) -> impl Strategy<Value = Entry> {
    const NAMES: [&str; 9] = ["a", "b", "c", "log.1", "log.2", "log.10", "app-1", "app-2", "d"];
    let flags = prop_oneof![12 => Just(0u8), 1 => 1..8u8].prop_map(Flags);
    let exists =
        prop_oneof![4 => Just([true; 2]), 1 => Just([true, false]), 1 => Just([false, true])];
    (
        (any::<Index>(), any::<Index>(), prop::bool::weighted(0.1)),
        prop::sample::select(&NAMES[..]),
        prop::bool::weighted(0.4),
        (usage(absurd), usage(absurd), prop::bool::weighted(0.3)),
        (flags.clone(), flags),
        exists,
    )
        .prop_map(|((p, q, moved), name, file, (u, v, changed), (f, g), exists)| Entry {
            parents: [p, if moved { q } else { p }],
            name,
            file,
            own: [u, if changed { v } else { u }],
            flags: [f, if g == Flags::NONE { f } else { g }],
            exists,
        })
}

fn build(entries: &[Entry], side: usize) -> Tree {
    let mut builder = TreeBuilder::new();
    let mut folders = vec![Some(TreeBuilder::ROOT)];
    for e in entries {
        let parent = folders[e.parents[side].index(folders.len())];
        let kind = if e.file { Kind::File } else { Kind::Dir };
        let id = parent.filter(|_| e.exists[side]).map(|parent| {
            let id = builder.add(parent, e.name.into(), kind, e.own[side]);
            builder.node_mut(id).flags = e.flags[side];
            id
        });
        if !e.file {
            folders.push(id);
        }
    }
    builder.finish()
}

fn trees(absurd: bool) -> impl Strategy<Value = (Tree, Tree)> {
    prop::collection::vec(entry(absurd), 0..60).prop_map(|e| (build(&e, 0), build(&e, 1)))
}

fn options() -> impl Strategy<Value = DiffOptions> {
    let min = prop_oneof![0..3u64, 1..4 * MIB, Just(MIB), Just(u64::MAX)];
    (min, prop_oneof![0..4usize, Just(10), Just(usize::MAX)])
        .prop_map(|(min, top)| DiffOptions { min, top })
}

/// The rows without order, as seen from the other direction if `turned`.
fn facts(rows: &[Change], turned: bool) -> BTreeSet<String> {
    let row = |c: &Change| {
        let mut c = c.clone();
        if turned {
            c.delta = -c.delta;
            std::mem::swap(&mut c.before, &mut c.after);
            c.kind = match c.kind {
                ChangeKind::Grew => ChangeKind::Shrank,
                ChangeKind::Shrank => ChangeKind::Grew,
                ChangeKind::Appeared if c.moved_from.is_none() => ChangeKind::Vanished,
                ChangeKind::Vanished => ChangeKind::Appeared,
                ChangeKind::Appeared => ChangeKind::Appeared,
            };
            if let Some(from) = &mut c.moved_from {
                std::mem::swap(from, &mut c.path);
            }
        }
        format!("{c:?}")
    };
    rows.iter().map(row).collect()
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 2000, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn rows_always_add_up((before, after) in trees(true), options in options()) {
        checked(&before, &after, &options);
    }

    #[test]
    fn identical_trees_give_an_empty_report((tree, _) in trees(true), options in options()) {
        let report = checked(&tree, &tree, &options);
        prop_assert_eq!((report.changes, report.uncertain, report.elsewhere), (vec![], vec![], 0));
    }

    #[test]
    fn swapping_the_trees_negates_the_report((before, after) in trees(true), options in options()) {
        let there = checked(&before, &after, &options);
        let back = checked(&after, &before, &options);
        prop_assert_eq!(there.elsewhere, -back.elsewhere);
        prop_assert_eq!(facts(&there.changes, false), facts(&back.changes, true));
        prop_assert_eq!(facts(&there.uncertain, false), facts(&back.uncertain, true));
    }

    #[test]
    fn a_single_change_is_found(
        (tree, _) in trees(false),
        at in any::<Index>(),
        options in (1..4 * MIB, 1..12usize).prop_map(|(min, top)| DiffOptions { min, top }),
        extra in 0..GIB,
        new_file in any::<bool>(),
    ) {
        let grown = Usage { alloc: options.min + extra, logical: 1, files: 1 };
        let at = at.index(tree.nodes().len());
        let mut builder = TreeBuilder::new();
        for node in &tree.nodes()[1..] {
            let id = builder.add(node.parent, node.name.clone(), node.kind, node.own);
            builder.node_mut(id).flags = node.flags;
        }
        *builder.node_mut(0) = tree.nodes()[0].clone();
        let mut path = tree.path(at);
        let kind = if new_file && tree.nodes()[at].kind == Kind::Dir {
            path.0.push("planted".into());
            builder.add(at as u32, "planted".into(), Kind::File, grown);
            ChangeKind::Appeared
        } else {
            builder.node_mut(at as u32).own.add(grown);
            ChangeKind::Grew
        };
        let report = checked(&tree, &builder.finish(), &options);
        if path.is_root() {
            prop_assert_eq!(report.elsewhere, grown.alloc as i64);
        } else {
            prop_assert_eq!(report.changes.len(), 1);
            let row = &report.changes[0];
            prop_assert_eq!((&row.path, row.kind, row.delta), (&path, kind, grown.alloc as i64));
            prop_assert_eq!(report.elsewhere, 0);
        }
    }
}
