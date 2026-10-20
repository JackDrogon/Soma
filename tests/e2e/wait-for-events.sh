#!/usr/bin/env bash
# Compare the public event-waiter surfaces, never a host/default tmux server.
# Normalization in check-wait-for-events.py replaces only the observed window
# and session IDs, waiter client names, and control guard times/command numbers.
# Field order, values, flags, framing, notifications and capture whitespace stay
# intact. Startup traffic is outside the explicitly marked control intervals.

set -euo pipefail

SCRIPT_DIR=$(dirname "$(readlink -f "$0")")
# shellcheck disable=SC1091
source "$SCRIPT_DIR/../lib/sandbox.sh"

usage() {
    printf 'usage: %s [--binary PATH] [--ld-library-path PATH] [--run-root PATH]\n' "$0" >&2
}

binary="$SOMA_TEST_ROOT/target/debug/tmux"
library_path=
run_root=
while [[ $# -gt 0 ]]; do
    case $1 in
        --binary|--ld-library-path|--run-root)
            [[ $# -ge 2 ]] || { usage; exit 2; }
            case $1 in
                --binary) binary=$2 ;;
                --ld-library-path) library_path=$2 ;;
                --run-root) run_root=$2 ;;
            esac
            shift 2
            ;;
        -h|--help) usage; exit 0 ;;
        *) usage; exit 2 ;;
    esac
done

sandbox_require_tools
binary=$(sandbox_resolve_binary "$binary")
sandbox_new_run wait-for-events "$run_root"
mkdir "$SANDBOX_RUN_ROOT/bin"

trace() {
    printf '%s %s\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "$*" >>"$SANDBOX_RUN_ROOT/trace.log"
}

trace "snapshot-start source=$binary"
sandbox_bind_binary "$binary" "$SANDBOX_RUN_ROOT" /tmp/work/bin/tmux \
    >"$SANDBOX_RUN_ROOT/evidence/binary.sha256"
chmod 0555 "$SANDBOX_RUN_ROOT/bin"
trace "snapshot-ready $(<"$SANDBOX_RUN_ROOT/evidence/binary.sha256")"
sandbox_build_bwrap "$SANDBOX_RUN_ROOT" "$library_path"
trace 'sandbox-start wall_limit_seconds=100'
set +e
/usr/bin/timeout --foreground -k 2s 100s \
    /usr/bin/prlimit --core=0 --as=8589934592 -- \
    "${SANDBOX_BWRAP[@]}" \
    --setenv LC_ALL C.UTF-8 --setenv TERM screen \
    --chdir /tmp/work \
    -- /usr/bin/python3 -B "$SCRIPT_DIR/check-wait-for-events.py" \
        --binary /tmp/work/bin/tmux --socket-dir /tmp/work/sockets \
        --evidence /tmp/work/evidence \
    >"$SANDBOX_RUN_ROOT/runner.stdout" 2>"$SANDBOX_RUN_ROOT/runner.stderr"
status=$?
set -e
printf '%s\n' "$status" >"$SANDBOX_RUN_ROOT/exit-code.txt"
trace "sandbox-finished status=$status"
printf '%s: wait-for events; evidence: %s\n' \
    "$([[ $status == 0 ]] && printf PASS || printf FAIL)" "$SANDBOX_RUN_ROOT"
exit "$status"
