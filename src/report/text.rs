//! The report for the terminal.

use std::fmt::Write;

use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::diff::{Change, ChangeKind, Comparison, Scope};
use crate::model::{Meta, Name, Skipped};
use crate::since::{ago, local_time};
use crate::snapshot::Entry;
use crate::units::{count, signed_size, size};

const BAR: usize = 10;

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

#[derive(Clone, Copy)]
enum Paint {
    Bold,
    Dim,
    More,
    Less,
    Warn,
}

impl Style {
    fn paint(&self, paint: Paint, text: &str) -> String {
        if !self.color || text.is_empty() {
            return text.to_owned();
        }
        // Only the 16 theme colours, so the user's own palette applies.
        let code = match paint {
            Paint::Bold => "1",
            Paint::Dim => "2",
            Paint::More => "31",
            Paint::Less => "32",
            Paint::Warn => "33",
        };
        format!("\x1b[{code}m{text}\x1b[0m")
    }

    fn signed(&self, delta: i64, text: &str) -> String {
        match delta {
            0 => text.to_owned(),
            1.. => self.paint(Paint::More, text),
            _ => self.paint(Paint::Less, text),
        }
    }
}

/// The answer to "what grew since then?".
pub fn comparison(c: &Comparison, now_ms: i64, style: &Style) -> String {
    let mut out = String::new();
    let since =
        format!("since {} ({})", local_time(c.from.created_ms), ago(c.from.created_ms, now_ms));
    title(&mut out, &c.to, &since, style);

    let net = c.report.net();
    let headline = if net == 0 { "no change".to_owned() } else { signed_size(net) };
    let headline = style.paint(Paint::Bold, &style.signed(net, &headline));
    let totals = format!("{} -> {}", size(c.report.before.alloc), size(c.report.after.alloc));
    let _ = writeln!(out, "  {headline}   {totals}");
    if let Some(line) = disk_line(c) {
        let _ = writeln!(
            out,
            "  {}",
            style.paint(Paint::Dim, &clip(&line, style.width.saturating_sub(2)))
        );
    }
    out.push('\n');

    if c.report.changes.is_empty() {
        out.push_str("  Nothing changed enough to list. Lower the limit with --min.\n");
    }
    rows(&mut out, &c.report.changes, style);
    if c.report.elsewhere != 0 && !c.report.changes.is_empty() {
        let text = format!("{:>11}  in smaller changes elsewhere", signed_size(c.report.elsewhere));
        let _ = writeln!(out, "{}", style.paint(Paint::Dim, &clip(&text, style.width)));
    }
    if !c.report.uncertain.is_empty() {
        out.push_str("\n  Not real growth: these folders were readable in only one of the scans\n");
        rows(&mut out, &c.report.uncertain, style);
    }
    skipped(&mut out, &c.skipped, style);
    out
}

/// The first run has nothing to compare with, so it shows where the space is.
/// `c` compares the emptied tree with the real one.
pub fn baseline(c: &Comparison, style: &Style) -> String {
    let mut out = String::new();
    title(&mut out, &c.to, "first snapshot", style);
    let total = style.paint(Paint::Bold, &size(c.report.after.alloc));
    let files = c.report.after.files;
    let plural = if files == 1 { "" } else { "s" };
    let _ = writeln!(out, "  {total}   in {} file{plural}", count(files));
    if let Some(disk) = c.to.disk {
        let line = format!("{} of {} free on this disk", size(disk.free), size(disk.total));
        let line = clip(&line, style.width.saturating_sub(2));
        let _ = writeln!(out, "  {}", style.paint(Paint::Dim, &line));
    }
    out.push('\n');
    let largest = c.report.changes.iter().map(|c| c.delta.unsigned_abs()).max().unwrap_or(0);
    for change in &c.report.changes {
        let amount = format!("{:>11}", size(change.delta.unsigned_abs()));
        line(&mut out, change, &amount, None, largest, style);
    }
    skipped(&mut out, &c.skipped, style);
    out
}

