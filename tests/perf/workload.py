#!/usr/bin/env python3
"""One bounded performance record (or the metadata capture) inside the test bwrap.

run-ab.py dispatches this driver once per record; the scenes, parameters and
timing boundaries below are the contract every stored number was measured with.
"""

import argparse
import fcntl
import hashlib
import importlib.util
import json
import math
import os
import select
import shlex
import signal
import struct
import subprocess
import sys
import time
import traceback
from contextlib import nullcontext
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PTY_HELPER_PATH = ROOT / "tests/e2e/check-pty.py"
WORKLOAD = ROOT / "tests/perf/pane_workload.py"
SAMPLE_COUNT = 5
WARMUP_COUNT = 1
WIDTH = 80
HEIGHT = 24
IDLE_SECONDS = 1.0
COMMAND_TIMEOUT_SECONDS = 3.0
THROUGHPUT_TOTAL_BYTES = 16 * 1024 * 1024
CONTROL_BYTES = 8 * 1024 * 1024
PIPE_BYTES = 1024 * 1024
OPERATION_COUNT = 20
TIMER_DELAY_SECONDS = 0.02
EVIDENCE_BUFFER_LIMIT = 8 * 1024 * 1024
TIMING_BOUNDARY_REVISION = "explicit-workload-ready-before-latency-v2"
POLICY = {
    "platform": "Linux x86_64",
    "term": "screen",
    "shell": "/bin/sh",
    "locale": "C.UTF-8",
    "terminal_columns": WIDTH,
    "terminal_rows": HEIGHT,
    "worker_count": 1,
    "warmup_records_per_configuration": WARMUP_COUNT,
    "measured_records_per_configuration": SAMPLE_COUNT,
    "idle_observation_seconds": IDLE_SECONDS,
    "throughput_total_bytes": THROUGHPUT_TOTAL_BYTES,
    "throughput_single_panes": 1,
    "throughput_multi_panes": 4,
    "slow_control_bytes": CONTROL_BYTES,
    "slow_pipe_consumer_bytes": PIPE_BYTES,
    "latency_operations_per_record": OPERATION_COUNT,
    "timer_requested_delay_seconds": TIMER_DELAY_SECONDS,
    "percentile_method": "nearest-rank over within-run operations",
    "dispersion_method": "range/median across five measured records",
    "noise_warning_percent": 10.0,
    "timing_boundary_revision": TIMING_BOUNDARY_REVISION,
    "timing_boundary": (
        "latency timing starts only after observed interactive workload readiness; "
        "command completion/reap or observed PTY marker/size precedes deferred evidence persistence"
    ),
}


def load_pty_helper():
    spec = importlib.util.spec_from_file_location("soma_check_pty", PTY_HELPER_PATH)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


PTY = load_pty_helper()
WORKLOAD_SPEC = importlib.util.spec_from_file_location("soma_pane_workload", WORKLOAD)
WORKLOAD_HELPER = importlib.util.module_from_spec(WORKLOAD_SPEC)
WORKLOAD_SPEC.loader.exec_module(WORKLOAD_HELPER)
WORKLOAD_READY_MARKER = WORKLOAD_HELPER.INTERACTIVE_READY_MARKER


def utc_now():
    return time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())


def percentile(values, percentage):
    ordered = sorted(values)
    if not ordered:
        return None
    index = max(0, math.ceil(len(ordered) * percentage / 100.0) - 1)
    return ordered[index]


def command_string(*argv):
    return shlex.join(str(value) for value in argv)


def cpu_snapshot():
    fields = Path("/proc/stat").read_text(encoding="ascii").splitlines()[0].split()[1:]
    values = [int(value) for value in fields]
    idle = values[3] + values[4]
    return {"total": sum(values), "idle": idle}


def host_snapshot():
    return {
        "utc": utc_now(),
        "loadavg": list(os.getloadavg()),
        "cpu": cpu_snapshot(),
    }


def host_busy_percent(before, after):
    total = after["cpu"]["total"] - before["cpu"]["total"]
    idle = after["cpu"]["idle"] - before["cpu"]["idle"]
    return 0.0 if total <= 0 else 100.0 * (total - idle) / total


def parse_proc_status_fields(status_text, expected):
    values = {}
    for line in status_text.splitlines():
        name, separator, raw_value = line.partition(":")
        if not separator or name not in expected:
            continue
        parts = raw_value.split()
        output_name, unit = expected[name]
        if len(parts) != 1 + bool(unit) or (unit and parts[1] != unit):
            raise ValueError(f"invalid /proc status {name} value: {raw_value.strip()!r}")
        try:
            value = int(parts[0])
        except ValueError as error:
            raise ValueError(
                f"invalid /proc status {name} value: {raw_value.strip()!r}"
            ) from error
        if value < 0:
            raise ValueError(f"negative /proc status {name} value: {value}")
        values[output_name] = value

    missing = sorted(name for name, (key, _) in expected.items() if key not in values)
    if missing:
        raise ValueError(f"missing /proc status fields: {', '.join(missing)}")
    return values


def parse_proc_status_memory(status_text):
    return parse_proc_status_fields(
        status_text,
        {"VmRSS": ("rss_kb", "kB"), "VmHWM": ("vm_hwm_kb", "kB")},
    )


