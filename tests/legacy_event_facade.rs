#![feature(c_variadic)]
#![feature(extern_types)]

extern crate soma;

use std::ffi::c_void;
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::process::Command;

use core::ffi::{VaList, c_char, c_int, c_short, c_uchar};
use soma::src::proc::{
    EV_PERSIST, EV_READ, EV_SIGNAL, EVLOOP_ONCE, SIGUSR1, event, timeval,
};

type DataCallback =
    Option<unsafe extern "C" fn(*mut LocalBufferevent, *mut c_void)>;
type BuffereventEventCallback = Option<
    unsafe extern "C" fn(*mut LocalBufferevent, c_short, *mut c_void),
>;
type EventCallback =
    Option<unsafe extern "C" fn(c_int, c_short, *mut c_void)>;

const EV_TIMEOUT: c_int = 0x01;
const EVLOOP_NONBLOCK: c_int = 0x02;

unsafe extern "C" {
    type LocalEventBase;
    type LocalEvbuffer;
    type LocalBufferevent;

    #[link_name = "soma_legacy_event_init"]
    fn facade_event_init() -> *mut LocalEventBase;
    #[link_name = "soma_legacy_event_loop"]
    fn facade_event_loop(flags: c_int) -> c_int;
    #[link_name = "soma_legacy_event_set"]
    fn facade_event_set(
        event: *mut event,
        fd: c_int,
        events: c_short,
        callback: EventCallback,
        argument: *mut c_void,
    );
    #[link_name = "soma_legacy_event_add"]
    fn facade_event_add(event: *mut event, timeout: *const timeval) -> c_int;
    #[link_name = "soma_legacy_event_del"]
    fn facade_event_del(event: *mut event) -> c_int;
    #[link_name = "soma_legacy_event_release"]
    fn facade_event_release(event: *mut event);
    #[link_name = "soma_legacy_event_active"]
    fn facade_event_active(event: *mut event, result: c_int, calls: c_short);
    #[link_name = "soma_legacy_event_pending"]
    fn facade_event_pending(
        event: *const event,
        events: c_short,
        timeout: *mut timeval,
    ) -> c_int;
    #[link_name = "soma_legacy_event_initialized"]
    fn facade_event_initialized(event: *const event) -> c_int;
    #[link_name = "soma_legacy_evbuffer_new"]
    fn facade_evbuffer_new() -> *mut LocalEvbuffer;
    #[link_name = "soma_legacy_evbuffer_free"]
    fn facade_evbuffer_free(buffer: *mut LocalEvbuffer);
    #[link_name = "soma_legacy_evbuffer_add"]
    fn facade_evbuffer_add(
        buffer: *mut LocalEvbuffer,
        data: *const c_void,
        length: usize,
    ) -> c_int;
    #[link_name = "soma_legacy_evbuffer_add_printf"]
    fn facade_evbuffer_add_printf(
        buffer: *mut LocalEvbuffer,
        format: *const c_char,
        ...
    ) -> c_int;
    #[link_name = "soma_legacy_evbuffer_add_vprintf"]
    fn facade_evbuffer_add_vprintf(
        buffer: *mut LocalEvbuffer,
        format: *const c_char,
        arguments: VaList,
    ) -> c_int;
    #[link_name = "soma_legacy_evbuffer_get_length"]
    fn facade_evbuffer_get_length(buffer: *const LocalEvbuffer) -> usize;
    #[link_name = "soma_legacy_evbuffer_pullup"]
    fn facade_evbuffer_pullup(buffer: *mut LocalEvbuffer, size: isize) -> *mut c_uchar;
    #[link_name = "soma_legacy_evbuffer_drain"]
    fn facade_evbuffer_drain(buffer: *mut LocalEvbuffer, length: usize) -> c_int;
    #[link_name = "soma_legacy_bufferevent_new"]
    fn facade_bufferevent_new(
        fd: c_int,
        read_callback: DataCallback,
        write_callback: DataCallback,
        event_callback: BuffereventEventCallback,
        argument: *mut c_void,
    ) -> *mut LocalBufferevent;
    #[link_name = "soma_legacy_bufferevent_free"]
    fn facade_bufferevent_free(buffer_event: *mut LocalBufferevent);
    #[link_name = "soma_legacy_bufferevent_get_input"]
    fn facade_bufferevent_get_input(
        buffer_event: *mut LocalBufferevent,
    ) -> *mut LocalEvbuffer;
    #[link_name = "soma_legacy_bufferevent_get_output"]
    fn facade_bufferevent_get_output(
        buffer_event: *mut LocalBufferevent,
    ) -> *mut LocalEvbuffer;
    #[link_name = "soma_legacy_bufferevent_write"]
    fn facade_bufferevent_write(
        buffer_event: *mut LocalBufferevent,
        data: *const c_void,
        length: usize,
    ) -> c_int;
    #[link_name = "soma_legacy_bufferevent_enable"]
    fn facade_bufferevent_enable(
        buffer_event: *mut LocalBufferevent,
        events: c_short,
    ) -> c_int;
}

