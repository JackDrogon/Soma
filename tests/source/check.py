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
    "error-deps", "stringly-errors", "layer-deps", "foreign-impl", "impl-placement",
    "inline-unit-tests", "bare-std-result", "single-mod-dir", "doc-gap", "fn-complexity",
    "port-shape", "crate-manifest", "field-privacy",
)
# Entries must match a row in the design boundary-port table, reviewed by the lead (decision 003).
BOUNDARY_PORTS = {
    "ScreenOutput": "write-screen output to the terminal boundary; hot path",
    "PanePresentationQuery": "mid-parse presentation facts and client terminal requests; replies must read live state in order",
    "PanePresentationAccess": "format expansion reads live ui-owned pane presentation at lazy callback points; format is below ui",
}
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
# The shared error module and its children belong to the future bottom crate: they may name only std,
# bstr, xerror and their own `crate::kernel::error` subtree; domain values are converted to field data by the caller.
ERROR_DEPS_ROOT_FILE = "src/kernel/error.rs"
ERROR_DEPS_DIR = "src/kernel/error"
ERROR_DEPS_USE_ROOTS = {"std", "core", "alloc", "bstr", "xerror", "crate", "super", "self"}
ERROR_DEPS_CRATE_PATHS = ("kernel::error",)
CRATE_PATH = re.compile(r"\bcrate::(\{|(?:\w+::)*\w+)")
USE_ROOT = re.compile(r"^\s*(?:pub(?:\([^)]*\))?\s+)?use\s+(?:::)?(\w+)")
# A failure is a `crate::kernel::error::Error` kind (or a named local type), never text or `()`. Tests may use text.
STRINGLY_ERROR = re.compile(
    r"Result<[^;{]*,\s*(BString|String|Vec<u8>|\(\)|&(?:'static\s+)?(?:str|BStr|\[u8\]))\s*>"
)
BARE_RESULT = re.compile(r"(?<!\w)Result\s*<")
GENERIC_DELIMITER = re.compile(r"->|=>|[<>()\[\]{},]")
USE_DECLARATION = re.compile(r"(?<![\w#])use\b\s*([^;]+);")
TEST_MOD_OPEN = re.compile(r"^(pub(\([^)]*\))?\s+)?mod\s+\w+\s*\{")

# Target ownership from plans/ddd-architecture.md §3.1 and §7: every top-level `src/` directory is one context
# (and one crate), and the binary root and the unit-test crate root belong to app. `.rs` entries are exact files,
# trailing `/` entries are directories.
CONTEXT_PREFIXES = tuple(sorted((
    ("src/unit.rs", "app"), ("src/main.rs", "app"),
    *((f"src/{context}/", context) for context in (
        "app", "command", "config", "control", "events", "format", "tmux_transport", "mux",
        "platform", "process", "runtime", "ui", "kernel", "buffer", "emulator", "server", "client", "tty", "text",
        "language", "parser", "queue", "connection",
    )),
), key=lambda entry: len(entry[0]), reverse=True))

# Allowed edges from plans/ddd-architecture.md §3.2, not inferred from existing imports. The tmux protocol transport is
# not shared infrastructure: only the endpoints reach it (docs/tmux-ipc-design.md §1), so it is granted edge by edge.
INFRASTRUCTURE = {"platform", "runtime", "process"}
DOMAIN = {"mux", "emulator", "config", "buffer"}
APPLICATION_BASE = DOMAIN | INFRASTRUCTURE | {"kernel"}
ALLOWED_DEPS = {
    "text": set(),
    "kernel": set(),
    "platform": {"kernel"},
    "runtime": {"kernel", "platform"},
    "tmux_transport": {"kernel", "platform", "runtime"},
    "process": {"kernel", "platform", "runtime"},
    # Command language and queue storage (design/context/queue.md §0 rulings 1-2, §2.1): low layers without exec.
    "language": {"kernel", "platform"},
    "parser": {"kernel", "platform", "language"},
    "queue": {"language", "kernel", "platform"},
    # Option reads return compiled command values (`mux/options/option_view.rs`); language sits below mux.
    "mux": INFRASTRUCTURE | {"kernel", "emulator", "config", "queue", "language"},
    "emulator": INFRASTRUCTURE | {"kernel", "buffer"},
    "config": INFRASTRUCTURE | {"kernel", "language", "parser"},
    "buffer": INFRASTRUCTURE | {"kernel"},
    "command": APPLICATION_BASE | {"server", "client", "ui", "tty", "control", "events", "format", "language", "parser", "queue"},
    # ui.md §0 item 18 (D1b): client view state lives in the ui companion store, so client no longer reaches ui
    # and ui may read client data (approved final matrix, design/target.md §2).
    # M-APP MACLI-1 (design/context/app.md §0 item 6): control state lives in control::ControlStore and the identify
    # control start / notification payload moved to server, so client no longer reaches control or events (cycle removed).
    "client": APPLICATION_BASE | {"tty", "queue", "tmux_transport"},
    # Decision 005: _ref/progress/ddd-architecture/design/decision/005-dependency-matrix-acyclic.md.
    # server -> control is part of the approved final matrix (design/target.md §2); monitor reports use it first.
    # language sits below queue in the same topology; server reports name the failing command (C cmdq_error).
    "server": APPLICATION_BASE | {"client", "ui", "events", "format", "tty", "queue", "control", "language",
               "tmux_transport"},
    "ui": APPLICATION_BASE | {"client", "tty", "format", "events", "language", "parser", "queue"},
    "tty": APPLICATION_BASE,
    "control": APPLICATION_BASE | {"client", "events", "format", "queue"},
    "format": APPLICATION_BASE | {"client", "queue"},
    # M-APP MA-1 (design/context/app.md §0 item 3, 订正 3): events reads client storage directly (key validation, current-item rule,
    # models+clients joint borrow) instead of through the root; client < events in the approved topology (design/target.md §2).
    "events": APPLICATION_BASE | {"client", "format", "language", "parser", "queue"},
    # docs/client-server-protocol-design.md §4, §11 item 5: the per-connection protocol dispatch sits above command and
    # calls the client, server, control and command operations directly; it is a tmux protocol endpoint.
    "connection": APPLICATION_BASE | {"command", "server", "client", "control", "events", "tmux_transport"},
}
# Pure text tools are available to every other context, without granting text any internal dependency.
for context, targets in ALLOWED_DEPS.items():
    if context != "text":
        ALLOWED_DEPS[context] = targets | {"text"}
ALLOWED_DEPS["app"] = set(ALLOWED_DEPS)

