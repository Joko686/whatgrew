//! Ties scan, snapshots, diff and output together for each command.

use std::ffi::OsString;
use std::io::{self, IsTerminal, Write};
use std::path::Path;
use std::process::ExitCode;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc;
use std::time::Duration;

use jiff::ZonedDateTime;

use crate::cli::{Action, Check, Cli, Color, ProgressFormat, Scan, View};
use crate::diff::{Comparison, DiffOptions};
use crate::interrupt::Shield;
use crate::model::Snapshot;
use crate::report::{self, Event, Style};
use crate::scan::{Progress, ScanOptions, canonical_root, scan};
use crate::since::{self, Since, local_time};
use crate::snapshot::{Entry, Keep, Store};
use crate::units::{count, size};
use crate::{Error, Result, tui};

/// Exit code for `--fail-over`.
const GREW_TOO_MUCH: u8 = 3;

pub fn run(cli: Cli) -> Result<ExitCode> {
    let done = ExitCode::SUCCESS;
    match cli.action {
        None if !cli.check.command.is_empty() => watch(cli.check),
        None => check(cli.check),
        Some(Action::Snap { path, scan, store }) => {
            let store = Store::open(store.data)?;
            let snapshot = take(&canonical_root(&path)?, &scan, "scan")?;
            let entry = store.save(&snapshot)?;
            if !scan.quiet {
                print(&format!("stored snapshot {} ({})\n", entry.id, size(entry.file_size)))?;
            }
            Ok(done)
        }
        Some(Action::Diff { path, from, to, view, store }) => {
            let store = Store::open(store.data)?;
            let root = root_text(&canonical_root(&path)?);
            let entries = store.list(Some(&root))?.entries;
            let now = ZonedDateTime::now();
            let load = |when: &str| {
                let since = since::parse(when, &now).map_err(Error::Usage)?;
                store.load(since::find(&entries, &since).map_err(Error::Usage)?)
            };
            let comparison = Comparison::new(&load(&from)?, &load(&to)?, &options(&view));
            show(&comparison, &view)?;
            Ok(done)
        }
        Some(Action::View { path, store }) => {
            let root = root_text(&canonical_root(&path)?);
            tui::run(&Store::open(store.data)?, &root, &DiffOptions::default())?;
            Ok(done)
        }
        Some(Action::List { path, json, store }) => {
            let store = Store::open(store.data)?;
            let root = path.map(|p| canonical_root(&p)).transpose()?.map(|p| root_text(&p));
            let listing = store.list(root.as_deref())?;
            for error in &listing.damaged {
                eprintln!("whatgrew: {error}");
            }
            if json {
                print(&report::snapshots_json(&listing.entries))?;
            } else if listing.entries.is_empty() {
                print("no snapshots yet\n")?;
            } else {
                print(&report::snapshots(&listing.entries, &style(&View::default())))?;
            }
            Ok(done)
        }
        Some(Action::Prune { path, keep, older_than, dry_run, store }) => {
            let store = Store::open(store.data)?;
            // The folder itself may be gone while its snapshots are not.
            let root = canonical_root(&path).unwrap_or(path);
            let since_ms = match older_than.map(|t| since::parse(&t, &ZonedDateTime::now())) {
                None => None,
                Some(Ok(Since::Before(time))) => Some(time),
                Some(_) => {
                    return Err(Error::Usage("--older-than needs an age such as 90d".into()));
                }
            };
            let keep = Keep { newest: keep, since_ms };
            let pruned = store.prune(&root_text(&root), keep, dry_run)?;
            let verb = if dry_run { "would remove" } else { "removed" };
            let mut text = String::new();
            for e in &pruned.removed {
                text += &format!("{verb} {}  {}\n", e.id, local_time(e.header.meta.created_ms));
            }
            let freed = pruned.removed.iter().map(|e| e.file_size).sum();
            let n = pruned.removed.len();
            text += &format!("{verb} {n} snapshots ({}), {} left\n", size(freed), pruned.kept);
            print(&text)?;
            Ok(done)
        }
    }
}

