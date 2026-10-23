#!/usr/bin/env bash
# Gate-only differential runner; never installs anything into the main source tree.
# Usage: parser-diff.sh <snapshot> <slice> <out-dir> [seeds...]
set -Eeuo pipefail

trace() { printf 'TRACE parser-diff %s\n' "$*" >&2; }
fail() { trace "FAILED $*"; exit 1; }
trap 'status=$?; trace "FAILED status=$status line=$LINENO command=$BASH_COMMAND"; exit "$status"' ERR

if [[ ${1:-} == --help ]]; then
    printf 'Usage: parser-diff.sh <snapshot> <slice> [out-dir|-] [seeds...]\n'
    exit 0
fi

[[ $# -ge 2 ]] || fail "usage: $0 <snapshot> <slice> [out-dir|-] [seeds...]"
snapshot=$1 slice=$2 output=${3:--}
shift $(( $# >= 3 ? 3 : 2 ))
[[ $snapshot =~ ^[a-zA-Z0-9][a-zA-Z0-9_-]*$ ]] || fail "invalid snapshot: $snapshot"
[[ $slice =~ ^[a-zA-Z0-9][a-zA-Z0-9_-]*$ ]] || fail "invalid slice: $slice"
seeds=("$@")
[[ ${#seeds[@]} -gt 0 ]] || seeds=(1 2 3 4 5 6 7 8)
for seed in "${seeds[@]}"; do
    [[ $seed =~ ^(0|[1-9][0-9]*)$ ]] || fail "invalid seed: $seed"
done

script_dir=$(realpath -- "$(dirname -- "${BASH_SOURCE[0]}")")
source "$script_dir/archive-paths.sh"
pin="$root/_ref/tmp/pin/$slice"
target="$root/_ref/tmp/target/$slice"
out=$(archive_output "$output" "diff-$slice")
case "$out/" in
    "$root/_ref/tmp/pin/"*|"$root/_ref/tmp/target/"*) fail "output would be removed by cleanup" ;;
esac
cases=${SOMA_PARSER_DIFF_CASES:-25000}
deep=${SOMA_PARSER_DIFF_DEEP:-40}
[[ $cases =~ ^[1-9][0-9]*$ && $deep =~ ^(0|[1-9][0-9]*)$ ]] || fail "invalid cases/deep"
[[ -f "$root/_ref/tmp/snapshots/$snapshot.patch" ]] || fail "missing snapshot patch"
[[ -d "$root/_ref/tmp/snapshots/$snapshot-files" ]] || fail "missing snapshot files"
[[ -f "$root/justfile" ]] || fail "cannot locate repository root"

trace "preflight snapshot=$snapshot slice=$slice cases=$cases deep=$deep out=$out"
for tool in just cargo python3 timeout patch install sha256sum rustc; do
    command -v "$tool" >/dev/null || fail "missing tool: $tool"
done
ls -ld -- "$root/_ref/tmp"
mkdir -p -- "$out" "$root/_ref/tmp/pin" "$root/_ref/tmp/target"
build=$(mktemp -d "$out/build.XXXXXX")

trace "refresh pin=$pin"
if [[ -e "$pin" ]]; then
    [[ -f "$pin/.parser-diff-owner" ]] || fail "refusing to replace an unowned pin tree: $pin"
    timeout --signal=TERM --kill-after=2s 20s just --justfile "$root/justfile" pin-tree-clean "$slice"
fi
timeout --signal=TERM --kill-after=2s 20s just --justfile "$root/justfile" pin-tree "$slice" "$snapshot"
touch "$pin/.parser-diff-owner"
if [[ -e "$target" ]]; then
    [[ -f "$target/.parser-diff-owner" ]] || fail "refusing to reuse an unowned target: $target"
fi
mkdir -p -- "$target" "$pin/_ref/tmp"
touch "$target/.parser-diff-owner"

trace "wire harness=$script_dir/parser_diff.rs fixture=benches/parser/fixtures/cmd_parse_table.rs"
install -m 644 -- "$script_dir/parser_diff.rs" "$pin/src/command/parser_diff.rs"
# Patch only the disposable module registry; OLD is included unchanged by the harness.
patch --directory="$pin" --strip=1 --batch --fuzz=0 --no-backup-if-mismatch <<'PATCH'
--- a/src/command/mod.rs
+++ b/src/command/mod.rs
@@ -72,7 +72,9 @@
 pub(crate) mod command_queues;
 pub mod option_target;
 pub(crate) mod parser;
+#[cfg(test)]
+mod parser_diff;
 pub(crate) mod target_finder;
 pub(crate) mod wait_channels;
 
 #[cfg(test)]
PATCH

trace "identity build=$build"
(
    cd -- "$pin"
    sha256sum Cargo.toml Cargo.lock rust-toolchain.toml src/command/parser_diff.rs \
        benches/parser/fixtures/cmd_parse_table.rs benches/parser/table.rs \
        src/command/parser/{mod,lexer,grammar,tree}.rs src/command/{arguments,cmd}.rs
) >"$build/inputs.sha256"
printf 'snapshot=%s\ncases=%s\ndeep=%s\nprofile=test opt-level=2 debug=0\n' \
    "$snapshot" "$cases" "$deep" >"$build/config.txt"
shopt -s nullglob
previous_seeds=("$out"/seed-*)
if [[ ${#previous_seeds[@]} -gt 0 ]]; then
    cmp -- "$out/config.txt" "$build/config.txt" || fail "output belongs to a different run configuration"
    cmp -- "$out/inputs.sha256" "$build/inputs.sha256" || fail "source identity changed; use a new output directory"
else
    install -m 644 -- "$build/config.txt" "$out/config.txt"
    install -m 644 -- "$build/inputs.sha256" "$out/inputs.sha256"
fi

trace "build offline libtest opt-level=2 target=$target log=$build/cargo.log"
(
    cd -- "$pin"
    # The build keeps the caller's TMPDIR and bypasses the user's shared sccache server: a compile from
    # here could spawn that server, which keeps the environment it started with (TMPDIR included) for
    # its whole life, while this disposable pin tree is deleted afterwards. Bypassing also lets rustc
    # inherit the caller's CPU affinity. Build outputs go to CARGO_TARGET_DIR either way.
    timeout --signal=TERM --kill-after=2s 230s env -u RUSTFLAGS -u CARGO_ENCODED_RUSTFLAGS \
        RUSTC_WRAPPER= CARGO_NET_OFFLINE=true CARGO_TARGET_DIR="$target" \
        CARGO_PROFILE_TEST_OPT_LEVEL=2 CARGO_PROFILE_TEST_DEBUG=0 \
        cargo test --locked --offline --lib --no-run --message-format=json \
        >"$build/cargo.jsonl" 2>"$build/cargo.log"
)
binary=$(python3 - "$build/cargo.jsonl" <<'PY'
import json
import sys

paths = set()
with open(sys.argv[1]) as stream:
    for line in stream:
        item = json.loads(line)
        if (item.get("reason") == "compiler-artifact"
                and item.get("profile", {}).get("test")
                and "rlib" in item.get("target", {}).get("kind", [])
                and item.get("executable")):
            paths.add(item["executable"])
if len(paths) != 1:
    raise SystemExit(f"expected one libtest binary, got {sorted(paths)}")
print(paths.pop())
PY
)
[[ -x "$binary" ]] || fail "libtest binary is not executable: $binary"
sha256sum -- "$binary" >"$build/binary.sha256"
(
    cd -- "$pin"
    rustc --version --verbose
) >"$build/toolchain.txt"
trace "built binary=$binary"
if [[ ${SOMA_PARSER_DIFF_BUILD_ONLY:-0} == 1 ]]; then
    trace "build-only complete; rerun with explicit seeds to stay within the foreground budget"
    exit 0
fi

failed=0
for seed in "${seeds[@]}"; do
    seed_out="$out/seed-$seed"
    [[ ! -e "$seed_out" ]] || fail "refusing to overwrite seed evidence: $seed_out"
    mkdir -- "$seed_out"
    trace "seed start seed=$seed timeout=230s log=$seed_out/run.log"
    status=0
    (
        cd -- "$pin"
        timeout --signal=TERM --kill-after=2s 230s env \
            LC_ALL=C.UTF-8 TERM=xterm-256color TMPDIR="$pin/_ref/tmp" \
            SOMA_PARSER_DIFF_SEED="$seed" SOMA_PARSER_DIFF_CASES="$cases" \
            SOMA_PARSER_DIFF_DEEP="$deep" SOMA_PARSER_DIFF_OUT="$out" \
            "$binary" --exact command::parser_diff::parsers_agree --nocapture \
            >"$seed_out/run.log" 2>&1
    ) || status=$?
    printf '%s\n' "$status" >"$seed_out/exit-status.txt"
    if [[ $status -ne 0 ]]; then
        trace "FAILED seed=$seed status=$status log=$seed_out/run.log"
        failed=1
    fi
    [[ -f "$seed_out/summary.txt" ]] || fail "seed=$seed incomplete (no summary); evidence retained"
    IFS= read -r summary <"$seed_out/summary.txt"
    trace "seed done $summary status=$status"
done

trace "aggregate summaries=$out/seed-*/summary.txt"
python3 - "$out" "$cases" "$deep" <<'PY'
import pathlib
import re
import sys

root = pathlib.Path(sys.argv[1])
cases, deep = map(int, sys.argv[2:])
expected = 2 * cases + (cases + 7) // 8 + (cases + 3) // 4 + deep
compared = mismatches = seeds = 0
for path in sorted(root.glob("seed-*/summary.txt")):
    header = path.read_text().splitlines()[0]
    match = re.fullmatch(r"seed (\d+) cases (\d+) deep (\d+) compared (\d+) mismatches (\d+) seconds ([\d.]+)", header)
    if not match:
        raise SystemExit(f"invalid summary: {path}")
    seed, actual_cases, actual_deep, count, errors = map(int, match.groups()[:5])
    if (actual_cases, actual_deep, count) != (cases, deep, expected):
        raise SystemExit(f"incomplete or unexpected comparison count: {path}")
    if path.parent.name != f"seed-{seed}":
        raise SystemExit(f"seed identity mismatch: {path}")
    compared += count
    mismatches += errors
    seeds += 1
print(f"TOTAL seeds={seeds} compared={compared} mismatches={mismatches}")
if mismatches:
    raise SystemExit(1)
PY
[[ $failed == 0 ]] || fail "one or more seeds failed; evidence retained"
trace "complete; cleanup: just pin-tree-clean $slice && just agent-target-clean $slice"
