use std::os::fd::{AsRawFd, IntoRawFd};
use std::os::unix::net::UnixStream;
use std::process::Command;

use core::ffi::{c_int, c_void};

use crate::libc_bindings::{__errno_location, EBADF, fcntl, free};
use crate::src::input::{input_free, input_init, input_pending, input_reset};
use crate::src::monitor::{
    monitor_add, monitor_create_session, monitor_destroy, monitor_remove, monitor_type,
};
use crate::src::proc::{proc_add_peer, proc_remove_peer, proc_start};

use super::*;

const CYCLES: usize = 32;
const F_GETFD: c_int = 1;
const EV_TIMEOUT: c_short = 0x01;

type LiveCounts = (usize, usize, usize, usize);

fn with_delta(
    baseline: LiveCounts,
    delta: LiveCounts,
) -> LiveCounts {
    (
        baseline.0 + delta.0,
        baseline.1 + delta.1,
        baseline.2 + delta.2,
        baseline.3 + delta.3,
    )
}

fn open_fd_count() -> usize {
    std::fs::read_dir("/proc/self/fd")
        .expect("failed to inspect private child FDs")
        .count()
}

fn run_private_owner_child() -> std::process::ExitStatus {
    let executable = std::env::current_exe().expect("missing current unit-test executable");
    let working_directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("_ref/tmp");
    assert!(working_directory.is_dir(), "missing private child working directory");

    Command::new("/usr/bin/prlimit")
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
            "runtime::legacy::owner_tests::wp2b_real_owner_child",
            "--nocapture",
            "--test-threads=1",
        ])
        .current_dir(working_directory)
        .env("SOMA_WP2B_OWNER_CHILD", "1")
        .status()
        .unwrap_or_else(|error| panic!("failed to launch private owner test: {error}"))
}

#[test]
fn wp2b_real_owner_reclamation_runs_in_private_process() {
    let status = run_private_owner_child();
    assert!(status.success(), "private real-owner test failed: {status}");
}

#[test]
fn wp2b_real_owner_child() {
    if std::env::var_os("SOMA_WP2B_OWNER_CHILD").is_none() {
        return;
    }

    unsafe { real_owner_lifecycles_reclaim_sidecars() };
}

unsafe fn real_owner_lifecycles_reclaim_sidecars() {
    let base = unsafe { soma_legacy_event_init() };
    assert!(!base.is_null(), "native event base initialization failed");
    assert_eq!(live_counts(), (0, 0, 0, 0));

    let proc_baseline = live_counts();
    unsafe { proc_owner_cycles(proc_baseline) };

    let input_baseline = live_counts();
    unsafe { input_owner_cycles(input_baseline) };

    let monitor_baseline = live_counts();
    unsafe { monitor_owner_cycles(monitor_baseline) };

    assert_eq!(live_counts(), proc_baseline, "owners left sidecars before shutdown");
    assert_eq!(native_base_pointer(), Some(base));
    shutdown();
    assert_eq!(live_counts(), (0, 0, 0, 0));
    assert_eq!(native_base_pointer(), None);

    eprintln!(
        "WP2b real-owner counts: proc {proc_baseline:?} -> {:?}; input {input_baseline:?} -> {:?}; monitor {monitor_baseline:?} -> {:?}; cycles={CYCLES}",
        with_delta(proc_baseline, (1, 0, 0, 0)),
        with_delta(input_baseline, (2, 1, 0, 0)),
        with_delta(monitor_baseline, (1, 0, 0, 0)),
    );
}

unsafe fn proc_owner_cycles(baseline: LiveCounts) {
    crate::src::tmux::socket_path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/_ref/tmp/wp2b-owner-runtime.sock\0"
    )
    .as_ptr()
    .cast();

    for cycle in 0..CYCLES {
        let process = unsafe { proc_start(c"wp2b-owner".as_ptr()) };
        assert!(!process.is_null(), "cycle {cycle}: proc_start returned NULL");
        assert_eq!(live_counts(), baseline, "cycle {cycle}: proc_start created sidecars");
        assert!((*process).peers.tqh_first.is_null());
        assert_eq!(
            (*process).peers.tqh_last,
            &raw mut (*process).peers.tqh_first,
            "cycle {cycle}: proc_start initialized an invalid peer list",
        );

        let fd_baseline = open_fd_count();
        let (peer_end, writer) = UnixStream::pair().expect("failed to create owned socketpair");
        peer_end
            .set_nonblocking(true)
            .expect("failed to make peer end nonblocking");
        writer
            .set_nonblocking(true)
            .expect("failed to make writer nonblocking");
        assert_eq!(open_fd_count(), fd_baseline + 2);

        let writer_fd = writer.as_raw_fd();
        let peer_fd = peer_end.into_raw_fd();
        let peer = unsafe { proc_add_peer(process, peer_fd, None, std::ptr::null_mut()) };
        assert!(!peer.is_null(), "cycle {cycle}: proc_add_peer returned NULL");
        let old_token = (*peer).event.token;
        assert!(old_token.is_valid());
        assert!(native_event_pointer(old_token).is_some());
        assert_eq!(live_counts(), with_delta(baseline, (1, 0, 0, 0)));
        assert_eq!((*process).peers.tqh_first, peer);
        assert_eq!((*process).peers.tqh_last, &raw mut (*peer).entry.tqe_next);
        assert_ne!(unsafe { fcntl(peer_fd, F_GETFD) }, -1);

        unsafe { proc_remove_peer(peer) };
        assert_eq!(live_counts(), baseline, "cycle {cycle}: peer sidecar leaked");
        assert_eq!(native_event_pointer(old_token), None);
        assert!((*process).peers.tqh_first.is_null());
        assert_eq!(
            (*process).peers.tqh_last,
            &raw mut (*process).peers.tqh_first,
            "cycle {cycle}: proc_remove_peer left the list tail linked",
        );

        unsafe { *__errno_location() = 0 };
        assert_eq!(unsafe { fcntl(peer_fd, F_GETFD) }, -1);
        assert_eq!(unsafe { *__errno_location() }, EBADF);
        assert_ne!(unsafe { fcntl(writer_fd, F_GETFD) }, -1);
        assert_eq!(open_fd_count(), fd_baseline + 1);
        drop(writer);
        assert_eq!(open_fd_count(), fd_baseline);

        unsafe { free((*process).name as *mut c_void) };
        unsafe { free(process.cast()) };
    }
}

