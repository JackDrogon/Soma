#!/usr/bin/env python3
"""List constants defined under the same name in more than one production file.

C2Rust copied every C `#define` into each translation unit that used it, so one fact (a flag bit, a mode value, a
limit) ended up with one `const` per file, sometimes with different types. One concept needs one definition
(AGENTS.md DRY rule); homonyms that name different concepts are allowlisted with a reason.

Usage: dup-consts.py [ROOT_DIR]   (default: src)
Prints `path:line: NAME` for every definition of a name defined in two or more files, and exits 0.
Production text only (each file is cut at its first `#[cfg(test)]` module). Only module-level consts (column 0) count:
associated consts such as `Self::NONE` belong to their type and do not collide.
"""

import collections
import pathlib
import re
import sys

TEST_MODULE = re.compile(r"\n#\[cfg\(test\)\]\s*\n\s*(?:pub(?:\([^)]*\))?\s+)?mod ")
CONST = re.compile(r"^(?:pub(?:\([^)]*\))?\s+)?const\s+([A-Z][A-Z0-9_]*)\s*:", re.M)


def main():
    roots = [pathlib.Path(argument) for argument in sys.argv[1:]] or [pathlib.Path("src")]
    definitions = collections.defaultdict(list)
    for path in sorted(path for root in roots for path in root.rglob("*.rs")):
        text = TEST_MODULE.split(path.read_text(encoding="utf-8"), maxsplit=1)[0]
        for match in CONST.finditer(text):
            line = text.count("\n", 0, match.start()) + 1
            definitions[match[1]].append((path, line))
    rows = []
    for name, places in definitions.items():
        if len({path for path, _ in places}) > 1:
            rows.extend((str(path), line, name) for path, line in places)
    for path, line, name in sorted(rows):
        print(f"{path}:{line}: {name}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
