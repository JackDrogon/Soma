#!/usr/bin/env python3
"""tmux protocol boundary rules decided from compiler facts (docs/tmux-ipc-design.md §1, §6).

Usage: python3 tests/source/ipc_boundary.py [--root REPO] [--run-root ABS_PATH] [--only RULE,...]

The compiler prints typed HIR (`-Zunpretty=hir,typed`): every expression carries the type rustc inferred for it. That
is done for every build the repository checks — the whole tree without `cfg(test)` (soma-reach) and each context
crate's unit-test build, without and with the `usdt-probes` feature, without and with the resource-probe cfg. Then:

- handle-flow: no expression in a module outside the endpoints has a type that is, or contains, a type of the tmux
  transport or protocol. However an endpoint API is shaped (returns, callbacks, aliases, traits, generics, defaults,
  feature-gated items), a non-endpoint use of a handle shows up here as the type of some expression.
- protocol-boundary: source outside the endpoints (production and tests) never names the transport or protocol
  (paths, names declared only there), never calls the semantic operations of design §5.3, and never glob-imports
  an endpoint module; spelling is normalized first (`r#`, `use` tree leaves and renames, glob targets).

Findings ratchet against tests/source/known/<rule>.txt like check.py. Exit codes: 0 = PASS, 1 = FAIL, 2 = ERROR.
"""

import argparse
import concurrent.futures
from dataclasses import dataclass
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check  # noqa: E402

RULES = ("handle-flow", "protocol-boundary")
PROTOCOL_CRATE = check.PROTOCOL_PACKAGE.replace("-", "_")
TRANSPORT = "tmux_transport"
# Operations whose capability is not visible in any type (design §5.3): non-endpoint code must not call them.
SEMANTIC_OPERATIONS = {"close_loss_peer", "dispatch_peer_turn", "service_peer", "read_peer"}
# Within app only the driver and the process roles are endpoints (check.ENDPOINT_APP_FILES as modules).
ENDPOINT_APP_MODULES = {"driver", "role"}
PROBE_CFG = "soma_internal_resource_probe"
CARGO_TIMEOUT = 220
TYPE_DECLARATION = re.compile(r"^\s*(?:struct|enum|union|trait|type)\s+(\w+)")
NAME_DECLARATION = re.compile(r"^\s*(?:struct|enum|union|trait|type|const|static)\s+(\w+)")
ENUM_OPEN = re.compile(r"^( *)enum (\w+)\b.*\{$")
# rustc prints each variant on its own line one level inside the enum: `Name,`, `Name(..),` or `Name {`.
VARIANT = re.compile(r"^\s*(\w+)\s*(?:,|\(|\{)")
MODULE_OPEN = re.compile(r"^( *)mod (\w+) \{$")
QUALIFIED_NAME = re.compile(r"\b((?:\w+::)*)(\w+)\b")


def trace(message):
    print(f"TRACE {message}", file=sys.stderr, flush=True)


def endpoint_module(path):
    """Whether a module path (top-level context first) lies inside an endpoint."""
    if not path or path[0] not in check.TMUX_IPC_USERS:
        return False
    return path[0] != "app" or (len(path) > 1 and path[1] in ENDPOINT_APP_MODULES)


def checked_module(path):
    """Non-endpoint context modules; the crate-root fixtures (src/test_support.rs and such) are not contexts."""
    return bool(path) and path[0] in check.ALLOWED_DEPS and not endpoint_module(path)


HIR_NON_CODE = re.compile(r'"(?:\\.|[^"\\])*"|//.*$')


def modules(lines):
    """Yield (module path, code) for printed HIR, with comments and string literals blanked: modules open as
    `mod name {` and close at the same indent."""
    stack = []
    for raw in lines:
        line = HIR_NON_CODE.sub('""', raw)
        opened = MODULE_OPEN.match(line)
        if opened:
            stack.append((len(opened[1]), opened[2]))
            yield [name for _, name in stack], line
            continue
        if stack and line.rstrip() == " " * stack[-1][0] + "}":
            yield [name for _, name in stack], line
            stack.pop()
            continue
        yield [name for _, name in stack], line


