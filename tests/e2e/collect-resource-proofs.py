#!/usr/bin/env python3
"""Run every native resource proof case once and write a receipt for each.

This collector only executes; it decides nothing. Which cases exist, how each
is invoked and whether the result may be believed all come from
`resource_proofs`, and the manifest it writes is validated with that same
module before it is left behind.

What it needs, and why each is explicit rather than discovered:

* `--build-manifest` -- the manifest `freeze-resource-build.py` wrote while it
  watched the build. It names the frozen executables this collector runs, so
  there is no second place a path or a checksum could come from, and it is
  re-hashed here rather than believed.
* `--source-root` -- the tree the manifest claims to have been built from,
  re-scanned so that a manifest written before an edit fails on the edit.
* `--output-root` -- where the captured streams and the manifest are written.

Every case is a fresh process with an explicit wall budget. A timeout, a
nonzero exit or an unreadable stream is recorded as what it was; none of them
is retried and none of them is reported as a pass.

    ./collect-resource-proofs.py \
        --build-manifest _ref/tmp/native-resource-build-<stamp>/build-manifest.json \
        --source-root . \
        --production \
        --output-root _ref/tmp/native-resource-proofs-<stamp>
"""

import argparse
import json
import os
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

from resource_proofs import (  # noqa: E402
    CASES,
    EXECUTABLES,
    MANIFEST_SCHEMA,
    ProofRejected,
    ProofValidator,
    libtest_argv,
    sha256_bytes,
)

STREAM_DIRECTORY = "streams"
MANIFEST_NAME = "manifest.json"


class CollectionError(RuntimeError):
    pass


def parse_arguments(argv):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--build-manifest", required=True, help="frozen build manifest")
    parser.add_argument("--source-root", required=True, help="tree the case sources are read from")
    parser.add_argument("--output-root", required=True, help="directory for streams and manifest")
    # What this run is has to be stated, because nothing downstream can tell a
    # deterministic stand-in from a frozen product binary by looking at it.
    # There is no default: an unmarked run is refused rather than assumed real.
    kind = parser.add_mutually_exclusive_group(required=True)
    kind.add_argument(
        "--fixture",
        action="store_true",
        help="the executables are deterministic stand-ins; mark the manifest unusable as evidence",
    )
    kind.add_argument(
        "--production",
        action="store_true",
        help="the executables are the frozen build under test",
    )
    parser.add_argument(
        "--deadline",
        type=int,
        # The sum of what the cases already declare, not a round number: a
        # default larger than that would be an allowance nobody asked for.
        default=sum(case.budget for case in CASES),
        help="overall wall budget in seconds",
    )
    return parser.parse_args(argv)


def read_build_manifest(path, source_root):
    """Read the producer's manifest and hold it to the same rules a later
    consumer will, before a single case is run against it."""
    with open(path, "r", encoding="utf-8") as handle:
        build = json.load(handle)
    validator = ProofValidator()
    try:
        validator.read_build_manifest(build, EXECUTABLES, source_root=source_root)
    except ProofRejected as error:
        raise CollectionError(f"build manifest rejected: {error}") from error
    for name in EXECUTABLES:
        path = build["executables"][name]["path"]
        if not os.access(path, os.X_OK):
            raise CollectionError(f"{name} executable is not runnable: {path}")
    return build


def run_case(case, executable, output_root):
    """One case, one fresh process, one wall budget."""
    argv = libtest_argv(executable["path"], case)
    started = time.monotonic()
    timed_out = False
    try:
        completed = subprocess.run(
            argv,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            timeout=case.budget,
            check=False,
        )
        stdout, stderr = completed.stdout, completed.stderr
        exit_status = completed.returncode
    except subprocess.TimeoutExpired as expired:
        timed_out = True
        stdout = expired.stdout or b""
        stderr = expired.stderr or b""
        exit_status = None
    duration = time.monotonic() - started

    receipt = {
        "test": case.test,
        "case": case.short,
        "executable": case.executable,
        "executable_sha256": executable["sha256"],
        "argv": argv,
        "timeout_seconds": case.budget,
        "timed_out": timed_out,
        "exit_status": exit_status,
        "duration_seconds": round(duration, 3),
    }
    for name, payload in (("stdout", stdout), ("stderr", stderr)):
        relative = os.path.join(STREAM_DIRECTORY, f"{case.short}.{name}")
        with open(os.path.join(output_root, relative), "wb") as handle:
            handle.write(payload)
        receipt[f"{name}_path"] = relative
        receipt[f"{name}_sha256"] = sha256_bytes(payload)
    return receipt, stdout.decode("utf-8", "replace")


def describe(case, receipt, note):
    status = "TIMEOUT" if receipt["timed_out"] else f"exit={receipt['exit_status']}"
    return f"{case.short}: {status} {receipt['duration_seconds']}s {note}"


def collect(arguments):
    build = read_build_manifest(arguments.build_manifest, arguments.source_root)
    executables = build["executables"]

    output_root = os.path.abspath(arguments.output_root)
    os.makedirs(os.path.join(output_root, STREAM_DIRECTORY), exist_ok=True)

    # Read every case's stdout with the shared rules as it arrives, so that a
    # broken run is described here rather than only at the end. A case that
    # cannot be read still gets its receipt; it just carries the reason.
    receipts = []
    rejected = []
    deadline = time.monotonic() + arguments.deadline
    for case in CASES:
        if time.monotonic() >= deadline:
            rejected.append(f"{case.short}: not run, overall deadline reached")
            continue
        receipt, stdout = run_case(case, executables[case.executable], output_root)
        validator = ProofValidator()
        try:
            observations = validator.read_case_run(case, stdout)
            receipt["observations"] = observations
            receipt["verdict"] = validator.read_case_verdict(case, observations)
            note = "read"
        except ProofRejected as error:
            receipt["observations"] = []
            receipt["verdict"] = None
            note = f"rejected: {error}"
            rejected.append(f"{case.short}: {error}")
        receipts.append(receipt)
        print(describe(case, receipt, note), flush=True)

    document = {
        "schema": MANIFEST_SCHEMA,
        "fixture": bool(arguments.fixture),
        "build": build,
        "receipts": receipts,
    }
    manifest_path = os.path.join(output_root, MANIFEST_NAME)
    with open(manifest_path, "w", encoding="utf-8") as handle:
        json.dump(document, handle, indent=2, sort_keys=True)
        handle.write("\n")
    return manifest_path, document, rejected


def main(argv):
    arguments = parse_arguments(argv)
    try:
        manifest_path, document, rejected = collect(arguments)
    except CollectionError as error:
        print(f"collection refused: {error}", file=sys.stderr)
        return 2

    print(f"manifest: {manifest_path}")
    if rejected:
        for reason in rejected:
            print(f"REJECTED {reason}", file=sys.stderr)
        return 1

    # The manifest is only worth leaving behind if it passes the same gate a
    # later consumer will apply to it.
    validator = ProofValidator()
    try:
        validator.read_manifest(
            document,
            os.path.dirname(manifest_path),
            allow_fixture=document["fixture"],
            source_root=arguments.source_root,
        )
    except ProofRejected as error:
        print(f"manifest rejected: {error}", file=sys.stderr)
        return 1
    print(f"accepted {len(document['receipts'])} receipts")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
