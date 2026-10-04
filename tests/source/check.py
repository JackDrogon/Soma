#!/usr/bin/env python3
"""Ratchet source checks against tests/source/known/*.txt.

Usage: python3 tests/source/check.py [--root REPO] [--run-root ABS_PATH]
                                  [--only RULE,...]
New findings fail; removed allowances are stale but do not fail. Unsafe counts
may only decrease. Raw logs and sorted findings live in a fresh _ref/tmp run.
Exit codes: 0 = PASS, 1 = FAIL, 2 = ERROR (including missing tools and timeouts).
"""

import argparse
import concurrent.futures
import json
import os
from pathlib import Path
import re
import secrets
import shutil
import subprocess
import sys
import time
import tomllib

SOURCE = Path(__file__).resolve().parent
RULES = (
    "mod-tests-last", "cfg-test-on-mod-only", "no-for-test-names",
    "test-backdoors", "prefixed-free-fns", "dead-fns", "unsafe-allowlist",
    "path-attributes", "typos", "c-scalars", "dup-consts", "c-enum-newtypes",
    "error-deps", "stringly-errors",
)
SCANNERS = {
    "c-scalars": ("c-scalars.py", "src"),
    "c-enum-newtypes": ("c-enum-newtypes.py", "src"),
    "dup-consts": ("dup-consts.py", "src"),
    "mod-tests-last": ("test-mod-placement.py", "src"),
    "cfg-test-on-mod-only": ("cfg-test-scan.py", "."),
    "test-backdoors": ("test-backdoor-scan.py", "src"),
    "prefixed-free-fns": ("prefixed-free-fns.py", "src"),
    "dead-fns": ("dead-fns.py", "src"),
    "unsafe-allowlist": ("unsafe-lines.py", "src", "--files", "1000000"),
}
FOR_TEST_NAME = re.compile(r"\b(?:[A-Za-z_][A-Za-z_0-9]*)?_for_test[A-Za-z_0-9]*\b")
PATH_ATTRIBUTE = re.compile(r'#\s*\[\s*path\s*=\s*"[^"\n]*"\s*\]')
# `src/error.rs` is the shared kernel every context depends on (and the future bottom crate): it may name only std,
# bstr, xerror and `crate::platform::bytes`; domain values are converted to field data by the caller.
ERROR_DEPS_FILE = "src/error.rs"
ERROR_DEPS_USE_ROOTS = {"std", "core", "alloc", "bstr", "xerror", "crate", "super", "self"}
ERROR_DEPS_CRATE_PATHS = ("platform::bytes", "error")
CRATE_PATH = re.compile(r"\bcrate::(\{|(?:\w+::)*\w+)")
USE_ROOT = re.compile(r"^\s*(?:pub(?:\([^)]*\))?\s+)?use\s+(?:::)?(\w+)")
# A failure is a `crate::error::Error` kind (or a named local type), never text or `()`. Test modules may use text.
STRINGLY_ERROR = re.compile(
    r"Result<[^;{]*,\s*(BString|String|Vec<u8>|\(\)|&(?:'static\s+)?(?:str|BStr|\[u8\]))\s*>"
)
TEST_MOD_OPEN = re.compile(r"^(pub(\([^)]*\))?\s+)?mod\s+\w+\s*\{")


def known_entries(text):
    return {line.strip() for line in text.splitlines()
            if line.strip() and not line.lstrip().startswith("#")}


def unsafe_counts(entries):
    counts = {}
    for entry in entries:
        category, path, count = entry.split("\t")
        key = (category, path)
        if category not in ("production", "test") or key in counts or int(count) <= 0:
            raise ValueError(f"invalid unsafe count: {entry}")
        counts[key] = int(count)
    return counts


def ratchet(rule, found, known):
    """Return new findings and stale allowances; only new findings fail."""
    if rule != "unsafe-allowlist":
        return found - known, known - found

    current, allowed = unsafe_counts(found), unsafe_counts(known)
    new = {f"{category}\t{path}\t{count}"
           for (category, path), count in current.items()
           if count > allowed.get((category, path), 0)}
    stale = {f"{category}\t{path}\t{count}"
             for (category, path), count in allowed.items()
             if current.get((category, path), 0) < count}
    return new, stale


