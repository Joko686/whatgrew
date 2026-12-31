//! The snapshot file format, version 1. All integers are little-endian.
//!
//! | bytes | content                                        |
//! |-------|------------------------------------------------|
//! | 4     | magic `WGRW`                                   |
//! | 2     | format version                                 |
//! | 2     | reserved, zero                                 |
//! | 4     | header length `h`                              |
//! | 4     | payload length `p`                             |
//! | h     | header: everything a listing needs             |
//! | 4     | CRC-32 of all bytes before it                  |
//! | p     | payload: the tree                              |
//! | 4     | CRC-32 of the payload                          |

use crate::model::{DiskSpace, Flags, Kind, Meta, Name, Node, ScanStats, Snapshot, Tree, Usage};

/// The version this build writes. It reads this one and all older ones.
pub const VERSION: u16 = 1;

const MAGIC: &[u8; 4] = b"WGRW";
const PREFIX: usize = 16;

/// The part of a snapshot that can be read without decoding the tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Header {
    pub meta: Meta,
    pub total: Usage,
    /// Number of folders that are missing from the total.
    pub skipped: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FormatError {
    Damaged(String),
    TooNew(u16),
}

fn damaged<T>(reason: &str) -> Result<T, FormatError> {
    Err(FormatError::Damaged(reason.into()))
}

pub fn encode(snapshot: &Snapshot) -> Vec<u8> {
    let Snapshot { meta, tree } = snapshot;
    let mut header = Vec::new();
    put_bytes(&mut header, meta.root.as_bytes());
    header.extend_from_slice(&meta.created_ms.to_le_bytes());
    put(&mut header, meta.duration_ms);
    put(&mut header, meta.disk.is_some().into());
    let disk = meta.disk.unwrap_or(DiskSpace { total: 0, free: 0 });
    let ScanStats { dirs, links, hardlinks, cloud_only } = meta.stats;
    let total = tree.total();
    let skipped = tree.nodes().iter().filter(|n| !n.flags.is_empty()).count() as u64;
    for value in [disk.total, disk.free, dirs, links, hardlinks, cloud_only] {
        put(&mut header, value);
    }
    for value in [total.alloc, total.logical, total.files, skipped] {
        put(&mut header, value);
    }

    let mut payload = Vec::new();
    put(&mut payload, tree.nodes().len() as u64);
    for (i, node) in tree.nodes().iter().enumerate() {
        put_bytes(&mut payload, node.name.as_bytes());
        put(&mut payload, i as u64 - u64::from(node.parent));
        payload.push(node.kind as u8);
        payload.push(node.flags.0);
        put(&mut payload, node.own.alloc);
        put(&mut payload, node.own.logical);
        put(&mut payload, node.own.files);
    }

    let mut out = Vec::with_capacity(PREFIX + header.len() + payload.len() + 8);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&VERSION.to_le_bytes());
    out.extend_from_slice(&[0; 2]);
    out.extend_from_slice(&(header.len() as u32).to_le_bytes());
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(&header);
    out.extend_from_slice(&crc32(&out).to_le_bytes());
    let sum = crc32(&payload);
    out.extend_from_slice(&payload);
    out.extend_from_slice(&sum.to_le_bytes());
    out
}

/// Reads the header. `bytes` may be just the beginning of the file.
pub fn decode_header(bytes: &[u8]) -> Result<Header, FormatError> {
    split(bytes).map(|(header, _)| header)
}

pub fn decode(bytes: &[u8]) -> Result<Snapshot, FormatError> {
    let (header, rest) = split(bytes)?;
    let len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    if rest.len() != len.saturating_add(4) {
        return damaged("wrong length");
    }
    let (payload, sum) = rest.split_at(len);
    if crc32(payload).to_le_bytes() != sum {
        return damaged("checksum mismatch");
    }
    let mut r = Reader(payload);
    let count = r.int()?;
    let mut nodes = Vec::new();
    for i in 0..count {
        let name = Name::from_bytes(r.bytes()?);
        let Some(parent) = i.checked_sub(r.int()?) else {
            return damaged("invalid parent");
        };
        let kind = match r.byte()? {
            0 => Kind::Dir,
            1 => Kind::File,
            _ => return damaged("unknown node kind"),
        };
        let flags = Flags(r.byte()?);
        let own = Usage { alloc: r.int()?, logical: r.int()?, files: r.int()? };
        nodes.push(Node { name, parent: parent as u32, kind, own, flags });
    }
    if !r.0.is_empty() {
        return damaged("trailing data");
    }
    match Tree::from_nodes(nodes) {
        Ok(tree) => Ok(Snapshot { meta: header.meta, tree }),
        Err(reason) => damaged(reason),
    }
}

