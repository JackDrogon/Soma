"""Cfg-gated resource diagnostic against one private Soma server."""

import argparse
import array
import fcntl
import hashlib
import json
import os
import select
import selectors
import subprocess
import sys
import termios
import time
import traceback
from pathlib import Path

# The shared contract sits beside this script; importlib-based consumers do not
# get that directory on the path for free.
sys.path.insert(0, str(Path(__file__).resolve().parent))

import build_manifest  # noqa: E402 - path is prepared just above.
from resource_contract import (  # noqa: E402 - path is prepared just above.
    COUNT_KEYS,
    DIAGNOSTIC_KEYS,
    OWNERSHIP_KEYS,
    SETTLED_KEYS,
    CheckFailure,
    ResourceContract,
)
from resource_proofs import MANIFEST_SCHEMA as PROOF_MANIFEST_SCHEMA  # noqa: E402

REPORT_SCHEMA = 6
# The probe binary as the build manifest names it. A libtest executable and a
# plain release binary come out of the same tree and are expected to hash
# differently; what has to match is this one.
PROBE_ARTIFACT = "probe"
PROBE_CFG = "soma_internal_resource_probe"
# Files this run is prepared to speak for, beyond the counts themselves.
ARTIFACT_RECEIPTS = (
    ("binary_receipt", "binary.sha256"),
    ("raw_trace", "internal-resource-probe.log"),
    ("runner_actions", "actions.jsonl"),
    ("driver_argv", "driver-argv.nul"),
)

RUN_LIMIT = 120.0
COMMAND_TIMEOUT = 4.0
WAIT_TIMEOUT = 12.0
CONTROL_BYTES = 8 * 1024 * 1024
PIPE_BYTES = 1024 * 1024
PIPE_CAPACITY = 4096
RESPONSE_PREFIX = b"%soma-resource-probe-v1 "
SUMMARY_STRING_KEYS = {
    "kind",
    "scenario",
    "control_target_pane",
    "control_threshold_off_reason",
    "control_recovery_reason",
    "pipe_before_free_queue",
}


class ControlConnection:
    def __init__(self, check, label, session):
        self.check = check
        self.label = label
        self.transcript = bytearray()
        self.buffer = bytearray()
        self.stderr_path = check.evidence / f"{label}.stderr"
        self.stderr = self.stderr_path.open("wb")
        argv = check.tmux_argv(b"-C", b"attach-session", b"-t", b"=" + session)
        check.trace("control-start", label=label, argv=[os.fsdecode(item) for item in argv])
        self.process = subprocess.Popen(
            argv,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=self.stderr,
            env=check.child_environment(),
        )
        self.read_until(lambda line: line.startswith(b"%session-changed "), "startup")

    def read_until(self, predicate, label):
        selector = selectors.DefaultSelector()
        selector.register(self.process.stdout, selectors.EVENT_READ)
        try:
            while True:
                while b"\n" in self.buffer:
                    line, _, remainder = self.buffer.partition(b"\n")
                    self.buffer = bytearray(remainder)
                    line += b"\n"
                    if predicate(line):
                        return line
                timeout = self.check.remaining_timeout(COMMAND_TIMEOUT)
                if not selector.select(timeout):
                    self.check.fail(f"{self.label} timed out waiting for {label}")
                chunk = os.read(self.process.stdout.fileno(), 65536)
                if not chunk:
                    self.check.fail(
                        f"{self.label} exited {self.process.poll()} while waiting for {label}"
                    )
                self.transcript.extend(chunk)
                self.buffer.extend(chunk)
        finally:
            selector.close()

    def request(self, request: bytes):
        if self.process.stdin is None:
            self.check.fail(f"{self.label} has no stdin")
        self.process.stdin.write(request + b"\n")
        self.process.stdin.flush()
        self.check.trace("probe-request", label=self.label, request=os.fsdecode(request))
        response = self.read_until(lambda line: line.startswith(RESPONSE_PREFIX), "probe response")
        fields = self.check.parse_fields(response)
        if fields.get("kind") == "error":
            self.check.fail(f"probe rejected {request!r}: {response!r}")
        self.check.trace(
            "probe-response", label=self.label, response=os.fsdecode(bytes(response).rstrip())
        )
        return fields

    def close(self):
        errors = self.check.finish_control_process(self.label, self.process, 2.0)
        try:
            if self.process.stdout is not None:
                if self.process.poll() is not None:
                    remainder = self.process.stdout.read() or b""
                    self.transcript.extend(remainder)
                self.process.stdout.close()
        except OSError as error:
            errors.append(f"{self.label} stdout cleanup failed: {error}")
        try:
            self.stderr.close()
        except OSError as error:
            errors.append(f"{self.label} stderr cleanup failed: {error}")
        (self.check.evidence / f"{self.label}.stdout").write_bytes(self.transcript)
        stderr = self.stderr_path.read_bytes()
        if stderr:
            errors.append(f"{self.label} wrote stderr: {stderr!r}")
        self.check.trace("control-finish", label=self.label, status=self.process.returncode)
        if errors:
            self.check.fail("; ".join(errors))


