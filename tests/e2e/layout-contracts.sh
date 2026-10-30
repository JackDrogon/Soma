#!/usr/bin/env bash

set -u
SCRIPT_DIR=$(dirname "$(readlink -f "$0")")
# shellcheck disable=SC1091
source "$SCRIPT_DIR/../lib/sandbox.sh"

binary="$SOMA_TEST_ROOT/target/debug/tmux"
baseline="$SOMA_TEST_ROOT/_ref/baseline/sync-95c1c3d7-sgr58-osc8/tmux"
run_root=
while [[ $# -gt 0 ]]; do
    case $1 in
        --binary) binary=$2; shift 2 ;;
        --baseline) baseline=$2; shift 2 ;;
        --run-root) run_root=$2; shift 2 ;;
        *) printf 'usage: %s [--binary PATH] [--baseline PATH] [--run-root PATH]\n' "$0" >&2; exit 2 ;;
    esac
done

sandbox_require_tools || exit $?
binary=$(sandbox_resolve_binary "$binary") || exit $?
baseline=$(sandbox_resolve_binary "$baseline") || exit $?
sandbox_new_run soma-layout "$run_root" || exit $?
sandbox_build_bwrap "$SANDBOX_RUN_ROOT" ""

/usr/bin/timeout --foreground -k 2s 45s \
    /usr/bin/prlimit --core=0 --as=8589934592 -- \
    "${SANDBOX_BWRAP[@]}" \
    --chdir "$SOMA_TEST_ROOT" \
    -- /usr/bin/python3 tests/e2e/check-layout-contracts.py \
        --baseline "$baseline" --binary "$binary" \
        --evidence /tmp/work/evidence \
    >"$SANDBOX_RUN_ROOT/runner.stdout" 2>"$SANDBOX_RUN_ROOT/runner.stderr"
status=$?
printf '%s\n' "$status" >"$SANDBOX_RUN_ROOT/exit-code.txt"
if [[ $status -ne 0 ]]; then
    printf 'FAIL: layout contracts exited %d; evidence: %s\n' "$status" "$SANDBOX_RUN_ROOT" >&2
    exit "$status"
fi
printf 'PASS: layout contracts evidence written to %s\n' "$SANDBOX_RUN_ROOT"
