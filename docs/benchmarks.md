# Benchmarks

How long `whatgrew snap` takes compared with tools that only report sizes, and
what a snapshot and `whatgrew diff` cost. Measured on 2026-12-31 with whatgrew
0.1.0 built from commit `10fead1`.

In short: on these trees `whatgrew snap` was about as fast as `dua`, slightly
ahead in every run, although it also writes a snapshot. `dust` took two to
fifteen times as long, most on Windows. These are warm-cache numbers from one
file system per system.

## Results

Median of 10 runs, the fastest run in brackets, in milliseconds. The Windows PC
ran other work at the same time, so the whole benchmark ran twice there.

### 100,000 files in 8,301 folders

| Command | Windows, run 1 | Windows, run 2 | Linux |
|---|---:|---:|---:|
| `whatgrew snap` | 600 (405) | 267 (236) | 94 (94) |
| whatgrew, scan only | 626 (396) | 257 (217) | 96 (95) |
| `dua` | 682 (560) | 326 (253) | 107 (105) |
| `dust` | 5,532 (4,837) | 2,877 (2,716) | 180 (176) |
| `du` | | | 375 (368) |
| `whatgrew diff` | 40 (35) | 17 (17) | 7 (7) |

### 500,000 files in 41,988 folders

| Command | Windows, run 1 | Windows, run 2 | Linux |
|---|---:|---:|---:|
| `whatgrew snap` | 714 (649) | 1,023 (866) | 471 (463) |
| whatgrew, scan only | 726 (680) | 1,005 (835) | 479 (473) |
| `dua` | 787 (775) | 1,182 (957) | 527 (518) |
| `dust` | 11,090 (10,842) | 13,384 (12,714) | 972 (949) |
| `du` | | | 2,039 (1,987) |
| `whatgrew diff` | 50 (44) | 56 (47) | 29 (29) |

The order of the tools was the same in both Windows runs. The times were not:
they differ by up to a factor of two between the runs, so small differences on
Windows mean little. In particular, the gap between `whatgrew` and `dua` is
smaller than the noise between runs, and "scan only" being slower than `snap` in
some cells is noise too.

### Snapshot size

| Files | Windows | Linux |
|---:|---:|---:|
| 100,000 | 69 KB | 65 KB |
| 500,000 | 329 KB | 307 KB |

Snapshots are this small because files below 1 MiB are only summed up per
folder. All generated files are below 16 KiB, apart from the one added for
`diff`. A tree with many large files gives a larger snapshot.

## Do the tools count the same?

The tools are only comparable if they measure the same thing: the space the
files occupy. The script therefore counts each tree itself and compares.

Windows, 100,000 files:

| Total size according to | Bytes |
|---|---:|
| script: file lengths | 818,714,849 |
| script: file lengths, each rounded up to 4 KiB | 1,023,049,728 |
| script: file lengths and folder lengths | 858,101,985 |
| `whatgrew` | 1,009,102,048 |
| `dua` | 1,009,102,048 |
| `dust` | 858,101,985 |

- `whatgrew` and `dua` agree to the byte on allocated size, also with 500,000
  files (5,049,786,712). It is less than the rounded lengths because NTFS keeps
  very small files inside its file table, where they take no cluster.
- `dust` does not report allocated size on Windows. Its total is exactly the
  file lengths plus the folder lengths, with and without `--apparent-size`.

Linux, 100,000 files:

| Total size according to | Bytes |
|---|---:|
| script: allocated to files | 1,023,049,728 |
| script: allocated to files and folders | 1,057,067,008 |
| `whatgrew` | 1,023,049,728 |
| `dust` | 1,057,067,008 |
| `du` | 1,057,067,008 |
| `dua` | 1,057,046,528 |

- `whatgrew` leaves out the space of the folders themselves, by design. `du` and
  `dust` include it.
- `dua` is 20,480 bytes (0.002 %) below `du`, and 110,592 bytes with 500,000
  files. We did not find out why.

## Method

- `scripts/bench.py` creates each tree with `examples/sample_tree.rs`
  (`sample_tree files DIR N`): N files of random length below 16 KiB.
- On Linux the script then writes the content of every file, because
  `sample_tree` only sets the length, which takes no space on ext4. On Windows,
  setting the length allocates the space.
- The tools run in turns (A B C, A B C, ...): one uncounted round to warm the
  cache, then 10 counted rounds. A time is the wall time of the whole process,
  with its output discarded.
- **Warm cache only.** Nothing was done to empty the file system cache.
- Every tool runs with its default number of threads.
- `whatgrew snap` scans and writes a snapshot into an empty folder. The other
  tools write nothing. "Scan only" is `whatgrew` with `--no-save` and no earlier
  snapshot, which scans and prints but stores nothing.
- For `diff`, the script takes a snapshot, lets 1 % of the files grow, deletes
  1 %, adds as many new ones and one of 100 MiB, and takes a second one.
- There is no `du` on Windows. Ports of it exist but were not measured.

## Commands

The whole benchmark, which builds whatgrew, installs `dust` and `dua` into a
temporary folder and removes everything afterwards:

```console
python scripts/bench.py
```

On Linux it is `python3`. The measured commands:

```console
whatgrew snap TREE --data EMPTY_FOLDER -q
whatgrew TREE --data EMPTY_FOLDER --no-save --json -q
dua aggregate TREE
dust -d 0 -P -c TREE
du -s TREE
whatgrew diff TREE --data FOLDER_WITH_TWO_SNAPSHOTS
```

The totals come from `whatgrew list --json`, `dua --format bytes aggregate`,
`dust -d 0 -P -c -b -o b` and `du -s -B1`.

## Versions and machines

whatgrew 0.1.0, `du-dust` 1.2.8, `dua-cli` 3.2.0, all built with
`cargo install --locked` or `cargo build --release --locked`.

| | Windows PC | Linux |
|---|---|---|
| System | Windows 11 Home, build 26300 | GitHub-hosted `ubuntu-latest` (Ubuntu 26.04, kernel 7.0.0-azure) |
| CPU | AMD Ryzen 7 7730U, 8 cores, 16 threads | AMD EPYC 7763, 4 virtual CPUs |
| RAM | 14 GiB | 15 GiB |
| Disk | NVMe SSD (WD PC SN740, 1 TB), NTFS | virtual disk, ext4 |
| Also | Defender real-time protection on, balanced power plan, other work running | a shared virtual machine |
| Rust | 1.99.0 | 1.101.0 |
| Python | 3.12.10 | 3.14.4 |
| `du` | | uutils coreutils 0.10.0 |

The Linux numbers come from
[this run](https://github.com/Joko686/whatgrew/actions/runs/52972604991). The
"Benchmark" workflow repeats them when started by hand.

## What this does not show

- **Cold cache**, such as the first scan after a restart. Then the disk decides,
  and the order may differ.
- **Hard disks** and network drives.
- **Other file systems**: APFS, ReFS, FAT, exFAT, Btrfs, XFS. Nothing was
  measured on macOS.
- **Real folder trees.** The generated files are small and evenly spread. Large
  files, hard links, links, compressed or cloud files are missing.
- **Memory use.**
- **What the other tools offer.** `dust` and `dua` show where space is now, with
  views that whatgrew does not have. They do not compare two points in time.
