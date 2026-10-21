#!/usr/bin/env python3
"""Exercise identify descriptor cleanup through the real private IPC socket."""

import argparse
import array
import hashlib
import importlib.util
import json
import os
import re
import socket
import struct
import time
import traceback
from collections import Counter
from pathlib import Path
from typing import ClassVar

HARNESS_PATH = Path(__file__).with_name("check-control-disconnect.py")
HARNESS_SPEC = importlib.util.spec_from_file_location("identify_lifecycle_harness", HARNESS_PATH)
if HARNESS_SPEC is None or HARNESS_SPEC.loader is None:
    raise RuntimeError(f"cannot load control harness: {HARNESS_PATH}")
HARNESS = importlib.util.module_from_spec(HARNESS_SPEC)
HARNESS_SPEC.loader.exec_module(HARNESS)

SESSION = b"identify-lifecycle"
RUN_LIMIT_SECONDS = 35.0
PROTOCOL_SOURCE = Path("crates/soma-tmux-ipc/src/message_type.rs")
CODEC_SOURCE = Path("crates/soma-tmux-ipc/src/frame.rs")
HEADER = struct.Struct("=IIII")

HARNESS.SESSION = SESSION
HARNESS.RUN_LIMIT_SECONDS = RUN_LIMIT_SECONDS


class Protocol:
    REQUIRED_MESSAGES: ClassVar[set[str]] = {
        "MSG_IDENTIFY_FLAGS",
        "MSG_IDENTIFY_TERM",
        "MSG_IDENTIFY_STDIN",
        "MSG_IDENTIFY_DONE",
        "MSG_IDENTIFY_STDOUT",
    }

    def __init__(self):
        proc_source = PROTOCOL_SOURCE.read_text(encoding="utf-8")
        codec_source = CODEC_SOURCE.read_text(encoding="utf-8")

        versions = re.findall(r"pub const PROTOCOL_VERSION:[^=]+?=\s*(\d+)\s+as", proc_source)
        if len(versions) != 1:
            raise HARNESS.CheckFailure(f"expected one protocol version in {PROTOCOL_SOURCE}")
        self.version = int(versions[0])

        constants = dict(
            re.findall(r"pub const (MSG_IDENTIFY_[A-Z]+): Self = Self\((\d+)\);", proc_source)
        )
        missing = self.REQUIRED_MESSAGES - constants.keys()
        if missing:
            raise HARNESS.CheckFailure(f"missing identify constants in protocol source: {sorted(missing)}")
        self.messages = {name: int(value) for name, value in constants.items()}

        marks = re.findall(
            r"pub(?:\(crate\))? const IMSG_FD_MARK:[^=]+?=\s*(0x[0-9a-fA-F]+)",
            codec_source,
        )
        if len(marks) != 1:
            raise HARNESS.CheckFailure(f"expected one FD mark in {CODEC_SOURCE}")
        self.fd_mark = int(marks[0], 16)

        header_contract = re.compile(
            r"pub(?:\(crate\))? const WIRE_HEADER_LEN: usize = 4 \* size_of::<u32>\(\);"
        )
        if len(header_contract.findall(codec_source)) != 1 or HEADER.size != 16:
            raise HARNESS.CheckFailure("Python wire header does not match crates/soma-tmux-ipc/src/frame.rs")

        self.sources = {
            str(path): hashlib.sha256(path.read_bytes()).hexdigest()
            for path in (PROTOCOL_SOURCE, CODEC_SOURCE)
        }


class DescriptorProbe:
    def __init__(self, check, label, retain_sender=False):
        self.check = check
        self.label = label
        self.sender, self.observer = socket.socketpair(
            socket.AF_UNIX, socket.SOCK_STREAM | socket.SOCK_CLOEXEC
        )
        self.observer.setblocking(False)
        self.target = os.readlink(f"/proc/self/fd/{self.sender.fileno()}")
        self.retain_sender = retain_sender
        check.owned_sockets.extend((self.sender, self.observer))

    def hand_over(self, peer, message_type):
        self.check.send_frame(peer, message_type, descriptor=self.sender.fileno())
        if not self.retain_sender:
            self.sender.close()
        self.check.wait_server_target(self.label, self.target, present=True)

    def wait_closed(self):
        self.check.wait_server_target(self.label, self.target, present=False)
        self.check.wait_socket_eof(f"{self.label}-peer-eof", self.observer)


