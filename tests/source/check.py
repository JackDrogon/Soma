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
    "port-shape", "crate-manifest", "field-privacy", "c-strings", "doc-examples", "address-identity", "slot-wrapper",
)
# Entries must match a row in the design boundary-port table, reviewed by the lead (decision 003).
BOUNDARY_PORTS = {
    "ScreenOutput": "write-screen output to the terminal boundary; hot path",
    "PanePresentationQuery": "mid-parse presentation facts and client terminal requests; replies must read live state in order",
    "PanePresentationAccess": "format expansion reads live ui-owned pane presentation at lazy callback points; format is below ui",
}
# Code-hygiene rules cover every Rust source tree: the context tree `src/` and each standalone crate under `crates/`. A
# crate extracted from `src/` must not leave a rule's reach (runtime-extraction R1 review). Only the rules defined by the
# context matrix or kernel stay on `src/`: layer-deps, foreign-impl, port-shape (context ownership and the composition
# root), error-deps (kernel's error module), crate-manifest (reads Cargo metadata for every member instead) and
# bare-std-result (about kernel's `Result` alias), because crates are not contexts and cannot see kernel.
SOURCE_TREES = ("src", "crates")
# Crates that are test code throughout: only test builds reach them (crate-manifest's `harness-edge`), so the rules
# that read `production_sources` skip them as they skip `test_support.rs`, and the unsafe census counts their lines as
# test code. The scanner scripts read them like any `test_support.rs` file.
TEST_ONLY_TREES = ("crates/soma-test-harness",)
SCANNERS = {
    "c-scalars": ("c-scalars.py", *SOURCE_TREES),
    "c-enum-newtypes": ("c-enum-newtypes.py", *SOURCE_TREES),
    "dup-consts": ("dup-consts.py", *SOURCE_TREES),
    "mod-tests-last": ("test-mod-placement.py", *SOURCE_TREES),
    "cfg-test-on-mod-only": ("cfg-test-scan.py", ".", *SOURCE_TREES),
    "test-backdoors": ("test-backdoor-scan.py", *SOURCE_TREES),
    "prefixed-free-fns": ("prefixed-free-fns.py", *SOURCE_TREES),
    "dead-fns": ("dead-fns.py", *SOURCE_TREES),
    "unsafe-allowlist": ("unsafe-lines.py", *SOURCE_TREES, "--files", "1000000",
                         *(arg for tree in TEST_ONLY_TREES for arg in ("--test-tree", tree))),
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
# (and one crate), and the binary root and the dead-code check root belong to app. `.rs` entries are exact files,
# trailing `/` entries are directories.
CONTEXT_PREFIXES = tuple(sorted((
    ("src/reach.rs", "app"), ("src/main.rs", "app"),
    *((f"src/{context}/", context) for context in (
        "app", "command", "config", "control", "events", "format", "mux",
        "platform", "process", "ui", "kernel", "buffer", "emulator", "server", "client", "tty",
        "language", "parser", "queue", "connection", "deadline", "resource_probe",
    )),
), key=lambda entry: len(entry[0]), reverse=True))

# Allowed edges from plans/ddd-architecture.md §3.2, not inferred from existing imports. The tmux protocol transport is
# not shared infrastructure: only the endpoints reach it (docs/tmux-ipc-design.md §1), so it is granted edge by edge.
# docs/runtime-extraction-design.md: the runtime is no longer a context but the standalone crate `soma-runtime`
# (`RUNTIME_PACKAGE`); `runtime` stays in these sets as the edge label for it, so this matrix remains the one place that
# says who may use it. The deadline owners/kinds and the internal resource probe recorder sit directly above it.
# docs/transport-extraction-design.md: the tmux transport is likewise the standalone crate `soma-tmux-transport`
# (`TRANSPORT_PACKAGE`), and `tmux_transport` stays as its edge label.
# docs/text-terminfo-extraction-design.md §3.2: the pure text tools are the standalone crate `soma-text` (`TEXT_PACKAGE`);
# `text` stays as the edge label every context gets. §3.4: terminfo is the standalone crate `soma-terminfo`
# (`TERMINFO_PACKAGE`), used by tty only; `terminfo` is its edge label.
INFRASTRUCTURE = {"platform", "runtime", "process", "deadline", "resource_probe"}
DOMAIN = {"mux", "emulator", "config", "buffer"}
APPLICATION_BASE = DOMAIN | INFRASTRUCTURE | {"kernel"}
ALLOWED_DEPS = {
    "kernel": set(),
    "platform": {"kernel"},
    "deadline": {"kernel", "runtime"},
    "resource_probe": {"runtime"},
    "process": {"kernel", "platform", "runtime", "resource_probe"},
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
    "tty": APPLICATION_BASE | {"terminfo"},
    "control": APPLICATION_BASE | {"client", "events", "format", "queue"},
    "format": APPLICATION_BASE | {"client", "queue"},
    # M-APP MA-1 (design/context/app.md §0 item 3, 订正 3): events reads client storage directly (key validation, current-item rule,
    # models+clients joint borrow) instead of through the root; client < events in the approved topology (design/target.md §2).
    "events": APPLICATION_BASE | {"client", "format", "language", "parser", "queue"},
    # docs/client-server-protocol-design.md §4, §11 item 5: the per-connection protocol dispatch sits above command and
    # calls the client, server, control and command operations directly; it is a tmux protocol endpoint.
    "connection": APPLICATION_BASE | {"command", "server", "client", "control", "events", "tmux_transport"},
}
# Pure text tools are available to every context; text itself depends on no Soma package (`STANDALONE_DEPS`).
for context, targets in ALLOWED_DEPS.items():
    ALLOWED_DEPS[context] = targets | {"text"}
ALLOWED_DEPS["app"] = set(ALLOWED_DEPS) | {"runtime", "tmux_transport", "text"}
# Every `src/` crate root says `use soma_runtime as runtime;`, so `crate::runtime::…` in a context names the standalone
# runtime crate; layer-deps resolves that root path to the `runtime` edge label. The transport's, text's and
# terminfo's users likewise say `use soma_tmux_transport as tmux_transport;`, `use soma_text as text;` and
# `use soma_terminfo as terminfo;`.
CRATE_ROOT_ALIASES = {"crate::runtime": "runtime", "crate::tmux_transport": "tmux_transport", "crate::text": "text",
                      "crate::terminfo": "terminfo"}
RUNTIME_PACKAGE = "soma-runtime"
RUNTIME_USERS = {context for context, targets in ALLOWED_DEPS.items() if "runtime" in targets}
TRANSPORT_PACKAGE = "soma-tmux-transport"
TRANSPORT_USERS = {context for context, targets in ALLOWED_DEPS.items() if "tmux_transport" in targets}
TEXT_PACKAGE = "soma-text"
TEXT_USERS = {context for context, targets in ALLOWED_DEPS.items() if "text" in targets}
TERMINFO_PACKAGE = "soma-terminfo"
TERMINFO_USERS = {context for context, targets in ALLOWED_DEPS.items() if "terminfo" in targets}

# docs/tmux-ipc-design.md §1, §6: only the tmux transport and the two ends may depend on and name the tmux private
# protocol.
TMUX_IPC_USERS = {"tmux_transport", "client", "server", "app", "connection"}
# Within app only the process roles and the driver are endpoints; its other files compose or provide fixtures.
ENDPOINT_APP_FILES = ("src/app/driver.rs", "src/app/role/")
# Workspace members outside the context matrix: the tmux protocol crate (no dependencies at all) and the two packages
# that reach the whole tree (the binary package and the dead-code check soma-reach), which may use every context.
PROTOCOL_PACKAGE = "soma-tmux-ipc"
# Standalone crates under `crates/`, outside the context matrix: each lists the contexts that may depend on it
# (`runtime` there means `soma-runtime`) and, in `STANDALONE_DEPS`, the only packages it may depend on itself.
# `soma-slots` is the generational slot storage below kernel and runtime (docs/runtime-extraction-design.md §3.1);
# other contexts reach it through `kernel::slots`. `soma-runtime` depends on external crates and `soma-slots` only (§1).
# `soma-tmux-transport` sits on the runtime and the protocol crate, and logs through the `log` facade.
# `soma-text` is the bottom of every context and depends on external crates only. `soma-terminfo` (the client-side
# terminfo reader and `tparm`) sits on text and the `terminfokit` decoder, and opens candidates with rustix's
# `O_NONBLOCK`. `soma-test-harness` holds the test-process tools (docs/test-placement-design.md §4): every package's
# tests may use it, so no policy lists it as a dependency, and `harness-edge` keeps it out of every build.
HARNESS_PACKAGE = "soma-test-harness"
STANDALONE_PACKAGES = {
    PROTOCOL_PACKAGE: TMUX_IPC_USERS,
    "soma-slots": {"kernel", "runtime"},
    RUNTIME_PACKAGE: RUNTIME_USERS,
    TRANSPORT_PACKAGE: TRANSPORT_USERS,
    TEXT_PACKAGE: TEXT_USERS,
    TERMINFO_PACKAGE: TERMINFO_USERS,
    HARNESS_PACKAGE: set(ALLOWED_DEPS),
}
STANDALONE_DEPS = {
    PROTOCOL_PACKAGE: set(),
    "soma-slots": set(),
    RUNTIME_PACKAGE: {"soma-slots", "nix", "rustix", "signal-hook-registry", "tokio", "usdt"},
    TRANSPORT_PACKAGE: {RUNTIME_PACKAGE, PROTOCOL_PACKAGE, "log", "rustix", "tokio"},
    TEXT_PACKAGE: {"bitflags", "unicode-width"},
    TERMINFO_PACKAGE: {TEXT_PACKAGE, "terminfokit", "bstr", "rustix"},
    HARNESS_PACKAGE: {"nix", "rustix"},
}
WHOLE_TREE_PACKAGES = {"soma", "soma-reach"}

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
C_STRING_TYPE = re.compile(r"\b(?:CStr|CString|c_char)\b")
VISIBILITY = r"pub\b(?:\s*\([^)]*\))?\s+"
VISIBLE_ITEM = re.compile(
    rf"^[ \t]*{VISIBILITY}(?:(?:const|async|unsafe|extern|default)\s+)*"
    r"(?P<kind>fn|struct|enum|union|trait|type|const|static)\b",
    re.MULTILINE,
)
VISIBLE_FIELD = re.compile(rf"^[ \t]*{VISIBILITY}\w+\s*:[^\n]*", re.MULTILINE)
IMPL_HEADER = re.compile(r"^[ \t]*(?:unsafe\s+)?impl\b[^{;]*", re.MULTILINE)
# The only places NUL-terminated strings exist (plans/cstr-removal.md §1): the parent-side exec image, which must be
# complete before fork because the child may not allocate, and the NSS lookups. Reviewed by the lead.
C_STRING_BOUNDARY_FILES = {
    "src/platform/query.rs",
    "src/platform/system.rs",
    "src/process/exec_string.rs",
}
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
            found.add(f"{category}\t{detail}\t{int(count)}")
        elif rule == "single-mod-dir":
            if not re.fullmatch(r"[^\t]+\tsingle-mod", line):
                raise ValueError(f"invalid scanner finding: {line}")
            found.add(line)
        elif rule == "field-privacy":
            if not re.fullmatch(r"(?:src|crates)/[^\t]+\.rs\t[A-Z]\w*\t(?:field-not-private|pod-field-not-pub)", line):
                raise ValueError(f"invalid scanner finding: {line}")
            found.add(line)
        elif rule == "crate-manifest":
            if not re.fullmatch(r"\w+\t(?:manifest-edge|import-mismatch|harness-edge)\t\w+", line):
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


def rust_sources(root):
    """Every `.rs` file of the hygiene rules' source trees (`SOURCE_TREES`), sorted."""
    return sorted(path for tree in SOURCE_TREES for path in (root / tree).rglob("*.rs"))


def source_tree_of(filename):
    """The name space a repo-relative source path belongs to: `src` (one tree) or `crates/<crate>`."""
    parts = filename.split("/")
    return "/".join(parts[:2]) if parts[0] == "crates" else parts[0]


def scan_source(root, rule, deadline):
    pattern = FOR_TEST_NAME if rule == "no-for-test-names" else PATH_ATTRIBUTE
    rows = []
    for path in rust_sources(root):
        if time.monotonic() >= deadline:
            raise TimeoutError("whole-run deadline exceeded")
        text = path.read_text(encoding="utf-8")
        for match in pattern.finditer(text):
            line = text.count("\n", 0, match.start()) + 1
            rows.append(f"{path.relative_to(root)}:{line}: {match[0]}")
    return "\n".join(rows) + ("\n" if rows else "")


def c_string_interface_spans(code, description):
    """Spans of masked boundary-file code that form an interface visible outside the file.

    Any visibility modifier counts (`pub`, `pub(crate)`, `pub(super)`, …), because each one hands the item to other safe
    Rust; so does every `impl` header, since a trait impl is visible wherever the type is. A function, const, static,
    type alias or tuple struct contributes its declaration up to the body, initializer or `;`; a braced struct or union
    its header plus every field that carries a visibility modifier; an enum or trait its whole item, since variants and
    trait methods share the item's visibility. Function bodies, private fields and private items stay free.
    """
    spans = [(header.start(), header.end()) for header in IMPL_HEADER.finditer(code)]
    for item in VISIBLE_ITEM.finditer(code):
        kind, start = item["kind"], item.start()
        stop = re.compile(r"[{;=]" if kind in ("const", "static") else r"[{;]").search(code, item.end())
        if stop is None:
            raise ValueError(f"unterminated item in {description}")
        header_end = stop.start()
        if code[header_end] != "{" or kind == "fn":
            spans.append((start, header_end))
            continue
        body_end = delimited_end(code, header_end, f"item body in {description}")
        if kind in ("enum", "trait"):
            spans.append((start, body_end))
            continue
        spans.append((start, header_end))
        spans.extend((field.start(), field.end()) for field in VISIBLE_FIELD.finditer(code, header_end + 1, body_end - 1))
    return spans


def scan_c_strings(root, deadline):
    """C-string types and literals stay inside the OS boundaries that need NUL termination (plans/cstr-removal.md).

    Everywhere else, production and test code alike, `CStr`, `CString`, `c_char` and `c"…"` literals are findings. In a
    boundary file they may be the private representation (function bodies, private fields and private items), but no
    interface visible outside the file may name them: see `c_string_interface_spans`.
    """
    paths = [*rust_sources(root), *(root / "tests").glob("*.rs"),
             *(path for path in (root / "benches").rglob("*.rs")
               if not path.is_relative_to(root / "benches/parser/fixtures"))]
    rows = []
    for path in sorted(paths):
        if time.monotonic() >= deadline:
            raise TimeoutError("c-strings scanner deadline exceeded")
        relative = path.relative_to(root).as_posix()
        text = path.read_text(encoding="utf-8")
        literals = []
        code = mask_rust_non_code(text, literals)
        findings = [(match.start(), match[0]) for match in C_STRING_TYPE.finditer(code)]
        findings += [(offset, 'c"') for offset, token in literals
                     if token.startswith("c") and not code[offset - 1:offset].isidentifier()]
        boundary = relative in C_STRING_BOUNDARY_FILES
        interface = c_string_interface_spans(code, relative) if boundary else []
        reported = set()
        for offset, kind in sorted(findings):
            if boundary:
                if not any(start <= offset < end for start, end in interface):
                    continue
                kind = f"pub {kind}"
            if kind in reported:
                continue
            reported.add(kind)
            line = code.count("\n", 0, offset) + 1
            rows.append(f"{relative}:{line}: {kind}")
    return "\n".join(rows) + ("\n" if rows else "")


def scan_single_mod_dir(root, deadline):
    """Single-concept modules use a file; crate roots are exempt (top-level context directories and each standalone
    crate's `src/`)."""
    source = root / "src"
    crate_roots = {path for path in (root / "crates").glob("*/src") if path.is_dir()}
    rows = []
    for path in sorted(path for tree in SOURCE_TREES for path in (root / tree).rglob("mod.rs")):
        if time.monotonic() >= deadline:
            raise TimeoutError("single-mod-dir scanner deadline exceeded")
        directory = path.parent
        if not path.is_file() or directory in (source, *crate_roots) or directory.parent == source:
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
    for path in rust_sources(root):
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
    (declared but not imported, or imported but not declared). Standalone crates are outside the matrix: only their
    listed users may declare one (`<ctx>\tmanifest-edge\tsoma_tmux_ipc`), and each declares only what `STANDALONE_DEPS`
    grants it (`soma_runtime\tmanifest-edge\t<dep>`). Any member's tests may use `soma-test-harness`, but only test builds
    may reach it: as a dev-dependency, or as an optional dependency that the member's own `test-support` feature alone
    enables (`<ctx>\tharness-edge\tsoma_test_harness`, with the package name for members that are not contexts,
    whole-tree packages included). A member outside the policy, a missing context or a missing crate root raises (ERROR).
    """
    def context_of(package):
        """The context a `soma-<ctx>` package compiles (`soma-tmux-transport` → `tmux_transport`), else None."""
        if package in WHOLE_TREE_PACKAGES or package in STANDALONE_PACKAGES or not package.startswith("soma-"):
            return None
        return package.removeprefix("soma-").replace("-", "_")

    def test_build_only(package, dependency):
        """Whether `dependency` reaches only the package's test builds or other packages' tests through `test-support`.

        An optional dependency is enabled by every feature that names it (`dep:x`, `x`, or `x/feature`; `x?/feature`
        does not enable it); an implicit feature named after it counts as a second one."""
        if dependency["kind"] == "dev":
            return True
        if dependency["kind"] is not None or not dependency["optional"]:
            return False
        crate = dependency["rename"] or dependency["name"]
        enabling = {feature for feature, values in package["features"].items()
                    if any(value in (f"dep:{crate}", crate) or value.startswith(f"{crate}/") for value in values)}
        return enabling == {"test-support"}

    rows, seen = [], set()
    import_line = re.compile(r"^use (\w+)::(\w+);$", re.M)
    root_use = re.compile(r"^use (\w+)::", re.M)
    for package in cargo_metadata(root)["packages"]:
        name, dependencies = package["name"], package["dependencies"]
        rows.extend(f"{context_of(name) or name.replace('-', '_')}\tharness-edge\t{HARNESS_PACKAGE.replace('-', '_')}"
                    for dependency in dependencies
                    if dependency["name"] == HARNESS_PACKAGE and not test_build_only(package, dependency))
        if name in WHOLE_TREE_PACKAGES:
            continue
        if name in STANDALONE_PACKAGES:
            rows.extend(f"{name.replace('-', '_')}\tmanifest-edge\t{dependency['name'].replace('-', '_')}"
                        for dependency in dependencies
                        if dependency["name"] not in STANDALONE_DEPS[name] | {HARNESS_PACKAGE})
            continue
        context = context_of(name)
        if context not in ALLOWED_DEPS:
            raise ValueError(f"workspace member outside the dependency policy: {name}")
        seen.add(context)
        rows.extend(f"{context}\tmanifest-edge\t{standalone.replace('-', '_')}"
                    for standalone, users in STANDALONE_PACKAGES.items()
                    if context not in users and any(dependency["name"] == standalone for dependency in dependencies))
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
    for path in rust_sources(root):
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


def mask_rust_non_code(text, literals=None):
    """Blank comments and literals, preserving offsets/newlines (including nested comments and raw strings).

    When `literals` is a list, the start offset and opening token of every string, byte or char literal are appended to it.
    """
    chunks, cursor = [], 0
    while match := RUST_NON_CODE.search(text, cursor):
        end = match.end()
        if literals is not None and not match[0].startswith(("//", "/*")):
            literals.append((match.start(), match[0]))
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
    """Check all source/test/bench code, except the frozen parser implementation fixtures.

    Standalone crates are not scanned: inside the context tree `Result` means kernel's one-argument alias, so a bare
    two-argument `Result` reads as std shadowing it; a crate under `crates/` cannot see kernel and uses std's `Result`."""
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
    for path in rust_sources(root):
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


def test_module_spans(code, path):
    """(start, end) of every inline `#[cfg(test)] mod … { … }` in masked code; external `mod tests;` has no span."""
    return [(module.start(), delimited_end(code, module.end() - 1, f"test module: {path}"))
            for module in TEST_MODULE.finditer(code) if module[2] != ";"]


def production_sources(root, deadline, trees=("src",)):
    """Shared DDD scan input: no test modules, conventional test files, cfg(test) external module trees or test-only
    crates (`TEST_ONLY_TREES`).

    Context rules read `src/` only; the readability rules pass `SOURCE_TREES`."""
    sources, test_roots = {}, set()
    for path in sorted(path for tree in trees for path in (root / tree).rglob("*.rs")):
        if time.monotonic() >= deadline:
            raise TimeoutError("DDD scanner deadline exceeded")
        code = mask_rust_non_code(path.read_text(encoding="utf-8"))
        for module in TEST_MODULE.finditer(code):
            if module[2] == ";":
                base = path.parent if path.name in ("mod.rs", "lib.rs", "main.rs") else path.with_suffix("")
                test_roots.update((base / f"{module[1]}.rs", base / module[1]))
        # Replace backwards so offsets (and diagnostic line numbers) remain unchanged.
        for start, end in reversed(test_module_spans(code, path)):
            code = code[:start] + re.sub(r"[^\n]", " ", code[start:end]) + code[end:]
        sources[path] = code
    return {path.relative_to(root).as_posix(): code for path, code in sources.items()
            if not any(part in ("tests", "test_support") for part in path.relative_to(root).parts)
            and path.name not in ("tests.rs", "test_support.rs") and not path.name.endswith("_tests.rs")
            and not any(path == test or path.is_relative_to(test) for test in test_roots)
            and not any(path.is_relative_to(root / tree) for tree in TEST_ONLY_TREES)}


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
    """Index existing file/directory module prefixes using the same ownership table as source files, plus the crate-root
    aliases of standalone crates."""
    modules = dict(CRATE_ROOT_ALIASES)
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
    stays with the trait. Unknown or homonym type names are skipped rather than guessed.

    Names resolve within one source tree: the context tree is one, and each crate under `crates/` is its own, so a
    crate's types never resolve to a homonym in another tree."""
    sources = production_sources(root, deadline, SOURCE_TREES)
    types, traits = {}, {}
    for filename, code in sources.items():
        tree = source_tree_of(filename)
        for definition in TYPE_DEFINITION.finditer(code):
            types.setdefault((tree, definition[1]), set()).add(filename)
        for definition in TRAIT_DEFINITION.finditer(code):
            traits.setdefault((tree, definition[1]), set()).add(filename)
    rows = []
    for filename, code in sources.items():
        if time.monotonic() >= deadline:
            raise TimeoutError("DDD scanner deadline exceeded")
        tree = source_tree_of(filename)
        for offset, trait, target in impl_heads(code):
            homes = types.get((tree, target), set())
            if len(homes) != 1 or filename in homes:
                continue
            if trait is not None and filename in traits.get((tree, trait), set()):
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
    for filename, code in production_sources(root, deadline, SOURCE_TREES).items():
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


PUBLIC_API_ITEM = re.compile(
    r"^[ \t]*pub\s+(?:(?:const|async|unsafe)\s+)*(?P<kind>fn|struct|enum|trait|type|const|static)\s+"
    r"(?P<name>[A-Za-z_]\w*)",
    re.MULTILINE,
)
TRAIT_MEMBER_FN = re.compile(r"^[ \t]*(?:(?:const|async|unsafe)\s+)*fn\s+(?P<name>[A-Za-z_]\w*)", re.MULTILINE)
# A CommonMark opening fence: three or more backticks (whose info string has no backtick, else it is inline code) or
# three or more tildes. Leading indentation is allowed; an indented block is a rustdoc code block as well.
CODE_FENCE = re.compile(r"^\s*(?:`{3,}[^`]*|~{3,}.*)$")
DOC_ATTRIBUTE = re.compile(r"#\s*\[\s*doc\s*=\s*")


def rust_string_literal(text, offset):
    """The value and end offset of the Rust string literal starting at `offset` (`"…"`, `r"…"`, `r#"…"#`, optionally
    `b`/`c`-prefixed), or None. Escapes in non-raw literals are decoded the way Rust does for the common forms."""
    match = re.compile(r'[bc]?(?:r(?P<hashes>#*))?"').match(text, offset)
    if match is None:
        return None
    if match["hashes"] is not None:
        closing = '"' + match["hashes"]
        end = text.find(closing, match.end())
        if end < 0:
            return None
        return text[match.end():end], end + len(closing)
    body = re.compile(r'(?:[^"\\]|\\.)*', re.DOTALL).match(text, match.end())
    if text[body.end():body.end() + 1] != '"':
        return None
    # A backslash-newline continuation drops the newline and the next line's leading whitespace, as in Rust.
    raw = re.sub(r"\\\n\s*", "", body[0])
    return raw.encode("utf-8").decode("unicode_escape", errors="replace"), body.end() + 1


def doc_attribute_lines(original_text):
    """{first line index: (last line index, value lines)} of every `#[doc = "…"]` attribute in the file."""
    attributes = {}
    for match in DOC_ATTRIBUTE.finditer(original_text):
        literal = rust_string_literal(original_text, match.end())
        if literal is None:
            continue
        value, end = literal
        first, last = original_text.count("\n", 0, match.start()), original_text.count("\n", 0, end)
        attributes[first] = (last, value.split("\n"))
    return attributes


def doc_text(original_lines, attributes, line_index, doc_attributes):
    """The doc comment of the item at `line_index`, top to bottom with comment markers removed: its `///` lines,
    `/** … */` blocks and `#[doc = "…"]` attributes (`doc_attributes`, from `doc_attribute_lines`), walking up over
    other attributes and plain comments as `has_doc` does."""
    lines = []
    ends = {last: first for first, (last, _) in doc_attributes.items()}
    index = line_index - 1
    while index >= 0:
        text = original_lines[index].strip()
        if index in ends:
            first = ends[index]
            lines.extend(reversed(doc_attributes[first][1]))
            index = first - 1
            continue
        if text.startswith("///") and not text.startswith("////"):
            lines.append(text[3:])
            index -= 1
            continue
        if text.endswith("*/") and not text.startswith("//"):
            # Walk to the comment's opening line; only `/**` (not `/*` or `/***`) is a doc comment.
            block = [text]
            while "/*" not in original_lines[index] and index > 0:
                index -= 1
                block.append(original_lines[index].strip())
            opening = block[-1]
            if opening.startswith("/**") and not opening.startswith("/***"):
                for line in block:
                    line = line.removeprefix("/**").removesuffix("*/").strip()
                    lines.append(line.removeprefix("*") if line.startswith("*") else line)
            index -= 1
            continue
        if index in attributes or text.startswith("//"):
            index -= 1
            continue
        break
    return list(reversed(lines))


def has_code_example(doc):
    """Whether a doc comment contains a fenced code block: a line that is an opening backtick or tilde fence."""
    return any(CODE_FENCE.match(line) for line in doc)


def scan_doc_examples(root, deadline):
    """Public API of the standalone crates (`crates/*/src`) whose docs carry no fenced code example.

    Covers every `pub` (exactly `pub`, not `pub(crate)`) fn, struct, enum, trait, type, const and static outside trait
    impls (their contract is the trait's), every member fn of a `pub` trait (public without the keyword), and every
    `#[macro_export]` macro. Items are found in masked code, so comments and test modules never count; `test_support`
    is not API. The rustdoc lint `missing_doc_code_examples` cannot serve here: it skips items defined in private
    modules and re-exported, which is how these crates are laid out (docs/slots-design.md §2.5)."""
    rows = []
    for filename, code in production_sources(root, deadline, ("crates",)).items():
        if Path(filename).name == "test_support.rs":
            continue
        original_text = (root / filename).read_text(encoding="utf-8")
        original = original_text.split("\n")
        blocks, attributes = item_blocks(code), attribute_lines(code)
        doc_attributes = doc_attribute_lines(original_text)

        def report(offset, item):
            line = code.count("\n", 0, offset)
            if not has_code_example(doc_text(original, attributes, line, doc_attributes)):
                rows.append(f"{filename}:{line + 1}: {item}")

        public_traits = set()
        for match in PUBLIC_API_ITEM.finditer(code):
            block = enclosing_block(blocks, match.start())
            if block is not None and block[3] == "trait-impl":
                continue
            if match["kind"] == "trait":
                public_traits.add(match["name"])
            qualified = match["name"] if block is None else f"{block[2]}::{match['name']}"
            report(match.start(), f"{match['kind']} {qualified}")
        for block in blocks:
            if block[3] != "trait" or block[2] not in public_traits:
                continue
            for match in TRAIT_MEMBER_FN.finditer(code, block[0], block[1]):
                if enclosing_block(blocks, match.start()) == block:
                    report(match.start(), f"fn {block[2]}::{match['name']}")
        for match in EXPORTED_MACRO.finditer(code):
            report(match.start(), f"macro {match[1]}")
    return "\n".join(rows) + ("\n" if rows else "")


POINTER_TO_INTEGER = re.compile(
    r"\.addr\(\)|\.expose_provenance\(\)|\bas\s+\*(?:const|mut)\s+[\w:<>]+\s*\)*\s*as\s+(?:usize|u64)\b"
    r"|\bptr::from_(?:ref|mut)\([^;]*?\)\s+as\s+(?:usize|u64)\b"
)


def formats_pointer(value):
    """Whether a format string has a placeholder with the pointer trait, `{…:…p}` (fill, width and `#` included);
    `{{` and `}}` are escaped braces, not placeholders."""
    index = 0
    while index < len(value):
        if value.startswith(("{{", "}}"), index):
            index += 2
            continue
        if value[index] != "{":
            index += 1
            continue
        end = value.find("}", index)
        if end < 0:
            return False
        argument, colon, spec = value[index + 1:end].partition(":")
        if colon and spec.endswith("p"):
            return True
        index = end + 1
    return False


def scan_address_identity(root, deadline):
    """Production code that names an object by its memory address (docs/slots-design.md §6): a placeholder with the
    pointer trait (`{:p}`, `{x:016p}`, in plain or raw strings; see `formats_pointer`), or a pointer turned into an
    integer (`.addr()`, `.expose_provenance()`, `as *const T as usize` with or without parentheses,
    `ptr::from_ref(x) as usize`). Rust values move; identity comes from typed keys. Rows are
    `file:line: kind <the trimmed source line>`, so moving a line keeps its identity but editing it does not."""
    rows = []
    for relative in sorted(production_sources(root, deadline, SOURCE_TREES)):
        if time.monotonic() >= deadline:
            raise TimeoutError("address-identity scanner deadline exceeded")
        path = root / relative
        text = path.read_text(encoding="utf-8")
        literals = []
        code = mask_rust_non_code(text, literals)
        spans = test_module_spans(code, path)
        lines = text.split("\n")
        findings = [(match.start(), "pointer-integer") for match in POINTER_TO_INTEGER.finditer(code)]
        for offset, _ in literals:
            literal = rust_string_literal(text, offset)
            if literal is not None and formats_pointer(literal[0]):
                findings.append((offset, "pointer-format"))
        for offset, kind in sorted(findings):
            if any(start <= offset < end for start, end in spans):
                continue
            line = text.count("\n", 0, offset)
            rows.append(f"{relative}:{line + 1}: {kind} {lines[line].strip()}")
    return "\n".join(rows) + ("\n" if rows else "")


SLOT_TABLE_FIELD = re.compile(r"^\s*(?P<field>\w+)\s*:\s*(?:SlotMap|CompanionSlots|PinnedOwners|WindowOwners)\s*<")
STRUCT_BODY = re.compile(r"\bstruct\s+(?P<name>\w+)(?:\s*<[^{;]*?>)?\s*(?:where[^{;]*)?\{")


def scan_slot_wrapper(root, deadline):
    """Types whose only content is one slot table and whose every inherent method just forwards to it
    (docs/slots-design.md §6): a second name for the table's API with no invariant of its own. Wrappers that add
    an index, a count or a borrow boundary (`RefCell`) are not findings. Rows are `file:line: struct Name`."""
    rows = []
    for filename, code in production_sources(root, deadline, SOURCE_TREES).items():
        blocks = item_blocks(code)
        for match in STRUCT_BODY.finditer(code):
            body = code[match.end():delimited_end(code, match.end() - 1, "struct body") - 1]
            fields = [field for field in re.sub(r"<[^<>]*>", "", re.sub(r"<[^<>]*>", "", body)).split(",")
                      if field.strip()]
            table = SLOT_TABLE_FIELD.match(body)
            if len(fields) != 1 or table is None:
                continue
            # One call chain on the table, as a tail expression or as a single statement (`;` changes nothing).
            forward = re.compile(
                rf"^self\s*\.\s*{table['field']}(?:\s*\.\s*\w+\s*(?:::<[^>]*>)?\s*\([^;{{}}]*\))+\s*;?$"
            )
            methods = []
            for block in blocks:
                if block[3] != "impl" or block[2] != match["name"]:
                    continue
                for function in re.finditer(r"\bfn\s+\w+", code[block[0]:block[1]]):
                    extent = function_extent(code, block[0] + function.end())
                    if extent is not None:
                        methods.append(code[extent[0] + 1:extent[1] - 1].strip())
            if methods and all(forward.match(method) for method in methods):
                rows.append(f"{filename}:{code.count(chr(10), 0, match.start()) + 1}: struct {match['name']}")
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
                    "field-privacy", "c-strings", "doc-examples", "address-identity", "slot-wrapper"):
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
            elif rule == "c-strings":
                output = scan_c_strings(root, min(deadline, time.monotonic() + 60))
            elif rule in ("layer-deps", "foreign-impl", "impl-placement", "doc-gap", "fn-complexity", "port-shape",
                          "doc-examples", "address-identity", "slot-wrapper"):
                scan = {"layer-deps": scan_layer_deps, "foreign-impl": scan_foreign_impl,
                        "impl-placement": scan_impl_placement, "doc-gap": scan_doc_gap,
                        "fn-complexity": scan_fn_complexity, "port-shape": scan_port_shape,
                        "doc-examples": scan_doc_examples, "address-identity": scan_address_identity,
                        "slot-wrapper": scan_slot_wrapper}[rule]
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
