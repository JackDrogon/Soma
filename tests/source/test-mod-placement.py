#!/usr/bin/env python3
"""List Rust files whose top-level `#[cfg(test)]` modules are not at the end of the file.

Rule: production items first; test-only modules (`test_support`, fixtures, ...) after them; `mod tests` last.
Relies on rustfmt layout: a top-level module opens at column 0 and closes with a `}` at column 0.
Output: one line per violation, `path:line: <reason>`; exit 1 when any is found.
"""
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
OPEN = re.compile(r"^(pub(\([a-z]+\))? )?mod (\w+) \{\s*$")


def trace(message):
    print(f"TRACE {message}", file=sys.stderr)


def modules(lines):
    """Top-level `#[cfg(test)]` module spans: (name, attr_line, open_line, close_line), 0-based."""
    found = []
    index = 0
    while index < len(lines):
        if lines[index].strip() == "#[cfg(test)]" and not lines[index].startswith(" "):
            # Other attributes (`#[allow(..)]`) may sit between `#[cfg(test)]` and the module line.
            opening = index + 1
            while opening < len(lines) and lines[opening].startswith("#["):
                opening += 1
            match = OPEN.match(lines[opening]) if opening < len(lines) else None
            if match:
                close = next((j for j in range(opening + 1, len(lines)) if lines[j] == "}"), None)
                if close is None:
                    trace(f"unclosed module at line {opening + 1}")
                    break
                found.append((match.group(3), index, opening, close))
                index = close + 1
                continue
        index += 1
    return found


def is_code(line):
    stripped = line.strip()
    return bool(stripped) and not stripped.startswith("//")


def check(path):
    lines = path.read_text(errors="replace").splitlines()
    spans = modules(lines)
    problems = []
    for position, (name, attr, _, close) in enumerate(spans):
        following = spans[position + 1:]
        # Production code may not follow any test module.
        test_lines = {line for _, a, _, c in following for line in range(a, c + 1)}
        for line in range(close + 1, len(lines)):
            if line not in test_lines and is_code(lines[line]):
                problems.append(f"{path.relative_to(ROOT)}:{attr + 1}: `mod {name}` followed by production code "
                                f"(line {line + 1})")
                break
        if name == "tests" and following:
            problems.append(f"{path.relative_to(ROOT)}:{attr + 1}: `mod tests` is not the last test module "
                            f"(`mod {following[0][0]}` follows)")
    return problems


def main():
    roots = [ROOT / arg for arg in sys.argv[1:]] or [ROOT / "src"]
    files = [p for root in roots for p in ([root] if root.is_file() else sorted(root.rglob("*.rs")))]
    trace(f"files={len(files)}")
    problems = [problem for path in files for problem in check(path)]
    for problem in problems:
        print(problem)
    trace(f"violations={len(problems)}")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