class IdentifyLifecycleCheck(HARNESS.ControlDisconnectCheck):
    def __init__(self, binary, socket_path, evidence, negative_control):
        super().__init__(binary, socket_path, evidence)
        self.deadline = self.started + RUN_LIMIT_SECONDS
        self.protocol = Protocol()
        self.negative_control = negative_control
        self.owned_sockets = []
        self.baseline_fds = None
        self.scenarios = []
        self.fd_observations = []

    @staticmethod
    def process_fd_snapshot(pid):
        targets = []
        for descriptor in Path(f"/proc/{pid}/fd").iterdir():
            try:
                targets.append(os.readlink(descriptor))
            except FileNotFoundError:
                continue
        return Counter(targets)

    def wait_stable_baseline(self):
        previous = None
        stable = 0

        def observe():
            nonlocal previous, stable
            current = self.process_fd_snapshot(self.server_pid)
            stable = stable + 1 if current == previous else 1
            previous = current
            return stable >= 3, current

        baseline = self.wait_for("stable-server-fd-baseline", observe)
        self.trace("fd-baseline", count=sum(baseline.values()), targets=dict(baseline))
        return baseline

    def wait_server_baseline(self, label):
        observed = self.wait_for(
            f"{label}-server-fd-baseline",
            lambda: (
                (snapshot := self.process_fd_snapshot(self.server_pid)) == self.baseline_fds,
                snapshot,
            ),
        )
        self.assert_equal(f"{label}-owned-client-fds-released", observed, self.baseline_fds)

    def wait_server_target(self, label, target, present):
        expected = 1 if present else 0
        count = self.wait_for(
            f"{label}-server-target-{'present' if present else 'absent'}",
            lambda: (
                (actual := self.process_fd_snapshot(self.server_pid)[target]) == expected,
                actual,
            ),
        )
        self.fd_observations.append({"label": label, "target": target, "count": count})
        self.assert_equal(f"{label}-server-target-count-{expected}", count, expected)

    def wait_socket_eof(self, label, peer):
        stop = min(self.deadline, time.monotonic() + HARNESS.POLL_TIMEOUT_SECONDS)
        received = bytearray()
        while time.monotonic() < stop:
            try:
                chunk = peer.recv(4096)
            except BlockingIOError:
                time.sleep(0.02)
                continue
            if chunk:
                received.extend(chunk)
                continue
            self.assert_equal(f"{label}-no-unexpected-reply", bytes(received), b"")
            self.trace("peer-eof", label=label)
            return
        self.fail(f"{label}: descriptor or IPC peer remained owned after cleanup")

    def connect_peer(self, label):
        peer = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM | socket.SOCK_CLOEXEC)
        peer.settimeout(self.remaining_timeout())
        peer.connect(self.socket)
        peer.setblocking(False)
        self.owned_sockets.append(peer)
        self.trace("peer-connected", label=label)
        self.send_frame(peer, self.protocol.messages["MSG_IDENTIFY_FLAGS"], struct.pack("=i", 0))
        return peer

    def send_frame(self, peer, message_type, payload=b"", descriptor=None, encoded_len=None):
        frame_len = HEADER.size + len(payload) if encoded_len is None else encoded_len
        if descriptor is not None:
            frame_len |= self.protocol.fd_mark
        frame = HEADER.pack(message_type, frame_len, self.protocol.version, os.getpid()) + payload
        ancillary = []
        if descriptor is not None:
            ancillary.append(
                (socket.SOL_SOCKET, socket.SCM_RIGHTS, array.array("i", [descriptor]))
            )
        try:
            sent = peer.sendmsg([frame], ancillary)
            if sent < len(frame):
                peer.sendall(frame[sent:])
        except (BrokenPipeError, ConnectionResetError) as error:
            self.fail(f"server closed while sending identify frame {message_type}: {error}")
        self.assert_equal(f"wire-frame-{message_type}-sent", sent > 0, True)
        self.trace(
            "wire-frame",
            message_type=message_type,
            payload_bytes=len(payload),
            descriptor=descriptor is not None,
            encoded_len=frame_len,
        )

    def close_peer(self, label, peer):
        peer.close()
        self.trace("peer-closed", label=label, cause="local-eof")

    def assert_server_alive(self, label):
        self.assert_equal(
            f"{label}-server-process-alive", Path(f"/proc/{self.server_pid}").exists(), True
        )

    def exercise_eof(self, label, order):
        peer = self.connect_peer(label)
        probes = []
        for stream_name in order:
            probe = DescriptorProbe(self, f"{label}-{stream_name}")
            message = self.protocol.messages[f"MSG_IDENTIFY_{stream_name.upper()}"]
            probe.hand_over(peer, message)
            probes.append(probe)
        self.close_peer(label, peer)
        for probe in probes:
            probe.wait_closed()
        self.wait_server_baseline(label)
        self.assert_server_alive(label)
        self.scenarios.append(label)

    def exercise_malformed(self, label, order, malformed_wire=False):
        peer = self.connect_peer(label)
        probes = []
        for stream_name in order:
            probe = DescriptorProbe(self, f"{label}-{stream_name}")
            message = self.protocol.messages[f"MSG_IDENTIFY_{stream_name.upper()}"]
            probe.hand_over(peer, message)
            probes.append(probe)
        if malformed_wire:
            self.send_frame(
                peer,
                self.protocol.messages["MSG_IDENTIFY_TERM"],
                encoded_len=HEADER.size - 1,
            )
        else:
            self.send_frame(peer, self.protocol.messages["MSG_IDENTIFY_TERM"], b"missing-nul")
        self.wait_socket_eof(f"{label}-ipc-eof", peer)
        peer.close()
        for probe in probes:
            probe.wait_closed()
        self.wait_server_baseline(label)
        self.assert_server_alive(label)
        self.scenarios.append(label)

    def exercise_duplicate(self):
        label = "duplicate-stdin"
        peer = self.connect_peer(label)
        first = DescriptorProbe(self, f"{label}-first")
        first.hand_over(peer, self.protocol.messages["MSG_IDENTIFY_STDIN"])
        second = DescriptorProbe(self, f"{label}-second")
        second.hand_over(peer, self.protocol.messages["MSG_IDENTIFY_STDIN"])
        first.wait_closed()
        self.wait_server_target(second.label, second.target, present=True)
        self.close_peer(label, peer)
        second.wait_closed()
        self.wait_server_baseline(label)
        self.assert_server_alive(label)
        self.scenarios.append(label)

    def exercise_missing(self):
        label = "missing-stdin-clears-owned"
        peer = self.connect_peer(label)
        probe = DescriptorProbe(self, label)
        probe.hand_over(peer, self.protocol.messages["MSG_IDENTIFY_STDIN"])
        self.send_frame(peer, self.protocol.messages["MSG_IDENTIFY_STDIN"])
        probe.wait_closed()
        self.close_peer(label, peer)
        self.wait_server_baseline(label)
        self.assert_server_alive(label)
        self.scenarios.append(label)

    def run_negative_control(self):
        label = "negative-control-retained-owned-fd"
        peer = self.connect_peer(label)
        probe = DescriptorProbe(self, label, retain_sender=True)
        probe.hand_over(peer, self.protocol.messages["MSG_IDENTIFY_STDIN"])
        self.close_peer(label, peer)
        self.wait_server_target(label, probe.target, present=False)
        self.wait_server_baseline(label)
        probe.wait_closed()

    def run(self):
        self.server_owned = True
        self.run_tmux(
            "new-session",
            b"new-session",
            b"-d",
            b"-s",
            SESSION,
            b"-x",
            b"80",
            b"-y",
            b"24",
            b"/bin/sh",
            allow_start=True,
        )
        before = self.query_identity("before-identify-cases")
        self.server_pid = before["server_pid"]
        self.pane_pid = before["pane_pid"]
        self.baseline_fds = self.wait_stable_baseline()

        if self.negative_control:
            self.run_negative_control()
            self.fail("retained-owned-FD negative control unexpectedly passed")

        self.exercise_eof("eof-zero-fd", ())
        self.exercise_eof("eof-one-fd", ("stdin",))
        self.exercise_eof("eof-two-fd-stdin-stdout", ("stdin", "stdout"))
        self.exercise_eof("eof-two-fd-stdout-stdin", ("stdout", "stdin"))
        self.exercise_malformed("malformed-zero-fd-wire", (), malformed_wire=True)
        self.exercise_malformed("malformed-one-fd-identify", ("stdin",))
        self.exercise_malformed("malformed-two-fd-identify", ("stdin", "stdout"))
        self.exercise_duplicate()
        self.exercise_missing()

        after = self.query_identity("after-identify-cases")
        self.assert_equal("server-session-pane-identity-preserved", after, before)
        self.wait_server_baseline("final-liveness-client")
        self.trace("run-complete", scenarios=self.scenarios)

    def cleanup(self):
        sockets_ok = True
        for owned_socket in reversed(self.owned_sockets):
            try:
                owned_socket.close()
            except OSError as error:
                self.trace("cleanup-error", role="owned-socket", error=repr(error))
                sockets_ok = False
        self.owned_sockets.clear()
        return sockets_ok and super().cleanup()

    def report(self, outcome, error, cleanup_ok):
        return {
            "outcome": outcome,
            "first_failure": self.first_failure,
            "error": error,
            "cleanup_ok": cleanup_ok,
            "duration_seconds": round(time.monotonic() - self.started, 6),
            "negative_control": self.negative_control,
            "protocol": {
                "version": self.protocol.version,
                "messages": self.protocol.messages,
                "fd_mark": self.protocol.fd_mark,
                "source_sha256": self.protocol.sources,
            },
            "server_pid": self.server_pid,
            "baseline_fd_count": (
                sum(self.baseline_fds.values()) if self.baseline_fds is not None else None
            ),
            "scenarios": self.scenarios,
            "fd_observations": self.fd_observations,
            "assertions": self.assertions,
            "identities": self.identities,
            "coverage": [
                "actual frozen Soma binary in a private bwrap server",
                "raw private IPC peers using protocol constants parsed from product source",
                "real SCM_RIGHTS descriptors observed in the server through /proc/<pid>/fd",
                "zero, one, and two identify descriptors followed by real peer EOF",
                "codec-level malformed length and application-level malformed identify payload",
                "stdin/stdout and stdout/stdin normal arrival orders",
                "duplicate descriptor replacement and missing descriptor clearing",
                "exact server FD baseline recovery plus unchanged server/session/window/pane identity",
            ],
            "limits": [
                "Linux x86_64 native-endian private protocol only; this is not a public IPC contract",
                "client object release is observed through accepted-peer and descriptor FD baseline recovery, not heap instrumentation",
                "identify DONE handoff to TTY/control owners is outside this pre-identification cleanup regression",
                "stderr has no identify SCM_RIGHTS message in the fixed protocol and is not synthesized",
                "the retained-FD negative control is test-fixture-only and intentionally exits nonzero",
            ],
        }