@dataclass
class Inventory:
    """What the transport and the protocol define, taken from the compiler's printout of them."""

    types: set  # types a value can have
    names: set  # every declared type, trait, alias, const and static name


def items(hir):
    """Yield (module path, line) for module-level item lines only: declarations inside function bodies (macro
    expansions such as `tokio::select!`'s, local helpers) are not items other code can name."""
    for path, line in modules(hir):
        if len(line) - len(line.lstrip(" ")) == 4 * len(path):
            yield path, line


def inventory(unit_hir, protocol_hir, unit_declarations):
    """Transport and protocol declarations come from the standalone crates' HIR (`protocol_hir`, both crates printed
    together; docs/transport-extraction-design.md §3.6); a `tmux_transport` module inside the unit HIR still counts, as
    in the hand-written fixtures. A name counts for the naming rule only when nothing else in the tree declares it."""
    types, names = set(), set()
    declared = [line for path, line in items(unit_hir) if path[:1] == [TRANSPORT]]
    # `message::*` are plain payload values with common names (Ready, Shell, Command): code outside the endpoints can
    # reach them only by depending on the crate (crate-manifest) or writing its path (the path rule), so they are
    # neither handles nor names worth banning.
    declared += [line for path, line in items(protocol_hir) if path[:1] != ["message"]]
    for line in declared:
        if match := TYPE_DECLARATION.match(line):
            types.add(match[1])
        if match := NAME_DECLARATION.match(line):
            names.add(match[1])
    return Inventory(types, names - unit_declarations)


def declarations_elsewhere(unit_hir):
    """Names declared in the tree outside the transport: items, and the variants of item enums (a variant such as
    `OwnerFamily::Peer` is that context's own name, not the transport's `Peer`)."""
    names = set()
    enum_indent = None
    for path, line in modules(unit_hir):
        if path[:1] == [TRANSPORT]:
            continue
        indent = len(line) - len(line.lstrip(" "))
        if enum_indent is not None:
            if line.rstrip() == " " * enum_indent + "}":
                enum_indent = None
            elif indent == enum_indent + 4 and (variant := VARIANT.match(line)):
                names.add(variant[1])
            continue
        if indent != 4 * len(path):
            continue
        if match := NAME_DECLARATION.match(line):
            names.add(match[1])
        if opened := ENUM_OPEN.match(line):
            enum_indent = len(opened[1])
    return names


def is_transport_path(prefix, name, types):
    """A printed type name is a transport one: unqualified means rustc found it unique, so it is ours when listed;
    qualified means it shares the name with something else, so the path decides."""
    if name not in types:
        return False
    if not prefix:
        return True
    return f"{TRANSPORT}::" in prefix or prefix.startswith(f"{PROTOCOL_CRATE}::")


def annotated_types(line):
    """The compiler-printed type of each `(expr as Type)` annotation on a line; everything else in the printout is
    source as written (item names, signatures, paths), which the naming rule covers."""
    for marker in re.finditer(r" as ", line):
        depth, end = 0, len(line)
        for index in range(marker.end(), len(line)):
            character = line[index]
            if character == ">" and line[index - 1] == "-":
                continue  # the arrow of a function type
            if character in "(<[{":
                depth += 1
            elif character in ")>]}":
                if depth == 0:
                    end = index
                    break
                depth -= 1
        yield line[marker.end():end]


def scan_handle_flow(hirs, types):
    """`<module path>\t<type>` for each non-endpoint module where some expression's type holds a transport type."""
    rows = set()
    for hir in hirs:
        for path, line in modules(hir):
            if not checked_module(path):
                continue
            for annotation in annotated_types(line):
                for match in QUALIFIED_NAME.finditer(annotation):
                    if is_transport_path(match[1], match[2], types):
                        rows.add(f"{'::'.join(path)}\t{match[2]}")
    return "".join(f"{row}\n" for row in sorted(rows))


USE_TOKEN = re.compile(r"\w+|::|[{},*]")


