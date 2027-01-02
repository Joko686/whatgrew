//! Runs the real program on small folder trees.

use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::Duration;

use serde_json::Value;
use whatgrew::snapshot::Store;

const MIB: usize = 1024 * 1024;

struct Sandbox {
    _temp: tempfile::TempDir,
    tree: PathBuf,
    data: PathBuf,
}

impl Sandbox {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let (tree, data) = (temp.path().join("tree"), temp.path().join("data"));
        fs::create_dir(&tree).unwrap();
        Sandbox { _temp: temp, tree, data }
    }

    /// Random-looking content, so that compressing file systems keep its size.
    fn write(&self, path: &str, len: usize) {
        let path = self.tree.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut x = 0x9E37_79B9_7F4A_7C15u64;
        let mut bytes = Vec::with_capacity(len + 8);
        while bytes.len() < len {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            bytes.extend_from_slice(&x.to_le_bytes());
        }
        bytes.truncate(len);
        let file = fs::File::create(path).unwrap();
        std::io::Write::write_all(&mut &file, &bytes).unwrap();
        // Some file systems only allocate blocks when the data is flushed.
        file.sync_all().unwrap();
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_whatgrew"));
        command.args(args).current_dir(&self.tree).env("WHATGREW_DATA", &self.data);
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    fn ok(&self, args: &[&str]) -> String {
        let out = self.run(args);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{args:?} failed: {stderr}");
        String::from_utf8(out.stdout).unwrap()
    }

    fn json(&self, args: &[&str]) -> Value {
        serde_json::from_str(&self.ok(args)).unwrap()
    }
}

/// A folder that takes no new files until this is dropped.
struct WriteProtected(PathBuf);

impl WriteProtected {
    /// Returns nothing if this user can write everywhere, as root can.
    fn new(path: &Path) -> Option<Self> {
        let guard = WriteProtected(path.to_owned());
        guard.set(true);
        let probe = path.join("probe");
        let works = fs::write(&probe, "").is_err();
        let _ = fs::remove_file(probe);
        works.then_some(guard)
    }

    #[cfg(unix)]
    fn set(&self, protected: bool) {
        use std::os::unix::fs::PermissionsExt;
        let mode = if protected { 0o500 } else { 0o700 };
        fs::set_permissions(&self.0, fs::Permissions::from_mode(mode)).unwrap();
    }

    #[cfg(windows)]
    fn set(&self, protected: bool) {
        // S-1-1-0 is "Everyone" in any language, WD is the right to add files.
        let change: &[&str] =
            if protected { &["/deny", "*S-1-1-0:(WD)"] } else { &["/remove:d", "*S-1-1-0"] };
        let out = Command::new("icacls").arg(&self.0).args(change).output().unwrap();
        assert!(out.status.success(), "{out:?}");
    }
}

impl Drop for WriteProtected {
    fn drop(&mut self) {
        self.set(false);
    }
}

fn ends_with(value: &Value, tail: &str) -> bool {
    Path::new(value.as_str().unwrap()).ends_with(tail)
}

