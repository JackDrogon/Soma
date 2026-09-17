#!/usr/bin/env python3
"""Exercise tmux's public terminfo surface through isolated real PTYs."""

import argparse
import base64
import errno
import fcntl
import hashlib
import json
import os
import re
import select
import shutil
import signal
import struct
import subprocess
import termios
import time
import traceback
import zlib
from pathlib import Path

RUN_TIMEOUT = 85
COMMAND_TIMEOUT = 3.0
PTY_TIMEOUT = 5.0
OUTPUT_LIMIT = 256 * 1024
CASE_NAMES = ("existing", "inline", "nonutf8", "secure-env")


class Failure(RuntimeError):
    pass


def utc_now():
    return time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())


class PtyProcess:
    def __init__(self, check, label, argv, environment):
        self.check = check
        self.label = label
        self.master, slave = os.openpty()
        attributes = termios.tcgetattr(slave)
        attributes[1] &= ~termios.ONLCR
        termios.tcsetattr(slave, termios.TCSANOW, attributes)
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 80, 0, 0))

        def own_terminal():
            os.setsid()
            fcntl.ioctl(0, termios.TIOCSCTTY, 0)

        self.process = subprocess.Popen(
            argv,
            stdin=slave,
            stdout=slave,
            stderr=slave,
            env=environment,
            close_fds=True,
            preexec_fn=own_terminal,  # noqa: PLW1509 - helper is single-threaded.
        )
        os.close(slave)
        os.set_blocking(self.master, False)
        self.output = bytearray()
        check.trace("pty-start", label=label, pid=self.process.pid, argv=argv)

    def drain(self):
        while True:
            try:
                chunk = os.read(self.master, 65536)
            except BlockingIOError:
                return
            except OSError as error:
                if error.errno == errno.EIO:
                    return
                raise
            if not chunk:
                return
            self.output.extend(chunk)
            if len(self.output) > OUTPUT_LIMIT:
                raise Failure(f"{self.label} PTY output exceeded {OUTPUT_LIMIT} bytes")

    def wait(self, timeout=PTY_TIMEOUT):
        stop = min(self.check.deadline, time.monotonic() + timeout)
        while self.process.poll() is None and time.monotonic() < stop:
            readable, _, _ = select.select([self.master], [], [], 0.05)
            if readable:
                self.drain()
        if self.process.poll() is None:
            raise Failure(f"{self.label} did not exit within {timeout}s")
        self.drain()
        self.check.save_bytes(f"pty-{self.label}.raw", self.output)
        self.check.trace(
            "pty-exit",
            label=self.label,
            pid=self.process.pid,
            status=self.process.returncode,
            bytes=len(self.output),
        )
        return self.process.returncode, bytes(self.output)

    def write(self, data):
        if os.write(self.master, data) != len(data):
            raise Failure(f"short PTY write for {self.label}")

    def close(self):
        if self.process.poll() is None:
            os.killpg(self.process.pid, signal.SIGTERM)
            try:
                self.process.wait(timeout=0.5)
            except subprocess.TimeoutExpired:
                os.killpg(self.process.pid, signal.SIGKILL)
                self.process.wait(timeout=0.5)
        self.drain()
        self.check.save_bytes(f"pty-{self.label}.raw", self.output)
        if self.master != -1:
            os.close(self.master)
            self.master = -1