#[derive(Default)]
struct CallbackState {
    calls: usize,
    buffer_event: *mut c_void,
}

unsafe extern "C" fn local_read_callback(
    buffer_event: *mut LocalBufferevent,
    argument: *mut c_void,
) {
    let state = unsafe { &mut *argument.cast::<CallbackState>() };
    state.calls += 1;
    state.buffer_event = buffer_event.cast();
}

unsafe extern "C" fn count_event_callback(
    _fd: c_int,
    _events: c_short,
    argument: *mut c_void,
) {
    let calls = unsafe { &mut *argument.cast::<usize>() };
    *calls += 1;
}

struct CancelState {
    other: *mut event,
    first_calls: usize,
    other_calls: usize,
    delete_result: c_int,
}

unsafe extern "C" fn cancel_first_callback(
    _fd: c_int,
    _events: c_short,
    argument: *mut c_void,
) {
    let state = unsafe { &mut *argument.cast::<CancelState>() };
    state.first_calls += 1;
    state.delete_result = unsafe { facade_event_del(state.other) };
}

unsafe extern "C" fn cancel_other_callback(
    _fd: c_int,
    _events: c_short,
    argument: *mut c_void,
) {
    let state = unsafe { &mut *argument.cast::<CancelState>() };
    state.other_calls += 1;
}

struct SelfReleaseState {
    event: *mut event,
    calls: usize,
}

unsafe extern "C" fn self_release_callback(
    _fd: c_int,
    _events: c_short,
    argument: *mut c_void,
) {
    let state = unsafe { &mut *argument.cast::<SelfReleaseState>() };
    state.calls += 1;
    unsafe { facade_event_release(state.event) };
}

unsafe extern "C" fn self_freeing_read_callback(
    buffer_event: *mut LocalBufferevent,
    argument: *mut c_void,
) {
    let calls = unsafe { &mut *argument.cast::<usize>() };
    *calls += 1;
    unsafe { facade_bufferevent_free(buffer_event) };
}

unsafe extern "C" fn call_facade_vprintf(
    buffer: *mut LocalEvbuffer,
    format: *const c_char,
    mut arguments: ...,
) -> c_int {
    unsafe { facade_evbuffer_add_vprintf(buffer, format, arguments.clone()) }
}

unsafe fn buffer_bytes(buffer: *mut LocalEvbuffer) -> Vec<u8> {
    let length = unsafe { facade_evbuffer_get_length(buffer) };
    if length == 0 {
        return Vec::new();
    }
    let data = unsafe { facade_evbuffer_pullup(buffer, -1) };
    assert!(!data.is_null());
    unsafe { std::slice::from_raw_parts(data, length) }.to_vec()
}

fn run_isolated_child(test_name: &str, environment: &str, value: &str) {
    let test_executable = std::env::current_exe().expect("missing current test executable");
    let status = Command::new("/usr/bin/timeout")
        .args(["--signal=TERM", "--kill-after=1s", "5s"])
        .arg(test_executable)
        .args(["--exact", test_name, "--nocapture"])
        .env(environment, value)
        .status()
        .unwrap_or_else(|error| panic!("failed to launch isolated {value} test: {error}"));
    assert!(status.success(), "isolated {value} test failed: {status}");
}

#[test]
fn legacy_facade_contracts_in_private_process() {
    run_isolated_child(
        "legacy_facade_contract_child",
        "SOMA_LEGACY_FACADE_CHILD",
        "legacy-facade",
    );
}

