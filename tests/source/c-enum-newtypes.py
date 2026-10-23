#!/usr/bin/env python3
"""List integer newtypes that expose a C enum through a public field.

C2Rust turned each C `enum` into `struct Kind(pub u32)` plus `const KIND_VALUE: Self = Self(n)` per enumerator, so any
code can build an out-of-set value or read the raw number. A Rust newtype keeps the field private: values come from the
associated constants, and the number crosses only at a boundary (`From`/`TryFrom`, a named method). Remaining public
fields are allowlisted with a reason (e.g. generated parser tables).

Usage: c-enum-newtypes.py [ROOT_DIR]   (default: src)
Prints `path:line: Type` for every tuple struct with a `pub` field over one integer type that has two or more
associated constants of the form `const NAME: Self = Self(…)` in the same file, and exits 0. Production text only
(each file is cut at its first `#[cfg(test)]` module).
"""

import pathlib
import re
import sys

TEST_MODULE = re.compile(r"\n#\[cfg\(test\)\]\s*\n\s*(?:pub(?:\([^)]*\))?\s+)?mod ")
NEWTYPE = re.compile(
    r"^\s*(?:pub(?:\([^)]*\))?\s+)?struct\s+([A-Z][A-Za-z0-9]*)\s*\(\s*pub(?:\([^)]*\))?\s+"
    r"(?:i8|i16|i32|i64|u8|u16|u32|u64|usize|isize)\s*\)\s*;",
    re.M,
)
ASSOCIATED = r"\bconst\s+[A-Z][A-Z0-9_]*\s*:\s*(?:Self|{name})\s*=\s*(?:Self|{name})\s*\("


def findings(path, text):
    """Yield (line, type name) for each public-field integer newtype holding at least two enumerator constants."""
    text = TEST_MODULE.split(text, maxsplit=1)[0]
    for match in NEWTYPE.finditer(text):
        name = match[1]
        if len(re.findall(ASSOCIATED.format(name=name), text)) >= 2:
            yield text.count("\n", 0, match.start(1)) + 1, name


def main():
    roots = [pathlib.Path(argument) for argument in sys.argv[1:]] or [pathlib.Path("src")]
    for path in sorted(path for root in roots for path in root.rglob("*.rs")):
        for line, name in findings(path, path.read_text(encoding="utf-8")):
            print(f"{path}:{line}: {name}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
