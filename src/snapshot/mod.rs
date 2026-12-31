//! Snapshots on disk: the file format and the folder they are kept in.

mod bytes;
mod format;
mod store;
mod v1;

pub use format::{
    FormatError, HEADER_LIMIT, Header, VERSION, decode, decode_header, encode, verify,
};
pub use store::{Entry, Keep, Listing, Pruned, Store};
