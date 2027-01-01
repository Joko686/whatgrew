"""Measures `whatgrew snap` against dust, dua and du on generated trees.

    python scripts/bench.py

Builds whatgrew and examples/sample_tree.rs, installs dust and dua into a
temporary folder, creates a tree per size and prints Markdown tables. The
temporary folder is deleted at the end. Only the standard library is needed.

To see whether a change made scanning slower, keep the program built before it:

    python scripts/bench.py --only-whatgrew --baseline OLD_WHATGREW
"""

import argparse
import json
import os
import platform
import random
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

REPOSITORY = Path(__file__).resolve().parent.parent
PACKAGES = ["du-dust@1.2.8", "dua-cli@3.2.0"]
EXE = ".exe" if os.name == "nt" else ""


def main():
    args = arguments()
    work = Path(tempfile.mkdtemp(prefix="whatgrew-bench-", dir=args.work))
    try:
        programs = prepare(args, work)
        print(versions(programs))
        for count in args.sizes:
            measure(programs, work, count, args.rounds)
    finally:
        log(f"deleting {work}")
        shutil.rmtree(work)


def arguments():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--sizes", type=int, nargs="+", default=[100_000, 500_000])
    parser.add_argument("--rounds", type=int, default=10)
    parser.add_argument("--work", help="where to create the temporary folder")
    parser.add_argument(
        "--tools", help="cargo install --root that already has dust and dua"
    )
    parser.add_argument(
        "--only-whatgrew", action="store_true", help="do not install or run dust and dua"
    )
    parser.add_argument(
        "--baseline", help="an older whatgrew to measure in turns with this one"
    )
    return parser.parse_args()


def prepare(args, work):
    """Builds and installs what is measured. Returns the path of each program."""
    cargo = ["cargo", "build", "--release", "--locked", "--quiet"]
    run(cargo, cwd=REPOSITORY)
    run(cargo + ["--example", "sample_tree"], cwd=REPOSITORY)
    metadata = run(["cargo", "metadata", "--no-deps", "--format-version", "1"], cwd=REPOSITORY)
    release = Path(json.loads(metadata)["target_directory"], "release")

    tools = Path(args.tools) if args.tools else work / "tools"
    if not args.tools and not args.only_whatgrew:
        log("installing dust and dua")
        environment = dict(os.environ, CARGO_TARGET_DIR=str(work / "tools-target"))
        install = ["cargo", "install", "--locked", "--quiet", "--root", str(tools)]
        run(install + PACKAGES, env=environment)

    programs = {
        "whatgrew": release / f"whatgrew{EXE}",
        "sample_tree": release / "examples" / f"sample_tree{EXE}",
    }
    if args.baseline:
        programs["baseline"] = Path(args.baseline).resolve()
    if not args.only_whatgrew:
        programs["dust"] = tools / "bin" / f"dust{EXE}"
        programs["dua"] = tools / "bin" / f"dua{EXE}"
    # Windows has no du of its own. Those that can be added are not comparable.
    if not args.only_whatgrew and os.name != "nt" and shutil.which("du"):
        programs["du"] = Path(shutil.which("du"))
    return {name: str(path) for name, path in programs.items()}


def versions(programs):
    lines = []
    for name in ("whatgrew", "dust", "dua", "du"):
        if name in programs:
            lines.append(run([programs[name], "--version"]).splitlines()[0])
    lines.append(run(["rustc", "--version"]).strip())
    lines.append(f"Python {platform.python_version()}")
    return "Versions: " + "; ".join(lines) + "\n"


def measure(programs, work, count, rounds):
    tree = work / f"tree-{count}"
    log(f"creating {count} files")
    run([programs["sample_tree"], "files", str(tree), str(count)])
    if os.name != "nt":
        fill(tree)
    data = work / "data"
    empty = work / "no-snapshots"

    print(f"### {count:,} files\n")
    if "dust" in programs:
        print(totals(programs, tree, data))

    commands = {
        "whatgrew snap": [programs["whatgrew"], "snap", str(tree), "--data", str(data), "-q"],
        "whatgrew snap --progress json": [
            programs["whatgrew"], "snap", str(tree), "--data", str(data), "-q",
            "--progress", "json",
        ],
        "whatgrew, scan only": [
            programs["whatgrew"], str(tree), "--data", str(empty), "--no-save", "--json", "-q",
        ],
    }  # fmt: skip
    if "baseline" in programs:
        commands["whatgrew snap, baseline"] = [
            programs["baseline"], "snap", str(tree), "--data", str(data), "-q",
        ]  # fmt: skip
    if "dust" in programs:
        commands["dust"] = [programs["dust"], "-d", "0", "-P", "-c", str(tree)]
        commands["dua"] = [programs["dua"], "aggregate", str(tree)]
    if "du" in programs:
        commands["du"] = [programs["du"], "-s", str(tree)]

    log(f"measuring {rounds} rounds")
    times = {name: [] for name in commands}
    for round_ in range(rounds + 1):
        for name, command in commands.items():
            # Every snapshot goes into an empty folder. Deleting is not timed.
            shutil.rmtree(data, ignore_errors=True)
            seconds = timed(command)
            if round_ > 0:  # the first round only warms the cache
                times[name].append(seconds)
    print(table(times, "Command"))

    measure_diff(programs, tree, data, rounds)


