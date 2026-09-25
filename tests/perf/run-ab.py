#!/usr/bin/python3
"""Interleaved A/B capture of one performance configuration set for two tmux binaries.

Both binaries are frozen as read-only snapshots in the output directory and run
through workload.py, one bwrap-isolated invocation per record. Every
configuration gets one warmup pair plus --records measured pairs, and pairs
alternate which side runs first (A,B then B,A) across the whole schedule. Each
pair starts only after a quiet window without Cargo/rustc/full-regress or
another measurement. run.json ends as `captured` or `failed`; every run that is
not captured exits nonzero.
"""

import argparse
import hashlib
import json
import os
import re
import shutil
import signal
import stat
import subprocess
import sys
import time
import traceback
from collections import Counter
from pathlib import Path

import workload

PERF_DIR = Path(__file__).resolve().parent
ROOT = PERF_DIR.parents[1]
SANDBOX_HELPER = ROOT / "tests/lib/sandbox.sh"
# Everything a record executes; a change to any of them mid-run fails the run.
TOOL_PATHS = (
    Path(__file__).resolve(),
    PERF_DIR / "workload.py",
    PERF_DIR / "pane_workload.py",
    workload.PTY_HELPER_PATH,
    SANDBOX_HELPER,
)
PYTHON = Path("/usr/bin/python3")
RECORD_TIMEOUT_SECONDS = 175.0
QUIET_SECONDS = 5.0
RESOURCE_LIMIT_ARGV = (
    "/usr/bin/prlimit",
    "--core=0",
    "--as=8589934592",
    "--nofile=4096",
    "--",
)
SIDES = ("A", "B")
# workload.py's dispatch vocabulary; sample.json keeps these values.
DRIVER_VARIANT = {"A": "baseline", "B": "candidate"}
CONFIGURATION_SETS = {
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
    "slow-control": (("slow-consumers", "control"),),
}
LATENCY_OPERATIONS = ("input_latency_ms", "resize_latency_ms", "timer_latency_ms")
CONFLICT_PATTERNS = (
    re.compile(r"(^|/)cargo(?:\s|$)"),
    re.compile(r"(^|/)rustc(?:\s|$)"),
    re.compile(r"tests/verify\.sh|upstream/run-regress\.sh|just verify"),
    re.compile(r"performance_baseline\.py|tests/perf/workload\.py"),
)


class RunFailure(RuntimeError):
    """A fail-closed capture failure with an intended process exit status."""

    def __init__(self, message, exit_status=2):
        super().__init__(message)
        self.exit_status = exit_status


def utc_now():
    return time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())