#[test]
fn legacy_facade_contract_child() {
    if std::env::var_os("SOMA_LEGACY_FACADE_CHILD").is_none() {
        return;
    }

    unsafe {
        let buffer = facade_evbuffer_new();
        assert!(!buffer.is_null());
        assert_eq!(facade_evbuffer_add(buffer, std::ptr::null(), 0), 0);
        assert_eq!(facade_evbuffer_get_length(buffer), 0);

        let edge = [0_u8, 0xff, b'x'];
        assert_eq!(
            facade_evbuffer_add(buffer, edge.as_ptr().cast(), edge.len()),
            0
        );
        assert_eq!(buffer_bytes(buffer), edge);
        assert_eq!(facade_evbuffer_drain(buffer, usize::MAX), 0);
        assert_eq!(facade_evbuffer_get_length(buffer), 0);

        assert_eq!(
            facade_evbuffer_add_printf(
                buffer,
                b"%s:%d\0".as_ptr().cast(),
                b"value\0".as_ptr().cast::<c_char>(),
                42 as c_int,
            ),
            8
        );
        assert_eq!(
            call_facade_vprintf(
                buffer,
                b"/%04x\0".as_ptr().cast(),
                15 as c_int,
            ),
            5
        );
        assert_eq!(buffer_bytes(buffer), b"value:42/000f");
        facade_evbuffer_free(buffer);

        assert!(!facade_event_init().is_null());
        let (reader, mut writer) = UnixStream::pair().expect("failed to create socketpair");
        reader
            .set_nonblocking(true)
            .expect("failed to make reader nonblocking");
        writer
            .set_nonblocking(true)
            .expect("failed to make writer nonblocking");
        let mut callback_state = CallbackState::default();
        let buffer_event = facade_bufferevent_new(
            reader.as_raw_fd(),
            Some(local_read_callback),
            None,
            None,
            (&raw mut callback_state).cast(),
        );
        assert!(!buffer_event.is_null());

        let input = facade_bufferevent_get_input(buffer_event);
        let output = facade_bufferevent_get_output(buffer_event);
        assert!(!input.is_null());
        assert!(!output.is_null());
        assert_eq!(input, facade_bufferevent_get_input(buffer_event));
        assert_eq!(output, facade_bufferevent_get_output(buffer_event));
        assert_ne!(input.cast::<c_void>(), output.cast::<c_void>());

        assert_eq!(facade_bufferevent_write(buffer_event, b"z".as_ptr().cast(), 1), 0);
        assert_eq!(facade_evbuffer_get_length(output), 1);
        assert_eq!(buffer_bytes(output), b"z");

        assert_eq!(facade_bufferevent_enable(buffer_event, 0x02), 0);
        writer.write_all(b"r").expect("failed to prime read callback");
        assert_eq!(facade_event_loop(0x01), 0);
        assert_eq!(callback_state.calls, 1);
        assert_eq!(callback_state.buffer_event, buffer_event.cast());
        assert_eq!(buffer_bytes(input), b"r");

        facade_bufferevent_free(buffer_event);
    }
}

#[test]
fn legacy_event_lifetime_contracts_in_private_processes() {
    for case in [
        "disarm-release",
        "cancel-queued",
        "stale-token-fd-reuse",
        "callback-self-release",
        "signal-ncalls-self-release",
        "bufferevent-callback-self-free",
    ] {
        run_isolated_child(
            "legacy_event_lifetime_contract_child",
            "SOMA_LEGACY_LIFETIME_CASE",
            case,
        );
    }
}

#[test]
fn legacy_event_lifetime_contract_child() {
    let Some(case) = std::env::var_os("SOMA_LEGACY_LIFETIME_CASE") else {
        return;
    };
    let case = case
        .to_str()
        .expect("lifetime case name is not valid UTF-8");

    unsafe {
        assert!(!facade_event_init().is_null());
        match case {
            "disarm-release" => event_disarm_and_release_contract(),
            "cancel-queued" => queued_event_cancellation_contract(),
            "stale-token-fd-reuse" => stale_token_and_fd_reuse_contract(),
            "callback-self-release" => callback_self_release_contract(),
            "signal-ncalls-self-release" => signal_ncalls_self_release_contract(),
            "bufferevent-callback-self-free" => bufferevent_callback_self_free_contract(),
            _ => panic!("unknown lifetime case: {case}"),
        }
    }
}