def parse_proc_status(status_text):
    return parse_proc_status_fields(
        status_text,
        {
            "VmRSS": ("rss_kb", "kB"),
            "VmHWM": ("vm_hwm_kb", "kB"),
            "voluntary_ctxt_switches": (
                "voluntary_context_switches_snapshot",
                None,
            ),
            "nonvoluntary_ctxt_switches": (
                "nonvoluntary_context_switches_snapshot",
                None,
            ),
        },
    )


def read_proc_stat_fields(proc):
    stat_text = (proc / "stat").read_text(encoding="ascii")
    return stat_text[stat_text.rfind(")") + 2 :].split()


def process_placement_snapshot(pid):
    proc = Path("/proc") / str(pid)
    sampled_monotonic_ns = time.monotonic_ns()
    fields = read_proc_stat_fields(proc)
    status = parse_proc_status((proc / "status").read_text(encoding="ascii"))
    return {
        "pid": pid,
        "pid_namespace_snapshot": os.readlink(proc / "ns/pid"),
        "thread_ids_snapshot": sorted(int(item.name) for item in (proc / "task").iterdir()),
        "sampled_monotonic_ns": sampled_monotonic_ns,
        "last_processor_snapshot": int(fields[36]),
        "leader_task_voluntary_context_switches_snapshot": status[
            "voluntary_context_switches_snapshot"
        ],
        "leader_task_nonvoluntary_context_switches_snapshot": status[
            "nonvoluntary_context_switches_snapshot"
        ],
    }


def process_placement_observation(before, after):
    if before["pid"] != after["pid"]:
        raise ValueError(f"placement PID changed: {before['pid']} != {after['pid']}")
    voluntary_delta = (
        after["leader_task_voluntary_context_switches_snapshot"]
        - before["leader_task_voluntary_context_switches_snapshot"]
    )
    nonvoluntary_delta = (
        after["leader_task_nonvoluntary_context_switches_snapshot"]
        - before["leader_task_nonvoluntary_context_switches_snapshot"]
    )
    if voluntary_delta < 0 or nonvoluntary_delta < 0:
        raise ValueError("process context-switch counters decreased")
    keys = (
        "pid",
        "pid_namespace_snapshot",
        "thread_ids_snapshot",
        "sampled_monotonic_ns",
        "last_processor_snapshot",
        "leader_task_voluntary_context_switches_snapshot",
        "leader_task_nonvoluntary_context_switches_snapshot",
    )
    return {
        "source": "/proc PID stat/status leader-task point snapshots",
        "last_processor_is_point_snapshot_not_cpu_residency": True,
        "start": {key: before.get(key) for key in keys},
        "end": {key: after.get(key) for key in keys},
        "leader_task_voluntary_context_switches_delta": voluntary_delta,
        "leader_task_nonvoluntary_context_switches_delta": nonvoluntary_delta,
    }


def process_snapshot(pid):
    proc = Path("/proc") / str(pid)
    placement = process_placement_snapshot(pid)
    fields = read_proc_stat_fields(proc)
    ticks = os.sysconf("SC_CLK_TCK")
    memory = parse_proc_status_memory((proc / "status").read_text(encoding="ascii"))
    targets = []
    for fd in (proc / "fd").iterdir():
        try:
            targets.append(os.readlink(fd))
        except FileNotFoundError:
            continue
    return {
        "pid": pid,
        **placement,
        "cpu_seconds": (int(fields[11]) + int(fields[12])) / ticks,
        **memory,
        "fd_count": len(targets),
        "fd_classes": {
            "eventpoll": sum("anon_inode:[eventpoll]" in item for item in targets),
            "eventfd": sum("anon_inode:[eventfd]" in item for item in targets),
            "pipe": sum(item.startswith("pipe:[") for item in targets),
            "socket": sum(item.startswith("socket:[") for item in targets),
            "pty": sum(item.startswith("/dev/pts/") for item in targets),
            "other": sum(
                not (
                    "anon_inode:[eventpoll]" in item
                    or "anon_inode:[eventfd]" in item
                    or item.startswith(("pipe:[", "socket:[", "/dev/pts/"))
                )
                for item in targets
            ),
        },
        "fd_targets": sorted(targets),
    }


def duration_ms(function, clock=time):
    started = clock.monotonic_ns()
    result = function()
    completed = getattr(result, "completed_monotonic_ns", clock.monotonic_ns())
    return (completed - started) / 1_000_000.0, result


class Sample:
    def __init__(self, binary, scene_dir, scene, configuration, index, warmup):
        self.binary = binary
        self.scene = scene
        self.configuration = configuration
        self.index = index
        self.warmup = warmup
        name = f"{configuration}-{'warmup' if warmup else f'record-{index:02d}'}"
        self.path = scene_dir / name
        self.path.mkdir()
        socket = Path("/tmp/work/sockets") / f"{scene}-{configuration}-{index}"
        self.check = PTY.Check(
            binary,
            socket,
            self.path,
            evidence_buffer_limit=EVIDENCE_BUFFER_LIMIT,
        )
        self.check.server_may_be_owned = True
        self.external_processes = []
        self.server_placement_before = None

    def tmux(self, label, *args, timeout=COMMAND_TIMEOUT_SECONDS, check=True):
        return self.check.run_tmux(label, *args, timeout=timeout, check=check)

    def server_pid(self, target="=bench:"):
        return int(
            self.tmux("server-pid", "display-message", "-p", "-t", target, "#{pid}")
            .decode("ascii")
            .strip()
        )

    def create_session(self, pane_command):
        self.tmux(
            "new-session",
            "new-session",
            "-d",
            "-s",
            "bench",
            "-x",
            str(WIDTH),
            "-y",
            str(HEIGHT),
            pane_command,
        )
        self.tmux("status-off", "set-option", "-t", "=bench:", "status", "off")
        self.server_placement_before = process_placement_snapshot(self.server_pid())

    def server_placement_observation(self):
        if self.server_placement_before is None:
            return None
        after = process_placement_snapshot(self.server_placement_before["pid"])
        return process_placement_observation(self.server_placement_before, after)

    def add_windows(self, count, pane_command):
        for number in range(1, count):
            self.tmux(
                f"new-window-{number}",
                "new-window",
                "-d",
                "-t",
                "=bench:",
                pane_command,
            )

    def cleanup(self):
        errors = []
        for process in self.external_processes:
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=0.5)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait(timeout=0.5)
            if process.stdin:
                process.stdin.close()
            if process.stdout:
                process.stdout.close()
        errors.extend(self.check.cleanup())
        return errors


