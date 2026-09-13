#!/usr/bin/env bash

set -u

SCRIPT_DIR=$(dirname "$(readlink -f "$0")")
# shellcheck disable=SC1091
source "$SCRIPT_DIR/../lib/sandbox.sh"

usage() {
    cat >&2 <<'EOF'
usage: tests/e2e/cli-smoke.sh [--binary PATH] [--ld-library-path PATH] [--run-root PATH]

Runs the fixed next-3.9 CLI/server smoke contract in a private bwrap sandbox.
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
sandbox_new_run soma-cli-smoke "$run_root" || exit $?
sandbox_build_bwrap "$SANDBOX_RUN_ROOT" "$library_path"

set +e
# shellcheck disable=SC2016
/usr/bin/timeout --foreground -k 2s 30s \
    /usr/bin/prlimit --core=0 --as=8589934592 -- \
    "${SANDBOX_BWRAP[@]}" \
    --setenv TEST_TMUX "$binary" \
    --chdir /tmp/work \
    -- /bin/sh -eu -c '
        tmux=$TEST_TMUX
        socket=/tmp/work/sockets/cli
        evidence=/tmp/work/evidence

        run_case() {
            label=$1
            expected_status=$2
            shift 2
            if "$tmux" -S "$socket" -f /dev/null "$@" \
                >"$evidence/$label.stdout" 2>"$evidence/$label.stderr"; then
                status=0
            else
                status=$?
            fi
            printf "%s\n" "$status" >"$evidence/$label.exit"
            if [ "$status" -ne "$expected_status" ]; then
                echo "$label: expected exit $expected_status, got $status" >&2
                exit 1
            fi
        }

        assert_empty() {
            [ ! -s "$1" ] || { echo "expected empty file: $1" >&2; exit 1; }
        }

        trap '"'"'"$tmux" -S "$socket" -f /dev/null kill-server >/dev/null 2>&1 || :'"'"' EXIT HUP INT TERM

        run_case version 0 -V
        printf "tmux next-3.9\n" | cmp -s - "$evidence/version.stdout"
        assert_empty "$evidence/version.stderr"

        run_case new-session 0 new-session -d -s port-smoke -x 80 -y 24 /bin/sh
        assert_empty "$evidence/new-session.stdout"
        assert_empty "$evidence/new-session.stderr"

        run_case list-sessions 0 list-sessions -F "#{session_id} #{session_name} #{session_windows} #{session_attached}"
        printf "\$0 port-smoke 1 0\n" | cmp -s - "$evidence/list-sessions.stdout"
        assert_empty "$evidence/list-sessions.stderr"

        run_case list-panes 0 list-panes -t =port-smoke -F "#{pane_id} #{pane_dead} #{pane_width}x#{pane_height}"
        printf "%%0 0 80x24\n" | cmp -s - "$evidence/list-panes.stdout"
        assert_empty "$evidence/list-panes.stderr"

        run_case invalid-command 1 no-such-port-command
        assert_empty "$evidence/invalid-command.stdout"
        printf "unknown command: no-such-port-command\n" | cmp -s - "$evidence/invalid-command.stderr"

        run_case kill-server 0 kill-server
        assert_empty "$evidence/kill-server.stdout"
        assert_empty "$evidence/kill-server.stderr"
        trap - EXIT HUP INT TERM
        printf "PASS\n" >"$evidence/status.txt"
    ' cli-smoke >"$SANDBOX_RUN_ROOT/runner.stdout" 2>"$SANDBOX_RUN_ROOT/runner.stderr"
status=$?
set -e

printf '%s\n' "$status" >"$SANDBOX_RUN_ROOT/exit-code.txt"
if [[ $status -ne 0 ]]; then
    printf 'FAIL: CLI smoke exited %d; evidence: %s\n' "$status" "$SANDBOX_RUN_ROOT" >&2
    exit "$status"
fi
printf 'PASS: CLI smoke evidence written to %s\n' "$SANDBOX_RUN_ROOT"
