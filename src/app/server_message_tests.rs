//! What the server message log stores, in what order it is read back, and what
//! `message-limit` drops.
//!
//! The log is process-wide state, exactly as `message_log`/`message_next` were,
//! so the in-process cases take [`LOG_LOCK`] and start from a known counter and
//! an empty log.
//!
//! Allocation failure ends the process, so those cases go through the shared
//! [`crate::platform::alloc_failure_harness`] instead of being observed here.

use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard, TryLockError};

use crate::app::log::{log_add_level, log_open};
use crate::app::tmux::global_options;
use crate::config::options::{
    options_create, options_default, options_free, options_search, options_set_number,
};
use crate::platform::alloc_failure_harness::{
    arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root,
    run_child,
};

use super::*;

static LOG_LOCK: Mutex<()> = Mutex::new(());

/// Exclusive use of the process-global options maps exercised by this fixture.
/// Other in-process tests that create options must use this same guard.
pub(crate) fn global_options_guard() -> MutexGuard<'static, ()> {
    LOG_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub(crate) fn try_global_options_guard() -> Option<MutexGuard<'static, ()>> {
    match LOG_LOCK.try_lock() {
        Ok(guard) => Some(guard),
        Err(TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    }
}

/// Exclusive use of the message log: empty, counting from a chosen number, and
/// with `message-limit` set. A poisoned lock would only hide the failure that
/// poisoned it, so the guard is taken either way.
///
/// Every sink that records a server message needs this same exclusive setup, so
/// tests for those sinks take it from here rather than installing a second copy
/// of the process-wide server options.
pub(crate) struct MessageLog {
    _guard: MutexGuard<'static, ()>,
}

impl MessageLog {
    pub(crate) unsafe fn new(limit: ::core::ffi::c_longlong, first_number: u_int) -> Self {
        let guard = global_options_guard();

        assert!(
            global_options.is_null(),
            "another test left server options behind",
        );
        global_options = options_create(::core::ptr::null_mut());
        let entry = options_search(c"message-limit".as_ptr());
        assert!(!entry.is_null(), "message-limit is not a known option");
        assert!(!options_default(global_options, entry).is_null());

        (*(&raw mut MESSAGE_LOG)).clear();
        MESSAGE_NEXT = first_number;

        let log = Self { _guard: guard };
        log.set_limit(limit);
        log
    }

    fn set_limit(&self, limit: ::core::ffi::c_longlong) {
        unsafe { options_set_number(global_options, c"message-limit".as_ptr(), limit) };
    }

    /// The stored messages as the bytes and numbers a reader sees, oldest first.
    pub(crate) fn stored(&self) -> Vec<(Vec<u8>, u_int)> {
        unsafe { &*(&raw const MESSAGE_LOG) }
            .iter()
            .map(|message| (message.text.as_bytes().to_vec(), message.number))
            .collect()
    }

    /// The same messages in the order `show-messages` prints them.
    fn newest_first(&self) -> Vec<(Vec<u8>, u_int)> {
        unsafe { server_messages_newest_first() }
            .map(|message| (message.text.as_bytes().to_vec(), message.number))
            .collect()
    }

    fn add(&self, text: &[u8]) {
        unsafe { server_add_message(|message| message.bytes(text)) };
    }
}

impl Drop for MessageLog {
    fn drop(&mut self) {
        unsafe {
            (*(&raw mut MESSAGE_LOG)).clear();
            MESSAGE_NEXT = 0;
            options_free(global_options);
            global_options = ::core::ptr::null_mut();
        }
    }
}

fn owned(text: &[u8], number: u_int) -> (Vec<u8>, u_int) {
    (text.to_vec(), number)
}

#[test]
fn messages_are_stored_oldest_first_and_read_back_newest_first() {
    let log = unsafe { MessageLog::new(1000, 0) };

    log.add(b"first");
    log.add(b"second");
    log.add(b"third");

    assert_eq!(
        log.stored(),
        vec![owned(b"first", 0), owned(b"second", 1), owned(b"third", 2)],
    );
    assert_eq!(
        log.newest_first(),
        vec![owned(b"third", 2), owned(b"second", 1), owned(b"first", 0)],
    );
}

/// The number is the running counter, not a position, so it keeps growing while
/// the limit keeps the log short.
#[test]
fn the_limit_keeps_the_newest_messages_and_their_own_numbers() {
    let log = unsafe { MessageLog::new(3, 0) };

    for text in [b"a", b"b", b"c", b"d", b"e"] {
        log.add(text);
    }

    assert_eq!(
        log.stored(),
        vec![owned(b"c", 2), owned(b"d", 3), owned(b"e", 4)],
    );
}

/// A limit of zero covers nothing, so it drops the message that was just added
/// as well. The comparison is `msg_num + limit >= message_next` against a
/// counter that has already been advanced past the new message, so this is the
/// fixed C tmux behaviour rather than a rounding choice made here.
#[test]
fn a_zero_limit_keeps_nothing_including_the_new_message() {
    let log = unsafe { MessageLog::new(0, 0) };

    log.add(b"dropped");

    assert!(log.stored().is_empty(), "a zero limit kept a message");
}

#[test]
fn a_limit_of_one_keeps_only_the_newest_message() {
    let log = unsafe { MessageLog::new(1, 0) };

    log.add(b"older");
    log.add(b"newest");

    assert_eq!(log.stored(), vec![owned(b"newest", 1)]);
}

/// The limit is read on every add, so lowering it takes effect at the next
/// message rather than at the next server start.
#[test]
fn a_changed_limit_applies_to_the_next_message() {
    let log = unsafe { MessageLog::new(3, 0) };
    log.add(b"a");
    log.add(b"b");
    log.add(b"c");
    assert_eq!(log.stored().len(), 3);

    log.set_limit(1);
    log.add(b"d");

    assert_eq!(log.stored(), vec![owned(b"d", 3)]);
}

