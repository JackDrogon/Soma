"""Read completed A/B captures and compute their shared endpoint statistics."""

import json
from pathlib import Path
from statistics import fmean as mean

from workload import percentile

LATENCY_ENDPOINTS = (
    ("latency", "output-resize-input-timer", "input_latency_ms"),
    ("latency", "output-resize-input-timer", "resize_latency_ms"),
    ("latency", "output-resize-input-timer", "timer_latency_ms"),
    ("slow-consumers", "pipe", "other_client_latency_ms"),
    ("slow-consumers", "control", "other_client_latency_ms"),
)


def load_run(run_root):
    """run.json of a completed capture; anything else is refused, never summarized."""
    run = json.loads((Path(run_root) / "run.json").read_text(encoding="utf-8"))
    if run.get("status") != "captured" or run.get("completed_records") != run.get(
        "expected_records"
    ):
        raise SystemExit(
            f"incomplete run: status={run.get('status')} "
            f"records={run.get('completed_records')}/{run.get('expected_records')}"
        )
    return run


def has_configuration(run, scene, configuration):
    return [scene, configuration] in run["configurations"]


def measured_metrics(run_root, side, scene, configuration):
    """Metrics of one side's measured (non-warmup) records in index order."""
    found = []
    evidence = Path(run_root) / side / "evidence" / scene
    for path in sorted(evidence.glob(f"{configuration}-record-*/sample.json")):
        sample = json.loads(path.read_text(encoding="utf-8"))
        if sample.get("warmup") or sample.get("outcome") != "passed":
            raise SystemExit(
                f"unexpected record {path}: warmup={sample.get('warmup')} outcome={sample.get('outcome')}"
            )
        found.append((sample["index"], sample["metrics"]))
    return [metrics for _, metrics in sorted(found)]


def paired_metrics(run_root, scene, configuration):
    """(A records, B records), refusing a side with missing or extra records."""
    expected = load_run(run_root)["measured_records_per_configuration"]
    a = measured_metrics(run_root, "A", scene, configuration)
    b = measured_metrics(run_root, "B", scene, configuration)
    if not a or len(a) != expected or len(b) != expected:
        raise SystemExit(
            f"record count mismatch for {scene}/{configuration}: A={len(a)} B={len(b)}"
        )
    return a, b


def aggregate_rate(records):
    """Total bytes / total seconds, not the mean of per-record rates."""
    return sum(record["bytes"] for record in records) / sum(
        record["duration_seconds"] for record in records
    )


def mean_cpu(records):
    """Mean server CPU seconds per measured record."""
    return mean([record["server_cpu_seconds"] for record in records])


def latency_statistics(records, metric):
    """Pooled operation average and nearest-rank P95."""
    values = [value for record in records for value in record[metric]]

    return {"avg": mean(values), "p95": percentile(values, 95)}


def paired_wins(a, b, metric, *, statistic=None, higher_is_better=False):
    """Strict (A wins, B wins); ties count for neither side.

    A latency statistic is computed separately in each record, not from the pool.
    """
    if statistic is None:
        a_values = [record[metric] for record in a]
        b_values = [record[metric] for record in b]
    else:
        a_values = [latency_statistics([record], metric)[statistic] for record in a]
        b_values = [latency_statistics([record], metric)[statistic] for record in b]

    a_wins = sum(
        x > y if higher_is_better else x < y for x, y in zip(a_values, b_values)
    )
    b_wins = sum(
        y > x if higher_is_better else y < x for x, y in zip(a_values, b_values)
    )
    return a_wins, b_wins


def header(run):
    builds = run["builds"]
    sides = ", ".join(
        f"{side} = {builds[side]['label']} ({builds[side]['binary_identity']['sha256'][:12]})"
        for side in ("A", "B")
    )
    governors = ", ".join(
        f"{name}x{count}" for name, count in run["host"]["scaling_governors"].items()
    )
    return (
        f"{sides}; set={run['configuration_set']} "
        f"records={run['measured_records_per_configuration']}; governor {governors or 'unknown'}; "
        "+ means B is slower"
    )
