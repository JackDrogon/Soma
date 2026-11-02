#!/usr/bin/env python3
"""Differential harness for the terminal core: frozen baseline tmux vs candidate tmux.

Each seed deterministically generates a case: a byte stream (text, invalid UTF-8,
escape sequences with extreme parameters) split into chunks, interleaved with
server commands (resize, split, copy mode, popups, menus, status/border options).
Both binaries replay the case in their own isolated servers; server-side pane
state and the screen rendered by an attached client (observed by an outer server
that always runs the baseline) are captured at checkpoints and compared.

Everything runs inside one bwrap sandbox (private pid/net/ipc namespaces, private
/tmp and HOME); the only writable host path is the run directory.  See README.md.
"""

import dataclasses
import difflib
import hashlib
import json
import math
import multiprocessing
import os
import random
import re
import select
import shutil
import stat
import subprocess
import sys
import tempfile
import threading
import time
import traceback
from concurrent.futures import ProcessPoolExecutor, ThreadPoolExecutor
from pathlib import Path

sys.dont_write_bytecode = True
from diff_common import DiffParser, prepare, run_cli, sandbox_command

SCRIPT = Path(__file__).resolve()
SANDBOX_WORK = "/tmp/work"

# Measured on the idle 96-core dev host (2026-11-01, debug candidate against the
# frozen debug baseline, worker processes): --jobs 32 86-87 s for 400 seeds (48% of
# the budget), 93 s while upstream regression and repeated nextest runs load the
# host; --jobs 48 67 s, --jobs 64 59 s. Each case runs about 750 serial tmux
# clients. The budget stops starting new cases (they count as skipped, which
# fails the run); minimisation then gets what is left of --deadline.
PROFILES = {
    "default": {"seeds": 400, "budget": 180.0},
    "quick": {"seeds": 150, "budget": 60.0},
}

# Per-binary wall limit for one case and per tmux client invocation.
CASE_TIMEOUT = 40.0
CLIENT_TIMEOUT = 10.0
SYNC_TIMEOUT = 10.0
RENDER_ROUNDS = 12
# Longer than the 100 ms discard timer (TTY_BLOCK_INTERVAL) of a blocked client.
MARKER_PATIENCE = 0.5

TERM_NAME = "tmux-256color"

# ---------------------------------------------------------------------------
# Generator
# ---------------------------------------------------------------------------

INNER_SIZES = [(80, 24), (40, 10), (20, 5), (10, 3), (132, 40), (7, 2), (1, 1)]
CLIENT_SIZES = [(80, 24), (40, 12), (20, 6), (100, 30), (10, 4), (132, 42)]
BIG_NUMBERS = [65535, 65536, 2**31 - 1, 2**31, 2**32, 2**32 + 1, 2**32 + 7, 99999999999]
WIDE_CHARS = "一丁七万丈三上下不与丑专且世丘丙业丛东丝両中龍龥가각간갈감"
EMOJI = ["😀", "👍🏽", "👨\u200d👩\u200d👧", "🇯🇵", "❤\ufe0f", "☕", "🧑\u200d💻", "✈"]
COMBINING = ["\u0301", "\u0300\u0301\u0302", "\u20dd", "\u200d", "\ufe0f", "\u0332"]
INVALID_UTF8 = [b"\xff", b"\xc0\x80", b"\xe4\xb8", b"\x80", b"\xed\xa0\x80", b"\xf4\x90\x80\x80", b"\xfe\xfe", b"\xe2\x82"]
C0_TOKENS = [b"\r", b"\n", b"\r\n", b"\b", b"\t", b"\x0b", b"\x0c", b"\x0e", b"\x0f", b"\x1b(0", b"\x1b(B",
             b"\x1bD", b"\x1bE", b"\x1bM", b"\x1bH"]
CURSOR_FINALS = "HfABCDGdEF`ae"
EDIT_FINALS = "LM@PXSTbKJ"
MODES = [("?", 6), ("?", 7), ("", 4), ("?", 25), ("?", 47), ("?", 1047), ("?", 1049), ("?", 69), ("", 20)]
COPY_COMMANDS = ["cursor-up", "cursor-down", "cursor-left", "cursor-right", "page-down", "page-up", "history-top",
                 "history-bottom", "select-line", "begin-selection", "start-of-line", "end-of-line",
                 "halfpage-down", "scroll-down", "scroll-up", "top-line", "bottom-line", "middle-line"]
POPUP_X = ["-5", "0", "1", "9999", "R", "P", "M", "C", "W", "2147483648", "-2147483649", "#{popup_pane_right}"]
POPUP_Y = ["-5", "0", "1", "9999", "P", "M", "C", "S", "W", "2147483648", "#{popup_pane_bottom}"]
POPUP_SIZES = ["1", "2", "3", "5", "50%", "100%", "10", "999"]
BORDER_LINES = ["single", "rounded", "double", "heavy", "simple", "padded", "none"]
TINY_SIZES = [(1, 1), (2, 1), (1, 2), (3, 2)]


