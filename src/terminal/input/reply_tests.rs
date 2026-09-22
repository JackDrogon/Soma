//! What the parser answers with, and when it is allowed to say it.
//!
//! A reply used to be a `char *` from `xvasprintf` that `input_reply` either
//! wrote to the pane or parked on a queued request until the requests ahead of
//! it were answered. The native builder has to keep both halves of that: the
//! exact bytes of every fixed escape sequence, and the order and ownership of a
//! deferred one.
//!
//! The cases drive a real parser whose replies are captured instead of written
//! to a pane, which is the same context popups already parse in. Allocation
//! failure ends the process, so it goes through the shared
//! [`crate::platform::alloc_failure_harness`] rather than being observed here.

use crate::app::core::CoreState;
use crate::app::log::{log_add_level, log_open};
use crate::app::server::server_message_tests::MessageLog;
use crate::app::tmux::global_options;
use crate::config::options::{options_default, options_search};
use crate::platform::alloc_failure_harness::{
    arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root,
    run_child,
};
use crate::terminal::screen::{screen, screen_free, screen_init};

use super::{
    colour_join_rgb, getversion, input_ctx, input_end_type, input_free, input_init_bytes,
    input_make_request, input_osc_colour_reply, input_parse_screen, input_reply,
    input_request_timer_callback, input_request_type, input_take_replies,
};

/// A parser with no pane, whose replies stay in the context so a case can read
/// exactly what the terminal would have received.
struct ReplyFixture {
    context: *mut input_ctx,
    screen: screen,
    core: Box<CoreState>,
    /// Exclusive use of the process-wide server options every screen reads.
    _options: MessageLog,
}

impl ReplyFixture {
    unsafe fn new() -> Self {
        let options = MessageLog::new(1000, 0);
        let entry = options_search(c"extended-keys".as_ptr());
        assert!(!entry.is_null(), "extended-keys is not a known option");
        assert!(!options_default(global_options, entry).is_null());

        let mut screen = core::mem::zeroed();
        screen_init(&mut screen, 80, 24, 0);
        let core = Box::new(CoreState::new());
        let context = input_init_bytes(
            core.handle(),
            core::ptr::null_mut(),
            core::ptr::null_mut(),
            core::ptr::null_mut(),
        );
        Self {
            context,
            screen,
            core,
            _options: options,
        }
    }

    unsafe fn parse(&mut self, bytes: &[u8]) {
        input_parse_screen(
            self.context,
            &mut self.screen,
            None,
            core::ptr::null_mut(),
            bytes.as_ptr(),
            bytes.len(),
        );
    }

    /// The bytes written back so far, and clears them for the next step.
    unsafe fn replies(&mut self) -> Vec<u8> {
        input_take_replies(self.context)
    }

    unsafe fn free(self) {
        let ReplyFixture {
            context,
            mut screen,
            core,
            _options,
        } = self;
        input_free(context);
        screen_free(&mut screen);
        assert_eq!(core.handle().input_context_count(), 0);
        assert_eq!(core.handle().deadline_count(), 0);
    }
}

