#!/usr/bin/env bash
# Interleaved same-session Criterion comparison of two frozen parser bench binaries.
# Usage: compare.sh <out-dir> <label-a>=<bin-a> <label-b>=<bin-b> <group-regex>...
# Each group regex runs A then B on CPU 7, each into its own fresh Criterion directory;
# a summary table of point estimates goes to <out-dir>/summary.tsv.
set -euo pipefail

if [[ ${1:-} == --help || $# -lt 4 ]]; then
    printf 'Usage: compare.sh <out|-> <a>=<bin> <b>=<bin> <group>...\n'
    exit 0
fi
source "$(dirname "$0")/archive-paths.sh"

out=$(archive_output "$1" compare)
a_label=${2%%=*} a_bin=${2#*=}
b_label=${3%%=*} b_bin=${3#*=}
shift 3
mkdir -p "$out"
out=$(cd "$out" && pwd)
cpu=${CPU:-7}

trace() { printf 'TRACE compare %s\n' "$*" >&2; }

# Two timing runs pinned to the same CPU would time-slice it and halve both; refuse instead.
# blocks.sh holds the lock for a whole round and says so.
mkdir -p "$lock_dir"
if [ "${BENCH_LOCK_HELD:-}" != "$cpu" ]; then
    exec 9>"$lock_dir/bench-cpu$cpu.lock"
    if ! flock -n 9; then
        trace "FAILED cpu=$cpu is already timing another run (lock $lock_dir/bench-cpu$cpu.lock)"
        exit 1
    fi
fi

run() {
    local label=$1 bin=$2 group=$3
    local log="$out/$label-${group//[^a-z0-9]/_}.log"
    trace "start label=$label group=$group bin=$bin"
    # CRIT_ARGS (word-split) adds Criterion options such as a shorter measurement time.
    # shellcheck disable=SC2086
    if ! SOMA_CRITERION_OUT="$out/crit-$label" timeout --signal=TERM --kill-after=2s 110s \
        taskset -c "$cpu" "$bin" --bench "$group" --noplot --save-baseline "$label" ${CRIT_ARGS:-} >"$log" 2>&1; then
        trace "FAILED label=$label group=$group status=$? log=$log"
        return 1
    fi
    # Criterion prints the id on its own line, then `time: [low point high]`.
    awk -v label="$label" '
        /^[a-z][a-z-]*\/[^ ]+$/ { id = $1 }
        /time:/ && !/%/ {
            line = $0
            if ($1 ~ /\//) id = $1
            sub(/.*time: +\[[^ ]+ [^ ]+ /, "", line)
            split(line, f, " ")
            print id "\t" label "\t" f[1] " " f[2]
        }' "$log" >>"$out/summary.tsv"
    trace "done label=$label group=$group"
}

for group in "$@"; do
    run "$a_label" "$a_bin" "$group"
    run "$b_label" "$b_bin" "$group"
done
sort -s -k1,1 "$out/summary.tsv" | column -t -s $'\t'
