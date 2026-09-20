#!/usr/bin/env python3
"""Bounded real-PTY smoke check for the fixed tmux client lifecycle."""

import argparse
import errno
import fcntl
import json
import os
import select
import signal
import struct
import subprocess
import termios
import time
import traceback
from contextlib import contextmanager
from pathlib import Path

COMMAND_OUTPUT_LIMIT = 64 * 1024
TRANSCRIPT_LIMIT = 1024 * 1024
RUN_LIMIT_SECONDS = 85
COMMAND_TIMEOUT_SECONDS = 3.0


class CheckFailure(RuntimeError):
    pass


class CheckTimeout(CheckFailure):
    pass


class SystemClock:
    @staticmethod
    def monotonic():
        return time.monotonic()

    @staticmethod
    def monotonic_ns():
        return time.monotonic_ns()

    @staticmethod
    def utc_now():
        return utc_now()


class CommandOutput(bytes):
    def __new__(cls, data, completed_monotonic_ns):
        output = super().__new__(cls, data)
        output.completed_monotonic_ns = completed_monotonic_ns
        return output


class EvidenceWriter:
    def __init__(self, sink, relative_path):
        self.sink = sink
        self.relative_path = relative_path
        self.closed = False
        self.sink.write_bytes(relative_path, b"")

    def write(self, data):
        if self.closed:
            raise ValueError("write to closed evidence writer")
        self.sink.append_bytes(self.relative_path, data)
        return len(data)

    def flush(self):
        if self.closed:
            raise ValueError("flush of closed evidence writer")

    def close(self):
        self.closed = True


class EvidenceSink:
    def __init__(self, root, buffer_limit=None, persistence=None):
        self.root = root
        self.buffer_limit = buffer_limit
        self.persistence = persistence or self._persist
        self.deferred = False
        self.pending = []
        self.pending_bytes = 0

    @staticmethod
    def _persist(path, data, append):
        path.parent.mkdir(parents=True, exist_ok=True)
        with path.open("ab" if append else "wb") as output:
            output.write(data)

    def _path(self, relative_path):
        relative = Path(relative_path)
        if relative.is_absolute() or ".." in relative.parts:
            raise ValueError(f"evidence path must be relative to its root: {relative}")
        return self.root / relative

    @staticmethod
    def _operation_size(path, data):
        return len(data) + len(os.fsencode(path)) + 32

    def _write(self, relative_path, data, append):
        path = self._path(relative_path)
        payload = bytes(data)
        if not self.deferred:
            self.persistence(path, payload, append)
            return

        size = self._operation_size(path, payload)
        if self.buffer_limit is not None and self.pending_bytes + size > self.buffer_limit:
            errors = self._flush_errors()
            try:
                self.persistence(path, payload, append)
            except Exception as error:  # noqa: BLE001 - report every persistence failure.
                errors.append(f"{path}: {type(error).__name__}: {error}")
            detail = f"evidence buffer limit {self.buffer_limit} bytes exceeded"
            if errors:
                detail += "; persistence failures: " + "; ".join(errors)
            raise CheckFailure(detail)

        self.pending.append((path, payload, append))
        self.pending_bytes += size

    def write_bytes(self, relative_path, data):
        self._write(relative_path, data, False)

    def append_bytes(self, relative_path, data):
        self._write(relative_path, data, True)

    def write_text(self, relative_path, text):
        self.write_bytes(relative_path, text.encode("utf-8"))

    def append_text(self, relative_path, text):
        self.append_bytes(relative_path, text.encode("utf-8"))

    def writer(self, relative_path):
        return EvidenceWriter(self, relative_path)

    def read_bytes(self, relative_path):
        path = self._path(relative_path)
        data = path.read_bytes() if path.exists() else b""
        for pending_path, payload, append in self.pending:
            if pending_path != path:
                continue
            data = data + payload if append else payload
        return data

    def _flush_errors(self):
        pending, self.pending = self.pending, []
        self.pending_bytes = 0
        errors = []
        for path, data, append in pending:
            try:
                self.persistence(path, data, append)
            except Exception as error:  # noqa: BLE001 - attempt every owned write.
                errors.append(f"{path}: {type(error).__name__}: {error}")
        return errors

    def flush(self):
        errors = self._flush_errors()
        if errors:
            raise CheckFailure("evidence persistence failed: " + "; ".join(errors))

    @contextmanager
    def defer(self):
        if self.buffer_limit is None:
            raise CheckFailure("deferred evidence requires a buffer limit")
        if self.deferred:
            raise CheckFailure("nested deferred evidence windows are not supported")
        self.deferred = True
        try:
            yield
        except BaseException as error:
            self.deferred = False
            try:
                self.flush()
            except Exception as flush_error:  # noqa: BLE001 - report both failures.
                raise CheckFailure(
                    f"measurement failed with {type(error).__name__}: {error}; "
                    f"evidence flush also failed: {flush_error}"
                ) from error
            raise
        else:
            self.deferred = False
            self.flush()


