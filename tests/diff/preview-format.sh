#!/usr/bin/env bash
# Compare rendered client-info and option-value previews with the frozen baseline.
set -euo pipefail
SCRIPT=$(readlink -f "$0")

if [[ ${1:-} == --inner ]]; then
    [[ ${TMUX_TMPDIR:-} == /tmp/work/sockets && $# == 3 ]] || exit 2
    source "$(dirname "$SCRIPT")/../lib/sandbox.sh"
    binary=$2
    side=$3
    inner=("$TIMEOUT_BIN" 3 "$binary" -S /tmp/work/inner.sock -f /dev/null)
    outer=("$TIMEOUT_BIN" 3 "$binary" -S /tmp/work/outer.sock -f /dev/null)
    cleanup() {
        "${inner[@]}" kill-server 2>/dev/null || true
        "${outer[@]}" kill-server 2>/dev/null || true
    }
    trap cleanup EXIT
    trap 'printf "TRACE side=%s failed line=%s command=%s\n" "$side" "$LINENO" "$BASH_COMMAND" >&2' ERR
    printf 'TRACE side=%s stage=start\n' "$side"
    "${inner[@]}" new-session -d -s aaa -x 100 -y 40 cat
    "${inner[@]}" set -g status off
    "${outer[@]}" new-session -d -s out -x 100 -y 40 \
        "$binary -S /tmp/work/inner.sock -f /dev/null attach -t aaa"
    "${outer[@]}" set -g status off
    ready=false
    for ((attempt=0; attempt<50; attempt++)); do
        if [[ $("${inner[@]}" list-clients -F '#{session_name}') == aaa ]]; then
            ready=true
            break
        fi
        sleep 0.1
    done
    $ready || { printf 'TRACE client never attached\n' >&2; exit 1; }
    capture() {
        "${outer[@]}" capture-pane -ep -t out:0 >"/tmp/work/evidence/$1.raw"
    }
    wait_preview() {
        local name=$1 marker=$2
        for ((attempt=0; attempt<50; attempt++)); do
            capture "$name"
            if grep -Fq "$marker" "/tmp/work/evidence/$name.raw"; then
                return 0
            fi
            sleep 0.1
        done
        printf 'TRACE missing preview marker=%s\n' "$marker" >&2
        return 1
    }
    printf 'TRACE side=%s stage=client-info\n' "$side"
    "${inner[@]}" set -g tree-mode-border-style 'fg=#{?#{==:#{cursor_shape},default},colour1,colour2}'
    "${inner[@]}" choose-client -i -t aaa:0 -F PREVIEW_CLIENT
    wait_preview client-info 'Client Name'
    # Only the client's volatile identity, times and byte counters are normalized; SGR bytes stay intact.
    sed -E 's@/dev/pts/[0-9]+@/dev/pts/TTY@g; s/\(PID [0-9]+\)/(PID PID)/g; /Attach Time|Activity Time/s/[0-9]{2}:[0-9]{2}:[0-9]{2}/TIME/g; /Attach Time|Activity Time/s/[A-Z][a-z]{2} [A-Z][a-z]{2} +[0-9]+/DATE/g; /Attach Time|Activity Time/s/\([0-9]+s\)/(AGE)/g; /Bytes Written/s/[0-9]+ (discarded)/COUNT \1/g; /Bytes Written/s/([[:space:]])[0-9]+/\1COUNT/g' \
        /tmp/work/evidence/client-info.raw >/tmp/work/evidence/client-info.txt
    "${inner[@]}" send-keys -t aaa:0 q
    printf 'TRACE side=%s stage=option-value\n' "$side"
    "${inner[@]}" set -p -t aaa:0 @x '#{cursor_shape}/#{bracket_paste_flag}'
    "${inner[@]}" customize-mode -t aaa:0 -f '#{==:#{option_name},@x}'
    "${inner[@]}" send-keys -t aaa:0 j j Right j
    wait_preview option-value 'This expands to:'
    cp /tmp/work/evidence/option-value.raw /tmp/work/evidence/option-value.txt
    "${inner[@]}" display-message -p 'TRACE server alive'
    printf 'TRACE side=%s stage=finished\n' "$side"
    exit 0
fi

DIFF_TOOL=preview-format
DIFF_WALL=100s
source "$(dirname "$SCRIPT")/diff-common.sh"
diff_entry "$@"

for side in candidate baseline; do
    binary=$candidate
    [[ $side != baseline ]] || binary=$baseline
    mkdir -p "$run_root/$side"/{home,tmp,sockets,evidence}
    sandbox_build_bwrap "$run_root/$side" ''
    "$TIMEOUT_BIN" --foreground -k 2s 45s "${SANDBOX_BWRAP[@]}" --chdir /tmp/work \
        --setenv LC_ALL C.UTF-8 --setenv RUST_BACKTRACE 1 \
        -- /bin/bash "$SCRIPT" --inner "$binary" "$side" \
        >"$run_root/$side/trace.log" 2>"$run_root/$side/stderr.log" || {
            printf 'ERROR side=%s (see %s/%s)\n' "$side" "$run_root" "$side" >&2
            exit 2
        }
    printf 'TRACE side=%s captures=2\n' "$side"
done
same=0
for name in client-info option-value; do
    if diff -u "$run_root/baseline/evidence/$name.txt" "$run_root/candidate/evidence/$name.txt" >"$run_root/$name.diff"; then
        same=$((same + 1))
        printf 'TRACE case=%s SAME\n' "$name"
    else
        printf 'TRACE case=%s DIFF (see %s/%s.diff)\n' "$name" "$run_root" "$name"
    fi
done
printf 'previews=%s/2\n' "$same"
[[ $same == 2 ]]
