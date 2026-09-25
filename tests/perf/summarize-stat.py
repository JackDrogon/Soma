#!/usr/bin/env python3
"""Summarize profile-cli-roundtrip.sh --mode stat runs, per run and as the mean per label.

CLI loops (--count N): server instructions, cycles, task-clock and context
switches, and client instructions and task-clock, each divided by N, i.e. the
cost of one CLI round trip. --load throughput runs: server totals over the drain
plus its duration from throughput-ns.txt.

Usage: summarize-stat.py [LABEL=]RUN_DIR...
A run without LABEL= is labelled with the first 12 hex digits of its binary SHA-256.
"""

import re
import sys
from pathlib import Path
from statistics import fmean

# `perf stat -o` lines: "  112.74 msec task-clock", "  2,252  context-switches".
COUNTER_LINE = re.compile(r"^\s*([0-9][0-9,]*(?:\.[0-9]+)?)\s+(?:msec\s+)?([a-z-]+)")
COUNTERS = ("task-clock", "cycles", "instructions", "context-switches")
# (field, format spec, unit suffix) per kind of run, in print order.
FIELDS = {
    "cli": (
        ("server_instr", ".0f", "k"),
        ("server_cyc", ".0f", "k"),
        ("server_us", ".0f", ""),
        ("server_cs", ".1f", ""),
        ("client_instr", ".3f", "M"),
        ("client_ms", ".3f", ""),
    ),
    "throughput": (
        ("server_instr", ".1f", "M"),
        ("cycles", ".1f", "M"),
        ("task_ms", ".1f", ""),
        ("cs", ".0f", ""),
        ("duration_ms", ".1f", ""),
    ),
}


def read_counters(path):
    counters = {}
    for line in path.read_text(encoding="utf-8").splitlines():
        match = COUNTER_LINE.match(line)
        if match and match.group(2) in COUNTERS:
            counters[match.group(2)] = float(match.group(1).replace(",", ""))
    missing = [name for name in COUNTERS if name not in counters]
    if missing:
        raise SystemExit(f"{path}: counters missing or not counted: {', '.join(missing)}")
    return counters


def read_setup(run_dir):
    """The key=value fields of the script's `stage=setup` trace line."""
    for line in (run_dir / "trace.log").read_text(encoding="utf-8").splitlines():
        fields = dict(token.split("=", 1) for token in line.split()[1:] if "=" in token)
        if fields.get("stage") == "setup":
            return fields
    raise SystemExit(f"{run_dir}: trace.log has no stage=setup line")


def read_run(spec):
    label, separator, path = spec.rpartition("=")
    run_dir = Path(path)
    setup = read_setup(run_dir)
    if setup.get("mode") != "stat":
        raise SystemExit(f"{run_dir}: mode={setup.get('mode')}, only --mode stat runs have counters")
    if not separator:
        label = (run_dir / "binary.sha256").read_text(encoding="ascii").split()[0][:12]
    server = read_counters(run_dir / "server.stat")

    if setup["load"] == "throughput":
        durations = (run_dir / "throughput-ns.txt").read_text(encoding="ascii").split()
        if len(durations) != 1:
            raise SystemExit(f"{run_dir}: expected one throughput duration, found {len(durations)}")
        values = {
            "server_instr": server["instructions"] / 1e6,
            "cycles": server["cycles"] / 1e6,
            "task_ms": server["task-clock"],
            "cs": server["context-switches"],
            "duration_ms": int(durations[0]) / 1e6,
        }
        return {"name": run_dir.name, "label": label, "kind": "throughput", "values": values}

    count = int(setup["count"])
    clients = read_counters(run_dir / "clients.stat")
    values = {
        "server_instr": server["instructions"] / count / 1e3,
        "server_cyc": server["cycles"] / count / 1e3,
        "server_us": server["task-clock"] / count * 1e3,
        "server_cs": server["context-switches"] / count,
        "client_instr": clients["instructions"] / count / 1e6,
        "client_ms": clients["task-clock"] / count,
    }
    return {"name": run_dir.name, "label": label, "kind": "cli", "values": values}


def render(kind, values):
    return " ".join(f"{name}={values[name]:{spec}}{suffix}" for name, spec, suffix in FIELDS[kind])


def main(argv=None):
    argv = sys.argv[1:] if argv is None else argv
    if not argv:
        raise SystemExit(__doc__)
    runs = [read_run(spec) for spec in argv]
    kinds = {run["kind"] for run in runs}
    if len(kinds) != 1:
        raise SystemExit("cannot mix CLI-loop and --load throughput runs in one summary")
    kind = kinds.pop()

    for run in runs:
        print(f"{run['name']:30s} {render(kind, run['values'])}")
    labels = dict.fromkeys(run["label"] for run in runs)
    for label in labels:
        grouped = [run["values"] for run in runs if run["label"] == label]
        means = {name: fmean(values[name] for values in grouped) for name, _, _ in FIELDS[kind]}
        print(f"MEAN {label:20s} {render(kind, means)}  (n={len(grouped)})")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
