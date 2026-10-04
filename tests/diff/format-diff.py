#!/usr/bin/env python3
"""Compare format expansion byte for byte in isolated tmux servers."""

import hashlib
import json
import os
import random
import shutil
import stat
import subprocess
import sys
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

sys.dont_write_bytecode = True
from format_corpus import FIXED
from diff_common import DiffParser, prepare, run_cli, sandbox_command

WORK = "/tmp/work"
ENV = {"PATH": "/bin:/usr/bin", "HOME": WORK + "/home", "TMPDIR": WORK + "/tmp",
       "TMUX_TMPDIR": WORK + "/sockets", "TERM": "tmux-256color", "LC_ALL": "C.UTF-8",
       "LC_CTYPE": "C.UTF-8", "TZ": "UTC", "SHELL": "/bin/sh", "PYTHONDONTWRITEBYTECODE": "1"}
CLIENT_TIMEOUT = 4


def generated(count):
    """Enumerate reproducible combinations without using a shared random stream."""
    values = [b"@s", b"@name", b"@path", b"@cjk", b"@greek", b"@sub", b"@missing"]
    widths = [b"0", b"1", b"2", b"3", b"5", b"-5", b"12", b"-12", b"80", b"x", b"", b"9999", b"-9999", b"5%"]
    patterns = [
        lambda r, v, w: b"#{=" + w + b":" + v + b"}",
        lambda r, v, w: b"#{=/" + w + b"/...:" + v + b"}",
        lambda r, v, w: b"#{p" + w + b":" + v + b"}",
        lambda r, v, w: b"#{n:#{p" + w + b":" + v + b"}}",
        lambda r, v, w: b"#{w:#{=" + w + b":" + v + b"}}",
        lambda r, v, w: b"#{?#{m:*a*,#{" + v + b"}},#{=" + w + b":" + v + b"},no}",
        lambda r, v, w: b"#{s/" + r.choice([b"a", b"[ab]", b"^", b"x*"]) + b"/X/i:" + v + b"}",
        lambda r, v, w: b"#{m/" + r.choice([b"r", b"i", b"z", b"p"]) + b":a,#{" + v + b"}}",
        lambda r, v, w: b"#{e|" + r.choice([b"+", b"-", b"*", b"/", b"m", b"==", b"<", b">="]) + b"|:" +
                        r.choice([b"-12", b"0", b"2", b"10", b"2147483647"]) + b"," +
                        r.choice([b"-3", b"1", b"3", b"5"]) + b"}",
        lambda r, v, w: b"#{e|" + r.choice([b"+", b"-", b"*", b"/"]) + b"|f|" +
                        r.choice([b"0", b"2", b"4"]) + b":" +
                        r.choice([b"1.25", b"-3.5", b"0"]) + b",3}",
        lambda r, v, w: b"#{" + r.choice([b"==", b"!=", b"<", b">", b"<=", b">=", b"&&", b"||"]) +
                        b":" + r.choice([b"0", b"1", b"abc", b"-5"]) + b"," +
                        r.choice([b"0", b"1", b"xyz", b"5"]) + b"}",
        lambda r, v, w: b"#{" + r.choice([b"S/n", b"W/n", b"P/r", b"L"]) +
                        b":#{?#{==:#{session_name},main},#{window_name},#{pane_index}}}",
        lambda r, v, w: b"#{E:" + v + b"} #{T:" + v + b"} #{q:" + v + b"}",
        lambda r, v, w: b"prefix-#{=5:#{s/a/A/:" + v + b"}}-suffix",
        lambda r, v, w: b"#{" + r.choice([b"b", b"d", b"f", b"l", b"n", b"q", b"r", b"t", b"w",
                                                b"C", b"E", b"I", b"N", b"R", b"S", b"T", b"U", b"W", b"X", b"x"]) + b":" + v + b"}",
        lambda r, v, w: r.choice([b"#{=", b"#{?", b"#{e|+|:1,", b"#{s/[/X/:@s}", b"#(printf incomplete"]),
    ]
    for number in range(count):
        rng = random.Random(number + 0xF0A7)
        value, width = rng.choice(values), rng.choice(widths)
        yield (f"generated-{number}", patterns[number % len(patterns)](rng, value, width))


