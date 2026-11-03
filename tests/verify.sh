#!/usr/bin/env bash

set -u

SCRIPT_DIR=$(dirname "$(readlink -f "$0")")
# Only for TIMEOUT_BIN (the faster GNU timeout when installed).
source "$SCRIPT_DIR/lib/sandbox.sh"
ROOT=$(readlink -f "$SCRIPT_DIR/..")
OUTPUT_ROOT="$ROOT/_ref/tmp"
SOURCE="$ROOT/_ref/progress/upstream-sync/tmux-source-95c1c3d7"
BASELINE="$ROOT/_ref/baseline/sync-95c1c3d7-sgr58-osc8/tmux"
BUILD_BINARY="$ROOT/target/debug/tmux"
SCOPE=quick
JOBS=64
RUN_ROOT=
ONLY=
REPORT_ONLY=false
QUICK_CASES=(
    control-client-sanity
    pane-ops
    format-modifiers
    new-session-environment
)

# Stage catalogue, in summary order. Quick stages always belong to the scope; --full adds the rest.
QUICK_STAGES=(
    fmt-check typos deps-check upstream-runner-tests tool-tests typecheck lint doc-check cargo-build cargo-test
    cli-smoke pty-32-facts lifecycle-contracts upstream-regress writeback
)
FULL_STAGES=(
    typecheck-probe resource-probe layout-contracts
    diff-terminal diff-format diff-screenwriter diff-smoke diff-cmd diff-preview diff-list-order
)
# Stages that run the frozen binary snapshot (they pull in cargo-build).
RUNTIME_STAGES=(
    cli-smoke pty-32-facts lifecycle-contracts upstream-regress layout-contracts
    diff-terminal diff-format diff-screenwriter diff-smoke diff-cmd diff-preview diff-list-order
)
declare -A STAGE_GROUPS=(
    [static]="fmt-check typos deps-check upstream-runner-tests tool-tests"
    [check]="typecheck lint doc-check typecheck-probe"
    [test]="cargo-build cargo-test resource-probe"
    [runtime]="${RUNTIME_STAGES[*]}"
)
# Differential comparisons against the frozen Soma baseline build (tests/diff/README.md).
declare -A DIFF_TOOLS=(
    [diff-terminal]=terminal-diff.py
    [diff-format]=format-diff.py
    [diff-screenwriter]=screenwriter-golden.py
    [diff-smoke]=smoke-compare.sh
    [diff-cmd]=cmd-compare.sh
    [diff-preview]=preview-format.sh
    [diff-list-order]=list-order.sh
)

usage() {
    cat <<'EOF'
usage: tests/verify.sh [--full] [--jobs COUNT] [--only LIST] [--run-root PATH] [--baseline PATH] [--report]

Runs one trustworthy local acceptance pipeline; exit 0 means every selected check passed.

Quick scope (default): rustfmt check, the typos spell checker, the Python tool tests,
typecheck with zero warnings, Clippy -D warnings, then builds target/debug/tmux, freezes a read-only
snapshot, and runs all Cargo tests, CLI smoke, the PTY and lifecycle contract checks, and four
representative upstream cases alongside each other.

--full adds the resource-probe cfg typecheck, the resource probe, all-features Cargo tests with
doctests, the layout contracts, the differential comparisons of tests/diff against the frozen
Soma baseline build, and replaces the four upstream cases with all 216.

Every invocation that runs stages first keeps the Cargo target directory under 40G
(tests/lib/prune-target.py; logs/prune-target.log), and ends with the writeback stage: it fails
when the filesystem of the Cargo target directory or of the run root lost written data since the
invocation started.

Options:
  --full            use the full scope
  --jobs COUNT      upstream case workers, 1..64 (default: 64)
  --only LIST       comma-separated stages or groups (static, check, test, runtime) of the scope;
                    runtime stages always rebuild and reuse the run root's frozen snapshot
  --run-root PATH   absolute directory under _ref/tmp; an existing one from an earlier invocation
                    with the same scope is reused, so a long run can be split into bounded steps
  --baseline PATH   baseline binary for the full-scope comparisons
                    (default: _ref/baseline/sync-95c1c3d7-sgr58-osc8/tmux)
  --report          run nothing; evaluate the run root and fail on any missing or failed stage
  -h, --help        show this help

All stages are bounded. Plain-text logs, per-stage results and summary.json/summary.tsv are kept in
the run root. Only the differential comparisons are retried, once, when the baseline disagrees with
itself or the timing-sensitive list-order comparison differs; such a stage is reported as FLAKY.
Upstream cases are never retried.
EOF
}