def aggregate_processes(pids):
    snapshots = [process_snapshot(pid) for pid in pids]
    return {
        "rss_kb": sum(item["rss_kb"] for item in snapshots),
        "fd_count": sum(item["fd_count"] for item in snapshots),
        "cpu_seconds": sum(item["cpu_seconds"] for item in snapshots),
        "processes": snapshots,
    }


def throughput_memory_metrics(sampled_peak_rss_kb, final_server_snapshot):
    """Keep sampled VmRSS separate from lifetime VmHWM at the final snapshot."""
    return {
        "peak_server_rss_kb": sampled_peak_rss_kb,
        "kernel_peak_server_rss_kb": final_server_snapshot["vm_hwm_kb"],
    }


def idle_measurement(sample, count):
    pane_command = "exec sleep 120"
    sample.create_session(pane_command)
    sample.add_windows(count, pane_command)
    clients = []
    for number in range(count):
        client = sample.check.spawn_attached(f"idle-{number:02d}", "=bench:", HEIGHT, WIDTH)
        clients.append(client)
        sample.check.wait_attached(client, "bench")

    server_pid = sample.server_pid()
    client_pids = [client.process.pid for client in clients]
    before_host = host_snapshot()
    before_server = process_snapshot(server_pid)
    before_clients = aggregate_processes(client_pids)
    time.sleep(IDLE_SECONDS)
    after_server = process_snapshot(server_pid)
    after_clients = aggregate_processes(client_pids)
    after_host = host_snapshot()
    return {
        "pane_count": count,
        "idle_client_count": count,
        "observation_seconds": IDLE_SECONDS,
        "server": after_server,
        "clients": after_clients,
        "server_cpu_percent": 100.0
        * (after_server["cpu_seconds"] - before_server["cpu_seconds"])
        / IDLE_SECONDS,
        "client_cpu_percent": 100.0
        * (after_clients["cpu_seconds"] - before_clients["cpu_seconds"])
        / IDLE_SECONDS,
        "host_busy_percent": host_busy_percent(before_host, after_host),
        "host_before": before_host,
        "host_after": after_host,
        "internal_registry_count": None,
        "internal_buffer_count": None,
    }


def pane_emit_command(byte_count, gate, interval=0.0):
    return command_string(
        "/usr/bin/python3",
        WORKLOAD,
        "emit",
        "--bytes",
        byte_count,
        "--chunk-bytes",
        65536,
        "--interval-seconds",
        interval,
        "--gate",
        gate,
    )


def panes_dead_observation(sample, expected):
    command_output = sample.tmux(
        "pane-state",
        "list-panes",
        "-a",
        "-F",
        "#{pane_dead}",
    )
    output = command_output.decode("ascii")
    states = output.splitlines()
    dead = len(states) == expected and all(state == "1" for state in states)
    return dead, command_output.completed_monotonic_ns


def all_panes_dead(sample, expected):
    dead, _ = panes_dead_observation(sample, expected)
    return dead


def throughput_measurement(sample, pane_count):
    gate = sample.path / "start.gate"
    bytes_per_pane = THROUGHPUT_TOTAL_BYTES // pane_count
    command = pane_emit_command(bytes_per_pane, gate)
    sample.create_session(command)
    sample.add_windows(pane_count, command)
    sample.tmux("remain-on-exit", "set-option", "-g", "remain-on-exit", "on")
    server_pid = sample.server_pid()
    before = process_snapshot(server_pid)
    before_host = host_snapshot()
    peak_rss_kb = before["rss_kb"]
    started_ns = time.monotonic_ns()
    deadline = time.monotonic() + 20.0
    completed_ns = None
    with sample.check.deferred_evidence():
        gate.touch()
        while True:
            dead, observed_ns = panes_dead_observation(sample, pane_count)
            if dead:
                completed_ns = observed_ns
                break
            peak_rss_kb = max(peak_rss_kb, process_snapshot(server_pid)["rss_kb"])
            if time.monotonic() >= deadline:
                raise TimeoutError("fixed-byte pane output did not finish")
            time.sleep(0.005)
        after = process_snapshot(server_pid)
        after_host = host_snapshot()
    elapsed = (completed_ns - started_ns) / 1_000_000_000.0
    peak_rss_kb = max(peak_rss_kb, after["rss_kb"])
    return {
        "pane_count": pane_count,
        "bytes": THROUGHPUT_TOTAL_BYTES,
        "duration_seconds": elapsed,
        "bytes_per_second": THROUGHPUT_TOTAL_BYTES / elapsed,
        "server_cpu_seconds": after["cpu_seconds"] - before["cpu_seconds"],
        **throughput_memory_metrics(peak_rss_kb, after),
        "host_busy_percent": host_busy_percent(before_host, after_host),
        "internal_buffer_count": None,
    }


