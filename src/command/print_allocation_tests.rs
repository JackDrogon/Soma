//! Exit behaviour of the command print path when its message cannot be allocated.
//!
//! The print path builds a whole message before any of it reaches a client, so a
//! refused allocation has to end the process the way tmux's `fatal` does instead
//! of printing part of a line or aborting on an infallible append. That is a
//! process-level fact, so every case re-runs this test binary as a child under a
//! `malloc` interposer that refuses exactly the one reservation under test, and
//! reads the outcome back from the exit status and the child's own log.
//!
//! Two sites carry the contract and are driven separately:
//!
//! - the composed path, where [`cmdq_print_fmt`] assembles a message;
//! - the copied path, where [`server_client_print`] makes the terminated copy that every sink below
//!   it reads as a C string.
//!
//! What the log proves is that nothing reached the sink: `server_client_print`
//! logs the message it is about to hand on, so an abandoned message must leave
//! no such line. The negative control runs the same children without the
//! interposer, where that line does appear.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use crate::app::log::{log_add_level, log_open};
use crate::app::server_client::server_client_print;
use crate::command::cmd_queue::{cmdq_item, cmdq_print_fmt};

/// Byte count of the single reservation the interposer refuses. Both sites are
/// driven to request exactly this many bytes; it is odd and unusual so that no
/// unrelated allocation in the child matches it.
const FAILURE_SIZE: usize = 6151;

/// Leading text of every payload, so the log line the sink would have produced
/// is recognisable.
const MARKER: &str = "print-allocation-marker";

const CHILD_ENV: &str = "SOMA_PRINT_ALLOC_FAILURE_CHILD";
const COMPOSED_CHILD: &str =
    "command::print_allocation_tests::composed_message_allocation_failure_child";
const COPIED_CHILD: &str =
    "command::print_allocation_tests::copied_message_allocation_failure_child";

#[test]
fn composed_message_allocation_failure_exits_like_fatal() {
    let run_root = new_run_root("composed");
    let preload = compile_interposer(&run_root);

    let output = run_child(&run_root, COMPOSED_CHILD, Some(&preload));
    let log = child_log(&run_root);

    assert_fatal_exit(&output, &log);
    // `xvasprintf` is what the fixed C tmux reported for this same failure.
    assert_timestamped_fatal(&log, "fatal: Cannot allocate memory: xvasprintf");
    assert_nothing_reached_the_sink(&output, &log);

    std::fs::remove_dir_all(&run_root).expect("failed to clean composed print failure directory");
}

#[test]
fn copied_message_allocation_failure_exits_like_fatal() {
    let run_root = new_run_root("copied");
    let preload = compile_interposer(&run_root);

    let output = run_child(&run_root, COPIED_CHILD, Some(&preload));
    let log = child_log(&run_root);

    assert_fatal_exit(&output, &log);
    assert_timestamped_fatal(&log, "fatal: Cannot allocate memory: out of memory");
    assert_nothing_reached_the_sink(&output, &log);

    std::fs::remove_dir_all(&run_root).expect("failed to clean copied print failure directory");
}

/// Negative control: the same children and the same payloads with only the
/// refused reservation removed. Both messages then reach the sink, so the fatal
/// exits above are attributable to the injected failure rather than to the
/// payload, the null client or the child harness.
#[test]
fn print_paths_reach_the_sink_without_the_injected_failure() {
    for (case, child) in [("composed", COMPOSED_CHILD), ("copied", COPIED_CHILD)] {
        let run_root = new_run_root(&format!("control-{case}"));

        let output = run_child(&run_root, child, None);
        let log = child_log(&run_root);

        assert_eq!(
            output.status.code(),
            Some(0),
            "{case} control child did not finish normally: {}\n{log}",
            output.status,
        );
        assert!(
            !log.contains("fatal:"),
            "{case} control child reported a fatal without an injected failure:\n{log}",
        );
        assert!(
            log.contains(&format!("server_client_print: {MARKER}")),
            "{case} control child never handed a message to the sink:\n{log}",
        );

        std::fs::remove_dir_all(&run_root)
            .expect("failed to clean control print failure directory");
    }
}

