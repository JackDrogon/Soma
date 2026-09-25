#!/usr/bin/env python3
"""Summarize the throughput endpoints of one run-ab.py run.

Per throughput configuration: aggregate throughput (total bytes / total seconds
over the measured records), mean server CPU seconds per record, peak sampled
server RSS, and in how many paired records A was faster; then the slow-pipe
other-client latency. "A +x%" means A is faster, i.e. B is slower.
Configurations the run did not capture are skipped.

Usage: summarize-throughput.py RUN_ROOT
"""

import sys
from statistics import fmean as mean

from ab_run import has_configuration, header, load_run, paired_metrics
from workload import percentile


def rate(records):
    return sum(record["bytes"] for record in records) / sum(record["duration_seconds"] for record in records)


def main(argv=None):
    argv = sys.argv[1:] if argv is None else argv
    if len(argv) != 1:
        raise SystemExit(__doc__)
    run_root = argv[0]
    run = load_run(run_root)
    configurations = [
        configuration
        for configuration in ("single-pane", "four-panes")
        if has_configuration(run, "throughput", configuration)
    ]
    if not configurations:
        raise SystemExit(f"run has no throughput configuration (set={run['configuration_set']})")

    print(header(run))
    for configuration in configurations:
        a, b = paired_metrics(run_root, "throughput", configuration)
        wins = sum(x["bytes_per_second"] > y["bytes_per_second"] for x, y in zip(a, b))
        a_cpu = mean([record["server_cpu_seconds"] for record in a])
        b_cpu = mean([record["server_cpu_seconds"] for record in b])
        a_rss = max(record["peak_server_rss_kb"] for record in a)
        b_rss = max(record["peak_server_rss_kb"] for record in b)
        print(
            f"{configuration:12s} throughput A {rate(a) / 1e6:7.2f} MB/s B {rate(b) / 1e6:7.2f} MB/s"
            f" (A {100 * (rate(a) / rate(b) - 1):+6.2f}%, A faster {wins}/{len(a)})"
            f"  server cpu A {a_cpu:.3f}s B {b_cpu:.3f}s  peak rss A {a_rss}KB B {b_rss}KB"
        )
    if has_configuration(run, "slow-consumers", "pipe"):
        a, b = paired_metrics(run_root, "slow-consumers", "pipe")
        a_all = [value for record in a for value in record["other_client_latency_ms"]]
        b_all = [value for record in b for value in record["other_client_latency_ms"]]
        a_p95, b_p95 = percentile(a_all, 95), percentile(b_all, 95)
        wins = sum(sum(x["other_client_latency_ms"]) < sum(y["other_client_latency_ms"]) for x, y in zip(a, b))
        print(
            f"slow pipe other client  A avg {mean(a_all):.3f} p95 {a_p95:.3f}  B avg {mean(b_all):.3f} p95 {b_p95:.3f}"
            f"  (B vs A {100 * (mean(b_all) / mean(a_all) - 1):+.2f}% / {100 * (b_p95 / a_p95 - 1):+.2f}%,"
            f" A faster {wins}/{len(a)})"
        )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
