//! The report for the terminal.

use std::fmt::Write;

use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::line::{Line, Tone, to_text};
use crate::diff::{Change, ChangeKind, Comparison, Scope};
use crate::model::{Meta, Name, Skipped};
use crate::since::{ago, local_time};
use crate::snapshot::Entry;
use crate::units::{count, signed_size, size};

/// Columns of a [`bar`].
pub const BAR: usize = 10;

/// Bars need a terminal at least this wide.
pub const BAR_FROM: usize = 72;

/// One line, or two if the terminal is narrow.
const NOT_REAL: [&str; 2] =
    ["Not real growth: these folders were", "readable in only one of the scans"];

#[derive(Clone, Copy, Debug)]
pub struct Style {
    pub color: bool,
    /// Columns available. Lines never get longer.
    pub width: usize,
    /// List skipped folders instead of only counting them.
    pub list_skipped: bool,
    /// Explain likely causes below their rows.
    pub hints: bool,
}

/// The answer to "what grew since then?".
pub fn comparison(c: &Comparison, now_ms: i64, style: &Style) -> String {
    let since =
        format!("since {} ({})", local_time(c.from.created_ms), ago(c.from.created_ms, now_ms));
    let mut lines = title(&c.to, &since, style);
    lines.extend(changes(c, style, true));
    to_text(&lines, style.color)
}

/// The first run has nothing to compare with, so it shows where the space is.
/// `c` compares the emptied tree with the real one, `stored` says whether later
/// runs can compare with it.
pub fn baseline(c: &Comparison, stored: bool, style: &Style) -> String {
    let note = if stored { "first snapshot" } else { "nothing to compare with" };
    let mut lines = title(&c.to, note, style);
    lines.extend(space(c, style, true));
    to_text(&lines, style.color)
}

/// Everything [`comparison`] prints below the title. With `hints` it names the
/// options that show more.
pub fn changes(c: &Comparison, style: &Style, hints: bool) -> Vec<Line> {
    let net = c.report.net();
    let headline = if net == 0 { "no change".to_owned() } else { signed_size(net) };
    let totals = format!("{} -> {}", size(c.report.before.alloc), size(c.report.after.alloc));
    let mut out = vec![
        Line::new()
            .plain("  ")
            .strong(Tone::of_change(net), headline)
            .plain(format!("   {totals}")),
    ];
    if let Some(text) = disk_line(c) {
        out.push(indented(Tone::Dim, &text, style));
    }
    out.push(Line::new());

    if c.report.changes.is_empty() {
        let hint = if hints { " Lower the limit with --min." } else { "" };
        out.push(Line::new().plain(format!("  Nothing changed enough to list.{hint}")));
    }
    rows(&mut out, &c.report.changes, style);
    if c.report.elsewhere != 0 && !c.report.changes.is_empty() {
        let text = format!("{:>11}  in smaller changes elsewhere", signed_size(c.report.elsewhere));
        out.push(Line::new().with(Tone::Dim, clip(&text, style.width)));
    }
    if !c.report.uncertain.is_empty() {
        out.push(Line::new());
        let gap = if style.width >= BAR_FROM { " " } else { "\n" };
        out.extend(NOT_REAL.join(gap).lines().map(|l| Line::new().plain("  ").plain(l)));
        rows(&mut out, &c.report.uncertain, style);
    }
    skipped(&mut out, &c.skipped, style, hints);
    out
}

/// Everything [`baseline`] prints below the title.
pub fn space(c: &Comparison, style: &Style, hints: bool) -> Vec<Line> {
    let files = c.report.after.files;
    let plural = if files == 1 { "" } else { "s" };
    let mut out = vec![
        Line::new()
            .plain("  ")
            .strong(Tone::Plain, size(c.report.after.alloc))
            .plain(format!("   in {} file{plural}", count(files))),
    ];
    if let Some(disk) = c.to.disk {
        let text = format!("{} of {} free on this disk", size(disk.free), size(disk.total));
        out.push(indented(Tone::Dim, &text, style));
    }
    out.push(Line::new());
    let largest = c.report.changes.iter().map(|c| c.delta.unsigned_abs()).max().unwrap_or(0);
    for change in &c.report.changes {
        let amount = Line::new().plain(format!("{:>11}", size(change.delta.unsigned_abs())));
        row(&mut out, change, amount, None, largest, style);
    }
    skipped(&mut out, &c.skipped, style, hints);
    out
}

