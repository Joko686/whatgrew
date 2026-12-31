//! Version 1 of the snapshot format.

use miniz_oxide::deflate::compress_to_vec;
use miniz_oxide::inflate::decompress_slice_iter_to_slice;

use super::bytes::{Reader, crc32, put, put_bytes, unzigzag, zigzag};
use super::format::{FormatError, HEADER_LIMIT, Header, START, damaged};
use crate::model::{DiskSpace, Flags, Kind, Meta, Name, Node, ScanStats, Snapshot, Tree, Usage};

/// Start of the file up to the header: magic, version, packing, header length,
/// packed length, plain length.
const PREFIX: usize = START + 2 + 4 + 8 + 8;

const STORED: u16 = 0;
const DEFLATED: u16 = 1;

/// Level 4 takes twice as long to save another 6 %.
const LEVEL: u8 = 2;

const COLUMNS: usize = 9;

/// Every node takes at least one byte in each column. The root has no name, but
/// the lengths of the columns make up for that.
const MIN_NODE: usize = COLUMNS;

/// The most bytes a name can take over from the one before it. Limits how much
/// memory a small file can ask for.
const MAX_SHARED: usize = 127;

/// The most plain bytes that `packed` bytes may expand to. Real trees stay far
/// below. A tree that does not is stored without compression.
fn expansion_limit(packed: u64) -> u64 {
    packed.saturating_mul(32).saturating_add(1024 * 1024)
}

pub fn encode(snapshot: &Snapshot, out: &mut Vec<u8>) -> Result<(), FormatError> {
    let header = encode_header(snapshot);
    if PREFIX + header.len() + 4 > HEADER_LIMIT {
        return Err(FormatError::TooLarge("the path of the scanned folder is too long"));
    }
    let plain = encode_tree(&snapshot.tree);
    let mut packed = compress_to_vec(&plain, LEVEL);
    let mut packing = DEFLATED;
    if packed.len() >= plain.len() || plain.len() as u64 > expansion_limit(packed.len() as u64) {
        packed.clone_from(&plain);
        packing = STORED;
    }

    out.reserve(PREFIX + header.len() + packed.len() + 8);
    let start = out.len() - START;
    out.extend_from_slice(&packing.to_le_bytes());
    out.extend_from_slice(&(header.len() as u32).to_le_bytes());
    out.extend_from_slice(&(packed.len() as u64).to_le_bytes());
    out.extend_from_slice(&(plain.len() as u64).to_le_bytes());
    out.extend_from_slice(&header);
    let sum = crc32(&out[start..]);
    out.extend_from_slice(&sum.to_le_bytes());
    out.extend_from_slice(&packed);
    out.extend_from_slice(&crc32(&packed).to_le_bytes());
    Ok(())
}

fn encode_header(snapshot: &Snapshot) -> Vec<u8> {
    let Snapshot { meta, tree } = snapshot;
    let mut out = Vec::new();
    put_bytes(&mut out, meta.root.as_bytes());
    put(&mut out, zigzag(meta.created_ms));
    put(&mut out, meta.duration_ms);
    put(&mut out, meta.disk.is_some().into());
    let disk = meta.disk.unwrap_or(DiskSpace { total: 0, free: 0 });
    let ScanStats { dirs, links, hardlinks, cloud_only } = meta.stats;
    let total = tree.total();
    for value in [disk.total, disk.free, dirs, links, hardlinks, cloud_only] {
        put(&mut out, value);
    }
    for value in [total.alloc, total.logical, total.files, count_skipped(tree)] {
        put(&mut out, value);
    }
    out
}

fn count_skipped(tree: &Tree) -> u64 {
    tree.nodes().iter().filter(|n| !n.flags.is_empty()).count() as u64
}

