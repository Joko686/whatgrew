"""Checks that a built whatgrew runs: its version, then scan, change, scan.

Usage: python smoke.py BINARY VERSION
"""

import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path

MIB = 1024 * 1024


def main():
    binary, version = Path(sys.argv[1]).resolve(), sys.argv[2]

    reported = run(binary, "--version").strip()
    check(reported == f"whatgrew {version}", f"--version printed {reported!r}")

    with tempfile.TemporaryDirectory() as temp:
        tree = Path(temp, "tree")
        data = Path(temp, "data")
        write(tree / "docs" / "notes.txt", 2000)
        write(tree / "cache" / "old.bin", 2 * MIB)

        first = scan(binary, tree, data)
        check(first["to"]["files"] == 2, f"first scan found {first['to']['files']} files")
        check(first["complete"], "first scan skipped folders")

        write(tree / "cache" / "new.bin", 5 * MIB)

        second = scan(binary, tree, data)
        check(second["to"]["files"] == 3, f"second scan found {second['to']['files']} files")
        check(second["net_bytes"] >= 5 * MIB, f"grew by only {second['net_bytes']} bytes")
        paths = [Path(row["path"]).parts[-2:] for row in second["changes"]]
        check(("cache", "new.bin") in paths, f"new file is not in the changes: {paths}")

    print(f"smoke test passed: {reported}")


def scan(binary, tree, data):
    document = json.loads(run(binary, str(tree), "--data", str(data), "--json"))
    check(document["schema"] == 1, f"unknown schema {document['schema']}")
    return document


def run(binary, *args):
    return subprocess.run(
        [binary, *args], check=True, stdout=subprocess.PIPE, encoding="utf-8"
    ).stdout


def write(path, size):
    """Random content, so that a compressing file system keeps the size."""
    path.parent.mkdir(parents=True, exist_ok=True)
    with open(path, "wb") as file:
        file.write(os.urandom(size))
        file.flush()
        os.fsync(file.fileno())


def check(passed, message):
    if not passed:
        sys.exit(f"smoke test failed: {message}")


if __name__ == "__main__":
    main()