fn title(meta: &Meta, note: &str, style: &Style) -> Vec<Line> {
    let root = Name::from(meta.root.as_str()).to_string();
    let room = style.width.saturating_sub(note.width() + 2);
    let strong = |room| Line::new().strong(Tone::Plain, clip(&root, room));
    if room >= 20 {
        vec![strong(room).plain("  ").with(Tone::Dim, note), Line::new()]
    } else {
        let note = Line::new().with(Tone::Dim, clip(note, style.width));
        vec![strong(style.width), note, Line::new()]
    }
}

fn indented(tone: Tone, text: &str, style: &Style) -> Line {
    Line::new().plain("  ").with(tone, clip(text, style.width.saturating_sub(2)))
}

/// Says how much of the lost disk space this folder does not account for.
fn disk_line(c: &Comparison) -> Option<String> {
    let mut text = format!("{} free on this disk", size(c.to.disk?.free));
    let free = c.free_delta()?;
    if free != 0 {
        let _ = write!(text, " ({})", signed_size(free));
        let outside = free.saturating_neg().saturating_sub(c.report.net());
        if outside.unsigned_abs() >= (free.unsigned_abs() / 10).max(1024 * 1024) {
            let _ = write!(text, ", {} outside this folder", signed_size(outside));
        }
    }
    Some(text)
}

fn rows(out: &mut Vec<Line>, changes: &[Change], style: &Style) {
    let largest = changes.iter().map(|c| c.delta.unsigned_abs()).max().unwrap_or(0);
    for change in changes {
        let amount = format!("{:>11}", signed_size(change.delta));
        let amount = Line::new().with(Tone::of_change(change.delta), amount);
        let state = match change.kind {
            // Not new, only in a new place. The size says how much moved.
            _ if change.moved_from.is_some() => size(change.after.alloc),
            ChangeKind::Appeared => "new".to_owned(),
            ChangeKind::Vanished => "gone".to_owned(),
            _ => size(change.after.alloc),
        };
        row(out, change, amount, Some(&state), largest, style);
    }
}

fn row(
    out: &mut Vec<Line>,
    change: &Change,
    amount: Line,
    state: Option<&str>,
    largest: u64,
    style: &Style,
) {
    let mut used = 11 + 2;
    let mut line = amount.plain("  ");
    if style.width >= BAR_FROM {
        let bar = bar(change.delta.unsigned_abs(), largest);
        line = line.with(Tone::of_change(change.delta), bar).plain("  ");
        used += BAR + 2;
    }
    if let Some(state) = state.filter(|_| style.width >= 50) {
        line = line.with(Tone::Dim, format!("{state:>10}")).plain("  ");
        used += 12;
    }
    let room = style.width.saturating_sub(used).max(8);
    let path = change.path.to_string();
    let mut notes = Vec::new();
    if change.scope == Scope::Rest {
        notes.push("many smaller changes".to_owned());
    }
    if let Some(from) = &change.moved_from {
        notes.push(format!("likely moved from {from}"));
    }
    if let Some(cause) = change.cause {
        notes.push(format!("likely {}", cause.label));
    }
    let notes = notes.join(", ");
    line = line.plain(clip(&path, room));
    if notes.is_empty() {
        out.push(line);
    } else if path.width() + 2 + notes.width() <= room {
        out.push(line.plain("  ").with(Tone::Dim, notes));
    } else {
        out.push(line);
        out.push(Line::new().plain(" ".repeat(used)).with(Tone::Dim, clip(&notes, room)));
    }
    if let Some(cause) = change.cause.filter(|_| style.hints) {
        for text in wrap(cause.hint, room) {
            out.push(Line::new().plain(" ".repeat(used)).with(Tone::Dim, text));
        }
    }
}

/// Breaks text between words. A word that is too long gets clipped.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split(' ') {
        match lines.last_mut() {
            Some(line) if line.width() + 1 + word.width() <= width => {
                line.push(' ');
                line.push_str(word);
            }
            _ => lines.push(clip(word, width)),
        }
    }
    lines
}

