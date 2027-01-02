# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Changed

- The first report of a folder no longer speaks of a first snapshot if
  `--no-save` stored none.

### Fixed

- The report is printed even if the snapshot cannot be stored, for example on a
  full disk. A warning and exit code 1 tell about the failure, or exit code 3 if
  `--fail-over` was exceeded.
- A damaged newest snapshot no longer makes every run fail. whatgrew warns and
  compares with the next older one that is intact. A snapshot chosen by its id
  still has to be readable.

## [0.2.0] - 2027-01-01

### Added

- `--progress json` reports the progress of a scan as one JSON object per line
  on standard error, for programs that drive whatgrew. `docs/json.md` describes
  it and the other JSON output.

## [0.1.0] - 2026-12-31

First release.

### Added

- `whatgrew [PATH]` scans a folder or drive, compares it with the previous
  snapshot, shows what grew and stores a new snapshot. The first run stores the
  baseline.
- A short report that names the most specific folders and files behind the
  change, with a limit on the rows (`--top`) and on their size (`--min`).
- Moved folders and files, and replaced ones such as rotated logs or a new app
  version, are recognised and not reported as plain growth.
- Folders that could not be read are reported (`--skipped` lists them), and
  never count as growth.
- Rows name the likely cause of a change, such as npm packages or a virtual
  machine disk, always marked as a guess. `--hints` adds how its owner cleans
  it up.
- `--since` compares with an older snapshot, chosen by age, date or id.
- `whatgrew PATH -- COMMAND` runs a command and shows what it changed, also
  when the command is stopped with Ctrl+C.
- `--fail-over SIZE` exits with code 3 if the folder grew by more than SIZE.
- `--no-save` compares without storing a snapshot.
- `snap`, `diff`, `list` and `prune` commands to store, compare, list and remove
  snapshots. `prune` never touches scanned files.
- `view` opens an interactive view in the terminal: a timeline of the total
  size, the changes between any two snapshots and a browser for all folders.
- JSON output with `--json`.
- Parallel scanner for Windows, Linux and macOS that reports the space files
  occupy on the disk, counts hard links once and does not download cloud files.
- Binaries for Windows, Linux and macOS on x86-64 and ARM64.

[0.2.0]: https://github.com/Joko686/whatgrew/releases/tag/v0.2.0
[0.1.0]: https://github.com/Joko686/whatgrew/releases/tag/v0.1.0
