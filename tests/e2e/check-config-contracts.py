#!/usr/bin/env python3
"""Observe option/hook contracts; compare two run roots without normalizing option bytes."""

import argparse
import json
import os
import select
import subprocess
import time
from pathlib import Path


class Contracts:
    def __init__(self, binary, socket, evidence):
        assert socket.is_absolute() and str(socket).startswith("/tmp/work/sockets/")
        assert evidence.is_absolute() and str(evidence).startswith("/tmp/work/evidence")
        assert not os.path.lexists(socket)
        self.binary, self.socket, self.evidence = str(binary), str(socket), evidence
        self.observations = {}
        self.failures = []
        self.control = None
        self.control_buffer = bytearray()
        self.control_lines = []

    def argv(self, *args):
        return [self.binary, "-S", self.socket, "-f", "/dev/null", *args]

    def record(self, name, stdout, stderr, status):
        for suffix, data in [("stdout", stdout), ("stderr", stderr),
                             ("status", f"{status}\n".encode())]:
            (self.evidence / f"{name}.{suffix}").write_bytes(data)
        self.observations[name] = {
            "stdout_hex": stdout.hex(), "stderr_hex": stderr.hex(), "status": status,
        }

    def call(self, name, *args, status=0, stdout=None, stderr=None):
        print(f"TRACE {name}: {args!r}", flush=True)
        (self.evidence / f"{name}.argv.json").write_text(
            json.dumps([os.fsencode(arg).hex() for arg in args]) + "\n")
        result = subprocess.run(self.argv(*args), stdin=subprocess.DEVNULL,
                                capture_output=True, timeout=3)
        self.record(name, result.stdout, result.stderr, result.returncode)
        if status is not None:
            self.check(name + ":status", result.returncode == status)
        if stdout is not None:
            self.check(name + ":stdout", result.stdout == stdout)
        if stderr is not None:
            self.check(name + ":stderr", result.stderr == stderr)
        return result

    def check(self, name, passed):
        if not passed:
            self.failures.append(name)
            print(f"FAIL {name}", flush=True)

    def snapshot(self, name, value):
        self.record(name, json.dumps(value, sort_keys=True).encode() + b"\n", b"", 0)

    def expansion(self):
        # No session: scope lookup would fail, but flag parsing may reject -F even earlier.
        self.call("start", "start-server", ";", "set-option", "-s", "exit-empty", "off")
        marker = self.evidence / "failed-scope-expanded"
        self.call("monitor-format-no-session", "set-hook", "-F", "-B", "@timing::#{session_name}",
                  f"#(touch {marker})", status=1, stdout=b"", stderr=b"command set-hook: unknown flag -F\n")
        self.call("monitor-scope-no-session", "set-hook", "-B", "@timing::#{session_name}",
                  "display-message scope", status=1)
        self.call("format-job-positive-control", "display-message", "-p", f"#(touch {self.evidence / 'positive-expanded'})",
                  ";", "run-shell", "sleep 0.2")
        deadline = time.monotonic() + 2
        positive = self.evidence / "positive-expanded"
        while not positive.exists() and time.monotonic() < deadline:
            time.sleep(0.02)
        self.check("format-job-positive-control:executed", positive.exists())
        self.check("rejected-format-does-not-expand", not marker.exists())
        self.snapshot("expansion-side-effects", {"failed_scope": marker.exists(), "positive": positive.exists()})

    def show_options(self):
        self.call("session", "new-session", "-d", "-s", "anchor", "-x", "80", "-y", "24", "exec sleep 60")
        self.call("shell", "set-option", "-g", "default-shell", "/bin/sh")
        for name, value in [("@z-last", "z"), ("@a-first", "a")]:
            self.call("set" + name[1:], "set-option", "-g", name, value)
        schema = self.call("schema-order", "show-options", "-g", "-F", "#{option_name}").stdout.splitlines()
        self.check("user-options-first-sorted", schema[:2] == [b"@a-first", b"@z-last"])
        selected = [b"base-index", b"default-command", b"status-left", b"status-right"]
        self.check("schema-relative-order", [name for name in schema if name in selected] == selected)
        self.call("inherited-star", "show-options", "-A", "-t", "anchor", "status-left")
        self.call("inherited-value", "show-options", "-Av", "-t", "anchor", "status-left")
        self.call("local-value", "set-option", "-t", "anchor", "status-left", "local")
        self.call("local-no-star", "show-options", "-A", "-t", "anchor", "status-left", stdout=b'status-left local\n')
        self.call("empty-array-set", "set-option", "-g", "user-keys", "")
        self.call("empty-array", "show-options", "-Ag", "user-keys", stdout=b"user-keys\n")
        self.call("inherited-empty-array-set", "set-option", "-g", "update-environment", "")
        self.call("inherited-empty-array", "show-options", "-A", "-t", "anchor", "update-environment", stdout=b"update-environment\n")
        self.call("inherited-empty-array-value", "show-options", "-Av", "-t", "anchor", "update-environment", stdout=b"")
        self.call("empty-array-value", "show-options", "-gv", "user-keys", stdout=b"")
        template = ("#{option_name}|#{option_value}|#{option_is_parent}|#{option_is_array}|"
                    "#{option_is_string}|#{option_is_hook}|#{option_is_user}|#{option_has_value}|"
                    "#{option_array_key}|#{option_has_array_key}|#{option_value_only}")
        self.call("empty-array-format", "show-options", "-gF", template, "user-keys")
        self.call("inherited-format", "show-options", "-AF", template, "-t", "anchor", "status-right")
        self.call("array-index-set", "set-option", "-g", "user-keys[9]", "nine")
        self.call("array-index-set-first", "set-option", "-g", "user-keys[2]", "two")
        self.call("array-order-format", "show-options", "-gF", template, "user-keys")
        self.call("array-order-value", "show-options", "-gv", "user-keys", stdout=b"two\nnine\n")
        raw = b'raw-\xff\x80\t"\\#{session_name}'
        self.call("raw-set", "set-option", "-g", "@raw", raw)
        self.call("raw-value", "show-options", "-gv", "@raw", stdout=raw + b"\n")
        self.call("raw-quoted", "show-options", "-g", "@raw")
        self.call("raw-format", "show-options", "-gF", "#{option_value}", "@raw", stdout=raw + b"\n")
        self.call("monitor-format-valid-scope", "set-hook", "-gF", "-B", "@timing::#{session_name}",
                  "display-message expanded-#{session_name}", status=1, stdout=b"", stderr=b"command set-hook: unknown flag -F\n")

    def read_control(self):
        ready, _, _ = select.select([self.control.stdout], [], [], 0.05)
        if not ready:
            return
        chunk = os.read(self.control.stdout.fileno(), 65536)
        assert chunk, ("control EOF", self.control.poll(), self.control_lines)
        with (self.evidence / "control.stdout").open("ab") as output:
            output.write(chunk)
        self.control_buffer.extend(chunk)
        while b"\n" in self.control_buffer:
            line, _, rest = self.control_buffer.partition(b"\n")
            self.control_buffer[:] = rest
            self.control_lines.append(bytes(line))

    def control_command(self, name, command):
        print(f"TRACE control {name}: {command}", flush=True)
        start = len(self.control_lines)
        with (self.evidence / "control.stdin").open("ab") as output:
            output.write(command.encode() + b"\n")
        self.control.stdin.write(command.encode() + b"\n")
        self.control.stdin.flush()
        deadline = time.monotonic() + 3
        while time.monotonic() < deadline:
            lines = self.control_lines[start:]
            for end, line in enumerate(lines):
                if line.startswith((b"%end ", b"%error ")):
                    begins = [index for index in range(end) if lines[index].startswith(b"%begin ")]
                    if not begins:
                        continue
                    body = b"\n".join(lines[begins[-1] + 1:end])
                    if body:
                        body += b"\n"
                    self.record(name, body, b"", int(line.startswith(b"%error ")))
                    return body
            self.read_control()
        raise AssertionError(("control command timeout", name, self.control_lines[start:]))

    def hooks(self):
        self.control = subprocess.Popen(self.argv("-C", "attach-session", "-t", "=anchor"),
                                        stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        # Consume the attach command's own control guard before sending requests.
        deadline = time.monotonic() + 3
        while not any(line.startswith(b"%end ") for line in self.control_lines):
            assert time.monotonic() < deadline, "control attach timeout"
            self.read_control()
        self.control_command("control-ready", "display-message -p config-control-ready")
        self.call("after-install", "set-hook", "-g", "after-set-option",
                  'set-option -gF @after "#{@after}|#{@changed}"')
        self.control_command("successful-set", 'set-option -g @changed committed')
        self.check("after-success", self.control_command("after-success", "show-options -gqv @after") == b"|committed\n")
        self.control_command("failed-set", "set-option -g no-such-config-option value")
        self.check("after-error-unchanged", self.control_command("after-error", "show-options -gqv @after") == b"|committed\n")
        self.call("after-remove", "set-hook", "-gu", "after-set-option")

        # The replacement samples its baseline after the new value was propagated, not before it.
        old = 'set-option -g @monitor-fired old'
        new = 'set-option -g @monitor-fired replacement'
        self.call("monitor-old", "set-hook", "-g", "-B", "@self::#{@self}", old)
        self.call("monitor-replace", "set-hook", "-g", "-B", "@self::#{@self}", new)
        self.call("monitor-replaced-schema", "show-hooks", "-gB", "-F",
                  "#{option_name}|#{hook_monitor_format}|#{hook_fire_count}", "@self")
        # Monitor polling is once per second; a negative observation spans two periods.
        deadline = time.monotonic() + 2.2
        while time.monotonic() < deadline:
            time.sleep(0.05)
        self.call("monitor-no-spurious-fire", "show-options", "-gqv", "@monitor-fired", stdout=b"")
        changed = 'set-option -g @monitor-fired changed'
        self.call("monitor-trigger", "set-option", "-g", "@self", changed)
        deadline = time.monotonic() + 2.5
        # Poll bytes without making timing-dependent attempts part of the comparison observations.
        while time.monotonic() < deadline:
            result = subprocess.run(self.argv("show-options", "-gqv", "@monitor-fired"),
                                    capture_output=True, timeout=1)
            if result.stdout:
                break
            time.sleep(0.04)
        self.call("monitor-change-result", "show-options", "-gqv", "@monitor-fired", stdout=b"changed\n")
        self.call("monitor-final-count", "show-hooks", "-gB", "-F", "#{hook_fire_count}", "@self", stdout=b"1\n")

    def finish(self):
        if self.control is not None:
            self.control.stdin.close()
            self.control.stdin = None
            try:
                stdout, stderr = self.control.communicate(timeout=2)
            except subprocess.TimeoutExpired:
                self.control.kill()
                stdout, stderr = self.control.communicate(timeout=1)
                self.failures.append("control:exit-timeout")
            with (self.evidence / "control.stdout").open("ab") as output:
                output.write(stdout)
            (self.evidence / "control.stderr").write_bytes(stderr)
            (self.evidence / "control.status").write_text(f"{self.control.returncode}\n")
        self.call("cleanup", "kill-server", status=None)
        (self.evidence / "observations.json").write_text(json.dumps(self.observations, indent=2, sort_keys=True) + "\n")
        (self.evidence / "failures.json").write_text(json.dumps(self.failures, indent=2) + "\n")


def compare(left, right):
    def observations(root):
        return json.loads((root / "evidence" / "observations.json").read_text())
    first, second = observations(left), observations(right)
    differences = []
    for name in sorted(first.keys() | second.keys()):
        if first.get(name) != second.get(name):
            differences.append({"name": name, "left": first.get(name), "right": second.get(name)})
    print(json.dumps({"left": str(left), "right": str(right), "differences": differences}, indent=2))
    return bool(differences)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path)
    parser.add_argument("--socket", type=Path)
    parser.add_argument("--evidence", type=Path)
    parser.add_argument("--case", choices=["all", "expansion"], default="all")
    parser.add_argument("--compare", type=Path, nargs=2, metavar=("LEFT_RUN", "RIGHT_RUN"))
    args = parser.parse_args()
    if args.compare:
        return compare(*args.compare)
    assert args.binary and args.socket and args.evidence
    contracts = Contracts(args.binary, args.socket, args.evidence)
    try:
        contracts.expansion()
        if args.case == "all":
            contracts.show_options()
            contracts.hooks()
    finally:
        contracts.finish()
    print(f"observed={len(contracts.observations)} failures={contracts.failures}")
    return bool(contracts.failures)


if __name__ == "__main__":
    raise SystemExit(main())
