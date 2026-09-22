"""Deterministic regression checks for control-disconnect cleanup."""

import importlib.util
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest import mock

ROOT = Path(__file__).resolve().parents[2]
HARNESS_PATH = Path(__file__).with_name("check-control-disconnect.py")
HARNESS_SPEC = importlib.util.spec_from_file_location("control_disconnect_harness", HARNESS_PATH)
if HARNESS_SPEC is None or HARNESS_SPEC.loader is None:
    raise RuntimeError(f"cannot load control disconnect harness: {HARNESS_PATH}")
HARNESS = importlib.util.module_from_spec(HARNESS_SPEC)
HARNESS_SPEC.loader.exec_module(HARNESS)


class FakeClock:
    def __init__(self):
        self.now = 0.0
        self.sleeps = []

    def monotonic(self):
        return self.now

    def sleep(self, seconds):
        self.sleeps.append(seconds)
        self.now += seconds


class ControlDisconnectHarnessTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix="control-disconnect-unit-", dir=ROOT / "_ref/tmp")
        self.root = Path(self.temp.name)
        self.evidence = self.root / "evidence"
        self.evidence.mkdir()
        self.socket = self.root / "control.sock"
        self.socket.write_bytes(b"")
        self.check = HARNESS.ControlDisconnectCheck(Path("/bin/true"), self.socket, self.evidence)
        self.check.server_owned = True
        self.check.server_pid = 5
        self.check.pane_pid = 6

    def tearDown(self):
        self.temp.cleanup()

    def run_cleanup(self, process_exists):
        clock = FakeClock()
        real_exists = HARNESS.Path.exists

        def fake_exists(path):
            if str(path).startswith("/proc/"):
                return process_exists(int(path.name), clock.now)
            return real_exists(path)

        result = SimpleNamespace(returncode=0, stdout=b"", stderr=b"")
        with (
            mock.patch.object(HARNESS.subprocess, "run", return_value=result),
            mock.patch.object(HARNESS.Path, "exists", fake_exists),
            mock.patch.object(HARNESS.time, "monotonic", clock.monotonic),
            mock.patch.object(HARNESS.time, "sleep", clock.sleep),
        ):
            cleanup_ok = self.check.cleanup_server()
        return cleanup_ok, clock

    def test_cleanup_waits_for_pane_after_server_has_already_exited(self):
        def process_exists(pid, now):
            if pid == self.check.server_pid:
                return False
            return now < 0.04

        cleanup_ok, clock = self.run_cleanup(process_exists)

        self.assertTrue(cleanup_ok)
        self.assertGreaterEqual(clock.now, 0.04)
        self.assertLessEqual(clock.now, 2.0)

    def test_cleanup_reports_pane_that_outlives_shared_budget(self):
        cleanup_ok, clock = self.run_cleanup(lambda pid, _now: pid == self.check.pane_pid)

        self.assertFalse(cleanup_ok)
        self.assertGreaterEqual(clock.now, 2.0)
        actions = (self.evidence / "actions.jsonl").read_text(encoding="utf-8")
        self.assertIn('"phase": "cleanup-process-survived"', actions)
        self.assertIn('"role": "pane"', actions)


if __name__ == "__main__":
    unittest.main()
