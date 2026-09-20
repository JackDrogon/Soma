"""Focused black-box process-spawn checks against an isolated tmux server."""

import argparse
import json
import os
import subprocess
import time
import traceback
from pathlib import Path

RUN_LIMIT_SECONDS = 20.0
COMMAND_TIMEOUT_SECONDS = 3.0
OUTPUT_LIMIT = 64 * 1024


class CheckFailure(RuntimeError):
    pass


class SpawnCheck:
    def __init__(self, binary: Path, socket: Path, evidence: Path):
        self.binary = os.fsencode(binary)
        self.socket = os.fsencode(socket)
        self.evidence = evidence
        self.commands = evidence / "commands"
        self.commands.mkdir()
        self.started = time.monotonic()
        self.deadline = self.started + RUN_LIMIT_SECONDS
        self.command_number = 0
        self.server_owned = False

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

    def run_tmux(self, label: str, *arguments: bytes, expected=0, env=None, timeout=None):
        remaining = self.deadline - time.monotonic()
        if remaining <= 0:
            self.fail(f"overall deadline reached before {label}")
        timeout = min(timeout or COMMAND_TIMEOUT_SECONDS, remaining)
        argv = [self.binary, b"-S", self.socket, b"-f", b"/dev/null", *arguments]
        child_env = dict(os.environb)
        child_env.pop(b"TMUX", None)
        child_env.pop(b"TMUX_PANE", None)
        if env:
            child_env.update(env)

        self.command_number += 1
        prefix = f"{self.command_number:03d}-{label}"
        self.trace("command-start", label=label, argv_hex=[item.hex() for item in argv])
        try:
            result = subprocess.run(
                argv,
                stdin=subprocess.DEVNULL,
                capture_output=True,
                env=child_env,
                timeout=timeout,
                check=False,
            )
        except subprocess.TimeoutExpired as error:
            stdout = error.stdout or b""
            stderr = error.stderr or b""
            (self.commands / f"{prefix}.stdout").write_bytes(stdout[:OUTPUT_LIMIT])
            (self.commands / f"{prefix}.stderr").write_bytes(stderr[:OUTPUT_LIMIT])
            self.fail(f"{label} timed out after {timeout:.3f}s")

        (self.commands / f"{prefix}.stdout").write_bytes(result.stdout[:OUTPUT_LIMIT])
        (self.commands / f"{prefix}.stderr").write_bytes(result.stderr[:OUTPUT_LIMIT])
        self.trace(
            "command-finish",
            label=label,
            status=result.returncode,
            stdout_bytes=len(result.stdout),
            stderr_bytes=len(result.stderr),
        )
        if len(result.stdout) > OUTPUT_LIMIT or len(result.stderr) > OUTPUT_LIMIT:
            self.fail(f"{label} exceeded the {OUTPUT_LIMIT}-byte output limit")
        if result.returncode != expected:
            self.fail(
                f"{label} exited {result.returncode}, expected {expected}; "
                f"see commands/{prefix}.stderr"
            )
        return result.stdout

    def wait_for_file(self, label: str, path: Path, timeout=5.0):
        stop = min(self.deadline, time.monotonic() + timeout)
        while time.monotonic() < stop:
            if path.is_file():
                data = path.read_bytes()
                if data.endswith(b"END\n"):
                    self.trace("completion-marker", label=label, path=str(path), bytes=len(data))
                    return data
            time.sleep(0.05)
        self.fail(f"{label} completion marker did not appear: {path}")

    def wait_for_environment(self, name: bytes, expected: bytes, timeout=5.0):
        stop = min(self.deadline, time.monotonic() + timeout)
        last = b""
        while time.monotonic() < stop:
            last = self.run_tmux(
                f"poll-{os.fsdecode(name)}",
                b"show-environment",
                b"-t",
                b"=anchor",
                name,
                expected=0,
                timeout=1.0,
            )
            if last == name + b"=" + expected + b"\n":
                self.trace("environment-marker", name=os.fsdecode(name), value=expected.hex())
                return
            time.sleep(0.05)
        self.fail(f"environment marker {name!r} did not become {expected!r}; last={last!r}")

    def parse_report(self, label: str, data: bytes):
        report = {"argv": [], "env": {}, "tty": {}}
        for raw_line in data.splitlines():
            fields = raw_line.split(b" ")
            key = fields[0]
            if key == b"VERSION":
                report["version"] = int(fields[1])
            elif key in {b"PID", b"ARGC", b"PGRP", b"SID", b"FGPGRP", b"EXIT"}:
                report[key.decode().lower()] = int(fields[1])
            elif key == b"ARGV":
                index = int(fields[1])
                if index != len(report["argv"]):
                    self.fail(f"{label} has noncontiguous ARGV index {index}")
                report["argv"].append(bytes.fromhex(fields[2].decode()))
            elif key == b"ENV":
                name = fields[1].decode()
                report["env"][name] = None if fields[2] == b"UNSET" else bytes.fromhex(fields[3].decode())
            elif key == b"CWD":
                report["cwd"] = bytes.fromhex(fields[1].decode())
            elif key == b"TTY":
                fd = int(fields[1])
                report["tty"][fd] = (
                    fields[2] == b"1",
                    None if fields[3] == b"-" else bytes.fromhex(fields[3].decode()),
                )
            elif key == b"WINSIZE":
                report["winsize"] = (int(fields[1]), int(fields[2]))
            elif key == b"END":
                report["end"] = True
            else:
                self.fail(f"{label} has unknown report line: {raw_line!r}")
        if report.get("version") != 1 or not report.get("end"):
            self.fail(f"{label} has incomplete report metadata: {report!r}")
        if report.get("argc") != len(report["argv"]):
            self.fail(f"{label} argc does not match ARGV records: {report!r}")
        return report

    def assert_equal(self, label: str, actual, expected):
        if actual != expected:
            self.fail(f"{label}: expected {expected!r}, got {actual!r}")
        self.trace("assertion", label=label, passed=True)

    def assert_pane_tty(self, label: str, report):
        names = []
        for fd in range(3):
            is_tty, name = report["tty"][fd]
            if not is_tty or name is None:
                self.fail(f"{label}: fd {fd} is not attached to a tty: {report['tty']!r}")
            names.append(name)
        self.assert_equal(f"{label}-same-pty", names, [names[0], names[0], names[0]])
        self.assert_equal(f"{label}-foreground-pgrp", report["fgpgrp"], report["pgrp"])
        self.assert_equal(f"{label}-session-leader", report["sid"], report["pid"])
        self.assert_equal(f"{label}-pane-size", report["winsize"], (24, 80))

    def pane_case(self, label: str, session: bytes, cwd: bytes, command, expected_argv, expected_cwd, expected_pwd, extra_environment=(), client_path=None):
        output = Path("/tmp/work/evidence") / f"{label}.probe"
        arguments = [
            b"new-session", b"-d", b"-s", session, b"-x", b"80", b"-y", b"24",
            b"-c", cwd, b"-e", b"PROBE_OUTPUT=" + os.fsencode(output),
        ]
        for assignment in extra_environment:
            arguments.extend((b"-e", assignment))
        arguments.extend(command)
        env = {b"PATH": client_path} if client_path is not None else None
        self.run_tmux(label, *arguments, env=env)
        report = self.parse_report(label, self.wait_for_file(label, output))
        self.assert_equal(f"{label}-argv", report["argv"], expected_argv)
        self.assert_equal(f"{label}-cwd", report["cwd"], expected_cwd)
        self.assert_equal(f"{label}-PWD", report["env"]["PWD"], expected_pwd)
        self.assert_pane_tty(label, report)
        return report

    def run(self):
        work = Path("/tmp/work")
        cwd_root = work / "cwd"
        actual = cwd_root / "pane-actual"
        requested = cwd_root / "pane-requested"
        job_cwd = cwd_root / "job"
        actual.mkdir(parents=True)
        job_cwd.mkdir()
        requested.symlink_to(actual, target_is_directory=True)
        (cwd_root / "not-a-directory").write_text("fixture\n", encoding="ascii")

        path_root = work / "exec-path"
        selected_bin = path_root / "selected-bin"
        denied_bin = path_root / "denied-bin"
        empty_cwd = path_root / "empty-cwd"
        relative_cwd = path_root / "relative-cwd"
        relative_bin = relative_cwd / "relative-bin"
        for directory in (selected_bin, denied_bin, empty_cwd, relative_bin):
            directory.mkdir(parents=True)

        def install_probe(directory, name, source, mode=0o755, shebang=True):
            prefix = b"#!/bin/sh\n" if shebang else b""
            program = directory / name
            program.write_bytes(
                prefix
                + b"EXEC_SOURCE="
                + source
                + b" exec /tmp/work/bin/exec-probe \"$@\"\n"
            )
            program.chmod(mode)
            return program

        install_probe(selected_bin, "path-choice", b"selected")
        install_probe(denied_bin, "permission-probe", b"denied", mode=0o644)
        install_probe(selected_bin, "permission-probe", b"eacces-continued")
        install_probe(selected_bin, "enoexec-probe", b"enoexec", shebang=False)
        install_probe(empty_cwd, "empty-probe", b"empty")
        install_probe(relative_bin, "relative-probe", b"relative")
        raw_argv0 = b"raw-argv0-\xff"
        os.symlink(
            b"/tmp/work/bin/exec-probe",
            os.fsencode(selected_bin) + b"/" + raw_argv0,
        )

        self.server_owned = True
        self.run_tmux(
            "anchor-session",
            b"new-session", b"-d", b"-s", b"anchor", b"-x", b"80", b"-y", b"24",
            b"/bin/sleep", b"25",
        )
        self.run_tmux("default-shell-probe", b"set-option", b"-g", b"default-shell", b"/tmp/work/bin/exec-probe")
        self.run_tmux("remain-on-exit", b"set-window-option", b"-g", b"remain-on-exit", b"on")

        login = self.pane_case(
            "pane-login", b"pane-login", os.fsencode(actual), (),
            [b"-exec-probe"], os.fsencode(actual), os.fsencode(actual),
        )
        self.assert_equal("pane-login-SHELL", login["env"]["SHELL"], b"/tmp/work/bin/exec-probe")

        shell_command = b"shell payload; not interpreted by the probe"
        self.pane_case(
            "pane-shell-c", b"pane-shell-c", os.fsencode(actual), (shell_command,),
            [b"exec-probe", b"-c", shell_command], os.fsencode(actual), os.fsencode(actual),
        )

        client_path = b"/tmp/work/bin:/controlled/client-path"
        direct = self.pane_case(
            "pane-direct-raw", b"pane-direct-raw", os.fsencode(requested),
            (b"exec-probe", b"plain", b"raw-argv-\xff"),
            [b"exec-probe", b"plain", b"raw-argv-\xff"], os.fsencode(actual), os.fsencode(requested),
            extra_environment=(b"RAW_ENV=raw-env-\xff",), client_path=client_path,
        )
        self.assert_equal("pane-direct-selected-PATH", direct["env"]["PATH"], client_path)
        self.assert_equal("pane-direct-raw-env", direct["env"]["RAW_ENV"], b"raw-env-\xff")

        path_cases = (
            (
                "pane-selected-path", actual, b"path-choice", b"selected-path",
                os.fsencode(selected_bin), b"selected",
            ),
            (
                "pane-empty-path", empty_cwd, b"empty-probe", b"empty-path",
                b"", b"empty",
            ),
            (
                "pane-relative-path", relative_cwd, b"relative-probe", b"relative-path",
                b"relative-bin", b"relative",
            ),
            (
                "pane-eacces-continue", actual, b"permission-probe", b"eacces",
                os.fsencode(denied_bin) + b":" + os.fsencode(selected_bin),
                b"eacces-continued",
            ),
            (
                "pane-enoexec-fallback", actual, b"enoexec-probe", b"enoexec",
                os.fsencode(selected_bin), b"enoexec",
            ),
        )
        for label, path_cwd, program, argument, selected, expected_source in path_cases:
            report = self.pane_case(
                label,
                label.encode(),
                os.fsencode(path_cwd),
                (program, argument),
                [b"/tmp/work/bin/exec-probe", argument],
                os.fsencode(path_cwd),
                os.fsencode(path_cwd),
                client_path=selected,
            )
            self.assert_equal(f"{label}-selected-PATH", report["env"]["PATH"], selected)
            self.assert_equal(f"{label}-source", report["env"]["EXEC_SOURCE"], expected_source)

        raw_argv0_report = self.pane_case(
            "pane-raw-argv0",
            b"pane-raw-argv0",
            os.fsencode(actual),
            (raw_argv0, b"raw-argument-\xfe"),
            [raw_argv0, b"raw-argument-\xfe"],
            os.fsencode(actual),
            os.fsencode(actual),
            extra_environment=(b"RAW_ENV=raw-env-\xfd",),
            client_path=os.fsencode(selected_bin),
        )
        self.assert_equal("pane-raw-argv0-env", raw_argv0_report["env"]["RAW_ENV"], b"raw-env-\xfd")

        for label, requested_cwd in (
            ("pane-missing-cwd", cwd_root / "missing"),
            ("pane-nondirectory-cwd", cwd_root / "not-a-directory"),
        ):
            self.pane_case(
                label, label.encode(), os.fsencode(requested_cwd),
                (b"/tmp/work/bin/exec-probe", label.encode()),
                [b"/tmp/work/bin/exec-probe", label.encode()],
                b"/tmp/work/home", b"/tmp/work/home",
            )

        self.run_tmux("job-visible", b"set-environment", b"-t", b"=anchor", b"VISIBLE", b"session-parent")
        self.run_tmux("job-hidden", b"set-environment", b"-h", b"-t", b"=anchor", b"HIDDEN", b"session-secret")
        self.run_tmux("job-unset-seed", b"set-environment", b"-t", b"=anchor", b"UNSET_ME", b"seed")
        self.run_tmux("job-unset", b"set-environment", b"-r", b"-t", b"=anchor", b"UNSET_ME")
        self.run_tmux("job-path", b"set-environment", b"-t", b"=anchor", b"PATH", b"/tmp/work/bin:/bin:/usr/bin")
        self.run_tmux("job-raw-env", b"set-environment", b"-t", b"=anchor", b"RAW_ENV", b"job-env-\xff")
        session_path = self.run_tmux("job-path-visible", b"show-environment", b"-t", b"=anchor", b"PATH")
        self.assert_equal("job-session-PATH-visible", session_path, b"PATH=/tmp/work/bin:/bin:/usr/bin\n")
        session_raw = self.run_tmux("job-raw-visible", b"show-environment", b"-t", b"=anchor", b"RAW_ENV")
        self.assert_equal("job-session-raw-visible", session_raw, b"RAW_ENV=job-env-\xff\n")

        job_output = Path("/tmp/work/evidence/job-shell.probe")
        job_command = b"PROBE_OUTPUT=" + os.fsencode(job_output) + b" VISIBLE=child-local exec /tmp/work/bin/exec-probe job-shell"
        self.run_tmux("job-shell", b"run-shell", b"-t", b"=anchor:", b"-c", os.fsencode(job_cwd), job_command)
        job = self.parse_report("job-shell", self.wait_for_file("job-shell", job_output))
        self.assert_equal("job-shell-argv", job["argv"], [b"/tmp/work/bin/exec-probe", b"job-shell"])
        self.assert_equal("job-shell-cwd", job["cwd"], os.fsencode(job_cwd))
        self.assert_equal("job-shell-PWD", job["env"]["PWD"], os.fsencode(job_cwd))
        self.assert_equal("job-visible-child-override", job["env"]["VISIBLE"], b"child-local")
        self.assert_equal("job-hidden-not-exported", job["env"]["HIDDEN"], None)
        self.assert_equal("job-unset-not-exported", job["env"]["UNSET_ME"], None)
        self.assert_equal("job-raw-env", job["env"]["RAW_ENV"], b"job-env-\xff")
        self.assert_equal("job-session-PATH", job["env"]["PATH"], b"/tmp/work/bin:/bin:/usr/bin")
        self.assert_equal("job-no-pty", [job["tty"][fd][0] for fd in range(3)], [False, False, False])

        visible = self.run_tmux("parent-visible-unchanged", b"show-environment", b"-t", b"=anchor", b"VISIBLE")
        self.assert_equal("parent-visible-value", visible, b"VISIBLE=session-parent\n")
        hidden = self.run_tmux("parent-hidden-retained", b"show-environment", b"-h", b"-t", b"=anchor", b"HIDDEN")
        self.assert_equal("parent-hidden-value", hidden, b"HIDDEN=session-secret\n")
        unset = self.run_tmux("parent-unset-retained", b"show-environment", b"-t", b"=anchor", b"UNSET_ME")
        self.assert_equal("parent-unset-value", unset, b"-UNSET_ME\n")

        async_output = Path("/tmp/work/evidence/job-async-nonzero.probe")
        self.run_tmux("async-seed", b"set-environment", b"-t", b"=anchor", b"ASYNC_RESULT", b"pending")
        async_command = b"PROBE_OUTPUT=" + os.fsencode(async_output) + b" PROBE_EXIT=7 exec exec-probe async-nonzero"
        self.run_tmux(
            "if-shell-async-nonzero", b"if-shell", b"-b", b"-t", b"=anchor:", async_command,
            b"set-environment -t =anchor ASYNC_RESULT true",
            b"set-environment -t =anchor ASYNC_RESULT false",
        )
        self.wait_for_environment(b"ASYNC_RESULT", b"false")
        async_report = self.parse_report("job-async-nonzero", self.wait_for_file("job-async-nonzero", async_output))
        self.assert_equal("job-async-nonzero-exit", async_report["exit"], 7)

        self.run_tmux("async-exec-seed", b"set-environment", b"-t", b"=anchor", b"ASYNC_EXEC", b"pending")
        self.run_tmux(
            "if-shell-async-exec-failure", b"if-shell", b"-b", b"-t", b"=anchor:",
            b"exec /tmp/work/bin/no-such-executable",
            b"set-environment -t =anchor ASYNC_EXEC true",
            b"set-environment -t =anchor ASYNC_EXEC false",
        )
        self.wait_for_environment(b"ASYNC_EXEC", b"false")

    def cleanup(self):
        if not self.server_owned:
            return True
        try:
            self.run_tmux("cleanup-kill-server", b"kill-server", expected=0, timeout=2.0)
        except Exception as error:  # noqa: BLE001 - preserve primary failure after bounded cleanup.
            self.trace("cleanup-error", error=repr(error))
            return False
        return True


