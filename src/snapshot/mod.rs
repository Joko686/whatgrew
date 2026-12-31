//! Snapshots on disk: the file format and the folder they are kept in.

mod format;
mod store;

pub use format::{Header, VERSION, decode, decode_header, encode};
pub use store::{Entry, Keep, Listing, Pruned, Store};
