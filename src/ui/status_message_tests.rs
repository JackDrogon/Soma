//! Who owns a status-line message, and what "no message" means.
//!
//! The message used to be a `char *` the client both pointed at and freed, so
//! NULL meant no message and a non-NULL empty string meant an empty message.
//! The native owner preserves that distinction for exactly as long as the client
//! shows the message. These cases pin that
//! distinction, the raw bytes a message may carry, and the release points.
//!
//! The client here is allocated the way the server allocates one, minus
//! everything showing a message does not read. `delay` is `0` throughout: a
//! message that never expires is the only case that needs neither a session to
//! read `display-time` from nor a running event loop to arm a deadline. The
//! expiry path is not directly asserted by these tests or the existing PTY evidence.
//!
//! Allocation failure ends the process, so those cases go through the shared
//! [`crate::platform::alloc_failure_harness`] instead of being observed here.

use std::ffi::{CStr, CString};
use std::mem::MaybeUninit;

use crate::app::log::{log_add_level, log_open};
use crate::app::server::server_message_tests::MessageLog;
use crate::app::tmux::{global_options, global_s_options};
use crate::config::options::{options_create, options_default, options_free, options_search};
use crate::platform::alloc_failure_harness::{
    arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root,
    run_child,
};
use crate::terminal::tty::tty;

use super::*;

/// Gives one option its table default in an already-created set.
unsafe fn default_option(set: *mut options, name: &CStr) {
    let entry = options_search(name.as_ptr());
    assert!(!entry.is_null(), "{name:?} is not a known option");
    assert!(!options_default(set, entry).is_null());
}

/// The options the status line reads beyond the message log's own.
///
/// `status` decides how tall the pushed message screen is, and it is read from
/// the session options because this client has no session; `extended-keys` is
/// read by every screen this creates.
struct StatusOptions;

impl StatusOptions {
    unsafe fn install() -> Self {
        assert!(
            global_s_options.is_null(),
            "another test left session options behind",
        );
        global_s_options = options_create(::core::ptr::null_mut());
        default_option(global_s_options, c"status");
        default_option(global_options, c"extended-keys");
        Self
    }
}

impl Drop for StatusOptions {
    fn drop(&mut self) {
        unsafe {
            options_free(global_s_options);
            global_s_options = ::core::ptr::null_mut();
        }
    }
}

/// A client that can show a message, and the process-wide state showing one
/// reads. Dropping it tears the client down the way the server does, which is
/// also where a message the test left behind has to be released.
struct MessageClient {
    storage: Box<MaybeUninit<client>>,
    /// Owns the bytes `(*c).name` points at.
    _name: CString,
    _status_options: StatusOptions,
    log: MessageLog,
}

impl MessageClient {
    fn new(name: &str) -> Self {
        let log = unsafe { MessageLog::new(1000, 0) };
        let status_options = unsafe { StatusOptions::install() };

        let name = CString::new(name).expect("client name with an interior NUL");
        let mut storage = Box::<MaybeUninit<client>>::new(MaybeUninit::zeroed());
        unsafe {
            let c = storage.as_mut_ptr();
            std::ptr::addr_of_mut!((*c).tty).write(tty::new());
            std::ptr::addr_of_mut!((*c).message_string).write(None);
            (*c).fd = -1;
            (*c).name = name.as_ptr();
            status_init(c);
        }

        Self {
            storage,
            _name: name,
            _status_options: status_options,
            log,
        }
    }

    fn pointer(&mut self) -> *mut client {
        self.storage.as_mut_ptr()
    }

    /// The message this client is showing, as the bytes a reader sees, or
    /// `None` when it is showing none.
    fn shown(&self) -> Option<Vec<u8>> {
        unsafe { (*self.storage.as_ptr()).message_string.as_ref() }
            .map(|message| message.as_bytes().to_vec())
    }

    fn tty_flags(&self) -> ::core::ffi::c_int {
        unsafe { (*self.storage.as_ptr()).tty.flags }
    }

    /// How many owners the status line has: the message pushes one screen and
    /// has to pop exactly that one back.
    fn screen_references(&self) -> ::core::ffi::c_int {
        unsafe { (*self.storage.as_ptr()).status.references }
    }

