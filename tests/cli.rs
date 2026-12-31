//! Runs the real program on small folder trees.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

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