def cases(count):
    for name, fmt in FIXED:
        command = {"list-windows-time": "list-windows", "list-sessions": "list-sessions",
                   "list-panes": "list-panes"}.get(name, "display-message")
        yield {"name": name, "format": fmt, "command": command}
    for name, fmt in generated(count):
        yield {"name": name, "format": fmt, "command": "display-message"}


class Trace:
    def __init__(self, path):
        self.handle = open(path, "w", buffering=1)
        self.lock = threading.Lock()
        self.start = time.monotonic()

    def write(self, stage, message):
        with self.lock:
            self.handle.write(f"{time.monotonic() - self.start:.3f} {stage} {message}\n")


class Server:
    def __init__(self, binary, socket, trace):
        self.binary, self.socket, self.trace = binary, socket, trace
        self.started = False

    def call(self, *args, timeout=CLIENT_TIMEOUT):
        argv = [os.fsencode(self.binary), b"-S", os.fsencode(self.socket)] + list(args)
        try:
            done = subprocess.run(argv, stdin=subprocess.DEVNULL, capture_output=True,
                                  env=ENV, timeout=timeout)
        except subprocess.TimeoutExpired as error:
            raise RuntimeError(f"client timeout: {args[:3]!r}") from error
        return done.returncode, done.stdout, done.stderr

    def setup(self):
        commands = [
            [b"start-server"], [b"set", b"-g", b"default-shell", b"/bin/sh"],
            [b"set", b"-g", b"automatic-rename", b"off"],
            [b"set", b"-g", b"status-interval", b"0"],
            [b"new-session", b"-d", b"-s", b"main", b"-n", b"one", b"-x", b"80", b"-y", b"24", b"exec cat"],
            [b"split-window", b"-d", b"-h", b"-t", b"main:0", b"exec cat"],
            [b"new-window", b"-d", b"-t", b"main:1", b"-n", b"two", b"exec cat"],
            [b"new-session", b"-d", b"-s", b"aux", b"-n", b"third", b"-x", b"80", b"-y", b"24", b"exec cat"],
        ]
        for key, value in ((b"@s", b"abcdefghij"), (b"@name", b"window-name"),
                           (b"@path", b"/usr/local/bin/foo"), (b"@cjk", "中文".encode()),
                           (b"@greek", "αβγ".encode()), (b"@sub", b"abABab"),
                           (b"@sp", b"a b$c"), (b"@ts", b"1000000000"),
                           (b"@nested", b"#{session_name}-#{window_index}"),
                           (b"@true", b"1"), (b"@false", b"0")):
            commands.append([b"set", b"-g", key, value])
        argv = [b"-f", b"/dev/null"]
        for command in commands:
            if argv != [b"-f", b"/dev/null"]:
                argv.append(b";")
            argv.extend(command)
        # The socket is unique and absent before this call; only this server is owned.
        self.started = True
        result = self.call(*argv, timeout=10)
        if result[0] != 0:
            raise RuntimeError(f"server setup failed: {result!r}")
        self.trace.write("ready", str(self.socket))

    def observe(self, case):
        fmt = case["format"]
        if case["command"] == "list-windows":
            return self.call(b"list-windows", b"-t", b"main", b"-F", fmt)
        if case["command"] == "list-sessions":
            return self.call(b"list-sessions", b"-F", fmt)
        if case["command"] == "list-panes":
            return self.call(b"list-panes", b"-t", b"main:0", b"-F", fmt)
        return self.call(b"display-message", b"-p", b"-t", b"main:0.0", fmt)

    def close(self):
        if self.started and self.socket.exists():
            try:
                result = self.call(b"kill-server", timeout=3)
                self.trace.write("teardown", f"{self.socket} rc={result[0]}")
            except RuntimeError as error:
                self.trace.write("teardown-error", f"{self.socket} {error}")


def worker(number, assigned, config, trace):
    directory = Path(WORK) / "work" / str(number)
    directory.mkdir(parents=True)
    servers = [Server(config["baseline"], directory / "base.sock", trace),
               Server(config["candidate"], directory / "cand.sock", trace)]
    matched = 0
    failures = []
    try:
        for server in servers:
            server.setup()
        for index, case in assigned:
            if time.monotonic() >= config["end"]:
                raise RuntimeError(f"run deadline reached at case {index}")
            try:
                left, right = (server.observe(case) for server in servers)
            except Exception as error:
                raise RuntimeError(f"case {index} {case['name']}: {error}") from error
            if left == right:
                matched += 1
            else:
                failure = {"index": index, "name": case["name"], "format_hex": case["format"].hex(),
                           "baseline": [left[0], left[1].hex(), left[2].hex()],
                           "candidate": [right[0], right[1].hex(), right[2].hex()]}
                failures.append(failure)
                trace.write("mismatch", f"case={index} name={case['name']} {failure!r}")
    finally:
        for server in servers:
            server.close()
        shutil.rmtree(directory)
    return matched, failures