    /// What the server log recorded, oldest first.
    fn logged(&self) -> Vec<Vec<u8>> {
        self.log
            .stored()
            .into_iter()
            .map(|(text, _number)| text)
            .collect()
    }

    fn show(&mut self, build: impl FnOnce(&mut ByteWriter)) {
        unsafe { status_message_set(self.pointer(), 0, 0, 0, 0, build) };
    }
}

impl Drop for MessageClient {
    fn drop(&mut self) {
        unsafe {
            let c = self.storage.as_mut_ptr();
            status_message_clear(c);
            status_free(c);
        }
    }
}

/// The message is an arbitrary byte string: it reached the status line through
/// `%s`, which never required UTF-8.
#[test]
fn a_message_keeps_its_raw_bytes() {
    let mut client = MessageClient::new("raw-bytes");

    client.show(|message| message.bytes(b"broken \xff\xfe utf-8"));

    assert_eq!(
        client.shown().as_deref(),
        Some(&b"broken \xff\xfe utf-8"[..]),
    );
}

/// `xvasprintf` produced a C string and the status line still draws it with
/// `%s`, so a message ends at its first NUL rather than carrying bytes no
/// reader could reach.
#[test]
fn a_message_ends_at_its_first_nul() {
    let mut client = MessageClient::new("first-nul");

    client.show(|message| message.bytes(b"visible\0hidden"));

    assert_eq!(client.shown().as_deref(), Some(&b"visible"[..]));
}

/// Preserve the old non-NULL empty string: a client showing an empty message
/// is still showing a message rather than the normal status.
#[test]
fn an_empty_message_is_still_a_message() {
    let mut client = MessageClient::new("empty");
    assert_eq!(client.shown(), None, "a new client is showing a message");

    client.show(|_message| {});

    assert_eq!(client.shown().as_deref(), Some(&b""[..]));
}

/// Showing a message freezes the terminal under it, and clearing it hands the
/// terminal back and releases the message.
#[test]
fn clearing_a_message_releases_it_and_the_terminal() {
    let mut client = MessageClient::new("clear");
    client.show(|message| message.bytes(b"shown"));
    assert_eq!(
        client.tty_flags() & (TTY_FREEZE | TTY_NOCURSOR),
        TTY_FREEZE | TTY_NOCURSOR
    );
    assert_eq!(client.screen_references(), 1);

    unsafe { status_message_clear(client.pointer()) };

    assert_eq!(client.shown(), None);
    assert_eq!(client.tty_flags() & (TTY_FREEZE | TTY_NOCURSOR), 0);
    assert_eq!(client.screen_references(), 0);
}

/// Every key press clears the message first, so clearing one that is not there
/// has to stay free -- in particular it must not pop a screen nobody pushed.
#[test]
fn clearing_without_a_message_changes_nothing() {
    let mut client = MessageClient::new("clear-idle");
    let references = client.screen_references();

    unsafe { status_message_clear(client.pointer()) };

    assert_eq!(client.shown(), None);
    assert_eq!(client.screen_references(), references);
    assert_eq!(client.tty_flags(), 0);
}

/// A new message replaces the one before it, which is released rather than
/// leaked, and the screen it pushed is popped before the new one pushes again.
#[test]
fn a_message_replaces_the_one_before_it() {
    let mut client = MessageClient::new("replace");

    client.show(|message| message.bytes(b"first"));
    client.show(|message| message.bytes(b"second"));

    assert_eq!(client.shown().as_deref(), Some(&b"second"[..]));
    assert_eq!(client.screen_references(), 1);
}

/// A zero delay leaves the existing key policy unchanged, ignoring the newly
/// supplied `ignore_keys` value. This fresh client starts with keys enabled.
#[test]
fn a_message_that_never_expires_still_accepts_keys() {
    let mut client = MessageClient::new("ignore-keys");

    unsafe {
        status_message_set(client.pointer(), 0, 0, 1, 0, |message| {
            message.bytes(b"stays")
        })
    };

    assert_eq!(unsafe { (*client.pointer()).message_ignore_keys }, 0);
}