class Generator:
    """Seeded case generator; the same seed always yields the same case."""

    def __init__(self, seed):
        self.rng = random.Random(seed)
        self.seed = seed

    def case(self):
        rng = self.rng
        width, height = rng.choice(INNER_SIZES)
        client_width, client_height = rng.choice(CLIENT_SIZES)
        self.base = (width, height)
        self.size = (width, height)
        self.overlay = False
        steps = []
        feeds = rng.randint(8, 16)
        for index in range(feeds):
            steps.append({"feed": self.chunk()})
            if rng.random() < 0.35:
                steps.append({"cmd": self.command()})
                steps.append({"check": True})
            elif (index + 1) % 4 == 0:
                steps.append({"check": True})
        if "check" not in steps[-1]:
            steps.append({"check": True})
        return {
            "seed": self.seed,
            "inner_size": [width, height],
            "client_size": [client_width, client_height],
            "history_limit": rng.choice([0, 30, 200]),
            "steps": steps,
        }

    # -- stream tokens --------------------------------------------------------

    def number(self):
        rng = self.rng
        width, height = self.size
        roll = rng.random()
        if roll < 0.3:
            return rng.randint(0, 5)
        if roll < 0.6:
            return max(0, rng.choice([width - 1, width, width + 1, height - 1, height, height + 1, 2 * width]))
        if roll < 0.85:
            return rng.choice(BIG_NUMBERS)
        return rng.randint(0, 300)

    def param(self):
        return None if self.rng.random() < 0.1 else self.number()

    def csi(self, final, params, private=""):
        return ["csi", private, params, final]

    def text(self, length):
        rng = self.rng
        alphabet = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789 .,:;-=+*/_#"
        return "".join(rng.choice(alphabet) for _ in range(length)).encode()

    def token(self):
        rng = self.rng
        width, height = self.size
        kinds = [
            ("ascii", 15), ("lines", 5), ("wide", 6), ("emoji", 3), ("combining", 4), ("invalid", 4),
            ("c0", 8), ("cursor", 14), ("region", 5), ("margins", 2), ("edit", 10), ("tabs", 4),
            ("saverestore", 4), ("mode", 6), ("decaln", 1), ("ris", 1), ("sgr", 8), ("hyperlink", 2),
        ]
        kind = rng.choices([name for name, _ in kinds], [weight for _, weight in kinds])[0]
        if kind == "ascii":
            length = rng.choice([1, 3, 8, width - 1, width, width + 1, 2 * width + 3])
            return ["raw", self.text(max(1, min(length, 400))).hex()]
        if kind == "lines":
            count = rng.choice([1, 2, height, height + 1, 3 * height + 2])
            lines = b"".join(self.text(rng.randint(0, min(width + 2, 60))) + b"\r\n" for _ in range(min(count, 150)))
            return ["raw", lines.hex()]
        if kind == "wide":
            return ["raw", "".join(rng.choice(WIDE_CHARS) for _ in range(rng.randint(1, max(1, width)))).encode().hex()]
        if kind == "emoji":
            return ["raw", "".join(rng.choice(EMOJI) for _ in range(rng.randint(1, 4))).encode().hex()]
        if kind == "combining":
            base = rng.choice(["", "e", "a", "一", "x"])
            return ["raw", (base + rng.choice(COMBINING)).encode().hex()]
        if kind == "invalid":
            return ["raw", rng.choice(INVALID_UTF8).hex()]
        if kind == "c0":
            return ["raw", rng.choice(C0_TOKENS).hex()]
        if kind == "cursor":
            final = rng.choice(CURSOR_FINALS)
            count = 2 if final in "Hf" else 1
            return self.csi(final, [self.param() for _ in range(rng.choice([0, count, count]))])
        if kind == "region":
            shape = rng.random()
            if shape < 0.2:
                params = []
            elif shape < 0.4:
                top = rng.randint(1, max(1, height))
                params = [top + rng.randint(1, 3), top]  # inverted
            elif shape < 0.5:
                params = [0, 0]
            elif shape < 0.6:
                params = [self.param()]
            else:
                params = [self.param(), self.param()]
            return self.csi("r", params)
        if kind == "margins":
            return self.csi("s", [self.param(), self.param()])
        if kind == "edit":
            final = rng.choice(EDIT_FINALS)
            if final in "KJ":
                return self.csi(final, [rng.choice([None, 0, 1, 2, 3, 9, 2**31 - 1])])
            return self.csi(final, [self.param()])
        if kind == "tabs":
            choice = rng.randrange(6)
            if choice == 0:
                return ["raw", b"\t".hex()]
            if choice == 1:
                return self.csi("Z", [self.param()])
            if choice == 2:
                return self.csi("I", [self.param()])
            if choice == 3:
                return self.csi("g", [rng.choice([None, 0, 3, 5])])
            if choice == 4:
                return ["raw", b"\x1bH".hex()]
            return ["raw", b"\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t\t".hex()]
        if kind == "saverestore":
            return ["raw", rng.choice([b"\x1b7", b"\x1b8", b"\x1b[s", b"\x1b[u"]).hex()]
        if kind == "mode":
            private, mode = rng.choice(MODES)
            return self.csi(rng.choice("hl"), [mode], private)
        if kind == "decaln":
            return ["raw", b"\x1b#8".hex()]
        if kind == "ris":
            return ["raw", b"\x1bc".hex()]
        if kind == "sgr":
            return self.csi("m", self.sgr())
        uri = rng.choice(["http://example.invalid/a", "file:///x", ""])
        link = b"\x1b]8;id=%d;%s\x1b\\" % (rng.randint(0, 3), uri.encode())
        return ["raw", link.hex()]

    def sgr(self):
        rng = self.rng
        params = []
        for _ in range(rng.randint(0, 4)):
            roll = rng.random()
            if roll < 0.4:
                params.append(rng.choice([0, 1, 2, 3, 4, 5, 7, 8, 9, 21, 22, 24, 27, 53, 39, 49]))
            elif roll < 0.6:
                params.append(rng.choice(range(30, 38)) if rng.random() < 0.5 else rng.choice(range(90, 108)))
            elif roll < 0.8:
                params.extend([rng.choice([38, 48, 58]), 5, rng.choice([0, 7, 15, 16, 231, 255, 256, 65535])])
            elif roll < 0.9:
                params.extend([rng.choice([38, 48]), 2, rng.randint(0, 300), rng.randint(0, 255), rng.randint(0, 255)])
            else:
                params.append(rng.choice(["4:3", "4:0", "58:5:9", "38:2::1:2:3"]))
        return params

    def chunk(self):
        return [self.token() for _ in range(self.rng.randint(3, 25))]

    # -- server commands -------------------------------------------------------

    def command(self):
        rng = self.rng
        width, height = self.base
        if self.overlay and rng.random() < 0.5:
            self.overlay = False
            return {"kind": "overlay-close", "argv": ["display-popup", "-C", "-c", "{client}"]}
        kinds = [
            ("tiny", 6), ("restore", 4), ("resize", 3), ("resize-auto", 1), ("resize-pane", 3), ("split", 4),
            ("kill-others", 2), ("clear-history", 2), ("copy-mode", 4), ("copy-cmd", 5), ("copy-exit", 2),
            ("status", 3), ("status-position", 1), ("border-status", 2), ("popup", 4), ("menu", 3),
        ]
        kind = rng.choices([name for name, _ in kinds], [weight for _, weight in kinds])[0]
        if kind == "tiny":
            size = rng.choice(TINY_SIZES)
            self.size = size
            return {"kind": "plain", "argv": ["resize-window", "-t", "t", "-x", str(size[0]), "-y", str(size[1])]}
        if kind == "restore":
            self.size = (width, height)
            return {"kind": "plain", "argv": ["resize-window", "-t", "t", "-x", str(width), "-y", str(height)]}
        if kind == "resize":
            size = (rng.choice([width + 1, max(1, width - 1), 2 * width, 300]), rng.choice([height + 1, max(1, height - 1), 2 * height, 100]))
            self.size = size
            return {"kind": "plain", "argv": ["resize-window", "-t", "t", "-x", str(size[0]), "-y", str(size[1])]}
        if kind == "resize-auto":
            return {"kind": "client", "argv": ["resize-window", "-t", "t", rng.choice(["-A", "-a"])]}
        if kind == "resize-pane":
            argv = ["resize-pane", "-t", "%0"]
            choice = rng.randrange(4)
            if choice == 0:
                argv += ["-x", str(rng.choice([1, 2, width, 999]))]
            elif choice == 1:
                argv += ["-y", str(rng.choice([1, 2, height, 999]))]
            elif choice == 2:
                argv += ["-Z"]
            else:
                argv += [rng.choice(["-L", "-R", "-U", "-D"]), str(rng.choice([1, 5, 999]))]
            return {"kind": "plain", "argv": argv}
        if kind == "split":
            argv = ["split-window", "-d", "-t", "%0", rng.choice(["-h", "-v"])]
            if rng.random() < 0.5:
                argv += ["-l", rng.choice(["1", "2", "50%", "999"])]
            return {"kind": "plain", "argv": argv + ["exec cat"]}
        if kind == "kill-others":
            return {"kind": "plain", "argv": ["kill-pane", "-a", "-t", "%0"]}
        if kind == "clear-history":
            return {"kind": "plain", "argv": ["clear-history", "-t", "%0"]}
        if kind == "copy-mode":
            return {"kind": "plain", "argv": ["copy-mode", "-t", "%0"]}
        if kind == "copy-cmd":
            # copy-mode is a no-op when already in it, so the command always
            # reaches a copy-mode pane.
            return {"kind": "plain", "argv": ["copy-mode", "-t", "%0", ";", "send-keys", "-X", "-t", "%0",
                                              rng.choice(COPY_COMMANDS)]}
        if kind == "copy-exit":
            return {"kind": "plain", "argv": ["copy-mode", "-q", "-t", "%0"]}
        if kind == "status":
            return {"kind": "plain", "argv": ["set", "-g", "status", rng.choice(["off", "on", "2", "5"])]}
        if kind == "status-position":
            return {"kind": "plain", "argv": ["set", "-g", "status-position", rng.choice(["top", "bottom"])]}
        if kind == "border-status":
            return {"kind": "plain", "argv": ["set", "-g", "pane-border-status", rng.choice(["top", "bottom", "off"])]}
        if kind == "popup":
            self.overlay = True
            argv = ["display-popup", "-c", "{client}", "-x", rng.choice(POPUP_X), "-y", rng.choice(POPUP_Y),
                    "-w", rng.choice(POPUP_SIZES), "-h", rng.choice(POPUP_SIZES), "-T", "pop"]
            if rng.random() < 0.3:
                argv += ["-B"] if rng.random() < 0.3 else ["-b", rng.choice(BORDER_LINES)]
            return {"kind": "popup", "argv": argv + ["{popup_command}"]}
        self.overlay = True
        argv = ["display-menu", "-c", "{client}", "-x", rng.choice(POPUP_X), "-y", rng.choice(POPUP_Y), "-T", "menu"]
        if rng.random() < 0.3:
            argv += ["-b", rng.choice(BORDER_LINES)]
        return {"kind": "client", "argv": argv + ["alpha", "a", "refresh-client", "", "beta-long-item-name", "b",
                                                  "refresh-client"]}


