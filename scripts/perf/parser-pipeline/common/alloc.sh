#!/usr/bin/env bash
# Per-command allocation calls of a frozen parser bench binary on the real workloads.
# Usage: alloc.sh <bin> <out-file>; counts one `--test` iteration per group minus the preflight baseline.
set -euo pipefail
if [[ ${1:-} == --help || $# -lt 1 ]]; then
    printf 'Usage: alloc.sh <bin> [out-file|-]\nSet ALLOC_COUNT_SO to an already built allocation counter.\n'
    exit 0
fi
source "$(dirname "$0")/archive-paths.sh"
bin=$1 out=$(archive_output "${2:--}" allocations.txt)
so=${ALLOC_COUNT_SO:-$output_root/alloccount.so}
mkdir -p "$output_root" "$(dirname "$out")"
tmp=$(mktemp -d "$output_root/alloc.XXXXXX")
trap 'rm -rf "$tmp"' EXIT
count() {
    rm -f "$tmp/c.txt"
    ALLOC_COUNT_OUT="$tmp/c.txt" LD_PRELOAD="$so" SOMA_CRITERION_OUT="$tmp/crit" \
        timeout 120s "$bin" --bench "$1" --test >/dev/null 2>&1 || { echo "TRACE alloc FAILED filter=$1" >&2; exit 1; }
    # The second line is the bench process (the first is `timeout`).
    sed -n 2p "$tmp/c.txt" | sed -E 's/.*malloc=([0-9]+).*realloc=([0-9]+).*free=([0-9]+).*/\1 \2 \3/'
}
read -r bm br bf <<<"$(count '^nomatch$')"
for group in load build print copy drop; do
    for workload in default-bindings308:958 synthetic10k:26632; do
        name=${workload%%:*} commands=${workload##*:}
        read -r m r f <<<"$(count "^$group-real/$name\$")"
        awk -v g="$group" -v n="$name" -v m=$((m - bm)) -v r=$((r - br)) -v f=$((f - bf)) -v c="$commands" \
            'BEGIN { printf "%-6s %-20s per command: malloc %.2f realloc %.2f free %.2f\n", g, n, m/c, r/c, f/c }'
    done
done | tee "$out"
