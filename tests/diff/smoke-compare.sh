#!/usr/bin/env bash
# Compare a fixed command sequence and foreground-server diagnostics.
set -u
SCRIPT=$(readlink -f "$0")

commands=(
    'new-session -d -s a -x 80 -y 24'
    'new-window -t a'
    'split-window -t a:1'
    'split-window -h -t a:1'
    'select-layout -t a:1 tiled'
    'select-layout -t a:1 main-vertical'
    'new-session -d -s b -t a'
    'set-hook -g after-new-window "set -g @hooked yes"'
    'new-window -t a'
    'show -gv @hooked'
    'copy-mode -t a:1.0'
    'send-keys -X -t a:1.0 cursor-up'
    'send-keys -X -t a:1.0 begin-selection'
    'send-keys -X -t a:1.0 cursor-left'
    'send-keys -X -t a:1.0 copy-selection-and-cancel'
    'choose-tree -t a:1.1'
    'send-keys -t a:1.1 Down Down Enter'
    'customize-mode -t a:0'
    'send-keys -t a:0 Down Down Enter'
    'send-keys -t a:0 q'
    'run-shell "echo ran"'
    'wait-for -S chan'
    'set -g status-left "#{session_name}:#{window_index}"'
    'display-message -p "#{session_name} #{window_index} #{pane_index} #{window_layout}"'
    'swap-window -s a:0 -t a:1'
    'kill-pane -t a:1.1'
    'rename-session -t b c'
    'kill-session -t c'
    'list-windows -a'
    'list-panes -a'
    'show-buffer'
)

if [[ ${1:-} == --inner ]]; then
    [[ ${TMUX_TMPDIR:-} == /tmp/work/sockets && $# == 2 ]] || exit 2
    source "$(dirname "$SCRIPT")/../lib/sandbox.sh"
    binary=$2
    work=/tmp/work
    socket="$work/server.sock"
    timed_out=0
    tm() {
        "$TIMEOUT_BIN" 10 "$binary" -S "$socket" "$@"
        local status=$?
        [[ $status != 124 && $status != 137 ]] || timed_out=1
        return "$status"
    }
    wait_for_shells() {
        local state screen
        # Socket readiness does not order shell output against resize or automatic rename.
        for _ in $(seq 1 50); do
            state=$(tm display-message -p -t a '#{pane_id}|#{pane_current_command}|#{window_name}|#{cursor_x},#{cursor_y}|#{history_size}') || return 2
            screen=$(tm capture-pane -p -t a) || return 2
            printf 'TRACE state=%s screen=%q\n' "$state" "$screen" >>"$work/evidence/readiness.log"
            [[ $state != *\|sh\|sh\|* || $screen != *'$'* ]] || return 0
            sleep 0.05
        done
        printf 'ERROR shell startup/automatic rename did not settle (see evidence/readiness.log)\n' >&2
        return 2
    }
    cleanup() { tm kill-server >/dev/null 2>&1 || :; }
    trap cleanup EXIT
    printf 'TRACE start binary=%s work=%s\n' "$binary" "$work"
    tm -f /dev/null -D >"$work/server.out" 2>"$work/server.err" &
    server=$!
    for _ in $(seq 1 50); do
        [[ -S $socket ]] && break
        sleep 0.05
    done
    [[ -S $socket ]] || { printf 'ERROR server socket did not appear\n' >&2; exit 2; }
    for command in "${commands[@]}"; do
        if [[ $command == 'list-windows -a' ]]; then
            name_ready=0
            for _ in $(seq 1 50); do
                state=$(tm display-message -p -t a:1 '#{pane_in_mode}|#{window_name}') || exit 2
                printf 'TRACE mode-name state=%s\n' "$state" >>"$work/evidence/readiness.log"
                if [[ $state == '1|[tmux]' ]]; then
                    name_ready=1
                    break
                fi
                sleep 0.05
            done
            [[ $name_ready == 1 ]] || { printf 'ERROR mode automatic rename did not settle (see evidence/readiness.log)\n' >&2; exit 2; }
        fi
        # Preserve the original runner's deliberate whitespace splitting.
        # shellcheck disable=SC2086
        tm $command
        printf 'TRACE rc=%s command=%s\n' "$?" "$command"
        case $command in
            new-session\ *\ -t\ *) ;; # A linked session does not spawn a pane.
            new-session\ *|new-window\ *|split-window\ *) wait_for_shells || exit 2 ;;
        esac
    done
    tm display-message -p 'TRACE server alive'
    tm kill-server 2>/dev/null
    wait "$server" 2>/dev/null
    status=$?
    printf 'TRACE server exit=%s\n' "$status"
    printf '%s\n' "--- server stderr ($work/server.err)"
    head -c 6000 "$work/server.err"
    [[ $status != 124 && $status != 137 && $timed_out == 0 ]] || exit 2
    trap - EXIT
    exit 0
fi

DIFF_TOOL=smoke-compare
DIFF_WALL=90s
source "$(dirname "$SCRIPT")/diff-common.sh"
diff_entry "$@"

for side in candidate baseline; do
    binary=$candidate
    [[ $side != baseline ]] || binary=$baseline
    work="$run_root/$side"
    mkdir -p "$work"/{home,tmp,sockets,evidence}
    sandbox_build_bwrap "$work" ""
    if ! "$TIMEOUT_BIN" --foreground -k 2s 40s "${SANDBOX_BWRAP[@]}" \
        --setenv TERM xterm --setenv LC_ALL C.UTF-8 --setenv RUST_BACKTRACE 1 \
        --chdir /tmp/work -- /bin/bash "$SCRIPT" --inner "$binary" \
        >"$work/runner.log" 2>&1; then
        printf 'ERROR side=%s runner failed (see %s/runner.log)\n' "$side" "$work" >&2
        exit 2
    fi
    grep -v -e '^TRACE start' -e 'server stderr' "$work/runner.log" >"$run_root/$side.txt"
    printf 'TRACE side=%s lines=%s\n' "$side" "$(wc -l <"$run_root/$side.txt")"
done
if grep -q panicked "$run_root/candidate/server.err"; then
    printf 'DIFF panic (see %s/candidate/server.err)\n' "$run_root"
    exit 1
fi
if diff "$run_root/candidate.txt" "$run_root/baseline.txt" >"$run_root/diff.txt"; then
    printf 'TRACE outputs SAME\n'
else
    printf 'DIFF (see %s/diff.txt)\n' "$run_root"
    head -40 "$run_root/diff.txt"
    exit 1
fi
