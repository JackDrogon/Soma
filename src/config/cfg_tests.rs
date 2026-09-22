//! What the config error list keeps, in what order, and when it lets go.
//!
//! The list is process-wide state, exactly as `cfg_causes`/`cfg_ncauses` were,
//! so the in-process cases take [`CAUSES_LOCK`] and start from an empty list.
//!
//! Allocation failure ends the process, so those cases go through the shared
//! [`crate::platform::alloc_failure_harness`] instead of being observed here.

use std::sync::{Mutex, MutexGuard};

use crate::app::log::{log_add_level, log_open};
use crate::platform::alloc_failure_harness::{
    arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root,
    run_child,
};

use super::*;

static CAUSES_LOCK: Mutex<()> = Mutex::new(());

/// Exclusive use of the list, starting empty. A poisoned lock would only hide
/// the failure that poisoned it, so the guard is taken either way.
fn empty_cause_list() -> MutexGuard<'static, ()> {
    let guard = CAUSES_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    unsafe { (*(&raw mut CFG_CAUSES)).clear() };
    guard
}

/// The stored causes as the bytes a sink would read.
fn stored_causes() -> Vec<Vec<u8>> {
    unsafe { &*(&raw const CFG_CAUSES) }
        .iter()
        .map(|cause| cause.to_bytes().to_vec())
        .collect()
}

#[test]
fn causes_keep_their_order_and_raw_bytes() {
    let _list = empty_cause_list();

    cfg_add_cause(|cause| cause.bytes(b"/etc/tmux.conf:1: unknown command"));
    cfg_add_cause(|cause| cause.bytes(b"second \xff\xfe"));
    cfg_add_cause(|cause| unsafe { cause.c_str(c"third".as_ptr()) });

    assert_eq!(
        stored_causes(),
        vec![
            b"/etc/tmux.conf:1: unknown command".to_vec(),
            b"second \xff\xfe".to_vec(),
            b"third".to_vec(),
        ],
    );
}

/// `xvasprintf` produced a C string and every sink below measured it with
/// `strlen`, so a cause ends at its first NUL rather than carrying bytes no
/// sink could read.
#[test]
fn a_cause_ends_at_its_first_nul() {
    let _list = empty_cause_list();

    cfg_add_cause(|cause| cause.bytes(b"visible\0hidden"));

    assert_eq!(stored_causes(), vec![b"visible".to_vec()]);
}

/// A config file that cannot be opened names itself and the reason, and keeps
/// the path's raw bytes even when they are not UTF-8.
#[test]
fn an_unreadable_config_file_reports_its_path_and_reason() {
    let _list = empty_cause_list();
    let path = c"/nonexistent-soma-cfg/\xff.conf";

    let loaded = unsafe {
        load_cfg(
            path.as_ptr(),
            ::core::ptr::null_mut::<client>(),
            ::core::ptr::null_mut::<cmdq_item>(),
            ::core::ptr::null_mut::<cmd_find_state>(),
            0,
            ::core::ptr::null_mut::<*mut cmdq_item>(),
        )
    };

    assert_eq!(loaded, -1, "a missing config file must report failure");
    let mut expected = path.to_bytes().to_vec();
    expected.extend_from_slice(b": ");
    expected.extend_from_slice(unsafe { CStr::from_ptr(strerror(ENOENT)) }.to_bytes());
    assert_eq!(stored_causes(), vec![expected]);
}

/// Printing consumes the whole list, so the same causes cannot be shown twice.
#[test]
fn printing_causes_releases_all_of_them() {
    let _list = empty_cause_list();
    cfg_add_cause(|cause| cause.bytes(b"first"));
    cfg_add_cause(|cause| cause.bytes(b"second"));

    // A zeroed item has no client, which is the branch that prints causes as
    // ordinary command output.
    let mut item: cmdq_item = unsafe { ::core::mem::zeroed() };
    unsafe { cfg_print_causes(&raw mut item) };

    assert!(
        stored_causes().is_empty(),
        "printed causes were left in the list",
    );
}