def use_paths(tree):
    """Expand a `use` tree into its paths (segment lists); a glob ends with `*`, a rename keeps the source name."""
    tokens, paths = USE_TOKEN.findall(tree), []

    def parse(position, prefix):
        segments = list(prefix)
        while position < len(tokens):
            token = tokens[position]
            if token == "{":
                position += 1
                while tokens[position] != "}":
                    position = parse(position, segments)
                    if tokens[position] == ",":
                        position += 1
                return position + 1
            if token == "*":
                paths.append([*segments, "*"])
                return position + 1
            if token in (",", "}"):
                break
            if token == "as":
                paths.append(segments)
                return position + 2
            if token != "::":
                segments.append(token)
            position += 1
        if len(segments) > len(prefix):
            paths.append(segments)
        return position

    position = 0
    while position < len(tokens):
        position = parse(position, [])
        if position < len(tokens) and tokens[position] == ",":
            position += 1
    return paths


def module_of(name):
    """Module path of a source file under src/: `src/format/jobs/job.rs` → [format, jobs, job]."""
    parts = name.removeprefix("src/").removesuffix(".rs").split("/")
    return parts[:-1] if parts[-1] == "mod" else parts


def resolve(segments, module):
    """Absolute module path of a `use` path written inside `module`, or None when it leaves this crate."""
    first = segments[0]
    if first == "crate":
        absolute, rest = [], segments[1:]
    elif first == "self":
        absolute, rest = list(module), segments[1:]
    elif first == "super":
        absolute, rest = list(module), segments
        while rest and rest[0] == "super":
            absolute, rest = absolute[:-1], rest[1:]
    elif first.startswith("soma_") and len(segments) > 1 and segments[1] == first.removeprefix("soma_"):
        absolute, rest = [], segments[1:]
    else:
        return None
    return absolute + [segment for segment in rest if segment != "self"]


def references(code, module):
    """Every way the masked `code` of `module` mentions an identifier: plain tokens, members (`.name`, `::name`, and
    `use` leaves, renamed or not), and the absolute targets of glob imports."""
    code = re.sub(r"\br#(\w)", r"\1", code)
    tokens = set(re.findall(r"\b\w+\b", code))
    members = set(re.findall(r"(?:\.|::)\s*(\w+)\b", code))
    blocks = [(match.start(), check.delimited_end(code, match.end() - 1, f"mod {match[1]}"), match[1])
              for match in re.finditer(r"\bmod\s+(\w+)\s*\{", code)]
    globs = set()
    for declaration in check.USE_DECLARATION.finditer(code):
        inline = [name for start, end, name in sorted(blocks) if start < declaration.start() < end]
        for segments in use_paths(declaration[1]):
            if segments[-1] != "*":
                members.add(segments[-1])
                continue
            absolute = resolve(segments[:-1], module + inline)
            if absolute is not None:
                globs.add(tuple(absolute))
    return tokens, members, globs


def scan_protocol_boundary(root, names, deadline):
    """`<file>\t<kind>\t<name>` for each mention outside the endpoints: `path` (the transport or protocol crate or
    module), `name` (a name only the transport or protocol declares), `member` (a §5.3 semantic operation), `glob`
    (a glob import of an endpoint module)."""
    paths = {TRANSPORT, f"soma_{TRANSPORT}", PROTOCOL_CRATE}
    rows = set()
    for path in sorted((root / "src").rglob("*.rs")):
        if time.monotonic() >= deadline:
            raise TimeoutError("protocol-boundary scanner deadline exceeded")
        # Files directly under src/ are crate roots and their fixtures; src/<ctx>/lib.rs is Cargo wiring,
        # governed by crate-manifest.
        if path.parent == root / "src" or (path.name == "lib.rs" and path.parent.parent == root / "src"):
            continue
        name = path.relative_to(root).as_posix()
        context = check.context_for_source(name)
        if context in check.TMUX_IPC_USERS and (context != "app" or name.startswith(check.ENDPOINT_APP_FILES)):
            continue
        tokens, used, globs = references(check.mask_rust_non_code(path.read_text(encoding="utf-8")), module_of(name))
        rows.update(f"{name}\tpath\t{token}" for token in tokens & paths)
        rows.update(f"{name}\tname\t{token}" for token in tokens & names)
        rows.update(f"{name}\tmember\t{member}" for member in used & SEMANTIC_OPERATIONS)
        rows.update(f"{name}\tglob\tcrate::{'::'.join(target)}" for target in globs if endpoint_module(list(target)))
    return "".join(f"{row}\n" for row in sorted(rows))