/// Always [`BAR`] columns wide, in steps of an eighth of a column.
pub fn bar(value: u64, largest: u64) -> String {
    let eighths = if value == 0 {
        0
    } else {
        let share = value as f64 / largest as f64;
        ((share * (BAR * 8) as f64).round() as usize).clamp(1, BAR * 8)
    };
    let mut text = "█".repeat(eighths / 8);
    if eighths % 8 > 0 {
        text.push(['▏', '▎', '▍', '▌', '▋', '▊', '▉'][eighths % 8 - 1]);
    }
    let pad = BAR - eighths.div_ceil(8);
    text.extend(std::iter::repeat_n(' ', pad));
    text
}

fn skipped(out: &mut Vec<Line>, skipped: &[Skipped], style: &Style, hints: bool) {
    if skipped.is_empty() {
        return;
    }
    let n = skipped.len();
    let (folders, them) = if n == 1 { ("folder is", "it") } else { ("folders are", "them") };
    let hint = if hints && !style.list_skipped {
        format!(" List {them} with --skipped.")
    } else {
        String::new()
    };
    let text = format!("{} {folders} missing from these numbers.{hint}", count(n as u64));
    out.push(Line::new());
    out.push(indented(Tone::Warn, &text, style));
    if style.list_skipped {
        for s in skipped {
            let path = clip(&s.path.to_string(), style.width.saturating_sub(21));
            out.push(Line::new().plain(format!("  {:<17}  {path}", s.flags.reason())));
        }
    }
}

/// The table for `whatgrew list`.
pub fn snapshots(entries: &[Entry], style: &Style) -> String {
    let ids = entries.iter().map(|e| e.id.width()).max().unwrap_or(0).max(2);
    let head =
        format!("{:<ids$}  {:<16}  {:>10}  {:>10}  FOLDER", "ID", "TAKEN", "TOTAL", "SNAPSHOT");
    let mut out = vec![Line::new().with(Tone::Dim, clip(&head, style.width))];
    let room = style.width.saturating_sub(ids + 44).max(8);
    for e in entries {
        let h = &e.header;
        let root = clip(&Name::from(h.meta.root.as_str()).to_string(), room);
        let taken = local_time(h.meta.created_ms);
        let (total, file) = (size(h.total.alloc), size(e.file_size));
        let line = format!("{:<ids$}  {taken:<16}  {total:>10}  {file:>10}  {root}", e.id);
        out.push(Line::new().plain(line));
    }
    to_text(&out, style.color)
}

