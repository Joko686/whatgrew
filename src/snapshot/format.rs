//! The snapshot file format. `docs/snapshot-format.md` describes the bytes.
//!
//! All versions start with the magic and the version number. What follows
//! belongs to the module of that version. A released version never changes:
//! a new one gets a new module, and the old one stays to read old files.

use super::v1;
use crate::model::{Meta, Snapshot, Usage};

/// The version this build writes. It reads this one and all older ones.
pub const VERSION: u16 = 1;

/// The header always ends within this many bytes from the start of the file.
pub const HEADER_LIMIT: usize = 64 * 1024;

const MAGIC: &[u8; 4] = b"WGRW";

/// Magic and version.
pub(super) const START: usize = 6;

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
    /// Not a snapshot, or not what was written.
    Damaged(String),
    /// Written by a newer whatgrew.
    TooNew(u16),
    /// The format has no room for this.
    TooLarge(&'static str),
}

pub(super) fn damaged<T>(reason: &str) -> Result<T, FormatError> {
    Err(FormatError::Damaged(reason.into()))
}

pub fn encode(snapshot: &Snapshot) -> Result<Vec<u8>, FormatError> {
    let mut out = Vec::new();
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&VERSION.to_le_bytes());
    v1::encode(snapshot, &mut out)?;
    Ok(out)
}

/// Reads the header. `bytes` may be just the first [`HEADER_LIMIT`] bytes.
pub fn decode_header(bytes: &[u8]) -> Result<Header, FormatError> {
    match version(bytes)? {
        1 => v1::decode_header(bytes),
        _ => damaged("unknown format version"),
    }
}

/// Checks that the file is complete and unchanged, without decoding the tree.
pub fn verify(bytes: &[u8]) -> Result<(), FormatError> {
    match version(bytes)? {
        1 => v1::verify(bytes),
        _ => damaged("unknown format version"),
    }
}

pub fn decode(bytes: &[u8]) -> Result<Snapshot, FormatError> {
    match version(bytes)? {
        1 => v1::decode(bytes),
        _ => damaged("unknown format version"),
    }
}

fn version(bytes: &[u8]) -> Result<u16, FormatError> {
    let Some(&[low, high, ..]) = bytes.strip_prefix(MAGIC) else {
        return damaged("not a whatgrew snapshot");
    };
    match u16::from_le_bytes([low, high]) {
        newer if newer > VERSION => Err(FormatError::TooNew(newer)),
        known => Ok(known),
    }
}
