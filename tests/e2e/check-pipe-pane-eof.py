"""Verify that a drained pipe-pane writer closes when its pane exits."""

import argparse
import json
import os
import subprocess
import time
import traceback
from pathlib import Path

PIPE_BYTES = 1024 * 1024
COMMAND_TIMEOUT = 2.0
WAIT_TIMEOUT = 5.0
RUN_LIMIT = 15.0


class CheckFailure(RuntimeError):
    pass


class PipePaneEofCheck:
    def __init__(self, binary: Path, socket: Path, evidence: Path):
        self.binary = os.fsencode(binary)
        self.socket = os.fsencode(socket)
        self.evidence = evidence
        self.started = time.monotonic()
        self.deadline = self.started + RUN_LIMIT
        self.first_failure = None
        self.assertions = []
        self.server_owned = False

    def trace(self, phase, **details):
        record = {
            "elapsed_seconds": round(time.monotonic() - self.started, 6),
            "phase": phase,
            **details,
        }
        with (self.evidence / "actions.jsonl").open("a", encoding="utf-8") as output:
            output.write(json.dumps(record, sort_keys=True) + "\n")

    def fail(self, message):
        if self.first_failure is None:
            self.first_failure = message
        self.trace("failure", message=message)
        raise CheckFailure(message)

    def remaining_timeout(self, requested):
        remaining = self.deadline - time.monotonic()
        if remaining <= 0:
            self.fail("overall pipe-pane EOF deadline reached")
        return min(requested, remaining)

    def child_environment(self):
        environment = dict(os.environb)
        environment.pop(b"TMUX", None)
        environment.pop(b"TMUX_PANE", None)
        return environment

    def tmux_argv(self, *arguments, allow_start=False):
        argv = [self.binary]
        if not allow_start:
            argv.append(b"-N")
        argv.extend((b"-S", self.socket, b"-f", b"/dev/null", *arguments))
        return argv

    def run_tmux(self, label, *arguments, allow_start=False, expected=0):
        argv = self.tmux_argv(*arguments, allow_start=allow_start)
        self.trace("command-start", label=label, argv=[os.fsdecode(item) for item in argv])
        try:
            result = subprocess.run(
                argv,
                stdin=subprocess.DEVNULL,
                capture_output=True,
                env=self.child_environment(),
                timeout=self.remaining_timeout(COMMAND_TIMEOUT),
                check=False,
            )
        except subprocess.TimeoutExpired:
            self.fail(f"{label} timed out")
        self.trace(
            "command-finish",
            label=label,
            status=result.returncode,
            stdout=os.fsdecode(result.stdout),
            stderr=os.fsdecode(result.stderr),
        )
        if result.returncode != expected:
            self.fail(
                f"{label} exited {result.returncode}, expected {expected}: {result.stderr!r}"
            )
        return result.stdout

    def assert_equal(self, label, actual, expected):
        if actual != expected:
            self.fail(f"{label}: expected {expected!r}, got {actual!r}")
        self.assertions.append(label)
        self.trace("assertion", label=label, passed=True)

    def wait_for_value(self, label, path: Path, expected, failure_message):
        stop = min(self.deadline, time.monotonic() + WAIT_TIMEOUT)
        last = None
        while time.monotonic() < stop:
            if path.exists():
                last = path.read_text(encoding="ascii").strip()
                if last == expected:
                    self.trace("wait-complete", label=label, value=last)
                    return
            time.sleep(0.02)
        self.fail(f"{failure_message}; last={last!r}")

    def write_fixtures(self):
        producer = """import os, sys, time
trigger, done, count = sys.argv[1], sys.argv[2], int(sys.argv[3])
while not os.path.exists(trigger): time.sleep(0.005)
remaining = count
chunk = b'R' * 65536
while remaining:
    remaining -= os.write(1, chunk[:remaining])
with open(done, 'w', encoding='ascii') as output: output.write(str(count) + '\\n')
"""
        consumer = """import sys, time
total = 0
while True:
    data = sys.stdin.buffer.read(4096)
    if not data: break
    total += len(data)
    with open(sys.argv[1], 'w', encoding='ascii') as output: output.write(str(total) + '\\n')
    time.sleep(0.005)
with open(sys.argv[2], 'w', encoding='ascii') as output: output.write(str(total) + '\\n')
"""
        (self.evidence / "producer.py").write_text(producer, encoding="utf-8")
        (self.evidence / "consumer.py").write_text(consumer, encoding="utf-8")

    def run(self):
        self.write_fixtures()
        trigger = self.evidence / "trigger"
        produced = self.evidence / "produced.txt"
        progress = self.evidence / "progress.txt"
        eof = self.evidence / "eof.txt"
        self.server_owned = True
        self.run_tmux(
            "new-session",
            b"new-session",
            b"-d",
            b"-s",
            b"pipe-eof",
            b"/usr/bin/python3",
            b"/tmp/work/evidence/producer.py",
            os.fsencode(trigger),
            os.fsencode(produced),
            str(PIPE_BYTES).encode(),
            allow_start=True,
        )
        pipe_command = (
            b"/usr/bin/python3 /tmp/work/evidence/consumer.py "
            b"/tmp/work/evidence/progress.txt /tmp/work/evidence/eof.txt"
        )
        self.run_tmux("pipe-pane", b"pipe-pane", b"-O", b"-t", b"=pipe-eof:", pipe_command)
        trigger.write_bytes(b"go\n")
        expected = str(PIPE_BYTES)
        self.wait_for_value("producer-exit", produced, expected, "producer did not exit")
        self.wait_for_value(
            "all-bytes-delivered",
            progress,
            expected,
            "pipe consumer did not receive every byte",
        )
        self.wait_for_value(
            "consumer-eof",
            eof,
            expected,
            "pipe consumer received all bytes but did not receive EOF",
        )
        self.run_tmux("pane-retired", b"has-session", b"-t", b"=pipe-eof", expected=1)

    def cleanup(self):
        if not self.server_owned:
            return
        try:
            subprocess.run(
                self.tmux_argv(b"kill-server"),
                stdin=subprocess.DEVNULL,
                capture_output=True,
                env=self.child_environment(),
                timeout=2.0,
                check=False,
            )
        except (OSError, subprocess.SubprocessError) as error:
            self.trace("cleanup-error", error=repr(error))
        self.server_owned = False

    def write_report(self, status):
        report = {
            "status": status,
            "first_failure": self.first_failure,
            "assertions": self.assertions,
            "elapsed_seconds": round(time.monotonic() - self.started, 6),
        }
        (self.evidence / "report.json").write_text(
            json.dumps(report, indent=2, sort_keys=True) + "\n",
            encoding="utf-8",
        )


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", required=True, type=Path)
    parser.add_argument("--socket", required=True, type=Path)
    parser.add_argument("--evidence", required=True, type=Path)
    args = parser.parse_args()
    check = PipePaneEofCheck(args.binary, args.socket, args.evidence)
    status = "FAIL"
    exit_code = 1
    try:
        check.run()
        status = "PASS"
        exit_code = 0
    except Exception as error:  # noqa: BLE001 - retain the first failure in evidence.
        if check.first_failure is None:
            check.first_failure = str(error)
        traceback.print_exc()
    finally:
        check.cleanup()
        check.write_report(status)
    return exit_code


if __name__ == "__main__":
    raise SystemExit(main())