#[test]
fn names_the_folder_that_grew() {
    let s = Sandbox::new();
    s.write("docs/a.txt", 1000);
    s.write("cache/web/seed.bin", 2 * MIB);
    let first = s.ok(&[]);
    assert!(first.contains("first snapshot"), "{first}");

    s.write("cache/web/blob.bin", 5 * MIB);
    let report = s.json(&["--json"]);
    let changes = report["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 1, "{report}");
    assert!(ends_with(&changes[0]["path"], "tree/cache/web/blob.bin"), "{report}");
    assert_eq!(changes[0]["change"], "appeared");
    assert!(changes[0]["delta_bytes"].as_u64().unwrap() >= 5 * MIB as u64);
    assert_eq!(report["complete"], true);
}

#[test]
fn many_small_files_surface_in_their_folder() {
    let s = Sandbox::new();
    s.write("logs/old/seed", 10);
    s.ok(&[]);
    for i in 0..40 {
        s.write(&format!("logs/{}/{i}.log", i % 8), 100_000);
    }
    let report = s.json(&["--json"]);
    let changes = report["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 1, "{report}");
    assert!(ends_with(&changes[0]["path"], "tree/logs"), "{report}");
}

#[test]
fn watches_a_command_without_storing_anything() {
    let s = Sandbox::new();
    s.write("a/seed", 10);
    // whatgrew itself is the one program that exists on every system: it
    // stores a snapshot, which grows the data folder that is being watched.
    let exe = env!("CARGO_BIN_EXE_whatgrew");
    let out = s.run(&["..", "--json", "--min", "1", "--", exe, "snap", "a"]);
    assert!(out.status.success());
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.starts_with("stored snapshot"), "{stdout}");
    let report: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert!(ends_with(&report["changes"][0]["path"], "data"), "{report}");
    assert_eq!(s.json(&["list", "--json"]).as_array().unwrap().len(), 1);

    let out = s.run(&[".", "--", exe, "--no-such-option"]);
    assert_eq!(out.status.code(), Some(2), "the exit code of the command is passed on");
}

/// Ctrl+C reaches whatgrew and the command alike.
#[cfg(unix)]
#[test]
fn reports_even_if_the_command_is_interrupted() {
    let s = Sandbox::new();
    s.write("seed", 10);
    let script = "echo text > made; kill -INT $PPID; sleep 0.2; kill -INT $$";
    let out = s.run(&["--json", "--min", "1", "--", "sh", "-c", script]);
    assert_eq!(out.status.code(), Some(130));
    let report: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert!(report["net_bytes"].as_u64().unwrap() > 0, "{report}");
}

#[test]
fn fail_over_sets_the_exit_code() {
    let s = Sandbox::new();
    s.write("a", 10);
    s.ok(&[]);
    s.write("b", 3 * MIB);
    assert_eq!(s.run(&["--no-save", "--fail-over", "1MiB"]).status.code(), Some(3));
    assert_eq!(s.run(&["--no-save", "--fail-over", "1GiB"]).status.code(), Some(0));
}

#[test]
fn a_failed_save_does_not_lose_the_report() {
    let s = Sandbox::new();
    s.write("a", 10);
    s.ok(&[]);
    s.write("b", 3 * MIB);
    let Some(_guard) = WriteProtected::new(&s.data) else {
        return eprintln!("skipped: this user can write everywhere");
    };

    let out = s.run(&["--json"]);
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(ends_with(&report["changes"][0]["path"], "b"), "{report}");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.starts_with("whatgrew: the snapshot was not stored: "), "{stderr}");
    assert_eq!(out.status.code(), Some(1));

    let out = s.run(&[]);
    assert!(String::from_utf8_lossy(&out.stdout).contains("new  b"), "{out:?}");
    assert_eq!(out.status.code(), Some(1));

    // Growth matters most when the disk is full, so its exit code wins.
    assert_eq!(s.run(&["--fail-over", "1MiB"]).status.code(), Some(3));
    assert_eq!(s.run(&["--fail-over", "1GiB"]).status.code(), Some(1));
    assert_eq!(s.run(&["--no-save"]).status.code(), Some(0));
}

#[test]
fn a_first_report_says_if_nothing_was_stored() {
    let s = Sandbox::new();
    s.write("a", 2 * MIB);
    let text = s.ok(&["--no-save"]);
    assert!(text.contains("2.0 MiB") && !text.contains("first snapshot"), "{text}");

    fs::create_dir(&s.data).unwrap();
    let Some(_guard) = WriteProtected::new(&s.data) else {
        return eprintln!("skipped: this user can write everywhere");
    };
    let out = s.run(&[]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("2.0 MiB") && text.contains("could not be stored"), "{text}");
    assert!(!text.contains("first snapshot") && !text.contains("again later"), "{text}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("the snapshot was not stored"));
    assert_eq!(out.status.code(), Some(1));

    let out = s.run(&["--json"]);
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["to"]["files"], 1);
    assert_eq!(out.status.code(), Some(1));
}

