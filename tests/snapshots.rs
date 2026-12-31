//! The snapshot format against broken files, and the store against other
//! processes.

use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime};

use miniz_oxide::deflate::compress_to_vec;
use miniz_oxide::inflate::decompress_to_vec;
use proptest::prelude::*;
use proptest::sample::Index;
use whatgrew::Error;
use whatgrew::model::{
    DiskSpace, Flags, Kind, Meta, Name, ScanStats, Snapshot, Tree, TreeBuilder, Usage,
};
use whatgrew::snapshot::{
    FormatError, HEADER_LIMIT, Keep, Store, decode, decode_header, encode, verify,
};

/// Bytes before the header, and where its fields are.
const PREFIX: usize = 28;
const PACKING: usize = 6;
const HEADER_LEN: usize = 8;
const PACKED_LEN: usize = 12;
const PLAIN_LEN: usize = 20;

fn meta(root: &str, created_ms: i64) -> Meta {
    Meta { root: root.into(), created_ms, duration_ms: 0, disk: None, stats: ScanStats::default() }
}

fn sample() -> Snapshot {
    let mut b = TreeBuilder::new();
    let usage = |alloc, logical, files| Usage { alloc, logical, files };
    b.node_mut(TreeBuilder::ROOT).own = usage(4096, 17, 1);
    let photos = b.add(0, "photos".into(), Kind::Dir, usage(40_960, 39_000, 9));
    b.add(photos, "IMG_0001.raw".into(), Kind::File, usage(25_165_824, 25_165_000, 1));
    b.add(photos, "IMG_0002.raw".into(), Kind::File, usage(25_169_920, 25_169_000, 1));
    b.add(photos, Name::from_bytes(*b"\xff\xfe\n"), Kind::Dir, usage(512, 700, 2));
    b.add(0, "photos".into(), Kind::File, usage(1 << 20, 1 << 40, 1));
    let locked = b.add(0, "größer".into(), Kind::Dir, Usage::default());
    b.node_mut(locked).flags = Flags::DENIED;
    let meta = Meta {
        root: "/data/ü".into(),
        created_ms: 1_767_225_600_123,
        duration_ms: 1234,
        disk: Some(DiskSpace { total: 1 << 40, free: 7 }),
        stats: ScanStats { dirs: 4, links: 1, hardlinks: 2, cloud_only: 3 },
    };
    Snapshot { meta, tree: b.finish() }
}

fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0u32, |c, &b| {
        (0..8)
            .fold(c ^ u32::from(b), |c, _| if c & 1 == 1 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 })
    })
}

fn field(bytes: &[u8], at: usize, len: usize) -> usize {
    bytes[at..at + len].iter().rev().fold(0, |n, &b| n << 8 | usize::from(b))
}

fn tree_start(file: &[u8]) -> usize {
    PREFIX + field(file, HEADER_LEN, 4) + 4
}

/// The tree of a file, unpacked.
fn plain(file: &[u8]) -> Vec<u8> {
    let packed = &file[tree_start(file)..file.len() - 4];
    if file[PACKING] == 0 { packed.to_vec() } else { decompress_to_vec(packed).unwrap() }
}

/// Makes both checksums right again.
fn seal(mut file: Vec<u8>) -> Vec<u8> {
    let (at, end) = (tree_start(&file), file.len() - 4);
    let sum = crc32(&file[..at - 4]).to_le_bytes();
    file[at - 4..at].copy_from_slice(&sum);
    let sum = crc32(&file[at..end]).to_le_bytes();
    file[end..].copy_from_slice(&sum);
    file
}

/// `file` with another tree in it, all lengths and checksums right.
fn with_tree(file: &[u8], packing: u8, packed: &[u8], plain_len: u64) -> Vec<u8> {
    let mut out = file[..tree_start(file)].to_vec();
    out[PACKING] = packing;
    out[PACKED_LEN..PACKED_LEN + 8].copy_from_slice(&(packed.len() as u64).to_le_bytes());
    out[PLAIN_LEN..PLAIN_LEN + 8].copy_from_slice(&plain_len.to_le_bytes());
    out.extend_from_slice(packed);
    out.extend_from_slice(&[0; 4]);
    seal(out)
}

