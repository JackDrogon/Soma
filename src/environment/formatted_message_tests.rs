//! Exit behaviour of environment formatted values when they cannot be allocated.
//!
//! `environ_set` builds a whole value before it is stored, so a refused
//! allocation has to end the process the way tmux's `fatal` does instead of
//! leaving a half-written entry. That is a process-level fact, so every case
//! re-runs this test binary as a child under the shared allocation interposer.

use std::ffi::CStr;

use crate::app::log::{log_add_level, log_open};
use crate::platform::alloc_failure_harness::{
    arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root,
    run_child,
};

use super::*;

/// Bytes the child's value carries. The length is odd and unusual so no
/// unrelated allocation in the child matches the message reservation.
const MESSAGE_SIZE: usize = 6169;

const CHILD_ENV: &str = "SOMA_ENVIRONMENT_ALLOC_FAILURE_CHILD";
const CHILD_TEST: &str = "environment::formatted_message_tests::allocation_failure_child";
const LOG_PREFIX: &str = "tmux-environment-allocation-";
const PROCEEDED: &str = "proceeded";

#[test]
fn message_allocation_failure_exits_like_fatal() {
    // `xvasprintf` is what the fixed C tmux reported for this same failure.
    prove_fatal(
        "environment-message",
        MESSAGE_SIZE,
        "fatal: Cannot allocate memory: xvasprintf",
    );
}

/// `try_build_c_string` copies the assembled bytes into a second, independent
/// NUL-terminated buffer. Failing that reservation is a different allocation
/// from the ByteWriter that built the value.
#[test]
fn nul_buffer_allocation_failure_exits_like_fatal() {
    prove_fatal(
        "environment-nul",
        MESSAGE_SIZE + 1,
        "fatal: Cannot allocate memory: xvasprintf",
    );
}

/// Negative control: the same child and the same payload with only the refused
/// reservation removed. The value is then stored, so the fatal exits above are
/// attributable to the injected failure rather than to the payload or the
/// harness.
#[test]
fn setting_a_value_succeeds_without_the_injected_failure() {
    let run_root = new_run_root("environment-control");

    let output = run_child(&run_root, CHILD_ENV, CHILD_TEST, MESSAGE_SIZE, None);
    let log = child_log(&run_root, LOG_PREFIX);

    assert_eq!(
        output.status.code(),
        Some(0),
        "control child did not finish normally: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    assert!(
        !log.contains("fatal:"),
        "control child reported a fatal without an injected failure:\n{log}",
    );
    assert!(
        run_root.join(PROCEEDED).is_file(),
        "control child never stored its value",
    );

    std::fs::remove_dir_all(&run_root)
        .expect("failed to clean the environment allocation directory");
}

fn prove_fatal(case: &str, fail_size: usize, expected_fatal: &str) {
    let run_root = new_run_root(case);
    let preload = compile_interposer(&run_root);

    let output = run_child(&run_root, CHILD_ENV, CHILD_TEST, fail_size, Some(&preload));
    let log = child_log(&run_root, LOG_PREFIX);

    assert_eq!(
        output.status.code(),
        Some(1),
        "{case} refused allocation did not exit like fatal: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    let child_stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !child_stderr.contains("memory allocation of"),
        "{case} aborted in the allocator instead of exiting like fatal:\n{child_stderr}",
    );
    assert_timestamped_fatal(&log, expected_fatal);
    assert!(
        !run_root.join(PROCEEDED).exists(),
        "{case} stored a value after a refused allocation",
    );

    std::fs::remove_dir_all(&run_root)
        .expect("failed to clean the environment allocation directory");
}

#[test]
fn allocation_failure_child() {
    if std::env::var_os(CHILD_ENV).is_none() {
        return;
    }
    unsafe {
        log_add_level();
        log_open(c"environment-allocation".as_ptr());
    }

    // The payload is built with spare capacity, before arming, so neither its
    // own buffer nor its length can be confused with the reservations under
    // test.
    let mut text = Vec::with_capacity(2 * MESSAGE_SIZE);
    text.resize(MESSAGE_SIZE, b'x');

    let env = unsafe { environ_create() };
    arm_interposer();
    unsafe {
        environ_set(env, c"NAME".as_ptr(), 0, |formatted| formatted.bytes(&text));
    }

    let entry = unsafe { find_entry(env, c"NAME".as_ptr()) }.unwrap();
    let EnvironmentValue::Value(value) = entry.value() else {
        panic!("the value was cleared");
    };
    assert_eq!(
        unsafe { CStr::from_ptr(value) }.to_bytes(),
        text,
        "the value did not reach the map",
    );
    std::fs::write(PROCEEDED, b"1").expect("failed to record environment allocation progress");
    unsafe { environ_free(env) };
}
