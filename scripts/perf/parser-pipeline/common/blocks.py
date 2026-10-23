#!/usr/bin/env python3
"""Block-level effect estimates for runs written by blocks.sh.

Usage: blocks.py <out-dir> [--max-sibling PERMILLE] [--event NAME]... [--quantile Q]

Each block gives one log ratio of candidate (b) over base (a): for counter blocks
r = (ln b1 + ln b2 - ln a1 - ln a2) / 2 per event, for Criterion rounds r = ln b - ln a per
benchmark id (Criterion's typical estimate: slope when present, else mean). Blocks are the
independent units, so the interval comes from their spread (Student t, 95 %), never from the
samples inside one process. A block is excluded only for an external reason, reported with it:
missing data, a multiplexed counter, or the SMT sibling busier than --max-sibling for the block.
Unfavourable counters never exclude a block.
"""
import csv
import json
import math
import sys
from pathlib import Path
from archive_paths import output_path

# Two-sided 95 % Student t quantiles; beyond 30 degrees of freedom the normal value is close enough.
T95 = [12.706, 4.303, 3.182, 2.776, 2.571, 2.447, 2.365, 2.306, 2.262, 2.228, 2.201, 2.179, 2.160, 2.145,
       2.131, 2.120, 2.110, 2.101, 2.093, 2.086, 2.080, 2.074, 2.069, 2.064, 2.060, 2.056, 2.052, 2.048,
       2.045, 2.042]


def trace(*parts):
    print('TRACE blocks.py', *parts, file=sys.stderr)


def counters(path):
    """Event -> value of one perf stat CSV, and the events perf had to scale."""
    values, scaled = {}, []
    if path.exists():
        with path.open() as stream:
            rows = list(csv.reader(stream))
    else:
        table = next((parent / 'counter-runs.tsv' for parent in path.parents
                      if (parent / 'counter-runs.tsv').exists()), None)
        if table is None:
            raise FileNotFoundError(path)
        key = path.relative_to(table.parent).as_posix()
        with table.open() as stream:
            rows = [next(csv.reader([row['csv_row']])) for row in csv.DictReader(stream, delimiter='\t')
                    if row['file'] == key]
        if not rows:
            raise FileNotFoundError(path)
    for row in rows:
        if len(row) <= 2 or not row[0] or row[0].startswith('#'):
            continue
        event = row[2].split(':ctxparse_')[0]
        try:
            values[event] = float(row[0])
        except ValueError:
            scaled.append(f'{event} not counted')
            continue
        if len(row) > 4 and row[4] and float(row[4]) < 100:
            scaled.append(f'{event} running {row[4]}%')
    return values, scaled


def stat_block(block):
    """Per-event log ratio of one counter block, or the reason it is excluded."""
    per_label, problems = {}, []
    for label in ('a1', 'a2', 'b1', 'b2'):
        base_csv, run_csv = block / 'stat' / f'{label}.base.csv', block / 'stat' / f'{label}.run.csv'
        try:
            base, scaled_base = counters(base_csv)
            run, scaled_run = counters(run_csv)
        except FileNotFoundError:
            return None, [f'missing {label} counters']
        problems += [f'{label}: {item}' for item in scaled_base + scaled_run]
        iterations = run.get('probe_parser', 0) - base.get('probe_parser', 0)
        if iterations <= 0:
            return None, [f'{label}: no iterations']
        per_label[label] = {event: (run[event] - base.get(event, 0)) / iterations for event in run
                            if event != 'probe_parser'}
    ratios = {}
    for event in per_label['a1']:
        values = [per_label[label].get(event, 0) for label in ('a1', 'a2', 'b1', 'b2')]
        if min(values) <= 0:
            continue
        a1, a2, b1, b2 = (math.log(value) for value in values)
        ratios[event] = ((b1 + b2 - a1 - a2) / 2, abs(a1 - a2))
    return ratios, problems


def typical(path, quantile):
    """Criterion's slope (else mean), or with a quantile the per-iteration time at that quantile of the
    samples: interference only ever slows a sample down, so a low quantile drops the bursts."""
    if quantile is None:
        estimates = json.loads(path.read_text())
        slope = estimates.get('slope')
        return (slope or estimates['mean'])['point_estimate']
    sample = json.loads((path.parent / 'sample.json').read_text())
    per_iteration = sorted(time / iters for time, iters in zip(sample['times'], sample['iters']))
    return per_iteration[min(len(per_iteration) - 1, int(quantile * len(per_iteration)))]