def utc_now():
    return time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())


def jsonable_termios(snapshot):
    values = list(snapshot[:6])
    values.append(
        [value.hex() if isinstance(value, bytes) else value for value in snapshot[6]]
    )
    return values


class Check:
    def __init__(
        self,
        binary,
        socket_path,
        evidence,
        *,
        evidence_buffer_limit=None,
        persistence=None,
        clock=None,
    ):
        self.binary = str(binary)
        self.socket = str(socket_path)
        self.evidence = evidence
        self.clock = clock or SystemClock()
        self.sink = EvidenceSink(evidence, evidence_buffer_limit, persistence)
        self.commands_dir = evidence / "commands"
        self.commands_dir.mkdir()
        self.started_wall = self.clock.utc_now()
        self.started = self.clock.monotonic()
        self.deadline = self.started + RUN_LIMIT_SECONDS
        self.command_number = 0
        self.facts = []
        self.clients = []
        self.server_may_be_owned = False

    def trace(self, stage, **details):
        record = {
            "timestamp": self.clock.utc_now(),
            "elapsed_seconds": round(self.clock.monotonic() - self.started, 6),
            "stage": stage,
            **details,
        }
        self.sink.append_text("trace.jsonl", json.dumps(record, sort_keys=True) + "\n")

    def evidence_writer(self, relative_path):
        return self.sink.writer(relative_path)

    def deferred_evidence(self):
        return self.sink.defer()

    def flush_evidence(self):
        self.sink.flush()

    def fact(self, name, passed, **details):
        record = {"name": name, "passed": bool(passed), **details}
        self.facts.append(record)
        self.trace("fact", **record)
        if not passed:
            raise CheckFailure(f"failed fact: {name}: {details}")

    def tmux_argv(self, *args):
        return [self.binary, "-S", self.socket, "-f", "/dev/null", *args]

    def run_tmux(
        self,
        label,
        *args,
        timeout=COMMAND_TIMEOUT_SECONDS,
        check=True,
        allow_expired=False,
    ):
        if not allow_expired and self.clock.monotonic() >= self.deadline:
            raise CheckTimeout("overall check deadline reached before command")
        if not allow_expired:
            timeout = min(timeout, max(0.1, self.deadline - self.clock.monotonic()))
        argv = self.tmux_argv(*args)
        self.command_number += 1
        prefix = f"{self.command_number:04d}-{label}"
        started_wall = self.clock.utc_now()
        started_mono_ns = self.clock.monotonic_ns()
        timed_out = False
        process = subprocess.Popen(
            argv,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
        )
        try:
            stdout, stderr = process.communicate(timeout=timeout)
        except subprocess.TimeoutExpired:
            timed_out = True
            process.kill()
            stdout, stderr = process.communicate(timeout=0.5)
        except BaseException:
            process.kill()
            process.communicate(timeout=0.5)
            raise

        completed_mono_ns = self.clock.monotonic_ns()
        finished_wall = self.clock.utc_now()
        self.sink.write_bytes(
            f"commands/{prefix}.stdout", stdout[:COMMAND_OUTPUT_LIMIT]
        )
        self.sink.write_bytes(
            f"commands/{prefix}.stderr", stderr[:COMMAND_OUTPUT_LIMIT]
        )
        metadata = {
            "number": self.command_number,
            "label": label,
            "argv": argv,
            "started": started_wall,
            "finished": finished_wall,
            "duration_seconds": round(
                (completed_mono_ns - started_mono_ns) / 1_000_000_000.0, 6
            ),
            "completed_monotonic_ns": completed_mono_ns,
            "exit_status": process.returncode,
            "timed_out": timed_out,
            "stdout_file": f"commands/{prefix}.stdout",
            "stderr_file": f"commands/{prefix}.stderr",
            "stdout_bytes": len(stdout),
            "stderr_bytes": len(stderr),
            "output_limit": COMMAND_OUTPUT_LIMIT,
        }
        self.sink.append_text(
            "commands.jsonl", json.dumps(metadata, sort_keys=True) + "\n"
        )

        if len(stdout) > COMMAND_OUTPUT_LIMIT or len(stderr) > COMMAND_OUTPUT_LIMIT:
            raise CheckFailure(f"{label} exceeded the command output limit")
        if timed_out:
            raise CheckTimeout(f"{label} timed out after {timeout:.3f}s")
        if check and process.returncode != 0:
            raise CheckFailure(
                f"{label} exited {process.returncode}; see {prefix}.stderr"
            )
        return CommandOutput(stdout, completed_mono_ns)

    def poll(self, label, probe, timeout=5.0):
        stop = min(self.deadline, self.clock.monotonic() + timeout)
        last = None
        while self.clock.monotonic() < stop:
            matched, last = probe()
            if matched:
                self.trace("poll-matched", label=label, observed=last)
                return last
            time.sleep(0.1)
        raise CheckTimeout(f"{label} did not match; last observation: {last!r}")

    def identity(self, target):
        output = (
            self.run_tmux(
                "display-identity",
                "display-message",
                "-p",
                "-t",
                target,
                "#{session_id}\t#{pane_id}\t#{pane_pid}\t#{pane_dead}",
            )
            .decode("utf-8", "strict")
            .strip()
        )
        fields = output.split("\t")
        if len(fields) != 4:
            raise CheckFailure(f"unexpected identity output: {output!r}")
        return {
            "session_id": fields[0],
            "pane_id": fields[1],
            "pane_pid": int(fields[2]),
            "pane_dead": fields[3],
        }

    def assert_identity(self, name, target, expected):
        observed = self.identity(target)
        same = observed == expected
        alive = True
        try:
            os.kill(expected["pane_pid"], 0)
        except OSError:
            alive = False
        self.fact(
            name,
            same and alive,
            expected=expected,
            observed=observed,
            pane_pid_alive=alive,
        )

    def wait_attached(self, client, session_name):
        def probe():
            text = (
                self.run_tmux(
                    "list-clients",
                    "list-clients",
                    "-F",
                    "#{client_pid}\t#{client_session}\t#{client_width}\t#{client_height}",
                )
                .decode("utf-8", "strict")
                .strip()
            )
            for line in text.splitlines():
                fields = line.split("\t")
                if len(fields) == 4 and fields[0] == str(client.process.pid):
                    return fields[1] == session_name, fields
            return False, text

        fields = self.poll(f"{client.label} attached", probe)
        self.fact(
            f"{client.label}-attached-to-exact-session",
            fields[1] == session_name,
            client_pid=client.process.pid,
            client_session=fields[1],
        )

    def client_tty(self, client):
        output = (
            self.run_tmux(
                "client-tty",
                "list-clients",
                "-F",
                "#{client_pid}\t#{client_tty}",
            )
            .decode("utf-8", "strict")
            .splitlines()
        )
        for line in output:
            fields = line.split("\t")
            if len(fields) == 2 and fields[0] == str(client.process.pid):
                return fields[1]
        raise CheckFailure(f"client tty not found for pid {client.process.pid}")

    def spawn_attached(self, label, target, rows=24, columns=80):
        client = AttachedClient(self, label, target, rows, columns)
        self.clients.append(client)
        return client

    def cleanup(self):
        self.trace("cleanup-start")
        errors = []
        for client in self.clients:
            try:
                client.cleanup()
            except Exception as error:  # noqa: BLE001 - finish all owned cleanup.
                detail = f"client {client.label}: {type(error).__name__}: {error}"
                errors.append(detail)
                self.trace("cleanup-client-error", label=client.label, error=repr(error))
        if self.server_may_be_owned:
            try:
                self.run_tmux(
                    "cleanup-kill-server",
                    "kill-server",
                    timeout=2.0,
                    allow_expired=True,
                )
            except Exception as error:  # noqa: BLE001 - record after bounded cleanup.
                detail = f"server: {type(error).__name__}: {error}"
                errors.append(detail)
                self.trace("cleanup-server-error", error=repr(error))
        self.trace("cleanup-finished", errors=errors)
        return errors


