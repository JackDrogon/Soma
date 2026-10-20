#!/usr/bin/env bash

set -u

SCRIPT_DIR=$(dirname "$(readlink -f "$0")")
# shellcheck disable=SC1091
source "$SCRIPT_DIR/../lib/sandbox.sh"

MANIFEST="$SCRIPT_DIR/tmux-regress.sha256"
TMUX_PROTOCOL_SHA256=
DURATION_HINTS="$SCRIPT_DIR/case-durations.tsv"
CASE_LIMIT=180

usage() {
    cat >&2 <<'EOF'
usage: tests/upstream/run-regress.sh --source PATH [options] CASE [CASE ...]
       tests/upstream/run-regress.sh --source PATH [options] --all
       tests/upstream/run-regress.sh --source PATH --list

Required:
  --source PATH             fixed tmux source tree matching a pinned manifest

Options:
  --binary PATH             binary under test (default: target/debug/tmux)
  --ld-library-path PATH    explicit library path passed into the sandbox
  --case-timeout SECONDS    per-case wall limit, 1..180 (default: 180)
  --jobs COUNT              parallel case workers, 1..64 (default: 1)
  --run-root PATH           new owned output directory under _ref/tmp
  --all                     run all cases in the matching frozen suite
  --list                    validate inputs and list the matching frozen suite

Each selected case runs once. Failures and timeouts make the driver nonzero;
there are no retries, skips, or golden updates. Logs remain under _ref/tmp.
EOF
}

trace() {
    printf '%s %s\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "$*" >>"$SANDBOX_RUN_ROOT/trace.log"
}

write_argv() {
    local output=$1 index=0 argument
    shift

    : >"$output"
    for argument in "$@"; do
        printf 'argv[%d]=%q\n' "$index" "$argument" >>"$output"
        index=$((index + 1))
    done
}

adapt_disposable_env_i_tests() {
    /usr/bin/python3 - "$1" <<'PY'
import pathlib
import sys

regress = pathlib.Path(sys.argv[1])

terminal = regress / "terminal-feature-utf8.sh"
text = terminal.read_text()
old = "env -i PATH=/bin:/usr/bin TERM=screen LC_ALL=C"
new = "env -i LD_LIBRARY_PATH=$LD_LIBRARY_PATH TMUX_TMPDIR=$TMUX_TMPDIR PATH=/bin:/usr/bin TERM=screen LC_ALL=C"
if text.count(old) != 1:
    raise SystemExit(f"unexpected terminal-feature-utf8.sh env -i shape: {text.count(old)}")
terminal.write_text(text.replace(old, new))

session = regress / "new-session-environment.sh"
text = session.read_text()
old = "env -i TERM=ansi"
new = 'env -i LD_LIBRARY_PATH="$LD_LIBRARY_PATH" TMUX_TMPDIR="$TMUX_TMPDIR" TERM=ansi'
if text.count(old) != 3:
    raise SystemExit(f"unexpected new-session-environment.sh env -i shape: {text.count(old)}")
session.write_text(text.replace(old, new))

print("adapted terminal-feature-utf8.sh: 1 env -i command")
print("adapted new-session-environment.sh: 3 env -i commands")

# Only the 95c1c3d7 suite has this case; the manifest already pinned its bytes.
client = regress / "display-message-client.sh"
if client.exists():
    text = client.read_text()
    old = "env -i PATH=/bin:/usr/bin TERM=$1 LC_ALL=C.UTF-8"
    new = "env -i LD_LIBRARY_PATH=$LD_LIBRARY_PATH TMUX_TMPDIR=$TMUX_TMPDIR PATH=/bin:/usr/bin TERM=$1 LC_ALL=C.UTF-8"
    if text.count(old) != 1:
        raise SystemExit(f"unexpected display-message-client.sh env -i shape: {text.count(old)}")
    client.write_text(text.replace(old, new))
    print("adapted display-message-client.sh: 1 env -i command")
PY
}

adapt_disposable_tty_keys() {
    PYTHONDONTWRITEBYTECODE=1 /usr/bin/python3 \
        "$SCRIPT_DIR/adapt_tty_keys.py" "$1"
}

