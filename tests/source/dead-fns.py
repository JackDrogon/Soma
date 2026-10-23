#!/usr/bin/env python3
"""List production fns whose name appears only at their definition anywhere under src/.

The crate has `#![allow(dead_code)]`, so the compiler does not report functions a refactor leaves unused. Pass files
or directories to check (default: all of src). A name counts as used when it appears as a whole word anywhere in
src/ other than its own definition line; test-only code (after a file's first `#[cfg(test)]`) is not checked.
Read-only; prints `file:line name`.
"""
import pathlib
import re
import sys
import time

FN_RE = re.compile(r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:const\s+)?(?:unsafe\s+)?(?:extern\s+\"C\"\s+)?fn\s+([a-z_][a-z0-9_]*)")


def trace(stage, **fields):
    print(f"TRACE {time.strftime('%H:%M:%S')} stage={stage} " + " ".join(f"{k}={v}" for k, v in fields.items()),
          file=sys.stderr)


def main():
    targets = [pathlib.Path(arg) for arg in sys.argv[1:]] or [pathlib.Path("src")]
    files = sorted({path for target in targets for path in ([target] if target.is_file() else target.rglob("*.rs"))})
    trace("start", targets=len(targets), files=len(files))

    # References are counted across every target tree, so a crate's function used only from `src/` is not dead.
    counts = {}
    trees = [target for target in targets if target.is_dir()] or [pathlib.Path("src")]
    for path in (path for tree in trees for path in tree.rglob("*.rs")):
        for word in re.findall(r"\b[a-z_][a-z0-9_]*\b", path.read_text(encoding="utf-8", errors="replace")):
            counts[word] = counts.get(word, 0) + 1
    trace("indexed", words=len(counts))

    found = 0
    for path in files:
        lines = path.read_text(encoding="utf-8", errors="replace").splitlines()
        for number, line in enumerate(lines, 1):
            if line.startswith("#[cfg(test)]"):
                break
            match = FN_RE.match(line)
            if match and counts.get(match.group(1), 0) <= 1 and match.group(1) != "main":
                print(f"{path}:{number} {match.group(1)}")
                found += 1
    trace("done", candidates=found)


if __name__ == "__main__":
    main()