class AttachedClient:
    def __init__(self, check, label, target, rows, columns):
        self.check = check
        self.label = label
        self.master_fd, self.slave_fd = os.openpty()
        self.process = None
        self.transcript_path = f"pty-{label}.raw"
        self.transcript = check.evidence_writer(self.transcript_path)
        self.transcript_bytes = 0
        self.set_winsize(rows, columns)
        self.before = termios.tcgetattr(self.slave_fd)
        check.sink.write_text(
            f"termios-{label}-before.json",
            json.dumps(jsonable_termios(self.before)) + "\n",
        )
        argv = check.tmux_argv("attach-session", "-t", target)
        check.trace(
            "pty-client-launch",
            label=label,
            argv=argv,
            rows=rows,
            columns=columns,
            transcript=f"pty-{label}.raw",
            streams="stdin, stdout, and stderr share the owned PTY slave",
        )

        def create_controlling_terminal():
            os.setsid()
            fcntl.ioctl(0, termios.TIOCSCTTY, 0)

        try:
            self.process = subprocess.Popen(
                argv,
                stdin=self.slave_fd,
                stdout=self.slave_fd,
                stderr=self.slave_fd,
                close_fds=True,
                preexec_fn=create_controlling_terminal,  # noqa: PLW1509 - single-threaded helper.
            )
            child_session = os.getsid(self.process.pid)
            terminal_foreground_group = os.tcgetpgrp(self.master_fd)
            child_stdin_rdev = os.stat(f"/proc/{self.process.pid}/fd/0").st_rdev
            slave_rdev = os.fstat(self.slave_fd).st_rdev
            check.fact(
                f"{label}-owns-controlling-terminal",
                child_session == self.process.pid
                and terminal_foreground_group == self.process.pid
                and child_stdin_rdev == slave_rdev,
                client_pid=self.process.pid,
                child_session=child_session,
                terminal_foreground_group=terminal_foreground_group,
                child_stdin_rdev=child_stdin_rdev,
                slave_rdev=slave_rdev,
            )
            os.set_blocking(self.master_fd, False)
        except BaseException:
            self.cleanup()
            raise

    def set_winsize(self, rows, columns):
        packed = struct.pack("HHHH", rows, columns, 0, 0)
        fcntl.ioctl(self.slave_fd, termios.TIOCSWINSZ, packed)
        self.check.trace(
            "pty-winsize-set", label=self.label, rows=rows, columns=columns
        )

    def drain(self):
        while True:
            try:
                chunk = os.read(self.master_fd, 65536)
            except BlockingIOError:
                return
            except OSError as error:
                if error.errno == errno.EIO:
                    return
                raise
            if not chunk:
                return
            self.transcript_bytes += len(chunk)
            if self.transcript_bytes > TRANSCRIPT_LIMIT:
                raise CheckFailure(f"{self.label} PTY transcript exceeded limit")
            self.transcript.write(chunk)
            self.transcript.flush()

    def wait_raw(self):
        stop = min(self.check.deadline, self.check.clock.monotonic() + 2.0)
        while self.check.clock.monotonic() < stop:
            current = termios.tcgetattr(self.slave_fd)
            if current != self.before:
                self.check.fact(
                    f"{self.label}-termios-entered-client-mode",
                    True,
                    before=jsonable_termios(self.before),
                    attached=jsonable_termios(current),
                )
                return
            time.sleep(0.05)
        self.check.fact(f"{self.label}-termios-entered-client-mode", False)

    def write(self, data, stage):
        written = os.write(self.master_fd, data)
        self.check.trace(
            "pty-write", label=self.label, action=stage, hex=data.hex(), bytes=written
        )
        if written != len(data):
            raise CheckFailure(f"short PTY write for {self.label}")

    def send_signal(self, signum):
        os.kill(self.process.pid, signum)
        self.check.trace(
            "client-signal",
            label=self.label,
            pid=self.process.pid,
            signal=signal.Signals(signum).name,
        )

    def wait_exit(self, timeout=5.0):
        stop = min(self.check.deadline, self.check.clock.monotonic() + timeout)
        while self.process.poll() is None and self.check.clock.monotonic() < stop:
            readable, _, _ = select.select([self.master_fd], [], [], 0.05)
            if readable:
                self.drain()
        if self.process.poll() is None:
            raise CheckTimeout(f"attached client {self.label} did not exit")
        for _ in range(4):
            readable, _, _ = select.select([self.master_fd], [], [], 0.05)
            if readable:
                self.drain()
        self.transcript.flush()
        after = termios.tcgetattr(self.slave_fd)
        self.check.sink.write_text(
            f"termios-{self.label}-after.json",
            json.dumps(jsonable_termios(after)) + "\n",
        )
        self.check.trace(
            "pty-client-exit",
            label=self.label,
            pid=self.process.pid,
            exit_status=self.process.returncode,
            transcript_bytes=self.transcript_bytes,
        )
        return self.process.returncode, after

    def raw_transcript(self):
        self.transcript.flush()
        return self.check.sink.read_bytes(self.transcript_path)

    def close_fds(self):
        errors = []
        if not self.transcript.closed:
            try:
                self.transcript.close()
            except Exception as error:  # noqa: BLE001 - close remaining owned fds.
                errors.append(("transcript", error))
        for name in ("master_fd", "slave_fd"):
            fd = getattr(self, name, -1)
            if fd != -1:
                try:
                    os.close(fd)
                except OSError as error:
                    errors.append((name, error))
                finally:
                    setattr(self, name, -1)
        if errors:
            details = "; ".join(f"{name}: {error!r}" for name, error in errors)
            raise CheckFailure(f"failed to close {self.label} resources: {details}") from errors[0][1]

    def cleanup(self):
        errors = []
        try:
            if self.process is not None and self.process.poll() is None:
                self.process.terminate()
                try:
                    self.process.wait(timeout=0.5)
                except subprocess.TimeoutExpired:
                    self.process.kill()
                    self.process.wait(timeout=0.5)
        except Exception as error:  # noqa: BLE001 - still close every owned resource.
            errors.append(error)
        try:
            self.close_fds()
        except Exception as error:  # noqa: BLE001 - propagate after all cleanup.
            errors.append(error)
        if errors:
            details = "; ".join(f"{type(error).__name__}: {error}" for error in errors)
            raise CheckFailure(f"failed to clean up {self.label}: {details}") from errors[0]


