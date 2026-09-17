#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR=$(readlink -f "$(dirname "${BASH_SOURCE[0]}")")
source "$SCRIPT_DIR/../lib/sandbox.sh"

binary="$SOMA_TEST_ROOT/target/debug/tmux"
library_path=""
run_root=""
quickdump=""
case_args=()
case_selected=0
needs_secure_env=0

usage() {
    printf 'usage: %s [--binary PATH] [--ld-library-path PATHS] [--run-root PATH] [--quickdump PATH] [--case NAME]...\n' "$0" >&2
}

while (($#)); do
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
        --quickdump)
            [[ $# -ge 2 ]] || { usage; exit 2; }
            quickdump=$2
            shift 2
            ;;
        --case)
            [[ $# -ge 2 ]] || { usage; exit 2; }
            case $2 in
                existing|inline|nonutf8|secure-env) ;;
                *) printf 'ERROR unknown terminfo case: %s\n' "$2" >&2; exit 2 ;;
            esac
            case_args+=(--case "$2")
            case_selected=1
            [[ $2 == secure-env ]] && needs_secure_env=1
            shift 2
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            printf 'ERROR unknown argument: %s\n' "$1" >&2
            usage
            exit 2
            ;;
    esac
done
if ((case_selected == 0)); then
    needs_secure_env=1
fi

sandbox_require_tools
binary=$(sandbox_resolve_binary "$binary")
fixture=$(readlink -f "$SCRIPT_DIR/../fixtures/terminfo-lookup.hex")
if [[ -z $quickdump ]]; then
    quickdump="$SCRIPT_DIR/../fixtures/terminfo-quickdump.txt"
fi
quickdump=$(readlink -f "$quickdump")
secure_env_source=$(readlink -f "$SCRIPT_DIR/../fixtures/terminfo_secure_env.c")
[[ -f $fixture ]] || { printf 'ERROR missing fixture: %s\n' "$fixture" >&2; exit 2; }
[[ -f $quickdump ]] || { printf 'ERROR missing fixture: %s\n' "$quickdump" >&2; exit 2; }
if ((needs_secure_env)) && [[ ! -f $secure_env_source ]]; then
    printf 'ERROR missing secure environment fixture: %s\n' "$secure_env_source" >&2
    exit 2
fi

sandbox_new_run soma-terminfo "$run_root"
source_binary=$binary
binary="$SANDBOX_RUN_ROOT/tmux"
cp "$source_binary" "$binary"
chmod a-w "$binary"
secure_env_shim=""
if ((needs_secure_env)); then
    [[ -x /usr/bin/cc ]] || { printf 'ERROR missing required command: /usr/bin/cc\n' >&2; exit 2; }
    secure_env_shim="$SANDBOX_RUN_ROOT/terminfo-secure-env.so"
    set +e
    env -i PATH=/usr/bin:/bin \
        /usr/bin/timeout --signal=TERM --kill-after=2s 10s \
        /usr/bin/cc -std=c11 -fPIC -shared -Wall -Wextra -Werror \
        -o "$secure_env_shim" "$secure_env_source" -ldl \
        >"$SANDBOX_RUN_ROOT/cc.stdout" \
        2>"$SANDBOX_RUN_ROOT/cc.stderr"
    cc_status=$?
    set -e
    printf '%s\n' "$cc_status" >"$SANDBOX_RUN_ROOT/cc-exit-code.txt"
    if ((cc_status != 0)); then
        printf 'FAIL: secure environment shim compile exited %d; evidence: %s\n' \
            "$cc_status" "$SANDBOX_RUN_ROOT" >&2
        exit "$cc_status"
    fi
fi
sandbox_build_bwrap "$SANDBOX_RUN_ROOT" "$library_path"

evidence="$SANDBOX_RUN_ROOT/evidence"
socket="$SANDBOX_RUN_ROOT/sockets/terminfo.sock"
printf '%s\0' "$0" --binary "$binary" --ld-library-path "$library_path" \
    --run-root "$SANDBOX_RUN_ROOT" --quickdump "$quickdump" \
    "${case_args[@]}" >"$SANDBOX_RUN_ROOT/driver-argv.nul"
sha256sum "$binary" >"$SANDBOX_RUN_ROOT/binary.sha256"
sha256sum "$fixture" >"$SANDBOX_RUN_ROOT/fixture.sha256"
sha256sum "$quickdump" >"$SANDBOX_RUN_ROOT/quickdump.sha256"
if ((needs_secure_env)); then
    sha256sum "$secure_env_source" "$secure_env_shim" >"$SANDBOX_RUN_ROOT/secure-env.sha256"
fi
printf 'source_binary=%s\nbinary=%s\nrun_root=%s\nfixture=%s\nquickdump=%s\nsecure_env_shim=%s\n' \
    "$source_binary" "$binary" "$SANDBOX_RUN_ROOT" "$fixture" "$quickdump" \
    "$secure_env_shim" >"$SANDBOX_RUN_ROOT/config.txt"

python_args=(
    --binary "$binary"
    --socket /tmp/work/sockets/terminfo.sock
    --evidence /tmp/work/evidence
    --fixture "$fixture"
    --quickdump "$quickdump"
    --work /tmp/work/runtime
    "${case_args[@]}"
)
if ((needs_secure_env)); then
    python_args+=(--secure-env-shim /tmp/work/terminfo-secure-env.so)
fi

set +e
"${SANDBOX_BWRAP[@]}" \
    --chdir "$SOMA_TEST_ROOT" \
    /usr/bin/timeout --signal=TERM --kill-after=2s 90s \
    /usr/bin/prlimit --nproc=128 --nofile=256 \
    /usr/bin/python3 "$SCRIPT_DIR/check-terminfo.py" "${python_args[@]}" \
    >"$SANDBOX_RUN_ROOT/runner.stdout" \
    2>"$SANDBOX_RUN_ROOT/runner.stderr"
status=$?
set -e

printf '%s\n' "$status" >"$SANDBOX_RUN_ROOT/exit-code.txt"
if [[ -e $socket || -L $socket ]]; then
    printf 'socket remained after sandbox exit and was removed by the owning run\n' \
        >"$SANDBOX_RUN_ROOT/socket-cleanup.txt"
    rm -f "$socket"
else
    printf 'private socket absent after runner cleanup\n' \
        >"$SANDBOX_RUN_ROOT/socket-cleanup.txt"
fi

if ((status != 0)); then
    printf 'FAIL: terminfo regression exited %d; evidence: %s\n' "$status" "$SANDBOX_RUN_ROOT" >&2
    exit "$status"
fi

printf 'PASS: terminfo regression; evidence: %s\n' "$SANDBOX_RUN_ROOT"