def pending_pipe_bytes(fd):
    return struct.unpack("I", fcntl.ioctl(fd, 0x541B, struct.pack("I", 0)))[0]


def read_nonblocking(fd, buffer, limit=256 * 1024):
    read_bytes = 0
    while True:
        try:
            chunk = os.read(fd, 65536)
        except BlockingIOError:
            break
        if not chunk:
            break
        read_bytes += len(chunk)
        buffer.extend(chunk)
        if len(buffer) > limit:
            del buffer[:-limit]
    return read_bytes


def ping_latencies(
    sample, count=OPERATION_COUNT, delay=0.04, defer_evidence=True
):
    latencies = []
    evidence_window = (
        sample.check.deferred_evidence() if defer_evidence else nullcontext()
    )
    with evidence_window:
        for number in range(count):
            elapsed, _ = duration_ms(
                lambda number=number: sample.tmux(
                    f"responsiveness-{number:02d}",
                    "display-message",
                    "-p",
                    "-t",
                    "=bench:",
                    "responsive",
                ),
                clock=sample.check.clock,
            )
            latencies.append(elapsed)
            if delay:
                time.sleep(delay)
    return latencies


def slow_control_measurement(sample):
    gate = sample.path / "start.gate"
    sample.create_session(pane_emit_command(CONTROL_BYTES, gate, interval=0.02))
    sample.tmux("remain-on-exit", "set-option", "-g", "remain-on-exit", "on")
    pane_id = (
        sample.tmux("pane-id", "display-message", "-p", "-t", "=bench:", "#{pane_id}")
        .decode("ascii")
        .strip()
    )
    process = subprocess.Popen(
        [
            str(sample.binary),
            "-S",
            sample.check.socket,
            "-f",
            "/dev/null",
            "-C",
            "attach-session",
            "-t",
            "=bench:",
        ],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
    )
    sample.external_processes.append(process)
    os.set_blocking(process.stdout.fileno(), False)
    deadline = time.monotonic() + 3.0
    while time.monotonic() < deadline:
        clients = sample.tmux("wait-control-client", "list-clients", "-F", "#{client_pid}")
        if str(process.pid).encode() in clients.splitlines():
            break
        time.sleep(0.01)
    else:
        raise TimeoutError("control client did not attach")
    process.stdin.write(f"refresh-client -A '{pane_id}:pause'\n".encode())
    process.stdin.flush()
    setup_output = bytearray()
    pause_marker = f"%pause {pane_id}".encode()
    deadline = time.monotonic() + 3.0
    while pause_marker not in setup_output and time.monotonic() < deadline:
        read_nonblocking(process.stdout.fileno(), setup_output)
        time.sleep(0.005)
    if pause_marker not in setup_output:
        raise TimeoutError("explicit control pause notification was not observed")
    process.stdin.write(f"refresh-client -A '{pane_id}:continue'\n".encode())
    process.stdin.flush()
    continue_marker = f"%continue {pane_id}".encode()
    deadline = time.monotonic() + 3.0
    while continue_marker not in setup_output and time.monotonic() < deadline:
        read_nonblocking(process.stdout.fileno(), setup_output)
        time.sleep(0.005)
    if continue_marker not in setup_output:
        raise TimeoutError("explicit control continue notification was not observed")
    (sample.path / "control-setup-notifications.raw").write_bytes(bytes(setup_output))
    pause_observed = True
    continue_observed = True
    gate.touch()
    pipe_pending = []
    latencies = []
    with sample.check.deferred_evidence():
        for number in range(OPERATION_COUNT):
            pipe_pending.append(pending_pipe_bytes(process.stdout.fileno()))
            latencies.extend(
                ping_latencies(sample, 1, delay=0.04, defer_evidence=False)
            )
        time.sleep(0.4)
        pipe_pending.append(pending_pipe_bytes(process.stdout.fileno()))

    transcript = bytearray(setup_output)
    total_read = 0
    deadline = time.monotonic() + 3.0
    while time.monotonic() < deadline:
        total_read += read_nonblocking(process.stdout.fileno(), transcript)
        if all_panes_dead(sample, 1) and pending_pipe_bytes(process.stdout.fileno()) == 0:
            break
        time.sleep(0.005)
    (sample.path / "control-notifications.tail").write_bytes(bytes(transcript))
    if not pause_observed or not continue_observed:
        raise RuntimeError(
            f"control pause/continue not observed: pause={pause_observed} continue={continue_observed}"
        )
    return {
        "producer_bytes": CONTROL_BYTES,
        "pause_after_seconds": None,
        "pause_observed": pause_observed,
        "continue_observed": continue_observed,
        "automatic_watermark_pause_observable": None,
        "control_stdout_pipe_pending_bytes_max": max(pipe_pending),
        "control_stream_bytes_drained": total_read,
        "other_client_latency_ms": latencies,
        "other_client_p95_ms": percentile(latencies, 95),
        "internal_control_queue_bytes": None,
        "internal_buffer_count": None,
    }


