#!/usr/bin/env python3
"""Read archived estimates and print descriptive ratios; never run a benchmark or write files."""

import argparse
import csv
import math
import os
from pathlib import Path
import subprocess
import sys


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.parse_args()
    print("TRACE locate repository", file=sys.stderr)
    root = Path(subprocess.check_output(
        ["git", "-C", str(Path(__file__).resolve().parent), "rev-parse", "--show-toplevel"],
        env={**os.environ, "GIT_MASTER": "1"}, text=True, timeout=5,
    ).strip())
    archive = root / "scripts/perf/parser-pipeline"
    for topic, filename, key, before, after in [
        ("recursive-descent-rewrite", "criterion.csv", "workload", "table_us", "descent_us"),
        ("explicit-stack-traversal", "lifecycle.csv", "phase", "before_us", "after_us"),
        ("command-tree-allocation-cuts", "lifecycle.csv", "phase", "before_us", "after_us"),
    ]:
        path = archive / topic / "data" / filename
        print(f"TRACE read {path.relative_to(root)}", file=sys.stderr)
        with path.open(newline="") as handle:
            rows = list(csv.DictReader(handle))
        for row in rows:
            old, new = float(row[before]), float(row[after])
            if not all(math.isfinite(value) and value > 0 for value in (old, new)):
                raise ValueError(f"invalid estimate: {path}: {row}")
            print(f"{topic} {row[key]} {row.get('depth', '')}: {old:.6g} -> {new:.6g} us; {(new / old - 1) * 100:+.2f}%")
    path = archive / "recursive-descent-rewrite/data/differential.csv"
    print(f"TRACE read {path.relative_to(root)}", file=sys.stderr)
    with path.open(newline="") as handle:
        rows = list(csv.DictReader(handle))
    for field in ("compared", "mismatches", "deep", "memory_exhausted"):
        print(f"differential {field}={sum(int(row[field]) for row in rows)}")
    print("TRACE completed; ratios are descriptive, not significance tests", file=sys.stderr)


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, KeyError, subprocess.SubprocessError) as error:
        print(f"TRACE failed: {type(error).__name__}: {error}", file=sys.stderr)
        raise SystemExit(1) from error