def run_lifecycle(check):
    session_name = f"soma-pty-{os.getpid()}"
    target = f"={session_name}:"
    check.trace("create-session", session=session_name, target=target)
    check.server_may_be_owned = True
    check.run_tmux(
        "new-session",
        "new-session",
        "-d",
        "-s",
        session_name,
        "-x",
        "80",
        "-y",
        "24",
        "exec sleep 120",
    )
    check.run_tmux("status-off", "set-option", "-t", target, "status", "off")
    check.run_tmux(
        "window-size-latest",
        "set-window-option",
        "-t",
        target,
        "window-size",
        "latest",
    )
    original = check.identity(target)
    pane_pid_alive = True
    try:
        os.kill(original["pane_pid"], 0)
    except OSError:
        pane_pid_alive = False
    check.fact(
        "initial-session-pane-process-live",
        original["pane_dead"] == "0" and pane_pid_alive,
        identity=original,
        pane_pid_alive=pane_pid_alive,
    )

    normal = check.spawn_attached("normal-detach", target)
    check.wait_attached(normal, session_name)
    normal.wait_raw()
    normal.set_winsize(31, 97)
    normal.send_signal(signal.SIGWINCH)

    def resized():
        clients = (
            check.run_tmux(
                "resize-list-clients",
                "list-clients",
                "-F",
                "#{client_pid}\t#{client_width}\t#{client_height}",
            )
            .decode("utf-8", "strict")
            .splitlines()
        )
        client_size = None
        for line in clients:
            fields = line.split("\t")
            if len(fields) == 3 and fields[0] == str(normal.process.pid):
                client_size = fields[1:]
        layout = (
            check.run_tmux(
                "resize-display",
                "display-message",
                "-p",
                "-t",
                target,
                "#{window_width}\t#{window_height}\t#{pane_width}\t#{pane_height}",
            )
            .decode("utf-8", "strict")
            .strip()
            .split("\t")
        )
        observed = {"client": client_size, "window_pane": layout}
        return client_size == ["97", "31"] and layout == [
            "97",
            "31",
            "97",
            "31",
        ], observed

    resize_observed = check.poll("PTY resize propagated", resized)
    check.fact("owned-pty-resize-propagated", True, observed=resize_observed)
    normal.write(b"\x02d", "actual-C-b-d")
    status, restored = normal.wait_exit()
    transcript = normal.raw_transcript()
    check.fact("normal-detach-exit-status", status == 0, exit_status=status)
    check.fact(
        "normal-detach-message",
        f"[detached (from session {session_name})]".encode() in transcript,
        transcript="pty-normal-detach.raw",
    )
    check.fact(
        "normal-detach-complete-termios-restored",
        restored == normal.before,
        before=jsonable_termios(normal.before),
        after=jsonable_termios(restored),
    )
    check.assert_identity("identity-survives-normal-detach", target, original)

    suspended = check.spawn_attached("suspend-resume", target)
    check.wait_attached(suspended, session_name)
    suspended.wait_raw()
    suspended_tty = check.client_tty(suspended)
    sigtstp_mask = 1 << (signal.SIGTSTP - 1)
    before_suspend_status = Path(f"/proc/{suspended.process.pid}/status").read_text(
        encoding="utf-8"
    )
    before_sigign = int(
        next(
            line.split()[1]
            for line in before_suspend_status.splitlines()
            if line.startswith("SigIgn:")
        ),
        16,
    )
    if before_sigign & sigtstp_mask == 0:
        raise CheckFailure("attached client did not ignore SIGTSTP before suspend")
    check.run_tmux("suspend-client", "suspend-client", "-t", suspended_tty)

    def stopped_after_restore():
        status = Path(f"/proc/{suspended.process.pid}/status").read_text(
            encoding="utf-8"
        )
        state = next(
            (line.split()[1] for line in status.splitlines() if line.startswith("State:")),
            None,
        )
        sigign = int(
            next(
                line.split()[1]
                for line in status.splitlines()
                if line.startswith("SigIgn:")
            ),
            16,
        )
        current = termios.tcgetattr(suspended.slave_fd)
        observed = {
            "process_state": state,
            "sigtstp_ignored": bool(sigign & sigtstp_mask),
            "termios": jsonable_termios(current),
        }
        return sigign & sigtstp_mask == 0 and current == suspended.before, observed

    suspended_observed = check.poll(
        "suspend notification followed restore join", stopped_after_restore
    )
    check.fact(
        "suspend-restores-termios-before-client-stop",
        True,
        observed=suspended_observed,
    )
    suspended.send_signal(signal.SIGCONT)
    check.wait_attached(suspended, session_name)
    suspended.wait_raw()
    suspended.write(b"\x02d", "actual-C-b-d-after-resume")
    status, restored = suspended.wait_exit()
    check.fact("suspend-resume-detach-exit-status", status == 0, exit_status=status)
    check.fact(
        "suspend-resume-complete-termios-restored",
        restored == suspended.before,
        before=jsonable_termios(suspended.before),
        after=jsonable_termios(restored),
    )
    check.assert_identity("identity-survives-suspend-resume", target, original)

    reattach = check.spawn_attached("reattach", target, rows=26, columns=84)
    check.wait_attached(reattach, session_name)
    reattach.wait_raw()
    check.assert_identity("identity-survives-reattach", target, original)
    reattach.write(b"\x02d", "actual-C-b-d")
    status, restored = reattach.wait_exit()
    transcript = reattach.raw_transcript()
    check.fact("reattach-detach-exit-status", status == 0, exit_status=status)
    check.fact(
        "reattach-detach-message",
        f"[detached (from session {session_name})]".encode() in transcript,
        transcript="pty-reattach.raw",
    )
    check.fact(
        "reattach-complete-termios-restored",
        restored == reattach.before,
        before=jsonable_termios(reattach.before),
        after=jsonable_termios(restored),
    )
    check.assert_identity("identity-survives-second-detach", target, original)

    for label, signum, message in (
        ("sigterm", signal.SIGTERM, b"[terminated]"),
        ("sighup", signal.SIGHUP, b"[lost tty]"),
    ):
        client = check.spawn_attached(label, target)
        check.wait_attached(client, session_name)
        client.wait_raw()
        client.send_signal(signum)
        status, restored = client.wait_exit()
        transcript = client.raw_transcript()
        check.fact(f"{label}-exit-status", status == 1, exit_status=status)
        check.fact(
            f"{label}-exit-message",
            message in transcript,
            expected=message.decode(),
            transcript=f"pty-{label}.raw",
        )
        check.fact(
            f"{label}-complete-termios-restored",
            restored == client.before,
            before=jsonable_termios(client.before),
            after=jsonable_termios(restored),
        )
        check.assert_identity(f"identity-survives-{label}", target, original)


