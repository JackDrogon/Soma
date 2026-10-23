#!/usr/bin/env python3
"""Per-source-line cycles per iteration of frozen parser bench binaries built with line tables.

Usage: line-profile.py <out-dir> <seconds> <filter> <label>=<bin>... [--top N] [--rounds N]
       [--event cycles|ibs-ops] [--probe '<demangled once-per-iteration symbol>']

For each binary, on one CPU and under the shared timing lock:
  1. a uprobe on `Context::parse` (called once per iteration: PARSE_ONLY|NO_ALIAS) counts iterations;
  2. `perf record` samples `cycles:u` every PERIOD cycles plus the probe, for a `^nomatch$` run
     (process start + preflight) and a `--profile-time` run of <filter>;
  3. sample IPs are resolved with gimli addr2line (`-f -C -i`, inline chains) and summed per innermost
     source line; run minus base, times PERIOD, divided by the iteration delta, gives cycles/iteration.
Writes <out-dir>/<label>.lines.tsv and prints a comparison table (kcycles per iteration).

`--event ibs-ops` samples with IBS op instead (`ibs_op/cnt_ctl=1,swfilt=1/u`, one tagged op per
500,000 dispatched ops, zero-skid IPs): the table then counts dispatched ops per iteration, i.e. where
the work goes rather than where the time goes.
"""
import collections
import fcntl
import os
import re
import subprocess
import sys
from pathlib import Path
from archive_paths import output_path, repo_root

ADDR2LINE = os.environ.get('ADDR2LINE', 'addr2line')
PERIOD = 100003
CPU = os.environ.get('CPU', '7')
SIBLING_LIMIT = 0.05
# perf event, the substring that marks its sample lines in `perf script`, and its sample period.
# IBS tags ops at a far higher rate than cycles overflow, so it samples sparser to stay unthrottled.
EVENTS = {
    'cycles': (f'cpu/cpu-cycles,period={PERIOD}/u', 'cycles', PERIOD),
    'ibs-ops': ('ibs_op/cnt_ctl=1,swfilt=1/u', 'ibs_op', 500_000),
}


def trace(*parts):
    print('TRACE line-profile', *parts, file=sys.stderr, flush=True)


def run(argv, timeout, **kwargs):
    trace('run', ' '.join(str(a) for a in argv)[:200])
    result = subprocess.run(argv, timeout=timeout, capture_output=True, **kwargs)
    if result.returncode != 0:
        trace('FAILED', result.returncode, result.stderr[-2000:])
        raise SystemExit(1)
    return result


def parse_symbol(binary, symbol):
    """Address of the out-of-line function called once per benchmark iteration."""
    out = run(['nm', '-C', binary], 60, text=True).stdout
    for line in out.splitlines():
        if line.endswith(f' {symbol}'):
            return line.split()[0]
    trace('FAILED no', symbol, 'in', binary)
    raise SystemExit(1)


def sibling_cpus():
    path = Path(f'/sys/devices/system/cpu/cpu{CPU}/topology/thread_siblings_list')
    siblings = set()
    for part in path.read_text().strip().split(','):
        first, _, last = part.partition('-')
        siblings.update(range(int(first), int(last or first) + 1))
    return sorted(siblings - {int(CPU)})


def cpu_times(cpus):
    """(busy, total) jiffies summed over `cpus` from /proc/stat."""
    busy = total = 0
    for line in Path('/proc/stat').read_text().splitlines():
        name, *fields = line.split()
        if name.startswith('cpu') and name[3:].isdigit() and int(name[3:]) in cpus:
            values = [int(v) for v in fields]
            idle = values[3] + values[4]
            total += sum(values[:8])
            busy += sum(values[:8]) - idle
    return busy, total


def record(out, label, binary, kind, bench_filter, extra, event):
    """Returns the sample counts, probe calls and the SMT sibling's busy share during the run."""
    data = out / f'{label}.{kind}.data'
    crit = out / f'crit-{label}-{kind}'
    siblings = sibling_cpus()
    busy_before, total_before = cpu_times(siblings)
    spec, tag, period = EVENTS[event]
    # IBS takes its period from -c; the cycles spec carries its own, so -c only applies to IBS.
    period = ['-c', str(period)] if event == 'ibs-ops' else []
    run(['sudo', '-n', 'perf', 'record', '-q', '-o', str(data),
         '-e', spec, *period, '-e', f'probe_parser:ctxparse_{label}',
         '--', 'taskset', '-c', CPU, 'env', f'SOMA_CRITERION_OUT={crit}', 'timeout', '120s',
         binary, '--bench', bench_filter, *extra], 150)
    busy_after, total_after = cpu_times(siblings)
    sibling_busy = (busy_after - busy_before) / max(total_after - total_before, 1)
    run(['sudo', '-n', 'chown', '-R', f'{os.getuid()}:{os.getgid()}', str(out)], 30)
    run(['sudo', '-n', 'rm', '-rf', str(crit)], 30)
    script = run(['perf', 'script', '-i', str(data), '-F', 'event,ip,sym,dso,dsoff'], 120, text=True).stdout
    # Samples in the binary are keyed by file offset (it is PIE); others by `library:symbol`.
    ips, calls = collections.Counter(), 0
    own = f'({binary}+0x'
    for line in script.splitlines():
        if 'ctxparse_' in line:
            calls += 1
        elif tag not in line:
            continue
        elif own in line:
            ips[int(line.rsplit('+0x', 1)[1].rstrip(')'), 16)] += 1
        else:
            match = re.search(r'^\S+\s+[0-9a-f]+\s+(.*?)\s+\(([^)+]+)', line)
            symbol, dso = (match.group(1), Path(match.group(2)).name) if match else ('?', '?')
            ips[f'{dso}:{symbol}'] += 1
    trace('recorded', label, kind, 'samples', sum(ips.values()), 'calls', calls,
          'sibling_busy', f'{sibling_busy:.3f}')
    return ips, calls, sibling_busy


