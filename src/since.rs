//! Finds the snapshot that `--since` means.

use jiff::civil::{Date, DateTime};
use jiff::tz::TimeZone;
use jiff::{Span, Timestamp, ToSpan, ZonedDateTime};

use crate::snapshot::Entry;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Since {
    /// The most recent snapshot.
    Last,
    /// The oldest snapshot.
    First,
    /// The newest snapshot that is at least this old.
    Before(i64),
    /// A snapshot id, or the unambiguous end or beginning of one.
    Id(String),
}

/// Reads `last`, `first`, `7d`, `2026-12-01`, `2026-12-01T18:30` or an id.
pub fn parse(text: &str, now: &ZonedDateTime) -> Result<Since, String> {
    let text = text.trim();
    match text {
        "last" => return Ok(Since::Last),
        "first" => return Ok(Since::First),
        "" => return Err("empty value".into()),
        _ => {}
    }
    if let Some(span) = age(text) {
        let time = now.checked_sub(span).map_err(|_| format!("'{text}' is too long ago"))?;
        return Ok(Since::Before(time.timestamp().as_millisecond()));
    }
    let local = |t: DateTime| {
        let zoned = t.to_zoned_datetime(now.time_zone().clone());
        zoned.map(|z| Since::Before(z.timestamp().as_millisecond())).map_err(|e| e.to_string())
    };
    if let Ok(time) = text.parse::<Timestamp>() {
        return Ok(Since::Before(time.as_millisecond()));
    }
    if text.len() > 10
        && let Ok(time) = text.parse::<DateTime>()
    {
        return local(time);
    }
    // "Since Monday" includes Monday, so a bare date is its first moment.
    if let Ok(date) = text.parse::<Date>() {
        return local(date.at(0, 0, 0, 0));
    }
    if text.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
        return Ok(Since::Id(text.to_ascii_lowercase()));
    }
    Err(format!("'{text}' is not a time, try 7d, 2026-12-01, first or an id from 'whatgrew list'"))
}

/// `30m`, `12h`, `7d`, `2w`
fn age(text: &str) -> Option<Span> {
    let unit = text.chars().last()?;
    let number: i64 = text[..text.len() - unit.len_utf8()].trim().parse().ok()?;
    if !(0..=100_000).contains(&number) {
        return None;
    }
    match unit {
        'm' => Some(number.minutes()),
        'h' => Some(number.hours()),
        'd' => Some(number.days()),
        'w' => Some(number.weeks()),
        _ => None,
    }
}

/// Picks from `entries`, which are sorted oldest first. If all snapshots are
/// younger than asked for, the oldest is the closest answer.
pub fn find<'a>(entries: &'a [Entry], since: &Since) -> Result<&'a Entry, String> {
    let none = || "no snapshot of this folder yet".to_owned();
    match since {
        Since::Last => entries.last().ok_or_else(none),
        Since::First => entries.first().ok_or_else(none),
        Since::Before(time) => {
            let newer = entries.partition_point(|e| e.header.meta.created_ms <= *time);
            entries.get(newer.saturating_sub(1)).ok_or_else(none)
        }
        Since::Id(id) => {
            let exact = entries.iter().find(|e| e.id == *id);
            let mut similar = entries.iter().filter(|e| e.id.starts_with(id) || e.id.ends_with(id));
            match (exact, similar.next(), similar.next()) {
                (Some(entry), ..) | (None, Some(entry), None) => Ok(entry),
                (None, None, _) => Err(format!("no snapshot of this folder has the id '{id}'")),
                (None, Some(_), Some(_)) => Err(format!("the id '{id}' fits several snapshots")),
            }
        }
    }
}

