#!/usr/bin/env python3
"""Hot-code footprint of perf samples, at the granularity of the Zen 3 op cache.

The Zen 3 op cache holds 4K ops in 64 sets x 8 ways; a line caches ops of one 64-byte
aligned code window and the set comes from address bits [11:6], so windows 4 KiB apart
compete for the same 8 ways. This script maps every user-space sample IP to its 64-byte
window and reports how many windows carry the samples, how they spread over the 64 sets,
and which symbols own the hot windows. PIE bases are page aligned, so runtime addresses
keep the set bits of the file layout.

Usage: hot-footprint.py <label>=<perf.data> [<label>=<perf.data> ...]
       [--coverage 0.99] [--symbols 12]
"""

import argparse
import collections
import subprocess
import sys
from archive_paths import repo_root

WINDOW = 64
SETS = 64
WAYS = 8


def trace(message):
    print(f"[hot-footprint] {message}", file=sys.stderr, flush=True)


def samples(path):
    """Yields (ip, symbol, dso) for each sample; perf script prints `ip sym (dso)`."""
    command = ["perf", "script", "-i", path, "-F", "ip,sym,dso", "--no-inline"]
    trace(f"run: {' '.join(command)}")
    result = subprocess.run(command, capture_output=True, text=True, timeout=200, check=False)
    if result.returncode != 0:
        trace(f"FAILED perf script exit={result.returncode}: {result.stderr.strip()[:400]}")
        raise SystemExit(1)
    parsed = skipped = 0
    for line in result.stdout.splitlines():
        fields = line.split(None, 1)
        if not fields:
            continue
        try:
            ip = int(fields[0], 16)
        except ValueError:
            skipped += 1
            continue
        rest = fields[1] if len(fields) > 1 else ""
        dso = rest[rest.rfind("(") + 1 : -1] if rest.endswith(")") else "?"
        symbol = rest[: rest.rfind("(")].strip() if "(" in rest else rest.strip()
        parsed += 1
        yield ip, symbol or "[unknown]", dso
    trace(f"path={path} parsed={parsed} skipped={skipped}")


def analyse(label, path, coverage, top):
    windows = collections.Counter()
    owner = {}
    for ip, symbol, dso in samples(path):
        # Kernel addresses cannot appear with :u events; keep the guard for mixed recordings.
        if ip >= 1 << 63:
            continue
        window = ip // WINDOW
        windows[window] += 1
        owner.setdefault(window, (symbol, dso))
    total = sum(windows.values())
    if total == 0:
        trace(f"FAILED label={label} has no user samples")
        raise SystemExit(1)

    # Step 1: the smallest set of windows that carries `coverage` of the samples.
    ranked = windows.most_common()
    hot, running = [], 0
    marks = {0.5: None, 0.9: None, 0.95: None, 0.99: None}
    for index, (window, count) in enumerate(ranked, 1):
        running += count
        for mark in marks:
            if marks[mark] is None and running >= mark * total:
                marks[mark] = index
        if running - count < coverage * total:
            hot.append(window)

    # Step 2: how the hot windows land in the op-cache sets (bits [11:6]).
    per_set = collections.Counter(window % SETS for window in hot)
    occupancy = collections.Counter(per_set[s] for s in range(SETS))
    crowded = sum(1 for s in range(SETS) if per_set[s] > WAYS)

    # Step 3: the symbols that own the hot windows.
    by_symbol = collections.Counter()
    samples_by_symbol = collections.Counter()
    for window in hot:
        symbol, dso = owner[window]
        by_symbol[(symbol, dso)] += 1
        samples_by_symbol[(symbol, dso)] += windows[window]

    print(f"== {label}  ({path})")
    print(f"samples={total} distinct_windows={len(windows)}")
    print("windows covering 50/90/95/99% of samples: " + " / ".join(str(marks[m]) for m in (0.5, 0.9, 0.95, 0.99)))
    print(f"hot set (coverage {coverage:.2%}): {len(hot)} windows = {len(hot) * WINDOW} code bytes")
    print(
        "hot windows per op-cache set: max={} mean={:.2f} sets>8ways={} histogram={}".format(
            max(per_set.values(), default=0),
            len(hot) / SETS,
            crowded,
            dict(sorted(occupancy.items())),
        )
    )
    print(f"top symbols by hot windows (windows, share of samples):")
    for (symbol, dso), count in by_symbol.most_common(top):
        share = samples_by_symbol[(symbol, dso)] / total
        print(f"  {count:5d}  {share:7.2%}  {symbol[:90]}  [{dso.rsplit('/', 1)[-1]}]")
    return len(hot)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("pairs", nargs="+", help="label=perf.data")
    parser.add_argument("--coverage", type=float, default=0.99)
    parser.add_argument("--symbols", type=int, default=12)
    arguments = parser.parse_args()
    root = repo_root()
    for pair in arguments.pairs:
        label, _, path = pair.partition("=")
        if not path:
            trace(f"FAILED expected label=perf.data, got {pair!r}")
            raise SystemExit(2)
        analyse(label, str(root / path), arguments.coverage, arguments.symbols)


if __name__ == "__main__":
    main()