def file_to_vaddr(binary):
    """Maps a file offset in an executable LOAD segment to its virtual address."""
    segments = []
    for line in run(['readelf', '-lW', binary], 30, text=True).stdout.splitlines():
        fields = line.split()
        if fields and fields[0] == 'LOAD':
            offset, vaddr, size = int(fields[1], 16), int(fields[2], 16), int(fields[4], 16)
            segments.append((offset, vaddr, size))

    def convert(offset):
        for start, vaddr, size in segments:
            if start <= offset < start + size:
                return offset - start + vaddr
        return offset
    return convert


def resolve(binary, addresses):
    """innermost `function @ file:line` and outermost function for every address."""
    text = '\n'.join(f'{a:#x}' for a in addresses) + '\n'
    out = run([ADDR2LINE, '-e', binary, '-a', '-f', '-C', '-i'], 120, input=text, text=True).stdout
    frames, current, result = [], None, {}
    lines = out.splitlines()
    index = 0
    while index < len(lines):
        line = lines[index]
        if re.fullmatch(r'0x[0-9a-f]+', line):
            if current is not None:
                result[current] = frames
            current, frames = int(line, 16), []
            index += 1
            continue
        function, location = line, lines[index + 1] if index + 1 < len(lines) else '??:0'
        location = re.sub(r'^.*?/(src|benches|library|registry/src/[^/]+)/', r'\1/', location)
        frames.append((function, location))
        index += 2
    if current is not None:
        result[current] = frames
    named = {}
    for address, frames in result.items():
        inner_function, inner_location = frames[0] if frames else ('??', '??:0')
        short = re.sub(r'<(\w+::)*', '<', inner_function)
        short = re.sub(r'^(\w+::)+', '', short)
        named[address] = f'{inner_location}  [{short[:60]}]'
    return named


def take_option(args, name, default, convert=str, repeat=False):
    values = []
    while name in args:
        position = args.index(name)
        values.append(convert(args[position + 1]))
        del args[position:position + 2]
    if repeat:
        return values
    return values[-1] if values else default


def shifted(label, name, shifts):
    """Renumbers lines of a variant whose source has extra lines, so variants line up by code."""
    match = re.match(r'(.*?):(\d+)(  \[.*)$', name)
    if not match:
        return name
    path, line, rest = match.group(1), int(match.group(2)), match.group(3)
    for shift_label, file_part, after, count in shifts:
        if shift_label == label and file_part in path and line > after:
            if line <= after + count:
                return f'{path}:{after}+{line - after}(only {label}){rest}'
            line -= count
    return f'{path}:{line}{rest}'


def function_of(name):
    return name.split('  [', 1)[1].rstrip(']') if '  [' in name else name


