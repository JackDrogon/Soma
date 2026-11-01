#!/usr/bin/env bash

set -u

SCRIPT_DIR=$(dirname "$(readlink -f "$0")")
# shellcheck disable=SC1091
source "$SCRIPT_DIR/../lib/sandbox.sh"

NCURSES_PREFIX=/home/linuxbrew/.linuxbrew/Cellar/ncurses/6.6
PROBE_SOURCE="$SOMA_TEST_ROOT/tests/fixtures/terminfo_expansion.c"
STIMULI="$SOMA_TEST_ROOT/tests/fixtures/terminfo-expansion.tsv"
EXPECTED_TRACE="$SOMA_TEST_ROOT/tests/fixtures/terminfo-expansion.expected"

usage() {
    cat >&2 <<'EOF'
usage: tests/runtime/check-terminfo-contracts.sh [--observe] [--run-root PATH]

Compiles the terminfo expansion probe against the fixed ncurses 6.6 prefix
inside bwrap. Two independent probe processes must produce identical traces.
Normal mode also compares that trace with the checked-in golden. --observe
collects the native trace but never writes or replaces the golden.
EOF
}

observe=0
run_root=
while [[ $# -gt 0 ]]; do
    case $1 in
        --observe)
            observe=1
            shift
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
if [[ ! -x /usr/bin/cc ]]; then
    printf 'FAIL: terminfo contracts missing compiler /usr/bin/cc; logs: unavailable\n' >&2
    exit 2
fi
if [[ ! -f $PROBE_SOURCE || ! -f $STIMULI ||
      ! -f $NCURSES_PREFIX/include/ncursesw/term.h ||
      ! -f $NCURSES_PREFIX/lib/libncursesw.so.6.6 ]]; then
    printf 'FAIL: terminfo contracts fixed inputs unavailable; logs: unavailable\n' >&2
    exit 2
fi
if [[ $observe -eq 0 && ! -f $EXPECTED_TRACE ]]; then
    printf 'FAIL: terminfo contracts expected trace unavailable; logs: unavailable\n' >&2
    exit 2
fi

sandbox_new_run soma-terminfo-contracts "$run_root" || exit $?
sandbox_build_bwrap "$SANDBOX_RUN_ROOT" "$NCURSES_PREFIX/lib"

set +e
# Variables in the command are expanded by the sandbox shell, not the host.
# shellcheck disable=SC2016
"$TIMEOUT_BIN" --foreground -k 2s 60s \
    /usr/bin/prlimit --core=0 --as=2147483648 -- \
    "${SANDBOX_BWRAP[@]}" \
    --setenv TIMEOUT_BIN "$TIMEOUT_BIN" \
    --setenv PROBE_SOURCE "$PROBE_SOURCE" \
    --setenv STIMULI "$STIMULI" \
    --setenv EXPECTED_TRACE "$EXPECTED_TRACE" \
    --setenv NCURSES_PREFIX "$NCURSES_PREFIX" \
    --setenv OBSERVE_ONLY "$observe" \
    --chdir /tmp/work \
    -- /bin/sh -eu -c '
        probe=/tmp/work/terminfo_expansion
        evidence=/tmp/work/evidence

        /usr/bin/cc -std=c11 -Wall -Wextra -Werror \
            -I"$NCURSES_PREFIX/include" \
            "$PROBE_SOURCE" \
            -L"$NCURSES_PREFIX/lib" -Wl,-rpath,"$NCURSES_PREFIX/lib" \
            -lncursesw -o "$probe" \
            >"$evidence/compile.stdout" 2>"$evidence/compile.stderr"

        "$TIMEOUT_BIN" --foreground -k 1s 10s \
            "$probe" "$STIMULI" \
            >"$evidence/run1.trace" 2>"$evidence/run1.stderr"
        "$TIMEOUT_BIN" --foreground -k 1s 10s \
            "$probe" "$STIMULI" \
            >"$evidence/run2.trace" 2>"$evidence/run2.stderr"

        if ! /usr/bin/cmp -s "$evidence/run1.trace" "$evidence/run2.trace"; then
            /usr/bin/diff -u "$evidence/run1.trace" "$evidence/run2.trace" \
                >"$evidence/consistency.diff" || :
            exit 1
        fi

        /bin/cp "$evidence/run1.trace" "$evidence/observed.trace"
        if [ "$OBSERVE_ONLY" -eq 0 ]; then
            if ! /usr/bin/cmp -s "$EXPECTED_TRACE" "$evidence/run1.trace"; then
                /usr/bin/diff -u "$EXPECTED_TRACE" "$evidence/run1.trace" \
                    >"$evidence/expected.diff" || :
                exit 1
            fi
        fi
    ' terminfo-contracts \
    >"$SANDBOX_RUN_ROOT/runner.stdout" 2>"$SANDBOX_RUN_ROOT/runner.stderr"
status=$?
set -e

printf '%s\n' "$status" >"$SANDBOX_RUN_ROOT/exit-code.txt"
if [[ $status -ne 0 ]]; then
    printf 'FAIL: terminfo contracts exited %d; logs: %s\n' \
        "$status" "$SANDBOX_RUN_ROOT" >&2
    exit "$status"
fi
printf 'PASS: terminfo contracts mode=%s; logs: %s\n' \
    "$([[ $observe -eq 1 ]] && printf observe || printf verify)" \
    "$SANDBOX_RUN_ROOT"