def measure_diff(programs, tree, data, rounds):
    """Two snapshots of the tree with changes between them, then `diff`."""
    shutil.rmtree(data, ignore_errors=True)
    snap = [programs["whatgrew"], "snap", str(tree), "--data", str(data), "-q"]
    run(snap)
    changed = change(tree)
    run(snap)

    command = [programs["whatgrew"], "diff", str(tree), "--data", str(data)]
    timed(command)
    times = {"whatgrew diff": [timed(command) for _ in range(rounds)]}

    listed = run([programs["whatgrew"], "list", "--data", str(data), "--json"])
    sizes = [snapshot["snapshot_bytes"] for snapshot in json.loads(listed)]
    print(f"Between the two snapshots: {changed}.")
    print(f"Snapshot files: {' and '.join(f'{size:,}' for size in sizes)} bytes.\n")
    print(table(times, "Command"))


def change(tree):
    """Grows, deletes and adds about 1 % of the files each, the same every time."""
    files = sorted(Path(folder, name) for folder, _, names in os.walk(tree) for name in names)
    picked = random.Random(1).sample(files, len(files) // 50)
    grown, deleted = picked[::2], picked[1::2]
    for path in grown:
        with open(path, "ab") as file:
            file.write(b"x" * 8192)
    for path in deleted:
        path.unlink()
    new = tree / "new"
    new.mkdir()
    for number in range(len(deleted)):
        Path(new, f"{number}.dat").write_bytes(b"x" * 4096)
    with open(new / "large.bin", "wb") as file:
        file.write(os.urandom(1024 * 1024) * 100)
    return (
        f"{len(grown):,} files grew, {len(deleted):,} were deleted, "
        f"{len(deleted):,} small files and one of 100 MiB were added"
    )


def fill(tree):
    """sample_tree only sets the length of a file, which leaves it without any
    space on Linux. Writing the content makes it occupy what it claims."""
    log("writing the file contents")
    block = b"x" * 16384
    for folder, _, names in os.walk(tree):
        for name in names:
            path = os.path.join(folder, name)
            with open(path, "r+b") as file:
                file.write(block[: os.fstat(file.fileno()).st_size])
    os.sync()


def totals(programs, tree, data):
    """What each tool says the tree takes, next to what this script counts."""
    files = folders = logical = clusters = on_disk = 0
    folder_lengths = folder_bytes = 0
    for folder, _, names in os.walk(tree):
        folders += 1
        found = os.stat(folder)
        folder_lengths += found.st_size
        if os.name != "nt":
            folder_bytes += found.st_blocks * 512
        for name in names:
            found = os.stat(os.path.join(folder, name))
            files += 1
            logical += found.st_size
            clusters += -(-found.st_size // 4096) * 4096
            if os.name != "nt":
                on_disk += found.st_blocks * 512

    shutil.rmtree(data, ignore_errors=True)
    run([programs["whatgrew"], "snap", str(tree), "--data", str(data), "-q"])
    listed = run([programs["whatgrew"], "list", "--data", str(data), "--json"])
    [snapshot] = json.loads(listed)

    rows = [
        ("script: file lengths", logical),
        ("script: file lengths, each rounded up to 4 KiB", clusters),
        ("script: file lengths and folder lengths", logical + folder_lengths),
    ]
    if os.name != "nt":
        rows.append(("script: allocated to files (st_blocks)", on_disk))
        rows.append(("script: allocated to files and folders", on_disk + folder_bytes))
    dust = [programs["dust"], "-d", "0", "-P", "-c", "-b", "-o", "b", str(tree)]
    dua = [programs["dua"], "--format", "bytes", "aggregate", str(tree)]
    rows += [
        ("whatgrew", snapshot["allocated_bytes"]),
        ("dust", number(run(dust))),
        ("dua", number(run(dua))),
    ]
    if "du" in programs:
        rows.append(("du", number(run([programs["du"], "-s", "-B1", str(tree)]))))

    text = f"{files:,} files in {folders:,} folders; whatgrew counted {snapshot['files']:,} files.\n\n"
    text += "| Total size according to | Bytes |\n|---|---:|\n"
    return text + "".join(f"| {name} | {size:,} |\n" for name, size in rows)


def number(output):
    """The number that starts the last line. dua lists the entries before it."""
    word = output.strip().splitlines()[-1].split()[0]
    return int(word.rstrip("Bb"))


def table(times, heading):
    text = f"| {heading} | Median | Fastest |\n|---|---:|---:|\n"
    for name, seconds in times.items():
        median = statistics.median(seconds) * 1000
        text += f"| {name} | {median:,.0f} ms | {min(seconds) * 1000:,.0f} ms |\n"
    return text


def timed(command):
    start = time.perf_counter()
    subprocess.run(command, check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    return time.perf_counter() - start


def run(command, **options):
    done = subprocess.run(
        command, check=True, stdout=subprocess.PIPE, encoding="utf-8", errors="replace", **options
    )
    return done.stdout


def log(message):
    print(message, file=sys.stderr, flush=True)


if __name__ == "__main__":
    sys.stdout.reconfigure(line_buffering=True)
    main()
