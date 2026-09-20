"""Focused black-box checks for the WP3 legacy process bootstrap split."""

import argparse
import json
import os
import subprocess
import time
import traceback
from pathlib import Path

RUN_LIMIT_SECONDS = 70.0
COMMAND_TIMEOUT_SECONDS = 4.0
OUTPUT_LIMIT = 64 * 1024
RAW_COMMAND = b"bootstrap-command-\xff"
RAW_ENVIRONMENT = b"bootstrap-env-\xff"
EXPECTED_SIGNAL_NAMES = (
    "SIGPIPE",
    "SIGTSTP",
    "SIGINT",
    "SIGQUIT",
    "SIGHUP",
    "SIGCHLD",
    "SIGCONT",
    "SIGTERM",
    "SIGUSR1",
    "SIGUSR2",
    "SIGWINCH",
    "SIGTTIN",
    "SIGTTOU",
    "SIGALRM",
)
EXPECTED_FAULT_RESULTS = {
    "daemon": {
        "returncode": 1,
        "stdout_hex": "",
        "stderr_hex": b"server exited unexpectedly\n".hex(),
        "timed_out": False,
    },
    "execl": {
        "returncode": 1,
        "stdout_hex": "",
        "stderr_hex": "",
        "timed_out": False,
    },
}


class CheckFailure(RuntimeError):
    pass


