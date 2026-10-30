"""Keep a Cargo target directory under a size budget by removing its least recently used units.

Cargo never shrinks a target directory: a toolchain bump, a dependency update or a new feature or cfg
combination adds another copy of every affected unit and leaves the old one behind. On the reference
host target/ lives on a zram device with a memory limit, and past that limit writeback fails and data
is lost silently (LIA-190).

Cargo records no use of a unit (a fresh build writes nothing, and the build filesystem is mounted
noatime); only a rebuild leaves a trace, the newest mtime inside the unit. A unit counts as last used
when it, or any unit built against it, was last built: the workspace crates are rebuilt all the time,
so every dependency of a configuration in use inherits their recency, while every unit of an abandoned
configuration or an old toolchain keeps the time it was abandoned. The edges come from each unit's
fingerprint (its `deps` name the fingerprints it was built against). Removal goes from the least
recently used, dependents before what they depend on, because Cargo rebuilds everything built against
a rebuilt unit. Removing a unit that is still in use only makes Cargo rebuild it.

A profile directory (one holding `.cargo-lock`) is pruned only while this process holds `.cargo-lock`
and `.cargo-build-lock` exclusively, as every Cargo build in it does; a busy one is skipped. Its units
are the new build-dir layout's `build/<package>/<hash>` and `incremental/<crate>-<id>`.

usage: prune-target.py [--max-size SIZE] [--dry-run] [TARGET_DIR]
SIZE is bytes with an optional K, M or G (binary) suffix, default 40G; TARGET_DIR defaults to
$CARGO_TARGET_DIR or ./target. Exit 0: within the budget, or every unlocked unit needed was removed
(WARN when still over); 2: usage or I/O error.
"""

import argparse
import fcntl
import json
import os
import shutil
import stat
import sys
from dataclasses import dataclass
from pathlib import Path

DEFAULT_MAX_SIZE = "40G"
SIZE_UNITS = {"": 1, "K": 1 << 10, "M": 1 << 20, "G": 1 << 30}
LOCK_FILES = (".cargo-lock", ".cargo-build-lock")


def trace(stage, **fields):
    print(f"TRACE stage={stage} " + " ".join(f"{key}={value}" for key, value in fields.items()), flush=True)


def parse_size(text):
    number, unit = text[:-1], text[-1:].upper()
    if unit.isdigit():
        number, unit = text, ""
    if unit not in SIZE_UNITS or not number.isdigit():
        raise argparse.ArgumentTypeError(f"not a size: {text!r} (bytes with an optional K, M or G suffix)")
    return int(number) * SIZE_UNITS[unit]


@dataclass(frozen=True)
class Unit:
    path: Path
    newest_ns: int
    # Bytes its removal returns: a file also linked from outside (an uplifted artifact) keeps its blocks.
    # Never more than the removal returns, so a directory within the budget by this count is within it.
    freed: int
    # Cargo's fingerprint of the unit and of the units it was built against, as Cargo writes them: the
    # hex of the little-endian bytes of the u64. Incremental directories have none.
    fingerprint: str | None = None
    deps: tuple[str, ...] = ()


def entries(root):
    """lstat of everything under root, root included: each directory once, each other file once per link."""
    for directory, names, files in os.walk(root):
        yield os.lstat(directory)
        # os.walk lists a symlink to a directory among the directories without entering it.
        for name in [*files, *(name for name in names if os.path.islink(os.path.join(directory, name)))]:
            yield os.lstat(os.path.join(directory, name))


def disk_usage(root):
    """Allocated bytes under root, each inode once (what `du -sB1` reports)."""
    return sum(info.st_blocks * 512 for info in {(info.st_dev, info.st_ino): info for info in entries(root)}.values())


def measure_unit(path):
    links, inodes = {}, {}
    for info in entries(path):
        key = (info.st_dev, info.st_ino)
        links[key] = links.get(key, 0) + 1
        inodes[key] = info
    # An inode returns its blocks only when every link to it goes with the unit.
    freed = sum(info.st_blocks * 512 for key, info in inodes.items()
                if stat.S_ISDIR(info.st_mode) or links[key] == info.st_nlink)
    newest = max(info.st_mtime_ns for info in inodes.values())
    return Unit(Path(path), newest, freed, *read_fingerprint(Path(path) / "fingerprint"))


def read_fingerprint(directory):
    """(fingerprint, deps) of the unit whose fingerprint directory this is; (None, ()) without one.

    `<kind>-<name>.json` holds `deps` as [package hash, crate name, public, fingerprint as u64]; the file
    `<kind>-<name>` beside it holds the unit's own fingerprint, which those u64s name.
    """
    records = sorted(directory.glob("*.json")) if directory.is_dir() else []
    if not records:
        return None, ()
    if len(records) > 1:
        raise RuntimeError(f"{directory} holds {len(records)} fingerprints; a unit has one")
    try:
        fingerprint = records[0].with_suffix("").read_text().strip()
        deps = tuple(dep[3].to_bytes(8, "little").hex() for dep in json.loads(records[0].read_text())["deps"])
    except (ValueError, KeyError, IndexError, TypeError, AttributeError, OverflowError) as error:
        raise RuntimeError(f"unreadable fingerprint {records[0]}: {error!r}") from error
    return fingerprint, deps


