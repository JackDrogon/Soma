use std::io::Write;
use std::mem::size_of;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::os::unix::process::ExitStatusExt;
use std::process::{Command, ExitStatus};

use core::ffi::{c_int, c_short, c_void};

use super::*;

const EV_READ: c_short = 0x02;
const EVLOOP_ONCE: c_int = 0x01;
const EVLOOP_NONBLOCK: c_int = 0x02;
const SIGABRT_SIGNAL: c_int = 6;

unsafe extern "C" fn count_old_callback(_: c_int, _: c_short, argument: *mut c_void) {
    unsafe { *argument.cast::<usize>() += 1 };
}

unsafe extern "C" fn count_new_callback(_: c_int, _: c_short, argument: *mut c_void) {
    unsafe { *argument.cast::<usize>() += 1 };
}

fn child_aborted(status: &ExitStatus) -> bool {
    status.signal() == Some(SIGABRT_SIGNAL)
}

fn private_child(case: &str, failpoint: Option<&str>) -> std::process::ExitStatus {
    let executable = std::env::current_exe().expect("missing current unit-test executable");
    let working_directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("_ref/tmp");
    assert!(working_directory.is_dir(), "missing private child working directory");
    let mut command = Command::new("/usr/bin/prlimit");
    command
        .args([
            "--core=0",
            "--",
            "/usr/bin/timeout",
            "--signal=TERM",
            "--kill-after=1s",
            "5s",
        ])
        .arg(executable)
        .args([
            "--exact",
            "runtime::legacy::tests::wp2b_core_contract_child",
            "--nocapture",
            "--test-threads=1",
        ])
        .current_dir(working_directory)
        .env("SOMA_WP2B_CORE_CASE", case);
    if let Some(failpoint) = failpoint {
        command.env("SOMA_LEGACY_FAILPOINT", failpoint);
    }
    command
        .status()
        .unwrap_or_else(|error| panic!("failed to launch private {case} test: {error}"))
}

fn run_private_child(case: &str, failpoint: Option<&str>) {
    let status = private_child(case, failpoint);
    assert!(status.success(), "private {case} test failed: {status}");
}

#[test]
fn wp2b_core_contracts_run_in_private_processes() {
    for case in [
        "event-reuse",
        "callback-reset",
        "generation-retirement",
        "shutdown",
    ] {
        run_private_child(case, None);
    }
}

#[test]
fn fallible_construction_rolls_back_in_private_processes() {
    run_private_child("allocation-base", Some("base-native"));
    run_private_child(
        "allocation-registry-lazy",
        Some("registry-reserve:2"),
    );
    for failpoint in [
        "buffer-native",
        "registry-reserve",
        "buffer-handle",
    ] {
        run_private_child("allocation-buffer", Some(failpoint));
    }
    for failpoint in [
        "registry-reserve",
        "bufferevent-bridge",
        "bufferevent-native",
        "bufferevent-input",
        "registry-reserve:2",
        "buffer-handle",
        "bufferevent-output",
        "registry-reserve:3",
        "buffer-handle:2",
        "bufferevent-handle",
    ] {
        run_private_child("allocation-bufferevent", Some(failpoint));
    }
}

#[test]
fn first_event_sidecar_allocation_failure_aborts_in_private_processes() {
    for failpoint in ["registry-reserve", "event-bridge", "event-native"] {
        let status = private_child("allocation-event", Some(failpoint));
        assert!(child_aborted(&status), "event_set did not abort at {failpoint}: {status}");
    }
}

#[test]
fn abort_status_classifier_rejects_non_abort_failures() {
    assert!(child_aborted(&ExitStatus::from_raw(SIGABRT_SIGNAL)));
    for (cause, status) in [
        ("libtest failure", ExitStatus::from_raw(1 << 8)),
        ("libtest panic", ExitStatus::from_raw(101 << 8)),
        ("timeout deadline", ExitStatus::from_raw(124 << 8)),
        ("timeout internal error", ExitStatus::from_raw(125 << 8)),
        ("timeout command cannot invoke", ExitStatus::from_raw(126 << 8)),
        ("timeout command not found", ExitStatus::from_raw(127 << 8)),
        ("shell-mapped SIGABRT", ExitStatus::from_raw(134 << 8)),
        ("timeout TERM", ExitStatus::from_raw(15)),
        ("timeout KILL", ExitStatus::from_raw(9)),
    ] {
        assert!(!child_aborted(&status), "accepted {cause}: {status}");
    }
}

