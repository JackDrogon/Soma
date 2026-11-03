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

from ab_run import (
    aggregate_rate,
    has_configuration,
    header,
    latency_statistics,
    load_run,
    mean_cpu,
    paired_metrics,
    paired_wins,
)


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
        raise SystemExit(
            f"run has no throughput configuration (set={run['configuration_set']})"
        )

    print(header(run))
    for configuration in configurations:
        a, b = paired_metrics(run_root, "throughput", configuration)
        wins, _ = paired_wins(a, b, "bytes_per_second", higher_is_better=True)
        a_rate, b_rate = aggregate_rate(a), aggregate_rate(b)
        a_cpu, b_cpu = mean_cpu(a), mean_cpu(b)
        a_rss = max(record["peak_server_rss_kb"] for record in a)
        b_rss = max(record["peak_server_rss_kb"] for record in b)
        print(
            f"{configuration:12s} throughput A {a_rate / 1e6:7.2f} MB/s B {b_rate / 1e6:7.2f} MB/s"
            f" (A {100 * (a_rate / b_rate - 1):+6.2f}%, A faster {wins}/{len(a)})"
            f"  server cpu A {a_cpu:.3f}s B {b_cpu:.3f}s  peak rss A {a_rss}KB B {b_rss}KB"
        )
    if has_configuration(run, "slow-consumers", "pipe"):
        a, b = paired_metrics(run_root, "slow-consumers", "pipe")
        a_stats = latency_statistics(a, "other_client_latency_ms")
        b_stats = latency_statistics(b, "other_client_latency_ms")
        a_avg, b_avg = a_stats["avg"], b_stats["avg"]
        a_p95, b_p95 = a_stats["p95"], b_stats["p95"]
        wins, _ = paired_wins(a, b, "other_client_latency_ms", statistic="avg")
        print(
            f"slow pipe other client  A avg {a_avg:.3f} p95 {a_p95:.3f}  B avg {b_avg:.3f} p95 {b_p95:.3f}"
            f"  (B vs A {100 * (b_avg / a_avg - 1):+.2f}% / {100 * (b_p95 / a_p95 - 1):+.2f}%,"
            f" A faster {wins}/{len(a)})"
        )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