def render_token(token):
    if token[0] == "raw":
        return bytes.fromhex(token[1])
    _, private, params, final = token
    text = ";".join("" if value is None else str(value) for value in params)
    return ("\x1b[" + private + text + final).encode()


def render_feed(tokens):
    return b"".join(render_token(token) for token in tokens)


def escape_bytes(data, keep_newlines=False):
    """Readable form of a byte stream: printable ASCII/UTF-8 kept, the rest escaped."""
    text = data.decode("utf-8", errors="backslashreplace")
    out = []
    for char in text:
        code = ord(char)
        if char == "\n" and keep_newlines:
            out.append(char)
        elif char == "\x1b":
            out.append("\\e")
        elif code < 0x20 or code == 0x7f:
            out.append("\\x%02x" % code)
        else:
            out.append(char)
    return "".join(out)


# ---------------------------------------------------------------------------
# Runner
# ---------------------------------------------------------------------------

class CaseError(Exception):
    pass


class Log:
    """Trace log: one line per stage with seed, binary and timing.

    Shared by the threads of one process and, through pickling, by the worker processes: each reopens the same file
    in append mode and writes every line with one call, so lines from different processes never interleave. Times stay
    comparable because the monotonic clock is system-wide.
    """

    def __init__(self, path, start=None):
        self.path = path
        self.lock = threading.Lock()
        self.handle = open(path, "a", buffering=1)
        self.start = time.monotonic() if start is None else start

    def __reduce__(self):
        return (Log, (self.path, self.start))

    def write(self, stage, seed="-", binary="-", message=""):
        line = "%9.3f %-14s seed=%s bin=%s %s\n" % (time.monotonic() - self.start, stage, seed, binary, message)
        with self.lock:
            self.handle.write(line)


PANE_FORMAT = ("cursor=#{cursor_x},#{cursor_y} region=#{scroll_region_upper},#{scroll_region_lower} "
               "history=#{history_size}/#{history_limit} alternate=#{alternate_on} "
               "altsaved=#{alternate_saved_x},#{alternate_saved_y} size=#{pane_width}x#{pane_height} "
               "at=#{pane_left},#{pane_top} flags=c#{cursor_flag}i#{insert_flag}w#{wrap_flag}o#{origin_flag} "
               "dead=#{pane_dead} mode=#{pane_in_mode}:#{pane_mode} copy=#{copy_cursor_x},#{copy_cursor_y} "
               "scroll=#{scroll_position} sel=#{selection_present}:#{selection_start_x},#{selection_start_y}-"
               "#{selection_end_x},#{selection_end_y} zoom=#{window_zoomed_flag} window=#{window_width}x#{window_height}")
PANES_FORMAT = "#{pane_id} #{pane_left},#{pane_top} #{pane_width}x#{pane_height} active=#{pane_active} cursor=#{cursor_x},#{cursor_y}"
OUTER_FORMAT = ("cursor=#{cursor_x},#{cursor_y} visible=#{cursor_flag} alternate=#{alternate_on} "
                "size=#{pane_width}x#{pane_height} dead=#{pane_dead}")
# client_discarded is left out: whether output is discarded depends on how fast
# the observer drains the client, only the settled screen is deterministic.
# Terminal type and features are included so that a late reply to the client's
# terminal queries, which would change how it draws, shows up as a difference.
CLIENT_FORMAT = ("client=#{client_width}x#{client_height} bigger=#{window_bigger} "
                 "offset=#{window_offset_x},#{window_offset_y} "
                 "termtype=[#{client_termtype}] features=#{client_termfeatures}")


def fifo_reader(path):
    """Pane command: raw tty (no output post-processing) fed from a FIFO."""
    return "stty raw -echo; exec cat <>%s" % path


def join_commands(*commands):
    argv = []
    for command in commands:
        if argv:
            argv.append(";")
        argv.extend(command)
    return argv