#[test]
fn wp2b_core_contract_child() {
    let Some(case) = std::env::var_os("SOMA_WP2B_CORE_CASE") else {
        return;
    };

    match case.to_str().expect("core case name is not UTF-8") {
        "event-reuse" => unsafe { event_set_reuses_native_allocation_and_updates_callback() },
        "callback-reset" => unsafe { callback_can_reset_and_rearm_its_event() },
        "generation-retirement" => generation_max_retires_slot_and_zero_index_is_invalid(),
        "allocation-base" => allocation_failure_returns_null_and_rolls_back_base(),
        "allocation-registry-lazy" => registry_failpoint_is_lazy_and_rolls_back_new_slot(),
        "allocation-buffer" => unsafe { allocation_failure_returns_null_and_rolls_back_buffer() },
        "allocation-bufferevent" => unsafe {
            allocation_failure_returns_null_and_rolls_back_bufferevent()
        },
        "allocation-event" => unsafe { allocation_failure_aborts_first_event_sidecar() },
        "shutdown" => unsafe { shutdown_drains_sidecars_before_freeing_base_and_closes_fds() },
        unknown => panic!("unknown core case: {unknown}"),
    }
}

unsafe fn event_set_reuses_native_allocation_and_updates_callback() {
    assert!(!unsafe { soma_legacy_event_init() }.is_null());
    let (reader, mut writer) = UnixStream::pair().expect("failed to create socketpair");
    reader
        .set_nonblocking(true)
        .expect("failed to make reader nonblocking");
    writer
        .set_nonblocking(true)
        .expect("failed to make writer nonblocking");

    let mut old_calls = 0_usize;
    let mut new_calls = 0_usize;
    let mut watched = event::ZERO;
    unsafe {
        soma_legacy_event_set(
            &raw mut watched,
            reader.as_raw_fd(),
            EV_READ,
            Some(count_old_callback),
            (&raw mut old_calls).cast(),
        );
    }
    let token = watched.token;
    let native_before = native_event_pointer(token).expect("event sidecar was not installed");
    assert_eq!(unsafe { soma_legacy_event_add(&raw mut watched, std::ptr::null()) }, 0);
    assert_eq!(unsafe { soma_legacy_event_del(&raw mut watched) }, 0);

    unsafe {
        soma_legacy_event_set(
            &raw mut watched,
            reader.as_raw_fd(),
            EV_READ,
            Some(count_new_callback),
            (&raw mut new_calls).cast(),
        );
    }
    assert_eq!(watched.token, token, "event_set changed the sidecar token");
    assert_eq!(
        native_event_pointer(token),
        Some(native_before),
        "event_set replaced the native event instead of resetting it in place"
    );
    assert_eq!(unsafe { soma_legacy_event_add(&raw mut watched, std::ptr::null()) }, 0);
    writer.write_all(b"ready").expect("failed to prime event");
    assert_eq!(unsafe { soma_legacy_event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK) }, 0);
    assert_eq!(old_calls, 0, "event_set retained the old callback or cbarg");
    assert_eq!(new_calls, 1, "event_set did not install the new callback and cbarg");

    unsafe { soma_legacy_event_release(&raw mut watched) };
    shutdown();
}

struct CallbackResetState {
    event: *mut event,
    next_argument: *mut c_void,
    calls: usize,
    delete_result: c_int,
    add_result: c_int,
}

#[derive(Default)]
struct ResetCallbackState {
    calls: usize,
    received_argument: *mut c_void,
}

