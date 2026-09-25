#!/usr/bin/env python3
"""Black-box WP7 control lifecycle QA for ordinary and shared endpoints."""

import argparse
import array
import errno
import fcntl
import importlib.util
import json
import os
import select
import signal
import struct
import subprocess
import termios
import time
import traceback
from pathlib import Path

HARNESS_PATH = Path(__file__).with_name("check-control-disconnect.py")
HARNESS_SPEC = importlib.util.spec_from_file_location("wp7_control_harness", HARNESS_PATH)
if HARNESS_SPEC is None or HARNESS_SPEC.loader is None:
    raise RuntimeError(f"cannot load control harness: {HARNESS_PATH}")
HARNESS = importlib.util.module_from_spec(HARNESS_SPEC)
HARNESS_SPEC.loader.exec_module(HARNESS)

SESSION = b"wp7-control"
EXIT_SESSION = b"wp7-control-exit"
RUN_LIMIT_SECONDS = 65.0
PIPE_CAPACITY_BYTES = 4096
MAX_CAPTURE_BYTES = 8 * 1024 * 1024
CC_START = b"\x1bP1000p"
CC_REPLY = b"WP7_CC_BIDIRECTIONAL_REPLY"

HARNESS.SESSION = SESSION
HARNESS.RUN_LIMIT_SECONDS = RUN_LIMIT_SECONDS


class PtyControlClient:
    def __init__(self, check, label, socket_path, session):
        self.check = check
        self.label = label
        self.socket_path = socket_path
        self.master_fd, self.slave_fd = os.openpty()
        self.slave_name = os.ttyname(self.slave_fd)
        self.before = termios.tcgetattr(self.slave_fd)
        self.transcript = bytearray()
        self.disconnected = False
        packed = struct.pack("HHHH", 24, 80, 0, 0)
        fcntl.ioctl(self.slave_fd, termios.TIOCSWINSZ, packed)
        argv = check.tmux_argv_for(
            socket_path,
            b"-CC",
            b"attach-session",
            b"-t",
            b"=" + session,
        )
        prefix = check.command_prefix(label)
        check.record_argv(prefix, argv)
        check.trace(
            "pty-control-start",
            label=label,
            argv=[os.fsdecode(item) for item in argv],
            slave=self.slave_name,
        )

        def create_controlling_terminal():
            os.setsid()
            fcntl.ioctl(0, termios.TIOCSCTTY, 0)

        self.process = subprocess.Popen(
            argv,
            stdin=self.slave_fd,
            stdout=self.slave_fd,
            stderr=self.slave_fd,
            close_fds=True,
            cwd=check.evidence,
            env=check.child_environment(),
            preexec_fn=create_controlling_terminal,  # noqa: PLW1509 - single-threaded helper.
        )
        os.set_blocking(self.master_fd, False)
        check.owned_clients.append(self)

    def drain_once(self):
        try:
            chunk = os.read(self.master_fd, 65536)
        except BlockingIOError:
            return None
        except OSError as error:
            if error.errno == errno.EIO:
                return b""
            raise
        if chunk:
            self.transcript.extend(chunk)
            if len(self.transcript) > MAX_CAPTURE_BYTES:
                self.check.fail(f"{self.label} transcript exceeded {MAX_CAPTURE_BYTES} bytes")
        return chunk

    def wait_for_output(self, label, predicate, timeout=5.0):
        stop = min(self.check.deadline, time.monotonic() + timeout)
        while time.monotonic() < stop:
            self.drain_once()
            if predicate(bytes(self.transcript)):
                self.check.trace(
                    "pty-control-output-match",
                    label=self.label,
                    assertion=label,
                    transcript_bytes=len(self.transcript),
                )
                return bytes(self.transcript)
            if self.process.poll() is not None:
                self.check.fail(
                    f"{self.label} exited {self.process.returncode} waiting for {label}"
                )
            select.select([self.master_fd], [], [], 0.02)
        self.check.fail(f"timed out waiting for {self.label} {label}")

    def write(self, label, payload):
        written = os.write(self.master_fd, payload)
        self.check.trace(
            "pty-control-input",
            label=self.label,
            action=label,
            bytes=written,
            value=os.fsdecode(payload),
        )
        self.check.assert_equal(f"{self.label}-{label}-complete-write", written, len(payload))

    def unread_bytes(self):
        pending = array.array("i", [0])
        fcntl.ioctl(self.master_fd, termios.FIONREAD, pending, True)
        return pending[0]

    def disconnect(self):
        if self.disconnected:
            return
        self.check.trace(
            "pty-control-disconnect",
            label=self.label,
            pid=self.process.pid,
            transcript_bytes=len(self.transcript),
        )
        os.close(self.slave_fd)
        self.slave_fd = None
        os.close(self.master_fd)
        self.master_fd = None
        self.disconnected = True

    def wait_exit(self, timeout=5.0):
        try:
            status = self.process.wait(timeout=self.check.remaining_timeout(timeout))
        except subprocess.TimeoutExpired:
            self.check.fail(f"{self.label} did not exit after PTY disconnect")
        self.check.trace("pty-control-exit", label=self.label, status=status)
        return status

    def save_transcript(self):
        (self.check.evidence / f"{self.label}.pty.raw").write_bytes(self.transcript)

    def cleanup(self):
        ok = True
        if self.process.poll() is None:
            try:
                os.killpg(self.process.pid, signal.SIGKILL)
                self.process.wait(timeout=1.0)
            except Exception as error:  # noqa: BLE001 - every owned process must be reaped.
                self.check.trace("cleanup-error", role=self.label, error=repr(error))
                ok = False
        for name in ("slave_fd", "master_fd"):
            descriptor = getattr(self, name)
            if descriptor is not None:
                try:
                    os.close(descriptor)
                except OSError:
                    ok = False
                setattr(self, name, None)
        self.save_transcript()
        return ok


