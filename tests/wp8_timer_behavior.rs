//! Isolated delayed-command dispatch, shutdown cancellation and prompt control and monitor wakeups.

#![cfg(unix)]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use std::{env, ffi, fs, process, thread};

const CHILD_ENV: &str = "SOMA_WP8_TIMER_CHILD";
const RUN_ROOT_ENV: &str = "SOMA_WP8_TIMER_RUN_ROOT";
const DISPATCH_TEST: &str = "delayed_run_shell_dispatches_once_and_releases_owner";
const CANCELLATION_TEST: &str = "server_shutdown_cancels_pending_run_shell";
const FOREGROUND_TEST: &str = "delayed_foreground_run_shell_resumes_without_another_wakeup";
const CONTROL_EOF_TEST: &str = "control_client_exits_after_stdin_eof_without_another_wakeup";
const MONITOR_HOOK_TEST: &str = "monitor_hook_runs_on_the_sample_that_reports_the_change";

fn run_isolated(test: &str) -> bool {
    if env::var_os(CHILD_ENV).is_some() {
        assert_eq!(
            env::var_os(RUN_ROOT_ENV).as_deref(),
            Some(ffi::OsStr::new("/tmp/work")),
            "isolated timer child has an unexpected run root",
        );
        return false;
    }

    let executable = env::current_exe().expect("missing current integration-test executable");
    let output = Command::new("/usr/bin/prlimit")
        .args([
            "--core=0",
            "--",
            "/usr/bin/timeout",
            "--signal=TERM",
            "--kill-after=1s",
            "10s",
            "/bin/bash",
            "-c",
            r#"
source "$1/tests/lib/sandbox.sh"
sandbox_require_tools || exit $?
sandbox_new_run wp8-timer || exit $?
printf 'phase=sandbox-start test=%s run_root=%s\n' "$3" "$SANDBOX_RUN_ROOT" \
    > "$SANDBOX_RUN_ROOT/evidence/trace.log"
sandbox_build_bwrap "$SANDBOX_RUN_ROOT" ""
exec "${SANDBOX_BWRAP[@]}" --setenv "$4" 1 --setenv "$5" /tmp/work \
    --chdir /tmp/work -- /usr/bin/timeout --signal=TERM --kill-after=1s 5s \
    "$2" --exact "$3" --nocapture --test-threads=1
"#,
            "wp8-timer",
        ])
        .arg(env!("CARGO_MANIFEST_DIR"))
        .arg(executable)
        .arg(test)
        .arg(CHILD_ENV)
        .arg(RUN_ROOT_ENV)
        .output()
        .expect("failed to launch isolated timer child");
    assert!(
        output
            .status
            .success(),
        "isolated timer child failed with {}\nstdout:\n{}\nstderr:\n{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    true
}

fn run_root() -> PathBuf {
    PathBuf::from(env::var_os(RUN_ROOT_ENV).expect("timer child is missing its run root"))
}

fn trace(event: &str) {
    let trace_path = run_root().join("evidence/trace.log");
    let mut trace = fs::OpenOptions::new()
        .append(true)
        .open(&trace_path)
        .unwrap_or_else(|error| panic!("failed to open {}: {error}", trace_path.display()));
    writeln!(trace, "phase={event}")
        .unwrap_or_else(|error| panic!("failed to write {}: {error}", trace_path.display()));
}

struct TestServer {
    root: PathBuf,
    socket: PathBuf,
    running: bool,
}

impl TestServer {
    fn start(label: &str) -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock is before the Unix epoch")
            .as_nanos();
        let root = run_root().join(format!("server-{label}-{}-{nonce}", process::id()));
        fs::create_dir_all(&root).expect("failed to create timer test root");
        let server = Self {
            socket: root.join("socket"),
            root,
            running: true,
        };
        server.assert_success(&["new-session", "-d", "-s", "wp8-timer", "sleep 10"], "start isolated server");
        trace("server-started");
        server
    }

    /// Builds one client command against this server that `timeout` kills after `limit` (a `timeout` duration).
    fn command(&self, limit: &str, args: &[&str]) -> Command {
        let mut command = Command::new("/usr/bin/timeout");
        command
            .args(["--foreground", "--kill-after=1s", limit])
            .arg(env!("CARGO_BIN_EXE_tmux"))
            .arg("-S")
            .arg(&self.socket)
            .arg("-f")
            .arg("/dev/null")
            .args(args)
            .env_remove("TMUX")
            .env_remove("TMUX_PANE");
        command
    }

    fn tmux(&self, args: &[&str]) -> Output {
        self.command("5s", args)
            .output()
            .expect("failed to execute isolated tmux")
    }

    fn assert_success(&self, args: &[&str], action: &str) {
        let output = self.tmux(args);
        assert!(
            output
                .status
                .success(),
            "failed to {action}: {}\nstdout:\n{}\nstderr:\n{}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
        );
    }

    fn stop(&mut self) {
        if self.running {
            self.assert_success(&["kill-server"], "stop isolated server");
            self.running = false;
            trace("server-stopped");
        }
    }

    fn finish(mut self) {
        self.stop();
        fs::remove_dir_all(&self.root).unwrap_or_else(|error| {
            panic!(
                "failed to remove owned timer root {}: {error}",
                self.root
                    .display()
            )
        });
    }
}

