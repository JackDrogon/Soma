#!/usr/bin/env python3
"""Deterministic controls for the three summarizers, on tiny synthetic run directories."""

import contextlib
import importlib.util
import io
import json
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent


def load(name):
    spec = importlib.util.spec_from_file_location(name.replace("-", "_"), HERE / f"{name}.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


LATENCY = load("summarize-latency")
THROUGHPUT = load("summarize-throughput")
STAT = load("summarize-stat")

SETS = {
    "slow-control": [["slow-consumers", "control"]],
    "throughput": [["throughput", "single-pane"], ["throughput", "four-panes"], ["slow-consumers", "pipe"]],
}

# Verbatim `perf stat -o` output of a 300-CLI loop and of a 16 MiB throughput drain.
CLI_SERVER_STAT = """# started on Fri Sep 25 20:59:11 2026


 Performance counter stats for process id '3617713':

            112.74 msec task-clock
       212,647,784      cycles
       141,261,006      instructions
             2,252      context-switches
               223      cpu-migrations
                27      page-faults

       2.194891482 seconds time elapsed
"""
CLI_CLIENTS_STAT = CLI_SERVER_STAT.replace("112.74", "948.85").replace("212,647,784", "1,912,366,948").replace(
    "141,261,006", "1,721,644,349"
)
THROUGHPUT_SERVER_STAT = CLI_SERVER_STAT.replace("112.74", "548.88").replace("212,647,784", "1,797,807,960").replace(
    "141,261,006", "4,329,021,879"
).replace("2,252", "1,418")


def run_summarizer(module, argv):
    with contextlib.redirect_stdout(io.StringIO()) as stdout:
        status = module.main(argv)
    return status, stdout.getvalue().splitlines()


class Fixture:
    def __init__(self, root):
        self.root = root

    def run(self, name, configuration_set, records, status="captured"):
        """A run-ab.py output with `records[(scene, configuration)] = ([A metrics], [B metrics])`."""
        run_root = self.root / name
        for (scene, configuration), sides in records.items():
            for side, side_records in zip(("A", "B"), sides):
                for index, metrics in enumerate(side_records, 1):
                    sample_dir = run_root / side / "evidence" / scene / f"{configuration}-record-{index:02d}"
                    sample_dir.mkdir(parents=True)
                    sample = {"index": index, "warmup": False, "outcome": "passed", "metrics": metrics}
                    (sample_dir / "sample.json").write_text(json.dumps(sample), encoding="utf-8")
        measured = len(next(iter(records.values()))[0])
        expected = 2 * (measured + 1) * len(SETS[configuration_set])
        run = {
            "status": status,
            "configuration_set": configuration_set,
            "configurations": SETS[configuration_set],
            "measured_records_per_configuration": measured,
            "expected_records": expected,
            "completed_records": expected if status == "captured" else 0,
            "host": {"scaling_governors": {"performance": 4}},
            "builds": {
                "A": {"label": "old", "binary_identity": {"sha256": "a" * 64}},
                "B": {"label": "new", "binary_identity": {"sha256": "b" * 64}},
            },
        }
        (run_root / "run.json").write_text(json.dumps(run), encoding="utf-8")
        return str(run_root)

    def stat_run(self, name, sha, count, load, server, clients, duration_ns=None):
        run_dir = self.root / name
        run_dir.mkdir()
        (run_dir / "trace.log").write_text(
            f"12:59:03.1 stage=setup mode=stat count={count} command=display load={load} delay=0 sha={sha}\n"
            "12:59:13.9 stage=complete\n",
            encoding="utf-8",
        )
        (run_dir / "binary.sha256").write_text(f"{sha}  /tmp/work/bin/tmux\n", encoding="ascii")
        (run_dir / "server.stat").write_text(server, encoding="utf-8")
        (run_dir / "clients.stat").write_text(clients, encoding="utf-8")
        if duration_ns is not None:
            (run_dir / "throughput-ns.txt").write_text(f"{duration_ns}\n", encoding="ascii")
        return str(run_dir)


class SummarizeTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory(prefix="perf-summarize-test-")
        self.fixture = Fixture(Path(self.temporary.name))

    def tearDown(self):
        self.temporary.cleanup()

    def control_run(self, name="control", status="captured", b_records=None):
        a = [{"other_client_latency_ms": [1.0] * 20}, {"other_client_latency_ms": [1.0] * 20}]
        b = b_records or [{"other_client_latency_ms": [2.0] * 20}, {"other_client_latency_ms": [0.5] * 20}]
        return self.fixture.run(name, "slow-control", {("slow-consumers", "control"): (a, b)}, status)

    def test_latency_reports_only_captured_endpoints_with_b_slower_positive(self):
        status, lines = run_summarizer(LATENCY, [self.control_run()])
        self.assertEqual(status, 0)
        self.assertEqual(
            lines[0],
            "A = old (aaaaaaaaaaaa), B = new (bbbbbbbbbbbb); set=slow-control records=2; "
            "governor performancex4; + means B is slower",
        )
        self.assertEqual(len(lines), 3)
        self.assertEqual(
            lines[2],
            f"{'control/other_client_latency_ms':44s}    1.000    1.250  +25.00    1.000    2.000 +100.00  1/2",
        )

    def test_throughput_refuses_runs_without_throughput_configurations(self):
        with self.assertRaisesRegex(SystemExit, "no throughput configuration"):
            run_summarizer(THROUGHPUT, [self.control_run()])

    def test_incomplete_or_unpaired_runs_are_refused(self):
        with self.assertRaisesRegex(SystemExit, "incomplete run: status=failed"):
            run_summarizer(LATENCY, [self.control_run("failed", status="failed")])
        unpaired = self.control_run("unpaired", b_records=[{"other_client_latency_ms": [2.0] * 20}])
        with self.assertRaisesRegex(SystemExit, "record count mismatch"):
            run_summarizer(LATENCY, [unpaired])

    def test_throughput_aggregates_rate_cpu_rss_and_slow_pipe(self):
        mib16 = 16 * 1024 * 1024

        def record(seconds, cpu, rss):
            return {
                "bytes": mib16,
                "duration_seconds": seconds,
                "bytes_per_second": mib16 / seconds,
                "server_cpu_seconds": cpu,
                "peak_server_rss_kb": rss,
            }

        a = [record(1.0, 0.5, 100), record(1.0, 0.7, 120)]
        b = [record(2.0, 1.0, 90), record(2.0, 1.0, 95)]
        pipe_a = [{"other_client_latency_ms": [1.0] * 20}, {"other_client_latency_ms": [3.0] * 20}]
        pipe_b = [{"other_client_latency_ms": [2.0] * 20}, {"other_client_latency_ms": [2.0] * 20}]
        run = self.fixture.run(
            "throughput",
            "throughput",
            {
                ("throughput", "single-pane"): (a, b),
                ("throughput", "four-panes"): (a, b),
                ("slow-consumers", "pipe"): (pipe_a, pipe_b),
            },
        )
        status, lines = run_summarizer(THROUGHPUT, [run])
        self.assertEqual(status, 0)
        self.assertEqual(len(lines), 4)
        self.assertEqual(
            lines[1],
            "single-pane  throughput A   16.78 MB/s B    8.39 MB/s (A +100.00%, A faster 2/2)"
            "  server cpu A 0.600s B 1.000s  peak rss A 120KB B 95KB",
        )
        self.assertTrue(lines[2].startswith("four-panes   throughput A   16.78 MB/s"))
        self.assertEqual(
            lines[3],
            "slow pipe other client  A avg 2.000 p95 3.000  B avg 2.000 p95 2.000"
            "  (B vs A +0.00% / -33.33%, A faster 1/2)",
        )

    def test_stat_cli_loop_matches_the_recorded_per_cli_format(self):
        sha = "69f70e1db62bba65005cf3590482d879e95e35433fbfe395cebe2441c5772abf"
        first = self.fixture.stat_run("stat-1", sha, 300, "none", CLI_SERVER_STAT, CLI_CLIENTS_STAT)
        second = self.fixture.stat_run("stat-2", sha, 300, "none", CLI_SERVER_STAT, CLI_CLIENTS_STAT)
        status, lines = run_summarizer(STAT, [first, f"peer-fusion={second}"])
        self.assertEqual(status, 0)
        values = "server_instr=471k server_cyc=709k server_us=376 server_cs=7.5 client_instr=5.739M client_ms=3.163"
        self.assertEqual(
            lines,
            [
                f"{'stat-1':30s} {values}",
                f"{'stat-2':30s} {values}",
                f"MEAN {'69f70e1db62b':20s} {values}  (n=1)",
                f"MEAN {'peer-fusion':20s} {values}  (n=1)",
            ],
        )

    def test_stat_throughput_load_reports_totals_and_duration(self):
        sha = "0" * 64
        run = self.fixture.stat_run("tput-1", sha, 1, "throughput", THROUGHPUT_SERVER_STAT, CLI_CLIENTS_STAT, 588467594)
        status, lines = run_summarizer(STAT, [f"peer-fusion={run}"])
        self.assertEqual(status, 0)
        self.assertEqual(
            lines[0], f"{'tput-1':30s} server_instr=4329.0M cycles=1797.8M task_ms=548.9 cs=1418 duration_ms=588.5"
        )

    def test_stat_refuses_mixed_kinds_and_uncounted_events(self):
        cli = self.fixture.stat_run("cli", "1" * 64, 300, "none", CLI_SERVER_STAT, CLI_CLIENTS_STAT)
        tput = self.fixture.stat_run("tput", "1" * 64, 1, "throughput", THROUGHPUT_SERVER_STAT, CLI_CLIENTS_STAT, 1)
        with self.assertRaisesRegex(SystemExit, "cannot mix"):
            run_summarizer(STAT, [cli, tput])
        uncounted = CLI_SERVER_STAT.replace("       212,647,784      cycles", "   <not counted>      cycles")
        broken = self.fixture.stat_run("broken", "1" * 64, 300, "none", uncounted, CLI_CLIENTS_STAT)
        with self.assertRaisesRegex(SystemExit, "counters missing or not counted: cycles"):
            run_summarizer(STAT, [broken])


if __name__ == "__main__":
    unittest.main()
