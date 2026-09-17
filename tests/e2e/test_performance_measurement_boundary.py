import importlib.util
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest import mock

ROOT = Path(__file__).resolve().parents[2]
PTY_PATH = ROOT / "tests/e2e/check-pty.py"
BASELINE_PATH = ROOT / "_ref/progress/tokio-migration/script/performance_baseline.py"
WORKLOAD_PATH = ROOT / "_ref/progress/tokio-migration/script/pane_workload.py"
WORKLOAD_READY_MARKER = b"SOMA_WORKLOAD_READY"


def load_module(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


PTY = load_module("performance_boundary_check_pty", PTY_PATH)
BASELINE = load_module("performance_boundary_baseline", BASELINE_PATH)


class FakeClock:
    def __init__(self):
        self.nanoseconds = 0

    def advance_ms(self, milliseconds):
        self.nanoseconds += int(milliseconds * 1_000_000)

    def monotonic(self):
        return self.nanoseconds / 1_000_000_000

    def monotonic_ns(self):
        return self.nanoseconds

    def utc_now(self):
        return f"fake-{self.nanoseconds}"


class FakeProcess:
    def __init__(self, clock, completion_delay_ms):
        self.clock = clock
        self.completion_delay_ms = completion_delay_ms
        self.returncode = 0

    def communicate(self, timeout):
        self.clock.advance_ms(self.completion_delay_ms)
        return b"responsive\n", b""

    def kill(self):
        self.returncode = -9


class DelayedPersistence:
    def __init__(self, clock, delay_ms=0, fail_names=()):
        self.clock = clock
        self.delay_ms = delay_ms
        self.fail_names = set(fail_names)
        self.attempted = []

    def __call__(self, path, data, append):
        self.attempted.append(path.name)
        self.clock.advance_ms(self.delay_ms)
        if path.name in self.fail_names:
            raise OSError(f"synthetic write failure: {path.name}")
        path.parent.mkdir(parents=True, exist_ok=True)
        with path.open("ab" if append else "wb") as output:
            output.write(data)


class PerformanceMeasurementBoundaryTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(dir=ROOT / "_ref/tmp")
        self.root = Path(self.temp.name)

    def tearDown(self):
        self.temp.cleanup()

    def make_check(self, clock, persistence, buffer_limit=1024 * 1024):
        evidence = self.root / f"evidence-{len(list(self.root.iterdir()))}"
        evidence.mkdir()
        return PTY.Check(
            "/synthetic/tmux",
            self.root / "tmux.sock",
            evidence,
            evidence_buffer_limit=buffer_limit,
            persistence=persistence,
            clock=clock,
        )

    def timed_command(self, sink_delay_ms, completion_delay_ms):
        clock = FakeClock()
        persistence = DelayedPersistence(clock, sink_delay_ms)
        check = self.make_check(clock, persistence)
        process = FakeProcess(clock, completion_delay_ms)
        with (
            mock.patch.object(PTY.subprocess, "Popen", return_value=process),
            check.deferred_evidence(),
        ):
            elapsed, output = BASELINE.duration_ms(
                lambda: check.run_tmux("ping", "display-message", "-p", "ok"),
                clock=clock,
            )
            self.assertEqual(output, b"responsive\n")
        return elapsed, clock, persistence, check

    def test_sink_delay_does_not_inflate_command_latency(self):
        elapsed, clock, persistence, check = self.timed_command(250, 7)

        self.assertEqual(elapsed, 7)
        self.assertGreaterEqual(clock.monotonic_ns(), 750_000_000)
        self.assertEqual(len(persistence.attempted), 3)
        self.assertTrue((check.evidence / "commands.jsonl").is_file())

    def test_default_evidence_mode_is_synchronous(self):
        clock = FakeClock()
        persistence = DelayedPersistence(clock, 11)
        check = self.make_check(clock, persistence)

        check.sink.write_bytes("immediate.raw", b"evidence")

        self.assertEqual(clock.monotonic_ns(), 11_000_000)
        self.assertEqual((check.evidence / "immediate.raw").read_bytes(), b"evidence")

    def test_real_command_completion_delay_inflates_command_latency(self):
        fast, *_ = self.timed_command(0, 7)
        slow, *_ = self.timed_command(0, 31)

        self.assertEqual(fast, 7)
        self.assertEqual(slow, 31)

    def test_real_pty_marker_delay_inflates_input_latency_not_sink_delay(self):
        clock = FakeClock()
        persistence = DelayedPersistence(clock, 200)
        check = self.make_check(clock, persistence)
        client = type("Client", (), {})()
        client.check = check
        client.label = "latency"
        client.master_fd = 1
        client.transcript_bytes = 0
        client.transcript = check.evidence_writer("pty-latency.raw")
        clock.nanoseconds = 0

        reads = iter((b"noise", b"ACK:token"))

        def fake_select(*_args):
            clock.advance_ms(13)
            return ([1], [], [])

        with (
            check.deferred_evidence(),
            mock.patch.object(BASELINE.select, "select", side_effect=fake_select),
            mock.patch.object(BASELINE.os, "read", side_effect=lambda *_: next(reads)),
        ):
            observed_ns = BASELINE.read_client_until(
                client, b"ACK:token", 1.0, clock=clock
            )

        self.assertEqual(observed_ns, 26_000_000)
        self.assertEqual(clock.monotonic_ns(), 426_000_000)
        self.assertEqual((check.evidence / "pty-latency.raw").read_bytes(), b"noiseACK:token")

    def test_interactive_workload_emits_ready_before_ack(self):
        completed = subprocess.run(
            [
                sys.executable,
                str(WORKLOAD_PATH),
                "interactive",
                "--duration-seconds",
                "0",
                "--chunk-bytes",
                "64",
                "--interval-seconds",
                "0.005",
            ],
            input=b"fixture-token\n",
            capture_output=True,
            timeout=3,
            check=False,
        )

        self.assertEqual(completed.returncode, 0, completed.stderr)
        self.assertLess(
            completed.stdout.index(WORKLOAD_READY_MARKER),
            completed.stdout.index(b"ACK:fixture-token\n"),
        )

    def test_latency_waits_for_workload_ready_before_timed_input(self):
        events = []

        class CommandOutput(bytes):
            completed_monotonic_ns = 1_000_000

        class Client:
            def wait_raw(self):
                events.append("wait-raw")

            def write(self, _data, _stage):
                events.append("timed-input")

            def set_winsize(self, _rows, _columns):
                pass

            def send_signal(self, _signal):
                pass

        client = Client()
        check = SimpleNamespace(
            socket=Path("/synthetic/tmux.sock"),
            spawn_attached=lambda *_args: client,
            wait_attached=lambda *_args: events.append("attached"),
            deferred_evidence=lambda: mock.MagicMock(
                __enter__=lambda _self: None,
                __exit__=lambda _self, *_args: False,
            ),
        )

        def tmux(_label, *args, **_kwargs):
            if args[0] == "display-message":
                return CommandOutput(b"97x31\n")
            return CommandOutput()

        sample = SimpleNamespace(
            binary=Path("/synthetic/tmux"),
            index=1,
            check=check,
            create_session=lambda _command: None,
            tmux=tmux,
        )

        def observe(_client, marker, _timeout, clock=None):
            del clock
            events.append(("observed", marker))
            return 1_000_000

        with (
            mock.patch.object(BASELINE, "OPERATION_COUNT", 1),
            mock.patch.object(BASELINE, "read_client_until", side_effect=observe),
            mock.patch.object(BASELINE, "wait_option", return_value=1_000_000),
        ):
            BASELINE.latency_measurement(sample)

        ready = ("observed", WORKLOAD_READY_MARKER)
        self.assertIn(ready, events)
        self.assertLess(events.index("wait-raw"), events.index(ready))
        self.assertLess(events.index(ready), events.index("timed-input"))

    def test_buffer_limit_flushes_current_evidence_then_fails_visibly(self):
        clock = FakeClock()
        persistence = DelayedPersistence(clock)
        check = self.make_check(clock, persistence, buffer_limit=64)

        with (
            self.assertRaisesRegex(PTY.CheckFailure, "evidence buffer limit"),
            check.deferred_evidence(),
        ):
            check.sink.write_bytes("too-large.raw", b"x" * 65)

        self.assertEqual((check.evidence / "too-large.raw").read_bytes(), b"x" * 65)

    def test_body_error_still_flushes_all_buffered_evidence(self):
        clock = FakeClock()
        persistence = DelayedPersistence(clock)
        check = self.make_check(clock, persistence)

        with (
            self.assertRaisesRegex(RuntimeError, "synthetic measurement failure"),
            check.deferred_evidence(),
        ):
            check.sink.write_bytes("first.raw", b"first")
            check.sink.write_bytes("second.raw", b"second")
            raise RuntimeError("synthetic measurement failure")

        self.assertEqual((check.evidence / "first.raw").read_bytes(), b"first")
        self.assertEqual((check.evidence / "second.raw").read_bytes(), b"second")

    def test_flush_attempts_all_writes_and_reports_failures(self):
        clock = FakeClock()
        persistence = DelayedPersistence(clock, fail_names={"first.raw"})
        check = self.make_check(clock, persistence)

        with (
            self.assertRaisesRegex(PTY.CheckFailure, "first.raw"),
            check.deferred_evidence(),
        ):
            check.sink.write_bytes("first.raw", b"first")
            check.sink.write_bytes("second.raw", b"second")

        self.assertEqual(persistence.attempted, ["first.raw", "second.raw"])
        self.assertEqual((check.evidence / "second.raw").read_bytes(), b"second")

    def test_timing_boundary_revision_is_recorded(self):
        self.assertEqual(
            BASELINE.POLICY["timing_boundary_revision"],
            BASELINE.TIMING_BOUNDARY_REVISION,
        )

    def test_throughput_cpu_snapshot_precedes_persistence(self):
        clock = FakeClock()
        persistence = DelayedPersistence(clock, 250)
        check = self.make_check(clock, persistence)
        sample = SimpleNamespace(
            path=check.evidence, check=check,
            create_session=mock.Mock(), add_windows=mock.Mock(), tmux=mock.Mock(),
            server_pid=lambda: 123,
        )

        def completed(*_args):
            clock.advance_ms(7)
            check.sink.write_bytes("poll-output", b"1\n")
            return True, clock.monotonic_ns()

        def snapshot(_pid):
            return {"cpu_seconds": clock.monotonic(), "rss_kb": 100, "vm_hwm_kb": 100}

        with (
            mock.patch.object(BASELINE.time, "monotonic", side_effect=clock.monotonic),
            mock.patch.object(BASELINE.time, "monotonic_ns", side_effect=clock.monotonic_ns),
            mock.patch.object(BASELINE, "pane_emit_command", return_value="producer"),
            mock.patch.object(BASELINE, "panes_dead_observation", side_effect=completed),
            mock.patch.object(BASELINE, "process_snapshot", side_effect=snapshot),
            mock.patch.object(BASELINE, "host_snapshot", return_value={}),
            mock.patch.object(BASELINE, "host_busy_percent", return_value=0),
        ):
            result = BASELINE.throughput_measurement(sample, 1)
        self.assertAlmostEqual(result["duration_seconds"], 0.007)
        self.assertAlmostEqual(result["server_cpu_seconds"], 0.007)
        self.assertEqual(clock.monotonic_ns(), 257_000_000)


if __name__ == "__main__":
    unittest.main()
