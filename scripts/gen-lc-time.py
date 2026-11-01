#!/usr/bin/env python3
"""Generate crates/soma-time/src/lc_time/data.rs: pure-rust-locales' LC_TIME fields for every `Locale`, without pointers.

The crate's own tables are arrays of `&str`, which ld.so relocates page by page at every exec although a process
uses one locale. The generated module keeps one text blob, integer string offsets and per-locale string ids, so the
data lands in read-only sections that need no relocation. `soma_time`'s `lc_time` reads it, and its tests compare every
field of every locale against the crate.

usage: scripts/gen-lc-time.py [--source <pure-rust-locales/src/lib.rs>] [--output <file>]
Without --source the crate is located with `cargo metadata`; the output is formatted with rustfmt.
"""

import argparse
import json
import re
import subprocess
import sys
import unicodedata
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUTPUT = ROOT / "crates/soma-time/src/lc_time/data.rs"
CRATE = "pure-rust-locales"

# Field name in the crate, record field, shape: "fixed:N" (array of N strings), "opt:N" (optional array),
# "list" (optional variable-length list), "str" and "opt-str".
FIELDS = [
    ("ABDAY", "abday", "fixed:7"),
    ("DAY", "day", "fixed:7"),
    ("ABMON", "abmon", "fixed:12"),
    ("MON", "mon", "fixed:12"),
    ("AB_ALT_MON", "ab_alt_mon", "opt:12"),
    ("ALT_MON", "alt_mon", "opt:12"),
    ("AM_PM", "am_pm", "fixed:2"),
    ("ALT_DIGITS", "alt_digits", "list"),
    ("ERA", "era", "list"),
    ("D_T_FMT", "d_t_fmt", "str"),
    ("D_FMT", "d_fmt", "str"),
    ("T_FMT", "t_fmt", "str"),
    ("T_FMT_AMPM", "t_fmt_ampm", "str"),
    ("ERA_D_T_FMT", "era_d_t_fmt", "opt-str"),
    ("ERA_D_FMT", "era_d_fmt", "opt-str"),
    ("ERA_T_FMT", "era_t_fmt", "opt-str"),
]
# Text pieces per `concat!` argument, so the generated source keeps short lines.
PIECE_BYTES = 72


def trace(message):
    print(f"[gen-lc-time] {message}", file=sys.stderr)


def crate_source():
    """The locked pure-rust-locales source, as Cargo resolved it for this workspace."""
    metadata = subprocess.run(
        ["cargo", "metadata", "--locked", "--format-version", "1"],
        cwd=ROOT,
        check=True,
        capture_output=True,
        text=True,
    )
    for package in json.loads(metadata.stdout)["packages"]:
        if package["name"] == CRATE:
            return Path(package["manifest_path"]).parent / "src/lib.rs", package["version"]
    raise SystemExit(f"{CRATE} is not in the workspace's dependency graph")


def unescape(literal):
    """Decode the body of a Rust string literal (the crate uses \\u{..}, \\\\, \\" and the C-style escapes)."""
    simple = {"n": "\n", "t": "\t", "r": "\r", "0": "\0", "\\": "\\", '"': '"', "'": "'"}

    def decode(match):
        if match.group(1) is not None:
            return chr(int(match.group(1), 16))
        return simple[match.group(2)]

    return re.sub(r"\\u\{([0-9a-fA-F]+)\}|\\(.)", decode, literal)


def string_literals(value):
    return [unescape(body) for body in re.findall(r'"((?:[^"\\]|\\.)*)"', value)]


def parse_crate(text):
    """Locale identifiers in declaration order, their display names, and each locale's LC_TIME source block."""
    enum = re.search(r"^pub enum Locale \{\n(.*?)^\}", text, re.S | re.M)
    variants = re.findall(r"^    ([A-Za-z_0-9]+),$", enum.group(1), re.M)
    display = re.search(r"impl core::fmt::Display for Locale \{(.*?)^\}", text, re.S | re.M)
    names = dict(re.findall(r'Locale::([A-Za-z_0-9]+) => "([^"]+)"', display.group(1)))
    modules = dict(re.findall(r"^pub mod ([A-Za-z_0-9]+) \{\n(.*?)^\}\n", text, re.S | re.M))
    return variants, names, modules


def lc_time_block(modules, variant):
    body = modules[variant]
    alias = re.search(r"^    pub use super::([A-Za-z_0-9]+)::LC_TIME;$", body, re.M)
    if alias:
        return lc_time_block(modules, alias.group(1))
    block = re.search(r"^    pub mod LC_TIME \{\n(.*?)^    \}$", body, re.S | re.M)
    if block is None:
        raise SystemExit(f"{variant}: no LC_TIME module")
    return block.group(1)


def field_values(variant, block):
    """Each field as None or a list of strings, checked against its expected shape."""
    values = {}
    for field, _, shape in FIELDS:
        found = re.search(rf"^        pub const {field}: [^=]+= (.*);$", block, re.M)
        if found is None:
            raise SystemExit(f"{variant}: no LC_TIME::{field}")
        value = found.group(1)
        if value == "None":
            if not shape.startswith(("opt", "list")):
                raise SystemExit(f"{variant}: {field} is None")
            values[field] = None
            continue
        strings = string_literals(value)
        if shape.startswith(("fixed:", "opt:")):
            expected = int(shape.split(":")[1])
            if len(strings) != expected:
                raise SystemExit(f"{variant}: {field} has {len(strings)} strings, expected {expected}")
        elif shape.endswith("str") and len(strings) != 1:
            raise SystemExit(f"{variant}: {field} is not one string: {value}")
        values[field] = strings
    return values