# docs/tmux-ipc-design.md §1, §6: only the tmux transport and the two ends may depend on and name the tmux private
# protocol.
TMUX_IPC_USERS = {"tmux_transport", "client", "server", "app", "connection"}
# Within app only the process roles and the driver are endpoints; its other files compose or provide fixtures.
ENDPOINT_APP_FILES = ("src/app/driver.rs", "src/app/role/")
# Workspace members outside the context matrix: the tmux protocol crate (no dependencies at all) and the two crates
# that compile the whole tree (the binary package and the unit-test crate), which may use every context.
PROTOCOL_PACKAGE = "soma-tmux-ipc"
WHOLE_TREE_PACKAGES = {"soma", "soma-unit"}

# These lexical scans are not Rust name resolution: aliases/reexports and macro expansion are not followed.
RUST_NON_CODE = re.compile(
    r'//[^\n]*|/\*|(?:br|cr|r)(?P<hashes>\#*)"|(?:b|c)?"(?:\\[\s\S]|[^"\\])*"'
    r"|b?'(?:\\(?:u\{[^}]*\}|x[0-9a-fA-F]{2}|[^\n])|[^'\\\n])'"
)
TEST_MODULE = re.compile(
    r"#\s*\[\s*cfg\s*\(\s*test\s*\)\s*\]\s*(?:#\s*\[[^\]]*\]\s*)*"
    r"(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*([;{])"
)
INCLUDE_MACRO = re.compile(r"\binclude\s*!\s*([([{])")
REFERENCE_ROOT = re.compile(r"\bcrate\s*::")
REFERENCE_TOKEN = re.compile(r"\s*((?:r#)?[A-Za-z_]\w*|::|[{},*])")
TYPE_DEFINITION = re.compile(r"\b(?:struct|enum|union|type)\s+([A-Za-z_]\w*)")
TRAIT_DEFINITION = re.compile(r"\btrait\s+([A-Za-z_]\w*)")
TRAIT_BLOCK = re.compile(r"\btrait\s+([A-Za-z_]\w*)[^{};]*\{")
ATTRIBUTE_OPEN = re.compile(r"#\s*!?\s*\[")
ITEM_DECLARATION = re.compile(
    r"^[ \t]*(?P<vis>pub(?:\s*\([^)]*\))?\s+)?(?:(?:const|async|unsafe|extern|default)\s+)*"
    r"(?P<kind>fn|struct|enum|union|trait|type)\s+(?P<name>[A-Za-z_]\w*)",
    re.MULTILINE,
)
# Sizes count code lines only (comments and blank lines excluded) on rustfmt-formatted sources, so run
# `just fmt` first. A function up to TRIVIAL_FN_LINES code lines is an accessor; past LONG_FN_LINES lines
# or at DEEP_FN_DEPTH brace levels inside its body it needs a reviewed size allowance (2026-10-16 baseline).
TRIVIAL_FN_LINES, LONG_FN_LINES, DEEP_FN_DEPTH = 5, 80, 5
IMPL_HEADER = re.compile(r"\bimpl\b([^{};]*)\{")
NOMINAL_PATH = re.compile(r"(?:::)?\w+(?:\s*::\s*\w+)*")
EXPORTED_MACRO = re.compile(
    r"#\s*\[\s*macro_export\s*\]\s*(?:#\s*\[[^\]]*\]\s*)*macro_rules!\s*(\w+)"
)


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


def complexity_limits(entries):
    """Parse `file<TAB>fn Owner::name<TAB>loc<TAB>depth` rows keyed by function identity."""
    limits = {}
    for entry in entries:
        path, name, loc, depth = entry.split("\t")
        key = (path, name)
        if key in limits:
            raise ValueError(f"duplicate complexity entry: {entry}")
        limits[key] = (int(loc), int(depth))
    return limits


def ratchet(rule, found, known):
    """Return new findings and stale allowances; only new findings fail."""
    if rule == "fn-complexity":
        # Recorded functions may shrink but never grow; any unrecorded oversized function is new.
        current, allowed = complexity_limits(found), complexity_limits(known)
        new = {f"{path}\t{name}\t{loc}\t{depth}"
               for (path, name), (loc, depth) in current.items()
               if (path, name) not in allowed
               or loc > allowed[(path, name)][0] or depth > allowed[(path, name)][1]}
        stale = {f"{path}\t{name}\t{loc}\t{depth}"
                 for (path, name), (loc, depth) in allowed.items()
                 if current.get((path, name), (0, 0)) != (loc, depth)}
        return new, stale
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
        elif rule == "single-mod-dir":
            if not re.fullmatch(r"[^\t]+\tsingle-mod", line):
                raise ValueError(f"invalid scanner finding: {line}")
            found.add(line)
        elif rule == "field-privacy":
            if not re.fullmatch(r"src/[^\t]+\.rs\t[A-Z]\w*\t(?:field-not-private|pod-field-not-pub)", line):
                raise ValueError(f"invalid scanner finding: {line}")
            found.add(line)
        elif rule == "crate-manifest":
            if not re.fullmatch(r"\w+\t(?:manifest-edge|import-mismatch)\t\w+", line):
                raise ValueError(f"invalid scanner finding: {line}")
            found.add(line)
        elif rule == "port-shape":
            if not re.fullmatch(
                r"(?:root-impl|root-conversion|forward-impl|single-method-port|borrow-dyn)\tsrc/[^\t]+\.rs\t[^\t]+", line
            ):
                raise ValueError(f"invalid scanner finding: {line}")
            found.add(line)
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


def scan_single_mod_dir(root, deadline):
    """Single-concept modules use a file; top-level context directories are exempt."""
    source = root / "src"
    rows = []
    for path in sorted(source.rglob("mod.rs")):
        if time.monotonic() >= deadline:
            raise TimeoutError("single-mod-dir scanner deadline exceeded")
        directory = path.parent
        if not path.is_file() or directory == source or directory.parent == source:
            continue
        if any(entry.is_dir() or (entry != path and entry.suffix == ".rs" and entry.is_file())
               for entry in directory.iterdir()):
            continue
        rows.append(f"{directory.relative_to(root).as_posix()}\tsingle-mod")
    return "\n".join(rows) + ("\n" if rows else "")


