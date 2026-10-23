#!/usr/bin/env python3
"""Approximate top-down breakdown of frozen parser bench binaries on AMD Zen 3.

Zen 3 has no official top-down metric group, so this uses the closest counters:
  retiring  = ex_ret_ops / (6 * cycles)            (6-wide dispatch)
  frontend  = de_dis_uop_queue_empty_di0 / cycles   (cycles the op queue fed dispatch nothing)
  bad spec  = ex_ret_brn_misp * MISPREDICT_CYCLES / cycles
  backend   = the remainder, with the dispatch token-stall counters (overlapping) as its breakdown
Every counter is per benchmark iteration, through perf-stat.sh's uprobe normalization, so the
event groups measured in separate runs are comparable. Zen 3 has six core counters and the NMI
watchdog holds one, so each group stays at five hardware events to avoid multiplexing.

Usage: topdown.py <out-dir> <seconds> <filter> <label>=<bin>...
"""

import os
import subprocess
import sys
from archive_paths import output_path

MISPREDICT_CYCLES = 15
SCRIPT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "perf-stat.sh")

GROUPS = {
    "core": [
        "cycles:u",
        "ex_ret_ops:u",
        "instructions:u",
        "ex_ret_brn_misp:u",
        "de_dis_uop_queue_empty_di0:u",
    ],
    "memory": [
        "ls_bad_status2.stli_other:u",
        "L1-dcache-load-misses:u",
        "de_dis_dispatch_token_stalls2.retire_token_stall:u",
        "de_dis_dispatch_token_stalls1.load_queue_rsrc_stall:u",
        "de_dis_dispatch_token_stalls1.store_queue_rsrc_stall:u",
    ],
    "front": [
        "ic_fetch_stall.ic_stall_any:u",
        "op_cache_hit_miss.op_cache_miss:u",
        "op_cache_hit_miss.all_op_cache_accesses:u",
        "ic_tag_hit_miss.instruction_cache_miss:u",
    ],
    "back": [
        "de_dis_dispatch_token_stalls1.int_phy_reg_file_rsrc_stall:u",
        "de_dis_dispatch_token_stalls1.taken_brnch_buffer_rsrc:u",
        "de_dis_dispatch_token_stalls2.agsq_token_stall:u",
        "de_dis_dispatch_token_stalls1.int_sched_misc_token_stall:u",
    ],
}


def trace(message):
    print(f"[topdown] {message}", file=sys.stderr, flush=True)


def measure(out, seconds, filter_, pairs, group, events):
    directory = os.path.join(out, group)
    environment = dict(os.environ, EVENTS=",".join(events))
    command = ["bash", SCRIPT, directory, str(seconds), filter_, *pairs]
    trace(f"group={group} run: {' '.join(command)}")
    result = subprocess.run(command, env=environment, capture_output=True, text=True, timeout=235, check=False)
    with open(os.path.join(out, f"{group}.stderr"), "w") as log:
        log.write(result.stderr)
    if result.returncode != 0:
        trace(f"group={group} FAILED exit={result.returncode}; see {group}.stderr")
        raise SystemExit(1)
    lines = result.stdout.strip().splitlines()
    labels = lines[0].split()[2:]
    values = {label: {} for label in labels}
    for line in lines[1:]:
        fields = line.split()
        for label, value in zip(labels, fields[1:]):
            values[label][fields[0].removesuffix(":u")] = float(value)
    return values


def main():
    if len(sys.argv) < 5:
        print(__doc__, file=sys.stderr)
        raise SystemExit(2)
    out, seconds, filter_, pairs = str(output_path(sys.argv[1], 'topdown')), sys.argv[2], sys.argv[3], sys.argv[4:]
    os.makedirs(out, exist_ok=True)
    out = os.path.abspath(out)

    # Step 1: one perf-stat run per event group (five hardware events each, see the module docstring).
    merged = {}
    for group, events in GROUPS.items():
        for label, counters in measure(out, seconds, filter_, pairs, group, events).items():
            merged.setdefault(label, {}).update({f"{group}.{key}" if key == "iterations" else key: value for key, value in counters.items()})

    # Step 2: derive the approximate top-down shares from per-iteration counts.
    rows = []
    for label, c in merged.items():
        cycles = c["cycles"]
        retiring = c["ex_ret_ops"] / (6 * cycles)
        frontend = c["de_dis_uop_queue_empty_di0"] / cycles
        bad = c["ex_ret_brn_misp"] * MISPREDICT_CYCLES / cycles
        rows.append(
            (
                label,
                {
                    "cycles": cycles,
                    "IPC": c["instructions"] / cycles,
                    "UPC (ops/cycle)": c["ex_ret_ops"] / cycles,
                    "retiring %": 100 * retiring,
                    "frontend %": 100 * frontend,
                    "bad-spec % (est.)": 100 * bad,
                    "backend % (rest)": 100 * (1 - retiring - frontend - bad),
                    "STLI / kcycle": 1000 * c["ls_bad_status2.stli_other"] / cycles,
                    "retire-token stall %": 100 * c["de_dis_dispatch_token_stalls2.retire_token_stall"] / cycles,
                    "load-queue stall %": 100 * c["de_dis_dispatch_token_stalls1.load_queue_rsrc_stall"] / cycles,
                    "store-queue stall %": 100 * c["de_dis_dispatch_token_stalls1.store_queue_rsrc_stall"] / cycles,
                    "int-regfile stall %": 100 * c["de_dis_dispatch_token_stalls1.int_phy_reg_file_rsrc_stall"] / cycles,
                    "taken-branch buf stall %": 100 * c["de_dis_dispatch_token_stalls1.taken_brnch_buffer_rsrc"] / cycles,
                    "AGSQ stall %": 100 * c["de_dis_dispatch_token_stalls2.agsq_token_stall"] / cycles,
                    "int-sched misc stall %": 100 * c["de_dis_dispatch_token_stalls1.int_sched_misc_token_stall"] / cycles,
                    "ic fetch stall %": 100 * c["ic_fetch_stall.ic_stall_any"] / cycles,
                    "op-cache miss %": 100 * c["op_cache_hit_miss.op_cache_miss"] / max(c["op_cache_hit_miss.all_op_cache_accesses"], 1),
                    "ic miss / kinstr": 1000 * c["ic_tag_hit_miss.instruction_cache_miss"] / c["instructions"],
                    "mispredicts / iter": c["ex_ret_brn_misp"],
                    "STLI / iter": c["ls_bad_status2.stli_other"],
                    "L1D miss / iter": c["L1-dcache-load-misses"],
                },
            )
        )
    names = list(rows[0][1].keys())
    report = ["metric".ljust(26) + "".join(label.rjust(14) for label, _ in rows)]
    for name in names:
        report.append(name.ljust(26) + "".join(f"{metrics[name]:14.4g}" for _, metrics in rows))
    text = "\n".join(report)
    print(text)
    with open(os.path.join(out, "topdown.txt"), "w") as file:
        file.write(text + "\n")


if __name__ == "__main__":
    main()
