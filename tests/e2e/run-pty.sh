#!/usr/bin/env bash

set -u

SCRIPT_DIR=$(dirname "$(readlink -f "$0")")
# shellcheck disable=SC1091
source "$SCRIPT_DIR/../lib/sandbox.sh"

usage() {
    cat >&2 <<'EOF'
usage: tests/e2e/run-pty.sh [--binary PATH] [--ld-library-path PATH] [--run-root PATH]

  Runs the 41-fact real-PTY lifecycle check in a private bwrap sandbox.
The binary defaults to target/debug/tmux. Evidence is retained under _ref/tmp.
EOF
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
sandbox_new_run soma-pty "$run_root" || exit $?
sandbox_build_bwrap "$SANDBOX_RUN_ROOT" "$library_path"

set +e
/usr/bin/timeout --foreground -k 2s 95s \
    /usr/bin/prlimit --core=0 --as=8589934592 -- \
    "${SANDBOX_BWRAP[@]}" \
    --chdir "$SOMA_TEST_ROOT" \
    -- /usr/bin/python3 tests/e2e/check-pty.py \
        --binary "$binary" \
        --socket /tmp/work/sockets/pty \
        --evidence /tmp/work/evidence \
    >"$SANDBOX_RUN_ROOT/runner.stdout" 2>"$SANDBOX_RUN_ROOT/runner.stderr"
status=$?
set -e

printf '%s\n' "$status" >"$SANDBOX_RUN_ROOT/exit-code.txt"
if [[ $status -ne 0 ]]; then
    printf 'FAIL: PTY check exited %d; evidence: %s\n' "$status" "$SANDBOX_RUN_ROOT" >&2
    exit "$status"
fi
printf 'PASS: PTY evidence written to %s\n' "$SANDBOX_RUN_ROOT"
