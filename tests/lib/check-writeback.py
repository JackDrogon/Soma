"""Fail when a filesystem lost data at writeback after a descriptor on it was opened.

A buffered write() returns before the kernel writes the page back. When that writeback fails later
(a failing device, or a zram device at its memory limit), the data is gone and the writer never hears
about it: the file reads back as zeros once the page leaves the cache, and the damage shows up much
later as a crash of whatever reads it (2026-10-24: rustc ICEs on zero-filled incremental caches).
Since Linux 5.8, syncfs(2) on a descriptor reports every writeback error on its filesystem since the
descriptor was opened, so verify.sh opens one per filesystem it writes to before its first stage and
passes them here after its last.

usage: check-writeback.py FD=PATH [FD=PATH ...]
"""

import ctypes
import os
import sys

USAGE = "usage: check-writeback.py FD=PATH [FD=PATH ...]"


def main(arguments):
    if not arguments:
        print(USAGE, file=sys.stderr)
        return 2
    descriptors = []
    for argument in arguments:
        fd, separator, path = argument.partition("=")
        if not separator or not fd.isdigit() or not path:
            print(f"ERROR malformed argument {argument!r}\n{USAGE}", file=sys.stderr)
            return 2
        descriptors.append((int(fd), path))

    libc = ctypes.CDLL(None, use_errno=True)
    failed = False
    for fd, path in descriptors:
        print(f"syncfs fd={fd} path={path}", flush=True)
        if libc.syncfs(fd) == 0:
            print(f"OK no writeback error on the filesystem of {path}")
            continue
        error = ctypes.get_errno()
        failed = True
        print(
            f"ERROR syncfs on the filesystem of {path} (fd {fd}) failed: {os.strerror(error)} "
            f"(errno {error}). Files written there during this run may be lost or read back as zeros, "
            "so this run proves nothing about them. Find the cause in the kernel log (journalctl -k), "
            "free the device behind it, run `just clean` and start a new run root."
        )
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
