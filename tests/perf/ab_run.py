"""Read one run-ab.py output directory for the summarizers."""

import json
from pathlib import Path


def load_run(run_root):
    """run.json of a completed capture; anything else is refused, never summarized."""
    run = json.loads((Path(run_root) / "run.json").read_text(encoding="utf-8"))
    if run.get("status") != "captured" or run.get("completed_records") != run.get("expected_records"):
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
            raise SystemExit(f"unexpected record {path}: warmup={sample.get('warmup')} outcome={sample.get('outcome')}")
        found.append((sample["index"], sample["metrics"]))
    return [metrics for _, metrics in sorted(found)]


def paired_metrics(run_root, scene, configuration):
    """(A records, B records), refusing a side with missing or extra records."""
    a = measured_metrics(run_root, "A", scene, configuration)
    b = measured_metrics(run_root, "B", scene, configuration)
    if not a or len(a) != len(b):
        raise SystemExit(f"record count mismatch for {scene}/{configuration}: A={len(a)} B={len(b)}")
    return a, b


def header(run):
    builds = run["builds"]
    sides = ", ".join(
        f"{side} = {builds[side]['label']} ({builds[side]['binary_identity']['sha256'][:12]})" for side in ("A", "B")
    )
    governors = ", ".join(f"{name}x{count}" for name, count in run["host"]["scaling_governors"].items())
    return (
        f"{sides}; set={run['configuration_set']} "
        f"records={run['measured_records_per_configuration']}; governor {governors or 'unknown'}; "
        "+ means B is slower"
    )
