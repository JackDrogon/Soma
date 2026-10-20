#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR=$(dirname "$(readlink -f "$0")")
# shellcheck disable=SC1091
source "$SCRIPT_DIR/../lib/sandbox.sh"

binary=
library_path=
run_root=
scenario=all
while [[ $# -gt 0 ]]; do
    case $1 in
        --binary) binary=$2; shift 2 ;;
        --ld-library-path) library_path=$2; shift 2 ;;
        --run-root) run_root=$2; shift 2 ;;
        --case) scenario=$2; shift 2 ;;
        *) printf 'usage: bash %s --binary PATH [--ld-library-path PATH] [--run-root PATH] [--case all|expansion]\n' "$0" >&2; exit 2 ;;
    esac
done
[[ -n $binary ]] || { printf 'ERROR --binary is required\n' >&2; exit 2; }
[[ $scenario == all || $scenario == expansion ]] || exit 2
sandbox_require_tools
binary=$(sandbox_resolve_binary "$binary")
sandbox_new_run soma-config "$run_root"
sandbox_bind_binary "$binary" "$SANDBOX_RUN_ROOT" /tmp/work/tmux >"$SANDBOX_RUN_ROOT/binary.sha256"
printf '%s\n' "binary=$binary" "ld-library-path=$library_path" "case=$scenario" >"$SANDBOX_RUN_ROOT/config.txt"
sandbox_build_bwrap "$SANDBOX_RUN_ROOT" "$library_path"
status=0
/usr/bin/timeout --foreground -k 2s 35s \
    /usr/bin/prlimit --core=0 --as=8589934592 -- \
    "${SANDBOX_BWRAP[@]}" --setenv LC_ALL C.UTF-8 --setenv LANG C.UTF-8 \
    --chdir "$SOMA_TEST_ROOT" -- /usr/bin/python3 -B tests/e2e/check-config-contracts.py \
    --binary /tmp/work/tmux --socket /tmp/work/sockets/config \
    --evidence /tmp/work/evidence --case "$scenario" \
    >"$SANDBOX_RUN_ROOT/runner.stdout" 2>"$SANDBOX_RUN_ROOT/runner.stderr" || status=$?
printf '%s\n' "$status" >"$SANDBOX_RUN_ROOT/exit-code.txt"
printf 'config contracts status=%s evidence=%s\n' "$status" "$SANDBOX_RUN_ROOT"
exit "$status"
