"""Black-box control-mode automatic backpressure check for one tmux binary."""

import argparse
import array
import fcntl
import hashlib
import importlib.util
import json
import os
import subprocess
import termios
import time
import traceback
from pathlib import Path

HARNESS_PATH = Path(__file__).with_name("check-control-disconnect.py")
HARNESS_SPEC = importlib.util.spec_from_file_location("control_disconnect_harness", HARNESS_PATH)
if HARNESS_SPEC is None or HARNESS_SPEC.loader is None:
    raise RuntimeError(f"cannot load control harness: {HARNESS_PATH}")
HARNESS = importlib.util.module_from_spec(HARNESS_SPEC)
HARNESS_SPEC.loader.exec_module(HARNESS)

SESSION = b"control-backpressure"
READY_MARKER = b"SOMA_BACKPRESSURE_READY"
FLOOD_DONE_MARKER = b"SOMA_BACKPRESSURE_FLOOD_DONE"
RECOVERY_MARKER = b"SOMA_BACKPRESSURE_RECOVERY_0001"
CONTROL_REPLY = b"SOMA_BACKPRESSURE_CONTROL_REPLY_0001"
PRESTALL_MARKER = b"SOMA_BACKPRESSURE_PRESTALL_0001"
PRIMER_PAYLOAD = b"P" * 12288
PIPE_CAPACITY_BYTES = 4096
PAUSE_AFTER_SECONDS = 1
FLOOD_CHUNK_BYTES = 4096
FLOOD_CHUNK_COUNT = 768
FLOOD_DELAY_SECONDS = 0.004
PAUSE_DRAIN_BYTES = 512
PAUSE_DRAIN_INTERVAL_SECONDS = 0.2
MAX_TRANSCRIPT_BYTES = 8 * 1024 * 1024
RUN_LIMIT_SECONDS = 40.0
PROTOCOL_WAIT_SECONDS = 8.0
STALL_HOLD_SECONDS = 1.25

HARNESS.SESSION = SESSION
HARNESS.RUN_LIMIT_SECONDS = RUN_LIMIT_SECONDS