class BootstrapCheck:
    def __init__(self, binaries: dict[str, Path], probe: Path, fault: Path, evidence: Path):
        self.binaries = {name: os.fsencode(path) for name, path in binaries.items()}
        self.probe = os.fsencode(probe)
        self.fault = os.fsencode(fault)
        self.evidence = evidence
        self.started = time.monotonic()
        self.deadline = self.started + RUN_LIMIT_SECONDS
        self.command_number = 0
        self.errors = []
        self.observations = {}

    def trace(self, phase: str, **details):
        record = {
            "elapsed_seconds": round(time.monotonic() - self.started, 6),
            "phase": phase,
            **details,
        }
        with (self.evidence / "trace.jsonl").open("a", encoding="utf-8") as output:
            output.write(json.dumps(record, sort_keys=True) + "\n")

    def fail(self, message: str):
        self.trace("failure", message=message)
        raise CheckFailure(message)

    def assert_equal(self, label: str, actual, expected):
        if actual != expected:
            self.fail(f"{label}: expected {expected!r}, got {actual!r}")
        self.trace("assertion", label=label, passed=True)

    def remaining_timeout(self, requested=COMMAND_TIMEOUT_SECONDS):
        remaining = self.deadline - time.monotonic()
        if remaining <= 0:
            self.fail("overall bootstrap deadline reached")
        return min(requested, remaining)

    def child_environment(self, extra=None):
        environment = dict(os.environb)
        environment.pop(b"TMUX", None)
        environment.pop(b"TMUX_PANE", None)
        if extra:
            environment.update(extra)
        return environment

    def command_paths(self, variant: str, label: str):
        self.command_number += 1
        prefix = f"{self.command_number:04d}-{variant}-{label}"
        commands = self.evidence / "commands"
        return commands / f"{prefix}.stdout", commands / f"{prefix}.stderr"

    def start_process(self, variant: str, label: str, argv, extra_env=None):
        stdout_path, stderr_path = self.command_paths(variant, label)
        stdout_file = stdout_path.open("wb")
        stderr_file = stderr_path.open("wb")
        self.trace(
            "command-start",
            variant=variant,
            label=label,
            argv_hex=[item.hex() for item in argv],
        )
        try:
            process = subprocess.Popen(
                argv,
                stdin=subprocess.DEVNULL,
                stdout=stdout_file,
                stderr=stderr_file,
                env=self.child_environment(extra_env),
            )
        except Exception:
            stdout_file.close()
            stderr_file.close()
            raise
        return process, stdout_file, stderr_file, stdout_path, stderr_path

    def finish_process(self, variant: str, label: str, started, timeout=COMMAND_TIMEOUT_SECONDS):
        process, stdout_file, stderr_file, stdout_path, stderr_path = started
        began = time.monotonic()
        timed_out = False
        try:
            process.wait(timeout=self.remaining_timeout(timeout))
        except subprocess.TimeoutExpired:
            timed_out = True
            process.kill()
            process.wait(timeout=1.0)
        finally:
            stdout_file.close()
            stderr_file.close()
        stdout = stdout_path.read_bytes()
        stderr = stderr_path.read_bytes()
        elapsed = time.monotonic() - began
        self.trace(
            "command-finish",
            variant=variant,
            label=label,
            status=process.returncode,
            timed_out=timed_out,
            duration_seconds=round(elapsed, 6),
            stdout_bytes=len(stdout),
            stderr_bytes=len(stderr),
        )
        if len(stdout) > OUTPUT_LIMIT or len(stderr) > OUTPUT_LIMIT:
            self.fail(f"{variant}/{label} exceeded the {OUTPUT_LIMIT}-byte output limit")
        return {
            "returncode": process.returncode,
            "stdout_hex": stdout.hex(),
            "stderr_hex": stderr.hex(),
            "timed_out": timed_out,
            "duration_seconds": round(elapsed, 6),
        }

    def run_process(self, variant: str, label: str, argv, extra_env=None, expected=0, timeout=COMMAND_TIMEOUT_SECONDS):
        result = self.finish_process(
            variant,
            label,
            self.start_process(variant, label, argv, extra_env),
            timeout,
        )
        if result["timed_out"]:
            self.fail(f"{variant}/{label} timed out")
        if expected is not None and result["returncode"] != expected:
            self.fail(
                f"{variant}/{label} exited {result['returncode']}, expected {expected}"
            )
        return result

    def tmux_argv(self, binary: bytes, socket: bytes, *arguments: bytes):
        return [binary, b"-S", socket, b"-f", b"/dev/null", *arguments]

    def run_tmux(self, variant: str, label: str, binary: bytes, socket: bytes, *arguments: bytes, expected=0, extra_env=None):
        return self.run_process(
            variant,
            label,
            self.tmux_argv(binary, socket, *arguments),
            extra_env=extra_env,
            expected=expected,
        )

    def wait_for(self, label: str, predicate, timeout=3.0):
        stop = min(self.deadline, time.monotonic() + timeout)
        while time.monotonic() < stop:
            if predicate():
                self.trace("wait-complete", label=label)
                return
            time.sleep(0.025)
        self.fail(f"timed out waiting for {label}")

    def wait_for_socket(self, variant: str, socket: bytes):
        self.wait_for(f"{variant}-socket-created", lambda: os.path.exists(socket))

    def wait_for_process_gone(self, variant: str, role: str, process_pid):
        if process_pid is not None:
            self.wait_for(
                f"{variant}-{role}-{process_pid}-collected",
                lambda: not Path(f"/proc/{process_pid}").exists(),
            )

    def remove_socket_artifacts(self, variant: str, socket: bytes):
        for path in (socket, socket + b".lock"):
            if os.path.lexists(path):
                os.unlink(path)
                self.trace("private-socket-removed", variant=variant, path=os.fsdecode(path))
            if os.path.lexists(path):
                self.fail(f"{variant} failed to remove private socket artifact {path!r}")

    def query_number(self, variant: str, label: str, binary: bytes, socket: bytes, format_value: bytes):
        result = self.run_tmux(
            variant,
            label,
            binary,
            socket,
            b"list-panes",
            b"-a",
            b"-F",
            format_value,
        )
        values = {int(line) for line in bytes.fromhex(result["stdout_hex"]).splitlines()}
        if len(values) != 1:
            self.fail(f"{variant}/{label} expected one numeric value, got {values!r}")
        return values.pop()

    def stop_server(self, variant: str, binary: bytes, socket: bytes, server_pid=None, child_pid=None):
        if os.path.lexists(socket):
            self.run_tmux(variant, "cleanup-kill-server", binary, socket, b"kill-server")
        self.wait_for_process_gone(variant, "server", server_pid)
        self.wait_for_process_gone(variant, "child", child_pid)
        self.remove_socket_artifacts(variant, socket)

    def parse_probe_report(self, path: Path):
        self.wait_for("self-exec-report", lambda: path.is_file())
        report = {"argv": [], "mask": {}, "disposition": {}, "env": {}}
        for line in path.read_bytes().splitlines():
            fields = line.split(b" ")
            key = fields[0]
            if key in {b"VERSION", b"PID", b"PPID", b"ARGC"}:
                report[key.decode().lower()] = int(fields[1])
            elif key == b"ARGV":
                index = int(fields[1])
                if index != len(report["argv"]):
                    self.fail(f"noncontiguous probe argv index {index}")
                report["argv"].append(bytes.fromhex(fields[2].decode()))
            elif key == b"MASK":
                report["mask"][fields[1].decode()] = int(fields[2])
            elif key == b"DISPOSITION":
                report["disposition"][fields[1].decode()] = fields[2].decode()
            elif key == b"ENV":
                report["env"][fields[1].decode()] = (
                    None if fields[2] == b"UNSET" else bytes.fromhex(fields[3].decode())
                )
            elif key == b"END":
                report["end"] = True
            else:
                self.fail(f"unknown probe report line: {line!r}")
        if report.get("version") != 1 or not report.get("end"):
            self.fail(f"incomplete probe report: {report!r}")
        return report

    def foreground_self_exec_case(self, variant: str, binary: bytes, root: Path):
        socket = os.fsencode(Path("/tmp/work/sockets") / f"{variant}-foreground")
        report_path = root / "self-exec.report"
        server = self.start_process(
            variant,
            "foreground-server",
            self.tmux_argv(binary, socket, b"-D"),
        )
        pane_pid = None
        cleanup_error = None
        try:
            self.wait_for_socket(variant, socket)
            self.run_tmux(
                variant,
                "foreground-anchor",
                binary,
                socket,
                b"new-session",
                b"-d",
                b"-s",
                b"anchor",
                b"/bin/sleep",
                b"20",
            )
            server_pid = self.query_number(variant, "foreground-server-pid", binary, socket, b"#{pid}")
            pane_pid = self.query_number(variant, "foreground-pane-pid", binary, socket, b"#{pane_pid}")
            self.assert_equal(f"{variant}-foreground-caller-pid", server_pid, server[0].pid)
            self.run_tmux(
                variant,
                "set-self-exec-shell",
                binary,
                socket,
                b"set-option",
                b"-g",
                b"default-shell",
                self.probe,
            )
            launcher = self.start_process(
                variant,
                "self-exec",
                [
                    self.probe,
                    b"--launch",
                    binary,
                    socket,
                    os.fsencode(report_path),
                    RAW_COMMAND,
                ],
                {b"RAW_BOOT": RAW_ENVIRONMENT},
            )
            caller_pid = launcher[0].pid
            result = self.finish_process(variant, "self-exec", launcher)
            self.assert_equal(f"{variant}-self-exec-status", result["returncode"], 0)
            self.assert_equal(f"{variant}-self-exec-timeout", result["timed_out"], False)
            report = self.parse_probe_report(report_path)
            self.assert_equal(f"{variant}-self-exec-pid", report["pid"], caller_pid)
            self.assert_equal(
                f"{variant}-self-exec-caller-env",
                report["env"]["BOOTSTRAP_CALLER_PID"],
                str(caller_pid).encode(),
            )
            self.assert_equal(f"{variant}-self-exec-raw-env", report["env"]["RAW_BOOT"], RAW_ENVIRONMENT)
            self.assert_equal(
                f"{variant}-self-exec-argv",
                report["argv"],
                [b"bootstrap-probe", b"-c", RAW_COMMAND],
            )
            expected_mask = {name: 0 for name in EXPECTED_SIGNAL_NAMES}
            expected_mask["SIGUSR2"] = 1
            expected_mask["SIGALRM"] = 1
            self.assert_equal(f"{variant}-self-exec-mask", report["mask"], expected_mask)
            expected_dispositions = {name: "DFL" for name in EXPECTED_SIGNAL_NAMES}
            expected_dispositions["SIGTTIN"] = "IGN"
            expected_dispositions["SIGTTOU"] = "IGN"
            self.assert_equal(
                f"{variant}-self-exec-dispositions",
                report["disposition"],
                expected_dispositions,
            )
        finally:
            try:
                if os.path.lexists(socket):
                    self.run_tmux(variant, "cleanup-kill-server", binary, socket, b"kill-server")
            except Exception as error:  # noqa: BLE001 - cleanup failure is part of the result.
                cleanup_error = error
            foreground_result = self.finish_process(
                variant, "foreground-server", server, timeout=2.0
            )
            if foreground_result["returncode"] != 0 or foreground_result["timed_out"]:
                cleanup_error = CheckFailure(
                    f"{variant} foreground server did not exit cleanly: {foreground_result!r}"
                )
            try:
                self.wait_for_process_gone(variant, "child", pane_pid)
                self.remove_socket_artifacts(variant, socket)
            except Exception as error:  # noqa: BLE001 - cleanup failure is part of the result.
                cleanup_error = error
            if cleanup_error is not None:
                raise cleanup_error

    def normal_autostart_case(self, variant: str, binary: bytes):
        socket = os.fsencode(Path("/tmp/work/sockets") / f"{variant}-autostart")
        started = self.start_process(
            variant,
            "default-autostart",
            self.tmux_argv(
                binary,
                socket,
                b"new-session",
                b"-d",
                b"-s",
                b"autostart",
                b"/bin/sleep",
                b"20",
            ),
        )
        caller_pid = started[0].pid
        pane_pid = None
        server_pid = None
        cleanup_error = None
        try:
            result = self.finish_process(variant, "default-autostart", started)
            self.assert_equal(f"{variant}-autostart-status", result["returncode"], 0)
            self.assert_equal(f"{variant}-autostart-timeout", result["timed_out"], False)
            self.wait_for_socket(variant, socket)
            server_pid = self.query_number(variant, "autostart-server-pid", binary, socket, b"#{pid}")
            pane_pid = self.query_number(variant, "autostart-pane-pid", binary, socket, b"#{pane_pid}")
            if server_pid == caller_pid:
                self.fail(f"{variant} normal launch did not hand off to a daemon")
            self.assert_equal(
                f"{variant}-autostart-caller-collected",
                Path(f"/proc/{caller_pid}").exists(),
                False,
            )
        finally:
            try:
                self.stop_server(variant, binary, socket, server_pid, pane_pid)
            except Exception as error:  # noqa: BLE001 - cleanup failure is part of the result.
                cleanup_error = error
            if cleanup_error is not None:
                raise cleanup_error

    def fault_observation(
        self, variant: str, binary: bytes, root: Path, fault_name: str, timing=None
    ):
        case_name = fault_name if timing is None else f"{fault_name}-{timing}"
        socket = os.fsencode(Path("/tmp/work/sockets") / f"{variant}-{case_name}-failure")
        fault_log = root / f"{case_name}.fault.log"
        environment = {
            b"LD_PRELOAD": self.fault,
            b"BOOTSTRAP_FAULT": fault_name.encode(),
            b"BOOTSTRAP_FAULT_LOG": os.fsencode(fault_log),
        }
        sync_path = None
        if timing is not None:
            environment[b"BOOTSTRAP_FAULT_TIMING"] = timing.encode()
        if timing == "after-write":
            sync_path = root / f"{case_name}.sync"
            os.mkfifo(sync_path)
            environment[b"BOOTSTRAP_FAULT_SYNC"] = os.fsencode(sync_path)
        pane_pid = None
        server_pid = None
        if fault_name == "daemon":
            argv = self.tmux_argv(
                binary,
                socket,
                b"new-session",
                b"-d",
                b"-s",
                b"daemon-failure",
                b"/bin/sleep",
                b"20",
            )
        else:
            self.run_tmux(
                variant,
                "exec-anchor",
                binary,
                socket,
                b"new-session",
                b"-d",
                b"-s",
                b"exec-anchor",
                b"/bin/sleep",
                b"20",
            )
            self.wait_for_socket(variant, socket)
            server_pid = self.query_number(variant, "exec-server-pid", binary, socket, b"#{pid}")
            pane_pid = self.query_number(variant, "exec-pane-pid", binary, socket, b"#{pane_pid}")
            self.run_tmux(
                variant,
                "set-exec-failure-shell",
                binary,
                socket,
                b"set-option",
                b"-g",
                b"default-shell",
                self.probe,
            )
            argv = [
                self.probe,
                b"--launch",
                binary,
                socket,
                os.fsencode(root / "unused-exec-report"),
                b"exec-failure",
            ]
        cleanup_error = None
        try:
            result = self.run_process(
                variant,
                f"{case_name}-failure",
                argv,
                extra_env=environment,
                expected=None,
            )
            if result["timed_out"]:
                self.fail(f"{variant}/{case_name} failure timed out")
            self.wait_for(f"{variant}-{case_name}-fault-marker", fault_log.is_file)
            self.assert_equal(
                f"{variant}-{case_name}-fault-marker",
                fault_log.read_bytes(),
                fault_name.encode() + b"\n",
            )
            if result["returncode"] == 0:
                self.fail(f"{variant}/{case_name} fault injection unexpectedly succeeded")
            for field, expected in EXPECTED_FAULT_RESULTS[fault_name].items():
                self.assert_equal(
                    f"{variant}-{case_name}-{field}", result[field], expected
                )
            return result
        finally:
            try:
                if os.path.lexists(socket):
                    self.stop_server(variant, binary, socket, server_pid, pane_pid)
                else:
                    self.wait_for_process_gone(variant, "server", server_pid)
                    self.wait_for_process_gone(variant, "child", pane_pid)
                    self.remove_socket_artifacts(variant, socket)
            except Exception as error:  # noqa: BLE001 - cleanup failure is part of the result.
                cleanup_error = error
            if sync_path is not None and sync_path.exists():
                sync_path.unlink()
            if cleanup_error is not None:
                raise cleanup_error

    def run_case(self, variant: str, name: str, function):
        self.trace("case-start", variant=variant, case=name)
        try:
            value = function()
            self.trace("case-finish", variant=variant, case=name, outcome="passed")
            return value
        except Exception as error:  # noqa: BLE001 - retain the first authentic failure without retry.
            message = f"{variant}/{name}: {type(error).__name__}: {error}"
            self.errors.append(message)
            error_path = self.evidence / variant / f"{name}.error.log"
            error_path.write_text(traceback.format_exc(), encoding="utf-8")
            self.trace("case-finish", variant=variant, case=name, outcome="failed", error=message)
            return None

    def run_variant(self, variant: str):
        binary = self.binaries[variant]
        root = self.evidence / variant
        root.mkdir()
        self.run_case(
            variant,
            "foreground-self-exec",
            lambda: self.foreground_self_exec_case(variant, binary, root),
        )
        self.run_case(
            variant,
            "default-autostart",
            lambda: self.normal_autostart_case(variant, binary),
        )
        daemon = self.run_case(
            variant,
            "daemon-before-write-failure",
            lambda: self.fault_observation(
                variant, binary, root, "daemon", "before-write"
            ),
        )
        daemon_after_write = self.run_case(
            variant,
            "daemon-after-write-failure",
            lambda: self.fault_observation(
                variant, binary, root, "daemon", "after-write"
            ),
        )
        execl = self.run_case(
            variant,
            "execl-failure",
            lambda: self.fault_observation(variant, binary, root, "execl"),
        )
        self.observations[variant] = {
            "daemon": daemon,
            "daemon_after_write": daemon_after_write,
            "execl": execl,
        }

    def compare_faults(self):
        if "baseline" not in self.observations:
            return
        for fault_name in ("daemon", "daemon_after_write", "execl"):
            baseline = self.observations["baseline"][fault_name]
            current = self.observations["current"][fault_name]
            if baseline is None or current is None:
                continue
            for field in ("returncode", "stdout_hex", "stderr_hex", "timed_out"):
                if current[field] != baseline[field]:
                    self.errors.append(
                        f"{fault_name} failure differs from baseline for {field}: "
                        f"baseline={baseline[field]!r} current={current[field]!r}"
                    )
            timing_limit = max(1.0, baseline["duration_seconds"] * 4.0)
            if current["duration_seconds"] > timing_limit:
                self.errors.append(
                    f"{fault_name} failure timing exceeded baseline-derived bound: "
                    f"baseline={baseline['duration_seconds']:.6f}s "
                    f"current={current['duration_seconds']:.6f}s limit={timing_limit:.6f}s"
                )
            self.trace(
                "fault-comparison",
                fault=fault_name,
                baseline=baseline,
                current=current,
                timing_limit_seconds=round(timing_limit, 6),
            )

    def run(self):
        (self.evidence / "commands").mkdir()
        order = list(self.binaries)
        for variant in order:
            self.trace("variant-start", variant=variant)
            self.run_variant(variant)
            self.trace("variant-finish", variant=variant)
        self.compare_faults()
        report = {
            "outcome": "failed" if self.errors else "passed",
            "errors": self.errors,
            "observations": self.observations,
            "duration_seconds": round(time.monotonic() - self.started, 6),
            "commands": self.command_number,
            "order": order,
        }
        (self.evidence / "result.json").write_text(
            json.dumps(report, indent=2, sort_keys=True) + "\n", encoding="utf-8"
        )
        if self.errors:
            raise CheckFailure("; ".join(self.errors))