def parse_args():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True, type=Path)
    parser.add_argument("--socket", required=True, type=Path)
    parser.add_argument("--evidence", required=True, type=Path)
    return parser.parse_args()


def main():
    args = parse_args()
    if not args.binary.is_absolute() or not args.socket.is_absolute() or not args.evidence.is_absolute():
        raise SystemExit("--binary, --socket, and --evidence must be absolute")
    if os.path.lexists(args.socket):
        raise SystemExit(f"refusing existing socket: {args.socket}")
    args.evidence.mkdir(parents=True, exist_ok=True)

    check = SpawnCheck(args.binary, args.socket, args.evidence)
    outcome = "failed"
    error = None
    try:
        check.trace("start", binary=str(args.binary), socket=str(args.socket))
        check.run()
        outcome = "passed"
    except Exception as caught:  # noqa: BLE001 - preserve every authentic baseline failure.
        error = f"{type(caught).__name__}: {caught}"
        (args.evidence / "error.log").write_text(traceback.format_exc(), encoding="utf-8")
    finally:
        cleanup_ok = check.cleanup()
        if not cleanup_ok:
            outcome = "failed"
            if error is None:
                error = "server cleanup failed; see trace.jsonl"
        report = {
            "outcome": outcome,
            "error": error,
            "cleanup_ok": cleanup_ok,
            "duration_seconds": round(time.monotonic() - check.started, 6),
            "commands": check.command_number,
        }
        (args.evidence / "result.json").write_text(
            json.dumps(report, indent=2, sort_keys=True) + "\n", encoding="utf-8"
        )

    if outcome != "passed":
        print(error, file=os.sys.stderr)
        return 1
    print(f"PASS: process-spawn evidence written to {args.evidence}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