def slow_pipe_measurement(sample):
    gate = sample.path / "start.gate"
    sample.create_session(pane_emit_command(PIPE_BYTES, gate))
    sample.tmux("remain-on-exit", "set-option", "-g", "remain-on-exit", "on")
    pane_id = (
        sample.tmux("pane-id", "display-message", "-p", "-t", "=bench:", "#{pane_id}")
        .decode("ascii")
        .strip()
    )
    consumer_output = sample.path / "pipe-consumer.json"
    progress = sample.path / "pipe-consumer.progress"
    consumer = command_string(
        "/usr/bin/python3",
        WORKLOAD,
        "consume",
        "--chunk-bytes",
        4096,
        "--interval-seconds",
        0.005,
        "--progress",
        progress,
        "--output",
        consumer_output,
    )
    sample.tmux("pipe-open", "pipe-pane", "-O", "-t", pane_id, consumer)
    gate.touch()
    latencies = ping_latencies(sample, OPERATION_COUNT, delay=0.03)
    deadline = time.monotonic() + 10.0
    while not all_panes_dead(sample, 1):
        if time.monotonic() >= deadline:
            raise TimeoutError("pipe source pane did not finish")
        time.sleep(0.01)
    sample.tmux("pipe-close", "pipe-pane", "-t", pane_id, check=False)
    deadline = time.monotonic() + 10.0
    while not consumer_output.exists():
        if time.monotonic() >= deadline:
            raise TimeoutError("slow pipe consumer did not finish")
        time.sleep(0.01)
    consumer_result = json.loads(consumer_output.read_text(encoding="utf-8"))
    if consumer_result["bytes"] != PIPE_BYTES:
        raise RuntimeError(
            f"pipe consumer byte mismatch: {consumer_result['bytes']} != {PIPE_BYTES}"
        )
    return {
        "producer_bytes": PIPE_BYTES,
        "consumer_bytes": consumer_result["bytes"],
        "consumer_duration_seconds": consumer_result["duration_seconds"],
        "other_client_latency_ms": latencies,
        "other_client_p95_ms": percentile(latencies, 95),
        "watermark_stop_resume_observable": None,
        "internal_pipe_queue_bytes": None,
        "internal_buffer_count": None,
    }


def wait_option(sample, option, expected, timeout=2.0):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        command_output = sample.tmux(
            "wait-option",
            "show-options",
            "-gqv",
            option,
            check=False,
        )
        output = command_output.decode("utf-8", "replace").strip()
        if output == expected:
            return command_output.completed_monotonic_ns
        time.sleep(0.002)
    raise TimeoutError(f"option did not reach {expected}: {option}")


def delayed_set_option_command(sample, option, value):
    return command_string(
        sample.binary,
        "-S",
        sample.check.socket,
        "-f",
        "/dev/null",
        "set-option",
        "-g",
        option,
        value,
    )


def lifecycle_measurement(sample):
    sample.create_session("exec sleep 120")
    server_pid = sample.server_pid()
    baseline = process_snapshot(server_pid)
    iterations = 20
    with sample.check.deferred_evidence():
        for number in range(iterations):
            pane_id = (
                sample.tmux(
                    f"pane-create-{number:02d}",
                    "split-window",
                    "-d",
                    "-P",
                    "-F",
                    "#{pane_id}",
                    "-t",
                    "=bench:",
                    "exec sleep 120",
                )
                .decode("ascii")
                .strip()
            )
            sample.tmux(f"pane-kill-{number:02d}", "kill-pane", "-t", pane_id)
    with sample.check.deferred_evidence():
        for number in range(iterations):
            sample.tmux(f"job-{number:02d}", "run-shell", "/bin/true")
    with sample.check.deferred_evidence():
        for number in range(iterations):
            sample.tmux(
                f"peer-{number:02d}",
                "display-message",
                "-p",
                "-t",
                "=bench:",
                "peer",
            )
    final_option = "@timer-final"
    with sample.check.deferred_evidence():
        for number in range(iterations):
            option = final_option if number == iterations - 1 else f"@timer-{number:02d}"
            sample.tmux(
                f"timer-{number:02d}",
                "run-shell",
                "-d",
                "0.01",
                delayed_set_option_command(sample, option, "done"),
            )
        wait_option(sample, final_option, "done")

    observations = []
    deadline = time.monotonic() + 2.0
    while True:
        current = process_snapshot(server_pid)
        observations.append(current["fd_count"])
        if current["fd_count"] == baseline["fd_count"]:
            break
        if time.monotonic() >= deadline:
            break
        time.sleep(0.01)
    end = process_snapshot(server_pid)
    return {
        "iterations_per_resource": iterations,
        "pane_create_destroy_count": iterations,
        "job_count": iterations,
        "transient_peer_count": iterations,
        "timer_count": iterations,
        "baseline_server_fd_count": baseline["fd_count"],
        "end_server_fd_count": end["fd_count"],
        "server_fd_delta": end["fd_count"] - baseline["fd_count"],
        "fd_returned_to_baseline": end["fd_count"] == baseline["fd_count"],
        "fd_settle_observations": observations,
        "baseline_fd_targets": baseline["fd_targets"],
        "end_fd_targets": end["fd_targets"],
        "internal_registry_count": None,
        "internal_buffer_count": None,
    }


