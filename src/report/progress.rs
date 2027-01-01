//! Lines for `--progress json`: one object per line, for programs that show how
//! far a scan is. The other command line tools of the author use the same
//! fields, so none of them may be renamed or left out.

use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Event {
    Started,
    Step,
    Finished,
}

#[derive(Serialize)]
struct Record<'a> {
    event: Event,
    name: &'a str,
    done: u64,
    total: Option<u64>,
    message: &'a str,
}

/// One line, with its newline. `total` is `None` if it is not known in advance.
pub fn line(event: Event, name: &str, done: u64, total: Option<u64>, message: &str) -> String {
    let record = Record { event, name, done, total, message };
    let mut line = serde_json::to_string(&record).expect("plain data always serialises");
    line.push('\n');
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_object_per_line_with_every_field() {
        assert_eq!(
            line(Event::Started, "scan", 0, None, "a \"quoted\"\nname"),
            "{\"event\":\"started\",\"name\":\"scan\",\"done\":0,\"total\":null,\
             \"message\":\"a \\\"quoted\\\"\\nname\"}\n"
        );
    }
}
