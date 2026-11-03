#!/usr/bin/env python3
"""Deterministic controls for run-ab.py; no tmux server, bwrap or workload is started."""

import contextlib
import hashlib
import importlib.util
import io
import json
import os
import signal
import subprocess
import tempfile
import threading
import time
import unittest
from pathlib import Path
from unittest import mock

import workload

HERE = Path(__file__).resolve().parent
SPEC = importlib.util.spec_from_file_location("perf_run_ab", HERE / "run-ab.py")
RUNNER = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(RUNNER)


class FakeCapture:
    """Stands in for ChildController: writes the evidence workload.py would write."""

    def __init__(self, exit_after=None, latency_operations=workload.OPERATION_COUNT):
        self.exit_after = exit_after
        self.latency_operations = latency_operations
        self.calls = []

    def __enter__(self):
        return self

    def __exit__(self, *_):
        return None

    def run(self, argv, stdout_path, stderr_path, _timeout):
        self.calls.append(argv)
        stdout_path.write_bytes(b"fake stdout")
        stderr_path.write_bytes(b"fake stderr")
        if self.exit_after is not None and len(self.calls) >= self.exit_after:
            return self.receipt(argv, 17)

        def value(name):
            return argv[argv.index(name) + 1]

        evidence = stdout_path.parents[2] / "evidence"
        scene = value("--scene")
        if scene == "metadata":
            (evidence / "environment.json").write_text("{}\n", encoding="utf-8")
            return self.receipt(argv, 0)
        configuration = value("--configuration")
        index = int(value("--index"))
        warmup = "--warmup" in argv
        sample_dir = evidence / scene / (
            f"{configuration}-warmup" if warmup else f"{configuration}-record-{index:02d}"
        )
        sample_dir.mkdir(parents=True)
        if scene == "throughput":
            metrics = {
                "bytes": workload.THROUGHPUT_TOTAL_BYTES,
                "duration_seconds": 1.0,
                "bytes_per_second": workload.THROUGHPUT_TOTAL_BYTES,
                "server_cpu_seconds": 0.1,
                "peak_server_rss_kb": 100,
                "kernel_peak_server_rss_kb": 120,
            }
        elif scene == "latency":
            operations = [float(number) for number in range(self.latency_operations)]
            metrics = {name: operations for name in RUNNER.LATENCY_OPERATIONS}
        else:
            metrics = {"other_client_latency_ms": [float(number) for number in range(workload.OPERATION_COUNT)]}
        record = {
            "scene": scene,
            "configuration": configuration,
            "index": index,
            "warmup": warmup,
            "outcome": "passed",
            "metrics": metrics,
            "timing_identity": {"elapsed_monotonic_ns": 1},
            "dispatch": {
                "variant": value("--variant"),
                "pair_index": int(value("--pair-index")),
                "pair_position": int(value("--pair-position")),
                "pair_first_variant": value("--pair-first-variant"),
                "schedule_ordinal": int(value("--schedule-ordinal")),
            },
        }
        (sample_dir / "sample.json").write_text(json.dumps(record) + "\n", encoding="utf-8")
        return self.receipt(argv, 0)

    @staticmethod
    def receipt(argv, status):
        return {
            "argv": argv,
            "real_exit_status": status,
            "timed_out": False,
            "interrupted_signal": None,
            "error": None,
            "cleanup": {"attempted": False, "term_kill_bound_seconds": 4.0, "error": None},
        }


def preflight_pass(output):
    RUNNER.write_json(output / "preflight.json", {"conflicts": [], "passed": True})


class RunAbTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory(prefix="perf-run-ab-test-")
        self.fixture = Path(self.temporary.name)
        self.binaries = {}
        for side in ("A", "B"):
            binary = self.fixture / f"tmux-{side}"
            binary.write_bytes(f"binary-{side}".encode())
            binary.chmod(0o755)
            self.binaries[side] = binary

    def tearDown(self):
        self.temporary.cleanup()

    def argv(self, name="output", configuration_set="latency", *extra):
        return [
            "--a", str(self.binaries["A"]), "--a-label", "old",
            "--b", str(self.binaries["B"]), "--b-label", "c-tmux",
            "--b-ld-library-path", "/fixture/ncurses:/fixture/libevent",
            "--set", configuration_set,
            "--output", str(self.fixture / name),
            *extra,
        ]  # fmt: skip

    def run_main(self, capture, argv, gate=preflight_pass, snapshot=(), conflicts=()):
        sandbox = mock.patch.object(RUNNER, "build_sandbox_argv", return_value=[])
        with (
            mock.patch.object(RUNNER, "ChildController", return_value=capture),
            sandbox as sandbox_mock,
            mock.patch.object(RUNNER, "preflight", side_effect=gate),
            mock.patch.object(RUNNER, "process_snapshot", return_value=list(snapshot)),
            mock.patch.object(RUNNER, "conflicting_processes", return_value=list(conflicts)),
            contextlib.redirect_stderr(io.StringIO()) as stderr,
        ):
            status = RUNNER.main(argv)
        self.sandbox_calls = sandbox_mock.call_args_list
        self.stderr = stderr.getvalue()
        return status

    def run_json(self, name="output"):
        return json.loads((self.fixture / name / "run.json").read_text(encoding="utf-8"))

    # Argument validation.

    def test_arguments_default_and_validate(self):
        args = RUNNER.parse_args(["--a", "a", "--b", "b", "--set", "throughput", "--output", "o"])
        self.assertEqual((args.records, args.a_label, args.b_label), (workload.SAMPLE_COUNT, "A", "B"))
        self.assertEqual((args.a_ld_library_path, args.b_ld_library_path), ("", ""))
        invalid = (
            ["--b", "b", "--set", "latency", "--output", "o"],
            ["--a", "a", "--set", "latency", "--output", "o"],
            ["--a", "a", "--b", "b", "--output", "o"],
            ["--a", "a", "--b", "b", "--set", "idle", "--output", "o"],
            ["--a", "a", "--b", "b", "--set", "latency"],
            ["--a", "a", "--b", "b", "--set", "latency", "--output", "o", "--records", "0"],
            ["--a", "a", "--b", "b", "--set", "latency", "--output", "o", "--records", str(workload.SAMPLE_COUNT + 1)],
        )
        for argv in invalid:
            with self.subTest(argv=argv), contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
                RUNNER.parse_args(argv)

    def test_configuration_sets_name_workload_configurations(self):
        for name, configurations in RUNNER.CONFIGURATION_SETS.items():
            for scene, configuration in configurations:
                with self.subTest(set=name, configuration=configuration):
                    self.assertIn(configuration, dict(workload.SCENES[scene]))

    def test_existing_output_is_refused_untouched(self):
        existing = self.fixture / "existing"
        existing.mkdir()
        self.assertEqual(self.run_main(FakeCapture(), self.argv("existing")), 2)
        self.assertIn("refusing to overwrite", self.stderr)
        self.assertEqual(list(existing.iterdir()), [])

    def test_missing_binary_fails_closed(self):
        self.binaries["B"] = self.fixture / "absent"
        self.assertEqual(self.run_main(FakeCapture(), self.argv("missing")), 2)
        self.assertIn("B is not an executable file", self.stderr)
        self.assertFalse((self.fixture / "missing/run.json").exists())
        failure = json.loads((self.fixture / "missing/failure.json").read_text(encoding="utf-8"))
        self.assertEqual(failure["status"], "failed")

    # Interleaving.

    def test_schedule_alternates_the_first_side_across_the_whole_run(self):
        plan = RUNNER.schedule(RUNNER.CONFIGURATION_SETS["latency"], 5)
        self.assertEqual(len(plan), 18)
        self.assertEqual([pair["order"] for pair in plan], [["A", "B"], ["B", "A"]] * 9)
        self.assertEqual([pair["warmup"] for pair in plan], [True, False, False, False, False, False] * 3)
        self.assertEqual([pair["index"] for pair in plan], [0, 1, 2, 3, 4, 5] * 3)

        short = RUNNER.schedule(RUNNER.CONFIGURATION_SETS["latency"], 2)
        self.assertEqual([pair["index"] for pair in short], [0, 1, 2] * 3)
        self.assertEqual([pair["order"][0] for pair in short], ["A", "B"] * 4 + ["A"])

    def test_captured_run_forwards_order_identities_and_libraries(self):
        capture = FakeCapture()
        self.assertEqual(self.run_main(capture, self.argv("output", "latency", "--records", "2")), 0)
        plan = RUNNER.schedule(RUNNER.CONFIGURATION_SETS["latency"], 2)
        self.assertEqual(len(capture.calls), 2 + 2 * len(plan))

        output = self.fixture / "output"
        snapshots = {side: output / "bin" / side / "tmux" for side in ("A", "B")}
        for side, snapshot in snapshots.items():
            self.assertEqual(snapshot.read_bytes(), self.binaries[side].read_bytes())
            self.assertEqual(snapshot.stat().st_mode & 0o777, 0o555)

        def value(argv, name):
            return argv[argv.index(name) + 1]

        for ordinal, argv in enumerate(capture.calls[2:], 1):
            pair = plan[(ordinal - 1) // 2]
            side = pair["order"][(ordinal - 1) % 2]
            self.assertEqual(value(argv, "--binary"), str(snapshots[side]))
            self.assertEqual(value(argv, "--variant"), RUNNER.DRIVER_VARIANT[side])
            self.assertEqual(value(argv, "--pair-first-variant"), RUNNER.DRIVER_VARIANT[pair["order"][0]])
            self.assertEqual(int(value(argv, "--schedule-ordinal")), ordinal)
            self.assertEqual((value(argv, "--scene"), value(argv, "--configuration")), (pair["scene"], pair["configuration"]))
            self.assertEqual("--warmup" in argv, pair["warmup"])
            self.assertTrue(str(RUNNER.PYTHON) in argv and "-B" in argv)
        libraries = {call.args[0].name: call.args[1] for call in self.sandbox_calls}
        self.assertEqual(libraries, {"A": "", "B": "/fixture/ncurses:/fixture/libevent"})

        run = self.run_json()
        self.assertEqual(
            (run["status"], run["configuration_set"], run["measured_records_per_configuration"]),
            ("captured", "latency", 2),
        )
        self.assertEqual((run["expected_pairs"], run["completed_pairs"]), (9, 9))
        self.assertEqual((run["expected_records"], run["completed_records"]), (18, 18))
        for side, label in (("A", "old"), ("B", "c-tmux")):
            build = run["builds"][side]
            self.assertEqual(build["label"], label)
            self.assertEqual(build["source"], str(self.binaries[side]))
            self.assertEqual(build["binary_identity"]["sha256"], hashlib.sha256(self.binaries[side].read_bytes()).hexdigest())
        self.assertEqual(run["builds"]["B"]["ld_library_path"], "/fixture/ncurses:/fixture/libevent")
        self.assertIn("scaling_governors", run["host"])
        self.assertEqual(
            sorted(run["tool_identities"]),
            sorted(["tests/e2e/check-pty.py", "tests/lib/sandbox.sh", "tests/perf/pane_workload.py",
                    "tests/perf/run-ab.py", "tests/perf/workload.py"]),
        )  # fmt: skip
        self.assertFalse((self.fixture / "output/failure.json").exists())

    # Failure propagation.

    def test_preflight_failure_exits_nonzero_and_marks_the_run_failed(self):
        cargo = {"pid": 7, "comm": "cargo", "cmdline": "cargo build --release"}
        capture = FakeCapture()
        with mock.patch.object(RUNNER.time, "sleep") as sleep:
            status = self.run_main(
                capture,
                self.argv("busy", "slow-control"),
                gate=RUNNER.preflight,
                snapshot=[cargo],
                conflicts=[cargo],
            )
        self.assertEqual(status, 75)
        self.assertIn("preflight found Cargo/full-regress activity", self.stderr)
        self.assertEqual(len(capture.calls), 2)
        self.assertEqual(self.run_json("busy")["status"], "failed")
        gate = json.loads((self.fixture / "busy/pairs/pair-001/preflight.json").read_text(encoding="utf-8"))
        self.assertFalse(gate["passed"])
        self.assertEqual(gate["conflicts"], [cargo])
        sleep.assert_not_called()
        self.assertTrue((self.fixture / "busy/failure.json").is_file())

    def test_conflict_patterns_catch_builds_and_other_measurements(self):
        records = [
            {"pid": 1, "comm": "cargo", "cmdline": "/home/u/.cargo/bin/cargo test"},
            {"pid": 2, "comm": "rustc", "cmdline": "rustc --crate-name soma"},
            {"pid": 3, "comm": "bash", "cmdline": "bash tests/verify.sh --full"},
            {"pid": 4, "comm": "python3", "cmdline": "/usr/bin/python3 -B /r/tests/perf/workload.py --scene latency"},
            {"pid": 5, "comm": "python3", "cmdline": "/usr/bin/python3 /r/tests/perf/run-ab.py --set latency"},
            {"pid": 6, "comm": "python3", "cmdline": "/usr/bin/python3 /r/tests/perf/pane_workload.py emit"},
        ]
        self.assertEqual([record["pid"] for record in RUNNER.conflicting_processes(records)], [1, 2, 3, 4])

    def test_conflict_after_a_record_invalidates_it(self):
        capture = FakeCapture()
        conflict = [{"pid": 123, "comm": "cargo", "cmdline": "cargo build"}]
        self.assertEqual(self.run_main(capture, self.argv("conflict"), conflicts=conflict), 75)
        self.assertEqual(len(capture.calls), 3)
        self.assertTrue((self.fixture / "conflict/A/invocations/pair-001-position-1/invalidated.txt").is_file())
        self.assertFalse((self.fixture / "conflict/pairs/pair-001/pair-complete.json").exists())
        self.assertEqual(self.run_json("conflict")["status"], "failed")

    def test_child_failure_stops_without_retry(self):
        capture = FakeCapture(exit_after=3)
        self.assertEqual(self.run_main(capture, self.argv("child")), 1)
        self.assertEqual(len(capture.calls), 3)
        receipt = json.loads(
            (self.fixture / "child/A/invocations/pair-001-position-1/receipt.json").read_text(encoding="utf-8")
        )
        self.assertEqual(receipt["real_exit_status"], 17)
        self.assertEqual(self.run_json("child")["status"], "failed")

    def test_latency_record_missing_an_operation_fails_closed(self):
        capture = FakeCapture(latency_operations=workload.OPERATION_COUNT - 1)
        self.assertEqual(self.run_main(capture, self.argv("short")), 1)
        self.assertIn("operations of each kind", self.stderr)
        self.assertEqual(len(capture.calls), 3)
        self.assertEqual(self.run_json("short")["status"], "failed")

    def test_changed_snapshot_fails_before_the_next_pair(self):
        capture = FakeCapture()
        original = capture.run

        def tamper(argv, stdout_path, stderr_path, timeout):
            receipt = original(argv, stdout_path, stderr_path, timeout)
            if len(capture.calls) == 2:
                (self.fixture / "tamper/bin/B/tmux").chmod(0o755)
            return receipt

        capture.run = tamper
        self.assertEqual(self.run_main(capture, self.argv("tamper")), 2)
        self.assertIn("B binary snapshot identity changed", self.stderr)
        self.assertEqual(len(capture.calls), 2)

    # Child argv and process control.

    def test_resource_limits_wrap_the_sandbox(self):
        build = {"ld_library_path": "", "binary_identity": {"path": "/snapshot/tmux"}}
        sandbox = ["/usr/bin/bwrap", "--unshare-all"]
        with mock.patch.object(RUNNER, "build_sandbox_argv", return_value=sandbox):
            argv = RUNNER.driver_argv(build, self.fixture / "A", "metadata")
        self.assertEqual(
            argv[:7], ["/usr/bin/prlimit", "--core=0", "--as=8589934592", "--nofile=4096", "--", *sandbox]
        )
        self.assertEqual(argv[argv.index("--binary") + 1], "/snapshot/tmux")
        self.assertNotIn("--configuration", argv)

    def test_required_sandbox_tool_failure_is_not_masked(self):
        helper = self.fixture / "sandbox.sh"
        helper.write_text(
            "sandbox_require_tools() { return 41; }\nsandbox_build_bwrap() { SANDBOX_BWRAP=(should-not-run); }\n",
            encoding="utf-8",
        )
        with mock.patch.object(RUNNER, "SANDBOX_HELPER", helper), self.assertRaisesRegex(
            RUNNER.RunFailure, "sandbox_build_bwrap failed"
        ):
            RUNNER.build_sandbox_argv(self.fixture)

    def test_timeout_cleanup_is_bounded_and_reaps_child(self):
        command = [
            str(RUNNER.PYTHON), "-B", "-c",
            (
                "import os,signal,time; print(os.getpid(), flush=True); "
                "signal.signal(signal.SIGTERM, signal.SIG_IGN); time.sleep(30)"
            ),
        ]  # fmt: skip
        stdout = self.fixture / "timeout.stdout"
        started = time.monotonic()
        with RUNNER.ChildController() as controller:
            receipt = controller.run(command, stdout, self.fixture / "timeout.stderr", 0.05)
        self.assertLess(time.monotonic() - started, 5.0)
        self.assertTrue(receipt["timed_out"])
        self.assertTrue(receipt["cleanup"]["attempted"])
        self.assertEqual(receipt["real_exit_status"], -signal.SIGKILL)
        with self.assertRaises(ProcessLookupError):
            os.kill(int(stdout.read_text(encoding="ascii")), 0)

    def test_interrupt_is_forwarded_and_child_reaped(self):
        command = [
            str(RUNNER.PYTHON), "-B", "-c",
            (
                "import signal,time; signal.signal(signal.SIGTERM, signal.SIG_IGN); "
                "print('ready', flush=True); time.sleep(30)"
            ),
        ]  # fmt: skip
        stdout = self.fixture / "interrupt.stdout"
        sender_error = []

        def signal_when_ready():
            deadline = time.monotonic() + 2.0
            while time.monotonic() < deadline:
                if stdout.exists() and stdout.read_bytes() == b"ready\n":
                    os.kill(os.getpid(), signal.SIGTERM)
                    return
                time.sleep(0.01)
            sender_error.append("child readiness handshake timed out")

        sender = threading.Thread(target=signal_when_ready, daemon=True)
        with RUNNER.ChildController() as controller:
            sender.start()
            receipt = controller.run(command, stdout, self.fixture / "interrupt.stderr", 5.0)
            sender.join(timeout=1.0)
        self.assertEqual(sender_error, [])
        self.assertEqual(receipt["interrupted_signal"], signal.SIGTERM)
        self.assertFalse(receipt["timed_out"])
        self.assertEqual(receipt["real_exit_status"], -signal.SIGKILL)

    def test_cleanup_failure_is_returned_in_receipt(self):
        class StuckProcess:
            pid = 123456

            @staticmethod
            def poll():
                return None

            @staticmethod
            def wait(timeout):
                raise subprocess.TimeoutExpired(["synthetic"], timeout)

        with (
            mock.patch.object(RUNNER.subprocess, "Popen", return_value=StuckProcess()),
            mock.patch.object(RUNNER, "terminate_process_group", side_effect=OSError("synthetic cleanup failure")),
            RUNNER.ChildController() as controller,
        ):
            receipt = controller.run(["synthetic"], self.fixture / "c.stdout", self.fixture / "c.stderr", 0)
        self.assertTrue(receipt["timed_out"])
        self.assertIsNone(receipt["real_exit_status"])
        self.assertEqual(receipt["cleanup"]["error"], "OSError: synthetic cleanup failure")
        with self.assertRaisesRegex(RUNNER.RunFailure, "synthetic cleanup failure"):
            RUNNER.require_successful_child(receipt, "record failed")


if __name__ == "__main__":
    unittest.main()
