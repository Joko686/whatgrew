//! The JSON output. Fields are only ever added within one `schema` number.

use serde::Serialize;

use crate::diff::{Change, ChangeKind, Comparison, Scope};
use crate::model::{Kind, Meta, Usage};
use crate::snapshot::Entry;

const SCHEMA: u32 = 1;

#[derive(Serialize)]
struct Document<'a> {
    schema: u32,
    root: &'a str,
    from: Scan,
    to: Scan,
    net_bytes: i64,
    changes: Vec<Row>,
    uncertain: Vec<Row>,
    elsewhere_bytes: i64,
    complete: bool,
    skipped: Vec<SkippedRow>,
}

#[derive(Serialize)]
struct Scan {
    created: String,
    allocated_bytes: u64,
    logical_bytes: u64,
    files: u64,
    disk_free_bytes: Option<u64>,
    disk_total_bytes: Option<u64>,
}

#[derive(Serialize)]
struct Row {
    path: String,
    node: &'static str,
    change: &'static str,
    scope: &'static str,
    delta_bytes: i64,
    before_bytes: u64,
    after_bytes: u64,
    before_files: u64,
    after_files: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    likely_moved_from: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    likely_cause: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    likely_cause_hint: Option<&'static str>,
}

#[derive(Serialize)]
struct SkippedRow {
    path: String,
    reason: &'static str,
}

/// One document about one comparison.
pub fn comparison(c: &Comparison) -> String {
    let root = &c.to.root;
    let rows = |changes: &[Change]| changes.iter().map(|c| row(root, c)).collect();
    let skipped = c.skipped.iter();
    pretty(&Document {
        schema: SCHEMA,
        root,
        from: scan(&c.from, c.report.before),
        to: scan(&c.to, c.report.after),
        net_bytes: c.report.net(),
        changes: rows(&c.report.changes),
        uncertain: rows(&c.report.uncertain),
        elsewhere_bytes: c.report.elsewhere,
        complete: c.skipped.is_empty(),
        skipped: skipped
            .map(|s| SkippedRow { path: s.path.below(root), reason: s.flags.reason() })
            .collect(),
    })
}

#[derive(Serialize)]
struct SnapshotRow<'a> {
    id: &'a str,
    root: &'a str,
    #[serde(flatten)]
    scan: Scan,
    skipped_folders: u64,
    snapshot_bytes: u64,
}

/// An array with one object per stored snapshot.
pub fn snapshots(entries: &[Entry]) -> String {
    let rows = entries.iter().map(|e| SnapshotRow {
        id: &e.id,
        root: &e.header.meta.root,
        scan: scan(&e.header.meta, e.header.total),
        skipped_folders: e.header.skipped,
        snapshot_bytes: e.file_size,
    });
    pretty(&rows.collect::<Vec<_>>())
}

fn pretty(value: &impl Serialize) -> String {
    let mut text = serde_json::to_string_pretty(value).expect("plain data always serialises");
    text.push('\n');
    text
}

fn scan(meta: &Meta, usage: Usage) -> Scan {
    let created = jiff::Timestamp::from_millisecond(meta.created_ms).unwrap_or_default();
    Scan {
        created: created.to_string(),
        allocated_bytes: usage.alloc,
        logical_bytes: usage.logical,
        files: usage.files,
        disk_free_bytes: meta.disk.map(|d| d.free),
        disk_total_bytes: meta.disk.map(|d| d.total),
    }
}

fn row(root: &str, c: &Change) -> Row {
    Row {
        path: c.path.below(root),
        node: match c.node {
            Kind::Dir => "folder",
            Kind::File => "file",
        },
        change: match c.kind {
            ChangeKind::Grew => "grew",
            ChangeKind::Shrank => "shrank",
            ChangeKind::Appeared => "appeared",
            ChangeKind::Vanished => "vanished",
        },
        scope: match c.scope {
            Scope::Whole => "whole",
            Scope::Rest => "rest",
        },
        delta_bytes: c.delta,
        before_bytes: c.before.alloc,
        after_bytes: c.after.alloc,
        before_files: c.before.files,
        after_files: c.after.files,
        likely_moved_from: c.moved_from.as_ref().map(|p| p.below(root)),
        likely_cause: c.cause.map(|c| c.label),
        likely_cause_hint: c.cause.map(|c| c.hint),
    }
}