die() {
    printf 'ERROR %s\n' "$1" >&2
    exit 2
}

while [[ $# -gt 0 ]]; do
    case $1 in
        --full)
            SCOPE=full
            shift
            ;;
        --jobs | --only | --run-root | --baseline)
            [[ $# -ge 2 ]] || { usage >&2; exit 2; }
            case $1 in
                --jobs) JOBS=$2 ;;
                --only) ONLY=$2 ;;
                --run-root) RUN_ROOT=$2 ;;
                --baseline) BASELINE=$2 ;;
            esac
            shift 2
            ;;
        --report)
            REPORT_ONLY=true
            shift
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
    die '--jobs must be an integer from 1 through 64'
fi
cd "$ROOT" || exit 2

# Step 1: resolve the selected stages of the scope.
SCOPE_STAGES=("${QUICK_STAGES[@]}")
[[ $SCOPE == full ]] && SCOPE_STAGES+=("${FULL_STAGES[@]}")
declare -A IN_SCOPE=() SELECTED=()
for stage in "${SCOPE_STAGES[@]}"; do IN_SCOPE[$stage]=1; done
if [[ $REPORT_ONLY == false ]]; then
    if [[ -z $ONLY ]]; then
        for stage in "${SCOPE_STAGES[@]}"; do SELECTED[$stage]=1; done
    else
        IFS=, read -ra requested <<<"$ONLY"
        for item in "${requested[@]}"; do
            if [[ -n ${STAGE_GROUPS[$item]:-} ]]; then
                for stage in ${STAGE_GROUPS[$item]}; do
                    [[ -n ${IN_SCOPE[$stage]:-} ]] && SELECTED[$stage]=1
                done
            elif [[ -n ${IN_SCOPE[$item]:-} ]]; then
                SELECTED[$item]=1
            else
                die "unknown stage or group for the $SCOPE scope: $item"
            fi
        done
    fi
fi
selected() { [[ -n ${SELECTED[$1]:-} ]]; }
needs_baseline=false
for stage in "${RUNTIME_STAGES[@]}"; do
    selected "$stage" || continue
    SELECTED[cargo-build]=1
    [[ $stage == layout-contracts || $stage == diff-* ]] && needs_baseline=true
done
# Whatever this invocation builds or writes, the writeback stage vouches that the data survived.
[[ $REPORT_ONLY == false ]] && SELECTED[writeback]=1

# Step 2: check the environment the selected stages need.
for command in /usr/bin/python3 /usr/bin/sha256sum "$TIMEOUT_BIN" cargo just; do
    if ! command -v "$command" >/dev/null 2>&1; then
        die "missing required command: $command"
    fi
done
if selected upstream-regress && [[ ! -d $SOURCE/regress || ! -f $SOURCE/tmux.c ]]; then
    die "fixed tmux source is unavailable: $SOURCE"
fi
if [[ $needs_baseline == true && ! -x $BASELINE ]]; then
    die "baseline binary is not executable: $BASELINE"
fi

# Step 3: create or reuse the run root.
mkdir -p "$OUTPUT_ROOT"
if [[ -z $RUN_ROOT ]]; then
    [[ $REPORT_ONLY == true ]] && die '--report needs --run-root'
    RUN_ROOT=$(mktemp -d "$OUTPUT_ROOT/verify-XXXXXXXX") || exit 2
