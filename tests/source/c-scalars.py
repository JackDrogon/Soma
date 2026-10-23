#!/usr/bin/env python3
"""List C-shaped scalars in production Rust code.

Rules (src/AGENTS.md, plan principles 11 and 15): a 0/1 flag is a `bool`, a -1 sentinel is an `Option`, a set of bit
flags is a bitflags type, a closed set of values is an enum, and a fallible or yes/no function does not return an
integer status code.

Usage: c-scalars.py [ROOT_DIR]   (default: src)
Prints one `path:line: <kind> <key> #<n>` row per finding and exits 0. `<n>` numbers equal (kind, key) pairs within a
file, so a fixed site turns its row stale and a new one fails without line numbers in the key. Kinds:
  int-bool         integer field/parameter whose name says yes/no (`is_*`, `has_*`, `*_set`, `visible`, `hover`, …)
  int-flags        integer field/parameter named `flags` or `*_flags`
  int-enum         integer field/parameter named like a closed set (`*_status`, `mode`, `kind`, `tag`, `direction`, …)
  int-status       fn returning i32 whose every return value is the literal -1, 0 or 1
  sentinel-return  fn returning i32 that returns the literal -1 next to computed values
  sentinel         comparison, assignment or match arm with the literal -1
Heuristic for rustfmt layout; production text only (each file is cut at its first `#[cfg(test)]` module).
"""

import collections
import pathlib
import re
import sys

TEST_MODULE = re.compile(r"\n#\[cfg\(test\)\]\s*\n\s*(?:pub(?:\([^)]*\))?\s+)?mod ")
INTEGER = r"(?:i8|i16|i32|i64|isize|u8|u16|u32|u64|usize|c_int|c_uint)"
DECLARATION = re.compile(r"\b([a-z_][a-z_0-9]*)\s*:\s*(?:Cell<)?" + INTEGER + r"\b(?!\s*::)")
LOCAL = re.compile(r"\blet\s+(?:mut\s+)?\(?$")
BOOL_NAME = re.compile(
    r"^(?:is|has|was|should|can|did|needs|wants)_"
    r"|(?:^|_)(?:set|visible|hover|hovered|enabled|disabled|found|changed|dirty|ready|exists|valid|wrapped)$"
    r"|regex$"
)
FLAGS_NAME = re.compile(r"(?:^|_)flags$")
ENUM_NAME = re.compile(r"(?:^|_)(?:status|mode|kind|type|tag|state|direction|which|align)$")
FN_START = re.compile(r"^(\s*)(?:pub(?:\([^)]*\))?\s+)?(?:const\s+)?(?:unsafe\s+)?fn\s+([a-z_][a-z_0-9]*)")
LITERAL = re.compile(r"-?\d+")
RETURN = re.compile(r"\breturn\s+([^;]+);")
BARE_LITERAL = re.compile(r"^\s*(-?\d+),?\s*$")
ARM_LITERAL = re.compile(r"=>\s*(-?\d+),?\s*$")
SENTINEL = re.compile(r"[!=]=\s*-1\b(?![.\d])|(?<![=!<>])=\s*-1\b(?![.\d])|(?<![\w)\]])-1\s*=>")


def production_lines(path):
    text = path.read_text(encoding="utf-8")
    return TEST_MODULE.split(text, maxsplit=1)[0].split("\n")


def declaration_findings(lines):
    for number, line in enumerate(lines, 1):
        if line.lstrip().startswith("//"):
            continue
        for match in DECLARATION.finditer(line):
            if LOCAL.search(line[: match.start()]):
                continue
            name = match[1]
            if BOOL_NAME.search(name):
                yield number, "int-bool", name
            elif FLAGS_NAME.search(name):
                yield number, "int-flags", name
            elif ENUM_NAME.search(name):
                yield number, "int-enum", name


def function_bodies(lines):
    """Yield (line number, name, signature, body lines) for every fn with a body."""
    index = 0
    while index < len(lines):
        match = FN_START.match(lines[index])
        if not match:
            index += 1
            continue
        indent, name, start = match[1], match[2], index
        signature = []
        while index < len(lines):
            signature.append(lines[index])
            stripped = lines[index].rstrip()
            if stripped.endswith("{") or stripped.endswith(";"):
                break
            index += 1
        if not signature[-1].rstrip().endswith("{"):
            index += 1
            continue
        if signature[-1].rstrip().endswith("{ }") or signature[-1].rstrip().endswith("}"):
            index += 1
            continue
        body_start = index + 1
        end = body_start
        while end < len(lines) and lines[end] != f"{indent}}}":
            end += 1
        yield start + 1, name, " ".join(part.strip() for part in signature), lines[body_start:end]
        index = end + 1


def return_findings(lines):
    for number, name, signature, body in function_bodies(lines):
        if not re.search(r"\)\s*->\s*(?:i32|c_int)\s*(?:where\b.*)?\{$", signature):
            continue
        literals, computed = set(), 0
        for line in body:
            code = line.split("//", 1)[0]
            for value in RETURN.findall(code):
                if LITERAL.fullmatch(value.strip()):
                    literals.add(int(value))
                else:
                    computed += 1
            literal = BARE_LITERAL.match(code) or ARM_LITERAL.search(code)
            if literal:
                literals.add(int(literal[1]))
        tail = next((line.strip() for line in reversed(body)
                     if line.strip() and not line.strip().startswith("//")), "")
        if tail and not LITERAL.fullmatch(tail) and not tail.endswith(("}", ";", ",")):
            computed += 1
        if literals and literals <= {-1, 0, 1} and computed == 0:
            yield number, "int-status", name
        elif -1 in literals:
            yield number, "sentinel-return", name


def sentinel_findings(lines):
    for number, line in enumerate(lines, 1):
        code = line.split("//", 1)[0]
        if SENTINEL.search(code):
            yield number, "sentinel", " ".join(code.split())


def main():
    roots = [pathlib.Path(argument) for argument in sys.argv[1:]] or [pathlib.Path("src")]
    for path in sorted(path for root in roots for path in root.rglob("*.rs")):
        lines = production_lines(path)
        findings = sorted([*declaration_findings(lines), *return_findings(lines), *sentinel_findings(lines)])
        ordinals = collections.Counter()
        for number, kind, key in findings:
            ordinals[(kind, key)] += 1
            print(f"{path}:{number}: {kind} {key} #{ordinals[(kind, key)]}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