unsafe extern "C" fn reset_event_callback(_: c_int, _: c_short, argument: *mut c_void) {
    let state = unsafe { &mut *argument.cast::<CallbackResetState>() };
    state.calls += 1;
    state.delete_result = unsafe { soma_legacy_event_del(state.event) };
    unsafe {
        soma_legacy_event_set(
            state.event,
            -1,
            0,
            Some(count_reset_callback),
            state.next_argument,
        )
    };
    state.add_result = unsafe { soma_legacy_event_add(state.event, std::ptr::null()) };
}

unsafe extern "C" fn count_reset_callback(_: c_int, _: c_short, argument: *mut c_void) {
    let state = unsafe { &mut *argument.cast::<ResetCallbackState>() };
    state.calls += 1;
    state.received_argument = argument;
}

unsafe fn callback_can_reset_and_rearm_its_event() {
    assert!(!unsafe { soma_legacy_event_init() }.is_null());
    let mut watched = event::ZERO;
    let mut next = ResetCallbackState::default();
    let next_argument = (&raw mut next).cast();
    let mut reset = CallbackResetState {
        event: &raw mut watched,
        next_argument,
        calls: 0,
        delete_result: -99,
        add_result: -99,
    };
    unsafe {
        soma_legacy_event_set(
            &raw mut watched,
            -1,
            0,
            Some(reset_event_callback),
            (&raw mut reset).cast(),
        )
    };
    let token = watched.token;
    let native = native_event_pointer(token).expect("event sidecar was not installed");
    assert_eq!(unsafe { soma_legacy_event_add(&raw mut watched, std::ptr::null()) }, 0);

    unsafe { soma_legacy_event_active(&raw mut watched, 1, 1) };
    assert_eq!(unsafe { soma_legacy_event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK) }, 0);
    assert_eq!(reset.calls, 1);
    assert_eq!(reset.delete_result, 0);
    assert_eq!(reset.add_result, 0);
    assert_eq!(watched.token, token, "callback reset changed the sidecar token");
    assert_eq!(
        native_event_pointer(token),
        Some(native),
        "callback reset replaced the native event"
    );

    unsafe { soma_legacy_event_active(&raw mut watched, 1, 1) };
    assert_eq!(unsafe { soma_legacy_event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK) }, 0);
    assert_eq!(reset.calls, 1, "old callback was redelivered after reset");
    assert_eq!(next.calls, 1, "updated callback was not delivered");
    assert_eq!(next.received_argument, next_argument, "updated cbarg was not delivered");

    unsafe { soma_legacy_event_release(&raw mut watched) };
    shutdown();
}

fn generation_max_retires_slot_and_zero_index_is_invalid() {
    assert_eq!(size_of::<EventToken>(), 8);
    let mut registry = Registry::default();
    let first = registry.reserve().expect("initial slot reservation failed");
    assert!(matches!(registry.take(first), Some(Sidecar::Reserved)));
    assert!(registry.slots.set_generation_for_test(first.slot, u32::MAX));

    let token = registry.reserve().expect("fresh slot reservation failed");
    assert_eq!(token.slot, 2, "generation u32::MAX slot was reused");
    assert_eq!(token.generation, 1);

    let zero = EventToken {
        slot: 0,
        generation: 1,
    };
    assert!(!registry.install(zero, Sidecar::Reserved), "slot zero was accepted");
}

fn registry_failpoint_is_lazy_and_rolls_back_new_slot() {
    let mut registry = Registry::default();
    let first = registry.reserve().expect("initial new slot failed");
    assert!(matches!(registry.take(first), Some(Sidecar::Reserved)));

    let reused = registry.reserve().expect("reuse consumed the second failpoint hit");
    assert_eq!(reused.slot, first.slot);
    assert_eq!(reused.generation, first.generation + 1);
    let generations = registry.slots.generations().collect::<Vec<_>>();

    assert!(registry.reserve().is_err(), "new slot bypassed the configured failpoint");
    assert_eq!(registry.slots.generations().collect::<Vec<_>>(), generations);
    assert!(matches!(registry.sidecar(reused), Some(Sidecar::Reserved)));

    let second = registry.reserve().expect("failed new slot consumed its identity");
    assert_eq!(second, EventToken { slot: 2, generation: 1 });
}