else
    [[ $RUN_ROOT == /* ]] || die "--run-root must be absolute: $RUN_ROOT"
    parent=$(readlink -f "$(dirname "$RUN_ROOT")") || exit 2
    [[ $parent == "$OUTPUT_ROOT" || $parent == "$OUTPUT_ROOT/"* ]] ||
        die "--run-root must be under $OUTPUT_ROOT: $RUN_ROOT"
    RUN_ROOT="$parent/$(basename "$RUN_ROOT")"
fi
BINARY="$RUN_ROOT/bin/tmux"
if [[ -f $RUN_ROOT/config.txt ]]; then
    recorded_scope=$(sed -n 's/^scope=//p' "$RUN_ROOT/config.txt")
    [[ $recorded_scope == "$SCOPE" ]] ||
        die "run root $RUN_ROOT was created for the $recorded_scope scope, not $SCOPE"
elif [[ $REPORT_ONLY == true ]]; then
    die "no verify run in $RUN_ROOT"
else
    mkdir -p "$RUN_ROOT/logs" "$RUN_ROOT/stages" || exit 2
    printf 'scope=%s\njobs=%s\nsource=%s\nbaseline=%s\nbuild_binary=%s\nbinary=%s\n' \
        "$SCOPE" "$JOBS" "$SOURCE" "$BASELINE" "$BUILD_BINARY" "$BINARY" \
        >"$RUN_ROOT/config.txt"
fi
# One invocation per run root at a time: a second one would rebuild the snapshot while the first reads it, or report
# stages whose results are still being written. The lock is a directory owned by this shell's PID (not an flock,
# which every stage child would inherit and a lingering child would keep); a lock whose owner is gone is stale.
LOCK_DIR="$RUN_ROOT/verify.lock"
if ! mkdir -- "$LOCK_DIR" 2>/dev/null; then
    lock_owner=$(cat -- "$LOCK_DIR/pid" 2>/dev/null) || lock_owner=
    if [[ -n $lock_owner ]] && kill -0 "$lock_owner" 2>/dev/null; then
        die "verify $lock_owner is still using $RUN_ROOT; run the stages of one run root one after another"
    fi
    printf 'TRACE stage=lock removing stale lock owner=%s\n' "${lock_owner:-unknown}" >&2
    rm -rf -- "$LOCK_DIR"
    mkdir -- "$LOCK_DIR" || die "cannot take the run root lock: $LOCK_DIR"
fi
printf '%s\n' "$$" >"$LOCK_DIR/pid" || die "cannot record the run root lock owner: $LOCK_DIR"
trap 'rm -rf -- "$LOCK_DIR"' EXIT
# A descriptor on each filesystem this invocation writes to, opened before the first stage: syncfs on
# it reports any writeback error since (tests/lib/check-writeback.py), which a successful write() never
# does. target/ may be a symlink into a separate build filesystem; the descriptor follows it.
if [[ $REPORT_ONLY == false ]]; then
    TARGET_DIR=${CARGO_TARGET_DIR:-$ROOT/target}
    mkdir -p "$TARGET_DIR" || die "cannot create the Cargo target directory: $TARGET_DIR"
    exec {TARGET_FD}<"$TARGET_DIR" {RUN_ROOT_FD}<"$RUN_ROOT" || die "cannot open $TARGET_DIR or $RUN_ROOT"

    # Step 3b: bound the target directory before anything builds into it. Cargo never shrinks it, and on
    # the reference host it shares a memory-limited zram device with nothing to spare (LIA-190). Not a
    # stage: it decides nothing about the tree under test; an error means the tool cannot do its job.
    prune_log="$RUN_ROOT/logs/prune-target.log"
    [[ -e $prune_log ]] && mv -- "$prune_log" "$prune_log.prev-$(date +%s%N)"
    "$TIMEOUT_BIN" --foreground -k 2s 60s /usr/bin/python3 "$ROOT/tests/lib/prune-target.py" "$TARGET_DIR" \
        >"$prune_log" 2>&1 {TARGET_FD}<&- {RUN_ROOT_FD}<&- ||
        die "prune-target failed (exit $?), see $prune_log"
    printf 'PRUNE %s log=%s\n' "$(grep -E '^(OK|WARN) ' "$prune_log" | tail -1)" "$prune_log"
fi
STARTED_NS=$(date +%s%N)

# Moves the evidence of an earlier invocation aside so a rerun of a stage starts clean.
set_aside() {
    [[ -e $1 ]] && mv -- "$1" "$1.prev-$(date +%s%N)"
    return 0
}

run_stage() {
    local label=$1 limit=$2 log started_ns ended_ns elapsed_ms exit_code stage_status
    shift 2
    log="$RUN_ROOT/logs/$label.log"
    set_aside "$log"
    printf 'START %-18s limit=%ss log=%s\n' "$label" "$limit" "$log"
    printf '%q ' "$@" >"$RUN_ROOT/stages/$label.argv"
    printf '\n' >>"$RUN_ROOT/stages/$label.argv"
    started_ns=$(date +%s%N)
    set +e
    if [[ $label == writeback ]]; then
        "$TIMEOUT_BIN" --foreground -k 2s "${limit}s" "$@" >"$log" 2>&1
    else
        # The writeback descriptors are for the writeback check alone; no stage inherits them.
        "$TIMEOUT_BIN" --foreground -k 2s "${limit}s" "$@" >"$log" 2>&1 {TARGET_FD}<&- {RUN_ROOT_FD}<&-
    fi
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

# Cargo reports warnings with exit 0; the acceptance bar is zero warnings. A script, not a function,
# because run_stage executes its command through timeout.
WARNING_FREE='output=$("$@" 2>&1)
exit_code=$?
printf "%s\n" "$output"
((exit_code == 0)) || exit "$exit_code"
if grep -qE "^warning(\[|:)" <<<"$output"; then
    printf "ERROR compiler warnings are not allowed\n"
    exit 1
fi'

# A differential comparison is retried once only when its result is inconclusive (exit 3: the
# baseline disagrees with itself) or when the timing-sensitive list-order comparison differs.
run_diff_stage() {
    local label=$1 limit=$2 tool="$ROOT/tests/diff/${DIFF_TOOLS[$1]}" exit_code first_ms retry_ms log
    local -a command=(bash "$tool")
    [[ $tool == *.py ]] && command=(/usr/bin/python3 "$tool")
    command+=(--binary "$BINARY" --baseline "$BASELINE")
    set_aside "$RUN_ROOT/$label"
    run_stage "$label" "$limit" "${command[@]}" --run-root "$RUN_ROOT/$label" && return 0
    IFS=$'\t' read -r _ _ exit_code first_ms log <"$RUN_ROOT/stages/$label.tsv"
    [[ $exit_code == 3 || ($label == diff-list-order && $exit_code == 1) ]] || return 1
    set_aside "$RUN_ROOT/$label-retry"
    run_stage "$label-retry" "$limit" "${command[@]}" --run-root "$RUN_ROOT/$label-retry" || return 1
    IFS=$'\t' read -r _ _ _ retry_ms _ <"$RUN_ROOT/stages/$label-retry.tsv"
    printf '%s\tFLAKY\t%d\t%d\t%s\n' "$label" "$exit_code" "$((first_ms + retry_ms))" "$log" \
        >"$RUN_ROOT/stages/$label.tsv"
    printf '%-24s FLAKY first_exit=%d retry=PASS log=%s\n' "$label" "$exit_code" "$log"
}

if [[ $REPORT_ONLY == false ]]; then
    printf 'VERIFY scope=%s jobs=%d stages=%s artifacts=%s\n' \
        "$SCOPE" "$JOBS" "$(printf '%s\n' "${!SELECTED[@]}" | sort | paste -sd, -)" "$RUN_ROOT"

    # Step 4: static checks need no build lock and run beside everything else.
    (
        selected fmt-check && run_stage fmt-check 120 just fmt-check
        selected typos && run_stage typos 60 just spellcheck
        selected deps-check && run_stage deps-check 120 just deps-check
        selected tool-tests && run_stage tool-tests 60 env PYTHONDONTWRITEBYTECODE=1 /usr/bin/python3 \
            -m unittest discover -s "$ROOT/tests/lib" -p "test_*.py"
        :
    ) &
    static_pid=$!
    runner_tests_pid=
    if selected upstream-runner-tests; then
        run_stage upstream-runner-tests 15 env PYTHONDONTWRITEBYTECODE=1 /usr/bin/python3 \
            -m unittest discover -s "$ROOT/tests/upstream" -p 'test_*.py' &
        runner_tests_pid=$!
    fi

    # Step 5: compiler checks share one build directory lock, so they run in sequence.
    if selected typecheck; then
        run_stage typecheck 230 /bin/bash -c "$WARNING_FREE" warning-free just typecheck || :
    fi
    selected lint && { run_stage lint 230 just lint || :; }
    selected doc-check && { run_stage doc-check 230 just doc-check || :; }
    if selected typecheck-probe; then
        run_stage typecheck-probe 230 /bin/bash -c "$WARNING_FREE" warning-free just typecheck-probe || :
    fi

    # Step 6: build, then freeze and hash the runtime binary before any parallel stage starts.
    # Cargo may relink its target while the immutable snapshot continues through every runtime
    # consumer. A reused run root keeps its first snapshot and refuses a changed build.
    build_status=SKIP
    if selected cargo-build; then
        run_stage cargo-build 180 /bin/bash -c "
            cargo build --locked --bin tmux || exit \$?
            if [[ -e \"\$3\" ]]; then
                recorded=\$(cut -d ' ' -f 1 \"\$4\") || exit \$?
                current=\$(/usr/bin/sha256sum \"\$2\") || exit \$?
                if [[ \${current%% *} == \"\$recorded\" ]]; then
                    printf 'reusing snapshot %s sha256=%s\\n' \"\$3\" \"\$recorded\"
                    exit 0
                fi
                printf 'ERROR %s changed since this run root froze sha256=%s\\n' \"\$2\" \"\$recorded\" >&2
                exit 1
            fi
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
    fi

    # Step 7: Cargo tests (and the probe build, which uses its own target directory) in one lane.
    (
        if selected cargo-test; then
            if [[ $SCOPE == full ]]; then
                run_stage cargo-test 230 just test
            else
                run_stage cargo-test 180 cargo nextest run --workspace --locked --tests --benches
            fi
        fi
        selected resource-probe && run_stage resource-probe 600 just resource-probe
        :
    ) &
    cargo_test_pid=$!

    # Step 8: runtime stages against the frozen snapshot, alongside each other.
    runtime_pids=()
    if [[ $build_status == PASS ]]; then
        if selected cli-smoke; then
            set_aside "$RUN_ROOT/cli-smoke"
            run_stage cli-smoke 40 bash "$ROOT/tests/e2e/cli-smoke.sh" \
                --binary "$BINARY" --run-root "$RUN_ROOT/cli-smoke" &
            runtime_pids+=($!)
        fi
        if selected pty-32-facts; then
            set_aside "$RUN_ROOT/pty-32-facts"
            run_stage pty-32-facts 100 bash "$ROOT/tests/e2e/run-pty.sh" \
                --binary "$BINARY" --run-root "$RUN_ROOT/pty-32-facts" &
            runtime_pids+=($!)
        fi
        if selected lifecycle-contracts; then
            set_aside "$RUN_ROOT/lifecycle-contracts"
            run_stage lifecycle-contracts 30 bash "$ROOT/tests/e2e/lifecycle-contracts.sh" \
                --binary "$BINARY" --run-root "$RUN_ROOT/lifecycle-contracts" &
            runtime_pids+=($!)
        fi
        if selected layout-contracts; then
            set_aside "$RUN_ROOT/layout-contracts"
            run_stage layout-contracts 60 bash "$ROOT/tests/e2e/layout-contracts.sh" \
                --binary "$BINARY" --baseline "$BASELINE" --run-root "$RUN_ROOT/layout-contracts" &
            runtime_pids+=($!)
        fi
        if selected upstream-regress; then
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
            set_aside "$RUN_ROOT/upstream-regress"
            run_stage upstream-regress "$regress_limit" "${regress_args[@]}" &
            runtime_pids+=($!)
        fi
        for stage in "${!DIFF_TOOLS[@]}"; do
            selected "$stage" || continue
            limit=120
            # terminal-diff stops itself at its 220 s deadline; keep every stage under 240 s.
            [[ $stage == diff-terminal ]] && limit=230
            run_diff_stage "$stage" "$limit" &
            runtime_pids+=($!)
        done
    else
        for stage in "${RUNTIME_STAGES[@]}"; do
            selected "$stage" || continue
            skip_stage "$stage" 'cargo-build or binary snapshot did not pass; refusing to test a stale binary'
        done
    fi
    for pid in "${runtime_pids[@]}"; do wait "$pid" || :; done
    wait "$cargo_test_pid" || :
    wait "$static_pid" || :
    [[ -n $runner_tests_pid ]] && { wait "$runner_tests_pid" || :; }

    # Step 9: no data written since Step 3 may have been lost at writeback. A failure that an earlier
    # invocation recorded into this run root stands: the artifacts it put at risk are still the ones in use.
    writeback_status=
    if [[ -f $RUN_ROOT/stages/writeback.tsv ]]; then
        IFS=$'\t' read -r _ writeback_status _ <"$RUN_ROOT/stages/writeback.tsv"
    fi
    if [[ -n $writeback_status && $writeback_status != PASS ]]; then
        printf '%-24s %s kept from an earlier invocation into this run root\n' writeback "$writeback_status"
    else
        run_stage writeback 120 /usr/bin/python3 "$ROOT/tests/lib/check-writeback.py" \
            "$TARGET_FD=$TARGET_DIR" "$RUN_ROOT_FD=$RUN_ROOT" || :
    fi
fi

# Step 10: summarize every stage of the scope that this run root has recorded.
ENDED_NS=$(date +%s%N)
TOTAL_MS=$(((ENDED_NS - STARTED_NS) / 1000000))
EXPECTED_REGRESS=${#QUICK_CASES[@]}
[[ $SCOPE == full ]] && EXPECTED_REGRESS=216
PARTIAL=false
[[ -n $ONLY ]] && PARTIAL=true

/usr/bin/python3 - "$RUN_ROOT" "$SCOPE" "$TOTAL_MS" "$EXPECTED_REGRESS" "$PARTIAL" "${SCOPE_STAGES[@]}" <<'PY'
import json
import pathlib
import sys

root = pathlib.Path(sys.argv[1])
scope = sys.argv[2]
duration_ms = int(sys.argv[3])
expected_regress = int(sys.argv[4])
partial = sys.argv[5] == "true"
stage_order = sys.argv[6:]
stages, missing = [], []
for label in stage_order:
    record = root / "stages" / f"{label}.tsv"
    if not record.exists():
        missing.append(label)
        continue
    fields = record.read_text().rstrip("\n").split("\t")
    stages.append({
        "name": fields[0],
        "status": fields[1],
        "exit_code": int(fields[2]),
        "duration_ms": int(fields[3]),
        "log": fields[4],
    })

passed = all(stage["status"] in ("PASS", "FLAKY") for stage in stages)
# A partial invocation judges only what has run so far; a complete or --report run needs every stage.
passed = passed and (partial or not missing)
regress = {"selected": expected_regress, "completed": 0, "pending": expected_regress,
           "pass": 0, "fail": 0, "timeout": 0}
regress_summary = root / "upstream-regress" / "summary.tsv"
if regress_summary.exists():
    for line in regress_summary.read_text().splitlines():
        key, value = line.split("\t", 1)
        regress[key] = int(value)
if any(stage["name"] == "upstream-regress" for stage in stages):
    passed = passed and all(regress[key] == expected_regress for key in ("selected", "completed", "pass"))
    passed = passed and regress["pending"] == 0 and regress["fail"] == 0 and regress["timeout"] == 0
exit_code = 0 if passed else 1
flaky = [stage["name"] for stage in stages if stage["status"] == "FLAKY"]
failed = [stage["name"] for stage in stages if stage["status"] not in ("PASS", "FLAKY")]
summary = {
    "outcome": "PASS" if passed else "FAIL",
    "scope": scope,
    "partial": partial,
    "duration_ms": duration_ms,
    "artifacts": str(root),
    "stages": stages,
    "missing": missing,
    "flaky": flaky,
    "regression": regress,
}
(root / "summary.json").write_text(json.dumps(summary, indent=2, sort_keys=True) + "\n")
with (root / "summary.tsv").open("w") as out:
    out.write("kind\tname\tstatus\texit_code\tduration_ms\tlog\n")
    for stage in stages:
        out.write(f"stage\t{stage['name']}\t{stage['status']}\t{stage['exit_code']}\t"
                  f"{stage['duration_ms']}\t{stage['log']}\n")
    for label in missing:
        out.write(f"stage\t{label}\tMISSING\t-\t0\t-\n")
    out.write(f"regression\t{scope}\t{summary['outcome']}\t{exit_code}\t{duration_ms}\t{root / 'upstream-regress'}\n")

if any(stage["name"] == "upstream-regress" for stage in stages):
    print(f"REGRESSION selected={regress['selected']} completed={regress['completed']} "
          f"pending={regress['pending']} pass={regress['pass']} fail={regress['fail']} "
          f"timeout={regress['timeout']}")
for name in failed:
    log = next(stage["log"] for stage in stages if stage["name"] == name)
    print(f"FAILED {name} log={log}")
if flaky:
    print(f"FLAKY {','.join(flaky)}")
if missing:
    print(f"{'NOT_RUN' if partial else 'MISSING'} {','.join(missing)}")
print(f"VERIFY {summary['outcome']} scope={scope} partial={str(partial).lower()} "
      f"duration_ms={duration_ms} artifacts={root}")
print(f"SUMMARY_JSON {root / 'summary.json'}")
raise SystemExit(exit_code)
PY