def parse_args():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", type=Path)
    parser.add_argument("--current", required=True, type=Path)
    parser.add_argument("--probe", required=True, type=Path)
    parser.add_argument("--fault", required=True, type=Path)
    parser.add_argument("--evidence", required=True, type=Path)
    return parser.parse_args()


def main():
    args = parse_args()
    paths = (args.current, args.probe, args.fault, args.evidence)
    if args.baseline is not None:
        paths = (args.baseline, *paths)
    if any(not path.is_absolute() for path in paths):
        raise SystemExit("all paths must be absolute")
    for path in paths[:-1]:
        if not path.is_file():
            raise SystemExit(f"input file does not exist: {path}")
    args.evidence.mkdir(parents=True, exist_ok=True)
    binaries = {"current": args.current}
    if args.baseline is not None:
        binaries = {"baseline": args.baseline, **binaries}
    check = BootstrapCheck(
        binaries,
        args.probe,
        args.fault,
        args.evidence,
    )
    try:
        check.trace("start")
        check.run()
    except Exception as error:  # noqa: BLE001 - preserve complete evidence and return nonzero.
        check.trace("finish", outcome="failed", error=f"{type(error).__name__}: {error}")
        print(error, file=os.sys.stderr)
        return 1
    check.trace("finish", outcome="passed")
    print(f"PASS: bootstrap evidence written to {args.evidence}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