#[track_caller]
fn assert_damaged(file: &[u8]) {
    let result = decode(file);
    assert!(matches!(result, Err(FormatError::Damaged(_))), "{result:?}");
}

#[test]
fn round_trip() {
    let snapshot = sample();
    let file = encode(&snapshot).unwrap();
    assert_eq!(decode(&file), Ok(snapshot.clone()));
    assert_eq!(verify(&file), Ok(()));
    let header = decode_header(&file[..tree_start(&file)]).unwrap();
    assert_eq!((header.meta, header.total), (snapshot.meta, snapshot.tree.total()));
    assert_eq!(header.skipped, 1);
}

/// Version 1 must stay readable in all later versions. Never replace the file.
#[test]
fn reads_the_file_of_version_1() {
    let file = include_bytes!("fixtures/v1.wgs");
    assert_eq!(file[..6], *b"WGRW\x01\0");
    assert_eq!(decode(file), Ok(sample()));
}

#[test]
fn every_truncation_and_bit_flip_is_noticed() {
    let file = encode(&sample()).unwrap();
    for len in 0..file.len() {
        assert_damaged(&file[..len]);
        assert!(verify(&file[..len]).is_err());
    }
    for bit in 0..file.len() * 8 {
        let mut bad = file.clone();
        bad[bit / 8] ^= 1 << (bit % 8);
        assert!(decode(&bad).is_err() && verify(&bad).is_err(), "bit {bit}");
    }
    assert_damaged(&[&file[..], b"x"].concat());
}

#[test]
fn newer_versions_are_named_whatever_follows() {
    for (file, version) in [(&b"WGRW\x02\0"[..], 2), (b"WGRW\0\x01 anything", 256)] {
        assert_eq!(decode(file), Err(FormatError::TooNew(version)));
        assert_eq!(decode_header(file), Err(FormatError::TooNew(version)));
        assert_eq!(verify(file), Err(FormatError::TooNew(version)));
    }
    assert_damaged(b"WGRW\0\0");
}

#[test]
fn sizes_that_lie_are_rejected_before_allocating() {
    let file = encode(&sample()).unwrap();
    let tree = plain(&file);
    let good = with_tree(&file, 1, &compress_to_vec(&tree, 6), tree.len() as u64);
    assert_eq!(decode(&good), Ok(sample()));

    // A few kilobytes that claim to be, or really are, a gigabyte.
    let zeros = compress_to_vec(&vec![0; 1 << 26], 9);
    assert_damaged(&with_tree(&file, 1, &zeros, 1 << 26));
    assert_damaged(&with_tree(&file, 1, &zeros, 1000));
    assert_damaged(&with_tree(&file, 1, &compress_to_vec(&tree, 6), u64::MAX));
    assert_damaged(&with_tree(&file, 0, &tree, u64::MAX));
    assert_damaged(&with_tree(&file, 2, &tree, tree.len() as u64));

    // 2^63 nodes.
    let count = [&[0xFF; 8][..], &[0x7F], &tree[1..]].concat();
    assert_damaged(&with_tree(&file, 0, &count, count.len() as u64));
    // A column of 2^63 bytes.
    let column = [&tree[..1], &[0xFF; 8], &[0x7F], &tree[2..]].concat();
    assert_damaged(&with_tree(&file, 0, &column, column.len() as u64));

    for at in [HEADER_LEN, PACKED_LEN, PLAIN_LEN] {
        let mut bad = file.clone();
        bad[at..at + 4].fill(0xFF);
        assert_damaged(&bad);
    }
}

#[test]
fn header_must_match_the_tree() {
    let mut other = sample();
    other.tree = TreeBuilder::new().finish();
    let tree = plain(&encode(&other).unwrap());
    let file = encode(&sample()).unwrap();
    assert_damaged(&with_tree(&file, 0, &tree, tree.len() as u64));
}

/// Such a tree compresses better than the decoder accepts.
#[test]
fn very_regular_trees_are_stored_plain() {
    let mut b = TreeBuilder::new();
    for i in 0..200_000 {
        b.add(0, format!("{i:06}").as_str().into(), Kind::Dir, Usage::default());
    }
    let snapshot = Snapshot { meta: meta("/", 0), tree: b.finish() };
    let file = encode(&snapshot).unwrap();
    assert_eq!(file[PACKING], 0);
    assert!(decode(&file) == Ok(snapshot));
}