class Check:
    def __init__(self, args):
        self.binary = str(args.binary)
        self.socket = str(args.socket)
        self.evidence = args.evidence
        self.fixture = args.fixture
        self.quickdump = args.quickdump
        self.secure_env_shim = args.secure_env_shim
        self.work = args.work
        self.started = time.monotonic()
        self.deadline = self.started + RUN_TIMEOUT
        self.facts = []
        self.commands = 0
        self.ptys = []
        self.server_owned = False

    def save_bytes(self, name, data):
        (self.evidence / name).write_bytes(bytes(data))

    def trace(self, stage, **details):
        record = {
            "timestamp": utc_now(),
            "elapsed_seconds": round(time.monotonic() - self.started, 6),
            "stage": stage,
            **details,
        }
        with (self.evidence / "trace.jsonl").open("a", encoding="utf-8") as output:
            output.write(json.dumps(record, sort_keys=True) + "\n")

    def fact(self, name, passed, **details):
        record = {"name": name, "passed": bool(passed), **details}
        self.facts.append(record)
        self.trace("fact", **record)
        if not passed:
            raise Failure(f"failed fact {name}: {details}")

    def tmux_argv(self, *args):
        return [self.binary, "-S", self.socket, "-f", "/dev/null", *args]

    def run(self, label, *args, check=True, timeout=COMMAND_TIMEOUT):
        if time.monotonic() >= self.deadline:
            raise Failure("overall deadline reached before command")
        self.commands += 1
        argv = self.tmux_argv(*args)
        completed = subprocess.run(
            argv,
            stdin=subprocess.DEVNULL,
            capture_output=True,
            timeout=min(timeout, self.deadline - time.monotonic()),
            check=False,
        )
        prefix = f"command-{self.commands:03d}-{label}"
        self.save_bytes(prefix + ".stdout", completed.stdout)
        self.save_bytes(prefix + ".stderr", completed.stderr)
        self.trace(
            "command",
            label=label,
            argv=argv,
            status=completed.returncode,
            stdout=prefix + ".stdout",
            stderr=prefix + ".stderr",
        )
        if check and completed.returncode != 0:
            raise Failure(f"{label} exited {completed.returncode}")
        return completed

    def environment(self, term, **changes):
        environment = os.environ.copy()
        environment["TERM"] = term
        for key, value in changes.items():
            if value is None:
                environment.pop(key, None)
            else:
                environment[key] = str(value)
        return environment

    def spawn(self, label, term, **environment):
        client = PtyProcess(
            self,
            label,
            self.tmux_argv("attach-session", "-t", "=terminfo:"),
            self.environment(term, **environment),
        )
        self.ptys.append(client)
        return client

    def wait_client(self, client):
        stop = min(self.deadline, time.monotonic() + PTY_TIMEOUT)
        last = b""
        while time.monotonic() < stop:
            client.drain()
            if client.process.poll() is not None:
                status, output = client.wait(timeout=0)
                raise Failure(
                    f"client {client.label} exited {status} before attach: {output!r}"
                )
            result = self.run(
                "list-clients",
                "list-clients",
                "-F",
                "#{client_pid}\t#{client_name}\t#{client_termname}\t"
                "#{client_termfeatures}\t#{I/f:RGB}\t#{I/c:RGB}\t#{I/c:cup}\t"
                "#{I/c:clear}\t#{I/e:LD_PRELOAD}\t#{I/e:SOMA_AT_SECURE_SHIM}",
            )
            last = result.stdout
            for line in result.stdout.decode("utf-8", "surrogateescape").splitlines():
                fields = line.split("\t")
                if fields[0] == str(client.process.pid):
                    self.trace("client-ready", label=client.label, fields=fields)
                    return fields
            time.sleep(0.05)
        raise Failure(f"client {client.label} did not attach; last list: {last!r}")

    def detach(self, client):
        client.write(b"\x02d")
        status, output = client.wait()
        self.fact(client.label + "-detach-status", status == 0, status=status)
        return output

    def start_server(self):
        self.server_owned = True
        self.run(
            "new-session",
            "new-session",
            "-d",
            "-s",
            "terminfo",
            "-x",
            "80",
            "-y",
            "24",
            "sleep 60",
        )
        self.run("status-off", "set-option", "-t", "=terminfo:", "status", "off")

    def stop_server(self):
        if not self.server_owned:
            return
        self.run("kill-server", "kill-server", timeout=2.0)
        self.server_owned = False
        stop = time.monotonic() + 1.0
        while os.path.lexists(self.socket) and time.monotonic() < stop:
            time.sleep(0.02)
        removed_stale_socket = os.path.lexists(self.socket)
        if removed_stale_socket:
            os.unlink(self.socket)
        self.fact(
            "private-socket-cleaned",
            not os.path.lexists(self.socket),
            removed_stale_socket=removed_stale_socket,
        )

    def cleanup(self):
        errors = []
        for client in self.ptys:
            try:
                client.close()
            except Exception as error:  # noqa: BLE001 - clean every owned process.
                errors.append(f"{client.label}: {error}")
        if self.server_owned:
            try:
                self.run("cleanup-kill-server", "kill-server", check=False, timeout=1.0)
                self.server_owned = False
            except Exception as error:  # noqa: BLE001 - preserve cleanup evidence.
                errors.append(f"server: {error}")
        self.trace("cleanup", errors=errors, socket_exists=os.path.lexists(self.socket))
        return errors


