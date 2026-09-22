#!/usr/bin/env python3
"""Observe one bounded Cargo build and freeze what it produced.

A build manifest can only be written by something that watched the build
happen. This script is that observer: it reads the input tree, runs the exact
Cargo invocation it was given, reads the tree again, and only then copies the
named artifacts out and records them. Nothing here reconstructs a build
afterwards -- an artifact that already exists cannot have its provenance
asserted from today's tree, so there is no mode that tries.

    ./freeze-resource-build.py \
        --source-root . \
        --output-root _ref/tmp/native-resource-build-<stamp> \
        --source-identity wp9-candidate-<stamp> \
        --toolchain nightly-2026-03-03 \
        --profile debug \
        --cfg soma_internal_resource_probe \
        --artifact probe=target/debug/tmux \
        --timeout 900 \
        -- cargo build --locked

The invocation after `--` is run verbatim, with `RUSTFLAGS` composed from
`--cfg` and `--rustflags` and `RUSTUP_TOOLCHAIN` set from `--toolchain`, so
the recorded argv is the argv that ran.
"""

import argparse
import json
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

from build_manifest import (  # noqa: E402 - path is prepared just above.
    build_document,
    scan_sources,
    sha256_file,
    sources_digest,
)

MANIFEST_NAME = "build-manifest.json"
ARTIFACT_DIRECTORY = "artifacts"
LOG_DIRECTORY = "logs"
# A frozen artifact is read-only for the same reason a receipt is: the run
# that produced it is over.
FROZEN_MODE = 0o444


class FreezeError(RuntimeError):
    pass


def parse_arguments(argv):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source-root", required=True)
    parser.add_argument("--output-root", required=True)
    parser.add_argument("--source-identity", required=True, help="text identity for this tree")
    parser.add_argument("--toolchain", required=True)
    parser.add_argument("--profile", required=True, help="cargo profile the artifacts come from")
    parser.add_argument("--cfg", action="append", default=[], help="--cfg flag added to RUSTFLAGS")
    parser.add_argument("--rustflags", default="", help="extra RUSTFLAGS, verbatim")
    parser.add_argument(
        "--artifact",
        action="append",
        default=[],
        required=True,
        metavar="NAME=PATH",
        help="build output to freeze, named as the consumers name it",
    )
    parser.add_argument(
        "--timeout", type=int, required=True, help="wall budget for the build, in seconds"
    )
    parser.add_argument("argv", nargs=argparse.REMAINDER, help="-- followed by the build command")
    arguments = parser.parse_args(argv)
    command = arguments.argv[1:] if arguments.argv[:1] == ["--"] else arguments.argv
    if not command:
        parser.error("the build command must follow --")
    if arguments.timeout <= 0:
        parser.error("--timeout must be a positive number of seconds")
    arguments.command = command
    return arguments


def parse_artifacts(entries):
    wanted = {}
    for entry in entries:
        name, separator, path = entry.partition("=")
        if not separator or not name or not path:
            raise FreezeError(f"--artifact expects NAME=PATH, got {entry!r}")
        if name in wanted:
            raise FreezeError(f"--artifact repeats {name!r}")
        wanted[name] = path
    return wanted


def rustflags(arguments):
    flags = [flag for cfg in arguments.cfg for flag in ("--cfg", cfg)]
    if arguments.rustflags:
        flags.append(arguments.rustflags)
    return " ".join(flags)


def run_build(arguments, output_root):
    """Run the given command once, under its own wall budget, and keep its logs."""
    environment = dict(os.environ)
    environment["RUSTUP_TOOLCHAIN"] = arguments.toolchain
    flags = rustflags(arguments)
    environment["RUSTFLAGS"] = flags
    # Cargo gives encoded flags precedence over RUSTFLAGS; neither inherited
    # form may change the build independently of its recorded invocation.
    environment.pop("CARGO_ENCODED_RUSTFLAGS", None)

    started = time.monotonic()
    try:
        completed = subprocess.run(
            arguments.command,
            cwd=arguments.source_root,
            env=environment,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            timeout=arguments.timeout,
            check=False,
        )
        stdout, stderr, status, timed_out = (
            completed.stdout, completed.stderr, completed.returncode, False
        )
    except subprocess.TimeoutExpired as expired:
        stdout, stderr, status, timed_out = expired.stdout or b"", expired.stderr or b"", None, True

    logs = {}
    log_root = output_root / LOG_DIRECTORY
    log_root.mkdir(parents=True, exist_ok=True)
    for name, payload in (("stdout", stdout), ("stderr", stderr)):
        path = log_root / f"build.{name}"
        path.write_bytes(payload)
        os.chmod(path, FROZEN_MODE)
        logs[name] = {"path": str(path), "sha256": sha256_file(path)}

    if timed_out:
        raise FreezeError(f"build exceeded its {arguments.timeout}s budget; logs: {log_root}")
    if status != 0:
        raise FreezeError(f"build exited {status}; logs: {log_root}")
    logs["duration_seconds"] = round(time.monotonic() - started, 3)
    logs["rustflags"] = flags
    return logs


def freeze_artifacts(wanted, source_root, output_root):
    """Copy each named build output somewhere it can no longer change."""
    frozen_root = output_root / ARTIFACT_DIRECTORY
    frozen_root.mkdir(parents=True, exist_ok=True)
    frozen = {}
    for name, relative in sorted(wanted.items()):
        produced = Path(source_root) / relative
        if not produced.is_file():
            raise FreezeError(f"the build did not produce {name}: {relative}")
        destination = frozen_root / name
        shutil.copyfile(produced, destination)
        os.chmod(destination, 0o555)
        frozen[name] = {
            "path": str(destination),
            "sha256": sha256_file(destination),
            "built_path": str(produced),
        }
    return frozen


def freeze(arguments):
    output_root = Path(arguments.output_root).resolve()
    if output_root.exists() and any(output_root.iterdir()):
        raise FreezeError(f"output root is not empty: {output_root}")
    output_root.mkdir(parents=True, exist_ok=True)

    wanted = parse_artifacts(arguments.artifact)
    # Identity is taken on both sides of the build so that a tree edited while
    # Cargo was running is refused rather than quietly attributed to one of
    # the two states.
    before = scan_sources(arguments.source_root)
    logs = run_build(arguments, output_root)
    after = scan_sources(arguments.source_root)
    if sources_digest(before) != sources_digest(after):
        changed = sorted(
            path for path in set(before) | set(after) if before.get(path) != after.get(path)
        )
        raise FreezeError(f"the source tree changed during the build: {', '.join(changed)}")

    document = build_document(
        {
            "source": arguments.source_identity,
            "toolchain": arguments.toolchain,
            "profile": arguments.profile,
            "cfg": list(arguments.cfg),
            "rustflags": logs["rustflags"],
            "argv": list(arguments.command),
        },
        after,
        freeze_artifacts(wanted, arguments.source_root, output_root),
        logs,
    )
    manifest_path = output_root / MANIFEST_NAME
    manifest_path.write_text(json.dumps(document, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    return manifest_path, document


def main(argv):
    try:
        manifest_path, document = freeze(parse_arguments(argv))
    except FreezeError as error:
        print(f"build not frozen: {error}", file=sys.stderr)
        return 2
    print(f"manifest: {manifest_path}")
    print(f"sources: {document['sources_sha256']} ({len(document['sources'])} files)")
    for name, entry in sorted(document["executables"].items()):
        print(f"artifact {name}: {entry['sha256']}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