/// With no client and no attached session there is nowhere to show a cause, so
/// the list is kept for whoever attaches later.
#[test]
fn causes_survive_when_no_session_can_show_them() {
    let _list = empty_cause_list();
    assert!(
        unsafe { server_clients.tqh_first }.is_null(),
        "this case needs a server with no clients",
    );
    cfg_add_cause(|cause| cause.bytes(b"kept"));

    unsafe { cfg_show_causes(::core::ptr::null_mut::<session>()) };

    assert_eq!(stored_causes(), vec![b"kept".to_vec()]);
}

/// Bytes the child's cause carries. The length is odd and unusual so no
/// unrelated allocation in the child matches the message reservation.
const MESSAGE_SIZE: usize = 6151;

const CHILD_ENV: &str = "SOMA_CFG_ALLOC_FAILURE_CHILD";
const CHILD_TEST: &str = "config::cfg::cfg_tests::allocation_failure_child";
const EXPAND_CHILD_TEST: &str = "config::cfg::cfg_tests::list_expand_allocation_failure_child";
const LOG_PREFIX: &str = "tmux-cfg-allocation-";
const PROCEEDED: &str = "proceeded";

/// Bytes `xreallocarray` reported for a new `cfg_ncauses` of `char *` slots.
/// This is the C diagnostic total, not the native `CString` element and not
/// the allocator reservation the interposer actually refuses.
fn cfg_causes_diagnostic_bytes(new_count: usize) -> usize {
    size_of::<*mut ::core::ffi::c_char>().wrapping_mul(new_count)
}

/// Bytes the interposer refuses to make the empty-list reservation fail. An
/// empty `Vec` reserves a whole first block, so the size is measured rather
/// than assumed.
fn list_reserve_malloc_size() -> usize {
    let mut probe = Vec::<CString>::new();
    probe
        .try_reserve(1)
        .expect("probe reserve for the empty cause list");
    probe
        .capacity()
        .checked_mul(size_of::<CString>())
        .expect("cause list reserve size overflow")
}

/// Growing a full list: the allocator reservation, and the C diagnostic total
/// for the logical new cause count.
fn nonempty_list_growth() -> (usize, usize) {
    let mut probe = Vec::<CString>::new();
    probe
        .try_reserve(1)
        .expect("probe reserve for the first cause");
    probe.push(CString::new("0").expect("seed cause"));
    let fill_to = probe.capacity();
    while probe.len() < fill_to {
        probe
            .try_reserve(1)
            .expect("probe reserve while filling the first block");
        probe.push(CString::new(probe.len().to_string()).expect("fill cause"));
    }
    let new_count = probe.len() + 1;
    probe
        .try_reserve(1)
        .expect("probe reserve for nonempty expansion");
    let malloc_size = probe
        .capacity()
        .checked_mul(size_of::<CString>())
        .expect("cause list growth size overflow");
    (malloc_size, cfg_causes_diagnostic_bytes(new_count))
}

#[test]
fn message_allocation_failure_exits_like_fatal() {
    // `xvasprintf` is what the fixed C tmux reported for this same failure.
    prove_fatal(
        "message",
        CHILD_TEST,
        MESSAGE_SIZE,
        "fatal: Cannot allocate memory: xvasprintf",
    );
}

/// `try_build_c_string` copies the assembled bytes into a second, independent
/// NUL-terminated buffer. Failing that reservation is a different allocation
/// from the ByteWriter that built the message.
#[test]
fn nul_buffer_allocation_failure_exits_like_fatal() {
    prove_fatal(
        "nul",
        CHILD_TEST,
        MESSAGE_SIZE + 1,
        "fatal: Cannot allocate memory: xvasprintf",
    );
}

#[test]
fn list_allocation_failure_exits_like_fatal() {
    let fail_size = list_reserve_malloc_size();
    let diagnostic = cfg_causes_diagnostic_bytes(1);
    assert_ne!(
        fail_size, diagnostic,
        "the interposer size is the allocator reservation, not the C diagnostic total",
    );
    prove_fatal(
        "list",
        CHILD_TEST,
        fail_size,
        &format!("fatal: Cannot allocate memory: xreallocarray: allocating {diagnostic} bytes"),
    );
}

