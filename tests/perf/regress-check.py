"""Capture A/B and A/A performance runs, then report changes against observed noise."""

import argparse
import math
import subprocess
import sys
from itertools import combinations
from pathlib import Path
from typing import NamedTuple

import ab_run
from workload import SAMPLE_COUNT

RUNNER = Path(__file__).resolve().with_name("run-ab.py")
PARTS = {
    "ab-throughput": ("throughput", False),
    "ab-latency": ("latency", False),
    "aa-throughput": ("throughput", True),
    "aa-latency": ("latency", True),
}


class Comparison(NamedTuple):
    a: float
    b: float
    a_wins: int
    b_wins: int
    pairs: int
    higher_is_better: bool


def delta_percent(a, b, *, higher_is_better):
    """B relative to A, with the sign reversed for higher-is-better metrics."""
    change = (b / a - 1) * 100 if a else (math.inf if b else 0.0)

    return -change if higher_is_better else change


def noise_percent(comparison, control):
    """Largest |Δ%| among the three record sets of the A binary: the A/A part's two sides and the A/B part's A side.

    One A/A pair alone underestimates endpoints whose records vary widely (latency tails, slow-consumer round
    trips). The A/B part's A side is a third capture of the same binary at no extra measurement cost; comparing
    across parts also includes drift between them, which keeps the estimate conservative.
    """
    baselines = (comparison.a, control.a, control.b)

    return max(
        abs(delta_percent(x, y, higher_is_better=comparison.higher_is_better))
        for x, y in combinations(baselines, 2)
    )


def verdict(delta, noise, a_wins, b_wins, pairs):
    """A change counts only beyond noise and when the other side wins no pair (ties allowed, at most one).

    Allowing the other side one win is what an unchanged binary achieves by chance about one time in five per
    endpoint, so across the sixteen rows nearly every report would flag something; requiring zero wins is a
    sign test at p <= 1/32.
    """
    if delta > noise and a_wins >= pairs - 1 and b_wins == 0:
        return "回退"
    if -delta > noise and b_wins >= pairs - 1 and a_wins == 0:
        return "改进"

    return "噪声内"


def endpoint_comparisons(run_root, configuration_set):
    """Each statistic keeps its own paired-record wins, including latency P95."""
    comparisons = {}
    if configuration_set == "throughput":
        for configuration in ("single-pane", "four-panes"):
            a, b = ab_run.paired_metrics(run_root, "throughput", configuration)
            comparisons[f"{configuration}/MB/s"] = Comparison(
                ab_run.aggregate_rate(a) / 1e6,
                ab_run.aggregate_rate(b) / 1e6,
                *ab_run.paired_wins(a, b, "bytes_per_second", higher_is_better=True),
                len(a),
                True,
            )
            comparisons[f"{configuration}/server_cpu_seconds"] = Comparison(
                ab_run.mean_cpu(a),
                ab_run.mean_cpu(b),
                *ab_run.paired_wins(a, b, "server_cpu_seconds"),
                len(a),
                False,
            )

    endpoints = ab_run.LATENCY_ENDPOINTS
    if configuration_set == "throughput":
        endpoints = (("slow-consumers", "pipe", "other_client_latency_ms"),)
    for scene, configuration, metric in endpoints:
        a, b = ab_run.paired_metrics(run_root, scene, configuration)
        a_stats = ab_run.latency_statistics(a, metric)
        b_stats = ab_run.latency_statistics(b, metric)
        for statistic in ("avg", "p95"):
            comparisons[f"{configuration}/{metric}/{statistic}"] = Comparison(
                a_stats[statistic],
                b_stats[statistic],
                *ab_run.paired_wins(a, b, metric, statistic=statistic),
                len(a),
                False,
            )

    return comparisons


