//! Prints a [`crate::diff::Comparison`], for people or as JSON.

mod json;
mod line;
mod text;

pub use json::{comparison as json, snapshots as snapshots_json};
pub use line::{Line, Span, Tone};
pub use text::{
    BAR, BAR_FROM, Style, bar, baseline, changes, clip, comparison as text, snapshots, space,
};