class BinaryRun:
    """One replay of a case against one binary, in its own servers and work dir."""

    def __init__(self, ctx, label, binary, case, workdir):
        self.ctx = ctx
        self.label = label
        self.binary = binary
        self.case = case
        self.workdir = workdir
        self.inner = os.path.join(workdir, "i.sock")
        self.outer = os.path.join(workdir, "o.sock")
        self.fifo = os.path.join(workdir, "feed")
        self.marker_fifo = os.path.join(workdir, "marker")
        self.fd = None
        self.marker_fd = None
        self.client = None
        self.popups = []
        self.state_markers = 0
        self.render_markers = 0
        self.settled_render = ""
        self.pending = []
        self.deadline = min(time.monotonic() + CASE_TIMEOUT, ctx.hard_deadline)
        self.seed = case["seed"]

    def log(self, stage, message=""):
        self.ctx.log.write(stage, self.seed, self.label, message)

    def normalize(self, text):
        # Only run-specific identities are rewritten; screen content is not.
        text = text.replace(self.workdir, "<WORK>").replace(self.binary, "<BIN>")
        return re.sub(r"/dev/pts/[0-9]+", "<PTY>", text)

    def remaining(self, limit):
        left = self.deadline - time.monotonic()
        if left <= 0:
            raise CaseError("case deadline exceeded")
        return min(limit, left)

    def tmux(self, socket, argv, binary=None, check=True):
        command = [binary or self.binary, "-S", socket] + argv
        try:
            done = subprocess.run(command, stdin=subprocess.DEVNULL, capture_output=True,
                                  timeout=self.remaining(CLIENT_TIMEOUT), env=self.ctx.env, cwd=self.workdir)
        except subprocess.TimeoutExpired:
            raise CaseError("client timeout: %s" % " ".join(argv[:3]))
        out = done.stdout.decode("utf-8", errors="backslashreplace")
        err = done.stderr.decode("utf-8", errors="backslashreplace")
        if check and done.returncode != 0:
            raise CaseError("client failed rc=%d: %s: %s" % (done.returncode, " ".join(argv[:3]), err.strip()))
        return done.returncode, out, err

    # -- setup ----------------------------------------------------------------

    def start_inner(self):
        width, height = self.case["inner_size"]
        os.mkfifo(self.fifo)
        os.mkfifo(self.marker_fifo)
        self.tmux(self.inner, ["-f", "/dev/null"] + join_commands(
            ["start-server"],
            ["set", "-g", "default-shell", "/bin/sh"],
            ["set", "-g", "history-limit", str(self.case["history_limit"])],
            ["set", "-g", "window-size", "manual"],
            ["set", "-g", "status-interval", "0"],
            ["set", "-g", "status-right", "#{?window_bigger,[#{window_offset_x}#,#{window_offset_y}] ,}R"],
            ["set", "-g", "pane-border-format", "B#{pane_index}"],
            ["set", "-g", "allow-passthrough", "all"],
            ["set", "-g", "bell-action", "none"],
            # Fixed client features instead of detection; all are understood
            # by the observer.
            ["set", "-sa", "terminal-features", TERM_NAME + ":256:RGB:strikethrough:usstyle:overline:hyperlinks"],
            ["new-session", "-d", "-s", "t", "-n", "w", "-x", str(width), "-y", str(height), fifo_reader(self.fifo)],
            # Render markers go through a pane of a hidden window: the stream
            # pane may sit in copy mode, where its passthrough is not sent.
            ["new-window", "-d", "-t", "t:9", "-n", "m", fifo_reader(self.marker_fifo)],
            ["set", "-w", "-t", "t:9", "window-status-format", ""],
            ["set", "-w", "-t", "t:9", "window-status-current-format", ""],
        ))
        self.fd = self.open_fifo(self.fifo)
        self.marker_fd = self.open_fifo(self.marker_fifo)

    def open_fifo(self, path):
        # The pane's shell opens the FIFO only after `stty raw -echo`, so a
        # successful non-blocking open means the reader exists and the pane
        # already stopped output post-processing.
        while True:
            try:
                return os.open(path, os.O_WRONLY | os.O_NONBLOCK)
            except OSError as error:
                if error.errno != 6:  # ENXIO: no reader yet
                    raise
            self.remaining(SYNC_TIMEOUT)
            time.sleep(0.002)

    def start_outer(self):
        width, height = self.case["client_size"]
        attach = "exec env -u TMUX %s -S %s attach -t t" % (self.binary, self.inner)
        self.tmux(self.outer, ["-f", "/dev/null"] + join_commands(
            ["start-server"],
            ["set", "-g", "default-shell", "/bin/sh"],
            ["set", "-g", "default-terminal", TERM_NAME],
            ["set", "-g", "status", "off"],
            ["set", "-g", "window-size", "manual"],
            ["set", "-g", "history-limit", "0"],
            ["set", "-g", "status-interval", "0"],
            ["new-session", "-d", "-s", "o", "-x", str(width), "-y", str(height), attach],
        ), binary=self.ctx.observer)
        start = time.monotonic()
        while True:
            _, out, _ = self.tmux(self.inner, ["list-clients", "-F", "#{client_name} #{client_session}"])
            fields = out.split()
            if len(fields) == 2:
                self.client = fields[0]
                break
            if time.monotonic() - start > SYNC_TIMEOUT:
                raise CaseError("client did not attach: %r" % out)
            time.sleep(0.005)
        self.render_settle()

    # -- feeding and synchronisation -------------------------------------------

    def write(self, data, fd=None):
        fd = self.fd if fd is None else fd
        view = memoryview(data)
        while view:
            _, writable, _ = select.select([], [fd], [], self.remaining(SYNC_TIMEOUT))
            if not writable:
                raise CaseError("feed stalled")
            view = view[os.write(fd, view):]

    def wait_title(self, socket, target, title, patience, binary=None):
        """True once the pane title is `title`; False after `patience` seconds."""
        pause = 0.0005
        give_up = time.monotonic() + patience
        while True:
            _, out, _ = self.tmux(socket, ["display", "-p", "-t", target, "#{pane_title}"], binary=binary)
            if out.rstrip("\n") == title:
                return True
            if time.monotonic() > give_up:
                return False
            self.remaining(SYNC_TIMEOUT)
            time.sleep(pause)
            pause = min(pause * 2, 0.01)

    def sync_state(self, cancel=True):
        # The OSC 2 title is applied in stream order, so seeing it means every
        # earlier byte has been parsed.  Tokens are complete sequences (or a
        # stray UTF-8 fragment, which the ESC ends like any other byte would),
        # so between tokens no CAN is needed and the stream stays as generated.
        self.state_markers += 1
        marker = "S%d" % self.state_markers
        self.write((b"\x18" if cancel else b"") + b"\x1b]2;" + marker.encode() + b"\x1b\\")
        if not self.wait_title(self.inner, "%0", marker, SYNC_TIMEOUT):
            raise CaseError("pane never parsed state marker %s" % marker)

    def render_mark(self):
        # Passthrough "all" reaches the client tty in stream order even while a
        # redraw is deferred; the observer applies the OSC 2 once it has
        # processed everything the client received before it.  A client that
        # cannot keep up discards its pending output (tty_block_maybe), marker
        # included, so a marker that does not arrive is replaced by a new one.
        for _ in range(int(SYNC_TIMEOUT / MARKER_PATIENCE)):
            self.render_markers += 1
            marker = "P%d" % self.render_markers
            payload = b"\x1b]2;" + marker.encode() + b"\x07"
            self.write(b"\x1bPtmux;" + payload.replace(b"\x1b", b"\x1b\x1b") + b"\x1b\\", self.marker_fd)
            if self.wait_title(self.outer, "o", marker, MARKER_PATIENCE, binary=self.ctx.observer):
                return
        raise CaseError("observer never received a render marker")

    def render_capture(self):
        _, screen, _ = self.tmux(self.outer, join_commands(
            ["capture-pane", "-ep", "-t", "o"], ["display", "-p", "-t", "o", OUTER_FORMAT]), binary=self.ctx.observer)
        _, client, _ = self.tmux(self.inner, ["display", "-p", "-c", self.client, CLIENT_FORMAT])
        return screen + client

    def render_settle(self):
        # Deferred redraws land after a marker; two identical captures taken
        # after consecutive markers mean the client has gone quiet.
        previous = None
        for _ in range(RENDER_ROUNDS):
            self.render_mark()
            current = self.render_capture()
            if current == previous:
                self.settled_render = current
                return
            previous = current
        raise CaseError("render did not settle in %d rounds" % RENDER_ROUNDS)

    # -- steps ----------------------------------------------------------------

    def run_command(self, index, command):
        if command["kind"] != "plain" and not self.ctx.render:
            return
        argv = [self.client if arg == "{client}" else arg for arg in command["argv"]]
        if command["kind"] == "popup":
            self.open_popup(index, argv)
            return
        rc, out, err = self.tmux(self.inner, argv, check=False)
        self.pending.append("cmd %s rc=%d out=%r err=%r" % (" ".join(command["argv"]), rc, out, err))
        if command["kind"] == "overlay-close":
            self.reap_popups()

    def open_popup(self, index, argv):
        channel = "popup%d" % index
        popup_command = "%s -S %s wait-for -S %s; exec cat" % (self.binary, self.inner, channel)
        argv = [popup_command if arg == "{popup_command}" else arg for arg in argv]
        popup = subprocess.Popen([self.binary, "-S", self.inner] + argv, stdin=subprocess.DEVNULL,
                                 stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=self.ctx.env, cwd=self.workdir)
        waiter = subprocess.Popen([self.binary, "-S", self.inner, "wait-for", channel], stdin=subprocess.DEVNULL,
                                  stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, env=self.ctx.env,
                                  cwd=self.workdir)
        # display-popup only returns once the popup closes; its command signals
        # the channel when it starts, which proves the overlay is installed.
        # A popup that cannot be shown makes display-popup return at once.
        try:
            while True:
                if waiter.poll() is not None:
                    self.popups.append(popup)
                    self.pending.append("popup %s shown" % " ".join(argv[:-1]))
                    return
                if popup.poll() is not None:
                    out, err = popup.communicate()
                    self.pending.append("popup %s rc=%d out=%r err=%r" % (
                        " ".join(argv[:-1]), popup.returncode, out.decode(errors="replace"),
                        err.decode(errors="replace")))
                    return
                self.remaining(SYNC_TIMEOUT)
                time.sleep(0.002)
        finally:
            if waiter.poll() is None:
                waiter.kill()
                waiter.wait()

    def reap_popups(self):
        for popup in self.popups:
            try:
                popup.wait(timeout=self.remaining(CLIENT_TIMEOUT))
            except subprocess.TimeoutExpired:
                raise CaseError("popup client did not exit after close")
        self.popups = []

    def snapshot(self):
        _, state, _ = self.tmux(self.inner, join_commands(
            ["display", "-p", "@capture-J"], ["capture-pane", "-epJ", "-S", "-", "-E", "-", "-t", "%0"],
            ["display", "-p", "@capture-N"], ["capture-pane", "-epN", "-S", "-", "-E", "-", "-t", "%0"],
            ["display", "-p", "@capture-M"], ["capture-pane", "-epM", "-t", "%0"],
            ["display", "-p", "@pane"], ["display", "-p", "-t", "%0", PANE_FORMAT],
            ["display", "-p", "@panes"], ["list-panes", "-t", "t", "-F", PANES_FORMAT],
            ["display", "-p", "@capture-alternate"], ["capture-pane", "-epaq", "-S", "-", "-E", "-", "-t", "%0"],
        ))
        events = "".join(line + "\n" for line in self.pending)
        self.pending = []
        # The preceding step already waited for the incremental render to settle.
        # Its attributes can depend on redraw timing because tmux's tty state can
        # disagree with the terminal: tty_hyperlink() records a link change but
        # emits nothing when called without hyperlinks (tty_cell(..., NULL) for
        # borders, scrollbars, padding), and tty_colours_us() emits Setulc1 for
        # a palette underline colour without recording it.  The stale attribute
        # then leaks into later cells depending on which partial redraw ran
        # last.  A full client redraw gives the strict comparison.
        incremental = full = ""
        if self.ctx.render:
            incremental = self.settled_render
            self.tmux(self.inner, ["refresh-client", "-t", self.client])
            self.render_settle()
            full = self.settled_render
        return {"state": self.normalize(escape_bytes((events + state).encode(), keep_newlines=True)),
                "render": self.normalize(escape_bytes(full.encode(), keep_newlines=True)),
                "incremental": self.normalize(escape_bytes(incremental.encode(), keep_newlines=True))}

    def run(self):
        result = {"checkpoints": [], "error": None}
        started = time.monotonic()
        try:
            self.log("start")
            self.start_inner()
            if self.ctx.render:
                self.start_outer()
            self.log("ready", "%.3fs" % (time.monotonic() - started))
            # Every step starts from a quiet server: the previous feed is fully
            # parsed and, with a client, fully drawn.  Inside a feed each token
            # is parsed before the next is written.  tmux's client output
            # depends on how pane reads and deferred redraws interleave
            # (server_client_check_redraw defers while output is pending), so
            # letting input overlap makes even one binary disagree with itself.
            for index, step in enumerate(self.case["steps"]):
                if "feed" in step:
                    for token in step["feed"]:
                        self.write(render_token(token))
                        self.sync_state(cancel=False)
                    if self.ctx.render:
                        self.render_settle()
                elif "cmd" in step:
                    self.run_command(index, step["cmd"])
                    self.sync_state()
                    if self.ctx.render:
                        self.render_settle()
                else:
                    checkpoint = self.snapshot()
                    checkpoint["step"] = index
                    result["checkpoints"].append(checkpoint)
                    self.log("checkpoint", "step=%d t=%.3fs" % (index, time.monotonic() - started))
        except (CaseError, BrokenPipeError) as error:
            # A vanished server (crash, e.g. a debug overflow panic) shows up
            # as a closed feed or a failed client; name it explicitly.
            result["error"] = self.normalize("%s: %s [%s]" % (type(error).__name__, error, self.server_status()))
            self.log("case-error", result["error"])
        except Exception:
            result["error"] = "harness exception: " + traceback.format_exc()
            self.log("harness-error", result["error"].replace("\n", " | "))
        finally:
            self.teardown()
        self.log("done", "%.3fs" % (time.monotonic() - started))
        return result

    def server_status(self):
        try:
            done = subprocess.run([self.binary, "-S", self.inner, "list-panes", "-a", "-F", "#{pane_id}:#{pane_dead}"],
                                  stdin=subprocess.DEVNULL, capture_output=True, timeout=CLIENT_TIMEOUT,
                                  env=self.ctx.env)
        except subprocess.TimeoutExpired:
            return "inner server not responding"
        if done.returncode != 0:
            return "inner server gone: " + done.stderr.decode(errors="replace").strip()
        return "inner server alive, panes " + done.stdout.decode(errors="replace").replace("\n", " ").strip()

    def teardown(self):
        for socket, binary in ((self.inner, self.binary), (self.outer, self.ctx.observer)):
            if os.path.exists(socket):
                try:
                    subprocess.run([binary, "-S", socket, "kill-server"], stdin=subprocess.DEVNULL,
                                   capture_output=True, timeout=CLIENT_TIMEOUT, env=self.ctx.env)
                except subprocess.TimeoutExpired:
                    self.log("teardown", "kill-server timeout on %s" % socket)
        for popup in self.popups:
            if popup.poll() is None:
                popup.kill()
            popup.wait()
        for fd in (self.fd, self.marker_fd):
            if fd is not None:
                os.close(fd)