fn title(out: &mut String, meta: &Meta, note: &str, style: &Style) {
    let root = Name::from(meta.root.as_str()).to_string();
    let room = style.width.saturating_sub(note.width() + 2);
    if room >= 20 {
        let root = clip(&root, room);
        let _ =
            writeln!(out, "{}  {}", style.paint(Paint::Bold, &root), style.paint(Paint::Dim, note));
    } else {
        let _ = writeln!(out, "{}", style.paint(Paint::Bold, &clip(&root, style.width)));
        let _ = writeln!(out, "{}", style.paint(Paint::Dim, &clip(note, style.width)));
    }
    out.push('\n');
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

fn rows(out: &mut String, changes: &[Change], style: &Style) {
    let largest = changes.iter().map(|c| c.delta.unsigned_abs()).max().unwrap_or(0);
    for change in changes {
        let amount = style.signed(change.delta, &format!("{:>11}", signed_size(change.delta)));
        let state = match change.kind {
            // Not new, only in a new place. The size says how much moved.
            _ if change.moved_from.is_some() => size(change.after.alloc),
            ChangeKind::Appeared => "new".to_owned(),
            ChangeKind::Vanished => "gone".to_owned(),
            _ => size(change.after.alloc),
        };
        line(out, change, &amount, Some(&state), largest, style);
    }
}

fn line(
    out: &mut String,
    change: &Change,
    amount: &str,
    state: Option<&str>,
    largest: u64,
    style: &Style,
) {
    let mut used = 11 + 2;
    let mut text = format!("{amount}  ");
    if style.width >= 72 {
        text.push_str(&style.signed(change.delta, &bar(change.delta.unsigned_abs(), largest)));
        text.push_str("  ");
        used += BAR + 2;
    }
    if let Some(state) = state.filter(|_| style.width >= 50) {
        text.push_str(&style.paint(Paint::Dim, &format!("{state:>10}")));
        text.push_str("  ");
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
    if notes.is_empty() || path.width() + 2 + notes.width() <= room {
        let gap = if notes.is_empty() { "" } else { "  " };
        let _ =
            writeln!(out, "{text}{}{gap}{}", clip(&path, room), style.paint(Paint::Dim, &notes));
    } else {
        let _ = writeln!(out, "{text}{}", clip(&path, room));
        let _ = writeln!(out, "{:used$}{}", "", style.paint(Paint::Dim, &clip(&notes, room)));
    }
    if let Some(cause) = change.cause.filter(|_| style.hints) {
        for text in wrap(cause.hint, room) {
            let _ = writeln!(out, "{:used$}{}", "", style.paint(Paint::Dim, &text));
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

/// Always ten columns wide, in steps of an eighth of a column.
fn bar(value: u64, largest: u64) -> String {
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

fn skipped(out: &mut String, skipped: &[Skipped], style: &Style) {
    if skipped.is_empty() {
        return;
    }
    let n = skipped.len();
    let (folders, them) = if n == 1 { ("folder is", "it") } else { ("folders are", "them") };
    let hint =
        if style.list_skipped { String::new() } else { format!(" List {them} with --skipped.") };
    let text = format!("{} {folders} missing from these numbers.{hint}", count(n as u64));
    let _ = writeln!(
        out,
        "\n  {}",
        style.paint(Paint::Warn, &clip(&text, style.width.saturating_sub(2)))
    );
    if style.list_skipped {
        for s in skipped {
            let path = clip(&s.path.to_string(), style.width.saturating_sub(21));
            let _ = writeln!(out, "  {:<17}  {path}", s.flags.reason());
        }
    }
}

/// The table for `whatgrew list`.
pub fn snapshots(entries: &[Entry], style: &Style) -> String {
    let mut out = String::new();
    let ids = entries.iter().map(|e| e.id.width()).max().unwrap_or(0).max(2);
    let head =
        format!("{:<ids$}  {:<16}  {:>10}  {:>10}  FOLDER", "ID", "TAKEN", "TOTAL", "SNAPSHOT");
    let _ = writeln!(out, "{}", style.paint(Paint::Dim, &clip(&head, style.width)));
    let room = style.width.saturating_sub(ids + 44).max(8);
    for e in entries {
        let h = &e.header;
        let root = clip(&Name::from(h.meta.root.as_str()).to_string(), room);
        let taken = local_time(h.meta.created_ms);
        let total = size(h.total.alloc);
        let _ = writeln!(
            out,
            "{:<ids$}  {taken:<16}  {total:>10}  {:>10}  {root}",
            e.id,
            size(e.file_size)
        );
    }
    out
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
            for text in [comparison(&sample(), 0, &style), baseline(&sample(), &style)] {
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
