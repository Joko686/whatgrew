//! Guesses which program is behind a change, from well-known paths.
//!
//! Only the path is looked at, never the machine whatgrew runs on: a snapshot
//! may come from another system.

mod apps;
mod developer;
mod system;
mod virtual_machines;

use crate::model::{Kind, Name, RelPath};

/// A guess. Every output must present it as one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cause {
    /// Short name such as `npm packages`, for the report column.
    pub label: &'static str,
    /// One sentence on what the folder is and how its owner cleans it up.
    /// Never tells the user to delete something by hand.
    pub hint: &'static str,
}

const fn cause(label: &'static str, hint: &'static str) -> Cause {
    Cause { label, hint }
}

/// One well-known place.
struct Rule {
    /// Whole components separated by `/`, compared ignoring ASCII case. `*`
    /// stands for any one component, `*.ext` and `name*` for the end or the
    /// start of one. A leading `/` ties the pattern to the top of a Unix file
    /// system, a leading `*:` to the top of a Windows drive.
    pattern: &'static str,
    /// The last component must be a file, not a folder.
    file: bool,
    cause: Cause,
    /// A path that this rule, and no more specific one, is meant for.
    #[cfg_attr(not(test), allow(dead_code))]
    example: &'static str,
}

const fn folder(pattern: &'static str, cause: Cause, example: &'static str) -> Rule {
    Rule { pattern, file: false, cause, example }
}

const fn file(pattern: &'static str, cause: Cause, example: &'static str) -> Rule {
    Rule { pattern, file: true, cause, example }
}

const TABLES: &[&[Rule]] = &[developer::RULES, virtual_machines::RULES, system::RULES, apps::RULES];

/// How specific a match is. The greater one wins: first the deeper end, then
/// the longer pattern, then the one with fewer wildcards.
type Specificity = (usize, usize, usize);

impl Rule {
    fn matches(&self, path: &[&[u8]], kind: Kind) -> Option<Specificity> {
        let anchored = self.pattern.starts_with('/');
        let parts = self.pattern.trim_start_matches('/').split('/');
        let len = parts.clone().count();
        let last_start = path.len().checked_sub(len)?;
        let start = (0..=if anchored { 0 } else { last_start }).rev().find(|&start| {
            parts.clone().zip(&path[start..]).all(|(part, name)| part_matches(part, name))
        })?;
        let end = start + len;
        let ends_here = end == path.len();
        let right_kind = if self.file {
            ends_here && kind == Kind::File
        } else {
            !ends_here || kind == Kind::Dir
        };
        let literal = parts.filter(|part| !part.contains('*')).count();
        right_kind.then_some((end, len, literal))
    }
}

fn part_matches(part: &str, name: &[u8]) -> bool {
    let part = part.as_bytes();
    if let Some(suffix) = part.strip_prefix(b"*") {
        name.len() >= suffix.len() && name[name.len() - suffix.len()..].eq_ignore_ascii_case(suffix)
    } else if let Some(prefix) = part.strip_suffix(b"*") {
        name.len() >= prefix.len() && name[..prefix.len()].eq_ignore_ascii_case(prefix)
    } else {
        name.eq_ignore_ascii_case(part)
    }
}

fn components<'a>(root: &'a str, path: &'a RelPath) -> Vec<&'a [u8]> {
    // Either separator, whatever system this runs on.
    let above = root.split(['/', '\\']).filter(|part| !part.is_empty()).map(str::as_bytes);
    above.chain(path.0.iter().map(Name::as_bytes)).collect()
}

/// Looks at the full path: `root` is the absolute scan root, `path` the
/// changed entry below it.
///
/// A match that ends within `root` is no guess. It would be the same for every
/// row, about a folder that the user chose to scan.
pub fn guess(root: &str, path: &RelPath, kind: Kind) -> Option<Cause> {
    let full = components(root, path);
    TABLES
        .iter()
        .flat_map(|table| table.iter())
        .filter_map(|rule| Some((rule.matches(&full, kind)?, rule.cause)))
        .filter(|&((end, ..), _)| end > full.len() - path.0.len())
        .max_by_key(|&(specificity, _)| specificity)
        .map(|(_, cause)| cause)
}

#[cfg(test)]
mod tests;
