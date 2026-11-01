#!/usr/bin/env bash

set -u

SCRIPT_DIR=$(dirname "$(readlink -f "$0")")
# shellcheck disable=SC1091
source "$SCRIPT_DIR/../lib/sandbox.sh"

LIBEVENT_PREFIX=/home/linuxbrew/.linuxbrew/Cellar/libevent/2.1.13

usage() {
    cat >&2 <<'EOF'
usage: tests/runtime/check-libevent-contracts.sh [--reactor-suite | --buffer-suite | --signal-suite] [--observe] [--run-root PATH]

Compiles and runs the fixed libevent 2.1.13 C behavior probes in a private
bwrap sandbox. Each probe has its own deadline, and two independent runs must
produce identical logical traces. Normal mode also compares the trace with the
checked-in fixture. --reactor-suite selects the fixed WP4 reference fixture;
--buffer-suite selects the fixed WP5 pure-buffer fixture; --signal-suite
selects the fixed WP7 native signal fixture. --observe is only for collecting
a new native baseline.
EOF
}

observe=0
reactor_suite=0
buffer_suite=0
signal_suite=0
run_root=
while [[ $# -gt 0 ]]; do
    case $1 in
        --reactor-suite)
            reactor_suite=1
            shift
            ;;
        --buffer-suite)
            buffer_suite=1
            shift
            ;;
        --signal-suite)
            signal_suite=1
            shift
            ;;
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

if ((reactor_suite + buffer_suite + signal_suite > 1)); then
    printf 'ERROR: --reactor-suite, --buffer-suite, and --signal-suite are mutually exclusive\n' >&2
    usage
    exit 2
fi

PROBE_SOURCE="$SOMA_TEST_ROOT/tests/fixtures/event_contract.c"
EXPECTED_TRACE="$SOMA_TEST_ROOT/tests/fixtures/event-contracts.expected"
run_prefix=soma-libevent-contracts
contract_label='libevent contracts'
if [[ $reactor_suite -eq 1 ]]; then
    PROBE_SOURCE="$SOMA_TEST_ROOT/tests/fixtures/reactor_contract.c"
    EXPECTED_TRACE="$SOMA_TEST_ROOT/tests/fixtures/reactor-contracts.expected"
    run_prefix=soma-libevent-reactor-contracts
    contract_label='libevent reactor contracts'
elif [[ $buffer_suite -eq 1 ]]; then
    PROBE_SOURCE="$SOMA_TEST_ROOT/tests/fixtures/buffer_contract.c"
    EXPECTED_TRACE="$SOMA_TEST_ROOT/tests/fixtures/buffer-contracts.expected"
    run_prefix=soma-libevent-buffer-contracts
    contract_label='libevent buffer contracts'
elif [[ $signal_suite -eq 1 ]]; then
    PROBE_SOURCE="$SOMA_TEST_ROOT/tests/fixtures/signal_contract.c"
    EXPECTED_TRACE="$SOMA_TEST_ROOT/tests/fixtures/signal-contracts.expected"
    run_prefix=wp7-native-signal
    contract_label='libevent native signal contracts'
fi

sandbox_require_tools || exit $?
if [[ ! -x /usr/bin/cc ]]; then
    printf 'FAIL: libevent contracts missing compiler /usr/bin/cc; logs: unavailable\n' >&2
    exit 2
fi
if [[ ! -f $PROBE_SOURCE || ! -d $LIBEVENT_PREFIX/include ||
      ! -f $LIBEVENT_PREFIX/lib/libevent_core.so ]]; then
    printf 'FAIL: libevent contracts fixed inputs unavailable; logs: unavailable\n' >&2
    exit 2
fi
if [[ $observe -eq 0 && ! -f $EXPECTED_TRACE ]]; then
    printf 'FAIL: libevent contracts expected trace unavailable; logs: unavailable\n' >&2
    exit 2
fi

sandbox_new_run "$run_prefix" "$run_root" || exit $?
mkdir "$SANDBOX_RUN_ROOT/evidence/run1" "$SANDBOX_RUN_ROOT/evidence/run2"
sandbox_build_bwrap "$SANDBOX_RUN_ROOT" "$LIBEVENT_PREFIX/lib"

set +e
# Variables in the command are expanded by the sandbox shell, not the host.
# shellcheck disable=SC2016
"$TIMEOUT_BIN" --foreground -k 2s 90s \
    /usr/bin/prlimit --core=0 --as=8589934592 -- \
    "${SANDBOX_BWRAP[@]}" \
    --setenv TIMEOUT_BIN "$TIMEOUT_BIN" \
    --setenv PROBE_SOURCE "$PROBE_SOURCE" \
    --setenv EXPECTED_TRACE "$EXPECTED_TRACE" \
    --setenv LIBEVENT_PREFIX "$LIBEVENT_PREFIX" \
    --setenv OBSERVE_ONLY "$observe" \
    --chdir /tmp/work \
    -- /bin/sh -eu -c '
        probe=/tmp/work/event_contract
        evidence=/tmp/work/evidence

        /usr/bin/cc -std=c11 -Wall -Wextra -Werror \
            -I"$LIBEVENT_PREFIX/include" \
            "$PROBE_SOURCE" \
            -L"$LIBEVENT_PREFIX/lib" -Wl,-rpath,"$LIBEVENT_PREFIX/lib" \
            -levent_core -o "$probe" \
            >"$evidence/compile.stdout" 2>"$evidence/compile.stderr"

        "$TIMEOUT_BIN" --foreground -k 1s 5s "$probe" --list \
            >"$evidence/cases.txt" 2>"$evidence/list.stderr"
        test -s "$evidence/cases.txt"

        run_reference() {
            run_name=$1
            combined="$evidence/$run_name.trace"
            : >"$combined"
            while IFS= read -r case_name; do
                test -n "$case_name" || continue
                if "$TIMEOUT_BIN" --foreground -k 1s 5s \
                    "$probe" "$case_name" \
                    >"$evidence/$run_name/$case_name.trace" \
                    2>"$evidence/$run_name/$case_name.stderr"; then
                    /bin/cat "$evidence/$run_name/$case_name.trace" >>"$combined"
                else
                    status=$?
                    printf "%s\n" "$status" \
                        >"$evidence/$run_name/$case_name.exit"
                    return "$status"
                fi
            done <"$evidence/cases.txt"
        }

        run_reference run1
        run_reference run2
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
    ' libevent-contracts \
    >"$SANDBOX_RUN_ROOT/runner.stdout" 2>"$SANDBOX_RUN_ROOT/runner.stderr"
status=$?
set -e

printf '%s\n' "$status" >"$SANDBOX_RUN_ROOT/exit-code.txt"
if [[ $status -ne 0 ]]; then
    printf 'FAIL: %s exited %d; logs: %s\n' \
        "$contract_label" "$status" "$SANDBOX_RUN_ROOT" >&2
    exit "$status"
fi
printf 'PASS: %s mode=%s; logs: %s\n' \
    "$contract_label" \
    "$([[ $observe -eq 1 ]] && printf observe || printf verify)" \
    "$SANDBOX_RUN_ROOT"
