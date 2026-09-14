#!/usr/bin/env bash

set -u

SCRIPT_DIR=$(dirname "$(readlink -f "$0")")
# shellcheck disable=SC1091
source "$SCRIPT_DIR/../lib/sandbox.sh"

usage() {
    cat >&2 <<'EOF'
usage: tests/e2e/process-spawn.sh [--binary PATH] [--ld-library-path PATH] [--run-root PATH]

Runs focused pane and job process-spawn checks in a private bwrap sandbox.
The binary defaults to target/debug/tmux. Evidence is retained under _ref/tmp.
EOF
}

trace() {
    printf '%s phase=%s %s\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "$1" "${2:-}" >>"$SANDBOX_RUN_ROOT/trace.log"
}

binary="$SOMA_TEST_ROOT/target/debug/tmux"
library_path=
run_root=
while [[ $# -gt 0 ]]; do
    case $1 in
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
binary=$(sandbox_resolve_binary "$binary") || exit $?
sandbox_new_run wp3-process-regress "$run_root" || exit $?
mkdir "$SANDBOX_RUN_ROOT/bin"

trace snapshot-start "source=$binary"
if ! cp -- "$binary" "$SANDBOX_RUN_ROOT/bin/tmux"; then
    trace snapshot-failed
    exit 2
fi
chmod 0555 "$SANDBOX_RUN_ROOT/bin/tmux"
sha256sum "$SANDBOX_RUN_ROOT/bin/tmux" >"$SANDBOX_RUN_ROOT/evidence/binary.sha256"
trace snapshot-ready "$(cat "$SANDBOX_RUN_ROOT/evidence/binary.sha256")"

cc=$(command -v cc) || {
    trace compile-failed "missing-system-cc"
    exit 2
}
trace compile-start "cc=$cc source=$SOMA_TEST_ROOT/tests/fixtures/process_exec_probe.c"
set +e
TMPDIR="$SANDBOX_RUN_ROOT/tmp" /usr/bin/timeout --foreground -k 1s 10s \
    "$cc" -std=c11 -Wall -Wextra -Werror -O2 \
    "$SOMA_TEST_ROOT/tests/fixtures/process_exec_probe.c" \
    -o "$SANDBOX_RUN_ROOT/bin/exec-probe" \
    >"$SANDBOX_RUN_ROOT/evidence/compile.stdout" \
    2>"$SANDBOX_RUN_ROOT/evidence/compile.stderr"
compile_status=$?
set -e
printf '%s\n' "$compile_status" >"$SANDBOX_RUN_ROOT/evidence/compile.exit"
if [[ $compile_status -ne 0 ]]; then
    trace compile-failed "status=$compile_status"
    printf 'FAIL: exec probe compile exited %d; evidence: %s\n' "$compile_status" "$SANDBOX_RUN_ROOT" >&2
    exit "$compile_status"
fi
chmod 0555 "$SANDBOX_RUN_ROOT/bin/exec-probe"
chmod 0555 "$SANDBOX_RUN_ROOT/bin"
sha256sum "$SANDBOX_RUN_ROOT/bin/exec-probe" >"$SANDBOX_RUN_ROOT/evidence/probe.sha256"
trace compile-ready "$(cat "$SANDBOX_RUN_ROOT/evidence/probe.sha256")"

sandbox_build_bwrap "$SANDBOX_RUN_ROOT" "$library_path"
trace sandbox-start
set +e
/usr/bin/timeout --foreground -k 2s 30s \
    /usr/bin/prlimit --core=0 --as=8589934592 -- \
    "${SANDBOX_BWRAP[@]}" \
    --chdir "$SOMA_TEST_ROOT" \
    -- /usr/bin/python3 tests/e2e/check-process-spawn.py \
        --binary /tmp/work/bin/tmux \
        --socket /tmp/work/sockets/process-spawn \
        --evidence /tmp/work/evidence \
    >"$SANDBOX_RUN_ROOT/runner.stdout" 2>"$SANDBOX_RUN_ROOT/runner.stderr"
status=$?
set -e

printf '%s\n' "$status" >"$SANDBOX_RUN_ROOT/exit-code.txt"
trace sandbox-finished "status=$status"
if [[ $status -ne 0 ]]; then
    printf 'FAIL: process-spawn check exited %d; evidence: %s\n' "$status" "$SANDBOX_RUN_ROOT" >&2
    exit "$status"
fi
printf 'PASS: process-spawn evidence written to %s\n' "$SANDBOX_RUN_ROOT"