/// One column per property: equal properties next to each other compress much
/// better than nodes one after the other.
fn encode_tree(tree: &Tree) -> Vec<u8> {
    let nodes = tree.nodes();
    let mut columns: [Vec<u8>; COLUMNS] = Default::default();
    let [up, kind, shared, rest, name, blocks, odd, slack, files] = &mut columns;
    // The path to the previous node.
    let mut open: Vec<usize> = Vec::new();
    for (i, node) in nodes.iter().enumerate() {
        let mut closed = 0;
        let mut sibling: &[u8] = &[];
        while i > 0 && open.last().is_some_and(|&top| top != node.parent as usize) {
            sibling = open.pop().map_or(&[], |p| nodes[p].name.as_bytes());
            closed += 1;
        }
        open.push(i);
        put(up, closed);
        kind.push(node.kind as u8 | node.flags.0 << 1);

        let bytes = node.name.as_bytes();
        let same = bytes.iter().zip(sibling).take(MAX_SHARED).take_while(|(a, b)| a == b).count();
        put(shared, same as u64);
        put(rest, (bytes.len() - same) as u64);
        name.extend_from_slice(&bytes[same..]);

        // Most sizes are whole clusters, and most files nearly fill theirs.
        let Usage { alloc, logical, files: n } = node.own;
        put(blocks, alloc >> 12);
        put(odd, alloc & 0xFFF);
        put(slack, zigzag(alloc.wrapping_sub(logical) as i64));
        put(files, n);
    }
    let mut out = Vec::with_capacity(columns.iter().map(Vec::len).sum::<usize>() + 64);
    put(&mut out, nodes.len() as u64);
    columns.iter().for_each(|c| put(&mut out, c.len() as u64));
    columns.iter().for_each(|c| out.extend_from_slice(c));
    out
}

/// The parts of a file, with everything outside the header still unchecked.
struct Parts {
    header: Header,
    packing: u16,
    packed: u64,
    plain: u64,
    /// Where the packed tree starts.
    at: usize,
}

fn parts(bytes: &[u8]) -> Result<Parts, FormatError> {
    let mut r = Reader(bytes.get(START..).unwrap_or_default());
    let packing = u16::from_le_bytes(r.array()?);
    let len = u32::from_le_bytes(r.array()?);
    let packed = u64::from_le_bytes(r.array()?);
    let plain = u64::from_le_bytes(r.array()?);
    let end = PREFIX.saturating_add(usize::try_from(len).unwrap_or(usize::MAX));
    if end > HEADER_LIMIT - 4 {
        return damaged("header too long");
    }
    let mut header = Reader(r.take(end - PREFIX)?);
    if crc32(&bytes[..end]).to_le_bytes() != r.array()? {
        return damaged("checksum mismatch");
    }
    let header = decode_header_fields(&mut header)?;
    Ok(Parts { header, packing, packed, plain, at: end + 4 })
}

fn decode_header_fields(r: &mut Reader) -> Result<Header, FormatError> {
    let Ok(root) = String::from_utf8(r.bytes()?.to_vec()) else {
        return damaged("invalid root path");
    };
    let created_ms = unzigzag(r.int()?);
    let duration_ms = r.int()?;
    let known = match r.int()? {
        0 => false,
        1 => true,
        _ => return damaged("invalid header"),
    };
    let disk = DiskSpace { total: r.int()?, free: r.int()? };
    let stats =
        ScanStats { dirs: r.int()?, links: r.int()?, hardlinks: r.int()?, cloud_only: r.int()? };
    let total = Usage { alloc: r.int()?, logical: r.int()?, files: r.int()? };
    let skipped = r.int()?;
    r.end()?;
    let meta = Meta { root, created_ms, duration_ms, disk: known.then_some(disk), stats };
    Ok(Header { meta, total, skipped })
}

pub fn decode_header(bytes: &[u8]) -> Result<Header, FormatError> {
    parts(bytes).map(|p| p.header)
}

pub fn verify(bytes: &[u8]) -> Result<(), FormatError> {
    packed(bytes, &parts(bytes)?).map(drop)
}