def scan_field_privacy(root, deadline):
    """Struct fields are private except on reviewed plain-data structs, whose fields are all plain `pub`.

    `tests/source/pod-structs.txt` lists the plain-data structs (file, struct, reason code), reviewed by the lead
    (plans/field-encapsulation.md). Covers production and test code alike. Findings:
    `<file>\t<Struct>\tfield-not-private` (a non-listed struct has a `pub`/`pub(..)` field) and
    `<file>\t<Struct>\tpod-field-not-pub` (a listed struct has a field that is not plain `pub`).
    A listed struct that no longer exists in its file raises (ERROR), so the list cannot go stale silently.
    """
    pod = set()
    for line in (SOURCE / "pod-structs.txt").read_text(encoding="utf-8").splitlines():
        if line.strip() and not line.startswith("#"):
            name, struct, _reason = line.split("\t")
            pod.add((name, struct))
    rows, seen = [], set()
    for path in sorted((root / "src").rglob("*.rs")):
        if time.monotonic() >= deadline:
            raise TimeoutError("field-privacy scanner deadline exceeded")
        name = path.relative_to(root).as_posix()
        code = mask_rust_non_code(path.read_text(encoding="utf-8"))
        for match in STRUCT_HEADER.finditer(code):
            struct, opener = match[1], match[2]
            if opener == ";":
                continue
            seen.add((name, struct))
            end = delimited_end(code, match.end() - 1, f"struct {struct} in {name}")
            visibilities = struct_field_visibilities(code[match.end() : end - 1], opener)
            if (name, struct) in pod:
                if any(vis != "pub" for vis in visibilities):
                    rows.append(f"{name}\t{struct}\tpod-field-not-pub")
            elif any(visibilities):
                rows.append(f"{name}\t{struct}\tfield-not-private")
    missing = sorted(pod - seen)
    if missing:
        raise ValueError(f"pod-structs.txt names structs not found: {missing}")
    return "\n".join(rows) + ("\n" if rows else "")


STRUCT_HEADER = re.compile(r"\bstruct\s+([A-Z]\w*)\s*(?:<[^{;(]*?>)?\s*(?:where[^{;(]*)?([{(;])")


def struct_field_visibilities(body, opener):
    """Per field: '' (private), 'pub', or the restricted form normalized to 'pub(..)'."""
    # Restricted visibilities become one token, then nested brackets are flattened so commas split fields only.
    flat = re.sub(r"pub\s*\([^)]*\)", "pubR", body)
    for _ in range(8):
        flat = re.sub(r"<[^<>]*>|\([^()]*\)|\[[^\[\]]*\]", lambda m: "_" * len(m[0]), flat)
    if opener == "{":
        pattern = r"(?:^|,)\s*(?:#_*\s*)*(pubR\s+|pub\s+)?(?:r#)?[a-z_]\w*\s*:"
    else:
        pattern = r"(?:^|,)\s*(?:#_*\s*)*(pubR\s+|pub\s+)?[^,\s][^,]*"
    return [{"": "", "pub": "pub", "pubR": "pub(..)"}[(m[1] or "").strip()]
            for m in re.finditer(pattern, flat) if m[0].strip(" ,")]


def cargo_metadata(root):
    """Cargo's own view of the workspace members and every dependency they declare."""
    result = subprocess.run(["cargo", "metadata", "--format-version", "1", "--no-deps", "--locked", "--offline"],
                            cwd=root, capture_output=True, timeout=60, check=False)
    if result.returncode != 0:
        raise ValueError(f"cargo metadata exit {result.returncode}: {result.stderr.decode(errors='replace')[-500:]}")
    return json.loads(result.stdout)


def scan_crate_manifest(root):
    """Every workspace member's dependencies stay inside the approved policy, as Cargo resolved them.

    Dependencies come from `cargo metadata`, so every table counts (normal, dev and build, under any target) and a
    renamed dependency counts by its package. `ALLOWED_DEPS` is the approved policy, which may hold edges no code uses
    yet. A crate root imports each normal dependency context as `use soma_<ctx>::<ctx>;` so paths keep
    `crate::<ctx>::…`. Findings: `<ctx>\tmanifest-edge\t<dep>` (outside the matrix) and `<ctx>\timport-mismatch\t<dep>`
    (declared but not imported, or imported but not declared). The protocol crate is outside the matrix: only
    `TMUX_IPC_USERS` may declare it (`<ctx>\tmanifest-edge\tsoma_tmux_ipc`) and it declares nothing
    (`soma_tmux_ipc\tmanifest-edge\t<dep>`). A member outside the policy, a missing context or a missing crate root
    raises (ERROR).
    """
    def context_of(package):
        """The context a `soma-<ctx>` package compiles (`soma-tmux-transport` → `tmux_transport`), else None."""
        if package in WHOLE_TREE_PACKAGES or package == PROTOCOL_PACKAGE or not package.startswith("soma-"):
            return None
        return package.removeprefix("soma-").replace("-", "_")

    protocol = PROTOCOL_PACKAGE.replace("-", "_")
    rows, seen = [], set()
    import_line = re.compile(r"^use (\w+)::(\w+);$", re.M)
    root_use = re.compile(r"^use (\w+)::", re.M)
    for package in cargo_metadata(root)["packages"]:
        name, dependencies = package["name"], package["dependencies"]
        if name in WHOLE_TREE_PACKAGES:
            continue
        if name == PROTOCOL_PACKAGE:
            rows.extend(f"{protocol}\tmanifest-edge\t{dependency['name'].replace('-', '_')}"
                        for dependency in dependencies)
            continue
        context = context_of(name)
        if context not in ALLOWED_DEPS:
            raise ValueError(f"workspace member outside the dependency policy: {name}")
        seen.add(context)
        if any(dependency["name"] == PROTOCOL_PACKAGE for dependency in dependencies) and context not in TMUX_IPC_USERS:
            rows.append(f"{context}\tmanifest-edge\t{protocol}")
        declared = {context_of(dependency["name"]) for dependency in dependencies} - {None}
        rows.extend(f"{context}\tmanifest-edge\t{target}" for target in sorted(declared - ALLOWED_DEPS[context]))

        # The crate root names each normal dependency by its (possibly renamed) crate name.
        crate_contexts = {(dependency["rename"] or dependency["name"]).replace("-", "_"): context_of(dependency["name"])
                          for dependency in dependencies
                          if context_of(dependency["name"]) is not None and dependency["kind"] is None}
        crate_root = (Path(package["manifest_path"]).parent / "lib.rs").read_text(encoding="utf-8")
        imported = {module for crate, module in import_line.findall(crate_root)
                    if crate_contexts.get(crate, crate.removeprefix("soma_") if crate.startswith("soma_") else None)
                    == module}
        # A dependency used only through its `$crate` macros (`use soma_platform::{fatal, log_debug};`) is used at the
        # root without importing its module; a context module imported without the dependency is still a mismatch.
        used = imported | {crate_contexts[crate] for crate in root_use.findall(crate_root) if crate in crate_contexts}
        declared_contexts = set(crate_contexts.values())
        rows.extend(f"{context}\timport-mismatch\t{target}"
                    for target in sorted((declared_contexts - used) | (imported - declared_contexts)))
    missing = sorted(set(ALLOWED_DEPS) - seen)
    if missing:
        raise ValueError(f"policy contexts without a workspace member: {missing}")
    return "\n".join(sorted(rows)) + ("\n" if rows else "")