#[test]
fn long_roots_fit_the_header_or_fail_cleanly() {
    let named = |len: usize| Snapshot { meta: meta(&"ü".repeat(len / 2), 5), ..sample() };
    let snapshot = named(65_400);
    let file = encode(&snapshot).unwrap();
    assert_eq!(decode_header(&file[..HEADER_LIMIT.min(file.len())]).unwrap().meta, snapshot.meta);
    assert_eq!(decode(&file), Ok(snapshot));
    assert!(matches!(encode(&named(66_000)), Err(FormatError::TooLarge(_))));

    let temp = tempfile::tempdir().unwrap();
    let store = Store::open(Some(temp.path().join("data"))).unwrap();
    assert!(matches!(store.save(&named(66_000)), Err(Error::Usage(_))));
    assert!(!store.dir().exists());
}

fn any_tree() -> impl Strategy<Value = Tree> {
    let size = prop_oneof![0..9u64, (0..9u64).prop_map(|n| n << 12), any::<u64>()];
    let name = prop_oneof![
        prop::collection::vec(any::<u8>(), 1..5),
        (0..30u8).prop_map(|n| format!("{}{n}", "shared".repeat(30)).into_bytes()),
    ];
    let node = (any::<Index>(), name, any::<bool>(), (size.clone(), size.clone(), size), 0..8u8);
    prop::collection::vec(node, 0..40).prop_map(|nodes| {
        let mut builder = TreeBuilder::new();
        let mut folders = vec![TreeBuilder::ROOT];
        for (parent, name, file, (alloc, logical, files), flags) in nodes {
            let kind = if file { Kind::File } else { Kind::Dir };
            let own = Usage { alloc, logical, files };
            let id = builder.add(*parent.get(&folders), Name::from_bytes(name), kind, own);
            builder.node_mut(id).flags = Flags(flags);
            if !file {
                folders.push(id);
            }
        }
        builder.finish()
    })
}

/// Whatever is accepted must be a tree that can be stored again.
fn check_decoded(file: &[u8]) -> Result<(), TestCaseError> {
    if let Ok(snapshot) = decode(file) {
        prop_assert_eq!(decode(&encode(&snapshot).unwrap()), Ok(snapshot));
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 1000, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn any_tree_round_trips(tree in any_tree(), created in any::<i64>(), duration in any::<u64>()) {
        let mut snapshot = sample();
        (snapshot.meta.created_ms, snapshot.meta.duration_ms) = (created, duration);
        snapshot.tree = tree;
        prop_assert_eq!(decode(&encode(&snapshot).unwrap()), Ok(snapshot));
    }

    #[test]
    fn any_bytes_are_survived(bytes in prop::collection::vec(any::<u8>(), 0..300)) {
        check_decoded(&bytes)?;
        check_decoded(&[b"WGRW\x01\0", &bytes[..]].concat())?;
        let file = encode(&sample()).unwrap();
        check_decoded(&with_tree(&file, 0, &bytes, bytes.len() as u64))?;
        check_decoded(&with_tree(&file, 1, &bytes, 1000))?;
    }

    /// Valid checksums around a tree or header with a few wrong bytes.
    #[test]
    fn nonsense_with_valid_checksums_is_survived(
        tree in any_tree(),
        changes in prop::collection::vec((any::<Index>(), any::<u8>()), 1..4),
        in_header: bool,
    ) {
        let file = encode(&Snapshot { tree, ..sample() }).unwrap();
        let mut plain = plain(&file);
        if in_header {
            let mut file = with_tree(&file, 0, &plain, plain.len() as u64);
            let header = PREFIX..tree_start(&file) - 4;
            for (at, byte) in changes {
                file[header.clone()][at.index(header.len())] = byte;
            }
            check_decoded(&seal(file))?;
        } else {
            for (at, byte) in changes {
                let at = at.index(plain.len());
                plain[at] = byte;
            }
            check_decoded(&with_tree(&file, 0, &plain, plain.len() as u64))?;
        }
    }
}

struct Data {
    temp: tempfile::TempDir,
    store: Store,
}

impl Data {
    fn new() -> Data {
        let temp = tempfile::tempdir().unwrap();
        let store = Store::open(Some(temp.path().join("deep/data"))).unwrap();
        Data { temp, store }
    }

    fn save(&self, root: &str, created_ms: i64) -> String {
        let snapshot = Snapshot { meta: meta(root, created_ms), tree: sample().tree };
        self.store.save(&snapshot).unwrap().id
    }

    fn ids(&self, root: &str) -> Vec<String> {
        self.store.list(Some(root)).unwrap().entries.into_iter().map(|e| e.id).collect()
    }

    fn files(&self) -> usize {
        fs::read_dir(self.store.dir()).unwrap().count()
    }
}

const NOW: i64 = 1_798_722_301_000;

#[test]
fn ids_are_short_and_sort_by_time() {
    let data = Data::new();
    let times = [NOW, NOW + 999, NOW + 1000, NOW + 86_400_000, NOW + 900_000_000_000];
    let ids = times.map(|t| data.save("/a", t));
    assert_eq!(ids[..3], ["063032701", "063032701-1", "063032702"]);
    assert!(ids.is_sorted(), "{ids:?}");
    assert_eq!(data.ids("/a"), ids);
    // Clocks can be wrong.
    for time in [i64::MIN, 0, i64::MAX] {
        assert!(data.save("/b", time).bytes().all(|b| b.is_ascii_digit() || b == b'-'));
    }
}

#[test]
fn saving_at_the_same_time_loses_nothing() {
    let data = Data::new();
    let mut ids: Vec<String> = std::thread::scope(|scope| {
        let save = |i: usize| data.save(["/a", "/b"][i % 2], NOW);
        let threads: Vec<_> = (0..16)
            .map(|i| scope.spawn(move || (0..5).map(|_| save(i)).collect::<Vec<_>>()))
            .collect();
        threads.into_iter().flat_map(|t| t.join().unwrap()).collect()
    });
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 80);
    assert_eq!((data.ids("/a").len(), data.ids("/b").len(), data.files()), (40, 40, 80));
    let listing = data.store.list(None).unwrap();
    assert!(listing.damaged.is_empty());
    assert!(listing.entries.iter().all(|e| data.store.load(e).is_ok()));
}