/// `no_freeze` is the one caller-selected part of the terminal state: the
/// cursor is hidden either way, but the pane under the message keeps running
/// visibly.
#[test]
fn a_message_can_leave_the_terminal_unfrozen() {
    let mut client = MessageClient::new("no-freeze");

    unsafe {
        status_message_set(client.pointer(), 0, 0, 0, 1, |message| {
            message.bytes(b"live")
        })
    };

    assert_eq!(client.tty_flags() & TTY_FREEZE, 0);
    assert_eq!(client.tty_flags() & TTY_NOCURSOR, TTY_NOCURSOR);
}

/// The server log names the client the message was shown to.
#[test]
fn a_shown_message_is_recorded_against_its_client() {
    let mut client = MessageClient::new("named");

    client.show(|message| message.bytes(b"hello"));

    assert_eq!(client.logged(), vec![b"named message: hello".to_vec()]);
}

/// A message with no client to show it to is only recorded, under the prefix
/// the fixed C path used.
#[test]
fn a_message_without_a_client_is_only_recorded() {
    let log = unsafe { MessageLog::new(1000, 0) };

    unsafe {
        status_message_set(::core::ptr::null_mut(), 0, 0, 0, 0, |message| {
            message.bytes(b"no client")
        })
    };

    assert_eq!(
        log.stored(),
        vec![(b"message: no client".to_vec(), 0 as u_int)],
    );
}

/// Bytes the child's message carries. The length is odd and unusual so no
/// unrelated allocation in the child matches the message reservation.
const MESSAGE_SIZE: usize = 6143;

const CHILD_ENV: &str = "SOMA_STATUS_MESSAGE_ALLOC_FAILURE_CHILD";
const CHILD_TEST: &str = "ui::status::status_message_tests::allocation_failure_child";
const LOG_PREFIX: &str = "tmux-status-message-allocation-";
const PROCEEDED: &str = "proceeded";

/// Building the message is the first of the two allocations that replaced
/// `xvasprintf`, and it reports what `xvasprintf` reported.
#[test]
fn message_allocation_failure_exits_like_fatal() {
    prove_fatal(
        "status-message",
        MESSAGE_SIZE,
        "fatal: Cannot allocate memory: xvasprintf",
    );
}

/// The second: the assembled bytes are copied into an independent
/// NUL-terminated buffer, which is the one the client goes on to own.
#[test]
fn nul_buffer_allocation_failure_exits_like_fatal() {
    prove_fatal(
        "status-message-nul",
        MESSAGE_SIZE + 1,
        "fatal: Cannot allocate memory: xvasprintf",
    );
}

/// Negative control: the same child and the same payload with only the refused
/// reservation removed, so the fatal exits above are attributable to the
/// injected failure rather than to the payload or the harness.
#[test]
fn showing_a_message_succeeds_without_the_injected_failure() {
    let run_root = new_run_root("status-message-control");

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
        "control child never recorded its message",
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
        "{case} recorded a message after a refused allocation",
    );

    std::fs::remove_dir_all(&run_root).expect("failed to clean the message allocation directory");
}

/// The child shows one large message to no client, which is the shortest path
/// through both message allocations.
#[test]
fn allocation_failure_child() {
    if std::env::var_os(CHILD_ENV).is_none() {
        return;
    }
    // `fatal` reports to the log file rather than to a standard stream.
    unsafe {
        log_add_level();
        log_open(c"status-message-allocation".as_ptr());
    }

    let log = unsafe { MessageLog::new(1000, 0) };

    // The payload is built with spare capacity, before arming, so neither its
    // own buffer nor its length can be confused with the reservations under
    // test.
    let mut text = Vec::with_capacity(2 * MESSAGE_SIZE);
    text.resize(MESSAGE_SIZE, b'x');

    arm_interposer();
    unsafe {
        status_message_set(::core::ptr::null_mut(), 0, 0, 0, 0, |message| {
            message.bytes(&text)
        })
    };

    let mut expected = b"message: ".to_vec();
    expected.extend_from_slice(&text);
    assert_eq!(
        log.stored(),
        vec![(expected, 0 as u_int)],
        "the message did not reach the server log",
    );
    std::fs::write(PROCEEDED, b"1").expect("failed to record message allocation progress");
}
