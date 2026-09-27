#!/usr/bin/env bash

set -u

SCRIPT_DIR=$(dirname "$(readlink -f "$0")")
# shellcheck disable=SC1091
source "$SCRIPT_DIR/../lib/sandbox.sh"

binary="$SOMA_TEST_ROOT/target/debug/tmux"
library_path=
run_root=
while [[ $# -gt 0 ]]; do
    case $1 in
        --binary) binary=$2; shift 2 ;;
        --ld-library-path) library_path=$2; shift 2 ;;
        --run-root) run_root=$2; shift 2 ;;
        *) printf 'usage: %s [--binary PATH] [--ld-library-path PATH] [--run-root PATH]\n' "$0" >&2; exit 2 ;;
    esac
done

sandbox_require_tools || exit $?
binary=$(sandbox_resolve_binary "$binary") || exit $?
sandbox_new_run soma-lifecycle "$run_root" || exit $?
sandbox_build_bwrap "$SANDBOX_RUN_ROOT" "$library_path"

/usr/bin/timeout --foreground -k 2s 28s \
    /usr/bin/prlimit --core=0 --as=8589934592 -- \
    "${SANDBOX_BWRAP[@]}" \
    --chdir "$SOMA_TEST_ROOT" \
    -- /usr/bin/python3 tests/e2e/check-lifecycle-contracts.py \
        --binary "$binary" --socket /tmp/work/sockets/lifecycle \
        --evidence /tmp/work/evidence \
    >"$SANDBOX_RUN_ROOT/runner.stdout" 2>"$SANDBOX_RUN_ROOT/runner.stderr"
status=$?
printf '%s\n' "$status" >"$SANDBOX_RUN_ROOT/exit-code.txt"
if [[ $status -ne 0 ]]; then
    printf 'FAIL: lifecycle contracts exited %d; evidence: %s\n' "$status" "$SANDBOX_RUN_ROOT" >&2
    exit "$status"
fi
printf 'PASS: lifecycle contracts evidence written to %s\n' "$SANDBOX_RUN_ROOT"