class Wp7ControlLifecycleCheck(HARNESS.ControlDisconnectCheck):
    def __init__(self, binary, socket, evidence):
        super().__init__(binary, socket, evidence)
        self.deadline = self.started + RUN_LIMIT_SECONDS
        self.owned_clients = []
        self.foreground_server = None
        self.foreground_stdout = None
        self.foreground_stderr = None
        self.exit_socket = self.socket + b"-exit"
        self.observations = {}

    def tmux_argv_for(self, socket_path, *arguments, allow_start=False):
        argv = [self.binary]
        if not allow_start:
            argv.append(b"-N")
        argv.extend((b"-S", socket_path, b"-f", b"/dev/null", *arguments))
        return argv

    def run_tmux_for(
        self,
        label,
        socket_path,
        *arguments,
        allow_start=False,
        expected=0,
    ):
        return self.run_process(
            label,
            self.tmux_argv_for(socket_path, *arguments, allow_start=allow_start),
            expected=expected,
        )

    @staticmethod
    def process_fd_targets(pid):
        targets = []
        fd_root = Path(f"/proc/{pid}/fd")
        if not fd_root.exists():
            return targets
        for descriptor in fd_root.iterdir():
            try:
                targets.append(os.readlink(descriptor))
            except FileNotFoundError:
                continue
        return targets

    def fd_target_count(self, pid, target):
        return self.process_fd_targets(pid).count(target)

    def wait_fd_target_absent(self, label, pid, target):
        return self.wait_for(
            label,
            lambda: (
                (count := self.fd_target_count(pid, target)) == 0,
                count,
            ),
        )

    def wait_client_removed(self, label):
        self.wait_for(
            label,
            lambda: (
                (observed := self.list_control_clients(f"poll-{label}")) == b"",
                observed,
            ),
        )

    def write_producer(self):
        producer = self.evidence / "wp7-control-producer.py"
        producer.write_text(
            """import os
import sys
from pathlib import Path

label = sys.argv[1]
Path(f"/tmp/work/evidence/producer-{label}-started").write_text("started\\n", encoding="ascii")
for index in range(768):
    prefix = f"WP7_{label}_{index:04d}:".encode("ascii")
    os.write(1, prefix + b"Q" * (4095 - len(prefix)) + b"\\n")
os.write(1, f"WP7_{label}_DONE\\n".encode("ascii"))
Path(f"/tmp/work/evidence/producer-{label}-done").write_text("done\\n", encoding="ascii")
""",
            encoding="ascii",
        )
        self.trace("producer-written", chunks=768, chunk_bytes=4096)

    def start_producer(self, label, socket_path, session):
        command = f"/usr/bin/python3 /tmp/work/evidence/wp7-control-producer.py {label}".encode()
        self.run_tmux_for(
            f"{label}-producer-command",
            socket_path,
            b"send-keys",
            b"-t",
            b"=" + session + b":",
            b"-l",
            command,
        )
        self.run_tmux_for(
            f"{label}-producer-enter",
            socket_path,
            b"send-keys",
            b"-t",
            b"=" + session + b":",
            b"Enter",
        )
        receipt = self.evidence / f"producer-{label}-started"
        self.wait_for(
            f"{label}-producer-started",
            lambda: (receipt.exists(), receipt.exists()),
            timeout=4.0,
        )

    def wait_producer_done(self, label):
        receipt = self.evidence / f"producer-{label}-done"
        self.wait_for(
            f"{label}-producer-completion",
            lambda: (receipt.exists(), receipt.exists()),
            timeout=8.0,
        )

    def start_ordinary_control(self):
        read_fd, write_fd = os.pipe2(os.O_CLOEXEC)
        fcntl.fcntl(read_fd, fcntl.F_SETPIPE_SZ, PIPE_CAPACITY_BYTES)
        capacity = fcntl.fcntl(read_fd, fcntl.F_GETPIPE_SZ)
        prefix = self.command_prefix("ordinary-control")
        argv = self.tmux_argv_for(
            self.socket,
            b"-C",
            b"attach-session",
            b"-t",
            b"=" + SESSION,
        )
        self.record_argv(prefix, argv)
        stderr_path = self.commands / f"{prefix}.stderr"
        stderr_file = stderr_path.open("wb")
        process = subprocess.Popen(
            argv,
            stdin=subprocess.PIPE,
            stdout=write_fd,
            stderr=stderr_file,
            cwd=self.evidence,
            env=self.child_environment(),
        )
        os.close(write_fd)
        record = {
            "process": process,
            "stdout_fd": read_fd,
            "stderr_file": stderr_file,
            "stderr_path": stderr_path,
            "prefix": prefix,
            "capacity": capacity,
        }
        self.ordinary = record
        self.trace("ordinary-control-start", pid=process.pid, capacity=capacity)
        return record

    @staticmethod
    def unread_pipe_bytes(descriptor):
        pending = array.array("i", [0])
        fcntl.ioctl(descriptor, termios.FIONREAD, pending, True)
        return pending[0]

    @staticmethod
    def stdout_pipe_has_free_slot(pid):
        # A pipe is full once every page slot is in use, even with the last page
        # partly filled: a writer that does not probe with shrinking writes, as
        # upstream's evbuffer write and the fixed C tmux do not, stops there.
        # POLLOUT on a second writer is what reports that state.
        descriptor = os.open(f"/proc/{pid}/fd/1", os.O_WRONLY | os.O_NONBLOCK | os.O_CLOEXEC)
        try:
            poller = select.poll()
            poller.register(descriptor, select.POLLOUT)
            return bool(poller.poll(0))
        finally:
            os.close(descriptor)

    def finish_ordinary(self, record):
        process = record["process"]
        process.stdin.close()
        self.trace("ordinary-control-stdin-eof", pid=process.pid)
        self.assert_equal("ordinary-client-alive-before-forced-disconnect", process.poll(), None)
        process.send_signal(signal.SIGKILL)
        self.trace("ordinary-control-disconnect", pid=process.pid, signal="SIGKILL")
        try:
            status = process.wait(timeout=self.remaining_timeout(2.0))
        except subprocess.TimeoutExpired:
            self.fail("ordinary -C client did not exit after SIGKILL")
        output = bytearray()
        os.set_blocking(record["stdout_fd"], False)
        while True:
            try:
                chunk = os.read(record["stdout_fd"], 65536)
            except BlockingIOError:
                break
            if not chunk:
                break
            output.extend(chunk)
        os.close(record["stdout_fd"])
        record["stdout_fd"] = None
        self.trace(
            "ordinary-control-output-disconnect",
            pid=process.pid,
            captured_bytes=len(output),
        )
        record["stderr_file"].close()
        (self.commands / f"{record['prefix']}.stdout").write_bytes(output)
        (self.commands / f"{record['prefix']}.exit.json").write_text(
            json.dumps({"status": status, "timed_out": False}, sort_keys=True) + "\n",
            encoding="utf-8",
        )
        stderr = record["stderr_path"].read_bytes()
        self.assert_equal("ordinary-client-exit-status", status, -signal.SIGKILL)
        self.assert_equal("ordinary-client-stderr", stderr, b"")
        self.trace("ordinary-control-exit", status=status, captured_bytes=len(output))
        record["finished"] = True

    def exercise_ordinary(self, baseline):
        record = self.start_ordinary_control()
        process = record["process"]
        expected = f"{process.pid}|1|$0|{os.fsdecode(SESSION)}|".encode()
        self.wait_for(
            "ordinary-client-attachment",
            lambda: (
                (observed := self.list_control_clients("poll-ordinary-attached")).startswith(expected),
                observed,
            ),
        )
        stdin_target = os.readlink(f"/proc/{process.pid}/fd/0")
        stdout_target = os.readlink(f"/proc/{process.pid}/fd/1")
        if stdin_target == stdout_target:
            self.fail("ordinary -C unexpectedly uses one shared stdio endpoint")
        self.assert_equal(
            "ordinary-read-endpoint-present-in-server",
            self.fd_target_count(self.server_pid, stdin_target),
            1,
        )
        self.assert_equal(
            "ordinary-write-endpoint-present-in-server",
            self.fd_target_count(self.server_pid, stdout_target),
            1,
        )
        self.start_producer("ordinary", self.socket, SESSION)
        unread = self.wait_for(
            "ordinary-output-pipe-full",
            lambda: (
                (size := self.unread_pipe_bytes(record["stdout_fd"])) > 0
                and not self.stdout_pipe_has_free_slot(process.pid),
                size,
            ),
            timeout=8.0,
        )
        self.observations["ordinary"] = {
            "client_pid": process.pid,
            "stdin_target": stdin_target,
            "stdout_target": stdout_target,
            "pipe_capacity": record["capacity"],
            "queued_observable_bytes": unread,
            "producer_complete_at_eof": (self.evidence / "producer-ordinary-done").exists(),
        }
        self.finish_ordinary(record)
        self.wait_client_removed("ordinary-client-removed")
        self.wait_fd_target_absent("ordinary-read-endpoint-closed", self.server_pid, stdin_target)
        self.wait_fd_target_absent("ordinary-write-endpoint-closed", self.server_pid, stdout_target)
        self.wait_producer_done("ordinary")
        after = self.query_identity("after-ordinary-close")
        self.assert_equal("ordinary-close-preserved-model", after, baseline)

    def exercise_shared_pty(self, baseline):
        client = PtyControlClient(self, "shared-control", self.socket, SESSION)
        transcript = client.wait_for_output(
            "startup protocol",
            lambda data: CC_START in data and b"%session-changed $0 " + SESSION in data,
        )
        current = termios.tcgetattr(client.slave_fd)
        self.assert_equal("shared-control-disabled-echo", bool(current[3] & termios.ECHO), False)
        expected = f"{client.process.pid}|1|$0|{os.fsdecode(SESSION)}|".encode()
        self.wait_for(
            "shared-client-attachment",
            lambda: (
                (observed := self.list_control_clients("poll-shared-attached")).startswith(expected),
                observed,
            ),
        )
        target_count = self.fd_target_count(self.server_pid, client.slave_name)
        self.assert_equal("shared-endpoint-deduplicated-in-server", target_count, 1)
        client.write("bidirectional-command", b"display-message -p " + CC_REPLY + b"\n")
        transcript = client.wait_for_output(
            "bidirectional response",
            lambda data: data.count(CC_REPLY) >= 1 and b"%end " in data,
        )
        self.assert_equal("shared-control-input-not-echoed", transcript.count(CC_REPLY), 1)
        self.start_producer("shared", self.socket, SESSION)
        unread = self.wait_for(
            "shared-pty-has-undrained-output",
            lambda: ((size := client.unread_bytes()) > 0, size),
            timeout=8.0,
        )
        self.observations["shared"] = {
            "client_pid": client.process.pid,
            "pty_slave": client.slave_name,
            "server_fd_count": target_count,
            "queued_observable_bytes": unread,
            "startup_dcs_seen": CC_START in transcript,
            "producer_complete_at_disconnect": (self.evidence / "producer-shared-done").exists(),
        }
        client.disconnect()
        client.wait_exit()
        self.wait_client_removed("shared-client-removed")
        self.wait_fd_target_absent(
            "shared-endpoint-closed",
            self.server_pid,
            client.slave_name,
        )
        self.wait_producer_done("shared")
        after = self.query_identity("after-shared-close")
        self.assert_equal("shared-close-preserved-model", after, baseline)
        client.save_transcript()

    def start_foreground_server(self):
        stdout_path = self.evidence / "foreground-server.stdout"
        stderr_path = self.evidence / "foreground-server.stderr"
        self.foreground_stdout = stdout_path.open("wb")
        self.foreground_stderr = stderr_path.open("wb")
        argv = self.tmux_argv_for(
            self.exit_socket,
            b"-D",
            allow_start=True,
        )
        prefix = self.command_prefix("foreground-server")
        self.record_argv(prefix, argv)
        self.foreground_server = subprocess.Popen(
            argv,
            stdin=subprocess.DEVNULL,
            stdout=self.foreground_stdout,
            stderr=self.foreground_stderr,
            cwd=self.evidence,
            env=self.child_environment(),
        )
        self.wait_for(
            "foreground-server-socket",
            lambda: (
                self.foreground_server.poll() is None and os.path.exists(self.exit_socket),
                self.foreground_server.poll(),
            ),
        )
        self.run_tmux_for(
            "foreground-new-session",
            self.exit_socket,
            b"new-session",
            b"-d",
            b"-s",
            EXIT_SESSION,
            b"-x",
            b"80",
            b"-y",
            b"24",
            b"/bin/sh",
        )
        self.run_tmux_for(
            "foreground-enable-exit-empty",
            self.exit_socket,
            b"set-option",
            b"-g",
            b"exit-empty",
            b"on",
        )

    def exit_server_identity(self):
        stdout, stderr = self.run_tmux_for(
            "foreground-server-identity",
            self.exit_socket,
            b"display-message",
            b"-p",
            b"-t",
            b"=" + EXIT_SESSION + b":",
            b"#{pid}|#{pane_pid}|#{pane_dead}|#{session_id}|#{window_id}|#{pane_id}",
        )
        self.assert_equal("foreground-identity-stderr", stderr, b"")
        fields = stdout.rstrip(b"\n").split(b"|")
        if len(fields) != 6:
            self.fail(f"malformed foreground server identity: {stdout!r}")
        return {
            "server_pid": int(fields[0]),
            "pane_pid": int(fields[1]),
            "pane_dead": int(fields[2]),
            "session_id": os.fsdecode(fields[3]),
            "window_id": os.fsdecode(fields[4]),
            "pane_id": os.fsdecode(fields[5]),
        }

    def exercise_exit_ordering(self):
        self.start_foreground_server()
        identity = self.exit_server_identity()
        self.assert_equal(
            "foreground-server-pid-is-observed-process",
            identity["server_pid"],
            self.foreground_server.pid,
        )
        self.assert_equal("foreground-pane-alive", identity["pane_dead"], 0)
        client = PtyControlClient(self, "exit-shared-control", self.exit_socket, EXIT_SESSION)
        client.wait_for_output(
            "startup protocol",
            lambda data: CC_START in data and b"%session-changed $0 " + EXIT_SESSION in data,
        )
        expected = f"{client.process.pid}|1|$0|{os.fsdecode(EXIT_SESSION)}|".encode()
        self.wait_for(
            "exit-shared-client-attachment",
            lambda: (
                (observed := self.run_tmux_for(
                    "poll-exit-shared-attached",
                    self.exit_socket,
                    b"list-clients",
                    b"-F",
                    b"#{client_pid}|#{client_control_mode}|#{session_id}|#{session_name}|#{client_name}",
                )[0]).startswith(expected),
                observed,
            ),
        )
        self.assert_equal(
            "exit-shared-endpoint-deduplicated-in-server",
            self.fd_target_count(identity["server_pid"], client.slave_name),
            1,
        )
        self.start_producer("exit", self.exit_socket, EXIT_SESSION)
        unread = self.wait_for(
            "exit-shared-pty-has-undrained-output",
            lambda: ((size := client.unread_bytes()) > 0, size),
            timeout=8.0,
        )
        self.run_tmux_for(
            "destroy-sole-session",
            self.exit_socket,
            b"kill-session",
            b"-t",
            b"=" + EXIT_SESSION,
        )
        client.disconnect()
        client.wait_exit()
        try:
            server_status = self.foreground_server.wait(timeout=self.remaining_timeout(6.0))
        except subprocess.TimeoutExpired:
            self.fail("foreground server skipped or stalled its pending control close during exit")
        self.foreground_stdout.close()
        self.foreground_stderr.close()
        server_stdout = (self.evidence / "foreground-server.stdout").read_bytes()
        server_stderr = (self.evidence / "foreground-server.stderr").read_bytes()
        self.assert_equal("foreground-server-clean-exit", server_status, 0)
        self.assert_equal("foreground-server-stdout", server_stdout, b"")
        self.assert_equal("foreground-server-stderr", server_stderr, b"")
        stdout, stderr = self.run_tmux_for(
            "foreground-server-unreachable",
            self.exit_socket,
            b"list-sessions",
            expected=1,
        )
        self.assert_equal("foreground-server-unreachable-stdout", stdout, b"")
        if not stderr.startswith(b"no server running on "):
            self.fail(f"unexpected foreground server shutdown error: {stderr!r}")
        self.assertions.append("foreground-server-unreachable-stderr")
        for path in (self.exit_socket, self.exit_socket + b".lock"):
            if os.path.lexists(path):
                os.unlink(path)
                self.trace("cleanup-private-socket", path=os.fsdecode(path))
        self.assert_equal(
            "foreground-server-owned-socket-cleaned",
            os.path.lexists(self.exit_socket),
            False,
        )
        self.wait_for(
            "foreground-pane-reaped",
            lambda: (
                not Path(f"/proc/{identity['pane_pid']}").exists(),
                Path(f"/proc/{identity['pane_pid']}").exists(),
            ),
        )
        self.observations["exit_ordering"] = {
            **identity,
            "client_pid": client.process.pid,
            "pty_slave": client.slave_name,
            "queued_observable_bytes": unread,
            "server_exit_status": server_status,
            "listener_unreachable": True,
            "owned_socket_cleaned": True,
            "pane_reaped": True,
        }
        self.foreground_server = None
        client.save_transcript()

    def run(self):
        self.write_producer()
        self.server_owned = True
        self.run_tmux(
            "new-session",
            b"new-session",
            b"-d",
            b"-s",
            SESSION,
            b"-x",
            b"80",
            b"-y",
            b"24",
            b"/bin/sh",
            allow_start=True,
        )
        baseline = self.query_identity("baseline")
        self.server_pid = baseline["server_pid"]
        self.pane_pid = baseline["pane_pid"]
        self.exercise_ordinary(baseline)
        self.exercise_shared_pty(baseline)
        self.exercise_exit_ordering()
        final = self.query_identity("final-preserved-session")
        self.assert_equal("all-control-closes-preserved-model", final, baseline)
        self.trace("run-complete")

    def cleanup(self):
        cleanup_ok = True
        ordinary = getattr(self, "ordinary", None)
        if ordinary is not None and not ordinary.get("finished"):
            process = ordinary["process"]
            try:
                if process.poll() is None:
                    process.kill()
                    process.wait(timeout=1.0)
                if process.stdin is not None and not process.stdin.closed:
                    process.stdin.close()
                ordinary["stderr_file"].close()
                if ordinary["stdout_fd"] is not None:
                    os.close(ordinary["stdout_fd"])
                    ordinary["stdout_fd"] = None
            except Exception as error:  # noqa: BLE001 - cleanup failures fail the run.
                self.trace("cleanup-error", role="ordinary-control", error=repr(error))
                cleanup_ok = False
        for client in self.owned_clients:
            cleanup_ok = client.cleanup() and cleanup_ok
        if self.foreground_server is not None:
            try:
                if self.foreground_server.poll() is None:
                    self.foreground_server.kill()
                    self.foreground_server.wait(timeout=1.0)
                if self.foreground_stdout is not None and not self.foreground_stdout.closed:
                    self.foreground_stdout.close()
                if self.foreground_stderr is not None and not self.foreground_stderr.closed:
                    self.foreground_stderr.close()
                for path in (self.exit_socket, self.exit_socket + b".lock"):
                    if os.path.lexists(path):
                        os.unlink(path)
            except Exception as error:  # noqa: BLE001 - cleanup failures fail the run.
                self.trace("cleanup-error", role="foreground-server", error=repr(error))
                cleanup_ok = False
        return super().cleanup() and cleanup_ok

    def report(self, outcome, error, cleanup_ok):
        return {
            "outcome": outcome,
            "first_failure": self.first_failure,
            "error": error,
            "cleanup_ok": cleanup_ok,
            "duration_seconds": round(time.monotonic() - self.started, 6),
            "assertions": self.assertions,
            "observations": self.observations,
            "identities": self.identities,
            "coverage": [
                "ordinary -C uses two distinct server endpoint roots",
                "ordinary -C abrupt SIGKILL disconnect after stdin close with its stdout pipe full",
                "real controlling PTY -CC startup DCS and bidirectional protocol",
                "-CC shared endpoint appears exactly once in the server fd table",
                "abrupt PTY disappearance while shared control output is undrained",
                "server endpoint fd roots disappear after clients leave the active list",
                "server, session, window, pane, and pane process survive both disconnects",
                "foreground sole-session server exits zero and reaps its pane during shared close",
            ],
            "limits": [
                "queued output is proved by a full pipe or unread PTY bytes after producer start",
                "ordinary stdin EOF is followed by SIGKILL; graceful EOF-only completion is not covered",
                "internal callback counts and continuation IDs are intentionally not exposed",
                "the selected frozen binary determines which production implementation is exercised",
            ],
            "timeouts_seconds": {
                "checker": RUN_LIMIT_SECONDS,
                "outer_sandbox": 90,
                "command": HARNESS.COMMAND_TIMEOUT_SECONDS,
                "condition_poll": HARNESS.POLL_TIMEOUT_SECONDS,
            },
        }


