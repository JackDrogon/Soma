#!/usr/bin/env python3
"""Summarize the latency endpoints of one run-ab.py run.

Per endpoint: avg and nearest-rank P95 over each side's pooled measured
operations, B's change against A (+ means B is slower), and in how many paired
records A had the lower average. Endpoints whose configuration the run did not
capture are skipped (the slow-control set has only the control endpoint).

Usage: summarize-latency.py RUN_ROOT
"""

import sys
from statistics import fmean as mean

from ab_run import has_configuration, header, load_run, paired_metrics
from workload import percentile

ENDPOINTS = (
    ("latency", "output-resize-input-timer", "input_latency_ms"),
    ("latency", "output-resize-input-timer", "resize_latency_ms"),
    ("latency", "output-resize-input-timer", "timer_latency_ms"),
    ("slow-consumers", "pipe", "other_client_latency_ms"),
    ("slow-consumers", "control", "other_client_latency_ms"),
)


def main(argv=None):
    argv = sys.argv[1:] if argv is None else argv
    if len(argv) != 1:
        raise SystemExit(__doc__)
    run_root = argv[0]
    run = load_run(run_root)
    # Every configuration set has at least one of these endpoints.
    endpoints = [endpoint for endpoint in ENDPOINTS if has_configuration(run, *endpoint[:2])]

    print(header(run))
    print(f"{'endpoint':44s} {'A avg':>8s} {'B avg':>8s} {'Δavg%':>7s} {'A p95':>8s} {'B p95':>8s} {'Δp95%':>7s}  A faster")
    for scene, configuration, metric in endpoints:
        a_records, b_records = paired_metrics(run_root, scene, configuration)
        a_all = [value for record in a_records for value in record[metric]]
        b_all = [value for record in b_records for value in record[metric]]
        a_avg, b_avg = mean(a_all), mean(b_all)
        a_p95, b_p95 = percentile(a_all, 95), percentile(b_all, 95)
        a_wins = sum(mean(a[metric]) < mean(b[metric]) for a, b in zip(a_records, b_records))
        print(
            f"{configuration + '/' + metric:44s} {a_avg:8.3f} {b_avg:8.3f} {100 * (b_avg / a_avg - 1):+7.2f}"
            f" {a_p95:8.3f} {b_p95:8.3f} {100 * (b_p95 / a_p95 - 1):+7.2f}  {a_wins}/{len(a_records)}"
        )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
