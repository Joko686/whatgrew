//! Helpers for the tests of the view.

use crate::report::Line;

pub fn plain(lines: &[Line]) -> Vec<String> {
    let text = |line: &Line| line.0.iter().map(|s| s.text.as_str()).collect::<String>();
    lines.iter().map(|line| text(line).trim_end().to_owned()).collect()
}