unsafe fn event_disarm_and_release_contract() {
    let (reader, mut writer) = UnixStream::pair().expect("failed to create socketpair");
    reader
        .set_nonblocking(true)
        .expect("failed to make reader nonblocking");
    writer
        .set_nonblocking(true)
        .expect("failed to make writer nonblocking");

    let mut calls = 0_usize;
    let mut watched = event::default();
    unsafe {
        facade_event_set(
            &raw mut watched,
            reader.as_raw_fd(),
            EV_READ as c_short,
            Some(count_event_callback),
            (&raw mut calls).cast(),
        );
        assert_eq!(facade_event_initialized(&raw const watched), 1);
        assert_eq!(facade_event_add(&raw mut watched, std::ptr::null()), 0);
        assert_eq!(
            facade_event_pending(
                &raw const watched,
                EV_READ as c_short,
                std::ptr::null_mut(),
            ),
            EV_READ,
        );

        writer
            .write_all(b"cancelled")
            .expect("failed to prime disarmed event");
        assert_eq!(facade_event_del(&raw mut watched), 0);
        assert_eq!(facade_event_initialized(&raw const watched), 1);
        assert_eq!(
            facade_event_pending(
                &raw const watched,
                EV_READ as c_short,
                std::ptr::null_mut(),
            ),
            0,
        );
        assert_eq!(facade_event_loop(EVLOOP_NONBLOCK), 1);
        assert_eq!(calls, 0);

        facade_event_release(&raw mut watched);
        assert_eq!(watched.token.slot, 0);
        assert_eq!(watched.token.generation, 0);
        assert_eq!(facade_event_initialized(&raw const watched), 0);
        assert_eq!(facade_event_add(&raw mut watched, std::ptr::null()), -1);
        assert_eq!(facade_event_del(&raw mut watched), -1);
    }
}

unsafe fn queued_event_cancellation_contract() {
    let mut first = event::default();
    let mut other = event::default();
    let mut state = CancelState {
        other: &raw mut other,
        first_calls: 0,
        other_calls: 0,
        delete_result: -99,
    };

    unsafe {
        facade_event_set(
            &raw mut first,
            -1,
            0,
            Some(cancel_first_callback),
            (&raw mut state).cast(),
        );
        facade_event_set(
            &raw mut other,
            -1,
            0,
            Some(cancel_other_callback),
            (&raw mut state).cast(),
        );
        facade_event_active(&raw mut first, EV_TIMEOUT, 1);
        facade_event_active(&raw mut other, EV_TIMEOUT, 1);
        assert_eq!(state.first_calls, 0);
        assert_eq!(state.other_calls, 0);
        assert_eq!(facade_event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK), 0);
        assert_eq!(state.first_calls, 1);
        assert_eq!(state.other_calls, 0);
        assert_eq!(state.delete_result, 0);
        assert_eq!(facade_event_initialized(&raw const other), 1);
        assert_eq!(
            facade_event_pending(
                &raw const other,
                EV_TIMEOUT as c_short,
                std::ptr::null_mut(),
            ),
            0,
        );
        facade_event_release(&raw mut first);
        facade_event_release(&raw mut other);
    }
}

unsafe fn stale_token_and_fd_reuse_contract() {
    let (old_reader, mut old_writer) =
        UnixStream::pair().expect("failed to create old socketpair");
    old_reader
        .set_nonblocking(true)
        .expect("failed to make old reader nonblocking");
    old_writer
        .set_nonblocking(true)
        .expect("failed to make old writer nonblocking");
    let old_fd = old_reader.as_raw_fd();
    let mut old_calls = 0_usize;
    let mut old_event = event::default();

    unsafe {
        facade_event_set(
            &raw mut old_event,
            old_fd,
            EV_READ as c_short,
            Some(count_event_callback),
            (&raw mut old_calls).cast(),
        );
        assert_eq!(facade_event_add(&raw mut old_event, std::ptr::null()), 0);
    }
    let mut stale_event = old_event;
    old_writer
        .write_all(b"old")
        .expect("failed to prime old registration");
    unsafe { facade_event_release(&raw mut old_event) };
    assert_eq!(old_event.token.slot, 0);
    drop(old_reader);

    let (reused_reader, mut reused_writer) =
        UnixStream::pair().expect("failed to create reused socketpair");
    assert_eq!(reused_reader.as_raw_fd(), old_fd, "socket FD was not reused");
    reused_reader
        .set_nonblocking(true)
        .expect("failed to make reused reader nonblocking");
    reused_writer
        .set_nonblocking(true)
        .expect("failed to make reused writer nonblocking");
    let mut replacement_calls = 0_usize;
    let mut replacement = event::default();

    unsafe {
        facade_event_set(
            &raw mut replacement,
            reused_reader.as_raw_fd(),
            EV_READ as c_short,
            Some(count_event_callback),
            (&raw mut replacement_calls).cast(),
        );
        assert_eq!(stale_event.token.slot, replacement.token.slot);
        assert_ne!(stale_event.token.generation, replacement.token.generation);
        assert_eq!(facade_event_initialized(&raw const stale_event), 0);
        assert_eq!(facade_event_del(&raw mut stale_event), -1);
        facade_event_active(&raw mut stale_event, EV_READ, 1);
        facade_event_release(&raw mut stale_event);
        assert_eq!(facade_event_initialized(&raw const replacement), 1);
        assert_eq!(facade_event_add(&raw mut replacement, std::ptr::null()), 0);

        reused_writer
            .write_all(b"fresh")
            .expect("failed to prime reused registration");
        assert_eq!(facade_event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK), 0);
        assert_eq!(old_calls, 0);
        assert_eq!(replacement_calls, 1);
        facade_event_release(&raw mut replacement);
    }

    let _keep_old_peer_alive = old_writer;
}

