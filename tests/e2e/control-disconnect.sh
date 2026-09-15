#!/usr/bin/env bash

set -u

SCRIPT_DIR=$(dirname "$(readlink -f "$0")")
# shellcheck disable=SC1091
source "$SCRIPT_DIR/../lib/sandbox.sh"

usage() {
    cat >&2 <<'EOF'
usage: tests/e2e/control-disconnect.sh [--binary PATH] [--ld-library-path PATH] [--run-root PATH]

Runs a bounded control-client disconnect regression in a private bwrap sandbox.
The binary defaults to target/debug/tmux. Evidence is retained under _ref/tmp.
EOF
}

trace() {
    printf '%s phase=%s %s\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "$1" "${2:-}" \
        >>"$SANDBOX_RUN_ROOT/trace.log"
}

original_argv=("$0" "$@")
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
sandbox_new_run control-disconnect "$run_root" || exit $?
mkdir "$SANDBOX_RUN_ROOT/bin"
printf '%s\0' "${original_argv[@]}" >"$SANDBOX_RUN_ROOT/evidence/driver-argv.nul"

trace snapshot-start "source=$binary"
if ! cp -- "$binary" "$SANDBOX_RUN_ROOT/bin/tmux" ||
    ! chmod 0555 "$SANDBOX_RUN_ROOT/bin/tmux" ||
    ! chmod 0555 "$SANDBOX_RUN_ROOT/bin" ||
    ! sha256sum "$SANDBOX_RUN_ROOT/bin/tmux" >"$SANDBOX_RUN_ROOT/evidence/binary.sha256"; then
    trace snapshot-failed
    exit 2
fi
trace snapshot-ready "$(<"$SANDBOX_RUN_ROOT/evidence/binary.sha256")"

sandbox_build_bwrap "$SANDBOX_RUN_ROOT" "$library_path"
trace sandbox-start "wall_limit_seconds=45"
set +e
PYTHONDONTWRITEBYTECODE=1 /usr/bin/timeout --foreground -k 2s 45s \
    /usr/bin/prlimit --core=0 --as=8589934592 -- \
    "${SANDBOX_BWRAP[@]}" \
    --setenv PYTHONDONTWRITEBYTECODE 1 \
    --chdir "$SOMA_TEST_ROOT" \
    -- /usr/bin/python3 tests/e2e/check-control-disconnect.py \
        --binary /tmp/work/bin/tmux \
        --socket /tmp/work/sockets/control-disconnect \
        --evidence /tmp/work/evidence \
    >"$SANDBOX_RUN_ROOT/runner.stdout" 2>"$SANDBOX_RUN_ROOT/runner.stderr"
status=$?
set -e

printf '%s\n' "$status" >"$SANDBOX_RUN_ROOT/exit-code.txt"
trace sandbox-finished "status=$status"
if [[ $status -ne 0 ]]; then
    printf 'FAIL: control disconnect check exited %d; evidence: %s\n' \
        "$status" "$SANDBOX_RUN_ROOT" >&2
    exit "$status"
fi
printf 'PASS: control disconnect evidence written to %s\n' "$SANDBOX_RUN_ROOT"
