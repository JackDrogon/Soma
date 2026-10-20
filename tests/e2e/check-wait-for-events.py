#!/usr/bin/env python3
"""Bounded CLI/control/PTY witnesses, run only by wait-for-events.sh's sandbox.

Normalization: replace the observed window/session IDs with <window>/<session>,
listed client names with scenario roles, and guard timestamps/command numbers
with <time>/stream-local ordinals. Guard identity is checked before replacement.
No payload sorting, line stripping, capture trimming, or notification suppression.
Raw streams and all command results remain available alongside each result.json.
"""

import argparse
import errno
import fcntl
import json
import os
import re
import select
import struct
import subprocess
import termios
import time
import traceback
from pathlib import Path

EVENT = "window-renamed"
GUARD = re.compile(r"^%(begin|end|error) (\d+) (\d+) (\d+)$")
RUN_SECONDS = 85
WAIT_SECONDS = 5


class Client:
    """An owned process and its continuously drained public output stream."""

    def __init__(self, check, label, args, *, control=False, terminal=False):
        self.check, self.label = check, label
        self.control, self.terminal = control, terminal
        self.lines, self.entries, self.frames = [], [], []
        self.pending, self.raw_size, self.guard = b"", 0, None
        self.raw = (check.evidence / f"{label}.stdout").open("wb")
        self.error = (check.evidence / f"{label}.stderr").open("wb")
        self.master = self.slave = None
        kwargs = {}
        stdin, stdout, stderr = subprocess.PIPE, subprocess.PIPE, self.error
        if terminal:
            self.master, self.slave = os.openpty()
            fcntl.ioctl(self.slave, termios.TIOCSWINSZ, struct.pack("HHHH", 30, 120, 0, 0))
            self.before = termios.tcgetattr(self.slave)

            def controlling_terminal():
                os.setsid()
                fcntl.ioctl(0, termios.TIOCSCTTY, 0)

            kwargs["preexec_fn"] = controlling_terminal
            stdin = stdout = stderr = self.slave
        self.process = subprocess.Popen(
            check.argv(*args), stdin=stdin, stdout=stdout, stderr=stderr, **kwargs
        )
        self.fd = self.master if terminal else self.process.stdout.fileno()
        os.set_blocking(self.fd, False)
        check.clients.append(self)
        check.trace("client-start", label=label, pid=self.process.pid, args=args)

    def send(self, command):
        data = command if isinstance(command, bytes) else (command + "\n").encode()
        self.check.trace("client-send", label=self.label, data=repr(data))
        fd = self.master if self.terminal else self.process.stdin.fileno()
        # Inputs are small, but do not hide a partial write.
        view = memoryview(data)
        while view:
            written = os.write(fd, view)
            if written == 0:
                raise RuntimeError(f"{self.label}: zero-length write")
            view = view[written:]

    def drain(self):
        while True:
            try:
                data = os.read(self.fd, 65536)
            except BlockingIOError:
                return
            except OSError as error:
                if self.terminal and error.errno == errno.EIO:
                    return
                raise
            if not data:
                return
            self.raw.write(data)
            self.raw.flush()
            self.raw_size += len(data)
            if self.raw_size > 1024 * 1024:
                raise RuntimeError(f"{self.label}: output exceeded 1 MiB")
            if self.terminal:
                continue
            self.pending += data
            while b"\n" in self.pending:
                line, self.pending = self.pending.split(b"\n", 1)
                self.add_line(line.decode("utf-8"))

    def add_line(self, line):
        self.lines.append(line)
        match = GUARD.fullmatch(line) if self.control else None
        if match and match[1] == "begin":
            assert self.guard is None, (self.label, "nested guard", line)
            self.guard = {"identity": match.groups()[1:], "body": [], "end": None}
            self.frames.append(self.guard)
        elif match:
            assert self.guard is not None, (self.label, "orphan guard", line)
            assert self.guard["identity"] == match.groups()[1:], (self.label, "guard mismatch", line)
            self.guard["end"] = match[1]
            self.guard = None
        elif self.guard is not None:
            self.guard["body"].append(line)
        self.entries.append((line, self.guard is not None))
        self.check.trace("client-line", label=self.label, line=line, inside=self.guard is not None)

    def segment(self, start):
        commands = {}
        result = []
        for line in self.lines[start:]:
            match = GUARD.fullmatch(line)
            if match:
                identity = match[3]
                commands.setdefault(identity, len(commands) + 1)
                line = f"%{match[1]} <time> <command-{commands[identity]}> {match[4]}"
            result.append(self.check.normalize(line))
        return result

    def completed_marker(self, marker):
        return any(frame["body"] == [marker] and frame["end"] == "end" for frame in self.frames)