def scan_error_deps(root):
    """Paths in the required error root and every child that leave the same shared-kernel whitelist."""
    manifest = tomllib.loads((root / "Cargo.toml").read_text(encoding="utf-8"))
    crates = {name.replace("-", "_") for table in ("dependencies", "dev-dependencies")
              for name in manifest.get(table, {})} - ERROR_DEPS_USE_ROOTS
    external = re.compile(r"(?<![\w:])(" + "|".join(sorted(crates)) + r")::") if crates else None
    rows = []
    root_file = root / ERROR_DEPS_ROOT_FILE
    paths = [root_file, *sorted(path for path in (root / ERROR_DEPS_DIR).rglob("*.rs") if path != root_file)]
    for path in paths:
        lines = path.read_text(encoding="utf-8").splitlines()
        for number, line in enumerate(lines, 1):
            code = line.split("//", 1)[0]
            found = [f"crate::{match[1]}" for match in CRATE_PATH.finditer(code)
                     if not any(match[1] == prefix or match[1].startswith(prefix + "::")
                                for prefix in ERROR_DEPS_CRATE_PATHS)]
            root_match = USE_ROOT.match(code)
            if root_match and root_match[1] not in ERROR_DEPS_USE_ROOTS:
                found.append(f"use {root_match[1]}")
            if external:
                found += [f"{match[1]}::" for match in external.finditer(code)]
            rows += [f"{path.relative_to(root)}:{number}: {detail}" for detail in dict.fromkeys(found)]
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


def context_for_source(path):
    for prefix, context in CONTEXT_PREFIXES:
        if path == prefix or (not prefix.endswith(".rs") and path.startswith(prefix)):
            return context
    raise ValueError(f"missing context ownership: {path}")


def mask_rust_non_code(text):
    """Blank comments and literals, preserving offsets/newlines (including nested comments and raw strings)."""
    chunks, cursor = [], 0
    while match := RUST_NON_CODE.search(text, cursor):
        end = match.end()
        if match[0] == "/*":
            depth = 1
            for delimiter in re.finditer(r"/\*|\*/", text[end:]):
                depth += 1 if delimiter[0] == "/*" else -1
                if depth == 0:
                    end += delimiter.end()
                    break
            else:
                end = len(text)
        elif match["hashes"] is not None:
            closing = '"' + match["hashes"]
            close = text.find(closing, end)
            end = len(text) if close < 0 else close + len(closing)
        chunks += [text[cursor:match.start()], re.sub(r"[^\n]", " ", text[match.start():end])]
        cursor = end
    return "".join([*chunks, text[cursor:]])


def delimited_end(code, opening, description):
    """Return the end of a balanced group in masked Rust code; literals cannot close it."""
    start = code[opening]
    close = {"{": "}", "(": ")", "[": "]"}[start]
    depth = 1
    for delimiter in re.finditer("[" + re.escape(start + close) + "]", code[opening + 1:]):
        depth += 1 if delimiter[0] == start else -1
        if depth == 0:
            return opening + 1 + delimiter.end()
    raise ValueError(f"unclosed {description}")


def result_has_top_level_comma(code, opening, deadline):
    """Nested type/function/array arguments do not make a bare Result two-argument."""
    closing = [">"]
    pairs = {"<": ">", "(": ")", "[": "]", "{": "}"}
    for token in GENERIC_DELIMITER.finditer(code, opening + 1):
        if time.monotonic() >= deadline:
            raise TimeoutError("bare-std-result scanner deadline exceeded")
        value = token[0]
        if value == "," and len(closing) == 1:
            return True
        if value in pairs:
            closing.append(pairs[value])
        elif value == closing[-1]:
            closing.pop()
            if not closing:
                return False
    return False


def result_import_findings(code, deadline):
    """Classify Result bindings in use trees; renamed bindings have their own finding kind."""
    for declaration in USE_DECLARATION.finditer(code):
        tokens = list(REFERENCE_TOKEN.finditer(code, declaration.start(1), declaration.end(1)))
        prefix, groups, alias_pending = [], [], False
        for index, token in enumerate(tokens):
            if time.monotonic() >= deadline:
                raise TimeoutError("bare-std-result scanner deadline exceeded")
            value = token[1].removeprefix("r#")
            if alias_pending:
                alias_pending = False
                continue
            if value == "as":
                alias_pending = True
                continue
            if value == "{":
                groups.append(prefix.copy())
                continue
            if value in (",", "}"):
                if value == "}":
                    groups.pop()
                prefix = groups[-1].copy() if groups else []
                continue
            if value == "::":
                continue

            prefix.append(value)
            following = tokens[index + 1][1] if index + 1 < len(tokens) else None
            if value == "Result" and following == "as":
                if tokens[index + 2][1] != "_":
                    yield token.start(1), "rename"
            elif (prefix[0] in ("std", "core") and following not in ("::", "as")
                  and (value == "Result" or prefix[-2:] == ["Result", "self"])):
                yield token.start(1), "std-import"


def scan_bare_std_result(root, deadline):
    """Check all source/test/bench code, except the frozen parser implementation fixtures."""
    paths = [*(root / "src").rglob("*.rs"), *(root / "tests").glob("*.rs"),
             *(path for path in (root / "benches").rglob("*.rs")
               if not path.is_relative_to(root / "benches/parser/fixtures"))]
    if (root / "build.rs").is_file():
        paths.append(root / "build.rs")
    rows = []
    for path in sorted(paths):
        if time.monotonic() >= deadline:
            raise TimeoutError("bare-std-result scanner deadline exceeded")
        code = mask_rust_non_code(path.read_text(encoding="utf-8"))
        findings = list(result_import_findings(code, deadline))
        for result in BARE_RESULT.finditer(code):
            if code[:result.start()].rstrip().endswith("::"):
                continue
            if result_has_top_level_comma(code, result.end() - 1, deadline):
                findings.append((result.start(), "two-arg"))
        ordinals = {}
        for offset, kind in sorted(findings):
            ordinals[kind] = ordinals.get(kind, 0) + 1
            line = code.count("\n", 0, offset) + 1
            rows.append(f"{path.relative_to(root)}:{line}: {kind}\t#{ordinals[kind]}")
    return "\n".join(rows) + ("\n" if rows else "")