def restore_fixture(check):
    root = check.work / "fixture"
    root.mkdir()
    receipts = []
    for number, line in enumerate(check.fixture.read_text(encoding="ascii").splitlines(), 1):
        if not line or line.startswith("#"):
            continue
        kind, relative_text, payload = line.split("\t")
        relative = Path(relative_text)
        if relative.is_absolute() or ".." in relative.parts:
            raise Failure(f"unsafe fixture path at line {number}: {relative}")
        path = root / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        if kind == "zlib":
            data = zlib.decompress(bytes.fromhex(payload))
            path.write_bytes(data)
            receipts.append(
                {
                    "kind": kind,
                    "path": relative_text,
                    "bytes": len(data),
                    "sha256": hashlib.sha256(data).hexdigest(),
                }
            )
        elif kind == "link":
            if os.path.isabs(payload):
                raise Failure(f"absolute fixture link at line {number}")
            path.symlink_to(payload)
            if not path.resolve().is_relative_to(root.resolve()):
                raise Failure(f"fixture link escapes root at line {number}")
            receipts.append({"kind": kind, "path": relative_text, "target": payload})
        else:
            raise Failure(f"unknown fixture record {kind!r} at line {number}")
    (check.evidence / "fixture-receipt.json").write_text(
        json.dumps(receipts, indent=2, sort_keys=True) + "\n", encoding="utf-8"
    )
    check.fact(
        "precompiled-fixture-restored",
        len(receipts) == 8,
        records=len(receipts),
        source=str(check.fixture),
    )
    return root


def copy_entry(source_root, destination_root, requested_name, entry_name):
    directory = destination_root / "s"
    directory.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(source_root / "s" / entry_name, directory / requested_name)


def read_entry(fixture, entry_name="soma-ti-a"):
    return (fixture / "s" / entry_name).read_bytes()


def standard_entry_bytes(data):
    if len(data) < 12:
        raise Failure("compiled terminfo entry is shorter than its header")
    magic, names_size, boolean_count, number_count, string_count, table_size = (
        struct.unpack_from("<6H", data)
    )
    if magic not in (0x011A, 0x021E):
        raise Failure(f"unexpected compiled terminfo magic: {magic:#06x}")
    number_width = 2 if magic == 0x011A else 4
    end = 12 + names_size + boolean_count
    end += end % 2
    end += number_count * number_width + string_count * 2 + table_size
    if end > len(data):
        raise Failure(f"compiled terminfo standard section ends past input: {end}")
    return data[:end]


def read_quickdump(path):
    payload = "".join(
        line.strip()
        for line in path.read_text(encoding="ascii").splitlines()
        if line.strip() and not line.startswith("#")
    )
    if not payload.startswith("b64:"):
        raise Failure(f"native quickdump is not b64 transport: {path}")
    return payload


def prepare_databases(check, fixture):
    explicit = check.work / "db-explicit"
    home = check.work / "home"
    home_db = home / ".terminfo"
    dirs = check.work / "db-dirs"
    for requested in ("soma-explicit-priority", "soma-home-priority"):
        copy_entry(fixture, explicit, requested, "soma-ti-a")
        copy_entry(fixture, home_db, requested, "soma-ti-home")
        copy_entry(fixture, dirs, requested, "soma-ti-dirs")
    copy_entry(fixture, dirs, "soma-dirs-only", "soma-ti-dirs")

    external = check.work / "db-external"
    payload = external / "payload"
    shutil.copytree(fixture, payload, symlinks=True)
    for alias, target in (
        ("soma-ti-a-alias", "soma-ti-a"),
        ("soma-ti-b-alias", "soma-ti-b"),
    ):
        (payload / "s" / alias).unlink()
        shutil.copyfile(payload / "s" / target, payload / "s" / alias)
    (external / "s").symlink_to("payload/s")
    (external / "73").symlink_to("payload/s")
    check.fact(
        "external-database-uses-symlinked-name-and-hex-directories",
        (external / "s").is_symlink() and (external / "73").is_symlink(),
        name_target=os.readlink(external / "s"),
        hex_target=os.readlink(external / "73"),
    )
    return explicit, home, dirs, external


def assert_marker(check, label, output, marker):
    check.fact(
        label,
        marker in output,
        expected_hex=marker.hex(),
        transcript=label.replace("-selected", "") + ".raw",
    )