def normalize(rule, output):
    """Parse scanner stdout, dropping locations but retaining finding identity."""
    found = set()
    category = None
    totals = {}
    for line in output.splitlines():
        if not line:
            continue
        if rule in ("cfg-test-on-mod-only", "prefixed-free-fns"):
            fields = line.split("\t")
            expected = 4 if rule == "cfg-test-on-mod-only" else 7
            if len(fields) != expected or not fields[1].isdigit():
                raise ValueError(f"invalid scanner row: {line}")
            if rule == "cfg-test-on-mod-only" and fields[2] == "module":
                continue
            if rule == "prefixed-free-fns" and fields[6] != "cross":
                continue
            found.add("\t".join([fields[0], *fields[2:]]))
        elif rule == "unsafe-allowlist":
            if line.startswith("--- "):
                category = line.split()[1]
                if category not in ("production", "test"):
                    raise ValueError(f"invalid unsafe section: {line}")
                continue
            count, detail = line.strip().split(None, 1)
            if category is None:
                if detail in ("production", "test"):
                    totals[detail] = int(count)
                continue
            found.add(f"{category}\tsrc/{detail}\t{int(count)}")
        elif rule == "typos":
            record = json.loads(line)
            if record["type"] != "typo":
                raise ValueError(f"typos reported a non-finding: {line}")
            found.add(f"{Path(record['path']).as_posix()}\t{record['typo']}")
        else:
            match = re.fullmatch(r"(.+?):\d+(?::\d+)?(?:: )?\s*(.+)", line)
            if not match:
                raise ValueError(f"invalid scanner finding: {line}")
            detail = re.sub(r"\(line \d+\)", "(following code)", match[2])
            found.add(f"{match[1]}\t{detail}")
    if rule == "unsafe-allowlist":
        counts = unsafe_counts(found)
        # A truncated --files census must not silently omit allowances.
        for category in ("production", "test"):
            if sum(n for (kind, _), n in counts.items() if kind == category) != totals.get(category):
                raise ValueError(f"incomplete unsafe file counts for {category}")
    return found


def scan_source(root, rule, deadline):
    pattern = FOR_TEST_NAME if rule == "no-for-test-names" else PATH_ATTRIBUTE
    rows = []
    for path in sorted((root / "src").rglob("*.rs")):
        if time.monotonic() >= deadline:
            raise TimeoutError("whole-run deadline exceeded")
        text = path.read_text(encoding="utf-8")
        for match in pattern.finditer(text):
            line = text.count("\n", 0, match.start()) + 1
            rows.append(f"{path.relative_to(root)}:{line}: {match[0]}")
    return "\n".join(rows) + ("\n" if rows else "")


def scan_error_deps(root):
    """Every path in `src/error.rs` (comments aside) that leaves the shared-kernel whitelist."""
    manifest = tomllib.loads((root / "Cargo.toml").read_text(encoding="utf-8"))
    crates = {name.replace("-", "_") for table in ("dependencies", "dev-dependencies")
              for name in manifest.get(table, {})} - ERROR_DEPS_USE_ROOTS
    external = re.compile(r"(?<![\w:])(" + "|".join(sorted(crates)) + r")::") if crates else None
    rows = []
    lines = (root / ERROR_DEPS_FILE).read_text(encoding="utf-8").splitlines()
    for number, line in enumerate(lines, 1):
        code = line.split("//", 1)[0]
        found = [f"crate::{match[1]}" for match in CRATE_PATH.finditer(code)
                 if not match[1].startswith(ERROR_DEPS_CRATE_PATHS)]
        root_match = USE_ROOT.match(code)
        if root_match and root_match[1] not in ERROR_DEPS_USE_ROOTS:
            found.append(f"use {root_match[1]}")
        if external:
            found += [f"{match[1]}::" for match in external.finditer(code)]
        rows += [f"{ERROR_DEPS_FILE}:{number}: {detail}" for detail in dict.fromkeys(found)]
    return "\n".join(rows) + ("\n" if rows else "")


def scan_stringly_errors(root, deadline):
    """Production `Result`s whose error is text or `()`; top-level `#[cfg(test)]` modules are skipped."""
    rows = []
    for path in sorted((root / "src").rglob("*.rs")):
        if time.monotonic() >= deadline:
            raise TimeoutError("whole-run deadline exceeded")
        in_test = pending = False
        for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
            stripped = line.strip()
            if in_test:
                in_test = not line.startswith("}")
                continue
            if pending and TEST_MOD_OPEN.match(line):
                in_test, pending = True, False
                continue
            pending = stripped == "#[cfg(test)]" or (pending and stripped.startswith("#["))
            match = STRINGLY_ERROR.search(line.split("//", 1)[0])
            if match:
                rows.append(f"{path.relative_to(root)}:{number}: Result<_, {match[1]}>")
    return "\n".join(rows) + ("\n" if rows else "")


def scanner_command(rule):
    if rule == "typos":
        binary = shutil.which("typos")
        if binary is None:
            installed = Path.home() / ".cargo/bin/typos"
            if installed.is_file() and os.access(installed, os.X_OK):
                binary = str(installed)
        if binary is None:
            raise FileNotFoundError("typos missing (PATH and ~/.cargo/bin/typos)")
        return [binary, "--format", "json", "."], {0, 2}

    filename, *arguments = SCANNERS[rule]
    command = [sys.executable, str(SOURCE / filename), *arguments]
    if rule == "mod-tests-last":
        # This scanner anchors paths to __file__; rebind only its root for --root.
        wrapper = (
            "import pathlib, runpy, sys; "
            "scan = runpy.run_path(sys.argv.pop(1)); "
            "scan['main'].__globals__['ROOT'] = pathlib.Path.cwd(); "
            "sys.exit(scan['main']())"
        )
        command = [sys.executable, "-c", wrapper, str(SOURCE / filename), *arguments]
    codes = {0, 1} if rule in ("mod-tests-last", "test-backdoors") else {0}
    return command, codes