def report(output):
    captures = {}
    for part, (configuration_set, _) in PARTS.items():
        run_root = output / part
        run = ab_run.load_run(run_root)
        if run["configuration_set"] != configuration_set:
            raise ValueError(
                f"wrong configuration set in {run_root}: {run['configuration_set']}"
            )
        captures[part] = (run, endpoint_comparisons(run_root, configuration_set))

    for part, (run, _) in captures.items():
        print(f"{part}: {ab_run.header(run)}")
    print(
        f"{'endpoint/statistic':76s} {'A':>10s} {'B':>10s} {'Δ%':>8s} {'A-better':>8s} {'noise%':>8s}  verdict"
    )

    has_regression = False
    for configuration_set in ("throughput", "latency"):
        comparisons = captures[f"ab-{configuration_set}"][1]
        self_comparisons = captures[f"aa-{configuration_set}"][1]
        for endpoint, comparison in comparisons.items():
            delta = delta_percent(
                comparison.a, comparison.b, higher_is_better=comparison.higher_is_better
            )
            noise = noise_percent(comparison, self_comparisons[endpoint])
            result = verdict(
                delta, noise, comparison.a_wins, comparison.b_wins, comparison.pairs
            )
            has_regression |= result == "回退"
            print(
                f"{configuration_set + '/' + endpoint:76s} {comparison.a:10.3f} {comparison.b:10.3f}"
                f" {delta:+8.2f} {comparison.a_wins:>6d}/{comparison.pairs} {noise:8.2f}  {result}"
            )

    return int(has_regression)


def run(args):
    output = args.output.absolute()
    if not output.parent.is_dir():
        raise ValueError(f"output parent does not exist: {output.parent}")
    output.mkdir(exist_ok=True)

    # Refuse damaged parts before starting any additional measurement.
    pending = []
    selected = args.part or PARTS
    for part in PARTS:
        if part not in selected:
            continue
        part_root = output / part
        if part_root.exists() or part_root.is_symlink():
            try:
                ab_run.load_run(part_root)
            except (OSError, ValueError, SystemExit) as error:
                raise ValueError(
                    f"refusing existing uncaptured part {part_root}: {error}"
                ) from error
            print(f"TRACE stage=skip part={part}", flush=True)
            continue
        pending.append(part)

    for part in pending:
        configuration_set, is_self_comparison = PARTS[part]
        binary_b = args.a if is_self_comparison else args.b
        libraries_b = (
            args.a_ld_library_path if is_self_comparison else args.b_ld_library_path
        )
        command = [
            sys.executable,
            "-B",
            str(RUNNER),
            "--set",
            configuration_set,
            "--a",
            str(args.a),
            "--a-label",
            "a",
            "--b",
            str(binary_b),
            "--b-label",
            "a-again" if is_self_comparison else "b",
            "--a-ld-library-path",
            args.a_ld_library_path,
            "--b-ld-library-path",
            libraries_b,
            "--records",
            str(args.records),
            "--output",
            str(output / part),
        ]
        print(f"TRACE stage=capture part={part} records={args.records}", flush=True)
        completed = subprocess.run(command, check=False)
        if completed.returncode:
            print(f"ERROR part={part} exit={completed.returncode}", file=sys.stderr)
            return (
                completed.returncode
                if completed.returncode > 0
                else 128 - completed.returncode
            )
        ab_run.load_run(output / part)
        print(f"TRACE stage=captured part={part}", flush=True)

    return 0


def parse_args(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    capture = commands.add_parser(
        "run", help="capture or skip completed A/B and A/A parts"
    )
    capture.add_argument("--a", type=Path, required=True)
    capture.add_argument("--b", type=Path, required=True)
    capture.add_argument(
        "--output",
        type=Path,
        required=True,
        help="directory whose parent already exists",
    )
    capture.add_argument(
        "--records", type=int, choices=range(1, SAMPLE_COUNT + 1), default=SAMPLE_COUNT
    )
    capture.add_argument("--a-ld-library-path", default="")
    capture.add_argument("--b-ld-library-path", default="")
    capture.add_argument(
        "--part",
        choices=tuple(PARTS),
        action="extend",
        nargs="+",
        help="capture only these parts",
    )
    summary = commands.add_parser(
        "report", help="report four complete captures; exit 1 on regression"
    )
    summary.add_argument("output", type=Path)

    return parser.parse_args(argv)


def main(argv=None):
    args = parse_args(argv)
    try:
        return run(args) if args.command == "run" else report(args.output)
    except (OSError, ValueError) as error:
        print(f"ERROR {error}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    raise SystemExit(main())