def parse_args():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True, type=Path)
    parser.add_argument("--socket", required=True, type=Path)
    parser.add_argument("--evidence", required=True, type=Path)
    parser.add_argument(
        "--negative-control", choices=("retained-owned-fd",), default=None
    )
    return parser.parse_args()


def main():
    args = parse_args()
    paths = (args.binary, args.socket, args.evidence)
    if not all(path.is_absolute() for path in paths):
        raise SystemExit("--binary, --socket, and --evidence must be absolute")
    if os.path.lexists(args.socket):
        raise SystemExit(f"refusing existing socket: {args.socket}")
    args.evidence.mkdir(parents=True, exist_ok=True)

    check = IdentifyLifecycleCheck(
        args.binary, args.socket, args.evidence, args.negative_control
    )
    outcome = "failed"
    error = None
    try:
        check.trace(
            "start",
            binary=str(args.binary),
            socket=str(args.socket),
            negative_control=args.negative_control,
        )
        check.run()
        outcome = "passed"
    except Exception as caught:  # noqa: BLE001 - preserve the first runtime failure.
        error = f"{type(caught).__name__}: {caught}"
        if check.first_failure is None:
            check.first_failure = error
        (args.evidence / "error.log").write_text(traceback.format_exc(), encoding="utf-8")
    finally:
        cleanup_ok = check.cleanup()
        if not cleanup_ok:
            outcome = "failed"
            if error is None:
                error = "owned process, FD, or private socket cleanup failed"
                check.first_failure = error
        (args.evidence / "result.json").write_text(
            json.dumps(check.report(outcome, error, cleanup_ok), indent=2, sort_keys=True) + "\n",
            encoding="utf-8",
        )

    if outcome != "passed":
        print(error, file=os.sys.stderr)
        return 1
    print(f"PASS: identify lifecycle evidence written to {args.evidence}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
