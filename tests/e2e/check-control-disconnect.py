"""Black-box control-client disconnect check against one private tmux server."""

import argparse
import array
import fcntl
import json
import os
import signal
import subprocess
import termios
import time
import traceback
from pathlib import Path

RUN_LIMIT_SECONDS = 25.0
COMMAND_TIMEOUT_SECONDS = 2.0
POLL_TIMEOUT_SECONDS = 4.0
PIPE_CAPACITY_BYTES = 4096
COMMAND_OUTPUT_LIMIT = 128 * 1024
SESSION = b"control-disconnect"
READY_MARKER = b"SOMA_CONTROL_READY"
AFTER_MARKER = b"SOMA_PANE_AFTER_DISCONNECT"
REPLY_PREFIX = b"SOMA_CONTROL_DISCONNECT_REPLY"


class CheckFailure(RuntimeError):
    pass


class ControlDisconnectCheck:
    def __init__(self, binary: Path, socket: Path, evidence: Path):
        self.binary = os.fsencode(binary)
        self.socket = os.fsencode(socket)
        self.evidence = evidence
        self.commands = evidence / "commands"
        self.commands.mkdir()
        self.started = time.monotonic()
        self.deadline = self.started + RUN_LIMIT_SECONDS
        self.command_number = 0
        self.server_owned = False
        self.server_pid = None
        self.pane_pid = None
        self.control = None
        self.control_stderr = None
        self.control_stdout_fd = None
        self.assertions = []
        self.identities = {}
        self.control_observation = {}
        self.first_failure = None

    def trace(self, phase: str, **details):
        record = {
            "elapsed_seconds": round(time.monotonic() - self.started, 6),
            "phase": phase,
            **details,
        }
        with (self.evidence / "actions.jsonl").open("a", encoding="utf-8") as output:
            output.write(json.dumps(record, sort_keys=True) + "\n")

    def fail(self, message: str):
        if self.first_failure is None:
            self.first_failure = message
        self.trace("failure", message=message)
        raise CheckFailure(message)

    def assert_equal(self, label: str, actual, expected):
        if actual != expected:
            self.fail(f"{label}: expected {expected!r}, got {actual!r}")
        self.assertions.append(label)
        self.trace("assertion", label=label, passed=True)

    def remaining_timeout(self, requested=COMMAND_TIMEOUT_SECONDS):
        remaining = self.deadline - time.monotonic()
        if remaining <= 0:
            self.fail("overall control-disconnect deadline reached")
        return min(requested, remaining)

    def child_environment(self):
        environment = dict(os.environb)
        environment.pop(b"TMUX", None)
        environment.pop(b"TMUX_PANE", None)
        return environment

    def command_prefix(self, label: str):
        self.command_number += 1
        return f"{self.command_number:03d}-{label}"

    def record_argv(self, prefix: str, argv):
        (self.commands / f"{prefix}.argv.json").write_text(
            json.dumps([os.fsdecode(item) for item in argv], indent=2) + "\n",
            encoding="utf-8",
        )

    def run_process(self, label: str, argv, expected=0, input_data=None, timeout=None):
        prefix = self.command_prefix(label)
        self.record_argv(prefix, argv)
        self.trace("command-start", label=label, argv=[os.fsdecode(item) for item in argv])
        timed_out = False
        try:
            result = subprocess.run(
                argv,
                input=input_data,
                capture_output=True,
                env=self.child_environment(),
                timeout=self.remaining_timeout(timeout or COMMAND_TIMEOUT_SECONDS),
                check=False,
            )
        except subprocess.TimeoutExpired as error:
            timed_out = True
            stdout = error.stdout or b""
            stderr = error.stderr or b""
            status = None
        else:
            stdout = result.stdout
            stderr = result.stderr
            status = result.returncode

        (self.commands / f"{prefix}.stdout").write_bytes(stdout)
        (self.commands / f"{prefix}.stderr").write_bytes(stderr)
        (self.commands / f"{prefix}.exit.json").write_text(
            json.dumps({"status": status, "timed_out": timed_out}, sort_keys=True) + "\n",
            encoding="utf-8",
        )
        self.trace(
            "command-finish",
            label=label,
            status=status,
            timed_out=timed_out,
            stdout_bytes=len(stdout),
            stderr_bytes=len(stderr),
        )
        if len(stdout) > COMMAND_OUTPUT_LIMIT or len(stderr) > COMMAND_OUTPUT_LIMIT:
            self.fail(f"{label} exceeded the {COMMAND_OUTPUT_LIMIT}-byte evidence limit")
        if timed_out:
            self.fail(f"{label} timed out")
        if status != expected:
            self.fail(f"{label} exited {status}, expected {expected}")
        return stdout, stderr

    def tmux_argv(self, *arguments: bytes, allow_start=False):
        argv = [self.binary]
        if not allow_start:
            argv.append(b"-N")
        argv.extend((b"-S", self.socket, b"-f", b"/dev/null", *arguments))
        return argv

    def run_tmux(self, label: str, *arguments: bytes, allow_start=False, expected=0):
        return self.run_process(
            label,
            self.tmux_argv(*arguments, allow_start=allow_start),
            expected=expected,
        )

    def wait_for(self, label: str, condition, timeout=POLL_TIMEOUT_SECONDS):
        stop = min(self.deadline, time.monotonic() + timeout)
        last = None
        while time.monotonic() < stop:
            ready, last = condition()
            if ready:
                self.trace("wait-complete", label=label)
                return last
            time.sleep(0.02)
        self.fail(f"timed out waiting for {label}; last={last!r}")

    def query_identity(self, label: str):
        format_value = b"|".join(
            (
                b"#{pid}",
                b"#{session_id}",
                b"#{window_id}",
                b"#{pane_id}",
                b"#{pane_pid}",
                b"#{pane_dead}",
                b"#{session_name}",
            )
        )
        stdout, stderr = self.run_tmux(
            label,
            b"display-message",
            b"-p",
            b"-t",
            b"=" + SESSION + b":" ,
            format_value,
        )
        self.assert_equal(f"{label}-stderr", stderr, b"")
        fields = stdout.rstrip(b"\n").split(b"|")
        if len(fields) != 7:
            self.fail(f"{label} returned malformed identity: {stdout!r}")
        identity = {
            "server_pid": int(fields[0]),
            "session_id": os.fsdecode(fields[1]),
            "window_id": os.fsdecode(fields[2]),
            "pane_id": os.fsdecode(fields[3]),
            "pane_pid": int(fields[4]),
            "pane_dead": int(fields[5]),
            "session_name": os.fsdecode(fields[6]),
        }
        self.identities[label] = identity
        self.trace("identity", label=label, **identity)
        return identity

    def capture_has_line(self, marker: bytes):
        stdout, stderr = self.run_tmux(
            "poll-capture",
            b"capture-pane",
            b"-p",
            b"-t",
            b"=" + SESSION + b":" ,
            b"-S",
            b"-30",
        )
        if stderr:
            self.fail(f"capture-pane wrote stderr: {stderr!r}")
        lines = stdout.splitlines()
        return marker in lines, lines[-4:]

    def send_shell_line(self, label: str, command: bytes):
        self.run_tmux(label, b"send-keys", b"-t", b"=" + SESSION + b":" , b"-l", command)
        self.run_tmux(f"{label}-enter", b"send-keys", b"-t", b"=" + SESSION + b":" , b"Enter")

    def list_control_clients(self, label: str):
        stdout, stderr = self.run_tmux(
            label,
            b"list-clients",
            b"-F",
            b"#{client_pid}|#{client_control_mode}|#{session_id}|#{session_name}|#{client_name}",
        )
        if stderr:
            self.fail(f"{label} wrote stderr: {stderr!r}")
        return stdout

    def start_control_client(self):
        read_fd, write_fd = os.pipe2(os.O_CLOEXEC)
        fcntl.fcntl(read_fd, fcntl.F_SETPIPE_SZ, PIPE_CAPACITY_BYTES)
        capacity = fcntl.fcntl(read_fd, fcntl.F_GETPIPE_SZ)
        prefix = self.command_prefix("stalled-control-client")
        argv = self.tmux_argv(b"-C", b"attach-session", b"-t", b"=" + SESSION)
        self.record_argv(prefix, argv)
        stderr_path = self.commands / f"{prefix}.stderr"
        stderr_file = stderr_path.open("wb")
        self.trace("command-start", label="stalled-control-client", argv=[os.fsdecode(item) for item in argv])
        try:
            process = subprocess.Popen(
                argv,
                stdin=subprocess.PIPE,
                stdout=write_fd,
                stderr=stderr_file,
                env=self.child_environment(),
            )
        except Exception:
            stderr_file.close()
            os.close(read_fd)
            os.close(write_fd)
            raise
        os.close(write_fd)
        self.control = (process, prefix, stderr_path)
        self.control_stderr = stderr_file
        self.control_stdout_fd = read_fd
        self.control_observation.update(
            {
                "pid": process.pid,
                "pipe_capacity_bytes": capacity,
            }
        )
        return process

    def unread_control_bytes(self):
        pending = array.array("i", [0])
        fcntl.ioctl(self.control_stdout_fd, termios.FIONREAD, pending, True)
        return pending[0]

    def finish_control_client(self):
        process, prefix, stderr_path = self.control
        process.send_signal(signal.SIGKILL)
        process.wait(timeout=self.remaining_timeout(2.0))
        if process.stdin is not None:
            process.stdin.close()
        self.control_stderr.close()
        stdout = b""
        while True:
            chunk = os.read(self.control_stdout_fd, 65536)
            if not chunk:
                break
            stdout += chunk
        os.close(self.control_stdout_fd)
        self.control_stdout_fd = None
        stderr = stderr_path.read_bytes()
        (self.commands / f"{prefix}.stdout").write_bytes(stdout)
        (self.commands / f"{prefix}.exit.json").write_text(
            json.dumps({"status": process.returncode, "timed_out": False}, sort_keys=True) + "\n",
            encoding="utf-8",
        )
        self.trace(
            "command-finish",
            label="stalled-control-client",
            status=process.returncode,
            timed_out=False,
            stdout_bytes=len(stdout),
            stderr_bytes=len(stderr),
            termination="SIGKILL",
        )
        self.assert_equal("owned-control-client-sigkill", process.returncode, -signal.SIGKILL)
        self.assert_equal("stalled-control-client-stderr", stderr, b"")
        lines = stdout.splitlines()
        self.assert_equal("owned-control-startup-line-count", len(lines), 3)
        if not lines[0].startswith(b"%begin ") or not lines[1].startswith(b"%end "):
            self.fail(f"owned control client has malformed startup frame: {stdout!r}")
        self.assert_equal(
            "owned-control-startup-matching-frame",
            lines[1].split(b" ")[1:],
            lines[0].split(b" ")[1:],
        )
        self.assert_equal("owned-control-startup-empty-payload", lines[1], b"%end " + lines[0][7:])
        self.assert_equal(
            "owned-control-exact-session-notification",
            lines[2],
            b"%session-changed $0 " + SESSION,
        )
        self.control_observation.update(
            {"captured_stdout_bytes": len(stdout), "returncode": process.returncode}
        )
        self.control = None

    def parse_control_reply(self, stdout: bytes):
        blocks = []
        lines = stdout.splitlines(keepends=True)
        index = 0
        while index < len(lines):
            line = lines[index]
            if not line.startswith(b"%begin "):
                index += 1
                continue
            fields = line.rstrip(b"\n").split(b" ")[1:]
            payload = []
            index += 1
            while index < len(lines):
                line = lines[index]
                if line.startswith((b"%end ", b"%error ")):
                    end_fields = line.rstrip(b"\n").split(b" ")[1:]
                    self.assert_equal("fresh-control-matching-frame", end_fields, fields)
                    if line.startswith(b"%error "):
                        self.fail(f"fresh control response used %error: {stdout!r}")
                    blocks.append(b"".join(payload))
                    break
                payload.append(line)
                index += 1
            else:
                self.fail(f"fresh control response has unterminated block: {stdout!r}")
            index += 1
        return blocks

    def run(self):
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
        before = self.query_identity("before-disconnect")
        self.server_pid = before["server_pid"]
        self.pane_pid = before["pane_pid"]
        self.assert_equal("initial-session-id", before["session_id"], "$0")
        self.assert_equal("initial-window-id", before["window_id"], "@0")
        self.assert_equal("initial-pane-id", before["pane_id"], "%0")
        self.assert_equal("initial-pane-alive", before["pane_dead"], 0)
        self.assert_equal("initial-session-name", before["session_name"], os.fsdecode(SESSION))

        self.send_shell_line("readiness-command", b"printf '\nSOMA_CONTROL_READY\n'")
        self.wait_for("pane-readiness-marker", lambda: self.capture_has_line(READY_MARKER))

        control = self.start_control_client()
        expected_client_prefix = f"{control.pid}|1|$0|{os.fsdecode(SESSION)}|".encode()
        attached_record = self.wait_for(
            "control-client-attachment",
            lambda: (
                (observed := self.list_control_clients("poll-control-client")).startswith(
                    expected_client_prefix
                )
                and observed.endswith(b"\n")
                and observed.count(b"\n") == 1,
                observed,
            ),
        )
        client_name = attached_record[len(expected_client_prefix) : -1]
        if not client_name:
            self.fail(f"attached control client has an empty client_name: {attached_record!r}")
        self.control_observation["client_name"] = os.fsdecode(client_name)
        unread = self.unread_control_bytes()
        if unread <= 0 or unread > self.control_observation["pipe_capacity_bytes"]:
            self.fail(f"owned control client has invalid unread stdout size: {unread}")
        self.control_observation["unread_at_disconnect"] = unread
        self.assert_equal("control-client-alive-before-peer-disappearance", control.poll(), None)
        self.assert_equal(
            "control-client-still-attached-before-peer-disappearance",
            self.list_control_clients("control-client-before-kill"),
            attached_record,
        )
        during = self.query_identity("before-peer-disappearance")
        self.assert_equal("identity-before-peer-disappearance", during, before)

        self.finish_control_client()
        self.wait_for(
            "control-client-peer-removal",
            lambda: (
                (observed := self.list_control_clients("poll-control-client-removed")) == b"",
                observed,
            ),
        )
        after = self.query_identity("after-disconnect")
        self.assert_equal("identity-after-disconnect", after, before)
        self.assert_equal("original-server-process-alive", Path(f"/proc/{self.server_pid}").exists(), True)
        self.send_shell_line("post-disconnect-command", b"printf '\nSOMA_PANE_AFTER_DISCONNECT\n'")
        self.wait_for("post-disconnect-pane-marker", lambda: self.capture_has_line(AFTER_MARKER))

        expected_reply = b"|".join(
            (
                REPLY_PREFIX,
                str(before["server_pid"]).encode(),
                before["session_id"].encode(),
                before["window_id"].encode(),
                before["pane_id"].encode(),
                str(before["pane_pid"]).encode(),
                b"0",
            )
        )
        reply_format = b"|".join(
            (
                REPLY_PREFIX,
                b"#{pid}",
                b"#{session_id}",
                b"#{window_id}",
                b"#{pane_id}",
                b"#{pane_pid}",
                b"#{pane_dead}",
            )
        )
        stdout, stderr = self.run_process(
            "fresh-control-response",
            self.tmux_argv(
                b"-C",
                b"display-message",
                b"-p",
                b"-t",
                b"=" + SESSION + b":" ,
                reply_format,
            ),
            input_data=b"",
        )
        self.assert_equal("fresh-control-stderr", stderr, b"")
        blocks = self.parse_control_reply(stdout)
        self.assert_equal("fresh-control-block-count", len(blocks), 1)
        self.assert_equal("fresh-control-exact-payload", blocks[0], expected_reply + b"\n")
        final = self.query_identity("after-fresh-client")
        self.assert_equal("identity-after-fresh-client", final, before)
        self.trace("run-complete")

    def cleanup_process(self):
        if self.control is None:
            return True
        process, prefix, stderr_path = self.control
        try:
            if process.poll() is None:
                process.kill()
                process.wait(timeout=1.0)
            if process.stdin is not None:
                process.stdin.close()
            self.control_stderr.close()
            if self.control_stdout_fd is not None:
                stdout = b""
                while True:
                    chunk = os.read(self.control_stdout_fd, 65536)
                    if not chunk:
                        break
                    stdout += chunk
                os.close(self.control_stdout_fd)
                self.control_stdout_fd = None
            else:
                stdout = b""
            (self.commands / f"{prefix}.stdout").write_bytes(stdout)
            (self.commands / f"{prefix}.exit.json").write_text(
                json.dumps({"status": process.returncode, "timed_out": False}, sort_keys=True) + "\n",
                encoding="utf-8",
            )
            self.trace("cleanup-control-client", status=process.returncode, stderr_path=str(stderr_path))
            self.control = None
            return True
        except Exception as error:  # noqa: BLE001 - cleanup failure must reach the result.
            self.trace("cleanup-error", role="control-client", error=repr(error))
            return False

    def cleanup_server(self):
        if not self.server_owned:
            return True
        cleanup_ok = True
        if os.path.lexists(self.socket) and self.server_pid is not None:
            argv = self.tmux_argv(b"kill-server")
            prefix = self.command_prefix("cleanup-kill-server")
            self.record_argv(prefix, argv)
            try:
                result = subprocess.run(
                    argv,
                    stdin=subprocess.DEVNULL,
                    capture_output=True,
                    env=self.child_environment(),
                    timeout=2.0,
                    check=False,
                )
                (self.commands / f"{prefix}.stdout").write_bytes(result.stdout)
                (self.commands / f"{prefix}.stderr").write_bytes(result.stderr)
                (self.commands / f"{prefix}.exit.json").write_text(
                    json.dumps({"status": result.returncode, "timed_out": False}, sort_keys=True) + "\n",
                    encoding="utf-8",
                )
                self.trace("cleanup-kill-server", status=result.returncode)
                cleanup_ok = result.returncode == 0
            except Exception as error:  # noqa: BLE001 - cleanup failure must reach the result.
                self.trace("cleanup-error", role="server-command", error=repr(error))
                cleanup_ok = False

        owned_processes = (("server", self.server_pid), ("pane", self.pane_pid))
        stop = time.monotonic() + 2.0
        while time.monotonic() < stop:
            if not any(pid is not None and Path(f"/proc/{pid}").exists() for _, pid in owned_processes):
                break
            time.sleep(min(0.02, stop - time.monotonic()))
        for role, pid in owned_processes:
            if pid is not None and Path(f"/proc/{pid}").exists():
                self.trace("cleanup-process-survived", role=role, pid=pid)
                cleanup_ok = False
        for raw_path in (self.socket, self.socket + b".lock"):
            if os.path.lexists(raw_path):
                os.unlink(raw_path)
                self.trace("cleanup-private-socket", path=os.fsdecode(raw_path))
            if os.path.lexists(raw_path):
                cleanup_ok = False
        return cleanup_ok

    def cleanup(self):
        control_ok = self.cleanup_process()
        server_ok = self.cleanup_server()
        return control_ok and server_ok

    def report(self, outcome: str, error, cleanup_ok: bool):
        return {
            "outcome": outcome,
            "first_failure": self.first_failure,
            "error": error,
            "cleanup_ok": cleanup_ok,
            "duration_seconds": round(time.monotonic() - self.started, 6),
            "timeouts_seconds": {
                "driver": RUN_LIMIT_SECONDS,
                "command": COMMAND_TIMEOUT_SECONDS,
                "condition_poll": POLL_TIMEOUT_SECONDS,
                "cleanup": 2.0,
            },
            "commands": self.command_number,
            "assertions": self.assertions,
            "identities": self.identities,
            "control_observation": self.control_observation,
            "coverage": [
                "private bwrap server and detached session",
                "real attached control client with finite undrained startup protocol output",
                "abrupt disappearance of only the owned control-client process",
                "same server, session, window, pane, and pane process after disconnect",
                "exact fresh control-mode command payload and matching protocol frame",
                "pane command remains usable after disconnect",
            ],
            "limits": [
                "legacy control-mode pipe surface only; not a real terminal attach or PTY lifecycle test",
                "full observed process stdout is saved, but bytes still buffered inside tmux at SIGKILL are unobservable",
                "the pipe is intentionally undrained but not filled; this proves peer disappearance, not server backpressure",
                "does not cover pane-output forwarding or deterministic server cache provenance",
                "does not assert partial-write boundaries, callback counts, watermarks, fairness, or multiclient behavior",
                "does not prove a production Tokio path unless the selected binary actually enables that path",
            ],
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
    if os.path.lexists(args.socket):
        raise SystemExit(f"refusing existing socket: {args.socket}")
    args.evidence.mkdir(parents=True, exist_ok=True)

    check = ControlDisconnectCheck(args.binary, args.socket, args.evidence)
    outcome = "failed"
    error = None
    try:
        check.trace("start", binary=str(args.binary), socket=str(args.socket))
        check.run()
        outcome = "passed"
    except Exception as caught:  # noqa: BLE001 - retain the authentic first baseline failure.
        error = f"{type(caught).__name__}: {caught}"
        if check.first_failure is None:
            check.first_failure = error
        (args.evidence / "error.log").write_text(traceback.format_exc(), encoding="utf-8")
    finally:
        cleanup_ok = check.cleanup()
        if not cleanup_ok:
            outcome = "failed"
            if error is None:
                error = "owned process or private socket cleanup failed"
                check.first_failure = error
        (args.evidence / "result.json").write_text(
            json.dumps(check.report(outcome, error, cleanup_ok), indent=2, sort_keys=True) + "\n",
            encoding="utf-8",
        )

    if outcome != "passed":
        print(error, file=os.sys.stderr)
        return 1
    print(f"PASS: control disconnect evidence written to {args.evidence}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