class ControlBackpressureCheck(HARNESS.ControlDisconnectCheck):
    def __init__(self, binary: Path, socket: Path, evidence: Path, failure_control):
        super().__init__(binary, socket, evidence)
        self.failure_control = failure_control
        self.control_input = bytearray()
        self.control_output = bytearray()
        self.control_draining = False
        self.flood_started = None
        self.pause_seen = None
        self.saturation = {}

    def fail(self, message: str):
        if self.first_failure is None:
            self.first_failure = message
        self.trace("failure", message=message)
        raise HARNESS.CheckFailure(message)

    def write_producer(self):
        producer = self.evidence / "fixed-pane-producer.py"
        producer.write_text(
            """import os
import time

CHUNK_BYTES = 4096
CHUNK_COUNT = 768
CHUNK_DELAY_SECONDS = 0.004

for index in range(CHUNK_COUNT):
    if index == 0:
        with open("/tmp/work/evidence/producer-started", "wb") as receipt:
            receipt.write(b"started\\n")
    prefix = f\"SOMA_BP_CHUNK_{index:04d}:\".encode(\"ascii\")
    chunk = prefix + b\"A\" * (CHUNK_BYTES - len(prefix) - 1) + b\"\\n\"
    os.write(1, chunk)
    time.sleep(CHUNK_DELAY_SECONDS)
os.write(1, b\"SOMA_BACKPRESSURE_FLOOD_DONE\\n\")
with open("/tmp/work/evidence/producer-completed", "wb") as receipt:
    receipt.write(b"completed\\n")
""",
            encoding="ascii",
        )
        self.trace(
            "fixed-stimulus",
            chunk_bytes=FLOOD_CHUNK_BYTES,
            chunk_count=FLOOD_CHUNK_COUNT,
            delay_seconds=FLOOD_DELAY_SECONDS,
            total_flood_bytes=FLOOD_CHUNK_BYTES * FLOOD_CHUNK_COUNT + len(FLOOD_DONE_MARKER) + 1,
        )
        return b"/usr/bin/python3 /tmp/work/evidence/fixed-pane-producer.py"

    def start_control_client(self):
        read_fd, write_fd = os.pipe2(os.O_CLOEXEC)
        fcntl.fcntl(read_fd, fcntl.F_SETPIPE_SZ, PIPE_CAPACITY_BYTES)
        capacity = fcntl.fcntl(read_fd, fcntl.F_GETPIPE_SZ)
        prefix = self.command_prefix("slow-control-client")
        argv = self.tmux_argv(
            b"-C",
            b"attach-session",
            b"-f",
            f"pause-after={PAUSE_AFTER_SECONDS}".encode(),
            b"-t",
            b"=" + SESSION,
        )
        self.record_argv(prefix, argv)
        stderr_path = self.commands / f"{prefix}.stderr"
        stderr_file = stderr_path.open("wb")
        self.trace("command-start", label="slow-control-client", argv=[os.fsdecode(item) for item in argv])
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
        self.control_observation.update({"pid": process.pid, "pipe_capacity_bytes": capacity})
        return process

    def unread_control_bytes(self):
        pending = array.array("i", [0])
        fcntl.ioctl(self.control_stdout_fd, termios.FIONREAD, pending, True)
        return pending[0]

    def send_control(self, label: str, line: bytes):
        process = self.control[0]
        if process.stdin is None:
            self.fail(f"{label}: control stdin is unavailable")
        payload = line + b"\n"
        self.control_input.extend(payload)
        details = {"label": label, "bytes": len(payload)}
        if len(payload) <= 256:
            details["value"] = os.fsdecode(payload)
        else:
            details["sha256"] = hashlib.sha256(payload).hexdigest()
            details["prefix"] = os.fsdecode(payload[:80])
        self.trace("control-input", **details)
        try:
            process.stdin.write(payload)
            process.stdin.flush()
        except BrokenPipeError:
            self.fail(f"{label}: control client closed stdin")

    def read_control_once(self, limit=65536):
        if not self.control_draining:
            os.set_blocking(self.control_stdout_fd, False)
            self.control_draining = True
        try:
            chunk = os.read(self.control_stdout_fd, limit)
        except BlockingIOError:
            return None
        if chunk:
            self.control_output.extend(chunk)
            if len(self.control_output) > MAX_TRANSCRIPT_BYTES:
                self.fail(f"control transcript exceeded {MAX_TRANSCRIPT_BYTES} bytes")
        return chunk

    def control_frames_complete(self, transcript: bytes):
        open_guard = None
        for raw_line in transcript.splitlines():
            if raw_line.startswith(b"%begin "):
                if open_guard is not None:
                    self.fail(f"nested control guard: {raw_line!r}")
                open_guard = raw_line[7:]
            elif raw_line.startswith((b"%end ", b"%error ")):
                if open_guard is None or raw_line.split(b" ", 1)[1] != open_guard:
                    self.fail(f"mismatched control guard: {raw_line!r}")
                open_guard = None
        return open_guard is None

    def drain_until(
        self,
        label: str,
        predicate,
        timeout=PROTOCOL_WAIT_SECONDS,
        read_limit=None,
        read_interval=0.01,
    ):
        stop = min(self.deadline, time.monotonic() + timeout)
        while time.monotonic() < stop:
            chunk = self.read_control_once() if read_limit is None else self.read_control_once(read_limit)
            transcript = bytes(self.control_output)
            complete_end = transcript.rfind(b"\n") + 1
            complete_transcript = transcript[:complete_end]
            if self.control_frames_complete(complete_transcript) and predicate(complete_transcript):
                self.trace("control-output-match", label=label, bytes=len(self.control_output))
                return bytes(self.control_output)
            if chunk == b"":
                self.fail(f"control client reached EOF waiting for {label}")
            if self.control[0].poll() is not None:
                self.fail(f"control client exited {self.control[0].returncode} waiting for {label}")
            time.sleep(read_interval)
        self.fail(f"timed out waiting for {label}; transcript_bytes={len(self.control_output)}")

    def pipe_is_full(self):
        unread = self.unread_control_bytes()
        return unread == self.control_observation["pipe_capacity_bytes"], unread

    def capture_contains(self, marker: bytes):
        stdout, stderr = self.run_tmux(
            "poll-pane-marker",
            b"capture-pane",
            b"-p",
            b"-t",
            b"=" + SESSION + b":",
            b"-S",
            b"-20",
        )
        if stderr:
            self.fail(f"capture-pane wrote stderr: {stderr!r}")
        return marker in stdout.splitlines(), stdout.splitlines()[-4:]

    def record_saturation(self, process):
        unread = self.unread_control_bytes()
        wchan_path = Path(f"/proc/{process.pid}/wchan")
        wchan = wchan_path.read_text(encoding="ascii").strip() if wchan_path.exists() else None
        elapsed_since_flood_start = (
            round(time.monotonic() - self.flood_started, 6) if self.flood_started is not None else None
        )
        self.saturation = {
            "pipe_capacity_bytes": self.control_observation["pipe_capacity_bytes"],
            "pipe_unread_bytes": unread,
            "pipe_full": unread == self.control_observation["pipe_capacity_bytes"],
            "control_process_wchan": wchan,
            "control_process_alive": process.poll() is None,
            "elapsed_since_flood_start_seconds": elapsed_since_flood_start,
        }
        self.trace("saturation-observed", **self.saturation)
        self.validate_saturation_evidence()

    def validate_saturation_evidence(self):
        self.assert_equal("slow-reader-stdout-pipe-full", self.saturation["pipe_full"], True)
        self.assert_equal("slow-reader-control-client-alive", self.saturation["control_process_alive"], True)

    def hold_saturated_reader(self, process):
        hold_started = time.monotonic()
        stop = min(self.deadline, hold_started + STALL_HOLD_SECONDS)
        minimum_unread = self.control_observation["pipe_capacity_bytes"]
        while time.monotonic() < stop:
            unread = self.unread_control_bytes()
            minimum_unread = min(minimum_unread, unread)
            if process.poll() is not None:
                self.fail(f"slow control client exited {process.returncode} during saturation hold")
            if unread != self.control_observation["pipe_capacity_bytes"]:
                self.fail(f"slow-reader pipe drained during saturation hold: {unread}")
            time.sleep(0.02)
        held = time.monotonic() - hold_started
        self.saturation.update(
            {
                "hold_seconds": round(held, 6),
                "hold_origin": "hold-entry-after-confirmed-saturation",
                "hold_started_elapsed_seconds": round(hold_started - self.started, 6),
                "minimum_unread_during_hold": minimum_unread,
            }
        )
        self.trace("saturation-hold-complete", **self.saturation)
        if held < PAUSE_AFTER_SECONDS:
            self.fail(f"saturation hold {held:.6f}s did not reach pause-after={PAUSE_AFTER_SECONDS}")

    def assert_unrelated_client_responsive(self, server_pid):
        payload = b"|".join((b"SOMA_UNRELATED_CLIENT_OK", str(server_pid).encode(), b"#{session_id}", b"#{pane_id}"))
        stdout, stderr = self.run_tmux(
            "unrelated-client-response",
            b"display-message",
            b"-p",
            b"-t",
            b"=" + SESSION + b":",
            payload,
        )
        self.assert_equal("unrelated-client-stderr", stderr, b"")
        self.assert_equal(
            "unrelated-client-exact-response",
            stdout,
            b"SOMA_UNRELATED_CLIENT_OK|" + str(server_pid).encode() + b"|$0|%0\n",
        )

    def validate_protocol(self, transcript: bytes):
        open_guard = None
        pause_count = 0
        continue_count = 0
        extended_count = 0
        max_extended_age = 0
        for raw_line in transcript.splitlines():
            if raw_line.startswith(b"%begin "):
                if open_guard is not None:
                    self.fail(f"nested control guard: {raw_line!r}")
                open_guard = raw_line[7:]
            elif raw_line.startswith((b"%end ", b"%error ")):
                if open_guard is None or raw_line.split(b" ", 1)[1] != open_guard:
                    self.fail(f"mismatched control guard: {raw_line!r}")
                if raw_line.startswith(b"%error "):
                    self.fail(f"control command returned error: {raw_line!r}")
                open_guard = None
            elif raw_line.startswith(b"%pause "):
                if open_guard is not None:
                    self.fail(f"pause notification inside command guard: {raw_line!r}")
                pause_count += 1
            elif raw_line.startswith(b"%continue "):
                if open_guard is not None:
                    self.fail(f"continue notification inside command guard: {raw_line!r}")
                continue_count += 1
            elif raw_line.startswith(b"%extended-output "):
                fields = raw_line.split(b" ", 4)
                if len(fields) != 5 or fields[1] != b"%0" or fields[3] != b":" or not fields[2].isdigit():
                    self.fail(f"malformed extended output: {raw_line[:160]!r}")
                extended_count += 1
                max_extended_age = max(max_extended_age, int(fields[2]))
        if open_guard is not None:
            self.fail(f"unterminated control guard: {open_guard!r}")
        return {
            "pause_count": pause_count,
            "continue_count": continue_count,
            "extended_output_count": extended_count,
            "max_extended_output_age_ms": max_extended_age,
        }

    def decode_extended_output_after(self, marker: bytes):
        start = self.control_output.find(marker)
        if start < 0:
            return b""
        decoded = bytearray()
        for line in self.control_output[start + len(marker) :].splitlines():
            if not line.startswith(b"%extended-output %0 "):
                continue
            try:
                encoded = line.split(b" : ", 1)[1]
            except IndexError:
                self.fail(f"extended output missing delimiter: {line[:160]!r}")
            index = 0
            while index < len(encoded):
                if encoded[index : index + 1] != b"\\":
                    decoded.append(encoded[index])
                    index += 1
                    continue
                octal = encoded[index + 1 : index + 4]
                if len(octal) != 3 or any(byte not in b"01234567" for byte in octal):
                    self.fail(f"invalid octal escape in extended output: {line[:160]!r}")
                decoded.append(int(octal, 8))
                index += 4
        return bytes(decoded)

    def validate_automatic_pause_evidence(self, protocol):
        self.assert_equal("explicit-pause-command-absent", b":pause" not in self.control_input, True)
        self.assert_equal("single-automatic-pause", protocol["pause_count"], 1)
        if protocol["extended_output_count"] == 0:
            self.fail("control transcript contains no extended pane output")
        self.assert_equal(
            "backpressure-primer-exact-payload",
            bytes(self.control_output).splitlines().count(PRIMER_PAYLOAD),
            1,
        )

    def expected_flood_chunk(self, index: int):
        prefix = f"SOMA_BP_CHUNK_{index:04d}:".encode("ascii")
        return prefix + b"A" * (FLOOD_CHUNK_BYTES - len(prefix) - 1) + b"\r\n"

    def command_reply_frame_complete(self, transcript: bytes, payload: bytes):
        open_guard = None
        payload_guard = None
        for raw_line in transcript.splitlines():
            if raw_line.startswith(b"%begin "):
                open_guard = raw_line[7:]
            elif raw_line.startswith((b"%end ", b"%error ")):
                guard = raw_line.split(b" ", 1)[1]
                if payload_guard == guard:
                    return raw_line.startswith(b"%end ")
                open_guard = None
            elif raw_line == payload and open_guard is not None:
                payload_guard = open_guard
        return False

    def finish_control_client(self):
        process, prefix, stderr_path = self.control
        self.send_control("graceful-control-exit", b"")
        self.drain_until("control exit notification", lambda data: b"%exit\n" in data)
        if process.stdin is not None:
            process.stdin.close()
        stop = min(self.deadline, time.monotonic() + 3.0)
        while process.poll() is None and time.monotonic() < stop:
            self.read_control_once()
            time.sleep(0.01)
        if process.poll() is None:
            self.fail("control client did not exit after empty input line")
        while self.read_control_once() not in (None, b""):
            pass
        self.control_stderr.close()
        stderr = stderr_path.read_bytes()
        (self.commands / f"{prefix}.stdin").write_bytes(self.control_input)
        (self.commands / f"{prefix}.stdout").write_bytes(self.control_output)
        (self.commands / f"{prefix}.exit.json").write_text(
            json.dumps({"status": process.returncode, "timed_out": False}, sort_keys=True) + "\n",
            encoding="utf-8",
        )
        self.trace(
            "command-finish",
            label="slow-control-client",
            status=process.returncode,
            stdout_bytes=len(self.control_output),
            stderr_bytes=len(stderr),
            termination="empty-input-line",
        )
        self.assert_equal("slow-control-client-status", process.returncode, 0)
        self.assert_equal("slow-control-client-stderr", stderr, b"")
        os.close(self.control_stdout_fd)
        self.control_stdout_fd = None
        self.control = None

    def run_failure_control(self, pane_id):
        if self.failure_control == "explicit-pause":
            command = b"refresh-client -A '" + pane_id.encode() + b":pause'"
            self.send_control("forbidden-explicit-pause-control", command)
            self.drain_until("explicit pause notification", lambda data: b"%pause " + pane_id.encode() + b"\n" in data)
            self.validate_automatic_pause_evidence(self.validate_protocol(bytes(self.control_output)))
        if self.failure_control == "unsaturated-output":
            self.trace("failure-control-unsaturated-startup")
            self.record_saturation(self.control[0])

    def run(self):
        version_stdout, version_stderr = self.run_process("binary-version", [self.binary, b"-V"])
        self.assert_equal("binary-version-stderr", version_stderr, b"")
        self.identities["binary"] = {"version_bytes": os.fsdecode(version_stdout)}
        producer_command = self.write_producer()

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
        before = self.query_identity("before-backpressure")
        self.server_pid = before["server_pid"]
        self.pane_pid = before["pane_pid"]
        self.assert_equal("initial-session-id", before["session_id"], "$0")
        self.assert_equal("initial-pane-id", before["pane_id"], "%0")
        # An empty prompt keeps the shell silent after each command, so no pane
        # output can trail the prestall marker into the slow reader's pipe.
        self.send_shell_line("disable-pane-echo", b"stty -echo; PS1=''; printf 'SOMA_BACKPRESSURE_READY\\n'")
        self.wait_for("pane ready", lambda: self.capture_contains(READY_MARKER))

        process = self.start_control_client()
        expected_client_prefix = f"{process.pid}|1|$0|{os.fsdecode(SESSION)}|".encode()
        attached = self.wait_for(
            "slow control client attachment",
            lambda: (
                (observed := self.list_control_clients("poll-slow-client")).startswith(expected_client_prefix)
                and observed.count(b"\n") == 1,
                observed,
            ),
        )
        client_name = attached[len(expected_client_prefix) : -1]
        if not client_name:
            self.fail(f"slow control client has empty name: {attached!r}")
        flags, stderr = self.run_tmux(
            "slow-client-flags",
            b"display-message",
            b"-p",
            b"-c",
            client_name,
            b"#{client_flags}",
        )
        self.assert_equal("slow-client-flags-stderr", stderr, b"")
        if b"pause-after=1" not in flags.rstrip(b"\n").split(b","):
            self.fail(f"slow client lacks pause-after=1 flag: {flags!r}")
        self.control_observation["client_name"] = os.fsdecode(client_name)

        self.run_failure_control(before["pane_id"])

        self.send_shell_line("prestall-pane-output", b"printf 'SOMA_BACKPRESSURE_PRESTALL_0001\\n'")
        self.drain_until(
            "prestall pane output",
            lambda _data: PRESTALL_MARKER in self.decode_extended_output_after(b""),
        )
        self.assert_equal(
            "prestall-marker-count",
            self.decode_extended_output_after(b"").count(PRESTALL_MARKER + b"\r\n"),
            1,
        )

        primer_command = b"display-message -p '" + PRIMER_PAYLOAD + b"'"
        self.send_control("fixed-backpressure-primer", primer_command)
        self.wait_for(
            "full slow-reader stdout pipe",
            self.pipe_is_full,
            timeout=4.0,
        )
        self.send_shell_line("start-fixed-flood", producer_command)
        self.flood_started = time.monotonic()
        self.wait_for(
            "fixed producer start",
            lambda: ((started := (self.evidence / "producer-started").exists()), started),
            timeout=2.0,
        )
        first_chunk = self.expected_flood_chunk(0)
        self.drain_until(
            "first complete flood chunk before stall",
            lambda _data: first_chunk in self.decode_extended_output_after(b""),
        )
        self.assert_equal(
            "first-flood-chunk-exactly-once",
            self.decode_extended_output_after(b"").count(first_chunk),
            1,
        )
        self.wait_for("refilled slow-reader stdout pipe", self.pipe_is_full, timeout=4.0)
        self.record_saturation(process)
        self.assert_unrelated_client_responsive(before["server_pid"])
        self.hold_saturated_reader(process)
        self.assert_equal("slow-control-client-alive-after-flood", process.poll(), None)

        pause_line = b"%pause " + before["pane_id"].encode() + b"\n"
        # Pace each control refill past pause-after so a queued pane block can
        # age; merely reading less per call may still empty each refill early.
        self.drain_until(
            "automatic pause notification",
            lambda data: pause_line in data,
            read_limit=PAUSE_DRAIN_BYTES,
            read_interval=PAUSE_DRAIN_INTERVAL_SECONDS,
        )
        self.pause_seen = time.monotonic()
        self.wait_for(
            "fixed producer completion",
            lambda: ((completed := (self.evidence / "producer-completed").exists()), completed),
            timeout=8.0,
        )
        flood_visible, capture_tail = self.capture_contains(FLOOD_DONE_MARKER)
        if not flood_visible:
            self.fail(f"fixed producer completed without visible pane marker: {capture_tail!r}")
        precontinue_protocol = self.validate_protocol(bytes(self.control_output))
        self.validate_automatic_pause_evidence(precontinue_protocol)

        continue_command = b"refresh-client -A '" + before["pane_id"].encode() + b":continue'"
        self.send_control("explicit-resume-after-automatic-pause", continue_command)
        continue_line = b"%continue " + before["pane_id"].encode() + b"\n"
        self.drain_until("continue notification", lambda data: continue_line in data)
        self.send_shell_line("post-continue-pane-output", b"printf 'SOMA_BACKPRESSURE_RECOVERY_0001\\n'")
        self.drain_until(
            "post-continue pane marker",
            lambda _data: RECOVERY_MARKER in self.decode_extended_output_after(continue_line),
        )
        decoded_recovery = self.decode_extended_output_after(continue_line)
        self.assert_equal("post-continue-marker-count", decoded_recovery.count(RECOVERY_MARKER + b"\r\n"), 1)

        self.send_control("same-control-client-command", b"display-message -p 'SOMA_BACKPRESSURE_CONTROL_REPLY_0001'")
        self.drain_until(
            "same client command reply",
            lambda data: self.command_reply_frame_complete(data, CONTROL_REPLY),
        )

        self.finish_control_client()
        final_protocol = self.validate_protocol(bytes(self.control_output))
        self.assert_equal("final-single-pause", final_protocol["pause_count"], 1)
        self.assert_equal("final-single-continue", final_protocol["continue_count"], 1)
        self.wait_for(
            "slow control client removal",
            lambda: ((observed := self.list_control_clients("poll-slow-client-removed")) == b"", observed),
        )
        after = self.query_identity("after-backpressure")
        self.assert_equal("server-session-pane-identity-preserved", after, before)
        self.assert_equal("server-alive-after-control-exit", Path(f"/proc/{self.server_pid}").exists(), True)
        self.trace("run-complete")

    def cleanup_process(self):
        if self.control is None:
            return True
        process, prefix, stderr_path = self.control
        cleanup_ok = True
        try:
            if process.poll() is None:
                process.kill()
                process.wait(timeout=1.0)
            if process.stdin is not None:
                process.stdin.close()
            self.control_stderr.close()
            if self.control_stdout_fd is not None:
                os.set_blocking(self.control_stdout_fd, False)
                while True:
                    try:
                        chunk = os.read(self.control_stdout_fd, 65536)
                    except BlockingIOError:
                        break
                    if not chunk:
                        break
                    self.control_output.extend(chunk)
                os.close(self.control_stdout_fd)
                self.control_stdout_fd = None
            (self.commands / f"{prefix}.stdin").write_bytes(self.control_input)
            (self.commands / f"{prefix}.stdout").write_bytes(self.control_output)
            (self.commands / f"{prefix}.exit.json").write_text(
                json.dumps({"status": process.returncode, "timed_out": False}, sort_keys=True) + "\n",
                encoding="utf-8",
            )
            self.trace("cleanup-control-client", status=process.returncode, stderr_path=str(stderr_path))
            self.control = None
        except Exception as error:  # noqa: BLE001 - cleanup failure is part of the verdict
            self.trace("cleanup-error", role="control-client", error=repr(error))
            cleanup_ok = False
        return cleanup_ok

    def report(self, outcome: str, error, cleanup_ok: bool):
        try:
            protocol = self.validate_protocol(bytes(self.control_output)) if self.control_output else {}
        except HARNESS.CheckFailure as protocol_error:
            validation_error = f"{type(protocol_error).__name__}: {protocol_error}"
            protocol = {"validation_error": validation_error}
            outcome = "failed"
            if error is None:
                error = validation_error
        report = super().report(outcome, error, cleanup_ok)
        report.update(
            {
                "failure_control": self.failure_control,
                "fixed_stimulus": {
                    "pause_after_seconds": PAUSE_AFTER_SECONDS,
                    "saturation_hold_seconds": STALL_HOLD_SECONDS,
                    "pipe_capacity_bytes": PIPE_CAPACITY_BYTES,
                    "primer_payload_bytes": len(PRIMER_PAYLOAD),
                    "chunk_bytes": FLOOD_CHUNK_BYTES,
                    "chunk_count": FLOOD_CHUNK_COUNT,
                    "chunk_delay_seconds": FLOOD_DELAY_SECONDS,
                    "pause_drain_bytes": PAUSE_DRAIN_BYTES,
                    "pause_drain_interval_seconds": PAUSE_DRAIN_INTERVAL_SECONDS,
                    "pane_count": 1,
                },
                "saturation": self.saturation,
                "protocol": protocol,
                "source_contracts": [
                    "_ref/code/tmux/tmux.1:1124-1129,1499-1523,9059-9182",
                    "_ref/code/tmux/control.c:126-137,582-669,805-959,1022-1023",
                    "_ref/code/tmux/server-client.c:3082-3097",
                    "_ref/code/tmux/regress/control-client-exit-stalled.sh",
                    "_ref/code/tmux/regress/control-notify-guard.sh",
                ],
                "coverage": [
                    "private bwrap server, socket, detached session, and one pane",
                    "real slow control reader with a fixed 12288-byte reply filling its 4096-byte stdout pipe",
                    "fixed 3145757-byte paced pane stimulus lasting beyond pause-after=1",
                    "automatic %pause with no explicit pause command in control stdin",
                    "unrelated CLI client exact response while the slow client is stalled",
                    "documented explicit refresh-client continue and %continue notification",
                    "exact post-continue pane marker and same-client command reply",
                    "balanced control command guards and valid extended-output framing",
                    "normal empty-line control exit with server, session, and pane preserved",
                ],
                "limits": [
                    "pause-after intentionally discards pane output accumulated while paused; this test does not assert retention of that discarded interval",
                    "proves the configured one-second age path, not the default five-minute too-far-behind exit path",
                    "proves a full client stdout pipe plus automatic age pause, not an internal libevent callback count or exact kernel/socket watermark",
                    "responsiveness is a bounded correctness check, not a latency or throughput benchmark",
                    "does not prove a production Tokio path unless the supplied binary actually enables that path",
                ],
            }
        )
        return report


