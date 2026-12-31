//! Prints a [`crate::diff::Comparison`], for people or as JSON.

mod json;
mod text;

pub use json::{comparison as json, snapshots as snapshots_json};
pub use text::{Style, baseline, clip, comparison as text, snapshots};
