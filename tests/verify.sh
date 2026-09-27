#!/usr/bin/env bash

set -u

SCRIPT_DIR=$(dirname "$(readlink -f "$0")")
ROOT=$(readlink -f "$SCRIPT_DIR/..")
OUTPUT_ROOT="$ROOT/_ref/tmp"
SOURCE="$ROOT/_ref/progress/tmux-rust-port/tmp/20260912T041457Z/tmux-source"
BUILD_BINARY="$ROOT/target/debug/tmux"
SCOPE=quick
JOBS=64
QUICK_CASES=(
    control-client-sanity
    pane-ops
    format-modifiers
    new-session-environment
)

usage() {
    cat <<'EOF'
usage: tests/verify.sh [--full] [--jobs COUNT]

Runs one trustworthy local verification pipeline. The default quick scope builds
target/debug/tmux, then runs all Cargo tests, the upstream runner tests, CLI
smoke, the PTY and lifecycle contract checks, and four representative upstream
cases alongside each other. --full replaces the four-case selection with all 151 frozen
upstream cases.

Options:
  --full          run all 151 frozen upstream regress cases (slow)
  --jobs COUNT    upstream case workers, 1..64 (default: 64)
  -h, --help      show this help

All stages are bounded. Plain-text logs and failure evidence are retained in one
unique _ref/tmp/verify-* directory. No archives are created.
EOF
}

while [[ $# -gt 0 ]]; do
    case $1 in
        --full)
            SCOPE=full
            shift
            ;;
        --jobs)
            [[ $# -ge 2 ]] || { usage >&2; exit 2; }
            JOBS=$2
            shift 2
            ;;
        -h | --help)
            usage
            exit 0
            ;;
        *)
            printf 'ERROR unknown argument: %s\n' "$1" >&2
            usage >&2
            exit 2
            ;;
    esac
done

if [[ ! $JOBS =~ ^[0-9]+$ ]] || ((JOBS < 1 || JOBS > 64)); then
    printf 'ERROR --jobs must be an integer from 1 through 64\n' >&2
    exit 2
fi
for command in /usr/bin/python3 /usr/bin/sha256sum /usr/bin/timeout cargo; do
    if ! command -v "$command" >/dev/null 2>&1; then
        printf 'ERROR missing required command: %s\n' "$command" >&2
        exit 2
    fi
done
[[ -d $SOURCE/regress && -f $SOURCE/tmux.c ]] || {
    printf 'ERROR fixed tmux source is unavailable: %s\n' "$SOURCE" >&2
    exit 2
}

mkdir -p "$OUTPUT_ROOT"
RUN_ROOT=$(mktemp -d "$OUTPUT_ROOT/verify-XXXXXXXX") || exit 2
mkdir "$RUN_ROOT/logs" "$RUN_ROOT/stages"
BINARY="$RUN_ROOT/bin/tmux"
STARTED_NS=$(date +%s%N)
printf 'scope=%s\njobs=%s\nsource=%s\nbuild_binary=%s\nbinary=%s\n' \
    "$SCOPE" "$JOBS" "$SOURCE" "$BUILD_BINARY" "$BINARY" \
    >"$RUN_ROOT/config.txt"

run_stage() {
    local label=$1 limit=$2 log started_ns ended_ns elapsed_ms exit_code stage_status
    shift 2
    log="$RUN_ROOT/logs/$label.log"
    printf 'START %-18s limit=%ss log=%s\n' "$label" "$limit" "$log"
    printf '%q ' "$@" >"$RUN_ROOT/stages/$label.argv"
    printf '\n' >>"$RUN_ROOT/stages/$label.argv"
    started_ns=$(date +%s%N)
    set +e
    /usr/bin/timeout --foreground -k 2s "${limit}s" "$@" >"$log" 2>&1
    exit_code=$?
    ended_ns=$(date +%s%N)
    elapsed_ms=$(((ended_ns - started_ns) / 1000000))
    case $exit_code in
        0) stage_status=PASS ;;
        124 | 137) stage_status=TIMEOUT ;;
        *) stage_status=FAIL ;;
    esac
    printf '%s\t%s\t%d\t%d\t%s\n' \
        "$label" "$stage_status" "$exit_code" "$elapsed_ms" "$log" \
        >"$RUN_ROOT/stages/$label.tsv"
    printf '%-24s %s exit=%d duration_ms=%d log=%s\n' \
        "$label" "$stage_status" "$exit_code" "$elapsed_ms" "$log"
    return "$exit_code"
}

skip_stage() {
    local label=$1 reason=$2 log="$RUN_ROOT/logs/$1.log"
    printf 'SKIP: %s\n' "$reason" >"$log"
    printf '%s\tSKIP\t125\t0\t%s\n' "$label" "$log" >"$RUN_ROOT/stages/$label.tsv"
    printf '%-24s SKIP reason=%s log=%s\n' "$label" "$reason" "$log"
}