#[test]
fn every_immediate_reply_keeps_its_fixed_escape_sequence() {
    let runtime = crate::runtime::build_current_thread().expect("failed to build test runtime");
    let _entered = runtime.enter();
    let mut fixture = unsafe { ReplyFixture::new() };

    let mut version = b"\x1BP>|tmux ".to_vec();
    version.extend_from_slice(unsafe { core::ffi::CStr::from_ptr(getversion()) }.to_bytes());
    version.extend_from_slice(b"\x1B\\");

    for (request, expected) in [
        // Primary and secondary device attributes: fixed literals.
        (&b"\x1B[c"[..], &b"\x1B[?1;2c"[..]),
        (&b"\x1B[>c"[..], &b"\x1B[>84;0;0c"[..]),
        // Device status: literal, then the one-based cursor position.
        (&b"\x1B[5n"[..], &b"\x1B[0n"[..]),
        (&b"\x1B[6n"[..], &b"\x1B[1;1R"[..]),
        // DECRQM for insert mode, which this screen does not have set.
        (&b"\x1B[4$p"[..], &b"\x1B[4;2$y"[..]),
        // Window operations report the screen in cells.
        (&b"\x1B[18t"[..], &b"\x1B[8;24;80t"[..]),
        (&b"\x1B[19t"[..], &b"\x1B[9;24;80t"[..]),
        // XTVERSION embeds a C string.
        (&b"\x1B[>q"[..], &version[..]),
        // DECRQSS: too short to be a cursor style request, then one that is,
        // for the cursor style set just before it.
        (&b"\x1BP$qm\x1B\\"[..], &b"\x1BP0$r\x1B\\"[..]),
        (&b"\x1B[2 q\x1BP$q q\x1B\\"[..], &b"\x1BP1$r q2 q\x1B\\"[..]),
    ] {
        unsafe { fixture.parse(request) };
        assert_eq!(
            unsafe { fixture.replies() },
            expected.to_vec(),
            "unexpected reply to {request:?}",
        );
    }

    unsafe { fixture.free() };
}

/// The OSC colour replies are the only ones with a repeated hexadecimal
/// conversion and an optional palette index, and they are reached from a client
/// answer rather than from the byte stream.
#[test]
fn osc_colour_replies_keep_their_hex_and_terminator() {
    let runtime = crate::runtime::build_current_thread().expect("failed to build test runtime");
    let _entered = runtime.enter();
    let mut fixture = unsafe { ReplyFixture::new() };
    let colour = unsafe { colour_join_rgb(0x0a, 0xb0, 0xff) };

    unsafe {
        input_osc_colour_reply(
            fixture.context,
            0,
            4,
            3,
            colour,
            input_end_type::INPUT_END_ST,
        );
    }
    assert_eq!(
        unsafe { fixture.replies() },
        b"\x1B]4;3;rgb:0a0a/b0b0/ffff\x1B\\".to_vec(),
    );

    unsafe {
        input_osc_colour_reply(
            fixture.context,
            0,
            11,
            -1,
            colour,
            input_end_type::INPUT_END_BEL,
        );
    }
    assert_eq!(
        unsafe { fixture.replies() },
        b"\x1B]11;rgb:0a0a/b0b0/ffff\x07".to_vec(),
    );

    unsafe { fixture.free() };
}

#[test]
fn replies_wait_behind_an_outstanding_request_and_drain_in_order() {
    let runtime = crate::runtime::build_current_thread().expect("failed to build test runtime");
    let _entered = runtime.enter();
    let mut fixture = unsafe { ReplyFixture::new() };

    // A palette request the terminal has not answered yet. Everything replied
    // to after it has to wait, or it would overtake that answer.
    let outstanding =
        unsafe { input_make_request(fixture.context, input_request_type::INPUT_REQUEST_PALETTE) };
    unsafe {
        fixture.parse(b"\x1B[c");
        fixture.parse(b"\x1B[5n");
    }
    assert_eq!(unsafe { (*fixture.context).request_count }, 3);
    assert!(
        unsafe { fixture.replies() }.is_empty(),
        "a reply overtook the outstanding request",
    );

    // Time out every request, which is what releases the queued replies when
    // the terminal never answers.
    let mut request = unsafe { (*fixture.context).requests.tqh_first };
    while !request.is_null() {
        unsafe {
            (*request).t = 0;
            request = (*request).entry.tqe_next;
        }
    }
    unsafe {
        input_request_timer_callback(0, 0, fixture.context.cast());
    }

    assert_eq!(
        unsafe { fixture.replies() },
        b"\x1B[?1;2c\x1B[0n".to_vec(),
        "queued replies left in the wrong order",
    );
    assert_eq!(unsafe { (*fixture.context).request_count }, 0);
    assert!(unsafe { (*fixture.context).requests.tqh_first }.is_null());
    let _ = outstanding;

    unsafe { fixture.free() };
}