def write_entries(path, entries):
    path.write_text("".join(f"{entry}\n" for entry in sorted(entries)), encoding="utf-8")


def check_rule(root, run_root, rule, deadline):
    log = run_root / f"{rule}.log"
    found, new, stale = set(), set(), set()
    try:
        if not (root / "src").is_dir():
            raise FileNotFoundError(f"missing source directory: {root / 'src'}")
        known = known_entries((SOURCE / "known" / f"{rule}.txt").read_text(encoding="utf-8"))
        if rule in ("no-for-test-names", "path-attributes", "error-deps", "stringly-errors"):
            if rule == "error-deps":
                output = scan_error_deps(root)
            elif rule == "stringly-errors":
                output = scan_stringly_errors(root, deadline)
            else:
                output = scan_source(root, rule, deadline)
            log.write_text(output, encoding="utf-8")
        else:
            command, codes = scanner_command(rule)
            remaining = min(60, deadline - time.monotonic())
            if remaining <= 0:
                raise TimeoutError("whole-run deadline exceeded")
            result = subprocess.run(command, cwd=root, capture_output=True,
                                    timeout=remaining, check=False)
            log.write_bytes(result.stdout + result.stderr)
            # Finding scanners use exit 1 too; a Python crash must remain ERROR.
            if (result.returncode not in codes
                    or b"Traceback (most recent call last):" in result.stderr
                    or (result.returncode != 0 and not result.stdout)):
                raise ValueError(f"scanner exit {result.returncode}: {command[0]}")
            output = result.stdout.decode("utf-8")
        found = normalize(rule, output)
        new, stale = ratchet(rule, found, known)
        status = "FAIL" if new else "PASS"
        if stale:
            with log.open("a", encoding="utf-8") as raw:
                raw.write("\nSTALE allowances (not a failure):\n")
                raw.write("".join(f"{entry}\n" for entry in sorted(stale)))
    except (OSError, ValueError, KeyError, IndexError, TypeError, subprocess.TimeoutExpired) as error:
        status = "ERROR"
        with log.open("a", encoding="utf-8") as raw:
            raw.write(f"\nERROR {error}\n")
            if isinstance(error, subprocess.TimeoutExpired):
                for output in (error.stdout, error.stderr):
                    if output:
                        raw.write(output.decode("utf-8", errors="replace"))
    write_entries(run_root / f"{rule}.found", found)
    if new:
        write_entries(run_root / f"{rule}.new", new)
    return status, len(found), len(new), len(stale)


def new_run(root, requested):
    output_root = root / "_ref/tmp"
    output_root.mkdir(parents=True, exist_ok=True)
    if requested is not None:
        path = Path(requested)
        if not path.is_absolute() or path.name in ("", ".", ".."):
            raise ValueError("explicit run root must be absolute with a new directory name")
        if path.exists() or path.is_symlink():
            raise ValueError(f"explicit run root must not already exist: {path}")
        parent = path.parent.resolve(strict=True)
        if not parent.is_relative_to(output_root.resolve()):
            raise ValueError(f"explicit run root must be under {output_root}: {path}")
        path = parent / path.name
        path.mkdir()
        return path
    while True:
        path = output_root / f"soma-source-{secrets.token_hex(4)}"
        try:
            path.mkdir()
            return path
        except FileExistsError:
            continue


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=SOURCE.parents[1])
    parser.add_argument("--run-root")
    parser.add_argument("--only", help="comma-separated rule names (default: all)")
    args = parser.parse_args()
    selected = args.only.split(",") if args.only is not None else list(RULES)
    if any(rule not in RULES for rule in selected) or len(set(selected)) != len(selected):
        parser.error("--only requires unique rule names from: " + ",".join(RULES))
    root = args.root.resolve()
    try:
        run_root = new_run(root, args.run_root)
    except (OSError, ValueError) as error:
        print(f"ERROR {error}", file=sys.stderr)
        return 2

    # All subprocesses start together: each has 60s, with a shared 115s deadline.
    deadline = time.monotonic() + 115
    with concurrent.futures.ThreadPoolExecutor(max_workers=len(selected)) as workers:
        futures = [workers.submit(check_rule, root, run_root, rule, deadline) for rule in selected]
        results = []
        for rule, future in zip(selected, futures):
            status, findings, new, stale = future.result()
            results.append(status)
            print(f"RULE {rule} {status} findings={findings} new={new} stale={stale}", flush=True)
    status = "ERROR" if "ERROR" in results else "FAIL" if "FAIL" in results else "PASS"
    failed = sum(result != "PASS" for result in results)
    print(f"RESULT {status} rules={len(results)} failed={failed} run_root={run_root}")
    return {"PASS": 0, "FAIL": 1, "ERROR": 2}[status]


if __name__ == "__main__":
    sys.exit(main())
