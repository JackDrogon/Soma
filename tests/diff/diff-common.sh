#!/usr/bin/env bash

# Public entry points set DIFF_TOOL, DIFF_WALL and optionally DIFF_HAS_GROUP.
# The worker only orchestrates bwrap; it never executes tmux on the host.
source "$(dirname "${BASH_SOURCE[0]}")/../lib/sandbox.sh"

diff_result() {
    local status=$1 detail=$2 verdict=ERROR
    case $status in
        0) verdict=SAME ;;
        1) verdict=DIFF ;;
        3) verdict=UNSTABLE ;;
    esac
    printf 'RESULT %s %s %s run_root=%s\n' "$verdict" "$DIFF_TOOL" "$detail" "${run_root:--}"
}

diff_usage() {
    printf 'usage: %s [--binary PATH] --baseline PATH [--run-root ABS_PATH]' "$0" >&2
    [[ ${DIFF_HAS_GROUP:-0} != 1 ]] || printf ' [--group NAME|all]' >&2
    printf '\n' >&2
}

diff_entry() {
    if [[ ${1:-} == --worker && ${SOMA_DIFF_WORKER:-} == "$DIFF_TOOL" && $# == 5 ]]; then
        candidate=$2 baseline=$3 run_root=$4 group=$5
        return 0
    fi

    candidate="$SOMA_TEST_ROOT/target/debug/tmux"
    baseline= run_root= group=all
    # Fail closed even if shell setup or a dependency exits before the runner.
    trap 'diff_result 2 setup' EXIT
    while [[ $# -gt 0 ]]; do
        case $1 in
            --binary|--baseline|--run-root|--group)
                if [[ $# -lt 2 || -z $2 ]]; then
                    diff_usage
                    exit 2
                fi
                case $1 in
                    --binary) candidate=$2 ;;
                    --baseline) baseline=$2 ;;
                    --run-root) run_root=$2 ;;
                    --group)
                        [[ ${DIFF_HAS_GROUP:-0} == 1 ]] || { diff_usage; exit 2; }
                        group=$2 ;;
                esac
                shift 2 ;;
            --help|-h)
                diff_usage
                trap - EXIT
                exit 0 ;;
            *) diff_usage; exit 2 ;;
        esac
    done
    [[ -n $baseline ]] || { diff_usage; exit 2; }
    if [[ ${DIFF_HAS_GROUP:-0} == 1 ]]; then
        case $group in
            all|targets|float|layout|spawn|session|capture) ;;
            *) printf 'ERROR unknown group: %s\n' "$group" >&2; exit 2 ;;
        esac
    fi
    sandbox_require_tools || exit 2
    candidate=$(sandbox_resolve_binary "$candidate") || exit 2
    baseline=$(sandbox_resolve_binary "$baseline") || exit 2
    sandbox_new_run "soma-diff-$DIFF_TOOL" "$run_root" || exit 2
    run_root=$SANDBOX_RUN_ROOT
    printf 'TRACE tool=%s candidate=%s baseline=%s run_root=%s\n' \
        "$DIFF_TOOL" "$candidate" "$baseline" "$run_root"

    local status
    if SOMA_DIFF_WORKER="$DIFF_TOOL" /usr/bin/timeout -k 2s "$DIFF_WALL" \
        /bin/bash "$(readlink -f "$0")" --worker "$candidate" "$baseline" "$run_root" "$group" \
        >"$run_root/runner.stdout" 2>"$run_root/runner.stderr"; then
        status=0
    else
        status=$?
    fi
    cat "$run_root/runner.stdout"
    cat "$run_root/runner.stderr" >&2
    case $status in
        0|1|2|3) ;;
        *) printf 'ERROR worker exited %s (wall limit %s)\n' "$status" "$DIFF_WALL" >&2; status=2 ;;
    esac
    printf '%s\n' "$status" >"$run_root/exit-code.txt"
    trap - EXIT
    diff_result "$status" "group=$group"
    exit "$status"
}