def parse_args():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True, type=Path)
    parser.add_argument("--socket", required=True, type=Path)
    parser.add_argument("--evidence", required=True, type=Path)
    parser.add_argument("--failure-control", choices=("explicit-pause", "unsaturated-output"))
    return parser.parse_args()


def main():
    args = parse_args()
    if not args.binary.is_absolute() or not args.socket.is_absolute() or not args.evidence.is_absolute():
        raise SystemExit("--binary, --socket, and --evidence must be absolute")
    if os.path.lexists(args.socket):
        raise SystemExit(f"refusing existing socket: {args.socket}")
    args.evidence.mkdir(parents=True, exist_ok=True)

    check = ControlBackpressureCheck(args.binary, args.socket, args.evidence, args.failure_control)
    outcome = "failed"
    error = None
    try:
        check.trace("start", binary=str(args.binary), socket=str(args.socket), failure_control=args.failure_control)
        check.run()
        outcome = "passed"
    except Exception as caught:  # noqa: BLE001 - retain the authentic first baseline failure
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
        final_report = check.report(outcome, error, cleanup_ok)
        outcome = final_report["outcome"]
        error = final_report["error"]
        (args.evidence / "result.json").write_text(
            json.dumps(final_report, indent=2, sort_keys=True) + "\n",
            encoding="utf-8",
        )

    if outcome != "passed":
        print(error, file=os.sys.stderr)
        return 1
    print(f"PASS: control backpressure evidence written to {args.evidence}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