#[test]
fn a_parser_that_goes_away_releases_the_replies_it_was_holding() {
    let runtime = crate::runtime::build_current_thread().expect("failed to build test runtime");
    let _entered = runtime.enter();
    let mut fixture = unsafe { ReplyFixture::new() };

    unsafe { input_make_request(fixture.context, input_request_type::INPUT_REQUEST_PALETTE) };
    unsafe { fixture.parse(b"\x1B[c") };
    assert_eq!(unsafe { (*fixture.context).request_count }, 2);
    assert!(unsafe { fixture.replies() }.is_empty());

    // The queued reply is never sent, and its owner ends with the parser.
    unsafe { fixture.free() };
}

/// Bytes the child's reply carries. The length is odd and unusual so no
/// unrelated allocation in the child matches a reservation under test.
const REPLY_SIZE: usize = 6143;

const CHILD_ENV: &str = "SOMA_INPUT_REPLY_ALLOC_FAILURE_CHILD";
const CHILD_TEST: &str = "terminal::input::reply_tests::allocation_failure_child";
const LOG_PREFIX: &str = "tmux-input-reply-allocation-";
const PROCEEDED: &str = "proceeded";

/// Building the reply is the first of the two allocations that replaced
/// `xvasprintf`, and it reports what `xvasprintf` reported.
#[test]
fn reply_allocation_failure_exits_like_fatal() {
    prove_fatal("input-reply", REPLY_SIZE);
}

/// The second: the assembled bytes are copied into the NUL-terminated buffer
/// the reply goes on to own.
#[test]
fn reply_nul_buffer_allocation_failure_exits_like_fatal() {
    prove_fatal("input-reply-nul", REPLY_SIZE + 1);
}

/// Negative control: the same child and the same payload with only the refused
/// reservation removed, so the fatal exits above are attributable to the
/// injected failure rather than to the payload or the harness.
#[test]
fn replying_succeeds_without_the_injected_failure() {
    let run_root = new_run_root("input-reply-control");

    let output = run_child(&run_root, CHILD_ENV, CHILD_TEST, REPLY_SIZE, None);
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
        "control child never sent its reply",
    );

    std::fs::remove_dir_all(&run_root).expect("failed to clean the reply allocation directory");
}

fn prove_fatal(case: &str, fail_size: usize) {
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
    assert_timestamped_fatal(&log, "fatal: Cannot allocate memory: xvasprintf");
    assert!(
        !run_root.join(PROCEEDED).exists(),
        "{case} sent a reply after a refused allocation",
    );

    std::fs::remove_dir_all(&run_root).expect("failed to clean the reply allocation directory");
}

/// The child answers one parser with a single large reply, which is the
/// shortest path through both reply allocations.
#[test]
fn allocation_failure_child() {
    if std::env::var_os(CHILD_ENV).is_none() {
        return;
    }
    // `fatal` reports to the log file rather than to a standard stream.
    unsafe {
        log_add_level();
        log_open(c"input-reply-allocation".as_ptr());
    }

    let core = Box::new(CoreState::new());
    let context = unsafe {
        input_init_bytes(
            core.handle(),
            core::ptr::null_mut(),
            core::ptr::null_mut(),
            core::ptr::null_mut(),
        )
    };

    // The payload is built with spare capacity, before arming, so neither its
    // own buffer nor its length can be confused with the reservations under
    // test.
    let mut payload = Vec::with_capacity(2 * REPLY_SIZE);
    payload.resize(REPLY_SIZE, b'x');

    arm_interposer();
    unsafe { input_reply(context, false, |reply| reply.bytes(&payload)) };

    assert_eq!(
        unsafe { input_take_replies(context) },
        payload,
        "the reply did not reach the parser's sink",
    );
    std::fs::write(PROCEEDED, b"1").expect("failed to record reply allocation progress");
}
