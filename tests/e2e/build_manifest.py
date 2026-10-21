"""What a frozen resource-evidence build was made from, in one place.

A build manifest is the only thing that ties a receipt to real bytes. It names
the toolchain, profile, cfg and RUSTFLAGS the executables were produced under,
checksums every file that decides what those executables do, and checksums the
frozen artifacts themselves. A commit label may travel along as context; it is
never the claim.

One producer writes it and three consumers re-hash it -- the proof collector,
the probe checker and the acceptance comparator -- so that "built from HEAD"
cannot come to mean three different things.

Two rules run through all of it:

* A checksum is checked, not admired. Every reader that can reach the tree or
  the artifact re-computes the digest; a well-formed hex string on its own
  proves nothing.
* One source identity, several artifacts. The probe, the libtest executables
  and a plain release binary are built from the same tree and are *expected*
  to hash differently, so the manifest binds them to one `sources_sha256`
  rather than to each other.
"""

import hashlib
from pathlib import Path

SCHEMA = "soma-native-build-manifest-v1"

# The build inputs. Everything the compiler reads to decide what the product
# and its tests do, plus the harness sources under `tests/` that decide what
# the evidence means.
SOURCE_TREES = ("src", "crates", "tests", ".cargo")
SOURCE_FILES = ("Cargo.toml", "Cargo.lock", "build.rs", "rust-toolchain.toml")
# Interpreter caches are outputs of reading the tree, not inputs to it.
IGNORED_DIRECTORY = "__pycache__"

# What the producer has to state for itself. None of it is inferable from the
# artifacts afterwards, which is why the build has to be observed rather than
# reconstructed.
DESCRIPTOR_KEYS = ("source", "toolchain", "profile", "cfg", "rustflags", "argv")
TEXT_KEYS = ("source", "toolchain", "profile")
ARTIFACT_KEYS = ("path", "sha256")


def sha256_bytes(payload):
    return hashlib.sha256(payload).hexdigest()


def sha256_file(path):
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for block in iter(lambda: handle.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def is_sha256(value):
    return (
        isinstance(value, str)
        and len(value) == 64
        and all(character in "0123456789abcdef" for character in value)
    )


def scan_sources(root):
    """Checksum every build input under `root`, keyed by repo-relative path."""
    root = Path(root)
    found = {}
    for relative in SOURCE_FILES:
        path = root / relative
        if path.is_file():
            found[relative] = sha256_file(path)
    for tree in SOURCE_TREES:
        for path in (root / tree).rglob("*"):
            if IGNORED_DIRECTORY in path.parts or not path.is_file():
                continue
            found[path.relative_to(root).as_posix()] = sha256_file(path)
    return dict(sorted(found.items()))


def sources_digest(sources):
    """One digest standing for the whole input set.

    Ordered `sha256  path` lines, which is both stable and readable, so a
    consumer can state a single source identity without re-listing the tree.
    """
    listing = "".join(f"{digest}  {path}\n" for path, digest in sorted(sources.items()))
    return sha256_bytes(listing.encode("utf-8"))


def build_document(descriptor, sources, executables, logs):
    document = {key: descriptor[key] for key in DESCRIPTOR_KEYS}
    document.update(
        schema=SCHEMA,
        sources=sources,
        sources_sha256=sources_digest(sources),
        executables=executables,
        logs=logs,
    )
    return document


def read_manifest(contract, document, *, label="build", source_root=None, artifacts=True):
    """Assert a manifest's shape, then check it against the files it names.

    `source_root` re-hashes the whole input tree, which is what catches a
    manifest written before an edit and read after one. `artifacts` re-hashes
    each frozen executable. Both are optional only because a consumer may
    legitimately have one of them out of reach, never because a hex string is
    considered good enough.
    """
    contract.assert_equal(f"{label}-schema", document.get("schema"), SCHEMA)
    missing = [key for key in (*DESCRIPTOR_KEYS, "sources", "sources_sha256", "executables")
               if key not in document]
    contract.assert_equal(f"{label}-states-every-field", missing, [])

    for key in TEXT_KEYS:
        value = document[key]
        contract.assert_true(
            f"{label}-{key}-is-named",
            isinstance(value, str) and value.strip() != "",
            repr(value),
        )
    contract.assert_true(
        f"{label}-rustflags-is-text", isinstance(document["rustflags"], str),
        repr(document["rustflags"]),
    )
    for key in ("cfg", "argv"):
        value = document[key]
        contract.assert_true(
            f"{label}-{key}-is-a-list-of-text",
            isinstance(value, list) and all(isinstance(item, str) for item in value),
            repr(value),
        )
    contract.assert_true(
        f"{label}-argv-records-the-invocation", document["argv"] != [], "empty argv"
    )

    sources = document["sources"]
    contract.assert_true(
        f"{label}-sources-is-a-mapping", isinstance(sources, dict) and sources != {},
        repr(type(sources)),
    )
    contract.assert_equal(
        f"{label}-source-checksums",
        sorted(path for path, digest in sources.items() if not is_sha256(digest)),
        [],
    )
    contract.assert_equal(
        f"{label}-sources-digest", document["sources_sha256"], sources_digest(sources)
    )
    if source_root is not None:
        observed = scan_sources(source_root)
        differing = sorted(
            path
            for path in set(observed) | set(sources)
            if observed.get(path) != sources.get(path)
        )
        contract.assert_equal(f"{label}-sources-match-the-tree", differing, [])

    executables = document["executables"]
    contract.assert_true(
        f"{label}-executables-is-a-mapping", isinstance(executables, dict),
        repr(type(executables)),
    )
    for name, entry in sorted(executables.items()):
        contract.assert_true(
            f"{label}-{name}-states-a-path-and-checksum",
            isinstance(entry, dict) and all(key in entry for key in ARTIFACT_KEYS),
            repr(entry),
        )
        contract.assert_true(
            f"{label}-{name}-checksum", is_sha256(entry["sha256"]), repr(entry["sha256"])
        )
        if artifacts:
            read_artifact(contract, f"{label}-{name}", entry)
    return document


def read_artifact(contract, label, entry):
    """Re-hash one frozen file against the checksum recorded for it."""
    path = entry["path"]
    contract.assert_true(f"{label}-exists", Path(path).is_file(), repr(path))
    contract.assert_equal(f"{label}-matches-its-checksum", sha256_file(path), entry["sha256"])
    return entry