/// Shortens text to `width` columns by cutting out the middle. The end of a
/// path says the most, so it gets the larger share.
pub fn clip(text: &str, width: usize) -> String {
    if text.width() <= width {
        return text.to_owned();
    }
    let room = width.saturating_sub(1);
    let head_room = room / 3;
    let take = |chars: &mut dyn Iterator<Item = char>, room: usize| {
        let mut used = 0;
        let mut taken = Vec::new();
        for c in chars {
            used += c.width().unwrap_or(0);
            if used > room {
                break;
            }
            taken.push(c);
        }
        taken
    };
    let head: String = take(&mut text.chars(), head_room).into_iter().collect();
    let tail = take(&mut text.chars().rev(), room - head_room);
    if width == 0 {
        return String::new();
    }
    format!("{head}…{}", tail.into_iter().rev().collect::<String>())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cause::Cause;
    use crate::diff::Report;
    use crate::model::{DiskSpace, Flags, Kind, RelPath, ScanStats, Usage};

    const GIB: u64 = 1 << 30;

    fn usage(alloc: u64) -> Usage {
        Usage { alloc, logical: alloc, files: 1 }
    }

    fn change(path: &[&str], before: u64, after: u64, kind: ChangeKind) -> Change {
        Change {
            path: RelPath(path.iter().map(|&p| p.into()).collect()),
            node: Kind::Dir,
            kind,
            scope: Scope::Whole,
            delta: after as i64 - before as i64,
            before: usage(before),
            after: usage(after),
            moved_from: None,
            cause: None,
        }
    }

    fn sample() -> Comparison {
        let meta = |created_ms, free| Meta {
            root: "/home/demo".into(),
            created_ms,
            duration_ms: 10,
            disk: Some(DiskSpace { total: 500 * GIB, free }),
            stats: ScanStats::default(),
        };
        let mut packages =
            change(&["projects", "shop", "node_modules"], 0, 2 * GIB, ChangeKind::Appeared);
        packages.cause = Some(Cause {
            label: "npm packages",
            hint: "Packages of one project, removed by `npm prune`.",
        });
        let mut cache = change(&[".cache"], GIB, 2 * GIB, ChangeKind::Grew);
        cache.scope = Scope::Rest;
        cache.delta = (GIB / 2) as i64;
        let report = Report {
            before: usage(100 * GIB),
            after: usage(102 * GIB),
            changes: vec![packages, change(&["old"], GIB, 0, ChangeKind::Vanished), cache],
            uncertain: vec![],
            elsewhere: (GIB / 2) as i64,
        };
        Comparison {
            from: meta(0, 50 * GIB),
            to: meta(3 * 86_400_000, 45 * GIB),
            report,
            skipped: vec![Skipped { path: RelPath(vec!["root".into()]), flags: Flags::DENIED }],
        }
    }

    fn plain(width: usize) -> Style {
        Style { color: false, width, list_skipped: false, hints: false }
    }

    #[test]
    fn shows_every_part() {
        let text = comparison(&sample(), 3 * 86_400_000, &plain(100));
        for part in [
            "3 days ago",
            "+2.0 GiB   100.0 GiB -> 102.0 GiB",
            "45.0 GiB free on this disk (-5.0 GiB), +3.0 GiB outside this folder",
            "likely npm packages",
            "many smaller changes",
            "gone  old",
            "+512.0 MiB  in smaller changes elsewhere",
            "1 folder is missing from these numbers",
        ] {
            assert!(text.contains(part), "{part:?} is missing in\n{text}");
        }
        assert!(!text.contains('\x1b'));
    }

    #[test]
    fn a_move_shows_its_size_and_no_growth() {
        let mut c = sample();
        let mut moved = change(&["archive", "shop"], 3 * GIB, 3 * GIB, ChangeKind::Appeared);
        moved.moved_from = Some(RelPath(vec!["work".into(), "shop".into()]));
        c.report.changes.push(moved);
        let text = comparison(&c, 0, &plain(120));
        let line = text.lines().find(|l| l.contains("archive")).unwrap();
        assert!(line.trim_start().starts_with("0 B  "), "{line}");
        assert!(line.contains("3.0 GiB") && line.contains("likely moved from work"), "{line}");
        assert!(!line.contains(['▏', '█']) && !line.contains("new"), "{line}");
    }

    #[test]
    fn fits_every_width() {
        for width in 30..140 {
            let mut style = plain(width);
            style.list_skipped = true;
            style.hints = true;
            for text in [comparison(&sample(), 0, &style), baseline(&sample(), false, &style)] {
                for line in text.lines() {
                    let fixed = ["Nothing changed", "Not real", "GiB ->", "in 1 file"];
                    if !fixed.iter().any(|f| line.contains(f)) {
                        assert!(line.width() <= width, "{width}: {line:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn hints_only_on_request() {
        let mut style = plain(80);
        assert!(!comparison(&sample(), 0, &style).contains("Packages of one"));
        style.hints = true;
        assert!(comparison(&sample(), 0, &style).contains("Packages of one"));
        assert_eq!(wrap("one two three", 7), ["one two", "three"]);
        assert_eq!(wrap("incomprehensible", 7), ["in…ible"]);
    }

    #[test]
    fn clipping() {
        assert_eq!(clip("short", 5), "short");
        assert_eq!(clip("0123456789", 7), "01…6789");
        assert_eq!(clip("漢字漢字漢字", 6), "…漢字");
        assert_eq!(clip("abc", 0), "");
        assert_eq!(clip("abc", 1), "…");
    }

    #[test]
    fn bars_are_always_ten_columns() {
        for value in [0, 1, 7, 50, 99, 100] {
            assert_eq!(bar(value, 100).width(), BAR, "{value}");
        }
        assert_eq!(bar(100, 100), "█".repeat(BAR));
        assert_eq!(bar(0, 0).trim(), "");
    }
}