class Check:
    def __init__(self, args, name, deadline):
        self.binary = str(args.binary)
        self.socket = str(args.socket_dir / name)
        self.evidence = args.evidence / name
        self.evidence.mkdir()
        self.deadline = deadline
        self.clients, self.facts, self.identities = [], {}, {}
        self.counter = 0

    def trace(self, phase, **values):
        with (self.evidence / "trace.jsonl").open("a") as output:
            output.write(json.dumps({"time": time.monotonic(), "phase": phase, **values}) + "\n")

    def argv(self, *args):
        return [self.binary, "-S", self.socket, "-f", "/dev/null", *args]

    def call(self, *args, allow_failure=False):
        self.counter += 1
        prefix = self.evidence / f"command-{self.counter:03d}"
        self.trace("command-start", sequence=self.counter, args=args)
        result = subprocess.run(
            self.argv(*args), stdin=subprocess.DEVNULL, capture_output=True,
            timeout=min(3, max(0.01, self.deadline - time.monotonic())),
            check=False,
        )
        prefix.with_suffix(".stdout").write_bytes(result.stdout)
        prefix.with_suffix(".stderr").write_bytes(result.stderr)
        self.trace("command-end", sequence=self.counter, status=result.returncode)
        if not allow_failure:
            assert result.returncode == 0 and not result.stderr, (args, result)
        self.pump(0)
        return result.stdout.decode("utf-8")

    def pump(self, seconds=0.02):
        if self.clients:
            select.select([client.fd for client in self.clients], [], [], seconds)
            for client in self.clients:
                client.drain()
        elif seconds:
            time.sleep(seconds)

    def until(self, label, probe):
        self.trace("wait-start", condition=label)
        end = min(self.deadline, time.monotonic() + WAIT_SECONDS)
        while time.monotonic() < end:
            self.pump()
            if probe():
                self.trace("wait-ready", condition=label)
                return
        raise TimeoutError(label)

    def fact(self, name, actual, expected):
        self.facts[name] = actual
        assert actual == expected, (name, actual, expected)

    def normalize(self, line):
        for identity, role in self.identities.items():
            line = re.sub(re.escape(identity) + r"(?!\d)", role, line)
        return line

    def setup(self):
        assert not os.path.lexists(self.socket)
        ids = self.call("new-session", "-d", "-s", "events", "-n", "initial", "-x", "120", "-y", "30",
                        "-P", "-F", "#{session_id} #{window_id} #{pane_id}", "exec sleep 150")
        self.session, self.window, self.pane = ids.split()
        self.identities = {self.session: "<session>", self.window: "<window>"}
        self.call("set-option", "-gw", "automatic-rename", "off")
        self.call("set-option", "-g", "status", "off")

    def waiters(self):
        return self.call("wait-for", "-E", "-l", EVENT).splitlines()

    def registered(self, count):
        self.until(f"{count} registered event waiters", lambda: len(self.waiters()) == count)
        return self.waiters()

    def event_lines(self, old, new):
        return [f"event={EVENT}", f"new_name={new}", f"old_name={old}", "window=<window>"]

    def payload(self, client):
        return [self.normalize(line) for line in client.lines if "=" in line and not line.startswith("%")]

    def control(self, label):
        client = Client(self, label, ["-C", "attach-session", "-t", self.session], control=True)
        self.until(f"{label} attached", lambda: any(frame["end"] for frame in client.frames))
        client.send(f"display-message -p {label}_READY")
        self.until(f"{label} ready", lambda: client.completed_marker(f"{label}_READY"))
        return client

    def queue_wait(self, client, marker, filter_value=None):
        start = len(client.lines)
        frame_count = len(client.frames)
        option = f" -F '{filter_value}'" if filter_value is not None else ""
        client.send(f"wait-for -v -E{option} {EVENT} ; display-message -p {marker}")
        self.until(f"{client.label} wait guard closed", lambda: len(client.frames) > frame_count
                   and client.frames[frame_count]["end"] is not None)
        frame = client.frames[frame_count]
        self.fact(f"{client.label}-wait-guard", [frame["body"], frame["end"]], [[], "end"])
        self.fact(f"{client.label}-marker-blocked", marker in client.lines, False)
        return start

    def fire_control(self, client, command, marker):
        client.send(f"{command} ; display-message -p {marker}")
        self.until(marker, lambda: client.completed_marker(marker))

    def check_delivery(self, client, expected, marker):
        self.fact(f"{client.label}-payload", self.payload(client), expected)
        positions = [i for i, (line, _) in enumerate(client.entries) if "=" in line and not line.startswith("%")]
        self.fact(f"{client.label}-payload-outside-guards", all(not client.entries[i][1] for i in positions), True)
        marker_position = client.lines.index(marker)
        self.fact(f"{client.label}-output-before-resume", max(positions) < marker_position, True)
        self.fact(f"{client.label}-marker-inside-guard", client.entries[marker_position][1], True)

    def cleanup(self):
        self.trace("cleanup-start")
        errors = []
        try:
            self.call("kill-server", allow_failure=True)
        except Exception as error:  # noqa: BLE001 - cleanup must still reap every owned client.
            errors.append(repr(error))
        for client in self.clients:
            try:
                client.process.wait(timeout=2)
            except subprocess.TimeoutExpired:
                client.process.kill()
                client.process.wait(timeout=2)
                errors.append(f"{client.label}: forced client kill")
            client.drain()
            self.trace("client-exit", label=client.label, status=client.process.returncode)
            if client.process.returncode != 0:
                errors.append(f"{client.label}: exit {client.process.returncode}")
            if client.terminal:
                if termios.tcgetattr(client.slave) != client.before:
                    errors.append(f"{client.label}: terminal state not restored")
                os.close(client.master)
                os.close(client.slave)
            else:
                client.process.stdin.close()
                client.process.stdout.close()
                if client.pending:
                    errors.append(f"{client.label}: unterminated output {client.pending!r}")
            client.raw.close()
            client.error.close()
        self.trace("cleanup-end", errors=errors)
        assert not errors, errors