WHOLE_TREE = "soma-reach"


@dataclass(frozen=True)
class Configuration:
    """One checked build: a package, with or without `cfg(test)`, the `usdt-probes` feature and the resource-probe cfg."""

    test: bool
    usdt: bool
    probe: bool
    package: str = WHOLE_TREE

    @property
    def label(self):
        flags = "-".join(("test" if self.test else "lib", "usdt" if self.usdt else "default",
                          "probe" if self.probe else "plain"))
        return f"{flags}-{self.package}" if self.test else flags

    @property
    def target(self):
        """Builds that differ only in `cfg(test)` or package share their dependency artifacts."""
        return f"ipc-boundary/{'usdt' if self.usdt else 'default'}-{'probe' if self.probe else 'plain'}"


def configurations(contexts, usdt_contexts):
    """soma-reach is the whole tree without `cfg(test)`; each context crate's unit-test build holds its own tests. A
    crate without a `usdt-probes` feature of its own compiles the same either way, so only those declaring it get a
    usdt test build."""
    builds = []
    for usdt in (False, True):
        for probe in (False, True):
            builds.append(Configuration(False, usdt, probe))
            builds += [Configuration(True, usdt, probe, package) for package in (usdt_contexts if usdt else contexts)]
    return builds


def context_packages(packages):
    """(context crates, those with a `usdt-probes` feature) among the workspace members in `cargo metadata`."""
    contexts = [package for package in packages
                if package["name"].startswith("soma-") and package["name"] not in check.STANDALONE_PACKAGES
                and package["name"].removeprefix("soma-").replace("-", "_") in check.ALLOWED_DEPS]
    return (sorted(package["name"] for package in contexts),
            sorted(package["name"] for package in contexts if "usdt-probes" in package["features"]))


def typed_hir(root, target_root, package, configuration, log):
    """The compiler's typed HIR printout of `package` in one configuration, as lines."""
    environment = dict(os.environ, RUSTC_WRAPPER="", CARGO_TARGET_DIR=str(target_root / configuration.target))
    if configuration.probe:
        environment["RUSTFLAGS"] = f"--cfg {PROBE_CFG}"
    command = ["cargo", "rustc", "--locked", "-p", package, "--lib"]
    if configuration.test:
        # The test profile builds the lib as its unit-test harness (`--test`, so `cfg(test)`) with the package's
        # dev-dependencies and their features: the fixtures and the test harness crate exist only there.
        command += ["--profile", "test"]
    if configuration.usdt:
        command += ["--features", "usdt-probes"]
    command += ["--", "-Zunpretty=hir,typed"]
    trace(f"{configuration.label} {package}: {' '.join(command)}")
    started = time.monotonic()
    result = subprocess.run(command, cwd=root, env=environment, capture_output=True, timeout=CARGO_TIMEOUT,
                            check=False)
    log.write_bytes(result.stderr)
    trace(f"{configuration.label} {package}: exit {result.returncode} after {time.monotonic() - started:.1f}s")
    if result.returncode != 0:
        raise ValueError(f"typed HIR failed for {configuration.label} {package} (exit {result.returncode}); see {log}")
    lines = result.stdout.decode("utf-8").splitlines()
    # A test configuration built without the test harness would scan only production code.
    if configuration.test and not any("test::TestDescAndFn" in line for line in lines):
        raise ValueError(f"typed HIR of {configuration.label} {package} holds no unit tests; see {log}")
    return lines