fn wait_for_event(path: &Path, event: &str, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if path.exists() {
            let evidence =
                fs::read(path).unwrap_or_else(|error| panic!("failed to read {}: {error}", path.display()));
            if evidence
                .split(|byte| *byte == b'\n')
                .any(|line| line == event.as_bytes())
            {
                return;
            }
        }
        thread::sleep(Duration::from_millis(20));
    }
    panic!("timed out waiting for event {event:?} in {}", path.display());
}

fn assert_file_remains_absent(path: &Path, duration: Duration) {
    let deadline = Instant::now() + duration;
    while Instant::now() < deadline {
        assert!(!path.exists(), "{} appeared before the observation window closed", path.display());
        thread::sleep(Duration::from_millis(20));
    }
    assert!(!path.exists(), "{} appeared at the end of the observation window", path.display());
}

#[test]
fn delayed_run_shell_dispatches_once_and_releases_owner() {
    use std::fs;
    if run_isolated(DISPATCH_TEST) {
        return;
    }
    trace("dispatch-test-start");
    let server = TestServer::start("dispatch");
    let marker = server
        .root
        .join("dispatched");
    let dispatch = format!("printf 'dispatched\\n' >> '{}'", marker.display());
    let close_window = format!("printf 'window-closed\\n' >> '{}'", marker.display());

    server.assert_success(&["run-shell", "-b", "-d", "0.25", &dispatch], "schedule delayed run-shell");
    assert!(!marker.exists(), "run-shell fired before its deadline");
    server.assert_success(
        &["run-shell", "-b", "-d", "0.75", &close_window],
        "schedule dispatch observation barrier",
    );
    trace("dispatch-and-barrier-scheduled");

    wait_for_event(&marker, "window-closed", Duration::from_secs(2));
    server.assert_success(&["list-sessions"], "query server after run-shell completion");
    let evidence = fs::read(&marker).expect("failed to read final run-shell evidence");
    assert_eq!(
        String::from_utf8(evidence)
            .expect("run-shell evidence was not UTF-8")
            .lines()
            .collect::<Vec<_>>(),
        ["dispatched", "window-closed"],
        "delayed run-shell did not dispatch exactly once before the observation barrier",
    );
    trace("dispatch-observed-exactly-once");
    server.finish();
    trace("dispatch-test-complete");
}

#[test]
fn server_shutdown_cancels_pending_run_shell() {
    if run_isolated(CANCELLATION_TEST) {
        return;
    }
    trace("cancellation-test-start");
    let mut server = TestServer::start("cancel");
    let marker = server
        .root
        .join("cancelled");
    let command = format!("printf 'should-not-run\\n' >> '{}'", marker.display());

    server.assert_success(&["run-shell", "-b", "-d", "0.5", &command], "schedule cancellable run-shell");
    trace("cancellable-dispatch-scheduled");
    server.stop();
    assert_file_remains_absent(&marker, Duration::from_millis(700));
    trace("cancellation-window-closed");
    server.finish();
    trace("cancellation-test-complete");
}

