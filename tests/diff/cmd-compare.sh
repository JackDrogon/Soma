#!/usr/bin/env bash

# Compare cmd-target command groups against the frozen baseline. Each command
# is one whitespace-split argument list; format strings contain no spaces.
set -euo pipefail
SCRIPT=$(readlink -f "$0")
DIFF_TOOL=cmd-compare
DIFF_WALL=210s
DIFF_HAS_GROUP=1
source "$(dirname "$SCRIPT")/diff-common.sh"

groups=(targets float layout spawn session capture)

write_commands() {
    local output=$1

    case $group in
        targets)
            cat >"$output" <<'EOF'
new-session -d -s a -x 81 -y 24
split-window -h -t a:0.0
split-window -v -t a:0.1
display -p -t a:0.{top-right} #{pane_id}
display -p -t a:0.{bottom-left} #{pane_id}
display -p -t a:0.{left} #{pane_id}
kill-pane -t a:0.9
show-environment -t nosuch
choose-tree -t a:0.0
send-keys -t a:0.0 Down Enter
list-panes -a -F #{pane_id},#{pane_active}
EOF
            ;;
        float)
            cat >"$output" <<'EOF'
new-session -d -s a -x 80 -y 24
split-window -h -t a:0
break-pane -W -s a:0.1 -x 20 -y 6 -X 5 -Y 3
list-panes -F #{pane_id},#{pane_left},#{pane_top},#{pane_width}x#{pane_height},#{pane_active}
display -p #{window_layout}
join-pane -s a:0.1 -t a:0.1
resize-pane -Z -t a:0.0
break-pane -W -s a:0.1
break-pane -d -n moved -s a:0.1
join-pane -h -d -s a:1 -t a:0.0
EOF
            ;;
        layout)
            cat >"$output" <<'EOF'
new-session -d -s a -x 80 -y 24
split-window -h -t a:0
split-window -v -t a:0.1
select-layout -t a:0 tiled
select-layout -t a:0 -o
select-layout -t a:0 -n
select-layout -t a:0 -p
select-layout -t a:0 -E
select-layout -t a:0 no-such-layout
resize-pane -Z -t a:0.0
display -p -t a:0 #{window_layout},#{window_visible_layout}
EOF
            ;;
        spawn)
            cat >"$output" <<'EOF'
new-session -d -s a -x 80 -y 24
new-window -n w1
new-window -S -n w1
new-window -a -t a:0
split-window -b -f
new-pane -t a:0
send-keys -X cancel
send-prefix
send-keys -R
send-keys -N 2 x
list-windows -a -F #{window_index},#{window_name},#{window_layout}
EOF
            ;;
        session)
            cat >"$output" <<'EOF'
new-session -d -s a -x 80 -y 24
new-session -d -s b -t a
new-session -d -A -s b
new-session -d -s b
new-session -d -s c -x 100 -y 30
has-session -t a
attach -t nosuch
list-sessions -F #{session_name},#{session_group},#{session_width}x#{session_height}
EOF
            ;;
        capture)
            cat >"$output" <<'EOF'
new-session -d -s a -x 40 -y 5 cat
capture-pane -p -S -1 -E 0
capture-pane -p -a
capture-pane -pq -a
capture-pane -p -N -J
capture-pane -p -M
EOF
            ;;
        *) printf 'ERROR unknown group: %s\n' "$group" >&2; return 2 ;;
    esac
}