def sha256(path):
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def write_json(path, value):
    temporary = path.with_name(f".{path.name}.{os.getpid()}.tmp")
    temporary.write_text(json.dumps(value, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    temporary.replace(path)


def file_identity(path):
    details = path.stat()
    return {
        "path": str(path),
        "sha256": sha256(path),
        "bytes": details.st_size,
        "mode": oct(stat.S_IMODE(details.st_mode)),
        "device": details.st_dev,
        "inode": details.st_ino,
        "mtime_ns": details.st_mtime_ns,
    }


def process_snapshot():
    records = []
    for entry in Path("/proc").iterdir():
        if not entry.name.isdigit():
            continue
        try:
            comm = (entry / "comm").read_text(encoding="utf-8", errors="replace").strip()
            cmdline = (entry / "cmdline").read_bytes().replace(b"\0", b" ").decode("utf-8", "replace")
        except (FileNotFoundError, PermissionError, ProcessLookupError):
            continue
        records.append({"pid": int(entry.name), "comm": comm, "cmdline": cmdline})
    return sorted(records, key=lambda record: record["pid"])


def conflicting_processes(records):
    return [
        record
        for record in records
        if any(pattern.search(f"{record['comm']} {record['cmdline']}") for pattern in CONFLICT_PATTERNS)
    ]


def quiet_preflight(output, seconds):
    """Require no conflicting process at both ends of a `seconds` observation window."""
    before = process_snapshot()
    loadavg_before = list(os.getloadavg())
    write_json(output / "processes-before.json", before)
    started = utc_now()
    time.sleep(seconds)
    after = process_snapshot()
    write_json(output / "processes-after.json", after)
    result = {
        "seconds": seconds,
        "started_utc": started,
        "finished_utc": utc_now(),
        "loadavg_before": loadavg_before,
        "loadavg_after": list(os.getloadavg()),
        "conflicts_before": conflicting_processes(before),
        "conflicts_after": conflicting_processes(after),
    }
    result["passed"] = not result["conflicts_before"] and not result["conflicts_after"]
    write_json(output / "quiet-window.json", result)
    if not result["passed"]:
        # 75 (EX_TEMPFAIL): the host was busy, retry later into a new output.
        raise RunFailure("quiet-window preflight found Cargo/full-regress activity", 75)


def terminate_process_group(process):
    if process.poll() is not None:
        return
    os.killpg(process.pid, signal.SIGTERM)
    try:
        process.wait(timeout=2.0)
    except subprocess.TimeoutExpired:
        os.killpg(process.pid, signal.SIGKILL)
        process.wait(timeout=2.0)


def host_facts():
    """Host facts that decide whether two runs are comparable at all."""
    governors = Counter(
        path.read_text(encoding="ascii").strip()
        for path in Path("/sys/devices/system/cpu").glob("cpu[0-9]*/cpufreq/scaling_governor")
    )
    return {
        "uname": list(os.uname()),
        "cpu_count": os.cpu_count(),
        "loadavg": list(os.getloadavg()),
        "scaling_governors": dict(sorted(governors.items())),
    }


def freeze_build(output, side, source, label, library_path):
    """Copy `source` into a read-only snapshot so the measured bytes cannot change."""
    if not source.is_file() or not os.access(source, os.X_OK):
        raise RunFailure(f"{side} is not an executable file: {source}")
    source = source.resolve()
    snapshot = output / "bin" / side / "tmux"
    snapshot.parent.mkdir(parents=True)
    shutil.copyfile(source, snapshot)
    snapshot.chmod(0o555)
    return {
        "label": label,
        "source": str(source),
        "ld_library_path": library_path,
        "binary_identity": file_identity(snapshot),
    }


def validate_identities(builds, tools):
    for name, expected in tools.items():
        if file_identity(Path(expected["path"])) != expected:
            raise RunFailure(f"tool identity changed before pair: {name}")
    for side, build in builds.items():
        expected = build["binary_identity"]
        if file_identity(Path(expected["path"])) != expected:
            raise RunFailure(f"{side} binary snapshot identity changed before pair")


def schedule(configurations, records):
    """One warmup plus `records` measured pairs per configuration, alternating the first side."""
    pairs = []
    for scene, configuration in configurations:
        for index in range(1 + records):
            pair_index = len(pairs) + 1
            pairs.append(
                {
                    "pair_index": pair_index,
                    "scene": scene,
                    "configuration": configuration,
                    "index": index,
                    "warmup": index == 0,
                    "order": ["A", "B"] if pair_index % 2 else ["B", "A"],
                }
            )
    return pairs


def build_sandbox_argv(run_root, library_path=""):
    shell = (
        'set -e; source "$1"; sandbox_require_tools; sandbox_build_bwrap "$2" "$3"; '
        'printf "%s\\0" "${SANDBOX_BWRAP[@]}"'
    )
    completed = subprocess.run(
        ["/bin/bash", "-c", shell, "perf-ab-sandbox", str(SANDBOX_HELPER), str(run_root), library_path],
        capture_output=True,
        timeout=5,
        check=False,
    )
    if completed.returncode != 0:
        raise RunFailure("sandbox_build_bwrap failed: " + completed.stderr.decode("utf-8", "backslashreplace"))
    return [part.decode("utf-8") for part in completed.stdout.split(b"\0") if part]


class ChildController:
    def __init__(self):
        self.process = None
        self.interrupted_signal = None
        self.previous = {}

    def __enter__(self):
        for signum in (signal.SIGINT, signal.SIGTERM, signal.SIGHUP):
            self.previous[signum] = signal.getsignal(signum)
            signal.signal(signum, self._forward)
        return self

    def __exit__(self, *_):
        for signum, handler in self.previous.items():
            signal.signal(signum, handler)

    def _forward(self, signum, _frame):
        self.interrupted_signal = signum
        if self.process is None or self.process.poll() is not None:
            raise RunFailure(f"interrupted by signal {signum}", 128 + signum)

    def run(self, argv, stdout_path, stderr_path, timeout):
        started_utc = utc_now()
        started_ns = time.time_ns()
        timed_out = False
        child_error = None
        cleanup = {"attempted": False, "term_kill_bound_seconds": 4.0, "error": None}
        with stdout_path.open("wb") as stdout, stderr_path.open("wb") as stderr:
            self.process = subprocess.Popen(
                argv,
                stdout=stdout,
                stderr=stderr,
                start_new_session=True,
                env={"PATH": "/bin:/usr/bin", "PYTHONDONTWRITEBYTECODE": "1"},
            )
            deadline = time.monotonic() + timeout
            try:
                while self.process.poll() is None and self.interrupted_signal is None:
                    remaining = deadline - time.monotonic()
                    if remaining <= 0:
                        timed_out = True
                        break
                    try:
                        self.process.wait(timeout=min(remaining, 0.05))
                    except subprocess.TimeoutExpired:
                        continue
            except (OSError, subprocess.SubprocessError) as error:
                child_error = f"{type(error).__name__}: {error}"

            if self.process.poll() is None:
                cleanup["attempted"] = True
                try:
                    terminate_process_group(self.process)
                except (OSError, subprocess.SubprocessError) as error:
                    cleanup["error"] = f"{type(error).__name__}: {error}"
            returncode = self.process.poll()
            self.process = None
        return {
            "argv": argv,
            "started_utc": started_utc,
            "finished_utc": utc_now(),
            "started_unix_ns": started_ns,
            "finished_unix_ns": time.time_ns(),
            "real_exit_status": returncode,
            "timed_out": timed_out,
            "interrupted_signal": self.interrupted_signal,
            "error": child_error,
            "cleanup": cleanup,
        }


def driver_argv(build, side_root, scene, dispatch=None):
    """The workload.py invocation for one metadata capture (no dispatch) or one record."""
    argv = [
        *RESOURCE_LIMIT_ARGV,
        *build_sandbox_argv(side_root, build["ld_library_path"]),
        "--setenv",
        "LANG",
        "C.UTF-8",
        "--setenv",
        "LC_ALL",
        "C.UTF-8",
        "--setenv",
        "BENCH_WORKERS",
        "1",
        "--setenv",
        "PYTHONDONTWRITEBYTECODE",
        "1",
        "--chdir",
        str(ROOT),
        "--",
        str(PYTHON),
        "-B",
        str(PERF_DIR / "workload.py"),
        "--binary",
        build["binary_identity"]["path"],
        "--scene",
        scene,
        "--evidence",
        "/tmp/work/evidence",
    ]
    if dispatch is None:
        return argv
    argv.extend(
        [
            "--configuration",
            dispatch["configuration"],
            "--index",
            str(dispatch["index"]),
            "--variant",
            DRIVER_VARIANT[dispatch["side"]],
            "--pair-index",
            str(dispatch["pair_index"]),
            "--pair-position",
            str(dispatch["position"]),
            "--pair-first-variant",
            DRIVER_VARIANT[dispatch["order"][0]],
            "--schedule-ordinal",
            str(dispatch["schedule_ordinal"]),
            "--quiet-gate-id",
            dispatch["gate_id"],
            "--quiet-gate-finished-monotonic-ns",
            str(dispatch["gate_ns"]),
        ]
    )
    if dispatch["warmup"]:
        argv.append("--warmup")
    return argv


def run_child(children, argv, invocation):
    invocation.mkdir()
    (invocation / "argv.nul").write_bytes(b"\0".join(os.fsencode(item) for item in argv) + b"\0")
    receipt = children.run(argv, invocation / "stdout.raw", invocation / "stderr.raw", RECORD_TIMEOUT_SECONDS)
    write_json(invocation / "receipt.json", receipt)
    return receipt


def require_successful_child(receipt, message):
    if receipt["error"] is not None:
        raise RunFailure(f"{message}: child wait failed: {receipt['error']}", 1)
    if receipt["cleanup"]["error"] is not None:
        raise RunFailure(f"{message}: child cleanup failed: {receipt['cleanup']['error']}", 1)
    if receipt["timed_out"] or receipt["interrupted_signal"] or receipt["real_exit_status"] != 0:
        raise RunFailure(message, 1)


def expected_sample(side_root, pair):
    configuration = pair["configuration"]
    name = f"{configuration}-warmup" if pair["warmup"] else f"{configuration}-record-{pair['index']:02d}"
    return side_root / "evidence" / pair["scene"] / name / "sample.json"


def validate_record(path, pair, side, position):
    if not path.is_file():
        raise RunFailure(f"record did not produce sample receipt: {path}", 1)
    record = json.loads(path.read_text(encoding="utf-8"))
    expected_dispatch = {
        "variant": DRIVER_VARIANT[side],
        "pair_index": pair["pair_index"],
        "pair_position": position,
        "pair_first_variant": DRIVER_VARIANT[pair["order"][0]],
        "schedule_ordinal": (pair["pair_index"] - 1) * 2 + position,
    }
    if record.get("outcome") != "passed":
        raise RunFailure(f"record outcome is not passed: {path}", 1)
    for key in ("scene", "configuration", "index", "warmup"):
        if record.get(key) != pair[key]:
            raise RunFailure(f"record {key} mismatch: {path}", 1)
    dispatch = record.get("dispatch", {})
    for key, value in expected_dispatch.items():
        if dispatch.get(key) != value:
            raise RunFailure(f"record dispatch {key} mismatch: {path}", 1)
    if not isinstance(record.get("metrics"), dict) or not record["metrics"]:
        raise RunFailure(f"record metrics are incomplete: {path}", 1)
    if not isinstance(record.get("timing_identity"), dict):
        raise RunFailure(f"record timing identity is missing: {path}", 1)
    if record.get("cleanup_errors") or record.get("evidence_flush_errors"):
        raise RunFailure(f"record cleanup/evidence flush failed: {path}", 1)
    metrics = record["metrics"]
    operations = workload.OPERATION_COUNT
    if pair["scene"] == "throughput":
        required = (
            "bytes",
            "duration_seconds",
            "bytes_per_second",
            "server_cpu_seconds",
            "peak_server_rss_kb",
            "kernel_peak_server_rss_kb",
        )
        if any(key not in metrics for key in required) or metrics.get("bytes") != workload.THROUGHPUT_TOTAL_BYTES:
            raise RunFailure(f"throughput metrics are incomplete: {path}", 1)
    elif pair["scene"] == "latency":
        if any(len(metrics.get(name, [])) != operations for name in LATENCY_OPERATIONS):
            raise RunFailure(f"latency record does not retain {operations} operations of each kind: {path}", 1)
    elif len(metrics.get("other_client_latency_ms", [])) != operations:
        raise RunFailure(f"slow consumer record does not retain {operations} latency operations: {path}", 1)


def write_failure(output, error):
    receipt = {
        "status": "failed",
        "finished_utc": utc_now(),
        "type": type(error).__name__,
        "message": str(error),
        "traceback": traceback.format_exc(),
    }
    write_json(output / "failure.json", receipt)
    run_path = output / "run.json"
    if run_path.exists():
        run = json.loads(run_path.read_text(encoding="utf-8"))
        run.update({"status": "failed", "finished_utc": receipt["finished_utc"]})
        write_json(run_path, run)


def prepare_output(path):
    path = path.resolve()
    if path.exists() or path.is_symlink():
        raise RunFailure(f"refusing to overwrite existing output: {path}")
    if not path.parent.is_dir():
        raise RunFailure(f"output parent does not exist: {path.parent}")
    path.mkdir()
    return path


def capture_pair(children, output, builds, tools, pair):
    """Quiet gate, then both records of `pair` in its order; each record is validated at once."""
    validate_identities(builds, tools)
    pair_dir = output / "pairs" / f"pair-{pair['pair_index']:03d}"
    pair_dir.mkdir(parents=True)
    quiet_preflight(pair_dir, QUIET_SECONDS)
    gate_ns = time.monotonic_ns()
    write_json(pair_dir / "gate-receipt.json", {"id": pair_dir.name, "finished_monotonic_ns": gate_ns, "seconds": QUIET_SECONDS})
    for position, side in enumerate(pair["order"], 1):
        dispatch = {
            **pair,
            "side": side,
            "position": position,
            "schedule_ordinal": (pair["pair_index"] - 1) * 2 + position,
            "gate_id": pair_dir.name,
            "gate_ns": gate_ns,
        }
        invocation = output / side / "invocations" / f"pair-{pair['pair_index']:03d}-position-{position}"
        receipt = run_child(children, driver_argv(builds[side], output / side, pair["scene"], dispatch), invocation)
        require_successful_child(receipt, f"record failed at pair {pair['pair_index']} position {position}")
        validate_record(expected_sample(output / side, pair), pair, side, position)
        # A conflict that started during the record taints it even though it passed.
        after = process_snapshot()
        conflicts = conflicting_processes(after)
        write_json(invocation / "processes-after.json", after)
        write_json(invocation / "conflicts-after.json", conflicts)
        if conflicts:
            (invocation / "invalidated.txt").write_text(
                "record completed while conflicting activity was visible afterward\n", encoding="utf-8"
            )
            raise RunFailure("record invalidated by conflicting process", 75)
        validate_identities(builds, tools)
    write_json(pair_dir / "pair-complete.json", {"pair": pair, "completed_utc": utc_now()})


def run(args):
    output = prepare_output(args.output)
    try:
        # Step 1: freeze both binaries and the tools, then write the plan.
        sides = {
            "A": (args.a, args.a_label, args.a_ld_library_path),
            "B": (args.b, args.b_label, args.b_ld_library_path),
        }
        builds = {side: freeze_build(output, side, *sides[side]) for side in SIDES}
        tools = {str(path.relative_to(ROOT)): file_identity(path) for path in TOOL_PATHS}
        plan = schedule(CONFIGURATION_SETS[args.configuration_set], args.records)
        for side in SIDES:
            for name in ("home", "tmp", "sockets", "evidence", "invocations"):
                (output / side / name).mkdir(parents=True)
        run_manifest = {
            "schema": "soma-perf-ab-v1",
            "status": "collecting",
            "started_utc": utc_now(),
            "configuration_set": args.configuration_set,
            "configurations": [list(item) for item in CONFIGURATION_SETS[args.configuration_set]],
            "warmup_records_per_configuration": 1,
            "measured_records_per_configuration": args.records,
            "quiet_seconds_per_pair": QUIET_SECONDS,
            "record_timeout_seconds": RECORD_TIMEOUT_SECONDS,
            "schedule": plan,
            "expected_pairs": len(plan),
            "expected_records": 2 * len(plan),
            "metadata_captures": len(SIDES),
            "builds": builds,
            "host": host_facts(),
            "tool_identities": tools,
        }
        write_json(output / "run.json", run_manifest)

        with ChildController() as children:
            # Step 2: one metadata capture per side (binary identity, -V, environment).
            for side in SIDES:
                argv = driver_argv(builds[side], output / side, "metadata")
                receipt = run_child(children, argv, output / side / "invocations" / "metadata")
                require_successful_child(receipt, f"{side} metadata capture failed")
                if not (output / side / "evidence/environment.json").is_file():
                    raise RunFailure(f"{side} metadata evidence is missing", 1)

            # Step 3: the interleaved pairs; any failure stops the run without retry.
            for pair in plan:
                capture_pair(children, output, builds, tools, pair)

        run_manifest.update(
            {
                "status": "captured",
                "finished_utc": utc_now(),
                "completed_pairs": len(plan),
                "completed_records": 2 * len(plan),
            }
        )
        write_json(output / "run.json", run_manifest)
        return 0
    except BaseException as error:
        write_failure(output, error)
        raise


def parse_args(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--a", type=Path, required=True, help="first tmux binary")
    parser.add_argument("--b", type=Path, required=True, help="second tmux binary; + in summaries means B is slower")
    parser.add_argument("--a-label", default="A")
    parser.add_argument("--b-label", default="B")
    parser.add_argument("--a-ld-library-path", default="")
    parser.add_argument("--b-ld-library-path", default="")
    parser.add_argument("--set", dest="configuration_set", choices=sorted(CONFIGURATION_SETS), required=True)
    parser.add_argument(
        "--records",
        type=int,
        default=workload.SAMPLE_COUNT,
        help=f"measured records per configuration, 1..{workload.SAMPLE_COUNT} (plus one warmup)",
    )
    parser.add_argument("--output", type=Path, required=True, help="new directory; must not exist")
    args = parser.parse_args(argv)
    # workload.py accepts measured record indexes 1..SAMPLE_COUNT only.
    if args.records not in range(1, workload.SAMPLE_COUNT + 1):
        parser.error(f"--records must be 1..{workload.SAMPLE_COUNT}")
    return args


def main(argv=None):
    args = parse_args(argv)
    try:
        return run(args)
    except RunFailure as error:
        print(f"ERROR {error}", file=sys.stderr)
        return error.exit_status
    except KeyboardInterrupt:
        print("ERROR interrupted", file=sys.stderr)
        return 130
    # Any other exception propagates with its traceback and exit status 1;
    # run() has already written failure.json and marked run.json failed.


if __name__ == "__main__":
    raise SystemExit(main())