def collect(root, run_root):
    """Typed HIR of every configuration (one worker per target directory), and of the standalone protocol and transport
    crates together: their declarations are the handles."""
    metadata = subprocess.run(["cargo", "metadata", "--format-version", "1", "--no-deps", "--locked", "--offline"],
                              cwd=root, capture_output=True, timeout=60, check=True)
    metadata = json.loads(metadata.stdout)
    target_root = Path(metadata["target_directory"])
    groups = {}
    for configuration in configurations(*context_packages(metadata["packages"])):
        groups.setdefault(configuration.target, []).append(configuration)

    def build_group(members):
        return [(member, typed_hir(root, target_root, member.package, member, run_root / f"hir-{member.label}.log"))
                for member in members]

    with concurrent.futures.ThreadPoolExecutor(max_workers=len(groups)) as workers:
        built = [pair for group in workers.map(build_group, groups.values()) for pair in group]
    protocol = typed_hir(root, target_root, check.PROTOCOL_PACKAGE, Configuration(False, False, False),
                         run_root / "hir-protocol.log")
    transport = typed_hir(root, target_root, check.TRANSPORT_PACKAGE, Configuration(False, False, False),
                          run_root / "hir-transport.log")
    return built, protocol + transport


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--root", type=Path, default=check.SOURCE.parents[1])
    parser.add_argument("--run-root")
    parser.add_argument("--only", help="comma-separated rule names (default: all)")
    args = parser.parse_args()
    selected = args.only.split(",") if args.only is not None else list(RULES)
    if any(rule not in RULES for rule in selected) or len(set(selected)) != len(selected):
        parser.error("--only requires unique rule names from: " + ",".join(RULES))
    root = args.root.resolve()
    try:
        run_root = check.new_run(root, args.run_root)
    except (OSError, ValueError) as error:
        print(f"ERROR {error}", file=sys.stderr)
        return 2

    # Step 1: compiler facts for every configuration; any failure leaves every rule without facts.
    try:
        built, protocol = collect(root, run_root)
        # The whole tree's declarations, test modules included, are spread over the builds.
        reach_hir = next(hir for configuration, hir in built if configuration.label == "lib-usdt-probe")
        elsewhere = set().union(*(declarations_elsewhere(hir) for _, hir in built))
        facts = inventory(reach_hir, protocol, elsewhere)
        types = set().union(*(inventory(hir, protocol, set()).types for _, hir in built))
        trace(f"inventory: {len(types)} transport/protocol types, {len(facts.names)} names only they declare")
    except (OSError, ValueError, KeyError, StopIteration, subprocess.SubprocessError) as error:
        print(f"ERROR building typed HIR: {error}", file=sys.stderr)
        built = None

    # Step 2: each rule, ratcheted like check.py.
    results = []
    for rule in selected:
        log = run_root / f"{rule}.log"
        found, new, stale = set(), set(), set()
        try:
            if built is None:
                raise ValueError("no typed HIR")
            known = check.known_entries((check.SOURCE / "known" / f"{rule}.txt").read_text(encoding="utf-8"))
            if rule == "handle-flow":
                output = scan_handle_flow([hir for _, hir in built], types)
            else:
                output = scan_protocol_boundary(root, facts.names, time.monotonic() + 60)
            log.write_text(output, encoding="utf-8")
            found = set(output.splitlines())
            new, stale = check.ratchet(rule, found, known)
            status = "FAIL" if new else "PASS"
            if stale:
                with log.open("a", encoding="utf-8") as raw:
                    raw.write("\nSTALE allowances (not a failure):\n" + "".join(f"{e}\n" for e in sorted(stale)))
        except (OSError, ValueError, KeyError, IndexError, TypeError, AttributeError, TimeoutError) as error:
            status = "ERROR"
            with log.open("a", encoding="utf-8") as raw:
                raw.write(f"\nERROR {error!r}\n")
        check.write_entries(run_root / f"{rule}.found", found)
        if new:
            check.write_entries(run_root / f"{rule}.new", new)
        results.append(status)
        print(f"RULE {rule} {status} findings={len(found)} new={len(new)} stale={len(stale)}", flush=True)
    status = "ERROR" if "ERROR" in results else "FAIL" if "FAIL" in results else "PASS"
    print(f"RESULT {status} rules={len(results)} failed={sum(r != 'PASS' for r in results)} run_root={run_root}")
    return {"PASS": 0, "FAIL": 1, "ERROR": 2}[status]


if __name__ == "__main__":
    sys.exit(main())
