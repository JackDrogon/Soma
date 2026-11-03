"""Synthetic regression reports and mocked capture orchestration; no measurements."""

import contextlib
import importlib.util
import io
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import ab_run

HERE = Path(__file__).resolve().parent
SPEC = importlib.util.spec_from_file_location(
    "regress_check", HERE / "regress-check.py"
)
CHECK = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(CHECK)
CONFIGURATIONS = {
    "throughput": (
        ("throughput", "single-pane"),
        ("throughput", "four-panes"),
        ("slow-consumers", "pipe"),
    ),
    "latency": (
        ("latency", "output-resize-input-timer"),
        ("slow-consumers", "pipe"),
        ("slow-consumers", "control"),
    ),
}
INPUT = ("latency", "output-resize-input-timer")


def records_with(metric, values):
    return [{metric: value} for value in values]


class Fixture:
    def __init__(self, root):
        self.root = root

    def capture(self, part, overrides=None, records=5, status="captured"):
        configuration_set = part.split("-", 1)[1]
        root = self.root / part
        configurations = CONFIGURATIONS[configuration_set]
        defaults = {
            "bytes": 1e6,
            "duration_seconds": 1.0,
            "bytes_per_second": 1e6,
            "server_cpu_seconds": 1.0,
            "input_latency_ms": [10.0] * 20,
            "resize_latency_ms": [10.0] * 20,
            "timer_latency_ms": [10.0] * 20,
            "other_client_latency_ms": [10.0] * 20,
        }
        for scene, configuration in configurations:
            sides = (overrides or {}).get(
                (scene, configuration), ([{}] * records, [{}] * records)
            )
            for side, measured in zip(("A", "B"), sides):
                for index, metrics in enumerate(measured, 1):
                    sample_dir = (
                        root
                        / side
                        / "evidence"
                        / scene
                        / f"{configuration}-record-{index:02d}"
                    )
                    sample_dir.mkdir(parents=True, exist_ok=True)
                    sample = {
                        "index": index,
                        "warmup": False,
                        "outcome": "passed",
                        "metrics": defaults | metrics,
                    }
                    (sample_dir / "sample.json").write_text(
                        json.dumps(sample), encoding="utf-8"
                    )

        expected = 2 * (records + 1) * len(configurations)
        is_self_comparison = part.startswith("aa-")
        manifest = {
            "status": status,
            "configuration_set": configuration_set,
            "configurations": [list(item) for item in configurations],
            "measured_records_per_configuration": records,
            "expected_records": expected,
            "completed_records": expected if status == "captured" else 0,
            "host": {"scaling_governors": {"performance": 4}},
            "builds": {
                "A": {"label": "a", "binary_identity": {"sha256": "a" * 64}},
                "B": {
                    "label": "a-again" if is_self_comparison else "b",
                    "binary_identity": {
                        "sha256": ("a" if is_self_comparison else "b") * 64
                    },
                },
            },
        }
        (root / "run.json").write_text(json.dumps(manifest), encoding="utf-8")

        return root

    def complete(self):
        for part in CHECK.PARTS:
            self.capture(part)


class RegressCheckTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory(
            prefix="perf-regress-check-", dir=HERE.parents[1] / "_ref/tmp"
        )
        self.root = Path(self.temporary.name)
        self.fixture = Fixture(self.root)

    def tearDown(self):
        self.temporary.cleanup()

    def invoke(self, argv):
        with (
            contextlib.redirect_stdout(io.StringIO()) as stdout,
            contextlib.redirect_stderr(io.StringIO()) as stderr,
        ):
            status = CHECK.main(argv)

        return status, stdout.getvalue().splitlines(), stderr.getvalue()

    def run_argv(self, *extra):
        return ["run", "--a", "old", "--b", "new", "--output", str(self.root), *extra]

    def mock_capture(self, argv, *, check):
        self.assertFalse(check)
        output = Path(argv[argv.index("--output") + 1])
        records = int(argv[argv.index("--records") + 1])
        self.assertEqual(output.parent, self.root)
        self.fixture.capture(output.name, records=records)

        return subprocess.CompletedProcess(argv, 0)

    def test_verdict_requires_strictly_exceeding_noise_and_no_win_for_the_other_side(self):
        cases = (
            (20, 10, 5, 0, "回退"),
            (20, 10, 4, 0, "回退"),
            (-20, 10, 0, 5, "改进"),
            (-20, 10, 0, 4, "改进"),
            (20, 10, 4, 1, "噪声内"),
            (-20, 10, 1, 4, "噪声内"),
            (20, 10, 3, 0, "噪声内"),
            (20, 10, 3, 2, "噪声内"),
            (-20, 10, 2, 3, "噪声内"),
            (10, 10, 5, 0, "噪声内"),
            (-10, 10, 0, 5, "噪声内"),
            (0, 0, 0, 0, "噪声内"),
        )
        for delta, noise, a_wins, b_wins, expected in cases:
            with self.subTest(delta=delta, noise=noise, wins=(a_wins, b_wins)):
                self.assertEqual(
                    CHECK.verdict(delta, noise, a_wins, b_wins, 5), expected
                )

    def test_delta_sign_and_zero_baselines(self):
        self.assertEqual(CHECK.delta_percent(100, 50, higher_is_better=True), 50)
        self.assertEqual(CHECK.delta_percent(100, 150, higher_is_better=True), -50)
        self.assertEqual(CHECK.delta_percent(100, 150, higher_is_better=False), 50)
        self.assertEqual(CHECK.delta_percent(0, 0, higher_is_better=False), 0)
        self.assertEqual(
            CHECK.delta_percent(0, 1, higher_is_better=False), float("inf")
        )

    def test_shared_metrics_pool_operations_and_count_strict_paired_wins(self):
        a = [
            {"bytes": 10, "duration_seconds": 1, "server_cpu_seconds": 1, "ms": [1]},
            {
                "bytes": 10,
                "duration_seconds": 3,
                "server_cpu_seconds": 3,
                "ms": [3] * 19,
            },
        ]
        b = [{"ms": [1]}, {"ms": [2] * 19}]

        self.assertEqual(ab_run.aggregate_rate(a), 5)
        self.assertEqual(ab_run.mean_cpu(a), 2)
        self.assertEqual(ab_run.latency_statistics(a, "ms"), {"avg": 2.9, "p95": 3})
        self.assertEqual(ab_run.paired_wins(a, b, "ms", statistic="avg"), (0, 1))

    def test_report_prints_all_headers_and_sixteen_statistics_without_regression(self):
        self.fixture.complete()
        status, lines, stderr = self.invoke(["report", str(self.root)])

        self.assertEqual((status, stderr), (0, ""))
        self.assertEqual(len(lines), 4 + 1 + 16)
        for index, part in enumerate(CHECK.PARTS):
            run = ab_run.load_run(self.root / part)
            self.assertEqual(lines[index], f"{part}: {ab_run.header(run)}")
        self.assertTrue(all(line.endswith("噪声内") for line in lines[5:]))
        self.assertTrue(all("0/5" in line for line in lines[5:]))

    def test_report_throughput_drop_is_positive_and_cpu_is_lower_is_better(self):
        self.fixture.complete()
        a = [{}] * 5
        b = [
            {"duration_seconds": 2, "bytes_per_second": 5e5, "server_cpu_seconds": 0.5}
        ] * 5
        self.fixture.capture("ab-throughput", {("throughput", "single-pane"): (a, b)})
        status, lines, _ = self.invoke(["report", str(self.root)])
        rate = next(
            line for line in lines if line.startswith("throughput/single-pane/MB/s")
        )
        cpu = next(
            line
            for line in lines
            if line.startswith("throughput/single-pane/server_cpu_seconds")
        )

        self.assertEqual(status, 1)
        self.assertEqual(
            rate.split()[1:], ["1.000", "0.500", "+50.00", "5/5", "0.00", "回退"]
        )
        self.assertEqual(
            cpu.split()[1:], ["1.000", "0.500", "-50.00", "0/5", "0.00", "改进"]
        )

    def test_noise_uses_the_same_endpoint_and_statistic(self):
        self.fixture.complete()
        a = [{}] * 5
        b = records_with("input_latency_ms", [[10] * 18 + [30] * 2] * 5)
        control = records_with("input_latency_ms", [[14] * 18 + [20] * 2] * 5)
        self.fixture.capture("ab-latency", {INPUT: (a, b)})
        self.fixture.capture("aa-latency", {INPUT: (a, control)})
        status, lines, _ = self.invoke(["report", str(self.root)])
        rows = [line.split() for line in lines if "/input_latency_ms/" in line]

        self.assertEqual(status, 1)
        self.assertEqual(
            rows[0][1:], ["10.000", "12.000", "+20.00", "5/5", "46.00", "噪声内"]
        )
        self.assertEqual(
            rows[1][1:], ["10.000", "30.000", "+200.00", "5/5", "100.00", "回退"]
        )

    def test_noise_includes_the_ab_part_baseline_against_both_aa_sides(self):
        self.fixture.complete()
        baseline = records_with("input_latency_ms", [[12] * 20] * 5)
        changed = records_with("input_latency_ms", [[13] * 20] * 5)
        self.fixture.capture("ab-latency", {INPUT: (baseline, changed)})
        status, lines, _ = self.invoke(["report", str(self.root)])
        rows = [line.split() for line in lines if "/input_latency_ms/" in line]

        # The A/A sides agree (10 ms each), but the A/B part's baseline ran at 12 ms: the +8.33% change is
        # smaller than the 16.67% the same binary moved between parts.
        self.assertEqual(status, 0)
        for row in rows:
            self.assertEqual(
                row[1:], ["12.000", "13.000", "+8.33", "5/5", "16.67", "噪声内"]
            )

    def test_negative_aa_change_still_counts_as_positive_noise(self):
        self.fixture.complete()
        self.fixture.capture(
            "ab-latency",
            {INPUT: ([{}] * 5, records_with("input_latency_ms", [[12] * 20] * 5))},
        )
        self.fixture.capture(
            "aa-latency",
            {INPUT: ([{}] * 5, records_with("input_latency_ms", [[7] * 20] * 5))},
        )
        status, lines, _ = self.invoke(["report", str(self.root)])
        rows = [line.split() for line in lines if "/input_latency_ms/" in line]

        self.assertEqual(status, 0)
        self.assertTrue(all(row[-2:] == ["30.00", "噪声内"] for row in rows))

    def test_average_and_p95_use_their_own_paired_wins(self):
        self.fixture.complete()
        b = records_with("input_latency_ms", [[1] * 18 + [20] * 2] * 5)
        self.fixture.capture("ab-latency", {INPUT: ([{}] * 5, b)})
        status, lines, _ = self.invoke(["report", str(self.root)])
        rows = [line.split() for line in lines if "/input_latency_ms/" in line]

        self.assertEqual(status, 1)
        self.assertEqual(rows[0][-3:], ["0/5", "0.00", "改进"])
        self.assertEqual(rows[1][-3:], ["5/5", "0.00", "回退"])

    def test_incomplete_manifests_are_refused_before_printing_a_table(self):
        self.fixture.complete()
        for status in ("collecting", "failed"):
            self.fixture.capture("aa-latency", status=status)
            with (
                self.subTest(status=status),
                self.assertRaisesRegex(SystemExit, "incomplete run"),
            ):
                self.invoke(["report", str(self.root)])

    def test_missing_records_on_both_sides_are_refused(self):
        self.fixture.complete()
        for side in ("A", "B"):
            path = (
                self.root
                / "ab-throughput"
                / side
                / "evidence/throughput/single-pane-record-05/sample.json"
            )
            path.unlink()

        with self.assertRaisesRegex(SystemExit, "record count mismatch"):
            self.invoke(["report", str(self.root)])

    def test_missing_capture_is_refused(self):
        status, lines, stderr = self.invoke(["report", str(self.root)])

        self.assertEqual((status, lines), (2, []))
        self.assertIn("run.json", stderr)

    def test_run_captures_all_parts_in_order_and_forwards_libraries(self):
        with mock.patch.object(
            CHECK.subprocess, "run", side_effect=self.mock_capture
        ) as capture:
            status, _, stderr = self.invoke(
                self.run_argv(
                    "--a-ld-library-path", "/a/lib", "--b-ld-library-path", "/b/lib"
                )
            )

        self.assertEqual((status, stderr, capture.call_count), (0, "", 4))
        for part, call in zip(CHECK.PARTS, capture.call_args_list):
            argv = call.args[0]
            values = {
                flag: argv[argv.index(flag) + 1]
                for flag in (
                    "--a",
                    "--b",
                    "--a-label",
                    "--b-label",
                    "--records",
                    "--set",
                    "--a-ld-library-path",
                    "--b-ld-library-path",
                )
            }
            is_self_comparison = part.startswith("aa-")
            self.assertEqual(argv[:3], [sys.executable, "-B", str(HERE / "run-ab.py")])
            self.assertEqual(
                values,
                {
                    "--a": "old",
                    "--b": "old" if is_self_comparison else "new",
                    "--a-label": "a",
                    "--b-label": "a-again" if is_self_comparison else "b",
                    "--records": "5",
                    "--set": part.split("-", 1)[1],
                    "--a-ld-library-path": "/a/lib",
                    "--b-ld-library-path": "/a/lib" if is_self_comparison else "/b/lib",
                },
            )

    def test_run_selects_parts_skips_captured_and_passes_record_count(self):
        root = self.fixture.capture("ab-throughput", records=2)
        before = (root / "run.json").read_bytes()
        with mock.patch.object(
            CHECK.subprocess, "run", side_effect=self.mock_capture
        ) as capture:
            status, lines, _ = self.invoke(
                self.run_argv(
                    "--records",
                    "2",
                    "--part",
                    "ab-throughput",
                    "aa-throughput",
                    "--part",
                    "aa-throughput",
                )
            )

        self.assertEqual((status, capture.call_count), (0, 1))
        self.assertIn("TRACE stage=skip part=ab-throughput", lines)
        self.assertEqual((root / "run.json").read_bytes(), before)
        self.assertEqual(
            ab_run.load_run(self.root / "aa-throughput")[
                "measured_records_per_configuration"
            ],
            2,
        )
        self.assertFalse((self.root / "ab-latency").exists())

    def test_run_refuses_existing_uncaptured_part_without_starting_a_child(self):
        root = self.fixture.capture("aa-latency", status="failed")
        before = (root / "run.json").read_bytes()
        with mock.patch.object(CHECK.subprocess, "run") as capture:
            status, _, stderr = self.invoke(self.run_argv())

        self.assertEqual(status, 2)
        self.assertIn("refusing existing uncaptured part", stderr)
        self.assertEqual(capture.call_count, 0)
        self.assertEqual((root / "run.json").read_bytes(), before)

    def test_run_refuses_existing_part_without_a_manifest(self):
        (self.root / "ab-throughput").mkdir()
        with mock.patch.object(CHECK.subprocess, "run") as capture:
            status, _, stderr = self.invoke(self.run_argv())

        self.assertEqual((status, capture.call_count), (2, 0))
        self.assertIn("uncaptured part", stderr)

    def test_run_stops_at_first_child_failure_and_preserves_exit_status(self):
        with mock.patch.object(
            CHECK.subprocess, "run", return_value=subprocess.CompletedProcess([], 75)
        ) as capture:
            status, _, stderr = self.invoke(self.run_argv())

        self.assertEqual((status, capture.call_count), (75, 1))
        self.assertIn("part=ab-throughput exit=75", stderr)
        self.assertFalse((self.root / "ab-latency").exists())

    def test_run_does_not_trust_success_without_a_capture(self):
        with mock.patch.object(
            CHECK.subprocess, "run", return_value=subprocess.CompletedProcess([], 0)
        ) as capture:
            status, _, stderr = self.invoke(self.run_argv())

        self.assertEqual((status, capture.call_count), (2, 1))
        self.assertIn("run.json", stderr)

    def test_run_requires_an_existing_parent(self):
        argv = self.run_argv()
        argv[argv.index("--output") + 1] = str(self.root / "absent/output")
        with mock.patch.object(CHECK.subprocess, "run") as capture:
            status, _, stderr = self.invoke(argv)

        self.assertEqual((status, capture.call_count), (2, 0))
        self.assertIn("output parent does not exist", stderr)

    def test_parser_refuses_invalid_counts_and_part_names(self):
        for extra in (("--records", "0"), ("--records", "6"), ("--part", "unknown")):
            with (
                self.subTest(extra=extra),
                contextlib.redirect_stderr(io.StringIO()),
                self.assertRaises(SystemExit) as raised,
            ):
                CHECK.parse_args(self.run_argv(*extra))
            self.assertEqual(raised.exception.code, 2)

    def test_report_process_exit_status(self):
        self.fixture.complete()
        command = [
            sys.executable,
            "-B",
            str(HERE / "regress-check.py"),
            "report",
            str(self.root),
        ]
        unchanged = subprocess.run(
            command, capture_output=True, text=True, timeout=5, check=False
        )
        self.fixture.capture(
            "ab-latency",
            {INPUT: ([{}] * 5, records_with("input_latency_ms", [[20] * 20] * 5))},
        )
        regressed = subprocess.run(
            command, capture_output=True, text=True, timeout=5, check=False
        )

        self.assertEqual((unchanged.returncode, regressed.returncode), (0, 1))
        self.assertEqual((unchanged.stderr, regressed.stderr), ("", ""))
        self.assertIn("回退", regressed.stdout)


if __name__ == "__main__":
    unittest.main()
