#!/usr/bin/env python3
"""Read-only check for test back doors into production types (brief hard rule 3, beyond `cfg(test)` placement).

Usage: test-backdoor-scan.py [SRC_DIR | FILE ...]
Reports two kinds of finding, one per line (`path:line: kind: detail`), then a TRACE summary; exit 1 when any:
  impl     an inherent `impl Type { … }` inside a `#[cfg(test)]` module for a type that module does not define
           (test-only methods or constructors on production types); trait impls are not reported.
  private  a shared fixture that names a private field of a struct defined in the same file (reading or writing
           private state): any line of a `test_support`/`fixture(s)` module, and any line inside a `pub`/`pub(…)` fn
           anywhere in a `#[cfg(test)]` module (exported helpers such as `tests::message::MessageLog`).
           Same-file tests and non-`pub` local helpers may read private fields.
Heuristic (line based, brace counting), meant as a gate signal, not a parser.
"""
import os
import re
import sys

TEST_ATTR = re.compile(r"^\s*#\[cfg\(test\)\]\s*$")
MODULE = re.compile(r"^\s*(pub(\([^)]*\))?\s+)?mod\s+(\w+)\s*\{")
FUNCTION = re.compile(r"^\s*(pub(\([^)]*\))?\s+)?(const\s+)?(unsafe\s+)?fn\s+\w+")
LOCAL_TYPE = re.compile(r"^\s*(pub(\([^)]*\))?\s+)?(struct|enum|type|trait|union)\s+(\w+)")
INHERENT_IMPL = re.compile(r"^\s*impl(<[^>]*>)?\s+((\w+::)*)([A-Z]\w*)(<[^>]*>)?\s*\{")
STRUCT_OPEN = re.compile(r"^(pub(\([^)]*\))?\s+)?struct\s+\w+.*\{\s*$")
PRIVATE_FIELD = re.compile(r"^\s{4}(?!pub)(\w+)\s*:\s*[^,]+,?\s*$")
FIXTURE_MODULES = ("test_support", "fixture", "fixtures")


def module_block(lines, start):
    """Lines of the module opening at `start`, by brace depth."""
    depth = 0
    index = start
    while index < len(lines):
        depth += lines[index].count("{") - lines[index].count("}")
        index += 1
        if depth <= 0:
            break
    return range(start, index)


def private_fields(lines):
    fields = set()
    inside = False
    for line in lines:
        if STRUCT_OPEN.match(line):
            inside = True
            continue
        if inside and line.startswith("}"):
            inside = False
            continue
        if inside:
            match = PRIVATE_FIELD.match(line)
            if match:
                fields.add(match.group(1))
    return fields


def scan(path):
    lines = open(path, encoding="utf-8").read().split("\n")
    fields = private_fields(lines)
    index = 0
    while index < len(lines):
        if not TEST_ATTR.match(lines[index]):
            index += 1
            continue
        follow = index + 1
        while follow < len(lines) and lines[follow].strip().startswith("#["):
            follow += 1
        match = MODULE.match(lines[follow]) if follow < len(lines) else None
        if not match:
            index = follow
            continue
        block = module_block(lines, follow)
        local = {m.group(4) for m in (LOCAL_TYPE.match(lines[i]) for i in block) if m}
        for line_index in block:
            impl = INHERENT_IMPL.match(lines[line_index])
            if impl and impl.group(4) not in local:
                yield line_index + 1, "impl", f"mod {match.group(3)}: impl {impl.group(2)}{impl.group(4)}"
        if fields:
            # A fixture module is shared as a whole; elsewhere the `pub` fns are the shared surface.
            whole = match.group(3) in FIXTURE_MODULES
            yield from private_accesses(lines, block, fields, match.group(3), pub_fns_only=not whole)
        index = block.stop


def private_accesses(lines, block, fields, module, pub_fns_only):
    """Private-field uses in a fixture block; with `pub_fns_only`, only inside its `pub` fns (the shared surface)."""
    depth = 0
    open_fns = []  # [is_pub, depth at the signature, body opened]
    for line_index in block:
        line = lines[line_index]
        signature = FUNCTION.match(line)
        if signature:
            open_fns.append([bool(signature.group(1)), depth, False])
        text = line.strip()
        shared = not pub_fns_only or any(entry[0] for entry in open_fns)
        if shared and not text.startswith("//"):
            for access in re.finditer(r"\.(\w+)\b(?!\s*[(:!])", text):
                if access.group(1) in fields:
                    yield line_index + 1, "private", f"mod {module}: .{access.group(1)} | {text[:90]}"
                    break
        depth += line.count("{") - line.count("}")
        for entry in open_fns:
            if depth > entry[1]:
                entry[2] = True
        # A fn ends when its body has opened and the depth is back at its signature's level;
        # a bodiless signature (trait item) ends at its `;`.
        while open_fns and open_fns[-1][2] and depth <= open_fns[-1][1]:
            open_fns.pop()
        if open_fns and not open_fns[-1][2] and text.endswith(";"):
            open_fns.pop()


def rust_files(arguments):
    for argument in arguments:
        if os.path.isfile(argument):
            yield argument
            continue
        for directory, _, names in os.walk(argument):
            for name in sorted(names):
                if name.endswith(".rs"):
                    yield os.path.join(directory, name)


def main():
    files = findings = 0
    for path in rust_files(sys.argv[1:] or ["src"]):
        files += 1
        for number, kind, detail in scan(path):
            findings += 1
            print(f"{path}:{number}: {kind}: {detail}")
    print(f"TRACE stage=done files={files} findings={findings}", file=sys.stderr)
    return 1 if findings else 0


if __name__ == "__main__":
    sys.exit(main())
