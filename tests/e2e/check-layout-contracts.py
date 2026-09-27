#!/usr/bin/env python3
"""Compare layout operations in isolated servers with the fixed binary."""

import argparse
import json
import subprocess
import sys
from pathlib import Path


def checksum(body):
    total = 0
    for byte in body:
        total = ((total >> 1) | ((total & 1) << 15)) & 0xffff
        total = (total + (byte if byte < 128 else byte - 256)) & 0xffff
    return f"{total:04x}," + body.decode()


class LayoutScenario:
    def __init__(self, binary, socket):
        self.binary = str(binary)
        self.socket = str(socket)
        self.observations = {}

    def call(self, *args, success=True):
        command = [self.binary, "-S", self.socket, "-f", "/dev/null", *args]
        result = subprocess.run(command, capture_output=True, timeout=3)
        if success:
            assert result.returncode == 0 and not result.stderr, (args, result)
        else:
            assert result.returncode != 0, (args, result)
        return result.stdout.decode().strip(), result.stderr.decode().strip()

    def layout(self, target="=layout:0"):
        return self.call("display-message", "-p", "-t", target, "#{window_layout}")[0]

    def panes(self, target="=layout:0"):
        return self.call("list-panes", "-t", target, "-F", "#{pane_id}:#{pane_width}x#{pane_height}:#{pane_left},#{pane_top}:#{pane_floating_flag}")[0]

    def observe(self, name, target="=layout:0"):
        self.observations[name] = [self.layout(target), self.panes(target)]

    def pane_order(self, target):
        return self.call("list-panes", "-t", target, "-F",
                         "#{pane_id}:#{pane_index}:#{pane_active}:#{pane_last}:#{pane_floating_flag}:#{pane_z}")[0].splitlines()

    def observe_pane_order(self, name, target):
        self.observations[name] = self.pane_order(target)

    def pane_list_contracts(self):
        self.call("new-session", "-d", "-s", "ordered", "-x", "100", "-y", "30", "exec sleep 60")
        target = "=ordered:0"
        self.observe_pane_order("order-initial", target)
        for name, flags in (("split-b", ("-b",)), ("split-f", ("-f",)),
                            ("split-h", ("-h",))):
            self.call("split-window", "-d", *flags, "-t", target, "exec sleep 60")
            self.observe_pane_order(name, target)

        self.call("select-pane", "-t", f"{target}.0")
        self.call("select-pane", "-t", f"{target}.2")
        self.call("select-pane", "-t", f"{target}.1")
        self.observe_pane_order("selection-history", target)
        self.call("last-pane", "-t", target)
        self.observe_pane_order("last-pane", target)
        self.call("select-pane", "-l", "-t", target)
        self.observe_pane_order("select-pane-l", target)
        self.call("kill-pane", "-t", f"{target}.1")
        self.observe_pane_order("kill-last-or-active", target)
        self.call("last-pane", "-t", target)
        self.observe_pane_order("last-after-kill", target)

        for name, flags in (("swap-up", ("-U",)), ("swap-down", ("-D",))):
            self.call("swap-pane", *flags, "-t", f"{target}.1")
            self.observe_pane_order(name, target)
        self.call("rotate-window", "-t", target)
        self.observe_pane_order("rotate", target)

        self.call("new-window", "-d", "-t", "=ordered:1", "exec sleep 60")
        self.call("split-window", "-d", "-t", "=ordered:1", "exec sleep 60")
        self.call("join-pane", "-d", "-s", "=ordered:1.0", "-t", f"{target}.1")
        self.observe_pane_order("join-middle", target)
        self.call("move-pane", "-d", "-s", "=ordered:1.0", "-t", f"{target}.1")
        self.observe_pane_order("move-middle-destroys-source", target)
        self.call("break-pane", "-d", "-s", f"{target}.1", "-t", "=ordered:2")
        self.observe_pane_order("break-source", target)
        self.observe_pane_order("break-target", "=ordered:2")
        self.call("kill-pane", "-a", "-t", f"{target}.0")
        self.observe_pane_order("kill-all-other-panes", target)

        self.call("new-window", "-d", "-t", "=ordered:3", "exec sleep 60")
        for name in ("floating-first", "floating-second"):
            self.call("new-pane", "-d", "-x", "18", "-y", "7", "-t", "=ordered:3", "exec sleep 60")
            self.observe_pane_order(name, "=ordered:3")
        self.call("select-pane", "-t", "=ordered:3.1")
        self.observe_pane_order("floating-select-raises-without-reindex", "=ordered:3")
        self.call("move-pane", "-P", "back", "-t", "=ordered:3.1")
        self.observe_pane_order("floating-z-back", "=ordered:3")
        self.call("select-pane", "-t", "=ordered:3.2")
        self.observe_pane_order("floating-z-raise-again", "=ordered:3")

        self.call("new-window", "-d", "-t", "=ordered:4", "exec sleep 60")
        self.call("split-window", "-d", "-t", "=ordered:4", "exec sleep 60")
        self.call("split-window", "-d", "-t", "=ordered:4", "exec sleep 60")
        self.call("select-pane", "-t", "=ordered:4.1")
        self.call("select-pane", "-t", "=ordered:4.2")
        self.observe_pane_order("kill-history-before", "=ordered:4")
        self.call("kill-pane", "-t", "=ordered:4.1")
        self.observe_pane_order("kill-last-pane", "=ordered:4")
        self.call("kill-pane", "-t", "=ordered:4.1")
        self.observe_pane_order("kill-active-pane", "=ordered:4")

    def run(self):
        self.call("new-session", "-d", "-s", "layout", "-x", "80", "-y", "24", "exec sleep 60")
        try:
            self.observe("initial")
            self.call("split-window", "-d", "-h", "-t", "=layout:0", "exec sleep 60")
            self.observe("split")

            v2 = self.layout()
            self.call("select-layout", "-t", "=layout:0", v2)
            self.observe("v2-round-trip")
            assert self.layout() == v2

            v1 = checksum(b"80x24,0,0{39x24,0,0,40x24,40,0}")
            self.call("select-layout", "-t", "=layout:0", v1)
            self.observe("v1-parse")

            before = self.layout()
            malformed = checksum(b"80x24,0,0{39x24,0,0,broken}")
            _, error = self.call("select-layout", "-t", "=layout:0", malformed, success=False)
            self.observations["malformed-error"] = error.split(": ", 1)[0]
            assert self.layout() == before
            oversized = '{"V":2,"L":{"t":"p","w":10001,"h":24,"x":0,"y":0,"i":0}}'
            _, error = self.call("select-layout", "-t", "=layout:0", oversized, success=False)
            self.observations["oversized-error"] = error.split(": ", 1)[0]
            assert self.layout() == before

            self.call("resize-pane", "-R", "3", "-t", "=layout:0.0")
            self.observe("resize-pane")
            self.call("resize-window", "-x", "90", "-y", "30", "-t", "=layout:0")
            self.observe("resize-window")
            before = self.layout()
            self.call("resize-pane", "-Z", "-t", "=layout:0.0")
            self.observe("zoom")
            self.call("resize-pane", "-Z", "-t", "=layout:0.0")
            self.observe("unzoom")
            assert self.layout() == before

            self.call("new-pane", "-d", "-x", "20", "-y", "8", "-t", "=layout:0", "exec sleep 60")
            self.observe("floating")
            self.call("new-window", "-d", "-t", "=layout:1", "exec sleep 60")
            self.observe("second-window", "=layout:1")
            self.call("swap-pane", "-s", "=layout:0.0", "-t", "=layout:1.0")
            self.observe("swap-source")
            self.observe("swap-target", "=layout:1")
            self.observe_pane_order("swap-source-history", "=layout:0")
            self.observe_pane_order("swap-target-history", "=layout:1")
            self.call("join-pane", "-d", "-s", "=layout:1.0", "-t", "=layout:0.0")
            self.observe("join")
            self.call("break-pane", "-d", "-s", "=layout:0.1", "-t", "=layout:2")
            self.observe("break-source")
            self.observe("break-target", "=layout:2")

            before = self.layout()
            for opening, closing in (("{", "}"), ("[", "]")):
                nested = ("1x1,0,0" + opening) * 1001 + "1x1,0,0" + closing * 1001
                _, error = self.call("select-layout", "-t", "=layout:0", checksum(nested.encode()), success=False)
                self.observations[f"nesting-limit-{opening}"] = error.split(": ", 1)[0]
            assert self.layout() == before
            self.pane_list_contracts()
            return self.observations
        finally:
            failed = sys.exc_info()[0] is not None
            try:
                self.call("kill-server")
            except (AssertionError, subprocess.TimeoutExpired):
                if not failed:
                    raise


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--baseline", type=Path, required=True)
    parser.add_argument("--evidence", type=Path, required=True)
    args = parser.parse_args()
    observed = {}
    try:
        for name, binary in (("baseline", args.baseline), ("candidate", args.binary)):
            observed[name] = LayoutScenario(binary, f"/tmp/work/sockets/layout-{name}").run()
    finally:
        (args.evidence / "observations.json").write_text(json.dumps(observed, indent=2, sort_keys=True) + "\n")
    assert observed["baseline"] == observed["candidate"], "layout observations differ from the fixed binary"
    print(f"PASS: {len(observed['baseline'])} layout observations match the fixed binary")


if __name__ == "__main__":
    main()
