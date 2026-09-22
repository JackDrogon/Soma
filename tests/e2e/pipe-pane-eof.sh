#!/usr/bin/env bash

set -u

SCRIPT_DIR=$(dirname "$(readlink -f "$0")")
# shellcheck disable=SC1091
source "$SCRIPT_DIR/../lib/sandbox.sh"

usage() {
    cat >&2 <<'EOF'
usage: tests/e2e/pipe-pane-eof.sh [--binary PATH] [--run-root PATH]

Runs a bounded pipe-pane EOF regression in a private bwrap sandbox.
EOF
}

binary="$SOMA_TEST_ROOT/target/debug/tmux"
run_root=
while [[ $# -gt 0 ]]; do
    case $1 in
        --binary)
            [[ $# -ge 2 ]] || { usage; exit 2; }
            binary=$2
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
sandbox_new_run pipe-pane-eof "$run_root" || exit $?
mkdir "$SANDBOX_RUN_ROOT/bin"
cp -- "$binary" "$SANDBOX_RUN_ROOT/bin/tmux" || exit 2
chmod 0555 "$SANDBOX_RUN_ROOT/bin/tmux" "$SANDBOX_RUN_ROOT/bin" || exit 2
sha256sum "$SANDBOX_RUN_ROOT/bin/tmux" >"$SANDBOX_RUN_ROOT/evidence/binary.sha256" || exit 2

sandbox_build_bwrap "$SANDBOX_RUN_ROOT" ""
set +e
PYTHONDONTWRITEBYTECODE=1 /usr/bin/timeout --foreground -k 2s 20s \
    /usr/bin/prlimit --core=0 --as=8589934592 -- \
    "${SANDBOX_BWRAP[@]}" \
    --setenv PYTHONDONTWRITEBYTECODE 1 \
    --chdir "$SOMA_TEST_ROOT" \
    -- /usr/bin/python3 tests/e2e/check-pipe-pane-eof.py \
        --binary /tmp/work/bin/tmux \
        --socket /tmp/work/sockets/pipe-pane-eof \
        --evidence /tmp/work/evidence \
    >"$SANDBOX_RUN_ROOT/runner.stdout" 2>"$SANDBOX_RUN_ROOT/runner.stderr"
status=$?
set -e

printf '%s\n' "$status" >"$SANDBOX_RUN_ROOT/exit-code.txt"
if [[ $status -ne 0 ]]; then
    printf 'FAIL: pipe-pane EOF check exited %d; evidence: %s\n' \
        "$status" "$SANDBOX_RUN_ROOT" >&2
    exit "$status"
fi
printf 'PASS: pipe-pane EOF evidence written to %s\n' "$SANDBOX_RUN_ROOT"