/// The packed tree, after checking length and checksum.
fn packed<'a>(bytes: &'a [u8], parts: &Parts) -> Result<&'a [u8], FormatError> {
    let mut r = Reader(&bytes[parts.at..]);
    let packed = r.take(usize::try_from(parts.packed).unwrap_or(usize::MAX))?;
    let sum = r.array()?;
    r.end()?;
    if crc32(packed).to_le_bytes() != sum {
        return damaged("checksum mismatch");
    }
    Ok(packed)
}

pub fn decode(bytes: &[u8]) -> Result<Snapshot, FormatError> {
    let parts = parts(bytes)?;
    let packed = packed(bytes, &parts)?;
    let tree = match parts.packing {
        STORED if parts.plain == parts.packed => decode_tree(packed)?,
        DEFLATED if parts.plain <= expansion_limit(parts.packed) => {
            let Ok(len) = usize::try_from(parts.plain) else { return damaged("too large") };
            let mut plain = vec![0; len];
            let input = std::iter::once(packed);
            let len = decompress_slice_iter_to_slice(&mut plain, input, false, true);
            if len != Ok(plain.len()) {
                return damaged("invalid compressed data");
            }
            decode_tree(&plain)?
        }
        _ => return damaged("unknown packing"),
    };
    let Header { meta, total, skipped } = parts.header;
    if total != tree.total() || skipped != count_skipped(&tree) {
        return damaged("header and tree disagree");
    }
    Ok(Snapshot { meta, tree })
}

fn decode_tree(plain: &[u8]) -> Result<Tree, FormatError> {
    let mut r = Reader(plain);
    let count = r.int()?;
    // Checked before anything is allocated for the nodes.
    if count > (plain.len() / MIN_NODE) as u64 {
        return damaged("cut off");
    }
    let mut lengths = [0; COLUMNS];
    for len in &mut lengths {
        *len = usize::try_from(r.int()?).unwrap_or(usize::MAX);
    }
    let mut columns: [Reader; COLUMNS] = std::array::from_fn(|_| Reader(&[]));
    for (column, len) in columns.iter_mut().zip(lengths) {
        *column = Reader(r.take(len)?);
    }
    r.end()?;

    let [up, kind, shared, rest, name, blocks, odd, slack, files] = &mut columns;
    let mut nodes: Vec<Node> = Vec::with_capacity(count as usize);
    let mut open: Vec<u32> = Vec::new();
    for i in 0..count {
        let mut sibling: &[u8] = &[];
        for _ in 0..up.int()? {
            let Some(closed) = open.pop() else { return damaged("invalid parent") };
            sibling = nodes[closed as usize].name.as_bytes();
        }
        let parent = match open.last() {
            Some(&parent) => parent,
            None if i == 0 => 0,
            None => return damaged("invalid parent"),
        };
        let kind = kind.byte()?;
        let same = usize::try_from(shared.int()?).unwrap_or(usize::MAX);
        if same > MAX_SHARED {
            return damaged("invalid name");
        }
        let Some(same) = sibling.get(..same) else { return damaged("invalid name") };
        let len = usize::try_from(rest.int()?).unwrap_or(usize::MAX);
        let name = Name::from_bytes([same, name.take(len)?].concat());

        let (blocks, odd) = (blocks.int()?, odd.int()?);
        if blocks > u64::MAX >> 12 || odd > 0xFFF {
            return damaged("invalid size");
        }
        let alloc = blocks << 12 | odd;
        let logical = alloc.wrapping_sub(unzigzag(slack.int()?) as u64);
        nodes.push(Node {
            name,
            parent,
            kind: if kind & 1 == 0 { Kind::Dir } else { Kind::File },
            own: Usage { alloc, logical, files: files.int()? },
            flags: Flags(kind >> 1),
        });
        open.push(i as u32);
    }
    for column in &columns {
        column.end()?;
    }
    Tree::from_nodes(nodes).or_else(damaged)
}