def scan_inline_unit_tests(root, deadline):
    """Unit tests stay in their source file; only external test_support modules are allowed."""
    rows = []
    for path in sorted((root / "src").rglob("*.rs")):
        if time.monotonic() >= deadline:
            raise TimeoutError("inline-unit-tests scanner deadline exceeded")
        text = path.read_text(encoding="utf-8")
        code = mask_rust_non_code(text)
        findings = {}
        for module in TEST_MODULE.finditer(code):
            if module[2] == ";":
                if module[1] != "test_support":
                    findings[module.start(1)] = ("external-mod", module[1])
                continue

            end = delimited_end(code, module.end() - 1, f"test module: {path}")
            for include in INCLUDE_MACRO.finditer(code, module.end(), end - 1):
                include_end = delimited_end(code, include.end() - 1, f"include macro: {path}")
                detail = re.sub(r"\s+", " ", text[include.start():include_end])
                # Nested cfg(test) modules may expose the same include site more than once.
                findings[include.start()] = ("include", detail)
        for offset, (kind, detail) in sorted(findings.items()):
            line = text.count("\n", 0, offset) + 1
            rows.append(f"{path.relative_to(root)}:{line}: {kind}\t{detail}")
    return "\n".join(rows) + ("\n" if rows else "")


def production_sources(root, deadline):
    """Shared DDD scan input: no test modules, conventional test files, or cfg(test) external module trees."""
    sources, test_roots = {}, set()
    for path in sorted((root / "src").rglob("*.rs")):
        if time.monotonic() >= deadline:
            raise TimeoutError("DDD scanner deadline exceeded")
        code = mask_rust_non_code(path.read_text(encoding="utf-8"))
        spans = []
        for module in TEST_MODULE.finditer(code):
            end = module.end()
            if module[2] == ";":
                base = path.parent if path.name in ("mod.rs", "lib.rs", "main.rs") else path.with_suffix("")
                test_roots.update((base / f"{module[1]}.rs", base / module[1]))
            else:
                end = delimited_end(code, module.end() - 1, f"test module: {path}")
            spans.append((module.start(), end))
        # Replace backwards so offsets (and diagnostic line numbers) remain unchanged.
        for start, end in reversed(spans):
            code = code[:start] + re.sub(r"[^\n]", " ", code[start:end]) + code[end:]
        sources[path] = code
    return {path.relative_to(root).as_posix(): code for path, code in sources.items()
            if not any(part in ("tests", "test_support") for part in path.relative_to(root).parts)
            and path.name not in ("tests.rs", "test_support.rs") and not path.name.endswith("_tests.rs")
            and not any(path == test or path.is_relative_to(test) for test in test_roots)}


def crate_references(code):
    """Yield (offset, full path), expanding nested use trees; aliases do not change reference identity."""
    def tree(position, prefix):
        parts = list(prefix)
        while token := REFERENCE_TOKEN.match(code, position):
            value = token[1].removeprefix("r#")
            position = token.end()
            if value == "{":
                while True:
                    position = tree(position, parts)
                    separator = REFERENCE_TOKEN.match(code, position)
                    if separator is None or separator[1] not in (",", "}"):
                        raise ValueError("unclosed crate use tree")
                    position = separator.end()
                    if separator[1] == "}":
                        return position
                    following = REFERENCE_TOKEN.match(code, position)
                    if following and following[1] == "}":
                        return following.end()
            if value in (",", "}"):
                return token.start()
            if value != "self":
                parts.append(value)
            separator = REFERENCE_TOKEN.match(code, position)
            if separator and separator[1] == "as":
                position = REFERENCE_TOKEN.match(code, separator.end()).end()
                break
            if separator is None or separator[1] != "::":
                break
            position = separator.end()
        if len(parts) > 1:
            references.append("::".join(parts))
        return position

    for match in REFERENCE_ROOT.finditer(code):
        references = []
        tree(match.end(), ["crate"])
        for reference in references:
            yield match.start(), reference


def source_module_contexts(sources):
    """Index existing file/directory module prefixes using the same ownership table as source files."""
    modules = {}
    for filename in sources:
        path = Path(filename)
        for directory in path.parents:
            if directory.as_posix() == "src":
                break
            name = "crate::" + "::".join(directory.parts[1:])
            modules[name] = context_for_source(directory.as_posix() + "/")
    for filename in sources:
        path = Path(filename)
        module = path.parent if path.name == "mod.rs" else path.with_suffix("")
        modules["crate::" + "::".join(module.parts[1:])] = context_for_source(filename)
        # macro_export mounts at the crate root, but ownership stays with its defining file.
        for macro in EXPORTED_MACRO.finditer(sources[filename]):
            modules[f"crate::{macro[1]}"] = context_for_source(filename)
    return modules


def scan_layer_deps(root, deadline):
    sources = production_sources(root, deadline)
    modules = source_module_contexts(sources)
    rows = []
    for filename, code in sources.items():
        if time.monotonic() >= deadline:
            raise TimeoutError("DDD scanner deadline exceeded")
        source = context_for_source(filename)
        for offset, reference in crate_references(code):
            prefix = reference
            while prefix not in modules and "::" in prefix:
                prefix = prefix.rsplit("::", 1)[0]
            if prefix not in modules:
                raise ValueError(f"unresolved crate reference: {filename}: {reference}")
            target = modules[prefix]
            if target == source or target in ALLOWED_DEPS[source]:
                continue
            line = code.count("\n", 0, offset) + 1
            rows.append(f"{filename}:{line}: {source} -> {target}\t{reference}")
    return "\n".join(rows) + ("\n" if rows else "")