#[test]
fn only_old_leftovers_of_whatgrew_are_removed() {
    let data = Data::new();
    data.save("/a", NOW);
    let old = SystemTime::now() - Duration::from_secs(48 * 60 * 60);
    let put = |name: &str, time: SystemTime| {
        let file = fs::File::create(data.store.dir().join(name)).unwrap();
        file.set_modified(time).unwrap();
    };
    put("063000000.wgs.part", old);
    put("063000001-2.wgs.part", old);
    let kept =
        ["063000002.wgs.part", "movie.part", "movie.wgs.part", "63.wgs.part", "x-1.wgs.part"];
    put(kept[0], SystemTime::now());
    kept[1..].iter().for_each(|name| put(name, old));
    // An id whose partial file still exists is taken.
    put("063032702.wgs.part", SystemTime::now());
    assert_eq!(data.save("/a", NOW + 1000), "063032702-1");
    let exists = |name: &str| data.store.dir().join(name).exists();
    assert!(!exists("063000000.wgs.part") && !exists("063000001-2.wgs.part"));
    assert!(kept.iter().all(|name| exists(name)));
    assert_eq!(data.ids("/a").len(), 2);
}

#[test]
fn prune_keeps_what_it_must() {
    let data = Data::new();
    let ids: Vec<_> = (0..5).map(|i| data.save("/a", NOW + i * 1000)).collect();
    let other = data.save("/b", NOW - 1000);
    let path = |id: &str| data.store.dir().join(format!("{id}.wgs"));
    // The newest one is cut off, the oldest one has a flipped bit in its tree.
    // Both still have a valid header.
    let newest = fs::read(path(&ids[4])).unwrap();
    fs::write(path(&ids[4]), &newest[..newest.len() - 9]).unwrap();
    let mut oldest = fs::read(path(&ids[0])).unwrap();
    *oldest.iter_mut().nth_back(9).unwrap() ^= 1;
    fs::write(path(&ids[0]), oldest).unwrap();
    fs::write(path("notes"), "not a snapshot").unwrap();
    fs::create_dir(path("folder")).unwrap();

    let all = Keep { newest: Some(0), since_ms: Some(i64::MAX) };
    for dry_run in [true, false] {
        let pruned = data.store.prune("/a", all, dry_run).unwrap();
        let removed: Vec<_> = pruned.removed.iter().map(|e| &e.id).collect();
        assert_eq!((removed, pruned.kept), (vec![&ids[1], &ids[2]], 1));
        assert_eq!(path(&ids[1]).exists(), dry_run);
    }
    for id in [&ids[0], &ids[3], &ids[4], &other, "notes", "folder"] {
        assert!(path(id).exists(), "{id}");
    }
    assert!(data.store.prune("/none", all, false).unwrap().removed.is_empty());
}