def main():
    args = sys.argv[1:]
    if not args or args[0] == '--help':
        print(__doc__)
        return
    top = take_option(args, '--top', 30, int)
    rounds = take_option(args, '--rounds', 1, int)
    event = take_option(args, '--event', 'cycles')
    # Groups whose iterations do not parse (print/copy/drop) count iterations on another function.
    probe = take_option(args, '--probe', '<parser::command::parser::Context>::parse')
    if event not in EVENTS:
        trace(f'FAILED unknown --event {event}; known: {", ".join(EVENTS)}')
        raise SystemExit(2)
    # --shift label:file-part:after-line:count — `count` lines were inserted after `after-line`.
    shifts = [(s.split(':')[0], s.split(':')[1], int(s.split(':')[2]), int(s.split(':')[3]))
              for s in take_option(args, '--shift', None, repeat=True)]
    out, seconds, bench_filter, pairs = output_path(args[0], 'line-profile'), args[1], args[2], args[3:]
    out.mkdir(parents=True, exist_ok=True)
    out = out.resolve()
    lock_dir = repo_root() / '_ref/tmp'
    lock_dir.mkdir(parents=True, exist_ok=True)
    lock = open(lock_dir / f'bench-cpu{CPU}.lock', 'w')
    try:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BlockingIOError:
        trace(f'FAILED cpu={CPU} is busy with another timing run')
        raise SystemExit(1)

    # Step 1: rounds alternate the binaries so drift hits every variant alike.
    labels = [pair.split('=', 1)[0] for pair in pairs]
    samples = {label: [] for label in labels}
    disturbed = []
    for round_index in range(rounds):
        for pair in pairs:
            label, binary = pair.split('=', 1)
            tag = f'{label}.r{round_index}'
            address = parse_symbol(binary, probe)
            run(['sudo', '-n', 'perf', 'probe', '-q', '-x', binary, '-a', f'ctxparse_{label}=0x{address}'], 60)
            try:
                base_ips, base_calls, _ = record(out, label, binary, f'r{round_index}.base', '^nomatch$', [], event)
                run_ips, run_calls, sibling_busy = record(out, label, binary, f'r{round_index}.run',
                                                          bench_filter, ['--profile-time', seconds], event)
            finally:
                subprocess.run(['sudo', '-n', 'perf', 'probe', '-q', '-d', f'probe_parser:ctxparse_{label}'],
                               timeout=60)
            iterations = run_calls - base_calls
            convert = file_to_vaddr(binary)
            offsets = sorted(key for key in set(base_ips) | set(run_ips) if isinstance(key, int))
            resolved = resolve(binary, [convert(offset) for offset in offsets])
            names = {offset: resolved.get(convert(offset), '??') for offset in offsets}
            names.update({key: key for key in set(base_ips) | set(run_ips) if isinstance(key, str)})
            per_line = collections.Counter()
            for address, count in run_ips.items():
                per_line[shifted(label, names.get(address, '??'), shifts)] += count
            for address, count in base_ips.items():
                per_line[shifted(label, names.get(address, '??'), shifts)] -= count
            table = {name: count * EVENTS[event][2] / iterations for name, count in per_line.items()}
            # A busy SMT sibling shares the core's execution resources and inflates cycles.
            if sibling_busy > SIBLING_LIMIT:
                disturbed.append(f'{tag} sibling_busy={sibling_busy:.3f} cycles/iter={sum(table.values()):.4g}')
            else:
                samples[label].append(table)
            with open(out / f'{tag}.lines.tsv', 'w') as f:
                f.write(f'# event={event} iterations={iterations} period={EVENTS[event][2]} '
                        f'sibling_busy={sibling_busy:.3f} total_per_iteration={sum(table.values()):.0f}\n')
                for name, cycles in sorted(table.items(), key=lambda item: -item[1]):
                    f.write(f'{cycles:.0f}\t{name}\n')
            trace('done', tag, 'iterations', iterations, 'cycles/iter', f'{sum(table.values()):.4g}')

    # Step 2: means per line and per innermost function; totals carry their round-to-round spread.
    def mean(label, key_of):
        merged = collections.Counter()
        for table in samples[label]:
            for name, cycles in table.items():
                merged[key_of(name)] += cycles / len(samples[label])
        return merged

    for entry in disturbed:
        print(f'DISTURBED (excluded) {entry}')
    if any(not samples[label] for label in labels):
        trace('FAILED every round of some variant was disturbed; rerun on a quiet core')
        raise SystemExit(1)
    first = labels[0]
    totals = {label: [sum(table.values()) / 1e3 for table in samples[label]] for label in labels}
    print('kcycles/iter  ' + ''.join(f'{l:>10}' for l in labels) + ''.join(f'{"d-" + l:>10}' for l in labels[1:]))
    print('TOTAL rounds  ' + '  '.join(f'{label}=' + '/'.join(f'{t:.0f}' for t in totals[label]) for label in labels))
    for title, key_of in (('FUNCTIONS', function_of), ('LINES', lambda name: name)):
        tables = {label: mean(label, key_of) for label in labels}
        names = set().union(*tables.values())
        ranked = sorted(names, key=lambda n: -max(abs(tables[l].get(n, 0) - tables[first].get(n, 0)) for l in labels))
        print(title)
        print('TOTAL         ' + ''.join(f'{sum(tables[l].values()) / 1e3:10.1f}' for l in labels)
              + ''.join(f'{(sum(tables[l].values()) - sum(tables[first].values())) / 1e3:10.1f}' for l in labels[1:]))
        for name in ranked[:top]:
            values = [tables[l].get(name, 0) / 1e3 for l in labels]
            deltas = [value - values[0] for value in values[1:]]
            print(f'{"":14}' + ''.join(f'{v:10.1f}' for v in values) + ''.join(f'{d:10.1f}' for d in deltas)
                  + f'  {name}')


if __name__ == '__main__':
    main()
