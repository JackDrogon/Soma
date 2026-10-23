#!/usr/bin/env python3
"""Read-only census of free functions whose name carries the prefix of their first parameter's type (B12.T4).

Usage: prefixed-free-fns.py [SRC_DIR]
Matches top-level `fn` items (multi-line signatures included) outside `mod tests` and outside shared test fixtures
(`test_support.rs`, the same exclusion `check.py` layer-deps uses). A function counts when its name
starts with the snake_case type name or with the C prefix tmux used for that type (table below). The root
(`CoreState`) is skipped: root-first orchestration stays free by methods.md row 4.
Output TSV: path, line, name, type, visibility, callers outside the defining file, kind
  kind = callback (format_cb_* / cmd_*_exec) | private (not pub, only same-file callers) | cross (pub(…) or used elsewhere)
"""
import os
import re
import subprocess
import sys

C_PREFIX = {
    "ScreenWriter": ["screen_write"], "Tty": ["tty"], "Grid": ["grid"], "Screen": ["screen"],
    "Window": ["window"], "Pane": ["window_pane", "pane"], "Session": ["session"], "Client": ["client", "server_client"],
    "Utf8Char": ["utf8"], "Cell": ["grid_cell"], "Colour": ["colour"], "Style": ["style"], "LayoutTree": ["layout"],
    "OptionStore": ["options"], "Environment": ["environ"], "TermCaps": ["tty_term"], "InputParser": ["input"],
    "ModeCtx": ["window_mode"], "Args": ["args"], "Command": ["cmd"], "FormatTree": ["format"], "KeyTable": ["key_bindings"],
    "WinLink": ["winlink"], "Menu": ["menu"], "TtyCommandContext": ["tty"], "TtyCommand": ["tty"],
}
SIGNATURE = re.compile(
    r"^(?P<vis>pub(\([^)]*\))?\s+)?(const\s+)?(unsafe\s+)?fn\s+(?P<name>\w+)\s*(<[^>{]*>)?\s*\(\s*"
    r"(mut\s+)?\w+\s*:\s*&?\s*(mut\s+)?('\w+\s+)?(?P<type>[A-Z]\w*)",
    re.M,
)
TEST_MODULE = re.compile(r"^(pub(\([^)]*\))?\s+)?mod tests\b", re.M)


def snake(name):
    return re.sub(r"(?<!^)(?=[A-Z])", "_", name).lower()


def callers_elsewhere(roots, name, path):
    # Only Rust sources are callers; an AGENTS.md map row naming the function must not count.
    result = subprocess.run(
        ["rg", "-l", "-g", "*.rs", r"\b" + name + r"\b", *roots], capture_output=True, text=True, timeout=60
    )
    return sorted(p for p in result.stdout.split() if p != path)


def main():
    roots = sys.argv[1:] or ["src"]
    rows = []
    for directory, _, names in (entry for root in roots for entry in os.walk(root)):
        for file_name in sorted(names):
            if not file_name.endswith(".rs") or file_name == "test_support.rs":
                continue
            path = os.path.join(directory, file_name)
            text = open(path, encoding="utf-8").read()
            test = TEST_MODULE.search(text)
            production = text[: test.start()] if test else text
            for match in SIGNATURE.finditer(production):
                name, type_name = match.group("name"), match.group("type")
                if type_name == "CoreState":
                    continue
                prefixes = {snake(type_name), *C_PREFIX.get(type_name, [])}
                if not any(name == prefix or name.startswith(prefix + "_") for prefix in prefixes):
                    continue
                line = production.count("\n", 0, match.start()) + 1
                visibility = (match.group("vis") or "").strip() or "private"
                elsewhere = callers_elsewhere(roots, name, path)
                if name.startswith("format_cb_") or (name.startswith("cmd_") and name.endswith("_exec")):
                    kind = "callback"
                elif visibility == "private" and not elsewhere:
                    kind = "private"
                else:
                    kind = "cross"
                rows.append((path, line, name, type_name, visibility, len(elsewhere), kind))
    for row in sorted(rows):
        print("\t".join(str(field) for field in row))
    counts = {}
    for row in rows:
        counts[row[6]] = counts.get(row[6], 0) + 1
    print("TRACE stage=done " + " ".join(f"{kind}={count}" for kind, count in sorted(counts.items())), file=sys.stderr)


if __name__ == "__main__":
    main()