/// The default command: scan, compare, store.
fn check(args: Check) -> Result<ExitCode> {
    let store = Store::open(args.store.data.clone())?;
    let root = canonical_root(&args.path)?;
    let since = since::parse(&args.since, &ZonedDateTime::now()).map_err(Error::Usage)?;

    // Look for the older snapshot first, so that a typo does not cost a scan.
    let listing = store.list(Some(&root_text(&root)))?;
    for error in &listing.damaged {
        eprintln!("whatgrew: {error}");
    }
    let before = find_before(&store, listing.entries, &since)?;

    let after = take(&root, &args.scan, "scan")?;
    // A full disk is when the answer matters most, so a failure has to wait.
    let saved = if args.no_save { Ok(None) } else { store.save(&after).map(Some) };
    let stored = matches!(saved, Ok(Some(_)));
    let answered = answer(before.as_ref(), &after, stored, &args);
    if let Err(error) = &saved {
        eprintln!("whatgrew: the snapshot was not stored: {error}");
    }
    Ok(match (answered?, saved) {
        (true, _) => GREW_TOO_MUCH.into(),
        (false, Err(_)) => ExitCode::FAILURE,
        (false, Ok(_)) => ExitCode::SUCCESS,
    })
}

/// The snapshot to compare with, or nothing if there is none of this folder.
///
/// Only reading all of a snapshot shows if it is damaged. Then the next best one
/// has to do, otherwise every later run would fail as well. Someone who asks for
/// an id wants that one or none.
fn find_before(store: &Store, mut entries: Vec<Entry>, since: &Since) -> Result<Option<Snapshot>> {
    let by_id = matches!(since, Since::Id(_));
    while by_id || !entries.is_empty() {
        let entry = since::find(&entries, since).map_err(Error::Usage)?;
        match store.load(entry) {
            Err(error) if !by_id => {
                eprintln!("whatgrew: {error}");
                let broken = entry.id.clone();
                entries.retain(|e| e.id != broken);
            }
            loaded => return loaded.map(Some),
        }
    }
    Ok(None)
}

/// Prints what changed, or where the space is if there is nothing to compare
/// with. `stored` says whether later runs can compare with `after`. Returns
/// whether the growth exceeds `--fail-over`.
fn answer(before: Option<&Snapshot>, after: &Snapshot, stored: bool, args: &Check) -> Result<bool> {
    let Some(before) = before else {
        let empty = Snapshot { meta: after.meta.clone(), tree: after.tree.emptied() };
        let comparison = Comparison::new(&empty, after, &options(&args.view));
        if args.view.json {
            print(&report::json(&comparison))?;
        } else {
            let mut text = report::baseline(&comparison, stored, &style(&args.view));
            text += if stored {
                "\n  Run whatgrew here again later to see what grew.\n"
            } else if args.no_save {
                "\n  No snapshot was stored, because of --no-save.\n"
            } else {
                "\n  The snapshot could not be stored.\n"
            };
            print(&text)?;
        }
        return Ok(false);
    };
    let comparison = Comparison::new(before, after, &options(&args.view));
    show(&comparison, &args.view)?;
    let limit = args.fail_over.map(|n| i64::try_from(n).unwrap_or(i64::MAX));
    Ok(limit.is_some_and(|limit| comparison.report.net() > limit))
}

/// `whatgrew PATH -- COMMAND`: scan, run, scan, compare. Stores nothing.
fn watch(args: Check) -> Result<ExitCode> {
    let root = canonical_root(&args.path)?;
    let before = take(&root, &args.scan, "scan-before")?;
    let status = spawn(&args.command)?;
    let after = take(&root, &args.scan, "scan-after")?;
    let comparison = Comparison::new(&before, &after, &options(&args.view));
    // The command owns standard output, so the report must not mix with it.
    let text = if args.view.json {
        report::json(&comparison)
    } else {
        let style = style_for(&args.view, io::stderr().is_terminal());
        format!("\n{}", report::text(&comparison, now_ms(), &style))
    };
    io::stderr().write_all(text.as_bytes()).map_err(|e| Error::io("write to", "stderr", e))?;
    Ok(exit_code(status))
}

fn spawn(command: &[OsString]) -> Result<std::process::ExitStatus> {
    let failed = |e| Error::io("run", Path::new(&command[0]), e);
    let _shield = Shield::raise();
    std::process::Command::new(&command[0]).args(&command[1..]).status().map_err(failed)
}

fn exit_code(status: std::process::ExitStatus) -> ExitCode {
    #[cfg(unix)]
    if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&status) {
        return ExitCode::from(128u8.saturating_add(signal as u8));
    }
    match status.code() {
        Some(0) => ExitCode::SUCCESS,
        // Windows codes can exceed a byte. Never turn a failure into a zero.
        Some(code) => ExitCode::from(u8::try_from(code).unwrap_or(1)),
        None => ExitCode::FAILURE,
    }
}