def parse_args():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True, type=Path)
    parser.add_argument("--socket", required=True, type=Path)
    parser.add_argument("--evidence", required=True, type=Path)
    return parser.parse_args()


def main():
    args = parse_args()
    if not args.binary.is_absolute() or not args.socket.is_absolute():
        raise SystemExit("--binary and --socket must be absolute paths")
    binary = args.binary.resolve(strict=True)
    if not binary.is_file() or not os.access(binary, os.X_OK):
        raise SystemExit(f"binary is not an executable file: {binary}")
    if os.path.lexists(args.socket):
        raise SystemExit(f"refusing to use existing socket: {args.socket}")
    if not os.environ.get("TERM"):
        raise SystemExit("TERM must be set by the controlled namespace environment")

    args.evidence.mkdir(parents=True, exist_ok=True)
    if any(args.evidence.iterdir()):
        raise SystemExit(f"evidence directory must be empty: {args.evidence}")

    check = Check(binary, args.socket, args.evidence)
    outcome = "failed"
    error = None
    cleanup_errors = []

    def alarm_handler(_signum, _frame):
        raise CheckTimeout(f"overall runtime exceeded {RUN_LIMIT_SECONDS}s")

    signal.signal(signal.SIGALRM, alarm_handler)
    signal.alarm(RUN_LIMIT_SECONDS)
    try:
        check.trace(
            "start",
            binary=str(binary),
            socket=str(args.socket),
            evidence=str(args.evidence),
            pid=os.getpid(),
            term=os.environ["TERM"],
        )
        check.fact("socket-absent-before-start", not os.path.lexists(args.socket))
        run_lifecycle(check)
        outcome = "passed"
    except Exception as caught:  # noqa: BLE001 - preserve every unexpected failure.
        error = f"{type(caught).__name__}: {caught}"
        check.trace("failure", error=error)
        (args.evidence / "error.log").write_text(
            traceback.format_exc(), encoding="utf-8"
        )
    finally:
        signal.alarm(0)
        cleanup_errors = check.cleanup()
        if cleanup_errors:
            cleanup_error = "cleanup failures: " + "; ".join(cleanup_errors)
            error = f"{error}; {cleanup_error}" if error else cleanup_error
            outcome = "failed"
        report = {
            "outcome": outcome,
            "error": error,
            "cleanup_errors": cleanup_errors,
            "binary": str(binary),
            "socket": str(args.socket),
            "started": check.started_wall,
            "finished": utc_now(),
            "duration_seconds": round(check.clock.monotonic() - check.started, 6),
            "facts": check.facts,
        }
        (args.evidence / "facts.json").write_text(
            json.dumps(report, indent=2, sort_keys=True) + "\n", encoding="utf-8"
        )

    if outcome != "passed":
        print(error, file=os.sys.stderr)
        return 1
    print(f"PASS: evidence written to {args.evidence}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