unsafe fn callback_self_release_contract() {
    let mut watched = event::default();
    let mut state = SelfReleaseState {
        event: &raw mut watched,
        calls: 0,
    };

    unsafe {
        facade_event_set(
            &raw mut watched,
            -1,
            0,
            Some(self_release_callback),
            (&raw mut state).cast(),
        );
        facade_event_active(&raw mut watched, EV_TIMEOUT, 1);
        assert_eq!(state.calls, 0);
        assert_eq!(facade_event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK), 0);
        assert_eq!(state.calls, 1);
        assert_eq!(facade_event_initialized(&raw const watched), 0);
        assert_eq!(watched.token.slot, 0);
        assert_eq!(watched.token.generation, 0);
    }
}

unsafe fn signal_ncalls_self_release_contract() {
    let mut signal_event = event::default();
    let mut state = SelfReleaseState {
        event: &raw mut signal_event,
        calls: 0,
    };

    unsafe {
        facade_event_set(
            &raw mut signal_event,
            SIGUSR1,
            (EV_SIGNAL | EV_PERSIST) as c_short,
            Some(self_release_callback),
            (&raw mut state).cast(),
        );
        facade_event_active(&raw mut signal_event, EV_SIGNAL, 3);
        assert_eq!(state.calls, 0);
        assert_eq!(
            facade_event_pending(
                &raw const signal_event,
                EV_SIGNAL as c_short,
                std::ptr::null_mut(),
            ),
            EV_SIGNAL,
        );
        assert_eq!(facade_event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK), 0);
        assert_eq!(state.calls, 1);
        assert_eq!(facade_event_initialized(&raw const signal_event), 0);
        assert_eq!(signal_event.token.slot, 0);
        assert_eq!(signal_event.token.generation, 0);
    }
}

unsafe fn bufferevent_callback_self_free_contract() {
    let (mut reader, mut writer) = UnixStream::pair().expect("failed to create socketpair");
    reader
        .set_nonblocking(true)
        .expect("failed to make reader nonblocking");
    writer
        .set_nonblocking(true)
        .expect("failed to make writer nonblocking");
    let mut calls = 0_usize;

    let buffer_event = unsafe {
        facade_bufferevent_new(
            reader.as_raw_fd(),
            Some(self_freeing_read_callback),
            None,
            None,
            (&raw mut calls).cast(),
        )
    };
    assert!(!buffer_event.is_null());
    unsafe {
        assert_eq!(
            facade_bufferevent_enable(buffer_event, EV_READ as c_short),
            0,
        );
    }
    writer
        .write_all(b"trigger")
        .expect("failed to prime self-freeing callback");
    assert_eq!(unsafe { facade_event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK) }, 0);
    assert_eq!(calls, 1);

    writer
        .write_all(b"fresh")
        .expect("failed to write through original socket after self-free");
    let mut fresh = [0_u8; 5];
    reader
        .read_exact(&mut fresh)
        .expect("original socket was not usable after self-free");
    assert_eq!(&fresh, b"fresh");
}
