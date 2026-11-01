#!/usr/bin/env bash
# Compare sorted list output between the frozen baseline and the candidate.
set -u
SCRIPT=$(readlink -f "$0")

if [[ ${1:-} == --inner ]]; then
    [[ ${TMUX_TMPDIR:-} == /tmp/work/sockets && $# == 3 ]] || exit 2
    source "$(dirname "$SCRIPT")/../lib/sandbox.sh"
    tag=$2 bin=$3 sock="/tmp/work/$2.sock"
    timed_out=0
    tm() {
        "$TIMEOUT_BIN" 10 "$bin" -S "$sock" "$@"
        local status=$?
        [[ $status != 124 && $status != 137 ]] || timed_out=1
        return "$status"
    }
    trap 'tm kill-server >/dev/null 2>&1 || :' EXIT
    printf 'TRACE side=%s stage=setup\n' "$tag"
    tm -f /dev/null new-session -d -s zeta -x 80 -y 24 || exit 2
    tm new-session -d -s Alpha -x 120 -y 30
    tm new-session -d -s mid -x 60 -y 20
    tm new-window -t zeta -n bbb
    tm new-window -t zeta -n AAA
    tm split-window -t zeta:1 -h
    tm resize-window -t Alpha -x 200 -y 50
    tm set-buffer -b small x
    tm set-buffer -b big "$(printf 'y%.0s' $(seq 1 300))"
    tm set-buffer -b Mid zz
    tm bind-key -T prefix C-Up display up
    tm bind-key -T prefix M-Up display mup
    tm bind-key -T root C-S-F1 display f1
    for o in name modifier index key; do
        for r in "" -r; do
            for t in "" prefix root copy-mode; do
                printf 'TRACE side=%s list-keys order=%s reverse=%s table=%s\n' "$tag" "$o" "$r" "$t"
                tm list-keys -O $o $r ${t:+-T $t} >"$tag-keys-$o$r-$t.txt" 2>&1
            done
        done
    done
    for o in name index creation activity size order; do
        for r in "" -r; do
            printf 'TRACE side=%s lists order=%s reverse=%s\n' "$tag" "$o" "$r"
            tm list-sessions -O $o $r -F '#{session_name}' >"$tag-sess-$o$r.txt" 2>&1
            tm list-windows -a -O $o $r -F '#{session_name}:#{window_index}:#{window_name}' >"$tag-win-$o$r.txt" 2>&1
            tm list-panes -a -O $o $r -F '#{pane_id}' >"$tag-pane-$o$r.txt" 2>&1
            tm list-buffers -O $o $r -F '#{buffer_name}' >"$tag-buf-$o$r.txt" 2>&1
            tm list-clients -O $o $r >"$tag-cli-$o$r.txt" 2>&1
        done
    done
    tm kill-server
    [[ $timed_out == 0 ]] || exit 2
    trap - EXIT
    exit 0
fi

DIFF_TOOL=list-order
DIFF_WALL=90s
source "$(dirname "$SCRIPT")/diff-common.sh"
diff_entry "$@"

for tag in base cur; do
    binary=$baseline
    [[ $tag != cur ]] || binary=$candidate
    work="$run_root/$tag"
    mkdir -p "$work"/{home,tmp,sockets,evidence}
    sandbox_build_bwrap "$work" ""
    if ! "$TIMEOUT_BIN" --foreground -k 2s 40s "${SANDBOX_BWRAP[@]}" \
        --setenv TERM xterm --setenv LC_ALL C.UTF-8 --chdir /tmp/work \
        -- /bin/bash "$SCRIPT" --inner "$tag" "$binary" \
        >"$work/runner.stdout" 2>"$work/runner.stderr"; then
        printf 'ERROR side=%s runner failed (see %s)\n' "$tag" "$work" >&2
        exit 2
    fi
done
same=0 total=0
for f in "$run_root"/base/base-*.txt; do
    name=${f##*/}
    c="$run_root/cur/cur-${name#base-}"
    total=$((total + 1))
    if cmp -s "$f" "$c"; then
        same=$((same + 1))
    else
        printf 'DIFF %s\n' "${name#base-}"
        diff -u "$f" "$c" >"$run_root/evidence/${name#base-}.diff" || :
    fi
done
printf 'same=%s total=%s\n' "$same" "$total"
[[ $same == "$total" ]]
