#!/usr/bin/env bash

set -u

SCRIPT_DIR=$(dirname "$(readlink -f "$0")")
# shellcheck disable=SC1091
source "$SCRIPT_DIR/../lib/sandbox.sh"

usage() {
    cat >&2 <<'EOF'
usage: tests/e2e/bootstrap.sh [--baseline PATH] [--binary PATH] [--ld-library-path PATH] [--run-root PATH]

Runs the focused WP3 legacy bootstrap checks against the current binary. When
--baseline is supplied, checks the baseline first and current second. Evidence
is retained under _ref/tmp.
EOF
}

trace() {
    printf '%s phase=%s %s\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "$1" "${2:-}" >>"$SANDBOX_RUN_ROOT/trace.log"
}

binary="$SOMA_TEST_ROOT/target/debug/tmux"
baseline=
baseline_set=0
library_path=
run_root=
while [[ $# -gt 0 ]]; do
    case $1 in
        --baseline)
            [[ $# -ge 2 ]] || { usage; exit 2; }
            baseline=$2
            baseline_set=1
            shift 2
            ;;
        --binary)
            [[ $# -ge 2 ]] || { usage; exit 2; }
            binary=$2
            shift 2
            ;;
        --ld-library-path)
            [[ $# -ge 2 ]] || { usage; exit 2; }
            library_path=$2
            shift 2
            ;;
        --run-root)
            [[ $# -ge 2 ]] || { usage; exit 2; }
            run_root=$2
            shift 2
            ;;
        -h | --help)
            usage
            exit 0
            ;;
        *)
            usage
            exit 2
            ;;
    esac
done

sandbox_require_tools || exit $?
if [[ $baseline_set -eq 1 ]]; then
    baseline=$(sandbox_resolve_binary "$baseline") || exit $?
fi
binary=$(sandbox_resolve_binary "$binary") || exit $?
sandbox_new_run wp3-bootstrap-selfcontained "$run_root" || exit $?
mkdir "$SANDBOX_RUN_ROOT/bin" "$SANDBOX_RUN_ROOT/bin/current"
if [[ $baseline_set -eq 1 ]]; then
    mkdir "$SANDBOX_RUN_ROOT/bin/baseline"
fi

trace snapshot-start "baseline=${baseline:-none} current=$binary"
if [[ $baseline_set -eq 1 ]] &&
    ! cp -- "$baseline" "$SANDBOX_RUN_ROOT/bin/baseline/tmux"; then
    trace snapshot-failed
    exit 2
fi
if ! cp -- "$binary" "$SANDBOX_RUN_ROOT/bin/current/tmux"; then
    trace snapshot-failed
    exit 2
fi
binary_snapshots=("$SANDBOX_RUN_ROOT/bin/current/tmux")
if [[ $baseline_set -eq 1 ]]; then
    binary_snapshots=("$SANDBOX_RUN_ROOT/bin/baseline/tmux" "${binary_snapshots[@]}")
fi
chmod 0555 "${binary_snapshots[@]}"
sha256sum "${binary_snapshots[@]}" >"$SANDBOX_RUN_ROOT/evidence/binaries.sha256"
trace snapshot-ready

cc=$(command -v cc) || {
    trace compile-failed "missing-system-cc"
    exit 2
}
trace compile-start "cc=$cc"
set +e
TMPDIR="$SANDBOX_RUN_ROOT/tmp" /usr/bin/timeout --foreground -k 1s 10s \
    /usr/bin/env -u RUSTFLAGS -u CARGO_ENCODED_RUSTFLAGS \
    /usr/bin/prlimit --core=0 -- \
    "$cc" -std=c11 -Wall -Wextra -Werror -O2 \
    "$SOMA_TEST_ROOT/tests/fixtures/bootstrap_probe.c" \
    -o "$SANDBOX_RUN_ROOT/bin/bootstrap-probe" \
    >"$SANDBOX_RUN_ROOT/evidence/probe-compile.stdout" \
    2>"$SANDBOX_RUN_ROOT/evidence/probe-compile.stderr"
probe_status=$?
TMPDIR="$SANDBOX_RUN_ROOT/tmp" /usr/bin/timeout --foreground -k 1s 10s \
    /usr/bin/env -u RUSTFLAGS -u CARGO_ENCODED_RUSTFLAGS \
    /usr/bin/prlimit --core=0 -- \
    "$cc" -std=c11 -Wall -Wextra -Werror -O2 -fPIC -shared \
    "$SOMA_TEST_ROOT/tests/fixtures/bootstrap_fault.c" -ldl \
    -o "$SANDBOX_RUN_ROOT/bin/bootstrap-fault.so" \
    >"$SANDBOX_RUN_ROOT/evidence/fault-compile.stdout" \
    2>"$SANDBOX_RUN_ROOT/evidence/fault-compile.stderr"
fault_status=$?
set -e
printf '%s\n' "$probe_status" >"$SANDBOX_RUN_ROOT/evidence/probe-compile.exit"
printf '%s\n' "$fault_status" >"$SANDBOX_RUN_ROOT/evidence/fault-compile.exit"
if [[ $probe_status -ne 0 || $fault_status -ne 0 ]]; then
    trace compile-failed "probe=$probe_status fault=$fault_status"
    printf 'FAIL: bootstrap fixture compile failed; evidence: %s\n' "$SANDBOX_RUN_ROOT" >&2
    exit 2
fi
chmod 0555 "$SANDBOX_RUN_ROOT/bin/bootstrap-probe" \
    "$SANDBOX_RUN_ROOT/bin/bootstrap-fault.so" "$SANDBOX_RUN_ROOT/bin"
sha256sum "$SANDBOX_RUN_ROOT/bin/bootstrap-probe" \
    "$SANDBOX_RUN_ROOT/bin/bootstrap-fault.so" >"$SANDBOX_RUN_ROOT/evidence/fixtures.sha256"
trace compile-ready

sandbox_build_bwrap "$SANDBOX_RUN_ROOT" "$library_path"
checker_args=(
    --current /tmp/work/bin/current/tmux
    --probe /tmp/work/bin/bootstrap-probe
    --fault /tmp/work/bin/bootstrap-fault.so
    --evidence /tmp/work/evidence
)
if [[ $baseline_set -eq 1 ]]; then
    checker_args=(--baseline /tmp/work/bin/baseline/tmux "${checker_args[@]}")
fi
trace sandbox-start
set +e
/usr/bin/timeout --foreground -k 2s 90s \
    /usr/bin/env -u RUSTFLAGS -u CARGO_ENCODED_RUSTFLAGS \
    /usr/bin/prlimit --core=0 --as=8589934592 -- \
    "${SANDBOX_BWRAP[@]}" \
    --chdir "$SOMA_TEST_ROOT" \
    -- /usr/bin/python3 tests/e2e/check-bootstrap.py "${checker_args[@]}" \
    >"$SANDBOX_RUN_ROOT/runner.stdout" 2>"$SANDBOX_RUN_ROOT/runner.stderr"
status=$?
set -e

printf '%s\n' "$status" >"$SANDBOX_RUN_ROOT/exit-code.txt"
trace sandbox-finished "status=$status"
if [[ $status -ne 0 ]]; then
    printf 'FAIL: bootstrap check exited %d; evidence: %s\n' "$status" "$SANDBOX_RUN_ROOT" >&2
    exit "$status"
fi
printf 'PASS: bootstrap evidence written to %s\n' "$SANDBOX_RUN_ROOT"