def parse_args():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True, type=Path)
    parser.add_argument("--socket", required=True, type=Path)
    parser.add_argument("--evidence", required=True, type=Path)
    return parser.parse_args()


def main():
    args = parse_args()
    if not args.binary.is_absolute() or not args.socket.is_absolute() or not args.evidence.is_absolute():
        raise SystemExit("--binary, --socket, and --evidence must be absolute")
    for socket_path in (os.fsencode(args.socket), os.fsencode(args.socket) + b"-exit"):
        if os.path.lexists(socket_path):
            raise SystemExit(f"refusing existing socket: {os.fsdecode(socket_path)}")
    args.evidence.mkdir(parents=True, exist_ok=True)

    check = Wp7ControlLifecycleCheck(args.binary, args.socket, args.evidence)
    outcome = "failed"
    error = None
    try:
        check.trace("start", binary=str(args.binary), socket=str(args.socket))
        check.run()
        outcome = "passed"
    except Exception as caught:  # noqa: BLE001 - retain exact first failure evidence.
        error = f"{type(caught).__name__}: {caught}"
        if check.first_failure is None:
            check.first_failure = error
        (args.evidence / "error.log").write_text(traceback.format_exc(), encoding="utf-8")
    finally:
        cleanup_ok = check.cleanup()
        if not cleanup_ok:
            outcome = "failed"
            if error is None:
                error = "owned process, fd, or private socket cleanup failed"
                check.first_failure = error
        (args.evidence / "result.json").write_text(
            json.dumps(check.report(outcome, error, cleanup_ok), indent=2, sort_keys=True) + "\n",
            encoding="utf-8",
        )

    if outcome != "passed":
        print(error, file=os.sys.stderr)
        return 1
    print(f"PASS: WP7 control lifecycle evidence written to {args.evidence}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