def impl_heads(code, *, qualified_trait=False):
    """Yield (offset, trait, target) for impls whose target is a nominal path; `trait` is None for inherent impls.
    Removing balanced generics exposes the trait `for` and where clauses; blanket impls over a type
    parameter still yield the parameter name, which callers drop because no crate type defines it."""
    for match in IMPL_HEADER.finditer(code):
        head, depth = [], 0
        for char in match[1]:
            if char == "<":
                depth += 1
            elif char == ">" and depth:
                depth -= 1
            elif depth == 0:
                head.append(char)
        signature = re.split(r"\bwhere\b", "".join(head), maxsplit=1)[0].strip()
        parts = re.split(r"\bfor\b", signature, maxsplit=1)
        target = parts[-1].strip()
        if not NOMINAL_PATH.fullmatch(target):
            continue
        trait = None
        if len(parts) == 2:
            trait_path = parts[0].strip().lstrip("!").strip()
            if not NOMINAL_PATH.fullmatch(trait_path):
                continue
            trait = "::".join(part.strip() for part in trait_path.split("::")) if qualified_trait \
                else trait_path.split("::")[-1].strip()
        yield match.start(), trait, target.split("::")[-1].strip()


def inherent_impls(code):
    """Yield nominal inherent impl targets."""
    for offset, trait, target in impl_heads(code):
        if trait is None:
            yield offset, target


def scan_foreign_impl(root, deadline):
    sources = production_sources(root, deadline)
    owners = {}
    for filename, code in sources.items():
        context = context_for_source(filename)
        for definition in TYPE_DEFINITION.finditer(code):
            owners.setdefault(definition[1], set()).add(context)
    rows = []
    for filename, code in sources.items():
        if time.monotonic() >= deadline:
            raise TimeoutError("DDD scanner deadline exceeded")
        source = context_for_source(filename)
        for offset, name in inherent_impls(code):
            contexts = owners.get(name, set())
            # Name-only resolution is intentional; cross-context homonyms are not guessed.
            if len(contexts) != 1 or source in contexts:
                continue
            target = next(iter(contexts))
            line = code.count("\n", 0, offset) + 1
            rows.append(f"{filename}:{line}: {source} -> {target}\timpl {name}")
    return "\n".join(rows) + ("\n" if rows else "")


def scan_impl_placement(root, deadline):
    """Flag impls living in a third file: neither the target type's file nor (for trait impls) the trait's file.
    A type's own nature stays with the type; a capability applied to many types (mixin, extension, blanket)
    stays with the trait. Unknown or homonym type names are skipped rather than guessed."""
    sources = production_sources(root, deadline)
    types, traits = {}, {}
    for filename, code in sources.items():
        for definition in TYPE_DEFINITION.finditer(code):
            types.setdefault(definition[1], set()).add(filename)
        for definition in TRAIT_DEFINITION.finditer(code):
            traits.setdefault(definition[1], set()).add(filename)
    rows = []
    for filename, code in sources.items():
        if time.monotonic() >= deadline:
            raise TimeoutError("DDD scanner deadline exceeded")
        for offset, trait, target in impl_heads(code):
            homes = types.get(target, set())
            if len(homes) != 1 or filename in homes:
                continue
            if trait is not None and filename in traits.get(trait, set()):
                continue
            line = code.count("\n", 0, offset) + 1
            detail = f"impl {target}" if trait is None else f"impl {trait} for {target}"
            rows.append(f"{filename}:{line}: {detail}")
    return "\n".join(rows) + ("\n" if rows else "")


def port_trait_aliases(code, deadline):
    """Map explicit crate use aliases to definition names, retaining nested groups and `self` leaves."""
    aliases = {}
    for declaration in USE_DECLARATION.finditer(code):
        # `impl Trait + use<'a>` is a precise capture bound, not an import.
        if declaration[1].lstrip().startswith("<"):
            continue
        tokens = list(REFERENCE_TOKEN.finditer(code, declaration.start(1), declaration.end(1)))
        prefix, groups, alias_pending = [], [], False
        for token in tokens:
            if time.monotonic() >= deadline:
                raise TimeoutError("port-shape scanner deadline exceeded")
            value = token[1].removeprefix("r#")
            if alias_pending:
                if prefix and prefix[0] == "crate" and value != "_":
                    aliases[value] = prefix[-1]
                alias_pending = False
            elif value == "as":
                alias_pending = True
            elif value == "{":
                groups.append(prefix.copy())
            elif value in (",", "}"):
                if value == "}":
                    groups.pop()
                prefix = groups[-1].copy() if groups else []
            elif value not in ("::", "self"):
                prefix.append(value)
        if groups or alias_pending:
            raise ValueError("unclosed port use tree")
    return aliases


def port_members(code):
    """Yield direct fn/type/const items and method bodies; nested bodies/signatures are not new items."""
    cursor = 0
    token_pattern = re.compile(r"\b(fn|type|const)\b|[({\[]")
    while token := token_pattern.search(code, cursor):
        cursor = token.end()
        kind = token[1]
        if kind is None:
            cursor = delimited_end(code, token.start(), "port member group")
            continue
        if kind == "const" and re.match(r"\s+(?:unsafe\s+)?fn\b", code[cursor:]):
            continue
        extent = function_extent(code, cursor)
        if extent is None:
            terminator = code.find(";", cursor)
            if terminator < 0:
                raise ValueError("unterminated port member")
            cursor = terminator + 1
            yield kind, None
        else:
            cursor = extent[1]
            yield kind, code[extent[0] + 1:extent[1] - 1]


def port_forwarding_body(body):
    """A forwarding body is a single call chain, with no statements, control flow or non-closure blocks."""
    expression = body.strip().removesuffix(";").rstrip()
    if re.search(r"\b(?:let|if|match|for|while|loop|return)\b|\?", expression):
        return False
    # Argument lists are opaque to the call-chain recognizer, but cannot hide statements or ordinary blocks.
    for token in re.finditer(r"[{};]", expression):
        if token[0] == ";":
            return False
        if token[0] == "{" and not re.search(r"\|[^|{}]*\|\s*(?:->\s*[^{}]+)?$", expression[:token.start()]):
            return False
    head = re.match(r"(?:&\s*(?:mut\s+)?|\*\s*)*(?:::)?(?:r#)?[A-Za-z_]\w*", expression)
    if head is None:
        return False
    cursor, called = head.end(), False
    while cursor < len(expression):
        tail = expression[cursor:]
        member = re.match(r"\s*(?:::|\.)\s*(?:r#)?[A-Za-z_]\w*", tail)
        if member:
            cursor += member.end()
            continue
        generic = re.match(r"\s*::\s*<", tail)
        if generic:
            depth = 1
            for token in GENERIC_DELIMITER.finditer(expression, cursor + generic.end()):
                if token[0] == "<":
                    depth += 1
                elif token[0] == ">":
                    depth -= 1
                    if depth == 0:
                        cursor = token.end()
                        break
            else:
                raise ValueError("unclosed forwarding generic arguments")
            continue
        opening = re.match(r"\s*\(", tail)
        if opening is None:
            return False
        cursor = delimited_end(expression, cursor + opening.end() - 1, "forwarding call")
        called = True
    return called


