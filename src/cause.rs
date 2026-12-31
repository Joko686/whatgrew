//! Guesses which program is behind a change, from well-known paths.

use crate::model::{Kind, RelPath};

/// A guess. Every output must present it as one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cause {
    /// Short name such as `npm packages`, for the report column.
    pub label: &'static str,
    /// One sentence on what the folder is and how its owner cleans it up.
    /// Never tells the user to delete something by hand.
    pub hint: &'static str,
}

/// Looks at the full path: `root` is the absolute scan root, `path` the
/// changed entry below it.
pub fn guess(_root: &str, _path: &RelPath, _kind: Kind) -> Option<Cause> {
    None
}