def inner(config):
    root = Path(WORK)
    for name in ("home", "tmp", "sockets", "work"):
        (root / name).mkdir(exist_ok=True)
    trace = Trace(root / "run.log")
    trace.write("config", repr(config))
    all_cases = list(cases(config["generated"]))
    partitions = [[] for _ in range(config["jobs"])]
    for index, case in enumerate(all_cases):
        partitions[index % config["jobs"]].append((index, case))
    config["end"] = time.monotonic() + config["deadline"] - 3
    try:
        with ThreadPoolExecutor(config["jobs"]) as pool:
            results = list(pool.map(lambda part: worker(part[0], part[1], config, trace), enumerate(partitions)))
        matched = sum(result[0] for result in results)
        failures = sorted((entry for result in results for entry in result[1]), key=lambda entry: entry["index"])
        summary = {"cases": len(all_cases), "match": matched, "mismatch": len(failures),
                   "wall_seconds": round(time.monotonic() - trace.start, 2)}
        (root / "summary.json").write_text(json.dumps(summary, indent=2) + "\n")
        if failures:
            (root / "mismatches.json").write_text(json.dumps(failures, indent=2) + "\n")
        print("cases={cases} match={match} mismatch={mismatch} wall={wall_seconds}s".format(**summary), flush=True)
        for entry in failures[:10]:
            print(f"MISMATCH {entry['index']} {entry['name']} format={entry['format_hex']}", flush=True)
        return 0 if matched == len(all_cases) else 1
    except Exception as error:
        trace.write("error", repr(error))
        print(f"ERROR {error}", file=sys.stderr, flush=True)
        return 2
    finally:
        shutil.rmtree(root / "work", ignore_errors=True)


def freeze(source, destination):
    shutil.copyfile(source, destination)
    destination.chmod(stat.S_IRUSR | stat.S_IXUSR | stat.S_IRGRP | stat.S_IXGRP | stat.S_IROTH | stat.S_IXOTH)
    return hashlib.sha256(destination.read_bytes()).hexdigest()


def host(args):
    if args.jobs < 1 or args.generated < 0 or not 5 <= args.deadline <= 220:
        raise ValueError("invalid jobs/generated/deadline")
    root = prepare("format-diff", args)
    (root / "bin").mkdir()
    hashes = [freeze(Path(source), root / "bin" / label)
              for source, label in ((args.baseline, "baseline"), (args.binary, "candidate"))]
    config = {"baseline": WORK + "/bin/baseline", "candidate": WORK + "/bin/candidate",
              "generated": args.generated, "jobs": args.jobs, "deadline": args.deadline,
              "sha256": hashes}
    (root / "config.json").write_text(json.dumps(config, indent=2) + "\n")
    print(f"run root: {root}; sha256: {hashes}", flush=True)
    command = sandbox_command(root, ENV)
    command += ["--chdir", WORK, "/usr/bin/python3", str(Path(__file__).resolve()), "--inner", WORK + "/config.json"]
    try:
        status = subprocess.run(command, timeout=args.deadline + 5).returncode
    except subprocess.TimeoutExpired:
        print("ERROR sandbox deadline exceeded", file=sys.stderr)
        return 2, "deadline"
    print(f"log: {root / 'run.log'}", flush=True)
    if status == 0:
        shutil.rmtree(root / "bin")
    if not (root / "summary.json").is_file():
        return 2, "sandbox-failed"
    summary = json.loads((root / "summary.json").read_text())
    return status, "cases={cases} match={match} mismatch={mismatch}".format(**summary)


def main():
    parser = DiffParser("format-diff", description=__doc__)
    parser.add_argument("--generated", type=int, default=2400)
    parser.add_argument("--jobs", type=int, default=16)
    parser.add_argument("--deadline", type=int, default=115)
    return run_cli(parser, host, inner)


if __name__ == "__main__":
    sys.exit(main())