def assert_fixture_capabilities(check, label, fields, output, marker):
    check.fact(
        label + "-capability-values",
        fields[4:8] == ["0", "0", "1", "1"],
        feature_rgb=fields[4],
        capability_rgb=fields[5],
        capability_cup=fields[6],
        capability_clear=fields[7],
    )
    assert_marker(check, label + "-selected", output, marker)
    cursor = re.search(rb"\x1b\[[0-9]+;[0-9]+H", output)
    check.fact(
        label + "-raw-cursor-capability-emitted",
        cursor is not None,
        emitted_hex=cursor.group(0).hex() if cursor else None,
        source=r"cup=\E[%i%p1%d;%p2%dH",
    )


def exercise_lookup(check, databases):
    explicit, home, dirs, external = databases
    check.start_server()

    cases = (
        (
            "explicit",
            "soma-explicit-priority",
            b"\x1b[?9001h",
            {"HOME": home, "TERMINFO": explicit, "TERMINFO_DIRS": dirs},
        ),
        (
            "home",
            "soma-home-priority",
            b"\x1b[?9011h",
            {"HOME": home, "TERMINFO": None, "TERMINFO_DIRS": dirs},
        ),
        (
            "dirs",
            "soma-dirs-only",
            b"\x1b[?9012h",
            {"HOME": home, "TERMINFO": None, "TERMINFO_DIRS": dirs},
        ),
    )
    for label, term, marker, environment in cases:
        client = check.spawn("precedence-" + label, term, **environment)
        fields = check.wait_client(client)
        check.fact(label + "-client-termname", fields[2] == term, observed=fields[2])
        output = check.detach(client)
        assert_marker(check, label + "-selected", output, marker)

    alias = check.spawn(
        "external-alias",
        "soma-ti-a-alias",
        HOME=home,
        TERMINFO=external,
        TERMINFO_DIRS=None,
    )
    alias_fields = check.wait_client(alias)
    alias_output = check.detach(alias)
    check.fact(
        "external-alias-resolved-through-symlinked-database-directory",
        alias_fields[2] == "soma-ti-a-alias" and b"\x1b[?9001h" in alias_output,
        fields=alias_fields,
    )

    first = check.spawn("simultaneous-a", "soma-ti-a", TERMINFO=external)
    second = check.spawn("simultaneous-b", "soma-ti-b", TERMINFO=external)
    first_fields = check.wait_client(first)
    second_fields = check.wait_client(second)
    check.fact(
        "simultaneous-clients-have-client-specific-capabilities",
        first_fields[2] == "soma-ti-a"
        and second_fields[2] == "soma-ti-b"
        and first_fields[5] == "1"
        and second_fields[5] == "0",
        client_a=first_fields,
        client_b=second_fields,
    )
    first.drain()
    second.drain()
    first_output = check.detach(first)
    second_output = check.detach(second)
    check.fact(
        "simultaneous-clients-emitted-distinct-clear-capabilities",
        b"\x1b[?9001h" in first_output
        and b"\x1b[?9002h" in second_output
        and b"\x1b[?9002h" not in first_output
        and b"\x1b[?9001h" not in second_output,
    )
    cursor = re.search(rb"\x1b\[[0-9]+;[0-9]+H", first_output)
    check.fact(
        "parameterized-cursor-capability-emitted",
        cursor is not None,
        emitted_hex=cursor.group(0).hex() if cursor else None,
        source=r"cup=\E[%i%p1%d;%p2%dH",
    )
    check.stop_server()


def exercise_inline_quickdump(check, fixture):
    source = read_entry(fixture)
    standard = standard_entry_bytes(source)
    transport = "b64:" + base64.urlsafe_b64encode(standard).decode("ascii")
    native_quickdump = read_quickdump(check.quickdump)
    check.save_bytes("inline-quickdump.txt", (transport + "\n").encode("ascii"))
    check.fact(
        "inline-urlsafe-transport-matches-native-quickdump",
        transport == native_quickdump,
        generated_sha256=hashlib.sha256(transport.encode("ascii")).hexdigest(),
        native_sha256=hashlib.sha256(native_quickdump.encode("ascii")).hexdigest(),
        standard_bytes=len(standard),
        source_bytes=len(source),
    )
    check.fact(
        "inline-transport-uses-native-urlsafe-alphabet",
        "_" in transport and "+" not in transport and "/" not in transport,
        contains_dash="-" in transport,
        contains_underscore="_" in transport,
    )

    check.start_server()
    client = check.spawn(
        "inline-quickdump",
        "soma-ti-a",
        TERMINFO=transport,
        TERMINFO_DIRS=None,
    )
    fields = check.wait_client(client)
    check.fact(
        "inline-quickdump-original-name-matched",
        fields[2] == "soma-ti-a",
        observed=fields[2],
    )
    output = check.detach(client)
    assert_fixture_capabilities(
        check,
        "inline-quickdump",
        fields,
        output,
        b"\x1b[?9001h",
    )
    check.stop_server()


