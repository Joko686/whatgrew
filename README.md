# whatgrew

**What filled up my disk since last time?**

[![CI](https://github.com/Joko686/whatgrew/actions/workflows/ci.yml/badge.svg)](https://github.com/Joko686/whatgrew/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

![whatgrew compares a home folder with the last snapshot and lists a grown Docker disk, a deleted ISO file, build output, new npm packages, a log file, the Chrome cache and a moved folder](docs/images/check.svg)

`whatgrew` remembers how big everything was and tells you what changed. It names
the folder where the change happened, not every folder above it, and the rows add
up to the total. One small program for Windows, Linux and macOS. It only reads
your files and never deletes anything.

## Install

Download the archive for your system from the
[releases page](https://github.com/Joko686/whatgrew/releases) and put the program
in a folder on your `PATH`. There are builds for Windows, Linux and macOS, each
for x86-64 and ARM64.

Or build it yourself with Rust 1.88 or newer:

```sh
cargo install --locked --git https://github.com/Joko686/whatgrew
```

## Usage

```sh
whatgrew ~/projects        # the first run stores a snapshot
whatgrew ~/projects        # every later run shows what changed since the last one
```

Without a path, whatgrew looks at the current folder. To watch a whole drive,
pass `C:\` or `/`.

| Command | What it does |
|---|---|
| `whatgrew --since 7d` | compares with the snapshot from about a week ago |
| `whatgrew --hints` | explains likely causes and how to clean them up |
| `whatgrew . -- npm install` | runs a command and shows what it wrote |
| `whatgrew view` | browses the growth over time in the terminal |
| `whatgrew snap` | only stores a snapshot, for scheduled runs |
| `whatgrew list` | lists the stored snapshots |
| `whatgrew diff --from first` | compares stored snapshots without a new scan |
| `whatgrew prune --keep 30` | removes old snapshots |

`--since` takes an age (`12h`, `7d`), a date (`2026-12-01`), `first`, or an id
from `whatgrew list`. `whatgrew --help` explains all options.

With a command after `--`, whatgrew scans the folder before and after it, and stores
no snapshot. Here a small sample archive is unpacked. The lines `...` stand for the
folder, the time and the free space:

<!-- redtape files=docs/example -->
```console
$ whatgrew . -- tar -xzf shop.tar.gz
...
  +21.2 MiB   24.0 KiB -> 21.2 MiB
...

  +15.0 MiB  ██████████         new  node_modules  likely npm packages
   +6.0 MiB  ████               new  public
 +192.0 KiB  in smaller changes elsewhere
```

`whatgrew view` shows every snapshot as a column. Pick any two of them and see what
happened in between, or press Tab and walk through the folders.

![The interactive view: a timeline of eight snapshots with two of them selected, and the changes between them](docs/images/view.svg)

whatgrew never installs a background service. [docs/scheduling.md](docs/scheduling.md)
shows how to take a snapshot every day with the tools of your system.

### In scripts

`--json` prints everything the report knows, in bytes. `--fail-over` turns growth
into an exit code:

```sh
whatgrew /srv --fail-over 5GiB || echo "/srv grew by more than 5 GiB"
```

| Exit code | Meaning |
|---|---|
| 0 | done |
| 1 | failed, for example because the folder does not exist or the snapshot could not be stored |
| 2 | wrong usage |
| 3 | grew by more than `--fail-over` |

If only storing the snapshot fails, for example on a full disk, the report is still
complete. Exit code 3 comes before 1, so `--fail-over` also works then.

With `whatgrew PATH -- COMMAND` you get the exit code of the command, and the
report goes to standard error.

A program that shows the progress of a scan, such as a graphical front end, adds
`--progress json`. [docs/json.md](docs/json.md) describes those lines and the
fields of the reports.

## How it works

- **Real sizes.** whatgrew counts the space that files occupy on the disk. That
  matters for compressed and sparse files, such as virtual disks. A file with
  several hard links counts once. Links to other folders are not followed.
- **The right folder.** A change is shown as deep in the tree as it can be
  explained by one folder or file. Many small changes are summed up in the folder
  they share.
- **No false growth.** Moved folders are shown as moved. A folder that could be
  read in only one of the two scans is listed as uncertain, not as growth.
- **Files in the cloud stay there.** whatgrew reads folder listings, not the
  content of files, so it does not download anything from OneDrive or iCloud.
- **Guesses are marked.** "likely npm packages" is a guess from well-known paths.

[docs/design.md](docs/design.md) has the exact rules and
[docs/benchmarks.md](docs/benchmarks.md) compares the speed with `dust` and `dua`.

## Limits

- It needs an earlier snapshot. It cannot tell what grew before the first run.
- Files of less than 1 MiB are not listed one by one, only as part of their folder.
- Space that is not in files stays invisible, such as Windows restore points or
  APFS snapshots. The report shows by how much the free space of the disk changed
  beyond the scanned folder.
- On Windows, a small file that a program keeps open can show its old size until
  the program closes it.
- Not tested on FAT, exFAT, ReFS and network drives.

## Your data

Snapshots contain the names of your folders and large files. They stay on your
computer, in a folder of your user account:

| System | Folder |
|---|---|
| Windows | `%LOCALAPPDATA%\whatgrew` |
| macOS | `~/Library/Application Support/whatgrew` |
| Linux | `~/.local/share/whatgrew`, or in `$XDG_DATA_HOME` |

`--data` or `WHATGREW_DATA` choose another one. On Windows, a folder outside your
profile can often be read by other users;
[docs/snapshot-format.md](docs/snapshot-format.md) shows how to restrict it.

## Alternatives

To see what is big right now, use [dust](https://github.com/bootandy/dust),
[dua](https://github.com/Byron/dua-cli) or [ncdu](https://dev.yorhel.nl/ncdu).
These projects compare over time, too:

| Project | Pick it if you want |
|---|---|
| [disk-pulse](https://github.com/yanglichuan/disk-pulse) (Rust) | a web dashboard with a treemap, and daily snapshots on macOS set up by one command |
| [DiskGrowthMonitor](https://github.com/winrich/DiskGrowthMonitor) (C#, Windows) | an HTML report that says which folders are safe to delete, and fast repeated scans through the USN journal |
| [skyspace](https://github.com/fmo/skyspace) (Go) | to browse folders in the terminal and compare single files with an earlier snapshot |
| [Disklens](https://github.com/andrewtdiz/Disklens) (Go, Windows and macOS) | a desktop app with a treemap that compares with a fixed baseline and shows how complete each scan was |
| [rooted](https://github.com/joshka/rooted) (Rust, container) | a web page for a server or NAS with scheduled scans, history and alerts |

whatgrew is for people who want a short answer in the terminal or in a script,
without a server and without administrator rights.

## Development

```sh
cargo test
cargo run --release --example sample_tree -- home DIR   # a made-up home folder
cargo run --release --example sample_tree -- week DIR   # the same, a week later
```

The images above are real output on this sample, drawn by
[a workflow](.github/workflows/demo.yml). The example with `tar` runs on every change,
and [redtape](https://github.com/Joko686/redtape) compares its output. The format of
the snapshots is described in [docs/snapshot-format.md](docs/snapshot-format.md).

## License

[MIT](LICENSE)