#[test]
fn lists_diffs_and_prunes_snapshots() {
    let s = Sandbox::new();
    for size in [2, 4, 8] {
        s.write("file.bin", size * MIB);
        s.ok(&["snap"]);
    }
    assert_eq!(s.json(&["list", "--json"]).as_array().unwrap().len(), 3);
    let report = s.json(&["diff", "--json"]);
    assert!(report["net_bytes"].as_u64().unwrap() >= 6 * MIB as u64, "{report}");

    s.ok(&["prune", "--keep", "1", "--dry-run"]);
    assert_eq!(s.json(&["list", "--json"]).as_array().unwrap().len(), 3);
    s.ok(&["prune", "--keep", "1"]);
    assert_eq!(s.json(&["list", "--json"]).as_array().unwrap().len(), 1);
    assert!(s.tree.join("file.bin").exists());
}

#[test]
fn damaged_snapshots_are_reported_and_skipped() {
    let s = Sandbox::new();
    s.write("a", 10);
    s.ok(&["snap"]);
    fs::write(s.data.join("broken.wgs"), b"WGRW\x01\0 and then nothing that makes sense").unwrap();
    let out = s.run(&[]);
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("damaged"));
}

/// Takes away the last byte, so that only reading everything shows the damage.
fn damage(s: &Sandbox, id: &Value) {
    let path = s.data.join(format!("{}.wgs", id.as_str().unwrap()));
    let bytes = fs::read(&path).unwrap();
    fs::write(&path, &bytes[..bytes.len() - 1]).unwrap();
}

