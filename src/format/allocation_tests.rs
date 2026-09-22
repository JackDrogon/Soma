//! Exit behaviour of [`super::format_add`] when the new value cannot be allocated.
//!
//! The value is built in full before the entry is touched, so a refused
//! reservation ends the process the way `xvasprintf` did and leaves any value
//! already stored under that key in place. That is a process-level fact: each
//! case re-runs this test binary as a child under the shared allocation
//! interposer, which refuses exactly the one reservation under test.

use crate::app::log::{log_add_level, log_open};
use crate::platform::alloc_failure_harness::{
    arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root,
    run_child,
};

use super::*;

/// Bytes the child's new value carries. Odd and unused by the other allocation
/// harnesses so no unrelated reservation matches it.
const MESSAGE_SIZE: usize = 6187;

const CHILD_ENV: &str = "SOMA_FORMAT_ADD_ALLOC_FAILURE_CHILD";
const CHILD_TEST: &str = "format::allocation_tests::allocation_failure_child";
const LOG_PREFIX: &str = "tmux-format-add-allocation-";
const PROCEEDED: &str = "proceeded";
const KEY: &[u8] = b"kept\0";
const EXISTING: &[u8] = b"default\0";

#[test]
fn value_allocation_failure_exits_like_fatal() {
    prove_fatal(
        "format-add-value",
        MESSAGE_SIZE,
        "fatal: Cannot allocate memory: xvasprintf",
    );
}

/// `try_build_c_string` copies the assembled bytes into a second buffer. That
/// reservation is a different allocation from the ByteWriter itself.
#[test]
fn terminated_buffer_allocation_failure_exits_like_fatal() {
    prove_fatal(
        "format-add-terminated",
        MESSAGE_SIZE + 1,
        "fatal: Cannot allocate memory: xvasprintf",
    );
}

#[test]
fn adding_succeeds_without_the_injected_failure() {
    let run_root = new_run_root("format-add-proceeds");

    let output = run_child(&run_root, CHILD_ENV, CHILD_TEST, MESSAGE_SIZE, None);
    let log = child_log(&run_root, LOG_PREFIX);

    assert_eq!(
        output.status.code(),
        Some(0),
        "proceeds child did not finish normally: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    assert!(
        !log.contains("fatal:"),
        "proceeds child reported a fatal without an injected failure:\n{log}",
    );
    assert!(
        run_root.join(PROCEEDED).is_file(),
        "proceeds child never finished format_add",
    );

    std::fs::remove_dir_all(&run_root).expect("failed to clean format-add allocation directory");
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
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains("memory allocation of"),
        "{case} aborted in the allocator instead of exiting like fatal:\n{stderr}",
    );
    assert_timestamped_fatal(&log, expected_fatal);
    assert!(
        !run_root.join(PROCEEDED).exists(),
        "{case} finished format_add after a refused allocation",
    );

    std::fs::remove_dir_all(&run_root).expect("failed to clean format-add allocation directory");
}

#[test]
fn allocation_failure_child() {
    if std::env::var_os(CHILD_ENV).is_none() {
        return;
    }
    unsafe {
        log_add_level();
        log_open(c"format-add-allocation".as_ptr());
    }

    let mut text = Vec::with_capacity(2 * MESSAGE_SIZE);
    text.resize(MESSAGE_SIZE, b'x');

    unsafe {
        let ft = format_create_no_jobs(::core::ptr::null_mut(), ::core::ptr::null_mut(), 0, 0);
        format_add(ft, KEY.as_ptr().cast(), |message| {
            message.c_str(EXISTING.as_ptr().cast())
        });
        arm_interposer();
        format_add(ft, KEY.as_ptr().cast(), |message| message.bytes(&text));
        format_free(ft);
    }

    std::fs::write(PROCEEDED, b"1").expect("failed to record format-add allocation progress");
}