run_side() {
    local side=$1 binary=$2 side_root="$work/$1"

    mkdir -p "$side_root/home" "$side_root/tmp" "$side_root/sockets" "$side_root/evidence"
    cp "$work/commands.txt" "$side_root/commands.txt"
    sandbox_build_bwrap "$side_root" ""
    printf 'TRACE stage=side-start group=%s binary=%s command_index=0 side=%s\n' \
        "$group" "$binary" "$side" >&2

    local status=0
    "$TIMEOUT_BIN" --foreground -k 2s 90s \
        /usr/bin/prlimit --core=0 --as=8589934592 -- \
        "${SANDBOX_BWRAP[@]}" \
        --setenv TIMEOUT_BIN "$TIMEOUT_BIN" \
        --setenv TEST_TMUX "$binary" \
        --setenv TEST_GROUP "$group" \
        --chdir /tmp/work \
        -- /bin/sh -eu -c '
            tmux=$TEST_TMUX
            socket=/tmp/work/sockets/cmd-target
            evidence=/tmp/work/evidence
            server=

            cleanup() {
                "$tmux" -S "$socket" -f /dev/null kill-server >/dev/null 2>&1 || :
                if [ -n "$server" ]; then
                    wait "$server" 2>/dev/null || :
                fi
            }
            trap cleanup EXIT HUP INT TERM

            printf "TRACE stage=server-start group=%s binary=%s command_index=0\n" \
                "$TEST_GROUP" "$tmux" >&2
            "$tmux" -S "$socket" -f /dev/null -D \
                >"/tmp/work/server.stdout" 2>"/tmp/work/server.stderr" &
            server=$!
            attempt=0
            while [ ! -S "$socket" ] && [ "$attempt" -lt 100 ]; do
                /bin/sleep 0.05
                attempt=$((attempt + 1))
            done
            [ -S "$socket" ] || { echo "server socket did not appear" >&2; exit 2; }

            index=0
            set -f
            while IFS= read -r command || [ -n "$command" ]; do
                index=$((index + 1))
                label=$(printf "%03d" "$index")
                printf "%s\n" "$command" >"$evidence/$label.command"
                printf "TRACE stage=command group=%s binary=%s command_index=%s command=%s\n" \
                    "$TEST_GROUP" "$tmux" "$index" "$command" >&2
                if [ "$TEST_GROUP" = spawn ] && [ "$index" -eq 11 ]; then
                    # The spawn group ends with list-windows, whose automatic window names
                    # come from the pane foreground process: before the shell has called exec,
                    # that is the server binary itself, so a name sampled too early reads
                    # "tmux" instead of "sh" on either side. Wait (bounded) until every pane
                    # runs sh and every automatic name has caught up; a timeout is an ERROR,
                    # not a comparison result. The compared command and fields are unchanged.
                    attempt=0
                    while :; do
                        names=$("$tmux" -S "$socket" -f /dev/null list-windows -a \
                            -F "#{window_name}|#{pane_current_command}" 2>/dev/null) || names=
                        printf "TRACE stage=readiness group=%s attempt=%s names=%s\n" \
                            "$TEST_GROUP" "$attempt" "$(printf "%s" "$names" | tr "\n" " ")" \
                            >>"$evidence/readiness.log"
                        ready=1
                        for line in $names; do
                            case $line in sh\|sh|w1\|sh) ;; *) ready=0 ;; esac
                        done
                        [ "$ready" -eq 1 ] && break
                        attempt=$((attempt + 1))
                        [ "$attempt" -lt 50 ] || { echo "spawn automatic rename did not settle (see evidence/readiness.log)" >&2; exit 2; }
                        /bin/sleep 0.05
                    done
                fi
                set -- $command
                set +e
                "$TIMEOUT_BIN" --foreground -k 1s 10s \
                    "$tmux" -S "$socket" -f /dev/null "$@" \
                    >"$evidence/$label.stdout" 2>"$evidence/$label.stderr"
                status=$?
                set -e
                printf "%s\n" "$status" >"$evidence/$label.exit"
                case $status in 124|137) exit 2 ;; esac
            done < /tmp/work/commands.txt

            "$tmux" -S "$socket" -f /dev/null kill-server >/dev/null 2>&1 || :
            wait "$server" 2>/dev/null || :
            server=
            trap - EXIT HUP INT TERM
        ' cmd-target >"$side_root/runner.stdout" 2>"$side_root/runner.stderr" || status=$?
    printf '%s\n' "$status" >"$side_root/runner.exit"
    if [[ $status -ne 0 ]]; then
        printf 'ERROR stage=side-failed group=%s binary=%s command_index=0 side=%s status=%s\n' \
            "$group" "$binary" "$side" "$status" >&2
        return 2
    fi
}

show_file() {
    local label=$1 file=$2
    printf '%s\n' "--- $label"
    if [[ -s $file ]]; then
        cat "$file"
    else
        printf '<empty>\n'
    fi
}

compare_outputs() {
    local index=0 label command field

    while IFS= read -r command || [[ -n $command ]]; do
        index=$((index + 1))
        printf -v label '%03d' "$index"
        for field in exit stdout stderr; do
            if ! cmp -s "$work/candidate/evidence/$label.$field" "$work/baseline/evidence/$label.$field"; then
                printf 'DIFF group=%s command_index=%s command=%s field=%s\n' \
                    "$group" "$index" "$command" "$field"
                show_file 'candidate stdout' "$work/candidate/evidence/$label.stdout"
                show_file 'candidate stderr' "$work/candidate/evidence/$label.stderr"
                show_file 'candidate exit' "$work/candidate/evidence/$label.exit"
                show_file 'baseline stdout' "$work/baseline/evidence/$label.stdout"
                show_file 'baseline stderr' "$work/baseline/evidence/$label.stderr"
                show_file 'baseline exit' "$work/baseline/evidence/$label.exit"
                return 1
            fi
        done
    done <"$work/commands.txt"
    printf 'SAME group=%s commands=%s\n' "$group" "$index"
}

run_group() {
    work="$run_root/$group"
    mkdir "$work"
    write_commands "$work/commands.txt" || return 2
    run_side candidate "$candidate" || return 2
    run_side baseline "$baseline" || return 2
    compare_outputs
}

diff_entry "$@"
if [[ $group != all ]]; then
    run_group
    exit $?
fi

status=0
for selected in "${groups[@]}"; do
    group=$selected
    printf 'TRACE stage=group-start group=%s binary=%s command_index=0\n' "$group" "$candidate" >&2
    if run_group; then
        continue
    else
        group_status=$?
    fi
    # Environment errors take precedence over differences, but all groups run.
    if [[ $group_status == 2 || $status == 0 ]]; then
        status=$group_status
    fi
done
exit "$status"