def rust_literal(text):
    out = []
    for char in text:
        if char == "\\":
            out.append("\\\\")
        elif char == '"':
            out.append('\\"')
        elif char != " " and unicodedata.category(char)[0] in "CZ":
            # Controls, format characters and non-ASCII spaces are invisible in source; spell them out.
            out.append(f"\\u{{{ord(char):x}}}")
        else:
            out.append(char)
    return '"' + "".join(out) + '"'


def generate(variants, names, modules, version):
    ids = {}
    strings = []
    lists = []

    def string_id(text):
        if text not in ids:
            ids[text] = len(strings)
            strings.append(text)
        return ids[text]

    records = []
    for variant in variants:
        values = field_values(variant, lc_time_block(modules, variant))
        fields = []
        for field, name, shape in FIELDS:
            value = values[field]
            if shape.startswith("fixed:"):
                rendered = "[" + ", ".join(str(string_id(text)) for text in value) + "]"
            elif shape.startswith("opt:"):
                rendered = "None" if value is None else "Some([" + ", ".join(str(string_id(t)) for t in value) + "])"
            elif shape == "list":
                if value is None:
                    rendered = "None"
                else:
                    start = len(lists)
                    lists.extend(string_id(text) for text in value)
                    rendered = f"Some({start}..{len(lists)})"
            elif shape == "str":
                rendered = str(string_id(value[0]))
            else:
                rendered = "None" if value is None else f"Some({string_id(value[0])})"
            fields.append(f"        {name}: {rendered},")
        records.append(f"    // {names[variant]}\n    LcTimeRecord {{\n" + "\n".join(fields) + "\n    },")
    if len(strings) >= 1 << 16 or len(lists) >= 1 << 16:
        raise SystemExit(f"ids no longer fit u16: {len(strings)} strings, {len(lists)} list entries")

    bounds = [0]
    for text in strings:
        bounds.append(bounds[-1] + len(text.encode()))
    pieces = []
    current = ""
    for text in strings:
        if current and len((current + text).encode()) > PIECE_BYTES:
            pieces.append(current)
            current = ""
        current += text
    pieces.append(current)

    trace(f"{len(variants)} locales, {len(strings)} distinct strings, {bounds[-1]} text bytes, {len(lists)} list ids")
    return "\n".join(
        [
            f"//! LC_TIME fields of `{CRATE}` {version} for every `Locale`, held without pointers (see `mod.rs`).",
            "//! Generated by `scripts/gen-lc-time.py`; do not edit.",
            "",
            "use super::LcTimeRecord;",
            "",
            "/// Every distinct string, concatenated: string `i` is `TEXT[BOUNDS[i]..BOUNDS[i + 1]]`. A `static`, so the",
            "/// blob is linked once; its reference is the module's only relocation.",
            "pub(super) static TEXT: &str = concat!(",
            *(f"    {rust_literal(piece)}," for piece in pieces),
            ");",
            "",
            "/// Where each string starts in `TEXT`, then where the last one ends.",
            f"pub(super) static BOUNDS: [u32; {len(bounds)}] = [{', '.join(map(str, bounds))}];",
            "",
            "/// String ids of the variable-length fields (`ALT_DIGITS`, `ERA`); records hold ranges of this.",
            f"pub(super) static LISTS: [u16; {len(lists)}] = [{', '.join(map(str, lists))}];",
            "",
            "/// One record per `Locale`, in declaration order, so `locale as usize` selects it.",
            f"pub(super) static RECORDS: [LcTimeRecord; {len(records)}] = [",
            *records,
            "];",
            "",
            "#[cfg(test)]",
            "pub(super) mod names {",
            "    /// Locale names in `RECORDS` order, to check the records against the crate.",
            f"    pub(crate) const NAMES: [&str; {len(variants)}] = [",
            f"        {', '.join(rust_literal(names[v]) for v in variants)}",
            "    ];",
            "}",
            "",
        ]
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--source", type=Path)
    parser.add_argument("--output", type=Path, default=OUTPUT)
    arguments = parser.parse_args()
    if arguments.source:
        source, version = arguments.source, "(given source)"
    else:
        source, version = crate_source()
    trace(f"reading {source} (version {version})")
    variants, names, modules = parse_crate(source.read_text(encoding="utf-8"))
    missing = [variant for variant in variants if variant not in names or variant not in modules]
    if missing:
        raise SystemExit(f"locales without a display name or module: {missing}")
    arguments.output.write_text(generate(variants, names, modules, version), encoding="utf-8")
    trace(f"wrote {arguments.output}; formatting")
    subprocess.run(["rustfmt", "--edition", "2024", str(arguments.output)], cwd=ROOT, check=True)
    trace("done")


if __name__ == "__main__":
    main()
