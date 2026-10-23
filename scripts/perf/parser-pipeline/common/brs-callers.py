#!/usr/bin/env python3
"""Aggregate the call sites of one function from an AMD BRS (branch-brs -b) perf.data.

Every BRS entry whose target is `<target>+0x0` is a call (or tail jump) into the target. The
branch source inside the profiled binary is mapped back to its file vaddr through the binary's
PERF_RECORD_MMAP2 base and resolved with addr2line's inline chain.

Counts are call counts, not cost: a cheap call made often outweighs an expensive rare one.

Usage: brs-callers.py <perf.data> <binary> <target-symbol-regex> [--depth N] [--top N]
"""

import argparse
import collections
import os
import re
import subprocess
import sys
from archive_paths import repo_root

ADDR2LINE = os.environ.get('ADDR2LINE', 'addr2line')


def trace(message):
    print(f"[brs-callers] {message}", file=sys.stderr, flush=True)


def run(command, timeout):
    trace("run: " + " ".join(command))
    try:
        result = subprocess.run(command, capture_output=True, text=True, timeout=timeout, check=False)
    except subprocess.TimeoutExpired:
        trace(f"timeout after {timeout}s: {command[0]}")
        raise
    if result.returncode != 0:
        trace(f"exit {result.returncode}: {result.stderr.strip()[:500]}")
        raise SystemExit(1)
    return result.stdout


def binary_base(data, binary):
    """The runtime start of the binary's first executable mapping (file offset 0)."""
    events = run(["perf", "script", "-i", data, "--show-mmap-events", "-F", "comm"], 200)
    pattern = re.compile(r"\[(0x[0-9a-f]+)\((0x[0-9a-f]+)\) @ (0x[0-9a-f]+|0) .*\]: r-xp (\S+)$")
    for line in events.splitlines():
        match = pattern.search(line)
        if match and match.group(4).endswith(binary.split("/")[-1]) and int(match.group(3), 16) == 0:
            base = int(match.group(1), 16)
            trace(f"base {base:#x} from: {line.strip()[:160]}")
            return base
    trace("no r-xp mapping at offset 0 for the binary")
    raise SystemExit(1)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("data")
    parser.add_argument("binary")
    parser.add_argument("target")
    parser.add_argument("--depth", type=int, default=3, help="inline frames kept per call site")
    parser.add_argument("--top", type=int, default=25)
    arguments = parser.parse_args()
    root = repo_root()
    arguments.data = str(root / arguments.data)
    arguments.binary = str(root / arguments.binary)

    # Step 1: Pair each entry's symbolic and raw form; both scripts print the same entries in order.
    base = binary_base(arguments.data, arguments.binary)
    # Demangled symbols may hold spaces, so symbolic entries are cut at their fixed flag tail
    # (`/M/X/A/cycles/type/spec`) rather than at whitespace.
    entry = re.compile(r"\s*(.+?/.+?/[-MP]/[-X]/[-A]/\d+/[^/\s]*/\S*)")

    def entries(field):
        lines = run(["perf", "script", "-i", arguments.data, "-F", field], 230).splitlines()
        return [entry.findall(line) for line in lines if line.strip()]

    symbolic_lines = entries("brstacksym")
    raw_lines = entries("brstack")
    if len(symbolic_lines) != len(raw_lines):
        trace(f"sample count mismatch: symbolic {len(symbolic_lines)} raw {len(raw_lines)}")
        raise SystemExit(1)
    symbolic = []
    raw = []
    for index, (sym_line, raw_line) in enumerate(zip(symbolic_lines, raw_lines)):
        if len(sym_line) != len(raw_line):
            trace(f"sample {index}: entry count mismatch {len(sym_line)} vs {len(raw_line)}; skipped")
            continue
        symbolic.extend(sym_line)
        raw.extend(raw_line)
    trace(f"{len(raw)} branch entries in {len(raw_lines)} samples")

    # Step 2: Keep calls into the target whose source lies in the binary's text.
    target = re.compile(arguments.target)
    sources = collections.Counter()
    fields = re.compile(r"(.+?)/(.+?)/[-MP]/[-X]/[-A]/")
    for sym_entry, raw_entry in zip(symbolic, raw):
        sym_fields = fields.match(sym_entry)
        raw_fields = raw_entry.split("/")
        if sym_fields is None or len(raw_fields) < 2:
            continue
        to_symbol = sym_fields.group(2)
        if not to_symbol.endswith("+0x0") or not target.search(to_symbol[: -len("+0x0")]):
            continue
        source = int(raw_fields[0], 16) - base
        if 0 <= source < 1 << 32:
            sources[source] += 1
    total = sum(sources.values())
    trace(f"{total} calls from {len(sources)} distinct source addresses")
    if not total:
        return

    # Step 3: Resolve the inline chain of every source address once.
    addresses = sorted(sources)
    resolved = run(
        [ADDR2LINE, "-e", arguments.binary, "-a", "-f", "-C", "-i"] + [f"{address:#x}" for address in addresses],
        230,
    ).splitlines()
    chains = {}
    current = None
    frames = []
    for line in resolved:
        if line.startswith("0x") and all(character in "0123456789abcdefx" for character in line):
            if current is not None:
                chains[current] = frames
            current = int(line, 16)
            frames = []
        else:
            frames.append(line)
    if current is not None:
        chains[current] = frames

    # Step 4: Aggregate by the innermost frames (function, file:line pairs from addr2line).
    sites = collections.Counter()
    for address, count in sources.items():
        frames = chains.get(address, [])
        pairs = [f"{frames[index]} @ {frames[index + 1].split('/')[-1]}" for index in range(0, len(frames) - 1, 2)]
        sites[" <- ".join(pairs[: arguments.depth]) or f"{address:#x}"] += count
    print(f"# calls into /{arguments.target}/: {total}")
    for site, count in sites.most_common(arguments.top):
        print(f"{count:8d} {100 * count / total:5.1f}%  {site}")


if __name__ == "__main__":
    main()