# ---------------------------------------------------------------------------
# Comparison, artifacts and minimisation
# ---------------------------------------------------------------------------

def result_text(result):
    parts = []
    for number, checkpoint in enumerate(result["checkpoints"]):
        parts.append("== checkpoint %d (step %d)\n-- state\n%s-- render\n%s-- incremental render\n%s" % (
            number, checkpoint["step"], checkpoint["state"], checkpoint["render"], checkpoint["incremental"]))
    parts.append("== error\n%s\n" % result["error"])
    return "".join(parts)


def first_difference(base, cand):
    """Index of the first differing checkpoint, len(...) when only the tail/error differ, None when equal."""
    if result_text(base) == result_text(cand):
        return None
    for index, (left, right) in enumerate(zip(base["checkpoints"], cand["checkpoints"])):
        if left != right:
            return index
    return min(len(base["checkpoints"]), len(cand["checkpoints"]))


def only_render_differs(base, cand):
    """True when state, error and checkpoint count agree and only a render (incremental or full) differs."""
    if base["error"] != cand["error"] or len(base["checkpoints"]) != len(cand["checkpoints"]):
        return False
    for left, right in zip(base["checkpoints"], cand["checkpoints"]):
        if left["state"] != right["state"]:
            return False
    return True


def stream_report(case):
    lines = ["seed %d inner %s client %s history-limit %d" % (
        case["seed"], case["inner_size"], case["client_size"], case["history_limit"])]
    hex_lines = []
    for index, step in enumerate(case["steps"]):
        if "feed" in step:
            data = render_feed(step["feed"])
            lines.append("step %d feed %s" % (index, escape_bytes(data)))
            hex_lines.append("step %d %s" % (index, data.hex()))
        elif "cmd" in step:
            lines.append("step %d cmd %s" % (index, " ".join(step["cmd"]["argv"])))
        else:
            lines.append("step %d checkpoint" % index)
    return "\n".join(lines) + "\n", "\n".join(hex_lines) + "\n"