fn assert_fatal_exit(output: &Output, log: &str) {
    assert_eq!(
        output.status.code(),
        Some(1),
        "refused allocation did not exit like fatal: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
}

/// The diagnostic has to keep the timestamped shape of every other log line, not
/// just carry the right text.
fn assert_timestamped_fatal(log: &str, expected: &str) {
    let line = log
        .lines()
        .find(|line| line.ends_with(expected))
        .unwrap_or_else(|| panic!("no {expected:?} line in child log:\n{log}"));
    let (timestamp, text) = line
        .split_once(' ')
        .unwrap_or_else(|| panic!("fatal line has no timestamp: {line:?}"));
    let (seconds, microseconds) = timestamp
        .split_once('.')
        .unwrap_or_else(|| panic!("fatal timestamp is not seconds.microseconds: {line:?}"));
    assert!(
        !seconds.is_empty() && seconds.bytes().all(|byte| byte.is_ascii_digit()),
        "fatal timestamp has no seconds: {line:?}",
    );
    assert!(
        microseconds.len() == 6 && microseconds.bytes().all(|byte| byte.is_ascii_digit()),
        "fatal timestamp has no six-digit microseconds: {line:?}",
    );
    assert_eq!(text, expected, "unexpected fatal text");
}

fn assert_nothing_reached_the_sink(output: &Output, log: &str) {
    assert!(
        !log.contains("server_client_print"),
        "an abandoned message still reached the sink:\n{log}",
    );
    for (stream, bytes) in [("stdout", &output.stdout), ("stderr", &output.stderr)] {
        assert!(
            !String::from_utf8_lossy(bytes).contains(MARKER),
            "an abandoned message leaked to {stream}:\n{}",
            String::from_utf8_lossy(bytes),
        );
    }
}

fn new_run_root(case: &str) -> PathBuf {
    let run_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("_ref/tmp")
        .join(format!(
            "print-allocation-failure-{case}-{}",
            std::process::id()
        ));
    std::fs::create_dir_all(&run_root).expect("failed to create print failure test directory");
    run_root
}

fn compile_interposer(run_root: &Path) -> PathBuf {
    let preload = run_root.join("print-allocation-failure.so");
    let compile = Command::new("/usr/bin/timeout")
        .args([
            "--kill-after=1s",
            "10s",
            "cc",
            "-shared",
            "-fPIC",
            "-Werror",
        ])
        .arg(format!("-DPRINT_ALLOCATION_FAILURE_SIZE={FAILURE_SIZE}"))
        .arg(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/print_allocation_failure.c"),
        )
        .arg("-o")
        .arg(&preload)
        .output()
        .expect("failed to launch cc for the print allocation interposer");
    assert!(
        compile.status.success(),
        "failed to compile the print allocation interposer:\n{}",
        String::from_utf8_lossy(&compile.stderr),
    );
    preload
}

fn run_child(run_root: &Path, child_test: &str, preload: Option<&Path>) -> Output {
    let executable = std::env::current_exe().expect("missing current unit-test executable");
    let mut child = Command::new("/usr/bin/timeout");
    child
        .args(["--signal=TERM", "--kill-after=1s", "5s"])
        .arg(executable)
        .args(["--exact", child_test, "--nocapture", "--test-threads=1"])
        .env(CHILD_ENV, "1")
        // The fatal text quotes strerror, which is locale dependent.
        .env("LC_ALL", "C")
        .current_dir(run_root);
    if let Some(preload) = preload {
        child.env("LD_PRELOAD", preload);
    }
    child
        .output()
        .expect("failed to launch print failure child")
}

/// The child's log, or an empty string when the run produced none.
fn child_log(run_root: &Path) -> String {
    std::fs::read_dir(run_root)
        .expect("failed to inspect print failure test directory")
        .map(|entry| {
            entry
                .expect("failed to inspect print failure artifact")
                .path()
        })
        .find(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("tmux-print-allocation-"))
        })
        .map(|path| std::fs::read_to_string(path).expect("failed to read print failure log"))
        .unwrap_or_default()
}

/// Gives the child somewhere to write, since `fatal` and the sink's own log line
/// both go to the log file rather than to a standard stream.
fn open_child_log() {
    unsafe {
        log_add_level();
        log_open(c"print-allocation".as_ptr());
    }
}

/// Builds a payload of `length` bytes that starts with [`MARKER`].
///
/// The buffer is given spare capacity up front so its own allocation never
/// matches the refused size.
fn payload(length: usize) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(2 * FAILURE_SIZE);
    bytes.extend_from_slice(MARKER.as_bytes());
    bytes.resize(length, b'x');
    bytes
}

#[test]
fn composed_message_allocation_failure_child() {
    if std::env::var_os(CHILD_ENV).is_none() {
        return;
    }
    open_child_log();

    // An empty writer reserves exactly what the first append asks for, so the
    // payload goes in first to make the refused size predictable. The appends
    // after it must be dropped rather than resurrect a partial message.
    let message = payload(FAILURE_SIZE);
    let mut item: cmdq_item = unsafe { core::mem::zeroed() };
    unsafe {
        cmdq_print_fmt(&raw mut item, |writer| {
            writer.bytes(&message);
            write!(writer, " [{FAILURE_SIZE}]");
        });
    }
}

#[test]
fn copied_message_allocation_failure_child() {
    if std::env::var_os(CHILD_ENV).is_none() {
        return;
    }
    open_child_log();

    // The copy carries a terminator, so it reserves one byte more than the
    // message it was handed. A null client keeps the case to the copy itself.
    let message = payload(FAILURE_SIZE - 1);
    unsafe { server_client_print(std::ptr::null_mut(), 1, &message) };
}