fn allocation_failure_returns_null_and_rolls_back_base() {
    let baseline = live_counts();
    unsafe { *__errno_location() = 0 };
    assert!(unsafe { soma_legacy_event_init() }.is_null());
    assert_eq!(unsafe { *__errno_location() }, ENOMEM);
    assert_eq!(live_counts(), baseline);
    assert_eq!(native_base_pointer(), None);
}

unsafe fn allocation_failure_returns_null_and_rolls_back_buffer() {
    let baseline = live_counts();
    unsafe { *__errno_location() = 0 };
    let buffer = unsafe { soma_legacy_evbuffer_new() };
    assert!(buffer.is_null());
    assert_eq!(unsafe { *__errno_location() }, ENOMEM);
    assert_eq!(live_counts(), baseline);
    shutdown();
}

unsafe fn allocation_failure_returns_null_and_rolls_back_bufferevent() {
    assert!(!unsafe { soma_legacy_event_init() }.is_null());
    let (reader, _writer) = UnixStream::pair().expect("failed to create socketpair");
    let baseline = live_counts();
    unsafe { *__errno_location() = 0 };
    let buffer_event = unsafe {
        soma_legacy_bufferevent_new(
            reader.as_raw_fd(),
            None,
            None,
            None,
            std::ptr::null_mut(),
        )
    };
    assert!(buffer_event.is_null());
    assert_eq!(unsafe { *__errno_location() }, ENOMEM);
    assert_eq!(live_counts(), baseline);
    shutdown();
}

unsafe fn allocation_failure_aborts_first_event_sidecar() {
    assert!(!unsafe { soma_legacy_event_init() }.is_null());
    let mut watched = event::ZERO;
    unsafe {
        soma_legacy_event_set(
            &raw mut watched,
            -1,
            0,
            None,
            std::ptr::null_mut(),
        )
    };
    panic!("event_set returned after injected first-sidecar allocation failure");
}

fn open_fd_count() -> usize {
    std::fs::read_dir("/proc/self/fd")
        .expect("failed to inspect process FDs")
        .count()
}

unsafe fn shutdown_drains_sidecars_before_freeing_base_and_closes_fds() {
    let (reader, _writer) = UnixStream::pair().expect("failed to create socketpair");
    let baseline_fds = open_fd_count();
    let base = unsafe { soma_legacy_event_init() };
    assert!(!base.is_null());
    assert_eq!(unsafe { soma_legacy_event_init() }, base, "event_init replaced its owned base");
    assert!(open_fd_count() > baseline_fds, "native base did not open observable FDs");

    let mut watched = event::ZERO;
    unsafe {
        soma_legacy_event_set(
            &raw mut watched,
            reader.as_raw_fd(),
            EV_READ,
            None,
            std::ptr::null_mut(),
        )
    };
    let buffer = unsafe { soma_legacy_evbuffer_new() };
    assert!(!buffer.is_null());
    let buffer_event = unsafe {
        soma_legacy_bufferevent_new(reader.as_raw_fd(), None, None, None, std::ptr::null_mut())
    };
    assert!(!buffer_event.is_null());
    let generations = REGISTRY.with(|registry| {
        registry
            .borrow()
            .slots
            .generations()
            .collect::<Vec<_>>()
    });

    start_shutdown_trace();
    shutdown();

    assert_eq!(live_counts(), (0, 0, 0, 0));
    assert_eq!(native_base_pointer(), None);
    let retained_generations = REGISTRY.with(|registry| {
        registry
            .borrow()
            .slots
            .generations()
            .collect::<Vec<_>>()
    });
    assert_eq!(retained_generations, generations, "shutdown discarded generation history");
    let (trace, length) = shutdown_trace();
    assert!(length >= 2, "shutdown trace omitted sidecar or base drops");
    assert!(trace[..length - 1].iter().all(|entry| *entry == ShutdownDrop::Sidecar as u8));
    assert_eq!(trace[length - 1], ShutdownDrop::Base as u8);
    assert_eq!(open_fd_count(), baseline_fds, "native base FDs remained open");
}