#[test]
fn compares_with_an_older_snapshot_if_the_newest_is_damaged() {
    let s = Sandbox::new();
    s.write("a", 2 * MIB);
    s.ok(&["snap"]);
    s.write("b", 3 * MIB);
    s.ok(&["snap"]);
    let list = s.json(&["list", "--json"]);
    damage(&s, &list[1]["id"]);

    // Whoever names a snapshot gets this one or none.
    let out = s.run(&["--since", list[1]["id"].as_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("damaged"), "{out:?}");
    assert_eq!(s.json(&["list", "--json"]).as_array().unwrap().len(), 2, "stored nothing");

    for args in [&["--json", "--no-save"][..], &["--json", "--no-save", "--since", "0m"]] {
        let out = s.run(args);
        assert!(out.status.success(), "{out:?}");
        assert!(String::from_utf8_lossy(&out.stderr).contains("damaged"), "{out:?}");
        let report: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(report["from"]["created"], list[0]["created"]);
        assert!(ends_with(&report["changes"][0]["path"], "b"), "{report}");
    }
}

#[test]
fn starts_again_if_every_snapshot_is_damaged() {
    let s = Sandbox::new();
    s.write("a", 2 * MIB);
    s.ok(&["snap"]);
    damage(&s, &s.json(&["list", "--json"])[0]["id"]);
    assert!(s.ok(&[]).contains("first snapshot"));
    let out = s.run(&[]);
    assert!(out.status.success());
    assert!(out.stderr.is_empty(), "the new snapshot is the newest one: {out:?}");
}

#[test]
fn the_view_needs_a_terminal() {
    let s = Sandbox::new();
    s.ok(&["snap"]);
    let out = s.run(&["view"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("needs a terminal"));
    assert!(out.stdout.is_empty(), "nothing may start");
}

#[test]
fn mistakes_are_explained() {
    let s = Sandbox::new();
    let cases: [(&[&str], i32); 3] =
        [(&["no/such/folder"], 1), (&["--since", "someday"], 2), (&["--since", "beef"], 2)];
    for (args, code) in cases {
        let out = s.run(args);
        assert_eq!(out.status.code(), Some(code), "{args:?}");
        assert!(String::from_utf8_lossy(&out.stderr).starts_with("whatgrew: "), "{args:?}");
        assert!(!s.data.exists(), "{args:?} must not store anything");
    }
}

fn progress_lines(stderr: &[u8]) -> Vec<Value> {
    let text = std::str::from_utf8(stderr).unwrap();
    text.lines().filter_map(|line| serde_json::from_str(line).ok()).collect()
}

#[test]
fn reports_progress_as_json_lines() {
    let s = Sandbox::new();
    s.write("a/one", 10);
    s.write("b/two", 2 * MIB);

    let out = s.run(&["--json", "--progress", "json", "--quiet"]);
    assert!(out.status.success());
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    let lines = progress_lines(&out.stderr);
    assert_eq!(lines.len(), String::from_utf8_lossy(&out.stderr).lines().count());
    let (first, last) = (&lines[0], lines.last().unwrap());
    assert_eq!(first["event"], "started");
    assert_eq!(first["done"], 0);
    assert_eq!(last["event"], "finished");
    assert_eq!(last["done"], report["to"]["files"]);
    for line in &lines {
        assert_eq!(line["name"], "scan");
        assert_eq!(line.get("total"), Some(&Value::Null));
        assert!(line["message"].is_string(), "{line}");
    }

    // Both scans around a command have a name of their own.
    let exe = env!("CARGO_BIN_EXE_whatgrew");
    let out = s.run(&["--progress", "json", "--", exe, "--version"]);
    let finished: Vec<Value> = progress_lines(&out.stderr)
        .into_iter()
        .filter(|line| line["event"] == "finished")
        .map(|line| line["name"].clone())
        .collect();
    assert_eq!(finished, ["scan-before", "scan-after"]);
}

/// Enough folders that a scan is still running when its first line arrives.
fn many_folders() -> Sandbox {
    let s = Sandbox::new();
    for i in 0..2000 {
        let folder = s.tree.join(format!("{}/{i}", i % 40));
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("file"), "x").unwrap();
    }
    s
}

/// Reads and checks every byte of every stored snapshot.
fn intact_snapshots(s: &Sandbox) -> usize {
    let store = Store::open(Some(s.data.clone())).unwrap();
    let listing = store.list(None).unwrap();
    assert!(listing.damaged.is_empty(), "{:?}", listing.damaged);
    for entry in &listing.entries {
        assert_eq!(store.load(entry).unwrap().meta.stats.dirs, 2041, "a part of a scan");
    }
    listing.entries.len()
}

/// Ctrl+C and a program that ends its child, at different points of a run.
#[test]
fn a_stopped_scan_leaves_no_half_snapshot() {
    let s = many_folders();
    let (mut stored, mut stopped_before_saving) = (0, 0);
    for attempt in 0..16 {
        let mut command = s.command(&["snap", "--progress", "json"]);
        let mut child = command.stdout(Stdio::null()).stderr(Stdio::piped()).spawn().unwrap();
        let mut lines = BufReader::new(child.stderr.take().unwrap());
        let mut first = String::new();
        lines.read_line(&mut first).unwrap();
        assert!(first.contains("started"), "{first}");

        // From right after the start to long after the end of a small scan.
        std::thread::sleep(Duration::from_millis(attempt * attempt));
        if cfg!(unix) && attempt % 2 == 1 {
            let pid = child.id().to_string();
            // Fails if the scan has ended already, which is fine.
            Command::new("kill").args(["-INT", &pid]).status().unwrap();
        } else {
            child.kill().unwrap();
        }
        child.wait().unwrap();

        let now = intact_snapshots(&s);
        stopped_before_saving += usize::from(now == stored);
        stored = now;
    }
    assert!(stopped_before_saving > 0, "no run was stopped in time");
}

#[test]
fn finishes_if_the_listening_program_goes_away() {
    let s = many_folders();
    let mut command = s.command(&["snap", "--progress", "json"]);
    let mut child = command.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    drop(child.stdout.take());
    drop(child.stderr.take());
    assert!(child.wait().unwrap().success());
    assert_eq!(intact_snapshots(&s), 1);
}