def cli_wake(check):
    waiter = Client(check, "waiter", ["wait-for", "-v", "-E", EVENT, ";", "display-message", "-p", "CLI_DONE"])
    check.fact("listing-before", len(check.registered(1)), 1)
    check.call("rename-window", "-t", check.window, "cli-fired")
    check.until("CLI exited after event", lambda: waiter.process.poll() is not None)
    check.pump(0)
    check.fact("stdout", [check.normalize(line) for line in waiter.lines],
               check.event_lines("initial", "cli-fired") + ["CLI_DONE"])
    check.fact("exit", waiter.process.returncode, 0)
    check.fact("listing-after", check.waiters(), [])


def cli_filter(check):
    waiter = Client(check, "waiter", ["wait-for", "-v", "-E", "-F", "0", EVENT,
                                      ";", "display-message", "-p", "CLI_DONE"])
    name, = check.registered(1)
    check.identities[name] = "<waiter>"
    expected = []
    for old, new in [("initial", "filtered-one"), ("filtered-one", "filtered-two")]:
        check.call("rename-window", "-t", check.window, new)
        expected += check.event_lines(old, new)
        count = len(expected)
        check.until(new + " printed", lambda count=count: len(waiter.lines) >= count)
        check.fact(new + "-stdout", check.payload(waiter), expected.copy())
        listed = [check.normalize(item) for item in check.waiters()]
        check.fact(new + "-still-waiting", [waiter.process.poll(), listed], [None, ["<waiter>"]])
    check.call("wait-for", "-E", "-w", name, EVENT)
    check.until("CLI exited after explicit wake", lambda: waiter.process.poll() is not None)
    check.pump(0)
    check.fact("stdout", [check.normalize(line) for line in waiter.lines], expected + ["CLI_DONE"])
    check.fact("exit", waiter.process.returncode, 0)
    check.fact("listing-after", check.waiters(), [])


def control_wake(check):
    a, b = check.control("A"), check.control("B")
    start_a = check.queue_wait(a, "A_DONE")
    check.registered(1)
    start_b = len(b.lines)
    check.fire_control(b, f"rename-window -t {check.window} control-fired", "B_DONE")
    check.until("A resumed", lambda: a.completed_marker("A_DONE"))
    check.check_delivery(a, check.event_lines("initial", "control-fired"), "A_DONE")
    check.fact("B-no-verbose-leak", check.payload(b), [])
    check.fact("B-guards", [[frame["body"], frame["end"]] for frame in b.frames[-2:]],
               [[[], "end"], [["B_DONE"], "end"]])
    check.fact("listing-after", check.waiters(), [])
    check.facts["A-stream"] = a.segment(start_a)
    check.facts["B-stream"] = b.segment(start_b)