/// Checks prefix and header. Returns the header and the bytes after it.
fn split(bytes: &[u8]) -> Result<(Header, &[u8]), FormatError> {
    if bytes.len() < PREFIX || &bytes[..4] != MAGIC {
        return damaged("not a whatgrew snapshot");
    }
    let version = u16::from_le_bytes([bytes[4], bytes[5]]);
    if version > VERSION {
        return Err(FormatError::TooNew(version));
    }
    if version == 0 {
        return damaged("unknown format version");
    }
    let len = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
    let end = PREFIX.saturating_add(len);
    let Some(sum) = bytes.get(end..end.saturating_add(4)) else {
        return damaged("cut off");
    };
    if crc32(&bytes[..end]).to_le_bytes() != sum {
        return damaged("checksum mismatch");
    }
    let mut r = Reader(&bytes[PREFIX..end]);
    let Ok(root) = String::from_utf8(r.bytes()?.to_vec()) else {
        return damaged("invalid root path");
    };
    let created_ms = i64::from_le_bytes(r.take(8)?.try_into().unwrap());
    let duration_ms = r.int()?;
    let known = r.int()? == 1;
    let disk = DiskSpace { total: r.int()?, free: r.int()? };
    let stats =
        ScanStats { dirs: r.int()?, links: r.int()?, hardlinks: r.int()?, cloud_only: r.int()? };
    let total = Usage { alloc: r.int()?, logical: r.int()?, files: r.int()? };
    let skipped = r.int()?;
    let meta = Meta { root, created_ms, duration_ms, disk: known.then_some(disk), stats };
    Ok((Header { meta, total, skipped }, &bytes[end + 4..]))
}

/// LEB128: seven bits per byte, lowest first.
fn put(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        out.push(value as u8 | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

fn put_bytes(out: &mut Vec<u8>, bytes: &[u8]) {
    put(out, bytes.len() as u64);
    out.extend_from_slice(bytes);
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], FormatError> {
        if n > self.0.len() {
            return damaged("cut off");
        }
        let (head, tail) = self.0.split_at(n);
        self.0 = tail;
        Ok(head)
    }

    fn byte(&mut self) -> Result<u8, FormatError> {
        self.take(1).map(|b| b[0])
    }

    fn int(&mut self) -> Result<u64, FormatError> {
        let mut value = 0u64;
        for shift in (0..64).step_by(7) {
            let byte = self.byte()?;
            let bits = u64::from(byte & 0x7F);
            if shift == 63 && bits > 1 {
                break;
            }
            value |= bits << shift;
            if byte < 0x80 {
                return Ok(value);
            }
        }
        damaged("number too large")
    }

    fn bytes(&mut self) -> Result<&'a [u8], FormatError> {
        let len = self.int()?;
        self.take(usize::try_from(len).unwrap_or(usize::MAX))
    }
}

/// CRC-32 as used by zip and gzip.
fn crc32(bytes: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut table = [0u32; 256];
        let mut i = 0;
        while i < 256 {
            let mut c = i as u32;
            let mut bit = 0;
            while bit < 8 {
                c = if c & 1 == 1 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
                bit += 1;
            }
            table[i] = c;
            i += 1;
        }
        table
    };
    !bytes.iter().fold(!0, |c, &b| TABLE[usize::from(c as u8 ^ b)] ^ (c >> 8))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::TreeBuilder;

    fn sample() -> Snapshot {
        let mut b = TreeBuilder::new();
        let usage = |n| Usage { alloc: n, logical: n / 2, files: 3 };
        let a = b.add(0, "a".into(), Kind::Dir, usage(300));
        b.add(a, Name::from_bytes(*b"\xff\xfe"), Kind::File, usage(u64::MAX / 4));
        let locked = b.add(0, "locked".into(), Kind::Dir, usage(0));
        b.node_mut(locked).flags = Flags::DENIED;
        let meta = Meta {
            root: "/data/ü".into(),
            created_ms: -5,
            duration_ms: 1234,
            disk: Some(DiskSpace { total: 1 << 40, free: 7 }),
            stats: ScanStats { dirs: 3, links: 1, hardlinks: 2, cloud_only: 4 },
        };
        Snapshot { meta, tree: b.finish() }
    }

    #[test]
    fn round_trip() {
        let snapshot = sample();
        let bytes = encode(&snapshot);
        assert_eq!(decode(&bytes).unwrap(), snapshot);
        let header = decode_header(&bytes).unwrap();
        assert_eq!(header.meta, snapshot.meta);
        assert_eq!(header.total, snapshot.tree.total());
        assert_eq!(header.skipped, 1);
    }

    #[test]
    fn crc_matches_the_published_check_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn every_truncation_and_bit_flip_is_noticed() {
        let bytes = encode(&sample());
        for len in 0..bytes.len() {
            assert!(decode(&bytes[..len]).is_err(), "cut at {len}");
        }
        for i in 0..bytes.len() * 8 {
            let mut bad = bytes.clone();
            bad[i / 8] ^= 1 << (i % 8);
            assert!(decode(&bad).is_err(), "bit {i}");
        }
    }

    #[test]
    fn newer_versions_are_named() {
        let mut bytes = encode(&sample());
        bytes[4] = 9;
        assert_eq!(decode(&bytes), Err(FormatError::TooNew(9)));
    }
}