adapt_disposable_partitions() {
    PYTHONDONTWRITEBYTECODE=1 /usr/bin/python3 \
        "$SCRIPT_DIR/partition_cases.py" "$1"
}

source_root=
binary="$SOMA_TEST_ROOT/target/debug/tmux"
library_path=
jobs=1
run_root=
mode=cases
declare -a requested_cases=()

while [[ $# -gt 0 ]]; do
    case $1 in
        --source)
            [[ $# -ge 2 ]] || { usage; exit 2; }
            source_root=$2
            shift 2
            ;;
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
        --case-timeout)
            [[ $# -ge 2 ]] || { usage; exit 2; }
            CASE_LIMIT=$2
            shift 2
            ;;
        --jobs)
            [[ $# -ge 2 ]] || { usage; exit 2; }
            jobs=$2
            shift 2
            ;;
        --run-root)
            [[ $# -ge 2 ]] || { usage; exit 2; }
            run_root=$2
            shift 2
            ;;
        --all)
            mode=all
            shift
            ;;
        --list)
            mode=list
            shift
            ;;
        -h | --help)
            usage
            exit 0
            ;;
        --*)
            usage
            exit 2
            ;;
        *)
            requested_cases+=("$1")
            shift
            ;;
    esac
done

[[ -n $source_root ]] || { usage; exit 2; }
if [[ ! $CASE_LIMIT =~ ^[0-9]+$ ]] || ((CASE_LIMIT < 1 || CASE_LIMIT > 180)); then
    printf 'ERROR --case-timeout must be an integer from 1 through 180\n' >&2
    exit 2
fi
if [[ ! $jobs =~ ^[0-9]+$ ]] || ((jobs < 1 || jobs > 64)); then
    printf 'ERROR --jobs must be an integer from 1 through 64\n' >&2
    exit 2
fi
if [[ $mode != cases && ${#requested_cases[@]} -ne 0 ]]; then
    printf 'ERROR --all/--list cannot be combined with explicit cases\n' >&2
    exit 2
fi
if [[ $mode == cases && ${#requested_cases[@]} -eq 0 ]]; then
    usage
    exit 2
fi

sandbox_require_tools || exit $?
rg=$(command -v rg)
[[ -n $rg && -x /usr/bin/sha256sum && -x /usr/bin/python3 ]] || {
    printf 'ERROR upstream regress requires rg, /usr/bin/sha256sum, and /usr/bin/python3\n' >&2
    exit 2
}
source_root=$(readlink -f "$source_root") || exit 2
[[ -d $source_root/regress && -f $source_root/tmux.c ]] || {
    printf 'ERROR source tree must contain regress/ and tmux.c: %s\n' "$source_root" >&2
    exit 2
}
binary=$(sandbox_resolve_binary "$binary") || exit $?

actual_tmux_c_line=$(/usr/bin/sha256sum "$source_root/tmux.c") || exit 2
actual_tmux_c_sha256=${actual_tmux_c_line%% *}
# Select only tracked manifests by source identity; the full inventory and tree
# digest below must still match, so a modified suite cannot select its own pin.
# shellcheck source-path=SCRIPTDIR source=tmux-regress.sha256
source "$MANIFEST" || exit 2
if [[ $actual_tmux_c_sha256 != "$TMUX_C_SHA256" ]]; then
    MANIFEST="$SCRIPT_DIR/tmux-regress-95c1c3d7.sha256"
    # shellcheck source-path=SCRIPTDIR source=tmux-regress-95c1c3d7.sha256
    source "$MANIFEST" || exit 2
fi
actual_protocol_sha256=
if [[ -n $TMUX_PROTOCOL_SHA256 ]]; then
    [[ -f $source_root/tmux-protocol.h ]] || {
        printf 'ERROR source tree is missing required tmux-protocol.h: %s\n' "$source_root" >&2
        exit 2
    }
    actual_protocol_line=$(/usr/bin/sha256sum "$source_root/tmux-protocol.h") || exit 2
    actual_protocol_sha256=${actual_protocol_line%% *}
fi
declare -a SOURCE_FILES=()
mapfile -t SOURCE_FILES < <(cd "$source_root" && "$rg" --files -uu regress | LC_ALL=C sort)
declare -a ALL_CASES=()
for path in "${SOURCE_FILES[@]}"; do
    case $path in
        regress/*.sh)
            [[ ${path#regress/} != */* ]] && ALL_CASES+=("${path#regress/}")
            ;;
    esac
done

if [[ ${#SOURCE_FILES[@]} -ne $TMUX_REGRESS_FILE_COUNT || \
      ${#ALL_CASES[@]} -ne $TMUX_REGRESS_CASE_COUNT ]]; then
    printf 'ERROR source inventory is %d files/%d cases, expected %d/%d\n' \
        "${#SOURCE_FILES[@]}" "${#ALL_CASES[@]}" \
        "$TMUX_REGRESS_FILE_COUNT" "$TMUX_REGRESS_CASE_COUNT" >&2
    exit 2
fi

sandbox_new_run soma-upstream-regress "$run_root" || exit $?
trace "stage=validate-source source=$source_root manifest=$MANIFEST"
(cd "$source_root" && /usr/bin/sha256sum "${SOURCE_FILES[@]}") \
    >"$SANDBOX_RUN_ROOT/source-files.sha256"
actual_tree_line=$(/usr/bin/sha256sum "$SANDBOX_RUN_ROOT/source-files.sha256")
actual_tree_sha256=${actual_tree_line%% *}
{
    printf 'expected_commit=%s\n' "$TMUX_COMMIT"
    printf 'expected_regress_tree_sha256=%s\n' "$TMUX_REGRESS_TREE_SHA256"
    printf 'actual_regress_tree_sha256=%s\n' "$actual_tree_sha256"
    printf 'expected_tmux_c_sha256=%s\n' "$TMUX_C_SHA256"
    printf 'actual_tmux_c_sha256=%s\n' "$actual_tmux_c_sha256"
    if [[ -n $TMUX_PROTOCOL_SHA256 ]]; then
        printf 'expected_protocol_sha256=%s\n' "$TMUX_PROTOCOL_SHA256"
        printf 'actual_protocol_sha256=%s\n' "$actual_protocol_sha256"
    fi
    printf 'regress_files=%d\n' "${#SOURCE_FILES[@]}"
    printf 'regress_cases=%d\n' "${#ALL_CASES[@]}"
} >"$SANDBOX_RUN_ROOT/source-validation.log"
if [[ $actual_tree_sha256 != "$TMUX_REGRESS_TREE_SHA256" || \
      $actual_tmux_c_sha256 != "$TMUX_C_SHA256" || \
      $actual_protocol_sha256 != "$TMUX_PROTOCOL_SHA256" ]]; then
    printf 'ERROR source input validation failed; evidence: %s\n' "$SANDBOX_RUN_ROOT" >&2
    exit 2
fi

if [[ $mode == list ]]; then
    printf '%s\n' "${ALL_CASES[@]}" | tee "$SANDBOX_RUN_ROOT/cases.txt"
    trace "stage=list-complete cases=${#ALL_CASES[@]}"
    printf 'PASS: listed %d cases; evidence: %s\n' "${#ALL_CASES[@]}" "$SANDBOX_RUN_ROOT" >&2
    exit 0
fi

inputs="$SANDBOX_RUN_ROOT/inputs"
mkdir "$inputs"
trace "stage=copy-validated-inputs destination=$inputs"
cp -a "$source_root/regress" "$inputs/regress"
chmod -R u+w "$inputs/regress"
cp -p "$source_root/tmux.c" "$inputs/tmux.c"
source_fixtures=("$inputs/tmux.c")
if [[ -n $TMUX_PROTOCOL_SHA256 ]]; then
    cp -p "$source_root/tmux-protocol.h" "$inputs/tmux-protocol.h"
    source_fixtures+=("$inputs/tmux-protocol.h")
fi
cp -p "$binary" "$inputs/tmux"
adapt_disposable_tty_keys "$inputs/regress" \
    >"$SANDBOX_RUN_ROOT/tty-keys-adaptation.log" 2>&1 || {
    printf 'ERROR disposable tty-keys adaptation failed; evidence: %s\n' "$SANDBOX_RUN_ROOT" >&2
    exit 2
}
PYTHONDONTWRITEBYTECODE=1 python3 "$SCRIPT_DIR/adapt_prompt_history.py" "$inputs/regress" \
    >"$SANDBOX_RUN_ROOT/prompt-history-adaptation.log" 2>&1 || {
    printf 'ERROR disposable prompt history adaptation failed; evidence: %s\n' "$SANDBOX_RUN_ROOT" >&2
    exit 2
}
adapt_disposable_env_i_tests "$inputs/regress" \
    >"$SANDBOX_RUN_ROOT/env-i-adaptations.log" 2>&1 || {
    printf 'ERROR disposable env -i adaptation failed; evidence: %s\n' "$SANDBOX_RUN_ROOT" >&2
    exit 2
}
adapt_disposable_partitions "$inputs/regress" \
    >"$SANDBOX_RUN_ROOT/partition-adaptation.log" 2>&1 || {
    printf 'ERROR disposable partition adaptation failed; evidence: %s\n' "$SANDBOX_RUN_ROOT" >&2
    exit 2
}
/usr/bin/sha256sum "$binary" >"$SANDBOX_RUN_ROOT/binary.sha256"

declare -a cases=()
if [[ $mode == all ]]; then
    cases=("${ALL_CASES[@]}")
else
    for requested in "${requested_cases[@]}"; do
        [[ $requested == "${requested##*/}" ]] || {
            printf 'ERROR expected a case basename, got: %s\n' "$requested" >&2
            exit 2
        }
        [[ $requested == *.sh ]] || requested="$requested.sh"
        found=0
        for known in "${ALL_CASES[@]}"; do
            if [[ $requested == "$known" ]]; then
                found=1
                break
            fi
        done
        [[ $found -eq 1 ]] || {
            printf 'ERROR case is not in the frozen manifest: %s\n' "$requested" >&2
            exit 2
        }
        cases+=("$requested")
    done
fi
printf '%s\n' "${cases[@]}" >"$SANDBOX_RUN_ROOT/cases.txt"

run_case() {
    local index=$1 test_case=$2 stem record
    local started_at started_ns ended_ns ended_at elapsed_ms exit_code status
    stem=${test_case%.sh}
    record="$SANDBOX_RUN_ROOT/evidence/$(printf '%03d' "$index")-$stem"
    mkdir "$record" "$record/root" "$record/home" "$record/tmp" "$record/sockets"
    # Each case writes in its own copy of the inputs. Not an overlay: bwrap mounts it
    # in an unprivileged user namespace, where the kernel cannot decode file handles
    # and logs "falling back to xino=off" to dmesg once per case. The binary is large
    # and never written, so it is bound read-only instead of copied.
    cp -a --reflink=auto "$inputs/regress" "${source_fixtures[@]}" "$record/root/"

    sandbox_build_bwrap "$record" "$library_path"
    SANDBOX_BWRAP+=(
        --setenv HOME "/tmp/work/home"
        --setenv TMPDIR "/tmp/work/tmp"
        --setenv TMUX_TMPDIR "/tmp/work/sockets"
        --ro-bind "$inputs/tmux" "/tmp/work/root/tmux"
        --setenv TEST_TMUX "/tmp/work/root/tmux"
        --chdir "/tmp/work/root/regress"
        -- /bin/sh -x "./$test_case"
    )
    write_argv "$record/bwrap.argv" "${SANDBOX_BWRAP[@]}"

    started_at=$(date -u +%Y-%m-%dT%H:%M:%SZ)
    started_ns=$(date +%s%N)
    set +e
    /usr/bin/timeout --foreground -k 2s "${CASE_LIMIT}s" \
        /usr/bin/prlimit --core=0 --as=8589934592 -- \
        "${SANDBOX_BWRAP[@]}" >"$record/shell-x.log" 2>&1
    exit_code=$?
    ended_ns=$(date +%s%N)
    ended_at=$(date -u +%Y-%m-%dT%H:%M:%SZ)
    elapsed_ms=$(((ended_ns - started_ns) / 1000000))

    case $exit_code in
        0)
            status=PASS
            ;;
        124 | 137)
            status=TIMEOUT
            ;;
        *)
            status=FAIL
            ;;
    esac
    {
        printf 'case=%s\n' "$test_case"
        printf 'status=%s\n' "$status"
        printf 'exit_code=%s\n' "$exit_code"
        printf 'elapsed_ms=%s\n' "$elapsed_ms"
        printf 'started_at=%s\n' "$started_at"
        printf 'ended_at=%s\n' "$ended_at"
    } >"$record/result.txt"
    printf '%-40s %s (exit=%d, %dms)\n' \
        "$test_case" "$status" "$exit_code" "$elapsed_ms" >"$record/display.txt"
    trace "stage=case-complete case=$test_case status=$status exit=$exit_code elapsed_ms=$elapsed_ms"
    if [[ $status == PASS ]]; then
        rm -rf -- "${record:?}/root" "${record:?}/home" "${record:?}/tmp" "${record:?}/sockets"
    fi
}

# Launch the longest cases first so the wall time is bounded by the slowest
# case itself rather than by when it happens to get a worker slot. The hints
# are measured durations only: evidence numbering, reporting and results keep
# the frozen alphabetical order, and cases without a hint launch last.
declare -A duration_hint=()
while IFS=$'\t' read -r hinted_case hinted_ms; do
    [[ -z $hinted_case || $hinted_case == \#* ]] && continue
    duration_hint[$hinted_case]=$hinted_ms
done <"$DURATION_HINTS"
declare -a launch_order=()
mapfile -t launch_order < <(
    for index in "${!cases[@]}"; do
        printf '%d\t%d\n' "${duration_hint[${cases[$index]}]:-0}" "$index"
    done | LC_ALL=C sort -t $'\t' -k1,1nr -k2,2n | cut -f2
)

trace "stage=run-start cases=${#cases[@]} case_timeout=$CASE_LIMIT jobs=$jobs binary=$binary"
active_workers=0
for index in "${launch_order[@]}"; do
    while ((active_workers >= jobs)); do
        wait -n || :
        active_workers=$((active_workers - 1))
    done
    run_case "$((index + 1))" "${cases[$index]}" &
    active_workers=$((active_workers + 1))
done
while ((active_workers > 0)); do
    wait -n || :
    active_workers=$((active_workers - 1))
done

passed=0
failures=0
timed_out=0
pending=0
for index in "${!cases[@]}"; do
    test_case=${cases[$index]}
    stem=${test_case%.sh}
    record="$SANDBOX_RUN_ROOT/evidence/$(printf '%03d' "$((index + 1))")-$stem"
    if [[ ! -f $record/result.txt ]]; then
        pending=$((pending + 1))
        printf '%-40s FAIL (worker produced no result; evidence: %s)\n' "$test_case" "$record"
        continue
    fi
    cat "$record/display.txt"
    status=
    while IFS='=' read -r result_key result_value; do
        [[ $result_key == status ]] && status=$result_value
    done <"$record/result.txt"
    case $status in
        PASS) passed=$((passed + 1)) ;;
        TIMEOUT)
            timed_out=$((timed_out + 1))
            ;;
        *) failures=$((failures + 1)) ;;
    esac
done
completed=$((passed + failures + timed_out))
{
    printf 'selected\t%d\n' "${#cases[@]}"
    printf 'completed\t%d\n' "$completed"
    printf 'pending\t%d\n' "$pending"
    printf 'pass\t%d\n' "$passed"
    printf 'fail\t%d\n' "$failures"
    printf 'timeout\t%d\n' "$timed_out"
} >"$SANDBOX_RUN_ROOT/summary.tsv"
failed=0
((failures > 0 || timed_out > 0 || pending > 0)) && failed=1
trace "stage=run-complete cases=${#cases[@]} pending=$pending pass=$passed fail=$failures timeout=$timed_out"
printf '%s\n' "$failed" >"$SANDBOX_RUN_ROOT/exit-code.txt"
((failed == 0)) && rm -rf -- "$inputs"
printf 'summary: selected=%d completed=%d pending=%d pass=%d fail=%d timeout=%d\n' \
    "${#cases[@]}" "$completed" "$pending" "$passed" "$failures" "$timed_out"
printf 'evidence: %s\n' "$SANDBOX_RUN_ROOT"
exit "$failed"