def control_interleaved(check):
    a, c, b = check.control("A"), check.control("C"), check.control("B")
    start_a = check.queue_wait(a, "A_DONE", "0")
    name_a, = check.registered(1)
    start_c = check.queue_wait(c, "C_DONE", "#{==:#{new_name},control-two}")
    check.registered(2)
    start_b = len(b.lines)
    first = check.event_lines("initial", "control-one")
    second = check.event_lines("control-one", "control-two")
    third = check.event_lines("control-two", "control-three")

    check.fire_control(b, f"rename-window -t {check.window} control-one", "B_ONE")
    check.until("both waiters printed first event", lambda: len(check.payload(a)) == 4 and len(check.payload(c)) == 4)
    check.fact("pending-after-first", len(check.waiters()), 2)
    check.fire_control(b, f"rename-session -t {check.session} renamed", "B_UNRELATED")
    check.fact("unrelated-event-not-delivered", [check.payload(a), check.payload(c)], [first, first])
    check.fact("pending-after-unrelated", len(check.waiters()), 2)

    check.fire_control(b, f"rename-window -t {check.window} control-two", "B_TWO")
    check.until("C resumed on matching filter", lambda: c.completed_marker("C_DONE"))
    check.fact("only-false-waiter-remains", check.waiters() == [name_a], True)
    check.fact("false-marker-still-blocked", "A_DONE" in a.lines, False)
    check.fire_control(b, f"rename-window -t {check.window} control-three", "B_THREE")
    check.until("false waiter printed third event", lambda: len(check.payload(a)) == 12)
    check.call("wait-for", "-E", "-w", name_a, EVENT)
    check.until("A explicitly resumed", lambda: a.completed_marker("A_DONE"))
    check.check_delivery(a, first + second + third, "A_DONE")
    check.check_delivery(c, first + second, "C_DONE")
    check.fact("B-no-verbose-leak", check.payload(b), [])
    check.fact("listing-after", check.waiters(), [])
    for client, start in [(a, start_a), (b, start_b), (c, start_c)]:
        check.facts[client.label + "-stream"] = client.segment(start)


def pty_view(check):
    check.call("bind-key", "-n", "C-t", "wait-for", "-v", "-E", EVENT)
    client = Client(check, "attached", ["attach-session", "-t", check.session], terminal=True)
    check.until("PTY attached", lambda: check.call("list-clients", "-F", "#{client_pid}").splitlines()
                == [str(client.process.pid)])
    check.fact("controlling-terminal", os.tcgetpgrp(client.master) == client.process.pid, True)
    check.fact("mode-before", check.call("display-message", "-p", "-t", check.pane, "#{pane_mode}"), "\n")
    client.send(b"\x14")
    listed = check.registered(1)
    name, = listed
    check.fact("listing-before", len(listed), 1)
    check.call("rename-window", "-t", check.window, "pty-fired")
    check.until("attached waiter woken", lambda: not check.waiters())
    check.fact("mode-after", check.call("display-message", "-p", "-t", check.pane, "#{pane_mode}"), "view-mode\n")
    capture = check.call("capture-pane", "-p", "-M", "-t", check.pane)
    check.facts["capture"] = check.normalize(capture)
    check.fact("view-payload", check.normalize(capture).splitlines()[:4], check.event_lines("initial", "pty-fired"))
    check.fact("view-rest-empty", all(line == "" for line in capture.splitlines()[4:]), True)
    check.fact("listing-after", check.waiters(), [])
    check.call("detach-client", "-t", name)
    check.until("PTY detached normally", lambda: client.process.poll() is not None)
    check.fact("detach-exit", client.process.returncode, 0)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--socket-dir", type=Path, required=True)
    parser.add_argument("--evidence", type=Path, required=True)
    args = parser.parse_args()
    # Refuse standalone execution outside the sandbox even with a plausible socket.
    assert args.binary == Path("/tmp/work/bin/tmux")
    assert args.socket_dir == Path("/tmp/work/sockets")
    assert args.evidence == Path("/tmp/work/evidence")
    assert os.environ.get("TMUX_TMPDIR") == str(args.socket_dir) and "TMUX" not in os.environ
    deadline = time.monotonic() + RUN_SECONDS
    summary = {}
    for name, scenario in [("cli-wake", cli_wake), ("cli-filter", cli_filter),
                           ("control-wake", control_wake), ("control-interleaved", control_interleaved),
                           ("pty-view", pty_view)]:
        check = Check(args, name, deadline)
        failures = []
        try:
            check.setup()
            scenario(check)
        except Exception:  # noqa: BLE001 - retain failure evidence and run independent scenarios.
            failures.append(traceback.format_exc())
            check.trace("scenario-failed", error=failures[-1])
        finally:
            try:
                check.cleanup()
            except Exception:  # noqa: BLE001 - report cleanup errors alongside the original failure.
                failures.append(traceback.format_exc())
        status = "FAIL" if failures else "PASS"
        result = {"status": status, "observations": check.facts}
        (check.evidence / "result.json").write_text(json.dumps(result, indent=2) + "\n")
        (check.evidence / "failures.log").write_text("\n".join(failures))
        summary[name] = result
        print(f"{status}: {name}", flush=True)
    (args.evidence / "results.json").write_text(json.dumps(summary, indent=2) + "\n")
    return int(any(result["status"] != "PASS" for result in summary.values()))


if __name__ == "__main__":
    raise SystemExit(main())