/// Across the `u_int` wrap the comparison wraps with it, which briefly empties
/// the log even though the limit has not changed. This is odd but it is what
/// the fixed C tmux does, and `message_number` is user visible, so it is pinned
/// here rather than quietly corrected.
#[test]
fn the_limit_comparison_wraps_with_the_counter() {
    let log = unsafe { MessageLog::new(3, u_int::MAX - 1) };

    // (MAX - 1) + 3 wraps to 1, which is not >= MAX, so the new message goes.
    log.add(b"before wrap");
    assert!(
        log.stored().is_empty(),
        "the wrapped comparison kept a message it drops in C",
    );

    // Now the counter itself wraps to 0 and the sum lands ahead of it again.
    log.add(b"at wrap");
    assert_eq!(log.stored(), vec![owned(b"at wrap", u_int::MAX)]);

    log.add(b"after wrap");
    assert_eq!(
        log.stored(),
        vec![owned(b"at wrap", u_int::MAX), owned(b"after wrap", 0)],
    );
}

/// The message is an arbitrary byte string: it reached the log through `%s`,
/// which never required UTF-8.
#[test]
fn a_message_keeps_its_raw_bytes() {
    let log = unsafe { MessageLog::new(1000, 0) };

    log.add(b"broken \xff\xfe utf-8");

    assert_eq!(log.stored(), vec![owned(b"broken \xff\xfe utf-8", 0)]);
}

/// `xvasprintf` produced a C string and every reader still formats it with
/// `%s`, so a message ends at its first NUL rather than carrying bytes no
/// reader could reach.
#[test]
fn a_message_ends_at_its_first_nul() {
    let log = unsafe { MessageLog::new(1000, 0) };

    log.add(b"visible\0hidden");

    assert_eq!(log.stored(), vec![owned(b"visible", 0)]);
}

/// `show-messages` prints the timestamp, so each message has to carry the time
/// it was recorded rather than a zeroed field.
#[test]
fn a_message_records_when_it_arrived() {
    let log = unsafe { MessageLog::new(1000, 0) };
    let mut before = timeval {
        tv_sec: 0,
        tv_usec: 0,
    };
    unsafe { gettimeofday(&raw mut before, NULL) };

    log.add(b"timed");

    let recorded = unsafe { &*(&raw const MESSAGE_LOG) }[0].time;
    assert!(
        recorded.tv_sec >= before.tv_sec,
        "message time {} predates the call at {}",
        recorded.tv_sec,
        before.tv_sec,
    );
}

/// Bytes the child's message carries. The length is odd and unusual so no
/// unrelated allocation in the child matches the message reservation.
const MESSAGE_SIZE: usize = 6151;

const CHILD_ENV: &str = "SOMA_SERVER_MESSAGE_ALLOC_FAILURE_CHILD";
const CHILD_TEST: &str = "app::server::server_message_tests::allocation_failure_child";
const LOG_PREFIX: &str = "tmux-server-message-allocation-";
const PROCEEDED: &str = "proceeded";

/// Bytes the interposer refuses to make the log reservation fail. An empty
/// `VecDeque` reserves a whole first block, so the size is measured rather than
/// assumed.
fn log_reserve_malloc_size() -> usize {
    let mut probe = VecDeque::<MessageEntry>::new();
    probe
        .try_reserve(1)
        .expect("probe reserve for the empty message log");
    probe
        .capacity()
        .checked_mul(size_of::<MessageEntry>())
        .expect("message log reserve size overflow")
}

#[test]
fn message_allocation_failure_exits_like_fatal() {
    // `xvasprintf` is what the fixed C tmux reported for this same failure.
    prove_fatal(
        "server-message",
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
        "server-message-nul",
        MESSAGE_SIZE + 1,
        "fatal: Cannot allocate memory: xvasprintf",
    );
}

#[test]
fn log_allocation_failure_exits_like_fatal() {
    // `xcalloc` allocated the entry here, and reported the bytes it asked for.
    prove_fatal(
        "server-message-log",
        log_reserve_malloc_size(),
        &format!(
            "fatal: Cannot allocate memory: xcalloc: allocating {} bytes",
            size_of::<MessageEntry>()
        ),
    );
}

/// Negative control: the same child and the same payload with only the refused
/// reservation removed. The message is then stored, so the fatal exits above
/// are attributable to the injected failure rather than to the payload or the
/// harness.
#[test]
fn adding_a_message_succeeds_without_the_injected_failure() {
    let run_root = new_run_root("server-message-control");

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
        "control child never stored its message",
    );

    std::fs::remove_dir_all(&run_root).expect("failed to clean the message allocation directory");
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
        "{case} stored a message after a refused allocation",
    );

    std::fs::remove_dir_all(&run_root).expect("failed to clean the message allocation directory");
}

#[test]
fn allocation_failure_child() {
    if std::env::var_os(CHILD_ENV).is_none() {
        return;
    }
    // `fatal` reports to the log file rather than to a standard stream.
    unsafe {
        log_add_level();
        log_open(c"server-message-allocation".as_ptr());
    }

    let log = unsafe { MessageLog::new(1000, 0) };

    // The payload is built with spare capacity, before arming, so neither its
    // own buffer nor its length can be confused with the reservations under
    // test.
    let mut text = Vec::with_capacity(2 * MESSAGE_SIZE);
    text.resize(MESSAGE_SIZE, b'x');

    arm_interposer();
    log.add(&text);

    assert_eq!(
        log.stored(),
        vec![owned(&text, 0)],
        "the message did not reach the log",
    );
    std::fs::write(PROCEEDED, b"1").expect("failed to record message allocation progress");
}