def mutate_non_utf8_names(check, fixture):
    source = read_entry(fixture)
    names_size = struct.unpack_from("<H", source, 2)[0]
    names_end = 12 + names_size
    names = source[12:names_end]
    if not names.endswith(b"\0"):
        raise Failure("compiled terminfo names section is not NUL terminated")
    fields = names[:-1].split(b"|")
    expected = [b"soma-ti-a", b"soma-ti-a-alias"]
    if fields[:2] != expected:
        raise Failure(f"unexpected source names: {fields[:2]!r}")
    mutated_names = [b"soma-ti-\xff", b"soma-ti-\xfe-alias"]
    fields[:2] = mutated_names
    replacement = b"|".join(fields) + b"\0"
    if len(replacement) != len(names):
        raise Failure("non-UTF-8 names mutation changed section length")
    mutated = source[:12] + replacement + source[names_end:]
    changed_offsets = [
        offset
        for offset, (before, after) in enumerate(zip(source, mutated, strict=True))
        if before != after
    ]
    check.save_bytes("terminfo-nonutf8.bin", mutated)
    check.fact(
        "nonutf8-mutation-is-equal-length-and-names-only",
        len(mutated) == len(source)
        and changed_offsets
        and all(12 <= offset < names_end for offset in changed_offsets)
        and mutated[names_end:] == source[names_end:],
        source_bytes=len(source),
        mutated_bytes=len(mutated),
        names_end=names_end,
        changed_offsets=changed_offsets,
        capability_tail_sha256=hashlib.sha256(source[names_end:]).hexdigest(),
    )
    return mutated, mutated_names


def exercise_non_utf8_names(check, fixture):
    entry, names = mutate_non_utf8_names(check, fixture)
    database = check.work / "db-nonutf8"
    directory = database / os.fsdecode(names[0][:1])
    directory.mkdir(parents=True)
    for name in names:
        (directory / os.fsdecode(name)).write_bytes(entry)

    check.start_server()
    cases = (
        ("directory-name", names[0], str(database)),
        ("inline-name", names[0], "hex:" + entry.hex()),
        ("inline-alias", names[1], "hex:" + entry.hex()),
    )
    for label, term_bytes, terminfo in cases:
        term = os.fsdecode(term_bytes)
        client = check.spawn("nonutf8-" + label, term, TERMINFO=terminfo)
        fields = check.wait_client(client)
        check.fact(
            "nonutf8-" + label + "-original-bytes-matched",
            os.fsencode(fields[2]) == term_bytes,
            expected_hex=term_bytes.hex(),
            observed_hex=os.fsencode(fields[2]).hex(),
        )
        output = check.detach(client)
        check.fact(
            "nonutf8-" + label + "-capabilities-unchanged",
            fields[5:8] == ["1", "1", "1"] and b"\x1b[?9001h" in output,
            capability_rgb=fields[5],
            capability_cup=fields[6],
            capability_clear=fields[7],
            marker_hex=b"\x1b[?9001h".hex(),
        )
    check.stop_server()

    source = read_entry(fixture)
    name = b"SomaBytes\0"
    if source.count(name) != 1:
        raise Failure("expected one unused extended capability name in fixture")
    offset = source.index(name) + len(name) - 2
    entry = source[:offset] + b"\xff" + source[offset + 1:]
    check.save_bytes("terminfo-nonutf8-extended.bin", entry)
    check.fact(
        "nonutf8-extended-mutation-is-one-name-byte",
        len(entry) == len(source)
        and entry[:offset] == source[:offset]
        and entry[offset + 1:] == source[offset + 1:]
        and offset >= len(standard_entry_bytes(source)),
        changed_offset=offset,
        original_name_hex=name.hex(),
    )
    (directory / "soma-ti-a").write_bytes(entry)
    check.start_server()
    for label, terminfo in (("directory", str(database)), ("inline", "hex:" + entry.hex())):
        client = check.spawn("nonutf8-extended-" + label, "soma-ti-a", TERMINFO=terminfo)
        fields = check.wait_client(client)
        output = check.detach(client)
        check.fact(
            "nonutf8-extended-" + label + "-other-capabilities-unchanged",
            fields[5:8] == ["1", "1", "1"] and b"\x1b[?9001h" in output,
            capability_rgb=fields[5],
            capability_cup=fields[6],
            capability_clear=fields[7],
        )
    check.stop_server()