#[cfg(unix)]
#[test]
fn nobody_else_can_read_snapshots() {
    use std::os::unix::fs::PermissionsExt;
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o7777;
    let set =
        |path: &Path, mode| fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    let data = Data::new();
    let dir = data.store.dir();
    let id = data.save("/a", NOW);
    assert_eq!((mode(dir), mode(&dir.join(format!("{id}.wgs")))), (0o700, 0o600));

    // An open folder with nothing else in it is closed.
    set(dir, 0o755);
    data.save("/a", NOW);
    assert_eq!(mode(dir), 0o700);

    // A shared one stays shared, the snapshot is private anyway.
    fs::write(dir.join("readme"), "").unwrap();
    set(dir, 0o755);
    let id = data.save("/a", NOW);
    assert_eq!((mode(dir), mode(&dir.join(format!("{id}.wgs")))), (0o755, 0o600));
    assert!(data.temp.path().exists());
}

#[cfg(not(unix))]
#[test]
fn a_folder_that_does_not_exist_is_empty() {
    let data = Data::new();
    assert!(data.store.list(None).unwrap().entries.is_empty());
    assert!(!Path::new(data.temp.path()).join("deep").exists());
}

/// `cargo test --release --test snapshots -- --ignored --nocapture`
#[test]
#[ignore = "only prints measurements"]
fn measure_a_million_folders() {
    let mut x = 88_172_645_463_325_252u64;
    let mut random = move |below: u64| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x % below
    };
    const WORDS: [&str; 12] = [
        "src",
        "dist",
        "node_modules",
        "cache",
        "assets",
        "lib",
        "test",
        "docs",
        "build",
        "data",
        "locales",
        "images",
    ];
    let mut b = TreeBuilder::new();
    let mut folders = vec![TreeBuilder::ROOT];
    let mut taken = HashSet::new();
    while folders.len() < 1_000_000 {
        let word = WORDS[random(12) as usize];
        let name = match random(4) {
            0 => format!("{word}-{}.{}", random(20), random(10)),
            1 => format!("{:08x}", random(1 << 32)),
            2 => format!("{word}{}", random(1000)),
            _ => word.to_owned(),
        };
        let files = random(12);
        let alloc = (0..files).map(|_| random(12) << 12).sum::<u64>();
        let own = Usage { alloc, logical: alloc.saturating_sub(files * random(4096)), files };
        let parent = folders[folders.len() - 1 - random(folders.len().min(3000) as u64) as usize];
        if !taken.insert((parent, name.clone())) {
            continue;
        }
        folders.push(b.add(parent, name.as_str().into(), Kind::Dir, own));
    }
    let snapshot = Snapshot { meta: meta("/data", NOW), tree: b.finish() };
    let start = Instant::now();
    let file = encode(&snapshot).unwrap();
    let encoded = start.elapsed();
    let start = Instant::now();
    let back = decode(&file).unwrap();
    let decoded = start.elapsed();
    assert!(back == snapshot);
    println!(
        "{} folders: {} KB, {} KB before compression, written in {encoded:?}, read in {decoded:?}",
        back.tree.nodes().len(),
        file.len() / 1000,
        plain(&file).len() / 1000,
    );
}

/// How the fixture was made: `cargo test --test snapshots -- --ignored fixture`
#[test]
#[ignore = "writes the fixture"]
fn write_the_fixture() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/v1.wgs");
    let mut file = fs::File::create_new(path).expect("a released fixture is never replaced");
    std::io::Write::write_all(&mut file, &encode(&sample()).unwrap()).unwrap();
}