/// Fails unless `elapsed` is below `limit`; work a turn leaves behind must not wait for an unrelated wakeup.
fn assert_prompt(action: &str, elapsed: Duration, limit: Duration, output: &Output) {
    assert!(
        elapsed < limit,
        "{action} took {elapsed:?} (limit {limit:?}): {}\nstdout:\n{}\nstderr:\n{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    assert!(
        output
            .status
            .success(),
        "{action} failed: {}\nstderr:\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr),
    );
}

#[test]
fn delayed_foreground_run_shell_resumes_without_another_wakeup() {
    if run_isolated(FOREGROUND_TEST) {
        return;
    }
    trace("foreground-test-start");
    let server = TestServer::start("foreground");

    // The delay deadline continues the waiting item; nothing else wakes this server afterwards.
    let started = Instant::now();
    let output = server
        .command("3s", &["run-shell", "-d", "0.2"])
        .output()
        .expect("failed to execute delayed run-shell");
    let elapsed = started.elapsed();
    trace("foreground-run-shell-returned");

    assert!(elapsed >= Duration::from_millis(200), "run-shell returned before its delay: {elapsed:?}");
    assert_prompt("delayed foreground run-shell", elapsed, Duration::from_secs(1), &output);
    server.finish();
    trace("foreground-test-complete");
}

#[test]
fn control_client_exits_after_stdin_eof_without_another_wakeup() {
    if run_isolated(CONTROL_EOF_TEST) {
        return;
    }
    trace("control-eof-test-start");
    let server = TestServer::start("control-eof");
    // No status timer, so only the exit path itself can end the client promptly.
    server.assert_success(&["set-option", "-g", "status", "off"], "disable the status line");

    let started = Instant::now();
    let mut client = server
        .command("2s", &["-C", "attach-session"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to start control client");
    // Dropping stdin at the end of the statement delivers EOF after both commands.
    client
        .stdin
        .take()
        .expect("control client stdin is piped")
        .write_all(b"list-sessions\nlist-sessions\n")
        .expect("failed to write control commands");
    let output = client
        .wait_with_output()
        .expect("failed to wait for control client");
    let elapsed = started.elapsed();
    trace("control-eof-client-exited");

    assert_prompt("control client exit after stdin EOF", elapsed, Duration::from_secs(1), &output);
    assert!(
        output
            .stdout
            .ends_with(b"%exit\n"),
        "control client output does not end with %exit:\n{}",
        String::from_utf8_lossy(&output.stdout),
    );
    server.finish();
    trace("control-eof-test-complete");
}

#[test]
fn monitor_hook_runs_on_the_sample_that_reports_the_change() {
    if run_isolated(MONITOR_HOOK_TEST) {
        return;
    }
    trace("monitor-hook-test-start");
    let server = TestServer::start("monitor-hook");
    server.assert_success(&["set-option", "-g", "status", "off"], "disable the status line");
    server.assert_success(&["set-option", "-g", "@wf_value", "0"], "set the monitored option");
    server.assert_success(
        &["set-hook", "-g", "-B", "@wf::#{@wf_value}", "wait-for -S hooked"],
        "add the monitor hook",
    );

    // The monitor samples once a second from set-hook. A change half way between samples is reported 0.5 s
    // later; the hook's command must run on that turn, not one sample (1 s) after it.
    thread::sleep(Duration::from_millis(1500));
    let started = Instant::now();
    server.assert_success(&["set-option", "-g", "@wf_value", "1"], "change the monitored option");
    let output = server
        .command("2s", &["wait-for", "hooked"])
        .output()
        .expect("failed to wait for the hook");
    let elapsed = started.elapsed();
    trace("monitor-hook-observed");

    assert_prompt("monitor hook after a change", elapsed, Duration::from_secs(1), &output);
    server.finish();
    trace("monitor-hook-test-complete");
}