def exercise_secure_environment(check, fixture):
    if check.secure_env_shim is None:
        raise Failure("secure-env case requires --secure-env-shim")
    explicit = check.work / "db-secure-env"
    copy_entry(fixture, explicit, "soma-secure-env", "soma-ti-a")

    check.start_server()
    client = check.spawn(
        "secure-env",
        "soma-secure-env",
        TERMINFO=explicit,
        TERMINFO_DIRS=None,
        LD_PRELOAD=check.secure_env_shim,
        SOMA_AT_SECURE_TRACE=check.evidence / "secure-env-shim.trace",
    )
    fields = check.wait_client(client)
    check.fact(
        "secure-env-shim-loaded-in-controlled-client",
        fields[8] == str(check.secure_env_shim) and fields[9] == "1",
        preload=fields[8],
        constructor_marker=fields[9],
    )
    check.trace(
        "secure-env-shim-observations",
        observations=(check.evidence / "secure-env-shim.trace")
        .read_text(encoding="ascii")
        .splitlines(),
    )
    output = check.detach(client)
    check.fact(
        "at-secure-does-not-disable-terminfo-environment",
        fields[2] == "soma-secure-env"
        and fields[5:8] == ["1", "1", "1"]
        and b"\x1b[?9001h" in output,
        fields=fields,
        marker_hex=b"\x1b[?9001h".hex(),
    )
    check.stop_server()


def exercise_features_and_overrides(check, external):
    check.start_server()
    check.run(
        "terminal-features",
        "set-option",
        "-g",
        "terminal-features",
        "*:RGB:sync",
    )
    check.run(
        "terminal-overrides-first",
        "set-option",
        "-g",
        "terminal-overrides",
        "*:clear=\\E[?9021h\\E[H\\E[2J",
    )
    check.run(
        "terminal-overrides-last",
        "set-option",
        "-ag",
        "terminal-overrides",
        ",*:clear=\\E[?9022h\\E[H\\E[2J,*:RGB@",
    )
    client = check.spawn("features-overrides", "soma-ti-b", TERMINFO=external)
    fields = check.wait_client(client)
    check.fact(
        "features-injected-before-overrides-delete-capability",
        "RGB" in fields[3].split(",") and fields[4] == "1" and fields[5] == "0",
        fields=fields,
    )
    check.run("force-redraw", "refresh-client", "-S", "-t", fields[1])
    time.sleep(0.1)
    client.drain()
    output = check.detach(client)
    check.fact(
        "last-terminal-override-wins",
        b"\x1b[?9022h" in output and b"\x1b[?9021h" not in output,
        transcript="pty-features-overrides.raw",
    )
    check.fact(
        "sync-feature-emits-parameterized-bytes",
        b"\x1b[?2026h" in output and b"\x1b[?2026l" in output,
        start_hex=b"\x1b[?2026h".hex(),
        end_hex=b"\x1b[?2026l".hex(),
    )
    check.stop_server()


def exercise_errors(check, external):
    check.start_server()
    cases = (
        (
            "missing",
            "soma-ti-does-not-exist",
            b"missing or unsuitable terminal: soma-ti-does-not-exist\n",
        ),
        (
            "unsuitable",
            "soma-ti-generic",
            b"missing or unsuitable terminal: soma-ti-generic\n",
        ),
        (
            "hardcopy",
            "soma-ti-hardcopy",
            b"can't use hardcopy terminal: soma-ti-hardcopy\n",
        ),
    )
    for label, term, expected in cases:
        client = check.spawn("error-" + label, term, TERMINFO=external)
        status, output = client.wait()
        check.fact(
            label + "-error-is-exact",
            status == 1 and output == expected,
            status=status,
            expected_hex=expected.hex(),
            observed_hex=output.hex(),
        )
    check.stop_server()


