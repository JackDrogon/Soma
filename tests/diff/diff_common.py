"""Shared CLI, run-directory and sandbox boundary for differential tools."""

import argparse
import os
import subprocess
import sys
import tempfile
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
OUTPUT_ROOT = REPO / "_ref/tmp"
WORK = "/tmp/work"
STATUSES = {0: "SAME", 1: "DIFF", 2: "ERROR", 3: "UNSTABLE"}


def result(tool, status, detail, root=None):
    detail = " ".join(str(detail).split())
    print(f"RESULT {STATUSES[status]} {tool} {detail} run_root={root or '-'}", flush=True)


class DiffParser(argparse.ArgumentParser):
    def __init__(self, tool, **kwargs):
        super().__init__(**kwargs)
        self.tool = tool
        self.add_argument("--binary", default=str(REPO / "target/debug/tmux"))
        # Required on the public path, but not when re-entering inside bwrap.
        self.add_argument("--baseline", help="required frozen baseline executable")
        self.add_argument("--run-root", help="new absolute directory under <repo>/_ref/tmp")
        self.add_argument("--inner", help=argparse.SUPPRESS)

    def error(self, message):
        self.print_usage(sys.stderr)
        print(f"{self.prog}: error: {message}", file=sys.stderr)
        result(self.tool, 2, "usage")
        raise SystemExit(2)


def new_run(tool, requested):
    OUTPUT_ROOT.mkdir(parents=True, exist_ok=True)
    if requested is None:
        root = Path(tempfile.mkdtemp(prefix=f"soma-diff-{tool}-", dir=OUTPUT_ROOT))
    else:
        root = Path(requested)
        if not root.is_absolute():
            raise ValueError("explicit run root must be absolute")
        parent = root.parent.resolve(strict=True)
        if parent != OUTPUT_ROOT and OUTPUT_ROOT not in parent.parents:
            raise ValueError(f"explicit run root must be under {OUTPUT_ROOT}")
        if root.exists() or root.is_symlink() or root.name in ("", ".", ".."):
            raise ValueError("explicit run root must not already exist")
        root.mkdir()
    for name in ("home", "tmp", "sockets", "evidence"):
        (root / name).mkdir()
    return root


def prepare(tool, args):
    for source in (args.baseline, args.binary):
        path = Path(source)
        if not path.is_file() or not os.access(path, os.X_OK):
            raise ValueError(f"not an executable file: {source}")
    for command in ("/usr/bin/bwrap", "/usr/bin/prlimit", "/usr/bin/timeout"):
        if not os.access(command, os.X_OK):
            raise ValueError(f"missing required command: {command}")
    root = new_run(tool, args.run_root)
    args.run_root = str(root)
    return root


def sandbox_command(root, environment):
    # Keep namespace/mount defaults in the existing shell helper, not a second
    # Python implementation. NUL framing preserves paths containing whitespace.
    done = subprocess.run(
        ["/bin/bash", "-c",
         'set -e; source "$1"; sandbox_require_tools; sandbox_build_bwrap "$2" ""; '
         'printf "%s\\0" "${SANDBOX_BWRAP[@]}"',
         "diff-sandbox", str(REPO / "tests/lib/sandbox.sh"), str(root)],
        capture_output=True, timeout=5, check=True,
    )
    command = [os.fsdecode(part) for part in done.stdout.split(b"\0")[:-1]]
    for key, value in environment.items():
        command += ["--setenv", key, value]
    return command


def run_cli(parser, host, inner):
    args = parser.parse_args()
    if args.inner:
        if args.inner != WORK + "/config.json" or os.environ.get("TMUX_TMPDIR") != WORK + "/sockets":
            parser.error("--inner is only valid inside the sandbox")
        import json
        status = inner(json.loads(Path(args.inner).read_text()))
        Path(WORK + "/inner-exit.txt").write_text(f"{status}\n")
        return status
    if not args.baseline:
        parser.error("--baseline is required")
    try:
        status, detail = host(args)
        if status not in STATUSES:
            status, detail = 2, f"sandbox-exit={status}"
        # bwrap itself can exit 1 before starting the comparison. Only a receipt
        # from the sandboxed driver may classify that exit as a behavior diff.
        if status != 2:
            receipt = Path(args.run_root) / "inner-exit.txt"
            if not receipt.is_file() or int(receipt.read_text()) != status:
                status, detail = 2, "sandbox-failed"
    except Exception as error:
        print(f"ERROR {type(error).__name__}: {error}", file=sys.stderr, flush=True)
        status, detail = 2, type(error).__name__
    result(parser.tool, status, detail, args.run_root)
    return status
