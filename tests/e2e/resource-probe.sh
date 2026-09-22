#!/usr/bin/env bash

set -euo pipefail

SCRIPT_DIR=$(dirname "$(readlink -f "$0")")
# shellcheck disable=SC1091
source "$SCRIPT_DIR/../lib/sandbox.sh"

usage() {
    cat >&2 <<'EOF'
usage: tests/e2e/resource-probe.sh [--binary PATH] [--run-root PATH]
                                  [--build-manifest PATH] [--proof-manifest PATH]

Runs the cfg-gated internal resource diagnostic against one owned bwrap server.
The binary must have been built with --cfg soma_internal_resource_probe.

Both manifests are optional: without them this is a standalone diagnostic that
records no identity. WP9 resource acceptance requires both, because a report
with no provenance cannot be told apart from a run of some other build.
EOF
}

binary="$SOMA_TEST_ROOT/target/debug/tmux"
run_root=
build_manifest=
proof_manifest=
original_argv=("$0" "$@")
while [[ $# -gt 0 ]]; do
    case $1 in
        --binary)
            [[ $# -ge 2 ]] || { usage; exit 2; }
            binary=$2
            shift 2
            ;;
        --run-root)
            [[ $# -ge 2 ]] || { usage; exit 2; }
            run_root=$2
            shift 2
            ;;
        --build-manifest)
            [[ $# -ge 2 ]] || { usage; exit 2; }
            build_manifest=$(readlink -f "$2")
            shift 2
            ;;
        --proof-manifest)
            [[ $# -ge 2 ]] || { usage; exit 2; }
            proof_manifest=$(readlink -f "$2")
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

sandbox_require_tools
binary=$(sandbox_resolve_binary "$binary")
sandbox_new_run "soma-resource-probe-tokio" "$run_root"
mkdir "$SANDBOX_RUN_ROOT/bin"
printf '%s\0' "${original_argv[@]}" >"$SANDBOX_RUN_ROOT/evidence/driver-argv.nul"

cp -- "$binary" "$SANDBOX_RUN_ROOT/bin/tmux"
chmod 0555 "$SANDBOX_RUN_ROOT/bin/tmux" "$SANDBOX_RUN_ROOT/bin"
sha256sum "$SANDBOX_RUN_ROOT/bin/tmux" >"$SANDBOX_RUN_ROOT/evidence/binary.sha256"

provenance_argv=()
if [[ -n $build_manifest ]]; then
    [[ -f $build_manifest ]] || { printf 'missing build manifest: %s\n' "$build_manifest" >&2; exit 2; }
    provenance_argv+=(--build-manifest "$build_manifest" --source-root "$SOMA_TEST_ROOT")
fi
if [[ -n $proof_manifest ]]; then
    [[ -n $build_manifest ]] || { printf 'a proof manifest needs its build manifest\n' >&2; exit 2; }
    [[ -f $proof_manifest ]] || { printf 'missing proof manifest: %s\n' "$proof_manifest" >&2; exit 2; }
    provenance_argv+=(--proof-manifest "$proof_manifest")
fi

sandbox_build_bwrap "$SANDBOX_RUN_ROOT" ""
set +e
PYTHONDONTWRITEBYTECODE=1 /usr/bin/timeout --foreground -k 3s 150s \
    /usr/bin/prlimit --core=0 --as=8589934592 -- \
    "${SANDBOX_BWRAP[@]}" \
    --setenv PYTHONDONTWRITEBYTECODE 1 \
    --setenv SOMA_INTERNAL_RESOURCE_PROBE_FILE /tmp/work/evidence/internal-resource-probe.log \
    --chdir "$SOMA_TEST_ROOT" \
    -- /usr/bin/python3 tests/e2e/check-resource-probe.py \
        --binary /tmp/work/bin/tmux \
        --socket /tmp/work/sockets/resource-probe \
        --evidence /tmp/work/evidence \
        "${provenance_argv[@]}" \
    >"$SANDBOX_RUN_ROOT/runner.stdout" 2>"$SANDBOX_RUN_ROOT/runner.stderr"
status=$?
set -e

printf '%s\n' "$status" >"$SANDBOX_RUN_ROOT/exit-code.txt"
if [[ $status -ne 0 ]]; then
    printf 'FAIL: Tokio resource diagnostic exited %d; evidence: %s\n' \
        "$status" "$SANDBOX_RUN_ROOT" >&2
    exit "$status"
fi
/usr/bin/python3 -c '
import json, pathlib, sys
report = json.loads(pathlib.Path(sys.argv[1]).read_text(encoding="utf-8"))
binary_hash = pathlib.Path(sys.argv[2]).read_text(encoding="ascii").split()[0]
exit_status = int(pathlib.Path(sys.argv[3]).read_text(encoding="ascii").strip())
wanted_identity = sys.argv[4] == "identity"
assert report.get("schema") == 6, report.get("schema")
assert report.get("status") == "PASS", report.get("status")
assert report.get("cleanup_ok") is True, report.get("cleanup_ok")
assert report.get("binary_sha256") == binary_hash, report.get("binary_sha256")
assert report.get("driver_exit_status") == exit_status, report.get("driver_exit_status")
assert [record["phase"] for record in report.get("shutdown") or []] == [
    "before", "joined", "after"
], report.get("shutdown")
if wanted_identity:
    assert report.get("identity"), "the run was given a build manifest but recorded no identity"
    assert report["identity"]["artifact_sha256"] == binary_hash, report["identity"]
' "$SANDBOX_RUN_ROOT/evidence/report.json" \
    "$SANDBOX_RUN_ROOT/evidence/binary.sha256" \
    "$SANDBOX_RUN_ROOT/exit-code.txt" \
    "$([[ -n $build_manifest ]] && printf identity || printf standalone)"
printf 'PASS: Tokio resource evidence written to %s\n' "$SANDBOX_RUN_ROOT"