def port_borrow_fields(code):
    """Split named fields at top-level commas, not commas in generics, callbacks or attributes."""
    start, closing = 0, []
    pairs = {"<": ">", "(": ")", "[": "]", "{": "}"}
    for token in GENERIC_DELIMITER.finditer(code + ","):
        value = token[0]
        if value in pairs:
            closing.append(pairs[value])
        elif closing and value == closing[-1]:
            closing.pop()
        elif value == "," and not closing:
            field = code[start:token.start()]
            start = token.end()
            while attribute := ATTRIBUTE_OPEN.match(field.lstrip()):
                field = field.lstrip()
                field = field[delimited_end(field, attribute.end() - 1, "borrow field attribute"):]
            match = re.match(
                r"\s*(?:pub(?:\([^)]*\))?\s+)?(\w+)\s*:\s*&\s*'[A-Za-z_]\w*\s+(?:mut\s+)?dyn\s+"
                r"((?:::)?(?:r#)?\w+(?:\s*::\s*(?:r#)?\w+)*)", field
            )
            if match:
                yield match[1], re.sub(r"\s+", "", match[2]).rsplit("::", 1)[-1].removeprefix("r#")


def scan_port_shape(root, deadline):
    """Ratchet root implementations, app trampolines, one-method ports and borrow-bundle dyn fields."""
    sources = production_sources(root, deadline)
    modules = source_module_contexts(sources)
    definitions = {match[1] for code in sources.values() for match in TRAIT_DEFINITION.finditer(code)}
    missing = set(BOUNDARY_PORTS) - definitions
    if missing:
        # Existence covers all src definitions, even those excluded from production port identities.
        for path in sorted((root / "src").rglob("*.rs")):
            if time.monotonic() >= deadline:
                raise TimeoutError("port-shape scanner deadline exceeded")
            code = mask_rust_non_code(path.read_text(encoding="utf-8"))
            missing.difference_update(match[1] for match in TRAIT_DEFINITION.finditer(code))
            if not missing:
                break
        if missing:
            raise ValueError("unknown boundary-port trait: " + ", ".join(sorted(missing)))
    roots = {"CoreState", "RoleDriver", "IoContext"}
    entries, app_traits = set(), set()
    for filename, code in sources.items():
        if time.monotonic() >= deadline:
            raise TimeoutError("port-shape scanner deadline exceeded")
        # Use the same file/module ownership contract as layer-deps; unresolved input must not look clean.
        for _, reference in crate_references(code):
            prefix = reference
            while prefix not in modules and "::" in prefix:
                prefix = prefix.rsplit("::", 1)[0]
            if prefix not in modules:
                raise ValueError(f"unresolved crate reference: {filename}: {reference}")
        aliases = port_trait_aliases(code, deadline)
        # Any trait impl parameterised by a root type (including std traits such as `From<&CoreState>`) lets a lower
        # type be built from the root, hiding the dependency at every `X::from(core)` call site.
        for header in IMPL_HEADER.finditer(code):
            parts = re.split(r"\bfor\b", re.split(r"\bwhere\b", header[1], maxsplit=1)[0], maxsplit=1)
            if len(parts) == 2 and re.search(r"\b(?:CoreState|RoleDriver|IoContext)\b", parts[0]):
                trait, target = (" ".join(part.split()) for part in parts)
                # Keep the source spelling: generic parameters attach to `impl` without a space.
                separator = "" if trait.startswith("<") else " "
                entries.add(f"root-conversion\t{filename}\timpl{separator}{trait} for {target}")
        for offset, trait, target in impl_heads(code, qualified_trait=True):
            name = trait.rsplit("::", 1)[-1] if trait is not None else None
            definition = name if name in definitions else aliases.get(name)
            if definition not in definitions:
                continue
            in_app = filename.startswith("src/app/")
            if target in roots or in_app:
                app_traits.add(definition)
            if target in roots:
                entries.add(f"root-impl\t{filename}\timpl {trait} for {target}")
            elif in_app:
                opening = code.index("{", offset)
                end = delimited_end(code, opening, "port impl")
                methods = [body for kind, body in port_members(code[opening + 1:end - 1]) if kind == "fn"]
                if methods and all(body is not None and port_forwarding_body(body) for body in methods):
                    entries.add(f"forward-impl\t{filename}\timpl {trait} for {target}")
        for struct in re.finditer(r"\bstruct\s+(\w*Borrow)\b[^;{]*\{", code):
            end = delimited_end(code, struct.end() - 1, "borrow struct")
            for field, name in port_borrow_fields(code[struct.end():end - 1]):
                definition = name if name in definitions else aliases.get(name, name)
                if definition in BOUNDARY_PORTS:
                    continue
                entries.add(f"borrow-dyn\t{filename}\t{struct[1]}::{field}")
    for filename, code in sources.items():
        if time.monotonic() >= deadline:
            raise TimeoutError("port-shape scanner deadline exceeded")
        for trait in TRAIT_BLOCK.finditer(code):
            if trait[1] not in app_traits or trait[1] in BOUNDARY_PORTS:
                continue
            end = delimited_end(code, trait.end() - 1, "port trait")
            members = list(port_members(code[trait.end():end - 1]))
            if len(members) == 1 and members[0][0] == "fn":
                entries.add(f"single-method-port\t{filename}\ttrait {trait[1]}")
    return "".join(f"{entry}\n" for entry in sorted(entries))


def item_blocks(code):
    """Return (start, end, owner, kind) for impl and trait-definition bodies in masked code, kind being
    "impl", "trait-impl" or "trait". Owners: inherent targets plainly, trait impls `<Trait for Type>`, traits by name."""
    heads = {offset: (trait, target) for offset, trait, target in impl_heads(code)}
    blocks = []
    for match in IMPL_HEADER.finditer(code):
        opening = match.end() - 1
        end = delimited_end(code, opening, "impl block")
        trait, target = heads.get(match.start(), (None, "?"))
        if trait is None:
            blocks.append((opening, end, target, "impl"))
        else:
            blocks.append((opening, end, f"<{trait} for {target}>", "trait-impl"))
    for match in TRAIT_BLOCK.finditer(code):
        opening = match.end() - 1
        blocks.append((opening, delimited_end(code, opening, "trait block"), match[1], "trait"))
    return blocks


