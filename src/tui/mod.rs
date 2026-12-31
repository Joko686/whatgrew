//! The interactive view: a growth timeline and the changes behind it.

#[cfg(test)]
mod testing;
// Until the view uses it.
#[allow(dead_code)]
mod timeline;

use crate::diff::DiffOptions;
use crate::snapshot::Store;
use crate::{Error, Result};

/// Opens the view for the snapshots of `root` and returns when the user quits.
pub fn run(_store: &Store, _root: &str, _options: &DiffOptions) -> Result<()> {
    Err(Error::Usage("the interactive view is not available in this build".into()))
}
