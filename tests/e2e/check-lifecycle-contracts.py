#!/usr/bin/env python3
"""Exercise mux lifetime boundaries with a private server and observable CLI/PTY results."""

import argparse
import json
import os
import select
import subprocess
import time
from pathlib import Path


class Contracts:
    def __init__(self, binary, socket, evidence):
        self.binary = str(binary)
        self.socket = str(socket)
        self.evidence = evidence
        self.observations = {}
        self.clients = []

    def argv(self, *args):
        return [self.binary, "-S", self.socket, "-f", "/dev/null", *args]

    def call(self, *args, status=0, stdout=None, stderr=b""):
        result = subprocess.run(
            self.argv(*args), stdin=subprocess.DEVNULL, capture_output=True, timeout=3
        )
        assert result.returncode == status, (args, result)
        if stdout is not None:
            assert result.stdout == stdout, (args, result)
        assert result.stderr == stderr, (args, result)
        return result.stdout.decode().strip()

    def observe(self, name, actual, expected):
        assert actual == expected, (name, actual, expected)
        self.observations[name] = actual

    def until(self, probe, expected, seconds=2):
        deadline = time.monotonic() + seconds
        while time.monotonic() < deadline:
            actual = probe()
            if actual == expected:
                return actual
            time.sleep(0.04)
        raise AssertionError(("poll", actual, expected))

    def display(self, target, format_string):
        return self.call("display-message", "-p", "-t", target, format_string)

    def live_pid(self, pid):
        try:
            os.kill(pid, 0)
        except ProcessLookupError:
            return False
        return True

    def attach(self, target):
        master, slave = os.openpty()
        process = subprocess.Popen(
            self.argv("attach-session", "-t", target),
            stdin=slave, stdout=slave, stderr=slave, start_new_session=True,
        )
        self.clients.append((process, master, slave))
        self.until(lambda: self.call("list-clients", "-F", "#{client_pid}"), str(process.pid))
        return process, master

    def detached(self, process, master):
        deadline = time.monotonic() + 3
        output = bytearray()
        while process.poll() is None and time.monotonic() < deadline:
            readable, _, _ = select.select([master], [], [], 0.05)
            if readable:
                try:
                    output.extend(os.read(master, 65536))
                except OSError:
                    pass
        assert process.poll() == 0, ("client exit", process.poll())
        return bytes(output)

    def run(self):
        assert not os.path.lexists(self.socket)
        self.call("new-session", "-d", "-s", "anchor", "-x", "80", "-y", "24", "exec sleep 60")
        first = self.display("=anchor:", "#{session_id} #{window_id} #{pane_id}")
        self.observe("initial-public-ids", first, "$0 @0 %0")
        original_pid = int(self.display("=anchor:", "#{pane_pid}"))

        self.call("new-session", "-d", "-s", "peer", "exec sleep 60")
        self.call("link-window", "-s", "=anchor:0", "-t", "=peer:5")
        self.observe("linked-ids", self.display("=peer:5", "#{session_id} #{window_id} #{pane_id}"), "$1 @0 %0")
        self.call("unlink-window", "-t", "=peer:5")
        self.call("kill-session", "-t", "=peer")
        self.observe("surviving-link", self.display("=anchor:", "#{window_id} #{pane_id}"), "@0 %0")
        self.observe("surviving-process", self.live_pid(original_pid), True)

        client, master = self.attach("=anchor")
        self.call("detach-client", "-t", self.call("list-clients", "-F", "#{client_name}"))
        self.detached(client, master)
        self.observe("detach-preserves-session", self.call("has-session", "-t", "=anchor"), "")
        self.observe("detach-preserves-program", self.live_pid(original_pid), True)

        self.call("new-session", "-d", "-s", "grouped", "-t", "=anchor")
        self.observe("group-identity", self.display("=grouped:", "#{session_id} #{session_group} #{session_group_size}"), "$2 anchor 2")
        self.observe("group-shares-existing-window", self.display("=grouped:0", "#{window_id} #{pane_id}"), "@0 %0")
        self.call("new-window", "-d", "-t", "=anchor:8", "exec sleep 60")
        self.observe("group-shares-new-window", self.display("=grouped:8", "#{window_id} #{pane_id}"), "@3 %3")
        self.call("kill-session", "-t", "=anchor")
        self.observe("group-survives-member", self.display("=grouped:0", "#{session_id} #{window_id} #{pane_id} #{session_group_size}"), "$2 @0 %0 1")
        self.observe("group-process-survives", self.live_pid(original_pid), True)

        self.call("new-window", "-d", "-t", "=grouped:9", "exec sleep 60")
        self.observe("monotonic-window-pane-ids", self.display("=grouped:9", "#{window_id} #{pane_id}"), "@4 %4")
        self.observe("resolve-public-ids", self.display("%0", "#{session_id} #{window_id} #{pane_id}"), "$2 @0 %0")
        self.call("kill-window", "-t", "@4")
        self.call("new-window", "-d", "-t", "=grouped:9", "exec sleep 60")
        self.observe("ids-not-reused", self.display("=grouped:9", "#{window_id} #{pane_id}"), "@5 %5")
        self.observe("destroyed-id-error", self.call("select-pane", "-t", "%4", status=1,
                                                       stdout=b"", stderr=b"can't find pane: %4\n"), "")

        self.call("set-option", "-g", "@events", "")
        self.call("set-hook", "-g", "pane-exited", 'set -gF @events "#{@events}|pane:#{hook_pane}"')
        self.call("set-hook", "-g", "window-unlinked", 'set -gF @events "#{@events}|window:#{hook_session_name}:#{hook_window_name}"')
        self.call("new-window", "-d", "-t", "=grouped:10", "-n", "dying", "true")
        self.until(lambda: self.call("show-options", "-gqv", "@events"), "|pane:%6|window:grouped:dying")
        self.observe("dying-hook-context", self.call("show-options", "-gqv", "@events"), "|pane:%6|window:grouped:dying")

        self.call("split-window", "-d", "-t", "=grouped:0", "-P", "-F", "#{pane_id}", "exec sleep 60", stdout=b"%7\n")
        self.call("copy-mode", "-t", "%7")
        self.observe("mode-before-destroy", self.display("%7", "#{pane_mode}"), "copy-mode")
        self.call("kill-pane", "-t", "%7")
        self.observe("mode-destroy-keeps-window", self.display("%0", "#{pane_id} #{window_panes}"), "%0 1")

        queued_ready = self.evidence / "queued-ready"
        waiter = subprocess.Popen(
            self.argv("run-shell", f"touch {queued_ready}", ";", "wait-for", "release", ";",
                      "select-pane", "-t", "%5"),
            stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
        )
        self.until(queued_ready.exists, True)
        self.call("kill-window", "-t", "@5")
        listed = self.call("list-windows", "-a", "-F", "#{window_id}").splitlines()
        self.observe("destroyed-window-not-listed", "@5" in listed, False)
        self.call("wait-for", "-S", "release")
        output, error = waiter.communicate(timeout=3)
        self.observe("queued-target-after-destroy", [waiter.returncode, output.decode(), error.decode()], [1, "", "can't find pane: %5\n"])

        job_started = self.evidence / "job-started"
        job_release = self.evidence / "job-release"
        job_marker = self.evidence / "job-done"
        pipe_output = self.evidence / "pipe-output"
        pipe_closed = self.evidence / "pipe-closed"
        job = (f"touch {job_started}; while [ ! -e {job_release} ]; "
               f"do sleep 0.03; done; printf done > {job_marker}")
        self.call("run-shell", "-b", "-t", "%0", job)
        self.until(job_started.exists, True)
        self.call("pipe-pane", "-t", "%0", f"cat > {pipe_output}; touch {pipe_closed}")
        self.until(pipe_output.exists, True)
        self.call("kill-window", "-t", "@0")
        self.observe("last-link-removes-window", self.call("select-pane", "-t", "%0", status=1,
                                                            stdout=b"", stderr=b"can't find pane: %0\n"), "")
        job_release.touch()
        self.until(lambda: job_marker.read_text() if job_marker.exists() else "", "done")
        self.until(pipe_closed.exists, True)
        self.observe("running-job-after-window-destroy", job_marker.read_text(), "done")
        self.observe("pipe-pane-closes-on-destroy", [pipe_output.read_text(), pipe_closed.exists()], ["", True])

        client, master = self.attach("=grouped")
        client_job_started = self.evidence / "client-job-started"
        client_job_release = self.evidence / "client-job-release"
        client_job_done = self.evidence / "client-job-done"
        command = (f"run-shell 'touch {client_job_started}; while [ ! -e {client_job_release} ]; "
                   f"do sleep 0.03; done; touch {client_job_done}'")
        os.write(master, b"\x02:")
        time.sleep(0.1)
        os.write(master, command.encode() + b"\r")
        self.until(client_job_started.exists, True)
        self.call("detach-client", "-t", self.call("list-clients", "-F", "#{client_name}"))
        self.detached(client, master)
        self.observe("client-detaches-during-command", [client_job_started.exists(), client_job_done.exists()], [True, False])
        client_job_release.touch()
        self.until(client_job_done.exists, True)
        self.observe("detached-client-command-completes", client_job_done.exists(), True)

        hup_marker = self.evidence / "hup"
        hup_ready = self.evidence / "hup-ready"
        self.call("new-session", "-d", "-s", "hup", "-P", "-F", "#{pane_id}",
                  f"trap 'printf HUP > {hup_marker}; exit 0' HUP; touch {hup_ready}; while :; do sleep 0.1; done", stdout=b"%8\n")
        self.until(hup_ready.exists, True)
        hup_pid = int(self.display("=hup:", "#{pane_pid}"))
        self.call("kill-session", "-t", "=hup")
        self.until(lambda: hup_marker.read_text() if hup_marker.exists() else "", "HUP")
        self.until(lambda: self.live_pid(hup_pid), False)
        self.observe("kill-session-sighup", [hup_marker.read_text(), self.live_pid(hup_pid)], ["HUP", False])
        self.call("has-session", "-t", "=grouped")

        self.call("new-session", "-d", "-s", "owned", "-c", str(self.evidence), "exec sleep 60")
        target = "=owned:0.0"
        fields = "#{pane_dead}|#{pane_pipe}|#{pane_start_command}|#{pane_current_path}|#{pane_dead_status}|#{pane_dead_time}"
        self.observe("pane-initial-fields", self.display(target, fields),
                     f'0|0|"exec sleep 60"|{self.evidence}||')
        self.observe("pane-tty-present", self.display(target, "#{pane_tty}").startswith("/dev/pts/"), True)
        initial_pid = self.display(target, "#{pane_pid}")

        client, master = self.attach("=owned")
        self.call("bind-key", "-T", "copy-mode", "F12", "send-keys", "-X", "cancel")
        self.call("copy-mode", "-t", target)
        self.observe("copy-mode-entered", self.display(target, "#{pane_mode}"), "copy-mode")
        self.call("send-keys", "-t", target, "F12")
        self.until(lambda: self.display(target, "#{pane_mode}"), "")
        self.observe("copy-mode-self-removal", self.display(target, "#{pane_mode}"), "")
        self.call("choose-tree", "-t", target, "-O", "index")
        self.observe("choose-tree-entered", self.display(target, "#{pane_mode}"), "tree-mode")
        self.call("send-keys", "-t", target, "Enter")
        self.until(lambda: self.display(target, "#{pane_mode}"), "")
        self.observe("choose-tree-self-removal", self.display(target, "#{pane_mode}"), "")
        self.call("detach-client", "-t", self.call("list-clients", "-F", "#{client_name}"))
        self.detached(client, master)

        pipe_ready = self.evidence / "respawn-pipe-ready"
        pipe_release = self.evidence / "respawn-pipe-release"
        pipe_closed = self.evidence / "respawn-pipe-closed"
        self.call("pipe-pane", "-t", target,
                  f"touch {pipe_ready}; while [ ! -e {pipe_release} ]; do sleep 0.03; done; touch {pipe_closed}")
        self.until(pipe_ready.exists, True)
        self.observe("pipe-before-respawn", self.display(target, "#{pane_pipe}"), "1")
        pipe_release.touch()
        self.call("respawn-pane", "-k", "-t", target, "exec sleep 60")
        self.until(pipe_closed.exists, True)
        self.observe("pipe-respawn-pid-changed", self.display(target, "#{pane_pid}") != initial_pid, True)
        # A respawn keeps the pipe open (C `spawn_pane()` closes only the PTY). The pipe command has exited, but an
        # output-only pipe is not read, so the server sees that only when a later write fails: still 1.
        self.observe("pipe-respawn-fields", self.display(target, fields),
                     f'0|1|"exec sleep 60"|{self.evidence}||')
        self.observe("respawn-tty-present", self.display(target, "#{pane_tty}").startswith("/dev/pts/"), True)
        # The kept pipe receives the respawned process's output.
        piped = self.evidence / "respawn-piped"
        self.call("pipe-pane", "-t", target, f"cat > {piped}")
        self.until(lambda: self.display(target, "#{pane_pipe}"), "1")
        self.call("respawn-pane", "-k", "-t", target, "printf respawn-output; exec sleep 60")
        self.until(lambda: piped.exists() and b"respawn-output" in piped.read_bytes(), True)
        self.observe("pipe-receives-respawned-output", self.display(target, "#{pane_pipe}"), "1")

        self.call("pipe-pane", "-t", target, "cat > /dev/null")
        self.until(lambda: self.display(target, "#{pane_pipe}"), "1")
        self.call("pipe-pane", "-t", target)
        self.until(lambda: self.display(target, "#{pane_pipe}"), "0")
        self.observe("pipe-toggle", self.display(target, "#{pane_pipe}"), "0")
        death_release = self.evidence / "death-release"
        death_command = f"while [ ! -e {death_release} ]; do sleep 0.03; done; exit 7"
        self.call("set-option", "-w", "-t", target, "remain-on-exit", "on")
        self.call("respawn-pane", "-k", "-t", target, death_command)
        dead_start_command = self.display(target, "#{pane_start_command}")
        self.observe("pane-death-start-command-quoted", "exit 7" in dead_start_command, True)
        death_pipe_closed = self.evidence / "death-pipe-closed"
        self.call("pipe-pane", "-t", target, f"cat > /dev/null; touch {death_pipe_closed}")
        self.until(lambda: self.display(target, "#{pane_pipe}"), "1")
        death_release.touch()
        self.until(lambda: self.display(target, "#{pane_dead}"), "1")
        self.until(death_pipe_closed.exists, True)
        self.until(lambda: self.display(target, "#{pane_pipe}"), "0")
        dead = self.display(target, fields).split("|")
        self.observe("pane-death-fields", dead[:5],
                     ["1", "0", dead_start_command, "", "7"])
        self.observe("pane-dead-time-present", bool(dead[5]), True)
        self.call("respawn-pane", "-t", target)
        self.until(lambda: self.display(target, "#{pane_dead}"), "1")
        self.observe("respawn-preserves-argv-cwd", self.display(target, fields).split("|")[:5],
                     ["1", "0", dead_start_command, "", "7"])
        self.call("respawn-pane", "-t", target, "exec sleep 60")
        self.observe("dead-pane-respawn-pid-present", bool(self.display(target, "#{pane_pid}")), True)
        self.observe("dead-pane-respawn-fields", self.display(target, fields),
                     f'0|0|"exec sleep 60"|{self.evidence}||')

        self.persistent_relation_contracts()
        self.winlink_contracts()
        self.monitor_lifetime_contracts()
        self.alert_queue_contracts()
        self.session_group_contracts()
        self.stale_target_contracts()
        self.format_target_lifetime_contracts()
        self.option_scope_contracts()
        self.mode_reference_contracts()
        self.stopped_terminal_key_timer_contracts()

    def stopped_terminal_key_timer_contracts(self):
        """A lone ESC buffered before lock-client keeps its escape timer across the stopped terminal.

        C `tty_stop_tty` leaves the key timer armed: expiring while locked drops the ESC (the client is suspended);
        expiring after unlock delivers it before the next key. Neither case may turn ESC + the next key into M-x.
        """
        self.call("new-session", "-d", "-s", "keys", "-x", "80", "-y", "24", "cat")
        self.call("bind-key", "-n", "M-x", "set-option", "-g", "@meta", "hit")
        client, master = self.attach("=keys")
        name = self.call("list-clients", "-t", "=keys", "-F", "#{client_name}")
        pane = self.display("=keys:", "#{pane_id}")

        def lock_with_pending_escape(escape_time, lock_command, settle):
            self.call("set-option", "-g", "escape-time", str(escape_time))
            self.call("set-option", "-g", "lock-command", lock_command)
            os.write(master, b"\x1b")
            time.sleep(0.1)
            self.call("lock-client", "-t", name)
            # Drain the client's terminal while it locks, runs the command and resumes.
            deadline = time.monotonic() + settle
            while time.monotonic() < deadline:
                if select.select([master], [], [], 0.05)[0]:
                    os.read(master, 65536)
            os.write(master, b"x")

        def pane_text():
            return self.call("capture-pane", "-p", "-t", pane).strip()

        # The timer expires while the client is locked: the ESC is dropped, x reaches the pane alone.
        lock_with_pending_escape(300, "sleep 1.5", 2.5)
        self.observe("stopped-tty-expired-escape-is-dropped", self.until(pane_text, "x"), "x")
        self.call("send-keys", "-t", pane, "C-u")
        self.until(pane_text, "")
        # The client resumes first: the timer still fires afterwards and delivers ESC before x.
        lock_with_pending_escape(1000, "true", 2.0)
        self.observe("resumed-tty-keeps-escape-timer", self.until(pane_text, "^[x"), "^[x")
        self.observe("stopped-tty-never-forms-meta", self.call("show-options", "-gqv", "@meta"), "")
        self.call("unbind-key", "-n", "M-x")
        self.call("set-option", "-gu", "escape-time")
        self.call("set-option", "-gu", "lock-command")
        self.call("kill-session", "-t", "=keys")
        self.detached(client, master)

    def monitor_lifetime_contracts(self):
        """Monitor reports keep the object context that fired before teardown."""
        self.call("new-session", "-d", "-s", "monitor-control", "exec sleep 60")
        pane = self.call("split-window", "-d", "-t", "=monitor-control:0", "-P", "-F", "#{pane_id}",
                         "exec sleep 60")
        self.call("new-window", "-d", "-t", "=monitor-control:1", "-n", "watched-window", "exec sleep 60")
        session_id = self.display("=monitor-control:", "#{session_id}")
        window_id, window_index = self.display("=monitor-control:1", "#{window_id} #{window_index}").split()
        pane_window, pane_window_index = self.display(pane, "#{window_id} #{window_index}").split()

        control = subprocess.Popen(
            self.argv("-C", "attach-session", "-t", "=monitor-control"),
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
        )
        control_buffer = bytearray()
        control_lines = []

        def send_control(command):
            control.stdin.write(command.encode() + b"\n")
            control.stdin.flush()

        def wait_control_line(expected):
            deadline = time.monotonic() + 3
            while time.monotonic() < deadline:
                for line in control_lines:
                    if line == expected:
                        return line
                readable, _, _ = select.select([control.stdout], [], [], 0.05)
                if not readable:
                    continue
                chunk = os.read(control.stdout.fileno(), 65536)
                assert chunk, ("control client EOF", expected, bytes(control_buffer))
                control_buffer.extend(chunk)
                while b"\n" in control_buffer:
                    line, _, remainder = control_buffer.partition(b"\n")
                    control_lines.append(line.decode())
                    control_buffer[:] = remainder
            raise AssertionError(("control line", expected, control_lines))

        try:
            send_control("display-message -p monitor-control-ready")
            wait_control_line("monitor-control-ready")
            subscriptions = [
                ("session", f"refresh-client -B 'session::#{{session_name}}'",
                 f"%subscription-changed session {session_id} - - - : monitor-control"),
                ("window", f"refresh-client -B 'window:{window_id}:#{{window_name}}'",
                 f"%subscription-changed window {session_id} {window_id} {window_index} - : watched-window"),
                ("pane", f"refresh-client -B 'pane:{pane}:#{{pane_id}}'",
                 f"%subscription-changed pane {session_id} {pane_window} {pane_window_index} {pane} : {pane}"),
            ]
            for _, command, _ in subscriptions:
                send_control(command)
            reports = [wait_control_line(expected) for _, _, expected in subscriptions]
            self.observe("monitor-control-before-destroy", reports,
                         [expected for _, _, expected in subscriptions])

            self.call("kill-pane", "-t", pane)
            self.call("kill-window", "-t", window_id)
            self.call("kill-session", "-t", "=monitor-control")
            self.observe("monitor-control-targets-destroyed", [
                self.call("select-pane", "-t", pane, status=1, stdout=b"",
                          stderr=f"can't find pane: {pane}\n".encode()),
                self.call("select-window", "-t", window_id, status=1, stdout=b"",
                          stderr=f"can't find window: {window_id}\n".encode()),
                self.call("has-session", "-t", "=monitor-control", status=1, stdout=b"",
                          stderr=b"can't find session: monitor-control\n"),
            ], ["", "", ""])
        finally:
            if control.poll() is None:
                control.terminate()
                control.wait(timeout=1)
            control.stdin.close()
            control.stdout.close()
            control.stderr.close()

        self.call("new-session", "-d", "-s", "monitor-hooks", "exec sleep 60")
        hook_pane = self.call("split-window", "-d", "-t", "=monitor-hooks:0", "-P", "-F", "#{pane_id}",
                              "exec sleep 60")
        self.call("new-window", "-d", "-t", "=monitor-hooks:1", "exec sleep 60")
        hook_window, hook_window_index = self.display("=monitor-hooks:1", "#{window_id} #{window_index}").split()
        pane_window = self.display(hook_pane, "#{window_id}")
        pane_receipt = self.evidence / "monitor-pane-hook"
        window_receipt = self.evidence / "monitor-window-hook"
        session_receipt = self.evidence / "monitor-session-hook"

        self.call("set-hook", "-t", "monitor-hooks", "-B",
                  "@monitor-pane:%*:#{pane_title}",
                  f'run-shell \'printf %s "#{{hook_session_name}}|#{{hook_window}}|#{{hook_window_index}}|'
                  f'#{{hook_pane}}|#{{hook_value}}" > {pane_receipt}\'')
        self.call("set-hook", "-t", "monitor-hooks", "-B",
                  "@monitor-window:@*:#{window_name}",
                  f'run-shell \'printf %s "#{{hook_session_name}}|#{{hook_window}}|#{{hook_window_index}}|'
                  f'#{{hook_pane}}|#{{hook_value}}" > {window_receipt}\'')
        self.call("set-hook", "-t", "monitor-hooks", "-B", "@monitor-session::#{@session-monitor-value}",
                  f'run-shell \'printf %s "#{{hook_session_name}}|#{{hook_window}}|#{{hook_window_index}}|'
                  f'#{{hook_pane}}|#{{hook_value}}" > {session_receipt}\'')
        time.sleep(3.1)

        pane_result = f"monitor-hooks|{pane_window}|0|{hook_pane}|pane-changed"
        window_result = f"monitor-hooks|{hook_window}|{hook_window_index}||window-changed"
        session_result = "monitor-hooks||||session-changed"
        self.call("select-pane", "-t", hook_pane, "-T", "pane-changed")
        self.until(lambda: pane_receipt.read_text() if pane_receipt.exists() else "", pane_result, seconds=4)
        self.call("kill-pane", "-t", hook_pane)
        self.call("rename-window", "-t", hook_window, "window-changed")
        self.until(lambda: window_receipt.read_text() if window_receipt.exists() else "", window_result, seconds=4)
        self.call("kill-window", "-t", hook_window)
        self.call("set-option", "-t", "monitor-hooks", "@session-monitor-value", "session-changed")
        self.until(lambda: session_receipt.read_text() if session_receipt.exists() else "", session_result, seconds=4)
        self.call("kill-session", "-t", "=monitor-hooks")
        self.observe("monitor-hook-after-destroy", [
            pane_receipt.read_text(),
            window_receipt.read_text(),
            session_receipt.read_text(),
        ], [pane_result, window_result, session_result])

    def mode_reference_contracts(self):
        """Modes must tolerate panes disappearing after their state is built."""
        self.call("new-session", "-d", "-s", "modes", "-x", "80", "-y", "24",
                  "printf 'target\\n'; exec sleep 60")
        target = "=modes:0.0"
        source = self.call("split-window", "-d", "-t", target, "-P", "-F", "#{pane_id}",
                           "printf 'needle\\n'; exec sleep 60")
        self.call("copy-mode", "-s", source, "-t", target)
        self.observe("source-copy-mode-entered", self.display(target, "#{pane_mode}"), "copy-mode")
        self.call("kill-pane", "-t", source)
        self.call("send-keys", "-X", "-t", target, "scroll-up")
        self.call("send-keys", "-X", "-t", target, "search-forward", "needle")
        self.call("send-keys", "-X", "-t", target, "refresh-now")
        self.call("copy-mode", "-q", "-t", target)
        self.observe("source-copy-mode-after-kill", self.display(target, "#{pane_mode}"), "")

        other = self.call("split-window", "-d", "-t", target, "-P", "-F", "#{pane_id}",
                          "exec sleep 60")
        self.call("choose-tree", "-t", target, "-O", "index")
        self.call("kill-pane", "-t", other)
        self.call("send-keys", "-t", target, "Down")
        self.call("copy-mode", "-q", "-t", target)
        self.until(lambda: self.display(target, "#{pane_mode}"), "")
        self.observe("choose-tree-after-pane-kill", self.display(target, "#{pane_mode}"), "")

        client, master = self.attach("=modes")
        other = self.call("split-window", "-d", "-t", target, "-P", "-F", "#{pane_id}",
                          "exec sleep 60")
        self.call("choose-client", "-t", target)
        self.call("kill-pane", "-t", other)
        self.call("send-keys", "-t", target, "Down")
        self.call("copy-mode", "-q", "-t", target)
        self.until(lambda: self.display(target, "#{pane_mode}"), "")
        self.observe("choose-client-after-pane-kill", self.display(target, "#{pane_mode}"), "")

        # choose-tree confirming the kill of its own window closes the tree inside that key: the server survives and
        # the session keeps its other window (the fixed C build reads the freed mode here and exits; DIFF.md).
        kept = self.call("new-window", "-d", "-t", "=modes:1", "-P", "-F", "#{window_id}", "exec sleep 60")
        name = self.call("list-clients", "-F", "#{client_name}")
        self.call("choose-tree", "-wN", "-t", target)
        self.call("send-keys", "-c", name, "-t", target, "x")
        self.call("send-keys", "-c", name, "-t", target, "y")
        windows = lambda: self.call("list-windows", "-t", "=modes", "-F", "#{window_id}")
        self.until(windows, kept)
        self.observe("choose-tree-kill-own-window", windows(), kept)
        self.call("detach-client", "-t", name)
        self.detached(client, master)

    def winlink_contracts(self):
        self.call("new-session", "-d", "-s", "links", "exec sleep 60")
        original = self.display("=links:0", "#{window_id}")
        self.call("link-window", "-s", "=links:0", "-t", "=links:3")
        self.call("new-session", "-d", "-s", "other", "exec sleep 60")
        self.call("link-window", "-s", "=links:0", "-t", "=other:4")
        self.observe("multi-link-order", self.call("list-windows", "-t", "=links", "-F",
                                                    "#{window_index}:#{window_id}").splitlines(),
                     [f"0:{original}", f"3:{original}"])
        self.call("unlink-window", "-t", "=links:3")
        self.observe("unlink-preserves-other-links", self.display("=other:4", "#{window_id}"), original)
        self.observe("unlink-preserves-original", self.display("=links:0", "#{window_id}"), original)

        self.call("new-window", "-d", "-t", "=links:3", "exec sleep 60")
        self.call("kill-window", "-t", "=links:3")
        self.call("new-window", "-d", "-t", "=links:3", "exec sleep 60")
        self.observe("deleted-index-reused", self.call("list-windows", "-t", "=links", "-F",
                                                       "#{window_index}").splitlines(), ["0", "3"])
        self.call("set-option", "-t", "links", "base-index", "2")
        self.call("move-window", "-r", "-t", "=links:3")
        self.observe("renumber-from-base-index", self.call("list-windows", "-t", "=links", "-F",
                                                           "#{window_index}").splitlines(), ["2", "3"])
        self.call("set-option", "-t", "links", "renumber-windows", "on")
        self.call("kill-window", "-t", "=links:2")
        self.observe("auto-renumber-after-kill", self.call("list-windows", "-t", "=links", "-F",
                                                          "#{window_index}").splitlines(), ["2"])

        self.call("new-window", "-d", "-t", "=links:5", "exec sleep 60")
        self.call("new-window", "-d", "-t", "=links:6", "exec sleep 60")
        self.call("select-window", "-t", "=links:5")
        self.call("select-window", "-t", "=links:6")
        self.observe("last-before-kill", self.display("=links:5", "#{window_last_flag}"), "1")
        self.call("kill-window", "-t", "=links:6")
        self.observe("current-after-kill", self.display("=links:", "#{window_index} #{session_windows}"), "3 2")
        self.call("last-window", "-t", "=links")
        self.observe("last-window-after-current-kill", self.display("=links:", "#{window_index}"), "2")
        self.call("kill-window", "-t", "=links:3")
        self.observe("last-after-kill", self.display("=links:", "#{window_last_flag} #{session_windows}"), "0 1")

        self.call("new-window", "-d", "-t", "=links:5", "exec sleep 60")
        self.call("select-pane", "-m", "-t", "=links:5.0")
        self.observe("marked-before-unlink", self.display("=links:5", "#{window_marked_flag}"), "1")
        self.call("kill-window", "-t", "=links:5")
        self.observe("marked-after-unlink", self.display("=links:2", "#{window_marked_flag}"), "0")

        self.call("new-session", "-d", "-s", "family", "exec sleep 60")
        self.call("new-session", "-d", "-s", "sibling", "-t", "=family")
        self.call("new-window", "-d", "-t", "=family:7", "exec sleep 60")
        self.observe("group-link-order", [self.call("list-windows", "-t", f"={name}", "-F",
                                                      "#{window_index}:#{window_id}").splitlines()
                                          for name in ("family", "sibling")],
                     [["0:" + self.display("=family:0", "#{window_id}"),
                       "7:" + self.display("=family:7", "#{window_id}")]] * 2)
        self.call("select-window", "-t", "=family:7")
        self.observe("group-independent-current", [self.display(f"={name}:", "#{window_index}")
                                                    for name in ("family", "sibling")], ["7", "0"])
        self.call("new-window", "-d", "-t", "=sibling:8", "exec sleep 60")
        self.call("select-window", "-t", "=sibling:8")
        self.call("kill-window", "-t", "=family:7")
        self.observe("group-kill-mirrored", [self.call("list-windows", "-t", f"={name}", "-F",
                                                       "#{window_index}").splitlines()
                                            for name in ("family", "sibling")], [["0", "8"]] * 2)
        self.observe("group-independent-last", [self.display(f"={name}:",
                                                            "#{window_index} #{window_last_flag}")
                                                for name in ("family", "sibling")], ["0 0", "8 0"])
        self.observe("group-survivor-last-link", self.display("=sibling:0", "#{window_last_flag}"), "1")
        self.call("last-window", "-t", "=sibling")
        self.observe("group-last-window-independent", [self.display(f"={name}:", "#{window_index}")
                                                         for name in ("family", "sibling")], ["0", "0"])

    def alert_queue_contracts(self):
        """Queued alerts retain windows, preserve order, and leave the same public flags."""
        self.call("new-session", "-d", "-s", "alerts", "-n", "base", "cat")
        self.call("new-window", "-d", "-t", "=alerts:1", "-n", "bell", "cat")
        self.call("new-window", "-d", "-t", "=alerts:2", "-n", "activity", "cat")
        self.call("new-window", "-d", "-t", "=alerts:3", "-n", "silence", "cat")
        self.call("set-option", "-t", "alerts", "visual-bell", "on")
        self.call("set-option", "-w", "-t", "=alerts:bell", "monitor-bell", "on")
        self.call("set-option", "-w", "-t", "=alerts:activity", "monitor-activity", "on")
        self.call("set-option", "-w", "-t", "=alerts:silence", "monitor-silence", "1")
        self.observe(
            "alert-monitor-options",
            [
                self.call("show-options", "-qv", "-t", "alerts", "visual-bell"),
                self.call("show-options", "-wqv", "-t", "=alerts:bell", "monitor-bell"),
                self.call("show-options", "-wqv", "-t", "=alerts:activity", "monitor-activity"),
                self.call("show-options", "-wqv", "-t", "=alerts:silence", "monitor-silence"),
            ],
            ["on", "on", "on", "1"],
        )

        self.call("send-keys", "-t", "=alerts:bell", "-H", "07", "0a")
        self.until(lambda: self.display("=alerts:bell", "#{window_bell_flag}"), "1")
        self.call("send-keys", "-t", "=alerts:activity", "-l", "x")
        self.until(lambda: self.display("=alerts:activity", "#{window_activity_flag}"), "1")
        self.until(lambda: self.display("=alerts:silence", "#{window_silence_flag}"), "1")
        self.observe(
            "alert-window-formats",
            [
                self.display("=alerts:bell", "#{window_activity_flag} #{window_bell_flag}"),
                self.display("=alerts:activity", "#{window_activity_flag} #{window_bell_flag}"),
                self.display("=alerts:silence", "#{window_silence_flag}"),
            ],
            ["0 1", "1 0", "1"],
        )

        self.call("set-option", "-g", "@queue_events", "")
        self.call(
            "set-hook",
            "-g",
            "alert-activity",
            'set -gF @queue_events "#{@queue_events}|activity:#{hook_window_name}"',
        )
        self.call(
            "set-hook",
            "-g",
            "window-closed",
            'set -gF @queue_events "#{@queue_events}|closed:#{hook_window_name}"',
        )
        self.call("set-option", "-gw", "monitor-activity", "on")
        self.call(
            "new-window", "-d", "-t", "=alerts:4", "-n", "queue-a", "cat", ";",
            "new-window", "-d", "-t", "=alerts:5", "-n", "queue-doomed", "cat", ";",
            "new-window", "-d", "-t", "=alerts:6", "-n", "queue-b", "cat", ";",
            "kill-window", "-t", "=alerts:5",
        )
        expected = "|activity:queue-a|closed:queue-doomed|activity:queue-b"
        self.until(lambda: self.call("show-options", "-gqv", "@queue_events"), expected)
        self.observe("alert-queue-insertion-order", self.call("show-options", "-gqv", "@queue_events"), expected)
        self.observe(
            "alert-queued-window-destroyed",
            [
                self.call("list-windows", "-t", "=alerts", "-F", "#{window_name}").splitlines(),
                self.display("=alerts:queue-a", "#{window_activity_flag} #{window_bell_flag}"),
                self.display("=alerts:queue-b", "#{window_activity_flag} #{window_bell_flag}"),
            ],
            [["base", "bell", "activity", "silence", "queue-a", "queue-b"], "1 0", "1 0"],
        )
        self.call("set-option", "-guw", "monitor-activity")
        self.call("set-hook", "-gu", "alert-activity")
        self.call("set-hook", "-gu", "window-closed")

    def session_group_contracts(self):
        self.call("set-option", "-g", "@group_events", "")
        self.call("set-hook", "-g", "session-added-to-group",
                  'set -gF @group_events "#{@group_events}|session-added-to-group:#{hook_session_name}:#{hook_group}:#{hook_group_size}:'
                  '#{session_group}:#{session_group_size}:#{session_group_list}:#{session_grouped}"')
        self.call("set-hook", "-g", "session-removed-from-group",
                  'set -gF @group_events "#{@group_events}|session-removed-from-group:#{hook_session_name}:#{hook_group}:#{hook_group_size}"')

        self.call("new-session", "-d", "-s", "family2", "exec sleep 60")
        self.call("new-window", "-d", "-t", "=family2:4", "exec sleep 60")
        self.call("select-window", "-t", "=family2:4")
        self.call("new-session", "-d", "-s", "child2", "-t", "=family2")
        self.call("new-session", "-d", "-s", "third2", "-t", "=family2")
        fields = "#{session_group}|#{session_group_size}|#{session_group_list}|#{session_grouped}"
        self.observe("group-formats", self.display("=third2:", fields),
                     "family2|3|family2,child2,third2|1")
        self.observe("group-join-events", self.call("show-options", "-gqv", "@group_events"),
                     "|session-added-to-group:family2:family2:1:family2:2:family2,child2:1"
                     "|session-added-to-group:child2:family2:2:family2:2:family2,child2:1"
                     "|session-added-to-group:third2:family2:3:family2:3:family2,child2,third2:1")

        self.call("select-window", "-t", "=child2:0")
        self.call("set-option", "-t", "child2", "base-index", "11")
        self.observe("group-independent-current-options",
                     [self.display(f"={name}:", "#{window_index} #{base-index}")
                      for name in ("family2", "child2", "third2")],
                     ["4 0", "0 11", "0 0"])
        self.call("select-window", "-t", "=child2:4")
        self.call("last-window", "-t", "=child2")
        self.observe("group-independent-last", self.display("=child2:4", "#{window_last_flag}"), "1")
        self.observe("group-other-last", self.display("=third2:0", "#{window_last_flag}"), "0")

        self.call("kill-session", "-t", "=child2")
        self.observe("group-after-first-leave", self.display("=family2:", fields),
                     "family2|2|family2,third2|1")
        self.call("kill-session", "-t", "=family2")
        self.observe("group-after-second-leave", self.display("=third2:", fields),
                     "family2|1|third2|1")
        self.observe("group-last-member-windows",
                     self.call("list-windows", "-t", "=third2", "-F", "#{window_index}").splitlines(),
                     ["0", "4"])
        self.call("kill-session", "-t", "=third2")
        self.observe("group-leave-events", self.call("show-options", "-gqv", "@group_events").split("|", 4)[-1],
                     "session-removed-from-group:child2:family2:3"
                     "|session-removed-from-group:family2:family2:2"
                     "|session-removed-from-group:third2:family2:1")

        self.call("new-session", "-d", "-s", "family2", "exec sleep 60")
        self.observe("empty-group-name-reusable", self.display("=family2:", fields), "|||0")
        started = self.evidence / "group-payload-started"
        release = self.evidence / "group-payload-release"
        finished = self.evidence / "group-payload-finished"
        self.call("run-shell", "-b", "-t", "=family2",
                  f"touch {started}; while [ ! -e {release} ]; do sleep 0.03; done; touch {finished}")
        self.until(started.exists, True)
        self.call("kill-session", "-t", "=family2")
        release.touch()
        self.until(finished.exists, True)
        self.call("new-session", "-d", "-s", "shutdown-a", "exec sleep 60")
        self.call("new-session", "-d", "-s", "shutdown-b", "-t", "=shutdown-a")
        self.call("new-session", "-d", "-s", "shutdown-c", "exec sleep 60")
        server_pid = int(self.display("=shutdown-a:", "#{pid}"))
        self.call("kill-server")
        self.until(lambda: self.live_pid(server_pid), False)
        self.socket += "-after"
        self.call("new-session", "-d", "-s", "fresh", "exec sleep 60")
        self.observe("shutdown-drains-groups", self.display("=fresh:", fields), "|||0")
        self.observe("shutdown-has-no-stale-session", self.display("=fresh:", "#{session_name}|#{session_id}|#{session_group_list}"),
                     "fresh|$0|")

    def stale_target_contracts(self):
        """Targets remembered across commands must not reach a destroyed or replaced object."""
        no_mark = dict(status=1, stdout=b"", stderr=b"no marked target\n")
        marked = "#{pane_marked_set} #{pane_marked} #{window_marked_flag}"
        self.call("new-session", "-d", "-s", "marks", "-x", "80", "-y", "24", "exec sleep 60")
        self.call("split-window", "-d", "-t", "=marks:0", "exec sleep 60")
        self.call("select-pane", "-m", "-t", "=marks:0.1")
        self.observe("marked-pane-set", self.display("=marks:0.1", marked), "1 1 1")
        self.call("kill-pane", "-t", "=marks:0.1")
        self.observe("marked-after-kill-pane", self.display("=marks:0.0", marked), "0 0 0")
        self.observe("marked-target-after-kill-pane", self.call("select-pane", "-t", "{marked}", **no_mark), "")
        self.observe("marked-join-after-kill-pane",
                     self.call("join-pane", "-s", "{marked}", "-t", "=marks:0", **no_mark), "")

        self.call("new-session", "-d", "-s", "doomed", "exec sleep 60")
        self.call("select-pane", "-m", "-t", "=doomed:0.0")
        self.call("kill-session", "-t", "=doomed")
        self.observe("marked-after-kill-session", self.display("=marks:0", marked), "0 0 0")
        self.observe("marked-target-after-kill-session",
                     self.call("select-pane", "-t", "{marked}", **no_mark), "")

        # A hook's payload keeps the unlinked window's identity; its command
        # falls back to the session's current window once that window is gone.
        self.call("new-window", "-d", "-t", "=marks:1", "exec sleep 60")
        doomed_window = self.display("=marks:1", "#{window_id}")
        current = self.display("=marks:", "#{window_id}|#{pane_id}")
        self.call("set-option", "-g", "@unlinked", "")
        self.call("set-hook", "-g", "window-unlinked",
                  'set -gF @unlinked "#{hook_window}|#{window_id}|#{pane_id}|#{session_name}"')
        self.call("kill-window", "-t", "=marks:1")
        self.until(lambda: self.call("show-options", "-gqv", "@unlinked"), f"{doomed_window}|{current}|marks")
        self.observe("hook-after-window-destroyed", self.call("show-options", "-gqv", "@unlinked"),
                     f"{doomed_window}|{current}|marks")
        self.call("set-hook", "-gu", "window-unlinked")

        # A background job's target is expanded when the job starts and looked
        # up afresh by the clients it runs after the target is destroyed:
        # display-message may fail to find it, select-pane may not.
        self.call("new-window", "-d", "-t", "=marks:2", "exec sleep 60")
        job_pane, job_window = self.display("=marks:2", "#{pane_id} #{window_id}").split()
        started = self.evidence / "stale-job-started"
        release = self.evidence / "stale-job-release"
        early = self.evidence / "stale-job-early"
        late = self.evidence / "stale-job-late"
        client = f"{self.binary} -S {self.socket}"
        job = (f"echo '#{{pane_id}} #{{window_id}}' > {early}; touch {started}; "
               f"while [ ! -e {release} ]; do sleep 0.03; done; "
               f"{client} display-message -p -t {job_pane} '##{{pane_id}}|##{{session_name}}' > {late}; echo $? >> {late}; "
               f"{client} select-pane -t {job_pane} >> {late} 2>&1; echo $? >> {late}.done; cat {late}.done >> {late}")
        self.call("run-shell", "-b", "-t", job_pane, job)
        self.until(started.exists, True)
        self.call("kill-window", "-t", job_window)
        release.touch()
        done = Path(f"{late}.done")
        self.until(done.exists, True)
        self.until(lambda: late.read_text().endswith("1\n"), True)
        self.observe("job-target-expanded-at-start", early.read_text(), f"{job_pane} {job_window}\n")
        self.observe("job-target-after-destroy", late.read_text(),
                     f"|\n0\ncan't find pane: {job_pane}\n1\n")

        # The marked window's index is reused by a new window, which is not
        # marked. The fixed C build resolves the stale mark to the new window
        # when the allocator hands out the old addresses again.
        self.call("new-window", "-d", "-t", "=marks:3", "exec sleep 60")
        self.call("select-pane", "-m", "-t", "=marks:3.0")
        self.call("kill-window", "-t", "=marks:3")
        self.observe("marked-after-kill-window", self.display("=marks:0", marked), "0 0 0")
        self.call("new-window", "-d", "-t", "=marks:3", "exec sleep 60")
        self.observe("marked-index-reused", self.display("=marks:3", marked), "0 0 0")
        self.observe("marked-target-after-index-reused",
                     self.call("select-pane", "-t", "{marked}", **no_mark), "")
        self.observe("marked-join-after-index-reused",
                     self.call("join-pane", "-s", "{marked}", "-t", "=marks:0", **no_mark), "")

    def persistent_relation_contracts(self):
        """Deferred command state remains valid when its target is destroyed."""
        started = self.evidence / "relation-job-started"
        release = self.evidence / "relation-job-release"
        finished = self.evidence / "relation-job-finished"
        self.call("new-session", "-d", "-s", "relation-job", "exec sleep 60")
        job = (f"touch {started}; while [ ! -e {release} ]; do sleep 0.03; done; "
               f"touch {finished}")
        self.call("run-shell", "-b", "-t", "=relation-job", job)
        self.until(started.exists, True)
        self.call("kill-session", "-t", "=relation-job")
        release.touch()
        self.until(finished.exists, True)
        self.observe("run-shell-job-after-session-destroy", finished.exists(), True)

        delayed = self.evidence / "relation-delay-finished"
        self.call("new-session", "-d", "-s", "relation-delay", "exec sleep 60")
        self.call("run-shell", "-b", "-d", "0.15", "-t", "=relation-delay", f"touch {delayed}")
        self.call("kill-session", "-t", "=relation-delay")
        self.until(delayed.exists, True)
        self.observe("run-shell-delay-after-session-destroy", delayed.exists(), True)

        prompt_input = self.evidence / "relation-prompt-input"
        self.call("new-session", "-d", "-s", "relation-prompt", f"cat > {prompt_input}")
        prompt_pane = self.call("split-window", "-t", "=relation-prompt:0", "-P", "-F", "#{pane_id}",
                                "exec sleep 60")
        client, master = self.attach("=relation-prompt")
        client_name = self.call("list-clients", "-F", "#{client_name}")
        self.call("set-option", "-g", "@destroyed_prompt", "unset")
        self.call("command-prompt", "-P", "-b", "-t", client_name, "-p", "(relation)",
                  "set-option -g @destroyed_prompt answered")
        self.call("kill-pane", "-t", prompt_pane)
        os.write(master, b"answered\r")
        self.until(lambda: prompt_input.read_text() if prompt_input.exists() else "", "answered\n")
        self.observe("prompt-answer-after-pane-destroy",
                     [self.call("show-options", "-gqv", "@destroyed_prompt"), prompt_input.read_text()],
                     ["unset", "answered\n"])
        self.call("detach-client", "-t", client_name)
        self.detached(client, master)

    def format_target_lifetime_contracts(self):
        """Hook commands keep their format payload after the target is destroyed."""
        self.call("new-session", "-d", "-s", "format-target", "exec sleep 60")
        self.call("new-window", "-d", "-t", "=format-target:4", "exec sleep 60")
        pane, window = self.display("=format-target:4", "#{pane_id} #{window_id}").split()
        current = self.display("=format-target:", "#{pane_id}|#{window_id}|#{session_name}")
        ready = self.evidence / "format-target-ready"
        fields = "#{pane_id}|#{window_id}|#{session_name}|#{hook_pane}|#{hook_window}|#{hook_session_name}"
        self.call("set-option", "-g", "@format_target", "")
        hook = f'set-option -gF @format_target "{fields}" ; run-shell -b "touch {ready}"'
        self.call("set-hook", "-g", "window-unlinked", hook)

        self.call("kill-window", "-t", window)
        self.until(ready.exists, True)
        self.observe("format-target-destroyed-before-observe",
                     self.call("select-pane", "-t", pane, status=1, stdout=b"",
                               stderr=f"can't find pane: {pane}\n".encode()), "")

        expected = f"{current}||{window}|format-target"
        self.observe("hook-format-after-target-destroy",
                     self.call("show-options", "-gqv", "@format_target"), expected)
        self.call("set-hook", "-gu", "window-unlinked")

    def option_scope_contracts(self):
        self.call("new-session", "-d", "-s", "scope", "-x", "80", "-y", "24", "exec sleep 60")
        self.call("new-window", "-d", "-t", "=scope:1", "exec sleep 60")
        for index, colour in ((0, "red"), (1, "blue")):
            window = f"=scope:{index}"
            self.call("set-option", "-w", "-t", window, "@colour", colour)
            self.call("set-option", "-w", "-t", window, "pane-border-style", f"fg={colour}")
            self.call("set-option", "-w", "-t", window, "window-style", f"bg={colour}")
        anchor = self.display("=scope:0.0", "#{pane_id}")
        resident = self.display("=scope:1.0", "#{pane_id}")
        moving = self.call("split-window", "-d", "-t", "=scope:0", "-P", "-F", "#{pane_id}", "exec sleep 60")

        # A pane's own value, the value it inherits, its window's value, and the formats
        # (including the cached pane style behind #{pane_bg}) that read through the pane.
        def scope(pane):
            return [self.call("show-options", "-pqv", "-t", pane, "@colour"),
                    self.call("show-options", "-Apqv", "-t", pane, "@colour"),
                    self.call("show-options", "-wqv", "-t", pane, "@colour"),
                    self.display(pane, "#{@colour}|#{pane-border-style}|#{window-style}|#{pane_bg}")]

        red = ["", "red", "red", "red|fg=red|bg=red|red"]
        blue = ["", "blue", "blue", "blue|fg=blue|bg=blue|blue"]
        self.observe("option-scope-before-move", scope(moving), red)
        self.call("join-pane", "-d", "-s", moving, "-t", "=scope:1")
        self.observe("option-scope-after-join", scope(moving), blue)
        self.call("set-option", "-p", "-t", moving, "@colour", "green")
        self.observe("option-scope-pane-value", scope(moving)[:2], ["green", "green"])
        self.call("set-option", "-pu", "-t", moving, "@colour")
        self.observe("option-scope-unset-uses-new-window", scope(moving), blue)
        self.call("move-pane", "-d", "-s", moving, "-t", "=scope:0")
        self.observe("option-scope-after-move", scope(moving), red)
        self.call("swap-pane", "-d", "-s", moving, "-t", resident)
        self.observe("option-scope-after-swap", [scope(moving), scope(resident)], [blue, red])
        self.call("break-pane", "-d", "-s", resident, "-t", "=scope:5")
        self.observe("option-scope-after-break", scope(resident), ["", "", "", "|fg=themelightgrey|default|default"])

        self.call("set-option", "-gw", "@shared", "global")
        self.call("set-option", "-gw", "pane-border-style", "fg=yellow")
        self.observe("option-scope-global-window-change",
                     [self.display(pane, "#{@shared}|#{pane-border-style}") for pane in (anchor, moving, resident)],
                     ["global|fg=red", "global|fg=blue", "global|fg=yellow"])

        self.call("new-window", "-d", "-t", "=scope:7", "exec sleep 60")
        self.call("set-option", "-w", "-t", "=scope:7", "@stale", "window")
        self.call("set-option", "-p", "-t", "=scope:7.0", "@stale-pane", "pane")
        self.call("kill-window", "-t", "=scope:7")
        self.call("new-window", "-d", "-t", "=scope:7", "exec sleep 60")
        self.observe("option-scope-recreated-window",
                     [self.call("show-options", "-wqv", "-t", "=scope:7", "@stale"),
                      self.display("=scope:7", "#{@stale}|#{@stale-pane}")], ["", "|"])

        self.call("new-session", "-d", "-s", "left", "exec sleep 60")
        self.call("new-session", "-d", "-s", "right", "exec sleep 60")
        self.call("link-window", "-s", "=left:0", "-t", "=right:3")
        self.call("set-option", "-w", "-t", "=left:0", "@linked", "shared")
        self.call("set-option", "-t", "=left:", "status", "off")
        self.call("set-option", "-t", "=right:", "status", "2")
        self.observe("option-scope-linked-session-options",
                     [self.display("=left:0", "#{status}|#{@linked}"), self.display("=right:3", "#{status}|#{@linked}")],
                     ["off|shared", "2|shared"])
        self.call("kill-session", "-t", "=left")
        self.observe("option-scope-linked-survivor-options",
                     [self.display("=right:3", "#{status}|#{@linked}"), self.call("show-options", "-v", "-t", "=right:", "status")],
                     ["2|shared", "2"])

    def cleanup(self):
        for process, master, slave in self.clients:
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=0.5)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait(timeout=0.5)
            os.close(master)
            os.close(slave)
        subprocess.run(self.argv("kill-server"), capture_output=True, timeout=2)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", required=True, type=Path)
    parser.add_argument("--socket", required=True, type=Path)
    parser.add_argument("--evidence", required=True, type=Path)
    args = parser.parse_args()
    args.evidence.mkdir(exist_ok=True)
    contracts = Contracts(args.binary, args.socket, args.evidence)
    try:
        contracts.run()
    finally:
        (args.evidence / "observations.json").write_text(
            json.dumps(contracts.observations, indent=2, sort_keys=True) + "\n"
        )
        contracts.cleanup()
    print(f"PASS: {len(contracts.observations)} lifecycle observations")


if __name__ == "__main__":
    main()