def write_artifacts(directory, case, base, cand, ctx, note=""):
    directory.mkdir(parents=True, exist_ok=True)
    (directory / "case.json").write_text(json.dumps(case, indent=1) + "\n")
    escaped, hexed = stream_report(case)
    (directory / "stream.txt").write_text(escaped)
    (directory / "stream.hex").write_text(hexed)
    base_text, cand_text = result_text(base), result_text(cand)
    (directory / "baseline.txt").write_text(base_text)
    (directory / "candidate.txt").write_text(cand_text)
    diff = difflib.unified_diff(base_text.splitlines(True), cand_text.splitlines(True), "baseline", "candidate")
    (directory / "diff.txt").write_text("".join(diff))
    repro = "%s %s --baseline %s --binary %s --replay %s%s\n" % (
        sys.executable, SCRIPT, ctx.host_baseline, ctx.host_candidate,
        ctx.host_path(directory / "case.json"), "" if ctx.render else " --no-render")
    (directory / "README.txt").write_text("%s\nrepro: %s" % (note, repro))


@dataclasses.dataclass
class Context:
    log: Log
    env: dict
    render: bool
    baseline: str
    candidate: str
    observer: str
    work: Path
    run_root: Path
    host_root: str
    host_baseline: str
    host_candidate: str
    keep_work: bool
    # No case may run past this point, so the run ends inside --deadline.
    hard_deadline: float

    def host_path(self, path):
        return str(path).replace(SANDBOX_WORK, self.host_root, 1)

    def workdir(self, seed, label):
        # Worker processes each get their own copy of this context, and the minimiser replays one seed
        # concurrently, so only the file system can hand out unique names.
        return tempfile.mkdtemp(prefix="%d-%s-" % (seed, label), dir=self.work)


def run_binary(ctx, label, binary, case):
    workdir = ctx.workdir(case["seed"], label)
    result = BinaryRun(ctx, label, binary, case, workdir).run()
    if not ctx.keep_work:
        shutil.rmtree(workdir, ignore_errors=True)
    return result


def run_pair(ctx, pool, case):
    base = pool.submit(run_binary, ctx, "base", ctx.baseline, case)
    cand = pool.submit(run_binary, ctx, "cand", ctx.candidate, case)
    return base.result(), cand.result()


class BudgetExceeded(Exception):
    pass