class Provenance:
    """Where this run's identity comes from, if it was given one.

    A standalone diagnostic is allowed to run without any of it and still say
    something useful about the counts. It just cannot produce acceptance
    evidence, which is why every field here defaults to absent rather than to
    a placeholder that would read like a claim.
    """

    def __init__(self, build=None, proofs=None, source_root=None):
        self.build = Path(build) if build else None
        self.proofs = Path(proofs) if proofs else None
        self.source_root = Path(source_root) if source_root else None


class ResourceCheck(ResourceContract):
    def __init__(self, binary, socket, evidence, *, provenance=None):
        super().__init__()
        self.provenance = provenance or Provenance()
        self.binary_path = Path(binary)
        self.binary = os.fsencode(binary)
        self.socket = os.fsencode(socket)
        self.evidence = evidence
        self.started = time.monotonic()
        self.deadline = self.started + RUN_LIMIT
        self.command_number = 0
        self.server_owned = False
        self.server_pid = None
        self.server_start_identity = None
        self.lifecycle_baseline = None
        self.control_target = None
        self.snapshots = {}
        self.summaries = {}
        self.shutdown_records = []
        self.identity = None
        self.source_manifest = None
        self.proofs = None
        self.trace_path = evidence / "internal-resource-probe.log"
        self.binary_sha256 = self.hash_file(Path(binary))
        (evidence / "commands").mkdir()
        (evidence / "fixtures").mkdir()

    @staticmethod
    def hash_file(path):
        digest = hashlib.sha256()
        with path.open("rb") as source:
            while chunk := source.read(1024 * 1024):
                digest.update(chunk)
        return digest.hexdigest()

    def remaining_timeout(self, requested):
        remaining = self.deadline - time.monotonic()
        if remaining <= 0:
            self.fail("overall resource diagnostic deadline reached")
        return min(requested, remaining)

    def cleanup_timeout(self, requested):
        return max(0.01, min(requested, self.deadline - time.monotonic()))

    def trace(self, phase, **details):
        record = {
            "elapsed_seconds": round(time.monotonic() - self.started, 6),
            "phase": phase,
            **details,
        }
        with (self.evidence / "actions.jsonl").open("a", encoding="utf-8") as output:
            output.write(json.dumps(record, sort_keys=True) + "\n")

    def on_assertion(self, label):
        self.trace("assertion", label=label, passed=True)

    def on_failure(self, message):
        self.trace("failure", message=message)

    def finish_control_process(self, label, process, timeout):
        errors = []
        stdin = process.stdin
        if process.poll() is None and stdin is not None:
            try:
                stdin.write(b"\n")
                stdin.flush()
            except (BrokenPipeError, OSError) as error:
                errors.append(f"{label} stdin failed: {error}")
        if stdin is not None and not stdin.closed:
            try:
                stdin.close()
            except OSError as error:
                errors.append(f"{label} stdin cleanup failed: {error}")

        try:
            status = process.wait(timeout=self.cleanup_timeout(timeout))
        except subprocess.TimeoutExpired:
            errors.append(f"{label} timed out waiting for exit; forced kill used for cleanup")
            try:
                process.kill()
                status = process.wait(timeout=1.0)
            except (OSError, subprocess.TimeoutExpired) as error:
                status = process.poll()
                errors.append(f"{label} forced cleanup failed: {error}")
        except OSError as error:
            status = process.poll()
            errors.append(f"{label} wait failed: {error}")

        if status is None:
            errors.append(f"{label} exit status unavailable")
        elif status != 0:
            errors.append(f"{label} exit {status}, expected 0")
        self.trace("control-exit", label=label, status=status, errors=errors)
        return errors

    def child_environment(self):
        environment = dict(os.environb)
        environment.pop(b"TMUX", None)
        environment.pop(b"TMUX_PANE", None)
        return environment

    def tmux_argv(self, *arguments, allow_start=False):
        argv = [self.binary]
        if not allow_start:
            argv.append(b"-N")
        argv.extend((b"-S", self.socket, b"-f", b"/dev/null", *arguments))
        return argv

    def run_process(self, label, argv, expected=0, timeout=COMMAND_TIMEOUT):
        self.command_number += 1
        prefix = f"{self.command_number:03d}-{label}"
        commands = self.evidence / "commands"
        (commands / f"{prefix}.argv.json").write_text(
            json.dumps([os.fsdecode(item) for item in argv], indent=2) + "\n",
            encoding="utf-8",
        )
        self.trace("command-start", label=label, argv=[os.fsdecode(item) for item in argv])
        try:
            result = subprocess.run(
                argv,
                stdin=subprocess.DEVNULL,
                capture_output=True,
                env=self.child_environment(),
                timeout=self.remaining_timeout(timeout),
                check=False,
            )
        except subprocess.TimeoutExpired as error:
            (commands / f"{prefix}.stdout").write_bytes(error.stdout or b"")
            (commands / f"{prefix}.stderr").write_bytes(error.stderr or b"")
            self.fail(f"{label} timed out")
        (commands / f"{prefix}.stdout").write_bytes(result.stdout)
        (commands / f"{prefix}.stderr").write_bytes(result.stderr)
        (commands / f"{prefix}.exit.json").write_text(
            json.dumps({"status": result.returncode}, sort_keys=True) + "\n",
            encoding="utf-8",
        )
        self.trace(
            "command-finish",
            label=label,
            status=result.returncode,
            stdout_bytes=len(result.stdout),
            stderr_bytes=len(result.stderr),
        )
        if result.returncode != expected:
            self.fail(f"{label} exited {result.returncode}, expected {expected}: {result.stderr!r}")
        return result.stdout

    def run_tmux(self, label, *arguments, allow_start=False, expected=0, timeout=COMMAND_TIMEOUT):
        return self.run_process(
            label,
            self.tmux_argv(*arguments, allow_start=allow_start),
            expected=expected,
            timeout=timeout,
        )

    def wait_for(self, label, condition, timeout=WAIT_TIMEOUT):
        stop = min(self.deadline, time.monotonic() + timeout)
        last = None
        while time.monotonic() < stop:
            ready, last = condition()
            if ready:
                self.trace("wait-complete", label=label, last=last)
                return last
            time.sleep(0.02)
        self.fail(f"timed out waiting for {label}; last={last!r}")

    def probe_connection(self, label):
        return ControlConnection(self, label, b"probe")

    def snapshot(self, connection, label):
        fields = connection.request(b"__soma-resource-probe-v1 snapshot " + label.encode())
        snapshot = self.read_resource_record(label, fields)
        self.snapshots[label] = snapshot
        return snapshot

    def report(self, connection, scenario):
        fields = connection.request(b"__soma-resource-probe-v1 report")
        self.assert_equal(f"{scenario}-summary-kind", fields.get("kind"), "summary")
        self.assert_equal(f"{scenario}-summary-name", fields.get("scenario"), scenario)
        self.assert_equal(f"{scenario}-summary-schema", fields.get("schema"), "2")
        summary = {
            key: value if key in SUMMARY_STRING_KEYS or key == "schema" or value == "missing"
            else int(value)
            for key, value in fields.items()
        }
        self.summaries[scenario] = summary
        self.assert_equal(f"{scenario}-trace-not-dropped", summary["dropped"], 0)
        return summary

    def write_fixtures(self):
        fixtures = self.evidence / "fixtures"
        producer = """import os, sys, time\ntrigger, done, count = sys.argv[1], sys.argv[2], int(sys.argv[3])\nwhile not os.path.exists(trigger): time.sleep(0.005)\nremaining = count\nchunk = b'R' * 65536\nwhile remaining:\n    written = os.write(1, chunk[:remaining])\n    remaining -= written\nwith open(done, 'w', encoding='ascii') as output: output.write(str(count) + '\\n')\n"""
        consumer = """import sys, time\ntotal = 0\nwhile True:\n    data = sys.stdin.buffer.read(4096)\n    if not data: break\n    total += len(data)\n    time.sleep(0.005)\nwith open(sys.argv[1], 'w', encoding='ascii') as output: output.write(str(total) + '\\n')\n"""
        (fixtures / "producer.py").write_text(producer, encoding="utf-8")
        (fixtures / "slow_consumer.py").write_text(consumer, encoding="utf-8")

    def wait_for_baseline(self, connection, label):
        # Command-client exit precedes the server's EOF/deferred-free callbacks.
        # Require the same complete baseline on consecutive turns, not just ack.
        consecutive = 0
        for sample in range(120):
            current = self.snapshot(connection, f"{label}-{sample:03d}")
            consecutive = (
                consecutive + 1
                if current == self.lifecycle_baseline
                and all(current[key] == 0 for key in SETTLED_KEYS)
                else 0
            )
            if consecutive == 3:
                self.trace("resource-quiescent", label=label, samples=sample + 1)
                return self.snapshot(connection, label)
            time.sleep(0.05)
        self.fail(
            f"{label} did not quiesce; baseline={self.lifecycle_baseline}, current={current}"
        )

    def run_lifecycle(self):
        control = self.probe_connection("lifecycle-control")
        try:
            reset = control.request(b"__soma-resource-probe-v1 reset lifecycle")
            self.assert_equal("lifecycle-reset", reset.get("scenario"), "lifecycle")
            prewarm = self.snapshot(control, "lifecycle-prewarm")
            warmup_pane = self.run_tmux(
                "warmup-split-pane",
                b"split-window",
                b"-d",
                b"-P",
                b"-F",
                b"#{pane_id}",
                b"-t",
                b"=probe:",
                b"/bin/sleep",
                b"30",
            ).strip()
            self.run_tmux("warmup-kill-pane", b"kill-pane", b"-t", warmup_pane)
            stable = 0
            previous = None
            for sample in range(40):
                current = self.snapshot(control, f"lifecycle-warmup-{sample:02d}")
                stable = stable + 1 if current == previous else 1
                previous = current
                if stable == 3:
                    break
                time.sleep(0.05)
            else:
                self.fail("lifecycle warm-up resource graph did not stabilize")
            self.assert_equal(
                "warmup-returns-every-native-owner",
                {key: previous[key] for key in OWNERSHIP_KEYS},
                {key: prewarm[key] for key in OWNERSHIP_KEYS},
            )
            reset = control.request(b"__soma-resource-probe-v1 reset lifecycle")
            self.assert_equal("lifecycle-measured-reset", reset.get("scenario"), "lifecycle")
            baseline = self.snapshot(control, "lifecycle-baseline")
            self.lifecycle_baseline = baseline
            self.assert_true(
                "lifecycle-baseline-owns-the-probe-connection",
                baseline["roots"] > 0 and baseline["owned_fds"] >= baseline["roots"],
                baseline,
            )
            for cycle in range(20):
                pane = self.run_tmux(
                    f"split-pane-{cycle:02d}",
                    b"split-window",
                    b"-d",
                    b"-P",
                    b"-F",
                    b"#{pane_id}",
                    b"-t",
                    b"=probe:",
                    b"/bin/sleep",
                    b"30",
                ).strip()
                self.assert_true(f"split-pane-{cycle:02d}-id", pane.startswith(b"%"), pane)
                self.run_tmux(f"kill-pane-{cycle:02d}", b"kill-pane", b"-t", pane)
            pane_end = self.wait_for_baseline(control, "lifecycle-after-panes")
            self.assert_equal("lifecycle-panes-return-to-baseline", pane_end, baseline)
            for cycle in range(20):
                self.run_tmux(
                    f"job-{cycle:02d}", b"run-shell", b"/bin/sleep 0.02", timeout=6.0
                )
            job_end = self.wait_for_baseline(control, "lifecycle-after-jobs")
            self.assert_equal("lifecycle-jobs-return-to-baseline", job_end, baseline)
            for cycle in range(20):
                self.run_tmux(
                    f"transient-peer-{cycle:02d}",
                    b"display-message",
                    b"-p",
                    b"resource-peer",
                )
            peer_end = self.wait_for_baseline(control, "lifecycle-after-peers")
            self.assert_equal("lifecycle-peers-return-to-baseline", peer_end, baseline)
            for cycle in range(20):
                self.run_tmux(
                    f"delayed-timer-{cycle:02d}",
                    b"run-shell",
                    b"-d",
                    b"0.02",
                    b"/bin/true",
                )
            timer_end = self.wait_for_baseline(control, "lifecycle-after-timers")
            self.assert_equal("lifecycle-timers-return-to-baseline", timer_end, baseline)

            end = self.wait_for_baseline(control, "lifecycle-end")
            self.assert_equal("lifecycle-before-equals-after", end, baseline)
            self.report(control, "lifecycle")
        finally:
            control.close()

    def reset_transient(self, scenario):
        control = self.probe_connection(f"{scenario}-reset-control")
        try:
            fields = control.request(b"__soma-resource-probe-v1 reset " + scenario.encode())
            self.assert_equal(f"{scenario}-reset", fields.get("scenario"), scenario)
        finally:
            control.close()

    def reset_control_target(self, pane_id, process, read_fd):
        # Arm through the pressure client itself, before releasing the producer.
        # A second attached client would change both notifications and read gating.
        request = b" ".join((
            b"__soma-resource-probe-v1 reset control", pane_id, str(process.pid).encode(),
        ))
        process.stdin.write(request + b"\n")
        process.stdin.flush()
        response = bytearray()
        deadline = min(self.deadline, time.monotonic() + COMMAND_TIMEOUT)
        fields = None
        while time.monotonic() < deadline and fields is None:
            ready, _, _ = select.select([read_fd], [], [], 0.1)
            if not ready:
                continue
            chunk = os.read(read_fd, 4096)
            if not chunk:
                self.fail(f"pressure client exited during reset: {process.poll()}")
            response.extend(chunk)
            for line in response.splitlines(keepends=True):
                if line.endswith(b"\n") and line.startswith(RESPONSE_PREFIX):
                    fields = self.parse_fields(line)
                    break
        (self.evidence / "control-reset-response.stdout").write_bytes(response)
        self.assert_true("control-reset-response-received", fields is not None)
        self.assert_equal("control-reset", fields.get("scenario"), "control")
        self.assert_equal("control-reset-target-pane", fields.get("target_pane"), os.fsdecode(pane_id))
        self.assert_equal("control-reset-target-client", fields.get("target_client_pid"), str(process.pid))
        self.control_target = {"pane_id": os.fsdecode(pane_id), "client_pid": process.pid}
        self.trace("pressure-client-reset", target=self.control_target, response_bytes=len(response))

    def report_transient(self, scenario):
        control = self.probe_connection(f"{scenario}-report-control")
        try:
            return self.report(control, scenario)
        finally:
            control.close()

    def start_stalled_control(self):
        read_fd, write_fd = os.pipe2(os.O_CLOEXEC)
        fcntl.fcntl(read_fd, fcntl.F_SETPIPE_SZ, PIPE_CAPACITY)
        stderr_path = self.evidence / "stalled-control.stderr"
        stderr = stderr_path.open("wb")
        process = subprocess.Popen(
            self.tmux_argv(b"-C", b"attach-session", b"-t", b"=control-load"),
            stdin=subprocess.PIPE,
            stdout=write_fd,
            stderr=stderr,
            env=self.child_environment(),
        )
        os.close(write_fd)
        startup = bytearray()
        stop = min(self.deadline, time.monotonic() + COMMAND_TIMEOUT)
        while b"%session-changed " not in startup and time.monotonic() < stop:
            ready, _, _ = select.select([read_fd], [], [], 0.1)
            if not ready:
                continue
            chunk = os.read(read_fd, 4096)
            if not chunk:
                self.fail(f"stalled control exited during startup: {process.poll()}")
            startup.extend(chunk)
        self.assert_true(
            "stalled-control-attached-to-load-session",
            b"%session-changed " in startup and b" control-load\n" in startup,
            bytes(startup),
        )
        (self.evidence / "stalled-control-startup.stdout").write_bytes(startup)
        self.trace("stalled-control-start", pid=process.pid, pipe_capacity=PIPE_CAPACITY)
        return process, read_fd, stderr, stderr_path

    def unread_bytes(self, fd):
        pending = array.array("i", [0])
        fcntl.ioctl(fd, termios.FIONREAD, pending, True)
        return pending[0]

    def run_control(self):
        trigger = self.evidence / "control.trigger"
        done = self.evidence / "control.done"
        pane_id = self.run_tmux(
            "control-session",
            b"new-session",
            b"-d",
            b"-s",
            b"control-load",
            b"-P",
            b"-F",
            b"#{pane_id}",
            b"/usr/bin/python3",
            b"/tmp/work/evidence/fixtures/producer.py",
            os.fsencode(trigger),
            os.fsencode(done),
            str(CONTROL_BYTES).encode(),
        ).strip()
        self.assert_true("control-load-pane-id", pane_id.startswith(b"%"), pane_id)
        process, read_fd, stderr, stderr_path = self.start_stalled_control()
        digest = hashlib.sha256()
        drained = 0
        finish_errors = []
        process_finished = False
        try:
            self.reset_control_target(pane_id, process, read_fd)
            trigger.write_bytes(b"go\n")
            self.wait_for(
                "stalled-control-pipe-full",
                lambda: (
                    (pending := self.unread_bytes(read_fd)) == PIPE_CAPACITY,
                    pending,
                ),
            )
            time.sleep(0.1)
            self.assert_true("control-producer-stalled-before-drain", not done.exists())

            os.set_blocking(read_fd, False)
            stop = min(self.deadline, time.monotonic() + 20.0)
            while time.monotonic() < stop:
                try:
                    chunk = os.read(read_fd, 65536)
                except BlockingIOError:
                    chunk = b""
                if chunk:
                    digest.update(chunk)
                    drained += len(chunk)
                if done.exists() and process.poll() is not None:
                    break
                time.sleep(0.002)
            self.assert_true("control-producer-completed-after-drain", done.exists())
            finish_errors = self.finish_control_process("stalled-control", process, 3.0)
            process_finished = True
            while True:
                try:
                    chunk = os.read(read_fd, 65536)
                except BlockingIOError:
                    break
                if not chunk:
                    break
                digest.update(chunk)
                drained += len(chunk)
        finally:
            if not process_finished:
                self.finish_control_process("stalled-control-cleanup", process, 1.0)
            os.close(read_fd)
            stderr.close()
        if finish_errors:
            self.fail("; ".join(finish_errors))
        self.assert_equal("stalled-control-stderr", stderr_path.read_bytes(), b"")
        (self.evidence / "control-drain.json").write_text(
            json.dumps({"bytes": drained, "sha256": digest.hexdigest()}, sort_keys=True) + "\n",
            encoding="utf-8",
        )
        summary = self.report_transient("control")
        self.validate_control_summary(summary, os.fsdecode(pane_id), process.pid)
        self.assert_true("control-write-line-observed", summary["control_write_line_calls"] > 0)
        self.assert_true(
            "control-flush-all-blocks-observed", summary["control_flush_all_blocks_calls"] > 0
        )
        self.assert_true("control-write-data-observed", summary["control_write_data_calls"] > 0)
        self.assert_equal("control-refill-8192", summary["control_refill_8192"], 1)
        self.assert_equal(
            "control-off-at-or-above-512", summary["control_off_at_or_above_512"], 1
        )
        self.assert_equal(
            "control-on-below-512-after-off",
            summary["control_on_below_512_after_off"],
            1,
        )

    def validate_control_summary(self, summary, pane_id, client_pid):
        self.assert_equal("control-selected-pane", summary.get("control_target_pane"), pane_id)
        self.assert_equal(
            "control-selected-client",
            summary.get("control_target_client_pid"),
            client_pid,
        )
        self.assert_equal("control-refill-bound-to-client", summary.get("control_refill_8192"), 1)
        self.assert_equal(
            "control-threshold-off-reason",
            summary.get("control_threshold_off_reason"),
            "queue_threshold",
        )
        self.assert_true(
            "control-threshold-off-queue",
            summary.get("control_threshold_off_queue", -1) >= 512,
        )
        self.assert_equal(
            "control-threshold-off-single-client",
            summary.get("control_threshold_off_attached_clients"),
            1,
        )
        self.assert_equal(
            "control-recovery-reason",
            summary.get("control_recovery_reason"),
            "queue_below_threshold",
        )
        self.assert_true(
            "control-recovery-queue",
            0 <= summary.get("control_recovery_queue", 512) < 512,
        )
        self.assert_equal(
            "control-recovery-single-client",
            summary.get("control_recovery_attached_clients"),
            1,
        )

    def run_pipe(self):
        trigger = self.evidence / "pipe.trigger"
        done = self.evidence / "pipe-producer.done"
        consumed = self.evidence / "pipe-consumed.txt"
        self.run_tmux(
            "pipe-session",
            b"new-session",
            b"-d",
            b"-s",
            b"pipe-load",
            b"/usr/bin/python3",
            b"/tmp/work/evidence/fixtures/producer.py",
            os.fsencode(trigger),
            os.fsencode(done),
            str(PIPE_BYTES).encode(),
        )
        self.reset_transient("pipe")
        pipe_command = (
            b"/usr/bin/python3 /tmp/work/evidence/fixtures/slow_consumer.py "
            b"/tmp/work/evidence/pipe-consumed.txt"
        )
        self.run_tmux("pipe-pane", b"pipe-pane", b"-O", b"-t", b"=pipe-load:", pipe_command)
        trigger.write_bytes(b"go\n")
        self.wait_for(
            "pipe-consumer-completion",
            lambda: (
                consumed.exists() and consumed.read_text(encoding="ascii").strip() == str(PIPE_BYTES),
                consumed.read_text(encoding="ascii").strip() if consumed.exists() else None,
            ),
            timeout=20.0,
        )
        summary = self.report_transient("pipe")
        self.assert_equal("pipe-enqueued", summary["pipe_enqueued"], PIPE_BYTES)
        self.assert_equal("pipe-consumed", summary["pipe_consumed"], PIPE_BYTES)
        self.assert_true("pipe-max-queue-positive", summary["pipe_max_queue"] > 0)
        self.assert_equal("pipe-current-queue-zero", summary["pipe_current_queue"], 0)
        self.assert_equal("pipe-before-free-queue-zero", summary["pipe_before_free_queue"], "0")
        self.assert_equal("pipe-maintenance-never-off", summary["pipe_maintenance_off"], 0)

    def shutdown(self):
        control = self.probe_connection("shutdown-control")
        try:
            snapshot = self.snapshot(control, "pre-shutdown")
            self.validate_pre_shutdown_snapshot(snapshot)
        finally:
            control.close()
        self.run_tmux("kill-server", b"kill-server")
        self.wait_for(
            "shutdown-after-record",
            lambda: (
                self.trace_path.exists()
                and "kind=shutdown phase=after" in self.trace_path.read_text(encoding="utf-8"),
                self.trace_path.stat().st_size if self.trace_path.exists() else 0,
            ),
        )
        shutdown_lines = [
            self.parse_fields(line)
            for line in self.trace_path.read_text(encoding="utf-8").splitlines()
            if "kind=shutdown" in line
        ]
        self.read_shutdown_sequence("shutdown", shutdown_lines)
        # Kept whole, counts and diagnostics alike, so a consumer compares the
        # report against the raw trace rather than against a projection of it.
        self.shutdown_records = [
            {
                "phase": record["phase"],
                "counts": {key: int(record[key]) for key in COUNT_KEYS},
                **{key: record[key] for key in DIAGNOSTIC_KEYS},
            }
            for record in shutdown_lines
        ]
        self.assert_true(
            "owned-server-terminal-cleanup",
            self.finish_owned_server(send_kill=False),
        )

    def validate_pre_shutdown_snapshot(self, snapshot):
        self.assert_true(
            "lifecycle-baseline-recorded",
            self.lifecycle_baseline is not None,
        )
        self.assert_equal(
            "pre-shutdown-full-snapshot-equals-lifecycle-baseline",
            snapshot,
            self.lifecycle_baseline,
        )

    @staticmethod
    def process_start_identity(pid):
        try:
            stat = Path(f"/proc/{pid}/stat").read_bytes()
        except FileNotFoundError:
            return None
        _, separator, suffix = stat.rpartition(b") ")
        if not separator:
            raise CheckFailure(f"malformed /proc/{pid}/stat")
        fields = suffix.split()
        if len(fields) <= 19:
            raise CheckFailure(f"short /proc/{pid}/stat")
        return fields[19].decode("ascii")

    def capture_server_identity(self):
        raw_pid = self.run_tmux("server-pid", b"display-message", b"-p", b"#{pid}").strip()
        try:
            server_pid = int(raw_pid)
        except ValueError:
            self.fail(f"invalid server pid: {raw_pid!r}")
        start_identity = self.process_start_identity(server_pid)
        self.assert_true("server-start-identity-readable", start_identity is not None)
        self.server_pid = server_pid
        self.server_start_identity = start_identity
        self.trace("server-owned", pid=server_pid, start_identity=start_identity)

    def owned_server_identity_state(self):
        if self.server_pid is None or self.server_start_identity is None:
            return "unverified"
        try:
            current = self.process_start_identity(self.server_pid)
        except (CheckFailure, OSError) as error:
            self.trace("server-identity-error", error=repr(error))
            return "unverified"
        if current is None:
            return "gone"
        if current != self.server_start_identity:
            return "reused"
        return "alive"

    def wait_for_owned_server_exit(self, timeout=2.0):
        stop = time.monotonic() + timeout
        while time.monotonic() < stop:
            state = self.owned_server_identity_state()
            if state in {"gone", "reused"}:
                self.trace("server-exited", pid=self.server_pid, identity_state=state)
                return True
            time.sleep(0.02)
        self.trace(
            "server-exit-unproved",
            pid=self.server_pid,
            identity_state=self.owned_server_identity_state(),
        )
        return False

    def remove_owned_socket_artifacts(self):
        cleanup_ok = True
        for path in (self.socket, self.socket + b".lock"):
            try:
                if os.path.lexists(path):
                    os.unlink(path)
                    self.trace("owned-socket-removed", path=os.fsdecode(path))
            except OSError as error:
                cleanup_ok = False
                self.trace("owned-socket-remove-error", path=os.fsdecode(path), error=repr(error))
            if os.path.lexists(path):
                cleanup_ok = False
        return cleanup_ok

    def finish_owned_server(self, *, send_kill):
        if not self.server_owned:
            return True
        if send_kill and os.path.lexists(self.socket):
            try:
                result = subprocess.run(
                    self.tmux_argv(b"kill-server"),
                    stdin=subprocess.DEVNULL,
                    capture_output=True,
                    env=self.child_environment(),
                    timeout=2.0,
                    check=False,
                )
                self.trace("cleanup-server-command", status=result.returncode)
            except (OSError, subprocess.SubprocessError) as error:
                self.trace("cleanup-server-command-error", error=repr(error))
        if not self.wait_for_owned_server_exit():
            return False
        if not self.remove_owned_socket_artifacts():
            return False
        self.server_owned = False
        return True

    # -- provenance ---------------------------------------------------------

    def read_provenance(self):
        """Bind this run to a build that was actually watched happening.

        Without a build manifest the probe still runs; it just records no
        identity, and a consumer that needs one has nothing to accept. With
        one, the manifest is re-hashed against the tree and against its own
        frozen artifacts, and the binary about to be exercised has to be the
        artifact that build produced.
        """
        if self.provenance.build is None:
            self.trace("provenance-absent")
            return
        raw = self.provenance.build.read_bytes()
        build = json.loads(raw)
        build_manifest.read_manifest(
            self, build, label="build", source_root=self.provenance.source_root
        )
        self.assert_true(
            "build-states-the-probe-cfg", PROBE_CFG in build["cfg"], repr(build["cfg"])
        )
        probe = build["executables"].get(PROBE_ARTIFACT) or {}
        self.assert_equal(
            "build-probe-artifact-is-the-binary-under-test",
            probe.get("sha256"),
            self.binary_sha256,
        )
        self.identity = {
            "source": build["source"],
            "profile": PROBE_ARTIFACT,
            "cargo_profile": build["profile"],
            "cfg": build["cfg"],
            "toolchain": build["toolchain"],
            "rustflags": build["rustflags"],
            "artifact_sha256": self.binary_sha256,
        }
        self.source_manifest = {
            "path": str(self.provenance.build),
            "sha256": build_manifest.sha256_bytes(raw),
            "sources_sha256": build["sources_sha256"],
            "files": build["sources"],
        }
        self.read_proof_reference(build)

    def read_proof_reference(self, build):
        """Record which proof manifest this report stands beside.

        The proofs themselves are re-executed and re-read by the acceptance
        consumer, not here. What this run is in a position to decide is that
        the proofs were collected from the same tree it was built from, and
        that they are not a fixture.
        """
        if self.provenance.proofs is None:
            self.trace("proofs-absent")
            return
        raw = self.provenance.proofs.read_bytes()
        document = json.loads(raw)
        self.assert_equal("proofs-schema", document.get("schema"), PROOF_MANIFEST_SCHEMA)
        self.assert_equal("proofs-are-not-a-fixture", document.get("fixture"), False)
        self.assert_equal(
            "proofs-share-this-source-identity",
            (document.get("build") or {}).get("sources_sha256"),
            build["sources_sha256"],
        )
        self.proofs = {
            "path": str(self.provenance.proofs),
            "sha256": build_manifest.sha256_bytes(raw),
        }

    def artifact_receipts(self):
        """Path and checksum for every file this report rests on.

        Run-local files are named relative to this evidence directory so a
        host consumer can join them to the report's parent. The sandbox
        absolute is not a host path and is not rewritten into one.
        """
        receipts = {}
        candidates = [("binary", self.binary_path)]
        candidates += [(name, self.evidence / relative) for name, relative in ARTIFACT_RECEIPTS]
        for name, path in candidates:
            if path.is_file():
                receipts[name] = {
                    "path": path.relative_to(self.evidence, walk_up=True).as_posix(),
                    "sha256": build_manifest.sha256_file(path),
                }
        return receipts

    def run(self):
        self.read_provenance()
        self.write_fixtures()
        self.server_owned = True
        self.run_tmux(
            "new-probe-session",
            b"new-session",
            b"-d",
            b"-s",
            b"probe",
            b"/bin/sleep",
            b"120",
            allow_start=True,
        )
        self.capture_server_identity()
        self.run_lifecycle()
        self.run_control()
        self.run_pipe()
        self.shutdown()
        self.trace("run-complete")

    def cleanup(self):
        return self.finish_owned_server(send_kill=True)

    def write_report(self, status, cleanup_ok, exit_status):
        report = {
            "schema": REPORT_SCHEMA,
            "binary_sha256": self.binary_sha256,
            # The probe scenario's own result. The resource acceptance verdict
            # is a later, wider decision and is deliberately not named here.
            "status": status,
            "cleanup_ok": cleanup_ok,
            "driver_exit_status": exit_status,
            "identity": self.identity,
            "source_manifest": self.source_manifest,
            "artifacts": self.artifact_receipts(),
            "proofs": self.proofs,
            "shutdown": self.shutdown_records,
            "server_identity": {
                "pid": self.server_pid,
                "start_time_ticks": self.server_start_identity,
            },
            "control_target": self.control_target,
            "first_failure": self.first_failure,
            "assertions": self.assertions,
            "snapshots": self.snapshots,
            "summaries": self.summaries,
            "elapsed_seconds": round(time.monotonic() - self.started, 6),
        }
        (self.evidence / "report.json").write_text(
            json.dumps(report, indent=2, sort_keys=True) + "\n",
            encoding="utf-8",
        )


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", required=True, type=Path)
    parser.add_argument("--socket", required=True, type=Path)
    parser.add_argument("--evidence", required=True, type=Path)
    # Optional for a standalone diagnostic, required for anything that will be
    # read as acceptance evidence.
    parser.add_argument("--build-manifest", type=Path)
    parser.add_argument("--proof-manifest", type=Path)
    parser.add_argument("--source-root", type=Path)
    args = parser.parse_args()
    check = ResourceCheck(
        args.binary,
        args.socket,
        args.evidence,
        provenance=Provenance(args.build_manifest, args.proof_manifest, args.source_root),
    )
    status = "FAIL"
    exit_code = 1
    try:
        check.run()
        status = "PASS"
        exit_code = 0
    except Exception as error:  # noqa: BLE001 - retain unexpected failures in the diagnostic report.
        if check.first_failure is None:
            check.first_failure = str(error)
        traceback.print_exc()
    cleanup_ok = check.cleanup()
    if not cleanup_ok:
        status = "FAIL"
        exit_code = 1
    check.write_report(status, cleanup_ok, exit_code)
    return exit_code


if __name__ == "__main__":
    raise SystemExit(main())
