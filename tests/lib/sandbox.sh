#!/usr/bin/env bash

# Shared Linux sandbox construction for runtime tests. Callers append their
# own environment, working directory, and command to SANDBOX_BWRAP.

SOMA_TEST_ROOT=$(readlink -f "$(dirname "${BASH_SOURCE[0]}")/../..")
SOMA_TEST_OUTPUT_ROOT="$SOMA_TEST_ROOT/_ref/tmp"

sandbox_require_tools() {
    local command

    for command in /usr/bin/bwrap /usr/bin/prlimit /usr/bin/timeout; do
        if [[ ! -x $command ]]; then
            printf 'ERROR missing required command: %s\n' "$command" >&2
            return 2
        fi
    done
}

sandbox_resolve_binary() {
    local requested=$1 resolved

    resolved=$(readlink -f "$requested") || return 2
    if [[ ! -x $resolved || ! -f $resolved ]]; then
        printf 'ERROR binary is not an executable file: %s\n' "$requested" >&2
        return 2
    fi
    printf '%s\n' "$resolved"
}

sandbox_new_run() {
    local prefix=$1

    mkdir -p "$SOMA_TEST_OUTPUT_ROOT"
    SANDBOX_RUN_ROOT=$(mktemp -d "$SOMA_TEST_OUTPUT_ROOT/${prefix}-XXXXXXXX") || return 2
    mkdir "$SANDBOX_RUN_ROOT/home" "$SANDBOX_RUN_ROOT/tmp" \
        "$SANDBOX_RUN_ROOT/sockets" "$SANDBOX_RUN_ROOT/evidence"
}

sandbox_build_bwrap() {
    local run_root=$1 library_path=$2

    SANDBOX_BWRAP=(
        /usr/bin/bwrap
        --unshare-all
        --die-with-parent
        --new-session
        --ro-bind / /
        --tmpfs /tmp
        --dir /tmp/work
        --bind "$run_root" /tmp/work
        --proc /proc
        --dev /dev
        --clearenv
        --setenv PATH /bin:/usr/bin
        --setenv TERM screen
        --setenv LC_CTYPE C.UTF-8
        --setenv SHELL /bin/sh
        --setenv HOME /tmp/work/home
        --setenv TMPDIR /tmp/work/tmp
        --setenv TMUX_TMPDIR /tmp/work/sockets
    )
    if [[ -n $library_path ]]; then
        SANDBOX_BWRAP+=(--setenv LD_LIBRARY_PATH "$library_path")
    fi
}