unsafe fn input_owner_cycles(baseline: LiveCounts) {
    for cycle in 0..CYCLES {
        let input = unsafe {
            input_init(
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        assert!(!input.is_null(), "cycle {cycle}: input_init returned NULL");
        let request_token = (*input).request_timer.token;
        let ground_token = (*input).ground_timer.token;
        let pending = unsafe { input_pending(input) };
        assert_eq!(pending, (*input).since_ground);
        assert!(!pending.is_null());
        let buffer_token = (*pending).token;

        assert_eq!(live_counts(), with_delta(baseline, (2, 1, 0, 0)));
        assert!(native_event_pointer(request_token).is_some());
        assert!(native_event_pointer(ground_token).is_some());
        assert!(native_buffer_pointer(buffer_token).is_some());

        let bytes = b"owner";
        assert_eq!(
            unsafe { soma_legacy_evbuffer_add(pending, bytes.as_ptr().cast(), bytes.len()) },
            0,
        );
        assert_eq!(unsafe { soma_legacy_evbuffer_get_length(pending) }, bytes.len());
        unsafe { input_reset(input, 0) };
        assert_eq!(live_counts(), with_delta(baseline, (2, 1, 0, 0)));

        unsafe { input_free(input) };
        assert_eq!(live_counts(), baseline, "cycle {cycle}: input sidecars leaked");
        assert_eq!(native_event_pointer(request_token), None);
        assert_eq!(native_event_pointer(ground_token), None);
        assert_eq!(native_buffer_pointer(buffer_token), None);
    }
}

unsafe fn monitor_owner_cycles(baseline: LiveCounts) {
    for cycle in 0..CYCLES {
        let monitor = unsafe {
            monitor_create_session(std::ptr::null_mut(), None, std::ptr::null_mut())
        };
        assert!(!monitor.is_null(), "cycle {cycle}: monitor_create_session returned NULL");
        assert_eq!(live_counts(), baseline);

        unsafe {
            monitor_add(
                monitor,
                c"owner".as_ptr(),
                monitor_type::MONITOR_SESSION,
                -1,
                c"#{session_name}".as_ptr(),
                0,
            )
        };
        let token = (*monitor).timer.token;
        let identity = native_event_pointer(token).expect("monitor event sidecar was not installed");
        assert_eq!(live_counts(), with_delta(baseline, (1, 0, 0, 0)));
        assert_eq!(unsafe { soma_legacy_event_initialized(&raw const (*monitor).timer) }, 1);
        assert_ne!(
            unsafe {
                soma_legacy_event_pending(
                    &raw const (*monitor).timer,
                    EV_TIMEOUT,
                    std::ptr::null_mut(),
                )
            },
            0,
        );

        unsafe { monitor_remove(monitor, c"owner".as_ptr()) };
        assert!((*monitor).items.rbh_root.is_null());
        assert_eq!((*monitor).timer.token, token);
        assert_eq!(native_event_pointer(token), Some(identity));
        assert_eq!(unsafe { soma_legacy_event_initialized(&raw const (*monitor).timer) }, 1);
        assert_eq!(
            unsafe {
                soma_legacy_event_pending(
                    &raw const (*monitor).timer,
                    EV_TIMEOUT,
                    std::ptr::null_mut(),
                )
            },
            0,
        );
        assert_eq!(live_counts(), with_delta(baseline, (1, 0, 0, 0)));

        unsafe {
            monitor_add(
                monitor,
                c"owner".as_ptr(),
                monitor_type::MONITOR_SESSION,
                -1,
                c"#{session_name}".as_ptr(),
                0,
            )
        };
        assert_eq!((*monitor).timer.token, token);
        assert_eq!(native_event_pointer(token), Some(identity));
        assert_eq!(live_counts(), with_delta(baseline, (1, 0, 0, 0)));

        unsafe { monitor_destroy(monitor) };
        assert_eq!(live_counts(), baseline, "cycle {cycle}: monitor sidecar leaked");
        assert_eq!(native_event_pointer(token), None);
    }
}