#[test]
fn nonempty_list_allocation_failure_exits_like_fatal() {
    let (fail_size, diagnostic) = nonempty_list_growth();
    assert_ne!(
        fail_size, diagnostic,
        "the interposer size is the allocator reservation, not the C diagnostic total",
    );
    assert_ne!(
        diagnostic,
        cfg_causes_diagnostic_bytes(1),
        "a nonempty expansion must not lock the empty-list diagnostic",
    );
    prove_fatal(
        "list-expand",
        EXPAND_CHILD_TEST,
        fail_size,
        &format!("fatal: Cannot allocate memory: xreallocarray: allocating {diagnostic} bytes"),
    );
}

/// Negative control: the same children and the same payloads with only the
/// refused reservation removed. The cause is then stored, so the fatal exits
/// above are attributable to the injected failure rather than to the payload
/// or the harness.
#[test]
fn adding_a_cause_succeeds_without_the_injected_failure() {
    prove_proceeds("control", CHILD_TEST);
    prove_proceeds("list-expand-control", EXPAND_CHILD_TEST);
}

fn prove_fatal(case: &str, child_test: &str, fail_size: usize, expected_fatal: &str) {
    let run_root = new_run_root(case);
    let preload = compile_interposer(&run_root);

    let output = run_child(&run_root, CHILD_ENV, child_test, fail_size, Some(&preload));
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
        "{case} stored a cause after a refused allocation",
    );

    std::fs::remove_dir_all(&run_root).expect("failed to clean cfg allocation failure directory");
}

fn prove_proceeds(case: &str, child_test: &str) {
    let run_root = new_run_root(case);

    let output = run_child(&run_root, CHILD_ENV, child_test, MESSAGE_SIZE, None);
    let log = child_log(&run_root, LOG_PREFIX);

    assert_eq!(
        output.status.code(),
        Some(0),
        "{case} control child did not finish normally: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    assert!(
        !log.contains("fatal:"),
        "{case} control child reported a fatal without an injected failure:\n{log}",
    );
    assert!(
        run_root.join(PROCEEDED).is_file(),
        "{case} control child never stored its cause",
    );

    std::fs::remove_dir_all(&run_root).expect("failed to clean cfg allocation control directory");
}

/// Gives the child somewhere to write, since `fatal` reports to the log file
/// rather than to a standard stream.
fn open_child_log() {
    unsafe {
        log_add_level();
        log_open(c"cfg-allocation".as_ptr());
    }
}

#[test]
fn allocation_failure_child() {
    if std::env::var_os(CHILD_ENV).is_none() {
        return;
    }
    open_child_log();

    // The payload is built with spare capacity, before arming, so neither its
    // own buffer nor its length can be confused with the reservations under
    // test.
    let mut message = Vec::with_capacity(2 * MESSAGE_SIZE);
    message.resize(MESSAGE_SIZE, b'x');

    arm_interposer();
    cfg_add_cause(|cause| cause.bytes(&message));

    assert_eq!(
        stored_causes(),
        vec![message],
        "the cause did not reach the list",
    );
    std::fs::write(PROCEEDED, b"1").expect("failed to record cfg allocation progress");
}

#[test]
fn list_expand_allocation_failure_child() {
    if std::env::var_os(CHILD_ENV).is_none() {
        return;
    }
    open_child_log();

    cfg_add_cause(|cause| cause.bytes(b"0"));
    let fill_to = unsafe { (*(&raw const CFG_CAUSES)).capacity() };
    while stored_causes().len() < fill_to {
        let label = stored_causes().len().to_string();
        cfg_add_cause(|cause| cause.bytes(label.as_bytes()));
    }

    arm_interposer();
    cfg_add_cause(|cause| cause.bytes(b"next"));

    assert_eq!(
        stored_causes().len(),
        fill_to + 1,
        "the new cause did not reach the list",
    );
    std::fs::write(PROCEEDED, b"1").expect("failed to record cfg allocation progress");
}
