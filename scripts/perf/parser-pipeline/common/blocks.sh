#!/usr/bin/env bash
# One counterbalanced measurement block comparing two frozen parser bench binaries.
#
# Usage: blocks.sh stat <out-dir> <seconds> <filter> <index> <base-bin> <cand-bin>
#        blocks.sh crit <out-dir> <index> <base-bin> <cand-bin> <group-regex>...
#
# stat: perf-stat.sh counters; odd blocks run base,cand,cand,base and even blocks cand,base,base,cand,
#       so a drift inside the block cancels in r = (ln B1 + ln B2 - ln A1 - ln A2) / 2.
# crit: one compare.sh round; odd rounds run base before cand, even rounds cand before base.
#       CRIT_ARGS passes Criterion options through compare.sh (the short screening protocol uses
#       '--sample-size 10 --warm-up-time 0.5 --measurement-time 1').
# Every block goes to <out-dir>/block-<index>/ (an existing one is never reused) with the SMT
# sibling's busy/total ticks for the whole block; blocks.py analyses the directory. The CPU lock is
# held for the whole block. EVENTS and PROBE work as for perf-stat.sh; EVENTS defaults to the five
# hardware counters usable next to the NMI watchdog plus software counters that need no PMC.
set -euo pipefail

if [[ ${1:-} == --help || $# -lt 2 ]]; then
    printf 'Usage: blocks.sh stat <out|-> <seconds> <filter> <index> <base> <cand>\n       blocks.sh crit <out|-> <index> <base> <cand> <group>...\n'
    exit 0
fi

trace() { printf 'TRACE blocks %s\n' "$*" >&2; }
fail() { trace "FAILED $*"; exit 1; }

mode=$1 out=$2
shift 2
script_dir=$(cd "$(dirname "$0")" && pwd)
source "$script_dir/archive-paths.sh"
out=$(archive_output "$out" blocks)
mkdir -p "$lock_dir"
cpu=${CPU:-7} sibling=${SIBLING:-55}
case $mode in
    stat)
        [ $# -eq 5 ] || fail "usage: blocks.sh stat <out> <seconds> <filter> <index> <base> <cand>"
        seconds=$1 filter=$2 index=$3 base=$4 cand=$5
        ;;
    crit)
        [ $# -ge 4 ] || fail "usage: blocks.sh crit <out> <index> <base> <cand> <group-regex>..."
        index=$1 base=$2 cand=$3
        shift 3
        ;;
    *) fail "unknown mode $mode" ;;
esac
[[ $index =~ ^[0-9]+$ ]] || fail "index must be a number: $index"
for bin in "$base" "$cand"; do [ -x "$bin" ] || fail "not an executable: $bin"; done
mkdir -p "$out"
out=$(cd "$out" && pwd)
block="$out/block-$index"
[ -e "$block" ] && fail "$block exists; use a new index"
mkdir "$block"

ticks() { awk -v name="cpu$1" '$1 == name { print $2+$3+$4+$7+$8, $2+$3+$4+$5+$6+$7+$8 }' /proc/stat; }

# Hashing the large bench binaries takes seconds, so do it once per output directory.
if [ ! -f "$out/binaries.txt" ]; then
    printf 'base=%s\ncand=%s\n' "$(sha256sum "$base" | cut -d' ' -f1)" "$(sha256sum "$cand" | cut -d' ' -f1)" \
        >"$out/binaries.txt"
fi

exec 9>"$lock_dir/bench-cpu$cpu.lock"
flock -w 60 9 || fail "cpu=$cpu lock still busy after 60 s"
export BENCH_LOCK_HELD=$cpu
read -r busy0 total0 <<<"$(ticks "$sibling")"
trace "start mode=$mode block=$index cpu=$cpu sibling=$sibling"
if [ "$mode" = stat ]; then
    export EVENTS=${EVENTS:-cycles:u,instructions:u,ls_bad_status2.stli_other:u,branch-misses:u,de_dis_uop_queue_empty_di0:u,task-clock,context-switches,cpu-migrations,page-faults}
    if (( index % 2 )); then
        order=(a1="$base" b1="$cand" b2="$cand" a2="$base")
    else
        order=(b1="$cand" a1="$base" a2="$base" b2="$cand")
    fi
    timeout --signal=TERM --kill-after=2s 225s bash "$script_dir/perf-stat.sh" "$block/stat" "$seconds" "$filter" \
        "${order[@]}" >"$block/summary.txt" 2>"$block/trace.log" || fail "perf-stat block=$index log=$block/trace.log"
    printf 'filter=%s seconds=%s order=%s\n' "$filter" "$seconds" "${order[*]%%=*}" >"$block/config.txt"
else
    if (( index % 2 )); then
        first=(a="$base") second=(b="$cand")
    else
        first=(b="$cand") second=(a="$base")
    fi
    timeout --signal=TERM --kill-after=2s 225s bash "$script_dir/compare.sh" "$block/crit" "${first[@]}" "${second[@]}" "$@" \
        >"$block/summary.txt" 2>"$block/trace.log" || fail "compare block=$index log=$block/trace.log"
    printf 'groups=%s order=%s,%s crit_args=%s\n' "$*" "${first[*]%%=*}" "${second[*]%%=*}" "${CRIT_ARGS:-}" \
        >"$block/config.txt"
fi
read -r busy1 total1 <<<"$(ticks "$sibling")"
busy=$((busy1 - busy0)) total=$((total1 - total0))
printf '%s %s\n' "$busy" "$total" >"$block/sibling.txt"
cp "$out/binaries.txt" "$block/binaries.txt"
trace "done block=$index sibling_busy_ticks=$busy/$total"