class Minimizer:
    """Delta-debugging over steps, tokens and CSI parameters within a time budget."""

    def __init__(self, ctx, pool, deadline, parallel):
        self.ctx = ctx
        self.pool = pool
        self.deadline = deadline
        # Each trial already uses two pool workers (baseline + candidate).
        self.parallel = max(1, parallel)
        self.trials = 0

    def fails(self, case):
        if time.monotonic() > self.deadline:
            raise BudgetExceeded()
        self.trials += 1
        base, cand = run_pair(self.ctx, self.pool, case)
        return first_difference(base, cand) is not None

    def fails_many(self, cases):
        """Index of the first case that still fails, trying `parallel` at a time; None if none do."""
        width = self.parallel
        results = []
        for start in range(0, len(cases), width):
            batch = cases[start:start + width]
            with ThreadPoolExecutor(len(batch)) as trial_pool:
                results.extend(trial_pool.map(self.fails, batch))
            for offset, failed in enumerate(results[start:]):
                if failed:
                    return start + offset
        return None

    def ddmin(self, items, build):
        granularity = 2
        while len(items) >= 2:
            size = -(-len(items) // granularity)
            chunks = [items[index:index + size] for index in range(0, len(items), size)]
            complements = [[item for other, chunk in enumerate(chunks) if other != index for item in chunk]
                           for index in range(len(chunks))]
            found = self.fails_many([build(complement) for complement in complements])
            if found is not None:
                items = complements[found]
                granularity = max(granularity - 1, 2)
                continue
            if granularity >= len(items):
                break
            granularity = min(len(items), granularity * 2)
        if len(items) == 1 and self.fails_many([build([])]) == 0:
            items = []
        return items

    def minimize(self, case, first_step):
        # Step 1: cut everything after the first differing checkpoint.
        steps = [step for step in case["steps"][:first_step + 1]]
        current = dict(case, steps=steps)
        try:
            if not self.fails(current):
                current = case
            # Step 2: drop whole steps (the final checkpoint always stays).
            body = self.ddmin(current["steps"][:-1], lambda kept: dict(current, steps=kept + [{"check": True}]))
            current = dict(current, steps=body + [{"check": True}])
            # Step 3: drop tokens inside each feed.
            for index, step in enumerate(current["steps"]):
                if "feed" not in step:
                    continue

                def with_tokens(tokens, index=index):
                    steps = list(current["steps"])
                    steps[index] = {"feed": tokens}
                    return dict(current, steps=steps)

                tokens = self.ddmin(step["feed"], with_tokens)
                current = with_tokens(tokens)
            # Step 4: shrink CSI parameters towards small values.
            for index, step in enumerate(current["steps"]):
                for position, token in enumerate(step.get("feed", [])):
                    if token[0] != "csi":
                        continue
                    for slot, value in enumerate(token[2]):
                        for smaller in (0, 1, 2):
                            if value is None or not isinstance(value, int) or smaller >= value:
                                continue
                            params = list(token[2])
                            params[slot] = smaller
                            steps = [dict(s) for s in current["steps"]]
                            feed = list(steps[index]["feed"])
                            feed[position] = ["csi", token[1], params, token[3]]
                            steps[index] = {"feed": feed}
                            trial = dict(current, steps=steps)
                            if self.fails(trial):
                                current = trial
                                token = feed[position]
                                break
        except BudgetExceeded:
            pass
        return current


# ---------------------------------------------------------------------------
# Driver
# ---------------------------------------------------------------------------

def sandbox_env():
    return {
        "PATH": "/bin:/usr/bin",
        "TERM": TERM_NAME,
        "LC_ALL": "C.UTF-8",
        "LC_CTYPE": "C.UTF-8",
        "SHELL": "/bin/sh",
        "HOME": SANDBOX_WORK + "/home",
        "TMPDIR": SANDBOX_WORK + "/tmp",
        "TMUX_TMPDIR": SANDBOX_WORK + "/sockets",
    }


def inner_main(config):
    run_root = Path(SANDBOX_WORK)
    for name in ("home", "tmp", "sockets", "work"):
        (run_root / name).mkdir(exist_ok=True)
    log = Log(run_root / "run.log")
    started = time.monotonic()
    budget_end = started + config["budget"]
    # The observer (outer server) is always the baseline, so a candidate
    # change can only show up through what the candidate client writes.
    ctx = Context(log=log, env=sandbox_env(), render=config["render"], baseline=config["baseline"],
                  candidate=config["candidate"], observer=config["baseline"], work=run_root / "work",
                  run_root=run_root, host_root=config["host_root"], host_baseline=config["host_baseline"],
                  host_candidate=config["host_candidate"], keep_work=config["keep_work"],
                  hard_deadline=started + config["deadline"] - 5)
    log.write("config", message=json.dumps(config, sort_keys=True))

    if config["replay"]:
        cases = [json.loads(Path(config["replay"]).read_text())]
    else:
        cases = [Generator(seed).case() for seed in range(config["start_seed"], config["start_seed"] + config["seeds"])]

    summary = {"cases": len(cases), "match": 0, "mismatch": [], "error": [], "skipped": 0, "flaky": [],
               "render_flaky": []}
    failures = []
    # Replays run in worker processes: every tmux client costs about 0.4 ms of interpreter work, and under one GIL
    # threads capped the whole run near 2600 clients/s however many jobs were given. The threads below only wait
    # for these futures. Spawned workers keep nothing in TMPDIR, which the run removes before the interpreter exits
    # (the forkserver's socket directory would still be there for its exit-time cleanup).
    with ProcessPoolExecutor(config["jobs"], mp_context=multiprocessing.get_context("spawn")) as pool:
        def one(case):
            if time.monotonic() > budget_end:
                return case, None, None
            base, cand = run_pair(ctx, pool, case)
            return case, base, cand

        with ThreadPoolExecutor(max(1, config["jobs"] // 2)) as case_pool:
            for case, base, cand in case_pool.map(one, cases):
                seed = case["seed"]
                if base is None:
                    summary["skipped"] += 1
                    continue
                difference = first_difference(base, cand)
                if config["save_all"]:
                    write_artifacts(run_root / "cases" / str(seed), case, base, cand, ctx, "saved by --save-all")
                if difference is None:
                    if base["error"] is not None:
                        summary["error"].append(seed)
                        write_artifacts(run_root / "errors" / str(seed), case, base, cand, ctx,
                                        "both binaries hit the same harness/case error")
                        log.write("case-both-error", seed, message=base["error"].splitlines()[0])
                    else:
                        summary["match"] += 1
                    continue
                if only_render_differs(base, cand):
                    # Rendered attributes and line wrapping depend on how partial
                    # redraws interleave, even for one binary (see Case.snapshot;
                    # a full redraw also continues a wrapped line only when the tty
                    # cursor was left at the right edge, tty_draw_line).  Only a
                    # difference that reproduces on every one of two reruns is a
                    # mismatch (some seeds flake often even baseline vs baseline).
                    # The first run's outputs are kept either way.
                    write_artifacts(run_root / "render-flaky" / str(seed), case, base, cand, ctx,
                                    "only the render differs at checkpoint %d" % difference)
                    reruns = (run_pair(ctx, pool, case) for _ in range(2))
                    if any(first_difference(rerun_base, rerun_cand) is None for rerun_base, rerun_cand in reruns):
                        summary["match"] += 1
                        summary["render_flaky"].append(seed)
                        log.write("render-flaky", seed, message="checkpoint=%d not reproduced" % difference)
                        print("RENDER-FLAKY seed=%d checkpoint=%d" % (seed, difference), flush=True)
                        continue
                summary["mismatch"].append(seed)
                failures.append((case, base, cand, difference))
                write_artifacts(run_root / "failures" / str(seed), case, base, cand, ctx,
                                "first differing checkpoint: %d" % difference)
                log.write("mismatch", seed, message="checkpoint=%d" % difference)
                print("MISMATCH seed=%d checkpoint=%d" % (seed, difference), flush=True)

        minimize_end = min(time.monotonic() + config["minimize_budget"], started + config["deadline"])
        for case, base, cand, difference in failures[:config["minimize_max"]]:
            seed = case["seed"]
            checkpoints = base["checkpoints"] if difference < len(base["checkpoints"]) else cand["checkpoints"]
            first_step = checkpoints[difference]["step"] if difference < len(checkpoints) else len(case["steps"]) - 1
            minimizer = Minimizer(ctx, pool, minimize_end, config["jobs"] // 2)
            try:
                reproduced = minimizer.fails(case)
            except BudgetExceeded:
                log.write("minimize", seed, message="no budget left")
                break
            if not reproduced:
                summary["flaky"].append(seed)
                log.write("flaky", seed, message="mismatch did not reproduce on rerun")
                print("FLAKY seed=%d (mismatch did not reproduce)" % seed, flush=True)
                continue
            small = minimizer.minimize(case, first_step)
            base_small, cand_small = run_pair(ctx, pool, small)
            write_artifacts(run_root / "failures" / str(seed) / "min", small, base_small, cand_small, ctx,
                            "minimized in %d trials" % minimizer.trials)
            log.write("minimized", seed, message="steps=%d trials=%d" % (len(small["steps"]), minimizer.trials))

    summary["wall_seconds"] = round(time.monotonic() - started, 1)
    (run_root / "summary.json").write_text(json.dumps(summary, indent=1) + "\n")
    print("cases=%d match=%d mismatch=%d error=%d flaky=%d render-flaky=%d skipped=%d wall=%.1fs" % (
        summary["cases"], summary["match"], len(summary["mismatch"]), len(summary["error"]),
        len(summary["flaky"]), len(summary["render_flaky"]), summary["skipped"], summary["wall_seconds"]),
        flush=True)
    if summary["mismatch"]:
        print("mismatching seeds: %s" % " ".join(map(str, summary["mismatch"])), flush=True)
    if summary["error"]:
        print("error seeds: %s" % " ".join(map(str, summary["error"])), flush=True)
    ok = summary["match"] == summary["cases"]
    if not config["keep_work"]:
        shutil.rmtree(run_root / "work", ignore_errors=True)
        for name in ("home", "tmp", "sockets"):
            shutil.rmtree(run_root / name, ignore_errors=True)
    if ok:
        return 0
    return 1 if summary["mismatch"] else 2


def sha256(path):
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for block in iter(lambda: handle.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def freeze_binary(source, target):
    # Snapshot the binary so a concurrent relink of the source cannot change
    # it mid-run.
    shutil.copyfile(source, target)
    os.chmod(target, stat.S_IRUSR | stat.S_IXUSR | stat.S_IRGRP | stat.S_IXGRP | stat.S_IROTH | stat.S_IXOTH)
    return sha256(target)


def host_main(args):
    profile = PROFILES["quick" if args.quick else "default"]
    seeds = args.seeds if args.seeds is not None else profile["seeds"]
    budget = args.budget if args.budget is not None else profile["budget"]
    if (seeds < 1 or args.jobs < 2 or not 5 <= args.deadline <= 220
            or not math.isfinite(budget) or budget <= 0
            or not math.isfinite(args.minimize_budget) or args.minimize_budget < 0 or args.minimize_max < 0):
        raise ValueError("invalid seeds/jobs/budget/deadline/minimize options")
    baseline = Path(args.baseline).resolve()
    candidate = Path(args.binary).resolve()
    run_root = prepare("terminal-diff", args)
    (run_root / "bin").mkdir()
    base_sha = freeze_binary(baseline, run_root / "bin" / "baseline")
    cand_sha = freeze_binary(candidate, run_root / "bin" / "candidate")
    replay = None
    if args.replay:
        replay_host = Path(args.replay).resolve()
        shutil.copyfile(replay_host, run_root / "replay.json")
        replay = SANDBOX_WORK + "/replay.json"
    config = {
        "baseline": SANDBOX_WORK + "/bin/baseline", "candidate": SANDBOX_WORK + "/bin/candidate",
        "host_baseline": str(baseline), "host_candidate": str(candidate),
        "baseline_sha256": base_sha, "candidate_sha256": cand_sha,
        "seeds": seeds, "start_seed": args.start_seed, "jobs": args.jobs, "render": not args.no_render,
        "budget": budget, "minimize_budget": args.minimize_budget, "minimize_max": args.minimize_max,
        "deadline": args.deadline, "replay": replay, "keep_work": args.keep_work, "save_all": args.save_all,
        "host_root": str(run_root),
    }
    (run_root / "config.json").write_text(json.dumps(config, indent=1) + "\n")
    print("run root: %s" % run_root, flush=True)
    print("baseline %s sha256=%s\ncandidate %s sha256=%s" % (baseline, base_sha, candidate, cand_sha), flush=True)
    bwrap = sandbox_command(run_root, sandbox_env())
    bwrap += ["--chdir", SANDBOX_WORK, "/usr/bin/python3", str(SCRIPT), "--inner", SANDBOX_WORK + "/config.json"]
    try:
        status = subprocess.run(bwrap, timeout=args.deadline + 10).returncode
    except subprocess.TimeoutExpired:
        print("ERROR run exceeded deadline %.0fs; sandbox killed" % args.deadline, file=sys.stderr)
        return 2, "deadline"
    os.chmod(run_root / "bin" / "baseline", 0o755)
    os.chmod(run_root / "bin" / "candidate", 0o755)
    has_artifacts = (run_root / "failures").exists() or (run_root / "errors").exists()
    if status == 0 and not has_artifacts and not args.keep_work:
        shutil.rmtree(run_root / "bin", ignore_errors=True)
    print("log: %s" % (run_root / "run.log"), flush=True)
    if has_artifacts:
        print("artifacts: %s" % run_root, flush=True)
    if not (run_root / "summary.json").is_file():
        return 2, "sandbox-failed"
    summary = json.loads((run_root / "summary.json").read_text())
    return status, "cases=%d match=%d render-flaky=%d" % (
        summary["cases"], summary["match"], len(summary["render_flaky"]))


def main():
    parser = DiffParser("terminal-diff", description=__doc__.splitlines()[0])
    parser.add_argument("--seeds", type=int, help="number of seeds (default profile: 400, quick: 150)")
    parser.add_argument("--start-seed", type=int, default=0)
    parser.add_argument("--jobs", type=int, default=32)
    parser.add_argument("--no-render", action="store_true", help="skip the attached client / rendered screen")
    parser.add_argument("--quick", action="store_true", help="quick profile (150 seeds, 60 s budget)")
    parser.add_argument("--budget", type=float, help="seconds after which no new case starts")
    parser.add_argument("--deadline", type=float, default=220.0,
                        help="hard wall limit for the sandboxed run (the host adds 10 s to kill it)")
    parser.add_argument("--minimize-budget", type=float, default=30.0)
    parser.add_argument("--minimize-max", type=int, default=2, help="how many mismatches to minimize")
    parser.add_argument("--replay", help="run one case.json instead of generated seeds")
    parser.add_argument("--keep-work", action="store_true", help="keep per-case work dirs (debug)")
    parser.add_argument("--save-all", action="store_true", help="write outputs of matching cases too (cases/)")
    return run_cli(parser, host_main, inner_main)


if __name__ == "__main__":
    sys.exit(main())