def read_client_until(client, marker, timeout, clock=None):
    clock = clock or client.check.clock
    deadline = clock.monotonic() + timeout
    recent = bytearray()
    while clock.monotonic() < deadline:
        readable, _, _ = select.select([client.master_fd], [], [], 0.01)
        if not readable:
            continue
        try:
            chunk = os.read(client.master_fd, 65536)
        except BlockingIOError:
            continue
        if not chunk:
            break
        client.transcript_bytes += len(chunk)
        if client.transcript_bytes > PTY.TRANSCRIPT_LIMIT:
            raise PTY.CheckFailure("latency PTY transcript exceeded helper limit")
        recent.extend(chunk)
        if len(recent) > 64 * 1024:
            del recent[: -64 * 1024]
        observed_ns = clock.monotonic_ns() if marker in recent else None
        client.transcript.write(chunk)
        if observed_ns is not None:
            return observed_ns
    raise TimeoutError(f"PTY marker not observed: {marker!r}")


def latency_measurement(sample):
    command = command_string(
        "/usr/bin/python3",
        WORKLOAD,
        "interactive",
        "--duration-seconds",
        20,
        "--chunk-bytes",
        64,
        "--interval-seconds",
        0.005,
    )
    sample.create_session(command)
    client = sample.check.spawn_attached("latency", "=bench:", HEIGHT, WIDTH)
    sample.check.wait_attached(client, "bench")
    client.wait_raw()
    read_client_until(client, WORKLOAD_READY_MARKER, 1.0)
    sample.tmux(
        "window-size-latest",
        "set-window-option",
        "-t",
        "=bench:",
        "window-size",
        "latest",
    )

    input_latencies = []
    with sample.check.deferred_evidence():
        for number in range(OPERATION_COUNT):
            token = f"input-{number:02d}-{sample.index}".encode()
            marker = b"ACK:" + token
            started = time.monotonic_ns()
            client.write(token + b"\n", f"latency-input-{number:02d}")
            observed_ns = read_client_until(client, marker, 1.0)
            input_latencies.append((observed_ns - started) / 1_000_000.0)

    resize_latencies = []
    with sample.check.deferred_evidence():
        for number in range(OPERATION_COUNT):
            rows = 31 if number % 2 == 0 else 24
            columns = 97 if number % 2 == 0 else 80
            started = time.monotonic_ns()
            client.set_winsize(rows, columns)
            client.send_signal(signal.SIGWINCH)
            deadline = time.monotonic() + 1.0
            while True:
                output = sample.tmux(
                    f"resize-observe-{number:02d}",
                    "display-message",
                    "-p",
                    "-t",
                    "=bench:",
                    "#{window_width}x#{window_height}",
                )
                observed = output.decode("ascii").strip()
                if observed == f"{columns}x{rows}":
                    completed_ns = output.completed_monotonic_ns
                    break
                if time.monotonic() >= deadline:
                    raise TimeoutError(f"resize did not propagate: {observed}")
                time.sleep(0.002)
            resize_latencies.append((completed_ns - started) / 1_000_000.0)

    timer_latencies = []
    with sample.check.deferred_evidence():
        for number in range(OPERATION_COUNT):
            option = f"@latency-timer-{number:02d}"
            started = time.monotonic_ns()
            sample.tmux(
                f"timer-start-{number:02d}",
                "run-shell",
                "-d",
                str(TIMER_DELAY_SECONDS),
                delayed_set_option_command(sample, option, "done"),
            )
            observed_ns = wait_option(sample, option, "done", timeout=1.0)
            timer_latencies.append((observed_ns - started) / 1_000_000.0)

    return {
        "sustained_output_bytes_per_second_nominal": 64 / 0.005,
        "input_latency_ms": input_latencies,
        "input_p95_ms": percentile(input_latencies, 95),
        "resize_latency_ms": resize_latencies,
        "resize_p95_ms": percentile(resize_latencies, 95),
        "timer_requested_ms": TIMER_DELAY_SECONDS * 1000.0,
        "timer_latency_ms": timer_latencies,
        "timer_p95_ms": percentile(timer_latencies, 95),
        "timer_overshoot_p95_ms": percentile(
            [value - TIMER_DELAY_SECONDS * 1000.0 for value in timer_latencies], 95
        ),
        "operation_count_each": OPERATION_COUNT,
        "starvation_observed": False,
    }


SCENES = {
    "idle": [("panes-clients-1", lambda sample: idle_measurement(sample, 1)),
             ("panes-clients-8", lambda sample: idle_measurement(sample, 8)),
             ("panes-clients-32", lambda sample: idle_measurement(sample, 32))],
    "throughput": [("single-pane", lambda sample: throughput_measurement(sample, 1)),
                   ("four-panes", lambda sample: throughput_measurement(sample, 4))],
    "slow-consumers": [("control", slow_control_measurement),
                       ("pipe", slow_pipe_measurement)],
    "lifecycle": [("pane-job-peer-timer", lifecycle_measurement)],
    "latency": [("output-resize-input-timer", latency_measurement)],
}


def configuration_function(scene, configuration):
    for candidate, function in SCENES[scene]:
        if candidate == configuration:
            return function
    raise ValueError(f"configuration {configuration!r} does not belong to scene {scene!r}")