def last_used(units):
    """When each unit was last used: the newest build of it or of anything built against it."""
    by_fingerprint = {unit.fingerprint: unit for unit in units if unit.fingerprint}
    dependents = {unit.path: [] for unit in units}
    for unit in units:
        for dep in unit.deps:
            if dep in by_fingerprint:
                dependents[by_fingerprint[dep].path].append(unit)
    # A dep a unit names but the directory lacks was rebuilt or removed since; nothing is wrong then.
    trace("graph", units=len(units), edges=sum(map(len, dependents.values())),
          unresolved=sum(dep not in by_fingerprint for unit in units for dep in unit.deps))
    used = {}

    def visit(unit):
        if unit.path not in used:
            used[unit.path] = max([unit.newest_ns, *(visit(dependent) for dependent in dependents[unit.path])])
        return used[unit.path]

    for unit in units:
        visit(unit)
    return used


def profile_dirs(target):
    for directory, names, files in os.walk(target):
        if ".cargo-lock" in files:
            names.clear()
            yield Path(directory)


def lock_profile(profile):
    """Descriptors holding every lock file of the profile exclusively, or None when Cargo holds one."""
    descriptors = []
    for name in LOCK_FILES:
        path = profile / name
        if not path.exists():
            continue
        descriptor = os.open(path, os.O_RDONLY | os.O_CLOEXEC)
        descriptors.append(descriptor)
        try:
            fcntl.flock(descriptor, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            for held in descriptors:
                os.close(held)
            return None
    return descriptors


def profile_units(profile):
    # The old layout keeps build-script output in build/<package>-<hash>/out and units in deps/ and
    # .fingerprint/; removing build/*/* there would delete OUT_DIRs that fresh fingerprints still name.
    if (profile / ".fingerprint").exists():
        raise RuntimeError(f"{profile} uses the old build-dir layout (.fingerprint/); only the new one is supported")
    build, incremental = profile / "build", profile / "incremental"
    packages = [entry for entry in build.iterdir() if entry.is_dir()] if build.is_dir() else []
    units = [unit for package in packages for unit in package.iterdir() if unit.is_dir()]
    if incremental.is_dir():
        units += [unit for unit in incremental.iterdir() if unit.is_dir()]
    return [measure_unit(unit) for unit in units]


def prune(target, budget, dry_run):
    # Step 1: nothing to do while the directory fits, whatever it is.
    used = disk_usage(target) if target.is_dir() else 0
    trace("measured", target=target, used=used, budget=budget)
    if used <= budget:
        print(f"OK {target} uses {used} bytes, within the budget of {budget}")
        return 0
    if not (target / ".rustc_info.json").is_file():
        raise RuntimeError(f"refusing to prune {target}: no .rustc_info.json, so it is not a Cargo target directory")

    # Step 2: take the profile directories Cargo is not using; it waits for them while they are held.
    held, busy, units, used_ns, removed = [], [], [], {}, 0
    try:
        for profile in profile_dirs(target):
            descriptors = lock_profile(profile)
            if descriptors is None:
                busy.append(profile)
                trace("busy", profile=profile)
                continue
            held += descriptors
            found = profile_units(profile)
            # Fingerprints name units of their own profile directory only.
            used_ns |= last_used(found)
            units += found
            trace("locked", profile=profile, units=len(found))

        # Step 3: remove the least recently used units until the directory fits. On a tie, the unit
        # whose own build set that time goes first: it is the dependent.
        order = sorted(units, key=lambda unit: (used_ns[unit.path], -unit.newest_ns, str(unit.path)))
        for unit in order:
            if used <= budget:
                break
            print(f"{'would remove' if dry_run else 'remove'} {unit.path} last_used_ns={used_ns[unit.path]} "
                  f"freed={unit.freed}", flush=True)
            if not dry_run:
                shutil.rmtree(unit.path)
            used -= unit.freed
            removed += 1
    finally:
        for descriptor in held:
            os.close(descriptor)

    # Step 4: report what the directory uses now, not the estimate (a dry run has only the estimate).
    if not dry_run:
        used = disk_usage(target)
    trace("done", removed=removed, busy=len(busy), used=used, dry_run=dry_run)
    uses = "would use" if dry_run else "uses"
    if used > budget:
        print(f"WARN {target} {'would still use' if dry_run else 'still uses'} {used} bytes, over the budget of "
              f"{budget}: {len(busy)} busy profile director{'y' if len(busy) == 1 else 'ies'}, "
              f"{len(units) - removed} unit(s) left")
    else:
        print(f"OK {target} {uses} {used} bytes after removing {removed} unit(s), within the budget of {budget}")
    return 0


def main(arguments):
    parser = argparse.ArgumentParser(description="Keep a Cargo target directory under a size budget.")
    parser.add_argument("--max-size", type=parse_size, default=parse_size(DEFAULT_MAX_SIZE))
    parser.add_argument("--dry-run", action="store_true")
    parser.add_argument("target", nargs="?", default=os.environ.get("CARGO_TARGET_DIR", "target"))
    try:
        options = parser.parse_args(arguments)
    except SystemExit as exit:
        return 2 if exit.code else 0
    try:
        return prune(Path(options.target).resolve(), options.max_size, options.dry_run)
    except (OSError, RuntimeError) as error:
        print(f"ERROR {error}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
