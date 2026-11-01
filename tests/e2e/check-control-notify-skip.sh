#!/usr/bin/env bash
# Runs inside the control-notify-skip sandbox. A control client that a
# notification skips must not stop later control clients from receiving it:
# control-notify.c moves on to the next client with `continue`.
#
# Two sessions, one control client attached to each. The client of "one"
# connects first, so it is visited first, and its session does not link the
# window of "two". Splitting that window must still send %layout-change to the
# client of "two".

set -u
source "$(dirname "$(readlink -f "${BASH_SOURCE[0]}")")/../lib/sandbox.sh"

binary=
socket=
evidence=
while [[ $# -gt 0 ]]; do
    case $1 in
        --binary) binary=$2; shift 2 ;;
        --socket) socket=$2; shift 2 ;;
        --evidence) evidence=$2; shift 2 ;;
        *) printf 'usage: %s --binary PATH --socket PATH --evidence DIR\n' "$0" >&2; exit 2 ;;
    esac
done
[[ -n $binary && -n $socket && -n $evidence ]] || { printf 'missing argument\n' >&2; exit 2; }

trace() {
    printf '%s phase=%s %s\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "$1" "${2:-}" >>"$evidence/check.log"
}

tmux_cmd() {
    "$TIMEOUT_BIN" 5s "$binary" -S "$socket" -f /dev/null "$@"
}

client_pids=()
cleanup() {
    tmux_cmd kill-server >/dev/null 2>&1
    exec 3>&- 4>&-
    local pid
    for pid in "${client_pids[@]}"; do
        "$TIMEOUT_BIN" 5s tail --pid="$pid" -f /dev/null
    done
}

fail() {
    trace fail "$1"
    printf 'FAIL: %s\n' "$1" >&2
    cleanup
    exit 1
}

# Polls a condition for up to ten seconds instead of sleeping a fixed time.
wait_for() {
    local deadline=$((SECONDS + 10))
    until "$@"; do
        ((SECONDS < deadline)) || return 1
        sleep 0.05
    done
}

client_count_is() {
    [[ $(tmux_cmd list-clients -F x 2>/dev/null | wc -l) -eq $1 ]]
}

has_layout_change() {
    grep -q '^%layout-change ' "$1"
}

# Starts a control client on `session`, holding its stdin open on fd `fd`.
start_control_client() {
    local name=$1 session=$2 fd=$3
    mkfifo "$evidence/$name.in" || fail "mkfifo $name"
    "$binary" -S "$socket" -f /dev/null -C attach -t "$session" \
        <"$evidence/$name.in" >"$evidence/$name.out" 2>"$evidence/$name.err" &
    client_pids+=("$!")
    eval "exec $fd>\"\$evidence/\$name.in\""
    trace client-started "name=$name session=$session pid=$!"
}

trace start "binary=$binary socket=$socket"
tmux_cmd new-session -d -s one -x 80 -y 24 || fail "new-session one"
tmux_cmd new-session -d -s two -x 80 -y 24 || fail "new-session two"

start_control_client first one 3
wait_for client_count_is 1 || fail "first control client did not attach"
start_control_client second two 4
wait_for client_count_is 2 || fail "second control client did not attach"

tmux_cmd split-window -d -t two: || fail "split-window in session two"
trace split-window-done

wait_for has_layout_change "$evidence/second.out" ||
    fail "control client of session two got no %layout-change after the first client was skipped"
if has_layout_change "$evidence/first.out"; then
    fail "control client of session one got %layout-change for a window its session does not link"
fi

trace pass "second=$(grep -c '^%layout-change ' "$evidence/second.out")"
cleanup
printf 'PASS\n'