def run_one(
    binary,
    scene_dir,
    scene,
    configuration,
    function,
    index,
    warmup,
    dispatch=None,
):
    sample = Sample(binary, scene_dir, scene, configuration, index, warmup)
    driver_placement_before = process_placement_snapshot(os.getpid())
    started_unix_ns = time.time_ns()
    started_monotonic_ns = time.monotonic_ns()
    record = {
        "scene": scene,
        "configuration": configuration,
        "index": index,
        "warmup": warmup,
        "started": utc_now(),
        "outcome": "failed",
    }
    if dispatch is not None:
        record["dispatch"] = dispatch
    try:
        sample.check.trace(
            "measurement-start",
            scene=scene,
            configuration=configuration,
            index=index,
            warmup=warmup,
        )
        record["metrics"] = function(sample)
        record["outcome"] = "passed"
    except BaseException as error:  # noqa: BLE001 - retain unexpected sample failures.
        record["error"] = f"{type(error).__name__}: {error}"
        (sample.path / "error.log").write_text(traceback.format_exc(), encoding="utf-8")
        sample.check.trace("measurement-failure", error=record["error"])
    finally:
        measurement_finished_monotonic_ns = time.monotonic_ns()
        measurement_finished_unix_ns = time.time_ns()
        evidence_flush_errors = []
        try:
            sample.check.flush_evidence()
        except BaseException as error:  # noqa: BLE001 - report deferred write failures.
            evidence_flush_errors.append(f"before-cleanup: {type(error).__name__}: {error}")
        try:
            driver_placement_after = process_placement_snapshot(os.getpid())
            server_observation = sample.server_placement_observation()
            if server_observation is not None:
                server_observation["window_semantics"] = (
                    "initial session created through measurement return; may include later setup"
                )
            record["placement_observation"] = {
                "driver": process_placement_observation(
                    driver_placement_before, driver_placement_after
                ),
                "server": server_observation,
            }
        except BaseException as error:  # noqa: BLE001 - retain observation failures.
            record["placement_observation_error"] = f"{type(error).__name__}: {error}"
            record["outcome"] = "failed"
        try:
            cleanup_errors = sample.cleanup()
        except BaseException as error:  # noqa: BLE001 - still write the sample receipt.
            cleanup_errors = [f"{type(error).__name__}: {error}"]
        if cleanup_errors:
            record["cleanup_errors"] = cleanup_errors
            record["outcome"] = "failed"
        try:
            sample.check.flush_evidence()
        except BaseException as error:  # noqa: BLE001 - report every final write failure.
            evidence_flush_errors.append(f"after-cleanup: {type(error).__name__}: {error}")
        if evidence_flush_errors:
            record["evidence_flush_errors"] = evidence_flush_errors
            record["outcome"] = "failed"
        record["duration_seconds"] = (
            measurement_finished_monotonic_ns - started_monotonic_ns
        ) / 1_000_000_000.0
        record["finished"] = utc_now()
        record["timing_identity"] = {
            "boundary_revision": TIMING_BOUNDARY_REVISION,
            "clock_domains_are_not_interchangeable": True,
            "started_unix_ns": started_unix_ns,
            "finished_unix_ns": measurement_finished_unix_ns,
            "started_monotonic_ns": started_monotonic_ns,
            "finished_monotonic_ns": measurement_finished_monotonic_ns,
            "elapsed_monotonic_ns": (
                measurement_finished_monotonic_ns - started_monotonic_ns
            ),
        }
        (sample.path / "sample.json").write_text(
            json.dumps(record, indent=2, sort_keys=True) + "\n", encoding="utf-8"
        )
    return record


def run_metadata(args):
    if any(args.evidence.iterdir()):
        raise RuntimeError(f"metadata evidence directory is not empty: {args.evidence}")
    version = subprocess.run(
        [str(args.binary), "-V"],
        check=True,
        capture_output=True,
        timeout=3.0,
    )
    digest = hashlib.sha256(args.binary.read_bytes()).hexdigest()
    metadata = {
        "captured": utc_now(),
        "binary": str(args.binary),
        "binary_sha256": digest,
        "binary_bytes": args.binary.stat().st_size,
        "binary_mode": oct(args.binary.stat().st_mode & 0o777),
        "version_stdout": version.stdout.decode("utf-8", "replace"),
        "version_stderr": version.stderr.decode("utf-8", "replace"),
        "version_exit_status": version.returncode,
        "uname": list(os.uname()),
        "environment": {
            name: os.environ.get(name)
            for name in ("TERM", "SHELL", "LANG", "LC_ALL", "LC_CTYPE", "BENCH_WORKERS")
        },
        "python": sys.version,
        "host": host_snapshot(),
        "record_observation_schema": {
            "timing_identity": "wall-clock identity plus same-clock monotonic interval",
            "timing_boundary_revision": TIMING_BOUNDARY_REVISION,
            "last_processor_snapshot": "point-in-time /proc stat field 39; not CPU residency",
            "context_switch_deltas": "leader-task differences between two /proc status point snapshots",
            "hardware_counters": "not collected; perf-stat remains separate diagnostic sampling",
        },
    }
    (args.evidence / "measurement-policy.json").write_text(
        json.dumps(POLICY, indent=2, sort_keys=True) + "\n", encoding="utf-8"
    )
    (args.evidence / "environment.json").write_text(
        json.dumps(metadata, indent=2, sort_keys=True) + "\n", encoding="utf-8"
    )
    print(json.dumps(metadata, sort_keys=True))
    return 0


def summarize_scene_records(scene, records):
    return {
        "scene": scene,
        "records": len(records),
        "passed": sum(record["outcome"] == "passed" for record in records),
        "failed": sum(record["outcome"] != "passed" for record in records),
    }


