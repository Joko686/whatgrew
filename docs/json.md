# For programs that drive whatgrew

A graphical front end or a script can run whatgrew and read what it says as
JSON. This page lists what it can rely on.

## Progress of a scan

`--progress json` works with every command that scans: `whatgrew [PATH]`,
`whatgrew snap` and `whatgrew PATH -- COMMAND`. It writes one JSON object per
line to standard error, also with `--quiet`:

```json
{"event":"started","name":"scan","done":0,"total":null,"message":"scanning /home/ada"}
{"event":"step","name":"scan","done":48213,"total":null,"message":"48,213 files, 11.2 GiB"}
{"event":"finished","name":"scan","done":131090,"total":null,"message":"131,090 files, 40.7 GiB"}
```

| Field | Content |
|---|---|
| `event` | `started` once, then `step` at most ten times a second, then `finished` once. A short scan has no `step` |
| `name` | which scan: `scan`, or `scan-before` and `scan-after` around a command |
| `done` | files seen so far |
| `total` | always `null`, whatgrew does not know in advance how many files there are |
| `message` | a text to show. Its wording may change, so do not parse it |

- Not every line on standard error is progress. Warnings and errors are plain
  text that starts with `whatgrew:`. Take the lines that parse as a JSON object
  with an `event`, and keep the others to show when something fails.
- A scan that fails has no `finished` line. The exit code says that it failed.
- `finished` ends the scan, not the command: storing and comparing follow.
- Keep reading standard error until the program ends. A full pipe that nobody
  reads would stop it.
- For an estimate of the total, take `files` of the newest snapshot of the same
  folder from `whatgrew list PATH --json`. The folder may have changed a lot
  since, so a progress bar built on it has to cope with more than 100 %.

## Cancelling

End the whatgrew process. A snapshot is written to a temporary file and renamed
when it is complete, so there is never half a snapshot. What a scan found so far
is lost. A temporary file that stays behind is ignored and removed by a later
run, a day after it was written.

A program that only closes its end of the pipes, or exits, does not stop
whatgrew: it finishes and stores the snapshot.

## The report

`whatgrew PATH --json` and `whatgrew diff PATH --json` print one JSON document to
standard output. `whatgrew PATH -- COMMAND` prints it to standard error, after
the last `finished` line, because standard output belongs to the command.

Fields are only ever added within one `schema` number. Sizes are in bytes,
times are RFC 3339 in UTC, paths are absolute.

| Field | Content |
|---|---|
| `schema` | `1` |
| `root` | the scanned folder |
| `from`, `to` | the two scans: `created`, `allocated_bytes`, `logical_bytes`, `files`, `disk_free_bytes`, `disk_total_bytes`. The disk fields can be `null` |
| `net_bytes` | growth of the folder, negative if it shrank |
| `changes` | the rows of the report, see below |
| `uncertain` | rows for what only one of the scans could read |
| `elsewhere_bytes` | the part of `net_bytes` that no row covers |
| `complete` | `false` if folders could not be read |
| `skipped` | those folders, each with `path` and `reason` |

Each row of `changes` and `uncertain`:

| Field | Content |
|---|---|
| `path` | where the change happened |
| `node` | `folder` or `file` |
| `change` | `grew`, `shrank`, `appeared` or `vanished` |
| `scope` | `whole`, or `rest` if other rows or small changes are not in `delta_bytes` |
| `delta_bytes` | the part of `net_bytes` that belongs to this row |
| `before_bytes`, `after_bytes` | size of the entry in both scans |
| `before_files`, `after_files` | number of files in it |
| `likely_moved_from` | only if it looks moved |
| `likely_cause`, `likely_cause_hint` | only if the path suggests a program |

If the snapshot to compare with is damaged, a line on standard error says so and
the next older intact one is used. `from.created` tells which one it was.

The first run on a folder has nothing to compare with. Its report compares with
an empty folder, and `from.created` equals `to.created`.

## Stored snapshots

`whatgrew list --json` prints an array with one object per snapshot, oldest
first: `id`, `root`, the fields of `from` and `to` above, `skipped_folders` and
`snapshot_bytes`. The `id` is what `--since`, `--from` and `--to` accept.

## Exit codes

| Exit code | Meaning |
|---|---|
| 0 | done |
| 1 | failed, or the snapshot could not be stored |
| 2 | wrong usage |
| 3 | grew by more than `--fail-over` |

If only storing the snapshot fails, standard output still has the complete report,
and standard error says why. So look for the document before you look at the exit
code. If the folder also grew by more than `--fail-over`, the exit code is 3.

With `-- COMMAND` the exit code is the one of the command.
