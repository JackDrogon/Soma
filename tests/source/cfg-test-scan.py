#!/usr/bin/env python3
"""List `#[cfg(test)]` attributes in production code, classified by what they gate.

Usage: scan.py <tree-root>   → TSV on stdout: file, line, kind, gated line
kind: module (a `mod` item — test module or test-support module), item (a whole fn/impl/struct/const/use…),
inline (field, struct-literal field, match arm, statement, expression: test-only code inside an implementation).
Bodies of `#[cfg(test)] mod x { … }` and files declared by `#[cfg(test)] mod x;` are test code and are skipped.
Brace counting ignores strings/comments; good enough for a census, not for a parser.
"""
import pathlib
import re
import sys

ITEM = re.compile(r"^\s*(pub(\([^)]*\))?\s+)?(unsafe\s+)?(const\s+)?(async\s+)?"
                  r"(fn|impl|struct|enum|union|trait|type|const|static|use|macro_rules!|extern)\b")
MOD = re.compile(r"^\s*(pub(\([^)]*\))?\s+)?mod\s+(\w+)")
ATTR = re.compile(r"^\s*#\[")


def gated_line(lines, index):
    follow = index + 1
    while follow < len(lines) and ATTR.match(lines[follow]):
        follow += 1
    return follow


TREES = sys.argv[2:] or ["src"]


def rust_sources(root):
    """The source trees named after the root (check.py passes `SOURCE_TREES`)."""
    return sorted(path for tree in TREES for path in (root / tree).rglob("*.rs"))


def test_module_files(root):
    """Files that are whole test modules (`#[cfg(test)] mod name;`)."""
    files = set()
    for path in rust_sources(root):
        lines = path.read_text(encoding="utf-8", errors="replace").splitlines()
        for index, line in enumerate(lines):
            if not line.strip().startswith("#[cfg(test)]"):
                continue
            follow = gated_line(lines, index)
            match = MOD.match(lines[follow]) if follow < len(lines) else None
            if not match or not lines[follow].rstrip().endswith(";"):
                continue
            name = match.group(3)
            base = path.parent if path.name in ("mod.rs", "lib.rs") else path.with_suffix("")
            for candidate in (base / f"{name}.rs", base / name / "mod.rs"):
                files.add(candidate.resolve())
    return files


def scan(root):
    skip_files = test_module_files(root)
    for path in rust_sources(root):
        if path.resolve() in skip_files:
            continue
        lines = path.read_text(encoding="utf-8", errors="replace").splitlines()
        index = 0
        while index < len(lines):
            if not lines[index].strip().startswith("#[cfg(test)]"):
                index += 1
                continue
            follow = gated_line(lines, index)
            target = lines[follow] if follow < len(lines) else ""
            if MOD.match(target):
                kind = "module"
            elif ITEM.match(target):
                kind = "item"
            else:
                kind = "inline"
            print(f"{path.relative_to(root)}\t{index + 1}\t{kind}\t{target.strip()[:100]}")
            if kind == "module" and target.rstrip().endswith("{"):
                depth = 0
                index = follow
                while index < len(lines):
                    depth += lines[index].count("{") - lines[index].count("}")
                    index += 1
                    if depth <= 0:
                        break
                continue
            index = follow


scan(pathlib.Path(sys.argv[1]))