def write_scene_summary(scene_dir, scene):
    records = [
        json.loads(line)
        for line in (scene_dir / "samples.jsonl").read_text(encoding="utf-8").splitlines()
    ]
    summary = summarize_scene_records(scene, records)
    (scene_dir / "scene-summary.json").write_text(
        json.dumps(summary, indent=2, sort_keys=True) + "\n", encoding="utf-8"
    )
    return summary


def run_record(args):
    scene_dir = args.evidence / args.scene
    scene_dir.mkdir(exist_ok=True)
    function = configuration_function(args.scene, args.configuration)
    dispatch = {
        "record_id": f"pair-{args.pair_index:03d}-{args.variant}",
        "variant": args.variant,
        "pair_index": args.pair_index,
        "pair_position": args.pair_position,
        "pair_first_variant": args.pair_first_variant,
        "schedule_ordinal": args.schedule_ordinal,
        "previous_schedule_ordinal": (
            args.schedule_ordinal - 1 if args.schedule_ordinal > 1 else None
        ),
        "quiet_gate_receipt": {
            "id": args.quiet_gate_id,
            "finished_monotonic_ns": args.quiet_gate_finished_monotonic_ns,
            "meaning": "pre-pair observation receipt, not proof of an idle host",
        },
    }
    record = run_one(
        args.binary,
        scene_dir,
        args.scene,
        args.configuration,
        function,
        args.index,
        args.warmup,
        dispatch=dispatch,
    )
    with (scene_dir / "samples.jsonl").open("a", encoding="utf-8") as output:
        output.write(json.dumps(record, sort_keys=True) + "\n")
    summary = write_scene_summary(scene_dir, args.scene)
    print(
        f"TRACE scene={args.scene} configuration={args.configuration} "
        f"warmup={args.warmup} index={args.index} outcome={record['outcome']}",
        flush=True,
    )
    print(json.dumps(summary, sort_keys=True))
    return 0 if record["outcome"] == "passed" else 1


def parse_args():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--scene", choices=("metadata", *SCENES.keys()), required=True)
    parser.add_argument("--evidence", type=Path, required=True)
    parser.add_argument("--configuration")
    parser.add_argument("--index", type=int)
    parser.add_argument("--warmup", action="store_true")
    parser.add_argument("--variant", choices=("baseline", "candidate"))
    parser.add_argument("--pair-index", type=int)
    parser.add_argument("--pair-position", choices=(1, 2), type=int)
    parser.add_argument("--pair-first-variant", choices=("baseline", "candidate"))
    parser.add_argument("--schedule-ordinal", type=int)
    parser.add_argument("--quiet-gate-id")
    parser.add_argument("--quiet-gate-finished-monotonic-ns", type=int)
    args = parser.parse_args()

    dispatch_names = (
        "variant",
        "pair_index",
        "pair_position",
        "pair_first_variant",
        "schedule_ordinal",
        "quiet_gate_id",
        "quiet_gate_finished_monotonic_ns",
    )
    if args.scene == "metadata":
        if args.configuration is not None or args.index is not None or args.warmup or any(
            getattr(args, name) is not None for name in dispatch_names
        ):
            parser.error("metadata does not take record dispatch arguments")
        return args
    missing = [
        name
        for name in ("configuration", "index", *dispatch_names)
        if getattr(args, name) is None
    ]
    if missing:
        parser.error(
            "single-record dispatch is missing: "
            + ", ".join(f"--{name.replace('_', '-')}" for name in missing)
        )
    if args.configuration not in dict(SCENES[args.scene]):
        parser.error(
            f"configuration {args.configuration!r} does not belong to scene {args.scene!r}"
        )
    if (args.warmup and args.index != 0) or (
        not args.warmup and args.index not in range(1, SAMPLE_COUNT + 1)
    ):
        parser.error("warmup requires index 0; measured records require index 1 through 5")
    if args.pair_index < 1 or args.schedule_ordinal < 1:
        parser.error("pair index and schedule ordinal must be positive")
    expected_variant = (
        args.pair_first_variant
        if args.pair_position == 1
        else "candidate" if args.pair_first_variant == "baseline" else "baseline"
    )
    if args.variant != expected_variant:
        parser.error("variant does not match pair position and first variant")
    if args.schedule_ordinal != (args.pair_index - 1) * 2 + args.pair_position:
        parser.error("schedule ordinal does not match pair index and position")
    if args.quiet_gate_finished_monotonic_ns < 0:
        parser.error("quiet gate monotonic timestamp must not be negative")
    return args


def main():
    args = parse_args()
    args.binary = args.binary.resolve(strict=True)
    args.evidence = args.evidence.resolve(strict=True)
    if os.access(args.binary, os.W_OK):
        raise SystemExit(f"measured binary is writable: {args.binary}")
    if os.uname().machine != "x86_64" or sys.platform != "linux":
        raise SystemExit("the workload is fixed to Linux x86_64")
    expected = {
        "TERM": "screen",
        "SHELL": "/bin/sh",
        "LANG": "C.UTF-8",
        "LC_ALL": "C.UTF-8",
        "BENCH_WORKERS": "1",
    }
    mismatches = {
        key: os.environ.get(key) for key, value in expected.items() if os.environ.get(key) != value
    }
    if mismatches:
        raise SystemExit(f"controlled environment mismatch: {mismatches}")
    if args.scene == "metadata":
        return run_metadata(args)
    return run_record(args)


if __name__ == "__main__":
    raise SystemExit(main())