def enclosing_block(blocks, offset):
    """The innermost block containing `offset`, or None for module-level items."""
    inside = [block for block in blocks if block[0] < offset < block[1]]
    return min(inside, key=lambda block: block[1] - block[0], default=None)


def attribute_lines(code):
    """Line indices (0-based) covered by outer or inner attributes, including multi-line ones."""
    covered = set()
    for match in ATTRIBUTE_OPEN.finditer(code):
        end = delimited_end(code, match.end() - 1, "attribute")
        covered.update(range(code.count("\n", 0, match.start()), code.count("\n", 0, end) + 1))
    return covered


def has_doc(original_lines, attributes, line_index):
    """Walk up from an item over attributes and plain comments; a `///`, `/**` or `#[doc` line documents it."""
    for index in range(line_index - 1, -1, -1):
        text = original_lines[index].strip()
        if text.startswith(("///", "/**", "#[doc")):
            return True
        if index in attributes or text.startswith("//"):
            continue
        return False
    return False


def function_extent(code, name_end):
    """Return (opening brace offset, body end) for a function, or None for a bodiless declaration."""
    terminator = re.compile(r"[{;]").search(code, name_end)
    if terminator is None or terminator[0] == ";":
        return None
    return terminator.start(), delimited_end(code, terminator.start(), "function body")


def function_depth(code, opening, end):
    """Deepest brace nesting inside the body (blocks, closures, match arms, literals); the body itself is 0.
    Counting braces rather than indentation keeps rustfmt's one-call-per-line chains from reading as nesting."""
    depth = deepest = 0
    for delimiter in re.finditer(r"[{}]", code[opening + 1:end - 1]):
        depth += 1 if delimiter[0] == "{" else -1
        deepest = max(deepest, depth)
    return deepest


def production_items(root, deadline):
    """Yield (filename, line, kind, qualified name, documented, public, physical lines, depth, block kind).
    Items inside trait impls report block kind "trait-impl": their contract is documented on the trait."""
    for filename, code in production_sources(root, deadline).items():
        if time.monotonic() >= deadline:
            raise TimeoutError("DDD scanner deadline exceeded")
        original = (root / filename).read_text(encoding="utf-8").split("\n")
        blocks, attributes = item_blocks(code), attribute_lines(code)
        for match in ITEM_DECLARATION.finditer(code):
            line_start = code.rfind("\n", 0, match.start()) + 1
            line = code.count("\n", 0, match.start())
            block = enclosing_block(blocks, match.start())
            block_kind = "module" if block is None else block[3]
            qualified = match["name"] if block is None else f"{block[2]}::{match['name']}"
            lines, depth = 1, 0
            if match["kind"] == "fn" and (extent := function_extent(code, match.end())) is not None:
                # Masked code has comments blanked: count only lines that still hold code, so step
                # signposts and blank separators never count against a function. Requires rustfmt'd input.
                lines = sum(1 for text in code[line_start:extent[1]].split("\n") if text.strip())
                depth = function_depth(code, extent[0], extent[1])
            # Trait declarations are the contract every implementation inherits.
            public = match["vis"] is not None or block_kind == "trait"
            yield (filename, line + 1, match["kind"], qualified, has_doc(original, attributes, line),
                   public, lines, depth, block_kind)


def scan_doc_gap(root, deadline):
    """Flag undocumented items: every type and trait, every non-private or trait-declared function,
    and private functions longer than a trivial accessor. Trait-impl members inherit the trait's docs."""
    rows = []
    for filename, line, kind, name, documented, public, lines, _, block_kind in production_items(root, deadline):
        if documented or block_kind == "trait-impl":
            continue
        if kind == "fn" and not public and lines <= TRIVIAL_FN_LINES:
            continue
        rows.append(f"{filename}:{line}: {kind} {name}")
    return "\n".join(rows) + ("\n" if rows else "")


def scan_fn_complexity(root, deadline):
    """Record functions over the length or depth threshold with their size; recorded ones may only shrink."""
    rows, seen = [], {}
    for filename, line, kind, name, _, _, lines, depth, _ in production_items(root, deadline):
        if kind != "fn" or (lines <= LONG_FN_LINES and depth < DEEP_FN_DEPTH):
            continue
        # Same-named nested functions keep one identity; the larger size is the allowance.
        key = (filename, name)
        previous = seen.get(key)
        if previous is not None:
            lines, depth = max(lines, previous[1]), max(depth, previous[2])
        seen[key] = (line, lines, depth)
    for (filename, name), (line, lines, depth) in seen.items():
        rows.append(f"{filename}:{line}: fn {name}\t{lines}\t{depth}")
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
        if rule in ("no-for-test-names", "path-attributes", "error-deps", "stringly-errors",
                    "layer-deps", "foreign-impl", "impl-placement", "inline-unit-tests", "bare-std-result",
                    "single-mod-dir", "doc-gap", "fn-complexity", "port-shape", "crate-manifest",
                    "field-privacy"):
            if rule == "error-deps":
                output = scan_error_deps(root)
            elif rule == "crate-manifest":
                output = scan_crate_manifest(root)
            elif rule == "field-privacy":
                output = scan_field_privacy(root, min(deadline, time.monotonic() + 60))
            elif rule == "stringly-errors":
                output = scan_stringly_errors(root, deadline)
            elif rule == "inline-unit-tests":
                output = scan_inline_unit_tests(root, min(deadline, time.monotonic() + 60))
            elif rule == "bare-std-result":
                output = scan_bare_std_result(root, min(deadline, time.monotonic() + 60))
            elif rule == "single-mod-dir":
                output = scan_single_mod_dir(root, min(deadline, time.monotonic() + 60))
            elif rule in ("layer-deps", "foreign-impl", "impl-placement", "doc-gap", "fn-complexity", "port-shape"):
                scan = {"layer-deps": scan_layer_deps, "foreign-impl": scan_foreign_impl,
                        "impl-placement": scan_impl_placement, "doc-gap": scan_doc_gap,
                        "fn-complexity": scan_fn_complexity, "port-shape": scan_port_shape}[rule]
                output = scan(root, min(deadline, time.monotonic() + 60))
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

    # All rules start together: each has 60s, with a shared 115s deadline. Rules run in worker processes because the
    # in-process DDD scanners are pure Python; as threads they serialise on the GIL and their wall-clock deadlines
    # then measure each other's work. CLOCK_MONOTONIC is system-wide, so the deadline holds across processes.
    deadline = time.monotonic() + 115
    with concurrent.futures.ProcessPoolExecutor(max_workers=len(selected)) as workers:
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