/// Scans and says on standard error how far it is: to a program that asked
/// with `--progress`, otherwise to someone watching a terminal. `name` tells a
/// program which scan this is.
fn take(root: &Path, args: &Scan, name: &str) -> Result<Snapshot> {
    let options = ScanOptions {
        threads: args.threads.map(usize::from),
        cross_file_systems: args.cross_file_systems,
    };
    let progress = Progress::default();
    match args.progress {
        Some(ProgressFormat::Json) => {
            let report = |event, message: &str| {
                let done = progress.files.load(Relaxed);
                let line = report::progress_line(event, name, done, None, message);
                // A program that stopped listening does not stop the scan.
                let _ = io::stderr().write_all(line.as_bytes());
            };
            report(Event::Started, &format!("scanning {}", root.display()));
            // At most ten steps a second.
            let every = Duration::from_millis(100);
            let result = ticking(
                every,
                || report(Event::Step, &so_far(&progress)),
                || scan(root, &options, &progress),
            );
            if result.is_ok() {
                report(Event::Finished, &so_far(&progress));
            }
            result
        }
        None if args.quiet || !io::stderr().is_terminal() => scan(root, &options, &progress),
        None => {
            let mut shown = false;
            let result = ticking(
                Duration::from_millis(120),
                || {
                    let files = count(progress.files.load(Relaxed));
                    let bytes = size(progress.bytes.load(Relaxed));
                    eprint!("\r  scanning  {files} files  {bytes}   ");
                    shown = true;
                },
                || scan(root, &options, &progress),
            );
            if shown {
                eprint!("\r{:60}\r", "");
            }
            result
        }
    }
}

fn so_far(progress: &Progress) -> String {
    let files = count(progress.files.load(Relaxed));
    format!("{files} files, {}", size(progress.bytes.load(Relaxed)))
}

/// Runs `work` and calls `tick` on another thread, once per `every`, until it
/// is done.
fn ticking<T>(every: Duration, mut tick: impl FnMut() + Send, work: impl FnOnce() -> T) -> T {
    let (stop, stopped) = mpsc::channel::<()>();
    std::thread::scope(|scope| {
        scope.spawn(move || {
            while stopped.recv_timeout(every) == Err(mpsc::RecvTimeoutError::Timeout) {
                tick();
            }
        });
        let result = work();
        drop(stop);
        result
    })
}

fn root_text(root: &Path) -> String {
    root.display().to_string()
}

fn options(view: &View) -> DiffOptions {
    DiffOptions { min: view.min, top: view.top }
}

fn show(comparison: &Comparison, view: &View) -> Result<()> {
    if view.json {
        return print(&report::json(comparison));
    }
    print(&report::text(comparison, now_ms(), &style(view)))
}

fn now_ms() -> i64 {
    ZonedDateTime::now().timestamp().as_millisecond()
}

fn style(view: &View) -> Style {
    style_for(view, io::stdout().is_terminal())
}

fn style_for(view: &View, terminal: bool) -> Style {
    let color = match view.color {
        Color::Always => true,
        Color::Never => false,
        Color::Auto => terminal && color_wanted(),
    };
    let measured = if terminal { crossterm::terminal::size().ok() } else { None };
    let width = measured.map_or(100, |(columns, _)| usize::from(columns));
    // Beyond this, the eye loses the line between number and path.
    Style { color, width: width.clamp(30, 140), list_skipped: view.skipped, hints: view.hints }
}

/// Whether to use colour on a terminal if the command line does not say.
pub(crate) fn color_wanted() -> bool {
    std::env::var_os("NO_COLOR").is_none_or(|v| v.is_empty()) && supports_ansi()
}

#[cfg(windows)]
fn supports_ansi() -> bool {
    crossterm::ansi_support::supports_ansi()
}

#[cfg(not(windows))]
fn supports_ansi() -> bool {
    std::env::var_os("TERM").is_none_or(|t| t != "dumb")
}

/// Writes to standard output. A closed pipe, as in `whatgrew | head`, is fine.
fn print(text: &str) -> Result<()> {
    let mut out = io::stdout().lock();
    match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
        Err(e) if e.kind() != io::ErrorKind::BrokenPipe => Err(Error::io("write to", "stdout", e)),
        _ => Ok(()),
    }
}