/// `just now`, `5 minutes ago`, `3 days ago`
pub fn ago(then_ms: i64, now_ms: i64) -> String {
    let seconds = now_ms.saturating_sub(then_ms) / 1000;
    let (n, unit) = match seconds {
        ..60 => return "just now".into(),
        60..3600 => (seconds / 60, "minute"),
        3600..86_400 => (seconds / 3600, "hour"),
        86_400..1_209_600 => (seconds / 86_400, "day"),
        1_209_600..5_184_000 => (seconds / 604_800, "week"),
        _ => (seconds / 2_592_000, "month"),
    };
    format!("{n} {unit}{} ago", if n == 1 { "" } else { "s" })
}

/// `2026-12-31 14:05` in local time.
pub fn local_time(ms: i64) -> String {
    match Timestamp::from_millisecond(ms) {
        Ok(time) => {
            time.to_zoned_datetime(TimeZone::system()).strftime("%Y-%m-%d %H:%M").to_string()
        }
        Err(_) => "unknown time".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Meta, ScanStats, Usage};
    use crate::snapshot::Header;

    fn now() -> ZonedDateTime {
        "2026-12-31T12:00:00+01:00[Europe/Vienna]".parse().unwrap()
    }

    fn at(text: &str) -> i64 {
        text.parse::<Timestamp>().unwrap().as_millisecond()
    }

    fn entry(id: &str, time: &str) -> Entry {
        let meta = Meta {
            root: "/data".into(),
            created_ms: at(time),
            duration_ms: 0,
            disk: None,
            stats: ScanStats::default(),
        };
        let header = Header { meta, total: Usage::default(), skipped: 0 };
        Entry { id: id.into(), path: id.into(), file_size: 0, header }
    }

    #[test]
    fn parses_every_form() {
        let cases = [
            ("last", Since::Last),
            ("first", Since::First),
            ("7d", Since::Before(at("2026-12-24T11:00:00Z"))),
            ("90m", Since::Before(at("2026-12-31T09:30:00Z"))),
            ("2026-12-01", Since::Before(at("2026-11-30T23:00:00Z"))),
            ("2026-07-01T10:00", Since::Before(at("2026-07-01T08:00:00Z"))),
            ("2026-12-01T00:00:00Z", Since::Before(at("2026-12-01T00:00:00Z"))),
            ("BEEF-12", Since::Id("beef-12".into())),
        ];
        for (text, expected) in cases {
            assert_eq!(parse(text, &now()), Ok(expected), "{text}");
        }
        for bad in ["", "yesterday-ish", "7y", "9999999999w", "ü"] {
            assert!(parse(bad, &now()).is_err(), "{bad}");
        }
    }

    #[test]
    fn finds_the_newest_that_is_old_enough() {
        let entries = [
            entry("ab-1", "2026-12-01T00:00:00Z"),
            entry("ab-2", "2026-12-10T00:00:00Z"),
            entry("ab-3", "2026-12-20T00:00:00Z"),
        ];
        let id = |since| find(&entries, &since).map(|e| e.id.as_str());
        assert_eq!(id(Since::Last), Ok("ab-3"));
        assert_eq!(id(Since::First), Ok("ab-1"));
        assert_eq!(id(Since::Before(at("2026-12-15T00:00:00Z"))), Ok("ab-2"));
        assert_eq!(id(Since::Before(at("2026-12-10T00:00:00Z"))), Ok("ab-2"));
        assert_eq!(id(Since::Before(at("2020-01-01T00:00:00Z"))), Ok("ab-1"));
        assert_eq!(id(Since::Id("2".into())), Ok("ab-2"));
        assert!(id(Since::Id("ab".into())).is_err());
        assert!(id(Since::Id("ff".into())).is_err());
        assert!(find(&[], &Since::Last).is_err());
    }

    #[test]
    fn ages() {
        let day = 86_400_000;
        assert_eq!(ago(0, 59_000), "just now");
        assert_eq!(ago(5000, 0), "just now");
        assert_eq!(ago(0, 60_000), "1 minute ago");
        assert_eq!(ago(0, 3 * day), "3 days ago");
        assert_eq!(ago(0, 14 * day), "2 weeks ago");
        assert_eq!(ago(0, 90 * day), "3 months ago");
    }
}
