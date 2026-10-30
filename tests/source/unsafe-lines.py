#!/usr/bin/env python3
"""Split `rg unsafe <src>` lines into production keyword, test-module, lint-attribute, comment and other lines.

Usage: unsafe-lines.py [SRC_DIR ...] [--files N] [--test-tree DIR ...]
Test modules follow the census rule: a top-level `#[cfg(test)] [pub(..)] mod x {` up to the next line starting `}`.
A shared fixture file `test_support.rs` (declared `#[cfg(test)]` by its parent) is test code throughout, the same
exclusion `check.py` layer-deps uses, and so is every file under a `--test-tree` (a crate only tests reach,
`check.py`'s `TEST_ONLY_TREES`).
"""
import argparse
import collections
import os
import re

TEST_MOD_OPEN = re.compile(r"^(pub(\([^)]*\))?\s+)?mod\s+\w+\s*\{")
KEYWORD = re.compile(r"\bunsafe\b")
# A (byte) string literal: message text such as "has unsafe permissions" is not the keyword.
STRING = re.compile(r'"(?:[^"\\]|\\.)*"')


def kind(stripped, code):
    """Category of one line that contains `unsafe`; `code` names keyword lines (production or test)."""
    if stripped.startswith("//"):
        return "comment"
    if "unsafe_code" in stripped and stripped.startswith("#"):
        return "lint-attr"
    return code if KEYWORD.search(STRING.sub('""', stripped)) else "other"


def classify(path, test_trees=()):
    """Yields (category, line) for every line of `path` containing `unsafe`; files under `test_trees` are test code."""
    under_test_tree = any(os.path.commonpath([os.path.normpath(path), os.path.normpath(tree)]) == os.path.normpath(tree)
                          for tree in test_trees)
    fixture_file = os.path.basename(path) == "test_support.rs" or under_test_tree
    in_test = pending = False
    with open(path, encoding="utf-8", errors="replace") as source:
        for line in source:
            stripped = line.strip()
            if fixture_file:
                if "unsafe" in line:
                    yield kind(stripped, "test"), line
                continue
            if in_test:
                if line.startswith("}"):
                    in_test = False
                if "unsafe" in line:
                    yield kind(stripped, "test"), line
                continue
            if pending and TEST_MOD_OPEN.match(line):
                in_test, pending = True, False
                continue
            pending = stripped == "#[cfg(test)]" or (pending and stripped.startswith("#["))
            if "unsafe" in line:
                yield kind(stripped, "production"), line


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("roots", nargs="*", default=["src"])
    parser.add_argument("--files", type=int, default=0, help="list the N files with most lines per category")
    parser.add_argument("--test-tree", action="append", default=[], help="a directory whose files are test code")
    arguments = parser.parse_args()
    roots, top = arguments.roots, arguments.files
    totals = collections.Counter()
    by_file = {"production": collections.Counter(), "test": collections.Counter()}
    for root in roots:
        for directory, _, names in os.walk(root):
            for name in sorted(names):
                if not name.endswith(".rs"):
                    continue
                # Paths stay relative to the working directory (`src/…`, `crates/…`) so several trees never collide.
                path = os.path.join(directory, name)
                for category, _ in classify(path, arguments.test_tree):
                    totals[category] += 1
                    if category in by_file:
                        by_file[category][os.path.normpath(path)] += 1
    for category in ("production", "test", "lint-attr", "comment", "other"):
        print(f"{totals[category]:5d}  {category}")
    print(f"{sum(totals.values()):5d}  total (= rg unsafe {' '.join(roots)} | wc -l)")
    for category, counter in by_file.items():
        if top:
            print(f"--- {category} lines by file (top {top})")
            for relative, count in counter.most_common(top):
                print(f"{count:5d}  {relative}")


if __name__ == "__main__":
    main()
