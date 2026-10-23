#!/usr/bin/env bash
# Per-iteration hardware/kernel counters of frozen parser bench binaries, one at a time on one CPU.
# Usage: perf-stat.sh <out-dir> <seconds> <filter> <label>=<bin>...
#
# For each binary: a `^nomatch$` run (process start + preflight only) and a `--profile-time` run of
# <filter>. A uprobe on `Context::parse` counts calls; run minus base gives the iterations, since the
# benchmarks parse once per iteration (PARSE_ONLY|NO_ALIAS, no alias re-entry). Every counter is
# reported as (run - base) / iterations. Raw CSVs stay in <out-dir>.
# Groups whose iterations do not parse (print/copy/drop) need another once-per-iteration function:
# set PROBE to its demangled `nm -C` name, which must be an out-of-line symbol in every binary.
set -euo pipefail

if [[ ${1:-} == --help || $# -lt 4 ]]; then
    printf 'Usage: perf-stat.sh <out|-> <seconds> <filter> <label>=<bin>...\n'
    exit 0
fi
source "$(dirname "$0")/archive-paths.sh"

out=$(archive_output "$1" counters) seconds=$2 filter=$3
shift 3
mkdir -p "$out"
out=$(cd "$out" && pwd)
cpu=${CPU:-7}
events=${EVENTS:-task-clock,page-faults,cycles:u,cycles:k,instructions:u,branch-misses:u,L1-dcache-load-misses:u}
probe_symbol=${PROBE:-<parser::command::parser::Context>::parse}

trace() { printf 'TRACE perf-stat %s\n' "$*" >&2; }

# Share the timing lock with compare.sh so no two measurements time-slice one CPU. blocks.sh holds
# it for a whole block and says so, which closes the gap a waiting caller would otherwise leave.
mkdir -p "$lock_dir"
if [ "${BENCH_LOCK_HELD:-}" != "$cpu" ]; then
    exec 9>"$lock_dir/bench-cpu$cpu.lock"
    flock -n 9 || { trace "FAILED cpu=$cpu is busy with another timing run"; exit 1; }
fi

probes=()
cleanup() {
    for probe in "${probes[@]}"; do
        sudo -n perf probe -q -d "probe_parser:$probe" || trace "WARN could not delete probe $probe"
    done
}
trap cleanup EXIT

stat() {
    local label=$1 bin=$2 kind=$3 filter=$4 extra=$5
    local crit="$out/crit-$label-$kind"
    trace "start label=$label kind=$kind filter=$filter"
    # shellcheck disable=SC2086
    sudo -n perf stat -x, -e "$events,probe_parser:ctxparse_$label" -o "$out/$label.$kind.csv" -- \
        taskset -c "$cpu" env SOMA_CRITERION_OUT="$crit" timeout 120s "$bin" --bench "$filter" $extra \
        >"$out/$label.$kind.log" 2>&1 || { trace "FAILED label=$label kind=$kind"; exit 1; }
    sudo -n chown -R "$(id -u):$(id -g)" "$out"
    sudo -n rm -rf "$crit"
}

for pair in "$@"; do
    label=${pair%%=*} bin=${pair#*=}
    # awk reads to the end: exiting early would SIGPIPE nm and fail the pipeline. The name is compared
    # as a literal suffix, so the symbol's brackets and colons need no regex escaping.
    address=$(nm -C "$bin" | awk -v suffix=" $probe_symbol" \
        'substr($0, length($0) - length(suffix) + 1) == suffix && !found { print $1; found = 1 }')
    [ -n "$address" ] || { trace "FAILED no '$probe_symbol' symbol in $bin"; exit 1; }
    sudo -n perf probe -q -x "$bin" -a "ctxparse_$label=0x$address"
    probes+=("ctxparse_$label")
    trace "probe label=$label symbol='$probe_symbol' address=0x$address"
    stat "$label" "$bin" base '^nomatch$' ''
    stat "$label" "$bin" run "$filter" "--profile-time $seconds"
done

python3 - "$out" "$@" <<'EOF'
import csv, sys
out, pairs = sys.argv[1], sys.argv[2:]
def load(path):
    values = {}
    for row in csv.reader(open(path)):
        if len(row) > 2 and row[0] and not row[0].startswith('#'):
            try:
                values[row[2].split(':ctxparse_')[0]] = float(row[0])
            except ValueError:
                pass
            # Column 5 is the share of time the event was counting; below 100 perf scaled the value.
            if len(row) > 4 and row[4] and float(row[4]) < 100:
                print(f"TRACE perf-stat WARN multiplexed {path} {row[2]} running={row[4]}%", file=sys.stderr)
    return values
labels = [p.split('=', 1)[0] for p in pairs]
rows = {}
for label in labels:
    base, run = load(f"{out}/{label}.base.csv"), load(f"{out}/{label}.run.csv")
    delta = {k: v - base.get(k, 0) for k, v in run.items()}
    iterations = delta.pop('probe_parser')
    rows[label] = {'iterations': iterations, **{k: v / iterations for k, v in delta.items()}}
events = list(next(iter(rows.values())).keys())
print('per iteration'.ljust(26) + ''.join(label.rjust(14) for label in labels))
for event in events:
    print(event.ljust(26) + ''.join(f"{rows[label][event]:14.5g}" for label in labels))
EOF
