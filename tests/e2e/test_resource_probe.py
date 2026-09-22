import importlib.util
import io
import json
import os
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parents[2]
DRIVER = ROOT / "tests/e2e/check-resource-probe.py"
SPEC = importlib.util.spec_from_file_location("check_resource_probe", DRIVER)
PROBE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(PROBE)


class FakeProcess:
    def __init__(self, *, returncode=0, wait_effects=(), stdin=None):
        self.pid = 4200
        self.returncode = None
        self.final_returncode = returncode
        self.wait_effects = list(wait_effects)
        self.stdin = stdin if stdin is not None else io.BytesIO()
        self.stdout = io.BytesIO(b"remaining control output\n")
        self.killed = False
        self.wait_calls = 0

    def poll(self):
        return self.returncode

    def wait(self, timeout):
        self.wait_calls += 1
        if self.wait_effects:
            effect = self.wait_effects.pop(0)
            if isinstance(effect, BaseException):
                raise effect
        self.returncode = -9 if self.killed else self.final_returncode
        return self.returncode

    def kill(self):
        self.killed = True


class BrokenPipeInput(io.BytesIO):
    def write(self, data):
        raise BrokenPipeError("synthetic broken pipe")


class ResourceProbeDriverTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(dir=ROOT / "_ref/tmp")
        self.root = Path(self.temp.name)
        self.binary = self.root / "tmux"
        self.binary.write_bytes(b"synthetic resource probe binary")
        self.evidence = self.root / "evidence"
        self.evidence.mkdir()
        self.check = PROBE.ResourceCheck(
            self.binary,
            self.root / "resource-probe.sock",
            self.evidence,
        )
        self.baseline = {
            "tasks_live": 3, "join_debt": 3, "roots": 4, "owned_fds": 4,
            "registrations": 4, "leases": 3,
            "msg_reserved": 0, "msg_queued": 0, "byte_held": 0,
            "payload_bytes": 0, "payload_storage": 0,
            "msg_capacity": 64, "msg_available": 64,
            "byte_capacity": 1048576, "byte_available": 1048576,
            "faults": 0,
        }

    def tearDown(self):
        self.temp.cleanup()

    def test_pre_shutdown_retained_payload_is_rejected(self):
        baseline = {key: 0 for key in PROBE.RESOURCE_KEYS}
        self.check.lifecycle_baseline = baseline
        leaked = dict(baseline, payload_bytes=1)

        with self.assertRaises(PROBE.CheckFailure):
            self.check.validate_pre_shutdown_snapshot(leaked)

    def test_quiescence_requires_three_consecutive_complete_baselines(self):
        self.check.lifecycle_baseline = self.baseline
        transient = dict(self.baseline, tasks_live=4, roots=5, owned_fds=5)
        samples = [transient, self.baseline, self.baseline, transient]
        samples += [self.baseline] * 4
        with (
            mock.patch.object(self.check, "snapshot", side_effect=samples) as snapshot,
            mock.patch.object(PROBE.time, "sleep"),
        ):
            result = self.check.wait_for_baseline(None, "lifecycle-after-panes")
        self.assertEqual(result, self.baseline)
        self.assertEqual(snapshot.call_count, 8)
        self.assertEqual(snapshot.call_args, mock.call(None, "lifecycle-after-panes"))

    def test_quiescence_rejects_persistent_differences_in_every_category(self):
        self.check.lifecycle_baseline = self.baseline
        leaks = {
            key: dict(self.baseline, **{key: self.baseline[key] + 1})
            for key in PROBE.RESOURCE_KEYS
        }
        leaks["first-failure"] = dict(self.baseline, tasks_live=4, roots=5, owned_fds=5)
        for label, leaked in leaks.items():
            with (
                self.subTest(category=label),
                mock.patch.object(self.check, "snapshot", return_value=leaked) as snapshot,
                mock.patch.object(PROBE.time, "sleep"),
            ):
                with self.assertRaises(PROBE.CheckFailure):
                    self.check.wait_for_baseline(None, "lifecycle-after-panes")
                self.assertEqual(snapshot.call_count, 120)

    def test_reset_uses_existing_pressure_client_without_another_attachment(self):
        process = FakeProcess()
        self.check.probe_connection = lambda _: self.fail("unexpected extra control client")
        read_fd, write_fd = os.pipe()
        try:
            os.write(write_fd, b"%soma-resource-probe-v1 kind=reset scenario=control target_pane=%7 target_client_pid=4200\n")
            self.check.reset_control_target(b"%7", process, read_fd)
            self.assertEqual(process.stdin.getvalue(), b"__soma-resource-probe-v1 reset control %7 4200\n")
            self.assertEqual(self.check.control_target, {"pane_id": "%7", "client_pid": 4200})
        finally:
            os.close(read_fd)
            os.close(write_fd)

    def test_control_summary_rejects_unrelated_client_and_non_threshold_off(self):
        summary = {
            "control_target_pane": "%7",
            "control_target_client_pid": 4100,
            "control_refill_8192": 1,
            "control_off_at_or_above_512": 1,
            "control_on_below_512_after_off": 1,
            "control_threshold_off_reason": "nooutput",
            "control_threshold_off_queue": 1024,
            "control_threshold_off_attached_clients": 1,
            "control_recovery_reason": "queue_below_threshold",
            "control_recovery_queue": 0,
            "control_recovery_attached_clients": 1,
        }

        with self.assertRaises(PROBE.CheckFailure):
            self.check.validate_control_summary(summary, "%7", 4200)
        summary["control_target_client_pid"] = 4200
        with self.assertRaises(PROBE.CheckFailure):
            self.check.validate_control_summary(summary, "%7", 4200)

    def make_connection(self, process, label="fake-control"):
        connection = PROBE.ControlConnection.__new__(PROBE.ControlConnection)
        connection.check = self.check
        connection.label = label
        connection.transcript = bytearray()
        connection.buffer = bytearray()
        connection.stderr_path = self.evidence / f"{label}.stderr"
        connection.stderr = connection.stderr_path.open("wb")
        connection.process = process
        return connection

    def test_control_close_rejects_nonzero_exit_after_recording_artifacts(self):
        process = FakeProcess(returncode=7)
        connection = self.make_connection(process)

        with self.assertRaises(PROBE.CheckFailure):
            connection.close()

        self.assertTrue((self.evidence / "fake-control.stdout").is_file())
        self.assertTrue(connection.stderr.closed)
        self.assertTrue(process.stdout.closed)

    def test_control_close_timeout_kill_is_cleanup_not_success(self):
        process = FakeProcess(
            wait_effects=(subprocess.TimeoutExpired("fake-control", 1.0), None)
        )
        connection = self.make_connection(process)

        with self.assertRaises(PROBE.CheckFailure):
            connection.close()

        self.assertTrue(process.killed)
        self.assertTrue(connection.stderr.closed)
        self.assertTrue(process.stdout.closed)

    def test_control_close_broken_pipe_still_cleans_every_stream(self):
        process = FakeProcess(stdin=BrokenPipeInput())
        connection = self.make_connection(process)

        with self.assertRaises(PROBE.CheckFailure):
            connection.close()

        self.assertTrue(process.stdin.closed)
        self.assertTrue(process.stdout.closed)
        self.assertTrue(connection.stderr.closed)
        self.assertTrue((self.evidence / "fake-control.stdout").is_file())

    def test_stalled_control_timeout_records_failure_after_forced_cleanup(self):
        process = FakeProcess(
            wait_effects=(subprocess.TimeoutExpired("stalled-control", 1.0), None)
        )

        errors = self.check.finish_control_process("stalled-control", process, 1.0)

        self.assertTrue(process.killed)
        self.assertTrue(any("timed out" in error for error in errors))
        self.assertTrue(any("exit -9" in error for error in errors))

    def test_cleanup_rejects_live_owned_server_when_socket_is_missing(self):
        self.check.server_owned = True
        self.check.server_pid = 123
        self.check.server_start_identity = "456"
        self.check.wait_for_owned_server_exit = lambda timeout=2.0: False

        self.assertFalse(self.check.cleanup())
        self.assertTrue(self.check.server_owned)

    def test_cleanup_removes_only_owned_stale_socket_before_releasing_ownership(self):
        socket = Path(os.fsdecode(self.check.socket))
        lock = Path(os.fsdecode(self.check.socket + b".lock"))
        socket.write_bytes(b"stale")
        lock.write_bytes(b"stale")
        unrelated = self.root / "developer.sock"
        unrelated.write_bytes(b"keep")
        self.check.server_owned = True
        self.check.server_pid = 123
        self.check.server_start_identity = "456"
        self.check.wait_for_owned_server_exit = lambda timeout=2.0: True

        self.assertTrue(self.check.cleanup())
        self.assertFalse(socket.exists())
        self.assertFalse(lock.exists())
        self.assertTrue(unrelated.exists())
        self.assertFalse(self.check.server_owned)

    def test_report_schema_binds_binary_and_driver_selected_identities(self):
        self.check.server_pid = 123
        self.check.server_start_identity = "456"
        self.check.control_target = {"pane_id": "%7", "client_pid": 4200}

        self.check.write_report("PASS", True)

        report = json.loads((self.evidence / "report.json").read_text(encoding="utf-8"))
        self.assertEqual(report["schema"], 5)
        self.assertEqual(report["binary_sha256"], PROBE.ResourceCheck.hash_file(self.binary))
        self.assertEqual(report["server_identity"], {"pid": 123, "start_time_ticks": "456"})
        self.assertEqual(report["control_target"], {"pane_id": "%7", "client_pid": 4200})


if __name__ == "__main__":
    unittest.main()
