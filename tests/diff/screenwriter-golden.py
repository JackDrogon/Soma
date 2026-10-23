#!/usr/bin/env python3
"""Compare raw client TTY bytes and pane replies with a frozen Soma baseline."""

import fcntl
import hashlib
import json
import os
import pty
import select
import shutil
import signal
import struct
import subprocess
import sys
import termios
import time
import traceback
from pathlib import Path

sys.dont_write_bytecode = True
from diff_common import DiffParser, prepare, run_cli, sandbox_command

SCRIPT = Path(__file__).resolve()
WORK = Path("/tmp/work")
TERMINFO = Path("/usr/share/terminfo/x/xterm-256color")
SANDBOX_TIMEOUT = 120
CASES = {
    "reply-order": {"chunks": [b"A\x1b[6nB"]},
    "sync-query": {"chunks": [b"\x1b[?2026hA\x1b[6nB\x1b[?2026l"]},
    "sync-alt-order": {"chunks": [b"\x1b[?2026;1049hX\x1b[6n", b"\x1b[?1049;2026lY"]},
    "sync-split": {"chunks": [b"\x1b[?2026hAB", b"C\x1b[?2026l"]},
    "alt-split": {"chunks": [b"base\x1b[6n\x1b[?104", b"9hALT\x1b[6n\x1b[?1049l\x1b[6n"]},
    "osc4-redraw": {"chunks": [b"\x1b[31mR\x1b]4;1;rgb:00/ff/00\x1b\\"]},
    "alt-scrollbar-sync": {
        "setup": [["set", "-g", "pane-scrollbars", "on"]],
        "chunks": [b"\x1b[?2026;1049hX\x1b[6n", b"\x1b[?1049lY"],
    },
    "scroll-scrollbar": {
        "setup": [["set", "-g", "pane-scrollbars", "on"]],
        "chunks": [b"l1\r\n", b"l2\r\n", b"l3\r\n", b"l4\r\n", b"l5\r\n", b"l6\r\n"],
    },
    "colour-theme-query": {
        "setup": [["set", "-g", "window-style", "fg=colour2,bg=colour1"]],
        "chunks": [b"\x1b]10;?\x1b\\\x1b]11;?\x1b\\\x1b[?996n"],
    },
    "osc52": {
        "setup": [["set", "-g", "set-clipboard", "on"]],
        "chunks": [b"\x1b]52;c;eA==\x1b\\"],
    },
    "osc52-mode": {
        "setup": [["set", "-g", "set-clipboard", "on"], ["copy-mode", "-t", "golden"]],
        "chunks": [b"\x1b]52;c;eA==\x1b\\"],
    },
}


def trace(stage, detail):
    print(f"TRACE {stage} {detail}", flush=True)


def read_until_quiet(master):
    """Capture without normalizing bytes; require 300 ms silence within five seconds."""
    deadline = time.monotonic() + 5
    quiet_at = time.monotonic() + 0.3
    captured = bytearray()
    while True:
        now = time.monotonic()
        if now >= deadline:
            raise TimeoutError("TTY did not become quiet within 5 s")
        ready, _, _ = select.select([master], [], [], max(0, min(quiet_at, deadline) - now))
        if not ready:
            if time.monotonic() >= quiet_at:
                return bytes(captured)
            continue
        chunk = os.read(master, 65536)
        if not chunk:
            raise RuntimeError("attached client closed its TTY during capture")
        captured.extend(chunk)
        quiet_at = time.monotonic() + 0.3