printf 'VERIFY scope=%s jobs=%d artifacts=%s\n' "$SCOPE" "$JOBS" "$RUN_ROOT"
run_stage cargo-build 180 /bin/bash -c "
    cargo build --workspace --locked || exit \$?
    mkdir -- \"\$1\" || exit \$?
    cp -- \"\$2\" \"\$3\" || exit \$?
    chmod 0555 \"\$3\" || exit \$?
    binary_hash=\$(/usr/bin/sha256sum \"\$3\") || exit \$?
    printf \"%s\\n\" \"\$binary_hash\" >\"\$4\" || exit \$?
    printf \"binary_sha256=%s\\n\" \"\${binary_hash%% *}\" >>\"\$5\" || exit \$?
    chmod 0555 \"\$1\"
" verify-build-and-snapshot "$RUN_ROOT/bin" "$BUILD_BINARY" "$BINARY" \
    "$RUN_ROOT/binary.sha256" "$RUN_ROOT/config.txt" || :
IFS=$'\t' read -r _ build_status _ <"$RUN_ROOT/stages/cargo-build.tsv"

# The build stage also freezes and hashes the runtime binary before any
# parallel stage starts. Cargo may relink its target while the immutable
# snapshot continues through every runtime consumer.
run_stage cargo-test 180 cargo nextest run --workspace --locked --all-targets &
cargo_test_pid=$!
run_stage upstream-runner-tests 15 env PYTHONDONTWRITEBYTECODE=1 /usr/bin/python3 \
    -m unittest discover -s "$ROOT/tests/upstream" -p 'test_*.py' &
runner_tests_pid=$!

if [[ $build_status == PASS ]]; then
    run_stage cli-smoke 40 bash "$ROOT/tests/e2e/cli-smoke.sh" \
        --binary "$BINARY" --run-root "$RUN_ROOT/cli-smoke" &
    cli_pid=$!
    run_stage pty-32-facts 100 bash "$ROOT/tests/e2e/run-pty.sh" \
        --binary "$BINARY" --run-root "$RUN_ROOT/pty-32-facts" &
    pty_pid=$!
    run_stage lifecycle-contracts 30 bash "$ROOT/tests/e2e/lifecycle-contracts.sh" \
        --binary "$BINARY" --run-root "$RUN_ROOT/lifecycle-contracts" &
    lifecycle_pid=$!

    regress_limit=200
    regress_args=(
        bash "$ROOT/tests/upstream/run-regress.sh"
        --source "$SOURCE"
        --binary "$BINARY"
        --run-root "$RUN_ROOT/upstream-regress"
        --jobs "$JOBS"
    )
    if [[ $SCOPE == full ]]; then
        regress_limit=7200
        regress_args+=(--all)
    else
        regress_args+=("${QUICK_CASES[@]}")
    fi
    run_stage upstream-regress "$regress_limit" "${regress_args[@]}" &
    regress_pid=$!

    wait "$cli_pid" || :
    wait "$pty_pid" || :
    wait "$lifecycle_pid" || :
    wait "$regress_pid" || :
else
    skip_stage cli-smoke 'cargo-build or binary snapshot did not pass; refusing to test a stale binary'
    skip_stage pty-32-facts 'cargo-build or binary snapshot did not pass; refusing to test a stale binary'
    skip_stage lifecycle-contracts 'cargo-build or binary snapshot did not pass; refusing to test a stale binary'
    skip_stage upstream-regress 'cargo-build or binary snapshot did not pass; refusing to test a stale binary'
fi
wait "$cargo_test_pid" || :
wait "$runner_tests_pid" || :

ENDED_NS=$(date +%s%N)
TOTAL_MS=$(((ENDED_NS - STARTED_NS) / 1000000))
EXPECTED_REGRESS=${#QUICK_CASES[@]}
[[ $SCOPE == full ]] && EXPECTED_REGRESS=151

/usr/bin/python3 - "$RUN_ROOT" "$SCOPE" "$TOTAL_MS" "$EXPECTED_REGRESS" <<'PY'
import json
import pathlib
import sys

root = pathlib.Path(sys.argv[1])
scope = sys.argv[2]
duration_ms = int(sys.argv[3])
expected_regress = int(sys.argv[4])
stage_order = ["cargo-test", "cargo-build", "upstream-runner-tests", "cli-smoke", "pty-32-facts", "lifecycle-contracts", "upstream-regress"]
stages = []
for label in stage_order:
    fields = (root / "stages" / f"{label}.tsv").read_text().rstrip("\n").split("\t")
    stages.append({
        "name": fields[0],
        "status": fields[1],
        "exit_code": int(fields[2]),
        "duration_ms": int(fields[3]),
        "log": fields[4],
    })

regress = {"selected": expected_regress, "completed": 0, "pending": expected_regress,
           "pass": 0, "fail": 0, "timeout": 0}
regress_summary = root / "upstream-regress" / "summary.tsv"
if regress_summary.exists():
    for line in regress_summary.read_text().splitlines():
        key, value = line.split("\t", 1)
        regress[key] = int(value)

passed = all(stage["status"] == "PASS" for stage in stages)
passed = passed and all(regress[key] == expected_regress for key in ("selected", "completed", "pass"))
passed = passed and regress["pending"] == 0 and regress["fail"] == 0 and regress["timeout"] == 0
exit_code = 0 if passed else 1
summary = {
    "outcome": "PASS" if passed else "FAIL",
    "scope": scope,
    "duration_ms": duration_ms,
    "artifacts": str(root),
    "stages": stages,
    "regression": regress,
}
(root / "summary.json").write_text(json.dumps(summary, indent=2, sort_keys=True) + "\n")
with (root / "summary.tsv").open("w") as out:
    out.write("kind\tname\tstatus\texit_code\tduration_ms\tlog\n")
    for stage in stages:
        out.write(f"stage\t{stage['name']}\t{stage['status']}\t{stage['exit_code']}\t"
                  f"{stage['duration_ms']}\t{stage['log']}\n")
    out.write(f"regression\t{scope}\t{summary['outcome']}\t{exit_code}\t{duration_ms}\t{root / 'upstream-regress'}\n")

print(f"REGRESSION selected={regress['selected']} completed={regress['completed']} "
      f"pending={regress['pending']} pass={regress['pass']} fail={regress['fail']} "
      f"timeout={regress['timeout']}")
print(f"VERIFY {summary['outcome']} scope={scope} duration_ms={duration_ms} artifacts={root}")
print(f"SUMMARY_JSON {root / 'summary.json'}")
raise SystemExit(exit_code)
PY
