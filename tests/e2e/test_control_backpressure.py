"""Deterministic regression checks for the control-backpressure harness."""

import importlib.util
import json
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest import mock


HARNESS_PATH = Path(__file__).with_name("check-control-backpressure.py")
HARNESS_SPEC = importlib.util.spec_from_file_location("control_backpressure_harness", HARNESS_PATH)
if HARNESS_SPEC is None or HARNESS_SPEC.loader is None:
    raise RuntimeError(f"cannot load backpressure harness: {HARNESS_PATH}")
HARNESS = importlib.util.module_from_spec(HARNESS_SPEC)
HARNESS_SPEC.loader.exec_module(HARNESS)
UNIT_TMP_ROOT = Path(__file__).parents[2] / "_ref" / "tmp"


class FakeClock:
    def __init__(self, now: float):
        self.now = now
        self.sleeps = []

    def monotonic(self):
        return self.now

    def sleep(self, seconds: float):
        self.sleeps.append(seconds)
        self.now += seconds


class AliveProcess:
    pid = 999999999
    returncode = None

    def poll(self):
        return None


class ControlBackpressureHarnessTests(unittest.TestCase):
    def run_main_with_transcript(self, transcript: bytes):
        def run_with_transcript(check):
            check.control_output.extend(transcript)

        with tempfile.TemporaryDirectory(prefix="control-backpressure-unit-", dir=UNIT_TMP_ROOT) as raw_root:
            root = Path(raw_root)
            evidence = root / "evidence"
            args = SimpleNamespace(
                binary=Path("/bin/true"),
                socket=root / "private-socket",
                evidence=evidence,
                failure_control=None,
            )
            with mock.patch.object(HARNESS, "parse_args", return_value=args), mock.patch.object(
                HARNESS.ControlBackpressureCheck, "run", run_with_transcript
            ), mock.patch.object(HARNESS.ControlBackpressureCheck, "cleanup", return_value=True):
                status = HARNESS.main()
            report = json.loads((evidence / "result.json").read_text(encoding="utf-8"))
        return status, report

    def test_saturation_hold_starts_when_hold_is_confirmed_not_when_flood_started(self):
        check = object.__new__(HARNESS.ControlBackpressureCheck)
        check.deadline = 100.0
        check.flood_started = 0.0
        check.started = 0.0
        check.control_observation = {"pipe_capacity_bytes": HARNESS.PIPE_CAPACITY_BYTES}
        check.saturation = {}
        check.assertions = []
        check.first_failure = None
        check.trace = lambda *_args, **_kwargs: None
        check.unread_control_bytes = lambda: HARNESS.PIPE_CAPACITY_BYTES
        clock = FakeClock(now=2.0)

        with mock.patch.object(HARNESS.time, "monotonic", clock.monotonic), mock.patch.object(
            HARNESS.time, "sleep", clock.sleep
        ):
            check.hold_saturated_reader(AliveProcess())

        self.assertGreaterEqual(
            sum(clock.sleeps),
            HARNESS.STALL_HOLD_SECONDS,
            "a delayed setup must still execute the full confirmed-saturation hold",
        )
        self.assertGreaterEqual(check.saturation["hold_seconds"], HARNESS.STALL_HOLD_SECONDS)
        self.assertLess(check.saturation["hold_seconds"], HARNESS.STALL_HOLD_SECONDS + 0.03)
        self.assertEqual(check.saturation["hold_origin"], "hold-entry-after-confirmed-saturation")

    def test_main_fails_result_and_exit_when_final_transcript_is_malformed(self):
        malformed = b"%begin 10 20 0\nreply\n%end 10 21 0\n"
        status, report = self.run_main_with_transcript(malformed)

        self.assertEqual(status, 1, "malformed final protocol must make the harness process fail")
        self.assertEqual(report["outcome"], "failed")
        self.assertIn("mismatched control guard", report["error"])
        self.assertIn("mismatched control guard", report["protocol"]["validation_error"])

    def test_main_fails_result_and_exit_when_final_frame_is_incomplete(self):
        incomplete = b"%begin 10 20 0\nreply\n"
        status, report = self.run_main_with_transcript(incomplete)

        self.assertEqual(status, 1, "unterminated final protocol must make the harness process fail")
        self.assertEqual(report["outcome"], "failed")
        self.assertIn("unterminated control guard", report["error"])
        self.assertIn("unterminated control guard", report["protocol"]["validation_error"])

    def test_drain_until_does_not_accept_payload_before_matching_end_frame(self):
        guard = b"10 20 0"
        chunks = [
            b"%begin " + guard + b"\n" + HARNESS.CONTROL_REPLY + b"\n",
            b"%end " + guard + b"\n",
        ]
        check = object.__new__(HARNESS.ControlBackpressureCheck)
        check.deadline = 10.0
        check.started = 0.0
        check.control_output = bytearray()
        check.first_failure = None
        check.trace = lambda *_args, **_kwargs: None
        check.control = (AliveProcess(), None, None)
        clock = FakeClock(now=0.0)

        def read_control_once():
            if not chunks:
                return None
            chunk = chunks.pop(0)
            check.control_output.extend(chunk)
            return chunk

        check.read_control_once = read_control_once
        with mock.patch.object(HARNESS.time, "monotonic", clock.monotonic), mock.patch.object(
            HARNESS.time, "sleep", clock.sleep
        ):
            transcript = check.drain_until(
                "fragmented same-client reply",
                lambda data: HARNESS.CONTROL_REPLY + b"\n" in data,
            )

        self.assertIn(
            b"%end " + guard + b"\n",
            transcript,
            "payload visibility must not complete a command before its matching %end frame",
        )

    def test_explicit_pause_control_fails_shared_automatic_pause_validation(self):
        check = object.__new__(HARNESS.ControlBackpressureCheck)
        check.failure_control = "explicit-pause"
        check.control_input = bytearray()
        check.control_output = bytearray(b"%pause %0\n")
        check.assertions = []
        check.first_failure = None
        check.trace = lambda *_args, **_kwargs: None
        check.send_control = lambda _label, line: check.control_input.extend(line + b"\n")
        check.drain_until = lambda *_args, **_kwargs: bytes(check.control_output)

        with self.assertRaisesRegex(HARNESS.HARNESS.CheckFailure, "explicit-pause-command-absent"):
            check.run_failure_control("%0")

    def test_unsaturated_control_fails_shared_saturation_validation(self):
        check = object.__new__(HARNESS.ControlBackpressureCheck)
        check.failure_control = "unsaturated-output"
        check.control_observation = {"pipe_capacity_bytes": HARNESS.PIPE_CAPACITY_BYTES}
        check.control = (AliveProcess(), None, None)
        check.flood_started = None
        check.started = 0.0
        check.saturation = {}
        check.assertions = []
        check.first_failure = None
        check.trace = lambda *_args, **_kwargs: None
        check.unread_control_bytes = lambda: 0

        with self.assertRaisesRegex(HARNESS.HARNESS.CheckFailure, "slow-reader-stdout-pipe-full"):
            check.run_failure_control("%0")


if __name__ == "__main__":
    unittest.main()