def replay(binary, directory, case):
    directory.mkdir(parents=True)
    socket = directory / "side.sock"
    command = [str(binary), "-S", str(socket), "-f", "/dev/null"]
    master = child = fifo = None
    try:
        trace("server", str(directory))
        os.mkfifo(directory / "in.fifo")
        shell = "stty raw -echo; cat <>in.fifo & exec cat >replies.bin"
        subprocess.run(command + ["new-session", "-d", "-s", "golden", "-x", "20", "-y", "5",
                                  "-c", str(directory), shell], check=True, timeout=5,
                       stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        # The first pane output after `exec cat` renames the window, and the rename's empty status/border redraw
        # lands inside or after the capture depending on host load (tmux checks names at most every 500 ms and
        # redraws on the next loop), so automatic renaming is off along with the status line.
        for option in (["status", "off"], ["automatic-rename", "off"]):
            subprocess.run(command + ["set", "-g", *option], check=True, timeout=5,
                           stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        for setup in case.get("setup", []):
            trace("setup", f"{directory} command={setup}")
            subprocess.run(command + setup, check=True, timeout=5,
                           stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        trace("attach", str(directory))
        child, master = pty.fork()
        if child == 0:
            try:
                fcntl.ioctl(0, termios.TIOCSWINSZ, struct.pack("HHHH", 5, 20, 0, 0))
                os.execv(str(binary), command + ["attach", "-t", "golden"])
            except OSError:
                traceback.print_exc()
                os._exit(127)
        initial = read_until_quiet(master)
        if not initial:
            raise RuntimeError("attach produced no initial drawing")
        (directory / "initial.bin").write_bytes(initial)
        trace("discard-initial", f"{directory} bytes={len(initial)}")
        fifo = os.open(directory / "in.fifo", os.O_RDWR | os.O_NONBLOCK)
        captured = bytearray()
        for index, chunk in enumerate(case["chunks"]):
            trace("feed", f"{directory} block={index} hex={chunk.hex()}")
            pending = memoryview(chunk)
            while pending:
                written = os.write(fifo, pending)
                pending = pending[written:]
            captured.extend(read_until_quiet(master))
        tty = bytes(captured)
        (directory / "tty.bin").write_bytes(tty)
        replies = (directory / "replies.bin").read_bytes()
        trace("capture", f"{directory} tty={len(tty)} replies={replies.hex()}")
        return tty, replies
    finally:
        trace("cleanup", str(directory))
        try:
            result = subprocess.run(command + ["kill-server"], timeout=5,
                                    stdout=subprocess.PIPE, stderr=subprocess.PIPE)
            if result.returncode:
                trace("cleanup-server", result.stderr.decode(errors="backslashreplace").strip())
        finally:
            if fifo is not None:
                os.close(fifo)
            if child:
                reaped, _ = os.waitpid(child, os.WNOHANG)
                if not reaped:
                    os.kill(child, signal.SIGKILL)
                    os.waitpid(child, 0)
            if master is not None:
                os.close(master)


def compare(config):
    baseline = Path(config["baseline"])
    candidate = Path(config["candidate"])
    goldens = {}
    # Finish all baseline stability checks before accepting any candidate output.
    for name, case in CASES.items():
        runs = [replay(baseline, WORK / name / f"baseline-{index}", case) for index in range(3)]
        if runs[1] != runs[0] or runs[2] != runs[0]:
            print(f"UNSTABLE {name}: baseline self-run differs", flush=True)
            return 3
        trace("baseline-stable", f"{name} 3/3")
        goldens[name] = runs[0]
    same = 0
    for name, case in CASES.items():
        actual = replay(candidate, WORK / name / "candidate", case)
        if actual == goldens[name]:
            same += 1
            print(f"SAME {name}", flush=True)
        else:
            print(f"DIFF {name}: tty={actual[0] == goldens[name][0]} replies={actual[1] == goldens[name][1]}",
                  flush=True)
    print(f"cases={len(CASES)} match={same}", flush=True)
    return 0 if same == len(CASES) else 1


def host(args):
    root = prepare("screenwriter-golden", args)
    (root / "bin").mkdir()
    config = {"terminfo": str(TERMINFO), "terminfo_sha256": hashlib.sha256(TERMINFO.read_bytes()).hexdigest(),
              "environment": {"TERM": "xterm-256color", "LC_ALL": "C.UTF-8"}, "size": [20, 5],
              "cases": {name: case | {"chunks": [chunk.hex() for chunk in case["chunks"]]}
                        for name, case in CASES.items()}}
    for side, source in (("baseline", args.baseline), ("candidate", args.binary)):
        destination = root / "bin" / side
        shutil.copyfile(Path(source).resolve(), destination)
        destination.chmod(0o755)
        config[side] = str(WORK / "bin" / side)
        config[side + "_sha256"] = hashlib.sha256(destination.read_bytes()).hexdigest()
    (root / "config.json").write_text(json.dumps(config, indent=2) + "\n")
    trace("sandbox", f"out={root} terminfo_sha256={config['terminfo_sha256']}")
    environment = {"PATH": "/bin:/usr/bin", "TERM": "xterm-256color", "LC_ALL": "C.UTF-8", "SHELL": "/bin/sh",
                   "LC_CTYPE": "C.UTF-8", "TERMINFO": str(TERMINFO.parent.parent), "HOME": str(WORK / "home"),
                   "TMPDIR": str(WORK / "tmp"), "TMUX_TMPDIR": str(WORK / "sockets")}
    command = sandbox_command(root, environment)
    command.extend(["--chdir", str(WORK), "/usr/bin/python3", str(SCRIPT), "--inner", str(WORK / "config.json")])
    try:
        done = subprocess.run(command, timeout=SANDBOX_TIMEOUT, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    except subprocess.TimeoutExpired as error:
        output = error.stdout or b""
        (root / "run.log").write_bytes(output)
        sys.stdout.buffer.write(output)
        trace("timeout", f"sandbox exceeded {SANDBOX_TIMEOUT} s evidence={root}")
        return 2, "deadline"
    (root / "run.log").write_bytes(done.stdout)
    sys.stdout.buffer.write(done.stdout)
    trace("finished", f"status={done.returncode} evidence={root}")
    return done.returncode, f"cases={len(CASES)}"


def main():
    parser = DiffParser("screenwriter-golden", description=__doc__)
    return run_cli(parser, host, compare)


if __name__ == "__main__":
    try:
        sys.exit(main())
    except Exception:
        traceback.print_exc()
        sys.exit(2)
