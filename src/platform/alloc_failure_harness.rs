//! Running one allocation site out of memory and watching how the process ends.
//!
//! A refused allocation ends the process, so it cannot be observed from the
//! test that causes it. A case re-runs this test binary as a child under the
//! `tests/fixtures/control_allocation_failure.c` interposer, which refuses
//! exactly one reservation of a given size once the child arms it, and then
//! reads the child's log to see whether it exited like `fatal`.
//!
//! The pieces are shared rather than copied per call site because the contract
//! is the same for every site: same interposer, same arming protocol, same
//! timestamped `fatal` line. Only the environment names still say "control",
//! after the first site that needed this.
#![allow(unsafe_code)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use nix::libc::setenv;

const ARMED_ENV: &[u8] = b"SOMA_CONTROL_ALLOC_ARMED\0";
const FAIL_SIZE_ENV: &str = "SOMA_CONTROL_ALLOC_FAIL_SIZE";

/// A private directory for one case's interposer, child log and artifacts.
pub(crate) fn new_run_root(case: &str) -> PathBuf {
    let run_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("_ref/tmp")
        .join(format!("alloc-failure-{case}-{}", std::process::id()));
    std::fs::create_dir_all(&run_root).expect("failed to create allocation-failure directory");
    run_root
}

pub(crate) fn compile_interposer(run_root: &Path) -> PathBuf {
    let preload = run_root.join("alloc-failure.so");
    let compile = Command::new("/usr/bin/timeout")
        .args(["--kill-after=1s", "10s", "cc", "-shared", "-fPIC", "-Werror"])
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/control_allocation_failure.c"))
        .arg("-o")
        .arg(&preload)
        .output()
        .expect("failed to launch cc for the allocation interposer");
    assert!(
        compile
            .status
            .success(),
        "failed to compile the allocation interposer:\n{}",
        String::from_utf8_lossy(&compile.stderr),
    );
    preload
}

/// Re-runs this binary on `child_test` alone, with the refused size in the
/// environment. Without `preload` the child is the negative control: same test,
/// same payload, nothing refused.
pub(crate) fn run_child(
    run_root: &Path,
    child_env: &str,
    child_test: &str,
    fail_size: usize,
    preload: Option<&Path>,
) -> Output {
    let executable = std::env::current_exe().expect("missing current unit-test executable");
    let mut child = Command::new("/usr/bin/timeout");
    child
        .args(["--signal=TERM", "--kill-after=1s", "5s"])
        .arg(executable)
        .args(["--exact", child_test, "--nocapture", "--test-threads=1"])
        .env(child_env, "1")
        .env(FAIL_SIZE_ENV, fail_size.to_string())
        // The fatal text quotes strerror, which is locale dependent.
        .env("LC_ALL", "C")
        .current_dir(run_root);
    if let Some(preload) = preload {
        child.env("LD_PRELOAD", preload);
    }
    child
        .output()
        .expect("failed to launch allocation child")
}

/// The child's log, or an empty string when the run produced none. `fatal`
/// reports there rather than to a standard stream, so this is the evidence.
pub(crate) fn child_log(run_root: &Path, log_prefix: &str) -> String {
    std::fs::read_dir(run_root)
        .expect("failed to inspect allocation-failure directory")
        .map(|entry| {
            entry
                .expect("failed to inspect allocation artifact")
                .path()
        })
        .find(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(log_prefix))
        })
        .map(|path| std::fs::read_to_string(path).expect("failed to read allocation log"))
        .unwrap_or_default()
}

/// The diagnostic has to keep the timestamped shape of every other log line,
/// not just carry the right text.
pub(crate) fn assert_timestamped_fatal(log: &str, expected: &str) {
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
        !seconds.is_empty()
            && seconds
                .bytes()
                .all(|byte| byte.is_ascii_digit()),
        "fatal timestamp has no seconds: {line:?}",
    );
    assert!(
        microseconds.len() == 6
            && microseconds
                .bytes()
                .all(|byte| byte.is_ascii_digit()),
        "fatal timestamp has no six-digit microseconds: {line:?}",
    );
    assert_eq!(text, expected, "unexpected fatal text");
}

/// Arms the interposer from inside the child, without a Rust heap allocation
/// that could match the refused size. The size itself is already in the
/// environment from the parent.
pub(crate) fn arm_interposer() {
    unsafe {
        setenv(
            ARMED_ENV
                .as_ptr()
                .cast(),
            c"1".as_ptr(),
            1,
        )
    };
}