def parse_args():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True, type=Path)
    parser.add_argument("--socket", required=True, type=Path)
    parser.add_argument("--evidence", required=True, type=Path)
    parser.add_argument("--fixture", required=True, type=Path)
    parser.add_argument("--quickdump", required=True, type=Path)
    parser.add_argument("--secure-env-shim", type=Path)
    parser.add_argument("--work", required=True, type=Path)
    parser.add_argument(
        "--case",
        action="append",
        choices=CASE_NAMES,
        dest="cases",
        help="run only the selected case; repeat to select multiple",
    )
    return parser.parse_args()


def main():
    args = parse_args()
    for name in ("binary", "socket", "evidence", "fixture", "quickdump", "work"):
        if not getattr(args, name).is_absolute():
            raise SystemExit(f"--{name} must be absolute")
    if args.secure_env_shim is not None and not args.secure_env_shim.is_absolute():
        raise SystemExit("--secure-env-shim must be absolute")
    selected_cases = args.cases or list(CASE_NAMES)
    if "secure-env" in selected_cases and args.secure_env_shim is None:
        raise SystemExit("--secure-env-shim is required for the secure-env case")
    if os.path.lexists(args.socket):
        raise SystemExit(f"refusing existing socket: {args.socket}")
    if any(args.evidence.iterdir()):
        raise SystemExit(f"evidence directory must be empty: {args.evidence}")
    args.work.mkdir()

    check = Check(args)
    outcome = "failed"
    error = None
    cleanup_errors = []

    def alarm_handler(_signum, _frame):
        raise Failure(f"overall runtime exceeded {RUN_TIMEOUT}s")

    signal.signal(signal.SIGALRM, alarm_handler)
    signal.alarm(RUN_TIMEOUT)
    try:
        check.trace(
            "start",
            binary=str(args.binary),
            socket=str(args.socket),
            fixture=str(args.fixture),
            quickdump=str(args.quickdump),
            selected_cases=selected_cases,
            environment={
                name: os.environ.get(name)
                for name in ("HOME", "TMPDIR", "TMUX_TMPDIR", "TERM")
            },
        )
        check.fact("socket-absent-before-start", not os.path.lexists(args.socket))
        fixture = restore_fixture(check)
        databases = prepare_databases(check, fixture)
        if "existing" in selected_cases:
            exercise_lookup(check, databases)
            exercise_features_and_overrides(check, databases[3])
            exercise_errors(check, databases[3])
        if "inline" in selected_cases:
            exercise_inline_quickdump(check, fixture)
        if "nonutf8" in selected_cases:
            exercise_non_utf8_names(check, fixture)
        if "secure-env" in selected_cases:
            exercise_secure_environment(check, fixture)
        outcome = "passed"
    except Exception as caught:  # noqa: BLE001 - preserve complete failure evidence.
        error = f"{type(caught).__name__}: {caught}"
        check.trace("failure", error=error)
        (args.evidence / "error.log").write_text(traceback.format_exc(), encoding="utf-8")
    finally:
        signal.alarm(0)
        cleanup_errors = check.cleanup()
        if cleanup_errors:
            outcome = "failed"
            error = (error + "; " if error else "") + "; ".join(cleanup_errors)
        report = {
            "outcome": outcome,
            "error": error,
            "cleanup_errors": cleanup_errors,
            "binary": str(args.binary),
            "socket": str(args.socket),
            "duration_seconds": round(time.monotonic() - check.started, 6),
            "selected_cases": selected_cases,
            "limitations": [
                "The fixed ncurses build did not resolve a hex-only 73/ tree; the public lookup assertion uses the symlinked s/ tree while the equivalent 73/ symlink is preserved as fixture evidence.",
                "The AT_SECURE case interposes getauxval only in the controlled attach client. It does not change credentials, the kernel auxiliary vector, or the dynamic loader's secure-execution state, and it does not claim arbitrary setuid-process behavior.",
                "Because real secure execution strips LD_PRELOAD, the shim constructor marker proves test-library injection rather than privileged-loader behavior; the assertion is limited to the application's getauxval environment gate.",
            ],
            "facts": check.facts,
        }
        (args.evidence / "facts.json").write_text(
            json.dumps(report, indent=2, sort_keys=True) + "\n", encoding="utf-8"
        )

    if outcome != "passed":
        print(error, file=os.sys.stderr)
        return 1
    print(f"PASS: evidence written to {args.evidence}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