def crit_block(block, quantile):
    """Per-benchmark log ratio of one Criterion round, or the reason it is excluded."""
    found = {}
    for label in ('a', 'b'):
        for estimates in (block / 'crit' / f'crit-{label}').glob(f'**/{label}/estimates.json'):
            bench = estimates.parent.parent.relative_to(block / 'crit' / f'crit-{label}').as_posix()
            found.setdefault(bench, {})[label] = typical(estimates, quantile)
    ratios = {bench: (math.log(pair['b']) - math.log(pair['a']), 0.0) for bench, pair in found.items()
              if 'a' in pair and 'b' in pair}
    return (ratios, []) if ratios else (None, ['no paired Criterion estimates'])


def summarize(values):
    n = len(values)
    mean = sum(values) / n
    if n < 2:
        return mean, float('nan'), float('nan')
    sd = math.sqrt(sum((value - mean) ** 2 for value in values) / (n - 1))
    half = (T95[n - 2] if n - 2 < len(T95) else 1.96) * sd / math.sqrt(n)
    return mean, sd, half


def pct(value):
    return 100 * (math.exp(value) - 1)


def main(argv):
    if not argv or argv[0] == '--help':
        print(__doc__, file=sys.stderr)
        return 0
    out, rest = (output_path('-', 'blocks') if argv[0] == '-' else Path(argv[0])), argv[1:]
    max_sibling, events, quantile = 10.0, [], None
    while rest:
        flag = rest.pop(0)
        if flag == '--max-sibling':
            max_sibling = float(rest.pop(0))
        elif flag == '--quantile':
            quantile = float(rest.pop(0))
        elif flag == '--event':
            events.append(rest.pop(0))
        else:
            trace('FAILED unknown option', flag)
            return 2
    accepted, rejected = {}, []
    compact = out / 'rounds.tsv'
    compact_blocks = {}
    if compact.exists():
        with compact.open() as stream:
            for row in csv.DictReader(stream, delimiter='\t'):
                compact_blocks.setdefault(row['block'], []).append(row)
    blocks = sorted(set(out.glob('block-*')) | {out / name for name in compact_blocks},
                    key=lambda path: int(path.name.split('-')[1]))
    for block in blocks:
        mode = 'crit' if block.name in compact_blocks else ('stat' if (block / 'stat').exists()
                or any((parent / 'counter-runs.tsv').exists() for parent in block.parents) else 'crit')
        if mode == 'crit' and block.name in compact_blocks:
            if quantile is not None:
                trace('FAILED compact archive has no raw samples for --quantile')
                return 2
            ratios = {row['benchmark']: (math.log(float(row['b_ns'])) - math.log(float(row['a_ns'])), 0.0)
                      for row in compact_blocks[block.name]}
            problems = []
        else:
            ratios, problems = stat_block(block) if mode == 'stat' else crit_block(block, quantile)
        sibling = block / 'sibling.txt'
        if sibling.exists():
            busy, total = (int(field) for field in sibling.read_text().split())
            permille = 1000 * busy / total if total else float('inf')
            if permille > max_sibling:
                problems.append(f'sibling {permille:.1f} permille > {max_sibling}')
        elif block.name in compact_blocks and compact_blocks[block.name][0]['sibling_total']:
            row = compact_blocks[block.name][0]
            permille = 1000 * int(row['sibling_busy']) / int(row['sibling_total'])
            if permille > max_sibling:
                problems.append(f'sibling {permille:.1f} permille > {max_sibling}')
        else:
            problems.append('no sibling ticks')
        if ratios is None or problems:
            rejected.append((block.name, problems))
            continue
        for key, ratio in ratios.items():
            accepted.setdefault(key, []).append((block.name, *ratio))
    print(f'# {out}: {len(blocks)} blocks, {len(rejected)} excluded '
          f'(sibling limit {max_sibling} permille)')
    print(f'{"metric":<44} {"n":>3} {"change":>9} {"95% CI":>21} {"block sd":>9} {"A1/A2 sd":>9}')
    for key in sorted(accepted):
        if events and key not in events:
            continue
        rows = accepted[key]
        mean, sd, half = summarize([row[1] for row in rows])
        drift = summarize([row[2] for row in rows])[0] if rows[0][2] else float('nan')
        interval = f'[{pct(mean - half):+.2f}%, {pct(mean + half):+.2f}%]' if not math.isnan(half) else 'n/a'
        print(f'{key:<44} {len(rows):>3} {pct(mean):>+8.2f}% {interval:>21} {100 * sd:>8.2f}% {100 * drift:>8.2f}%')
    for name, problems in rejected:
        print(f'excluded {name}: {"; ".join(problems)}')
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
