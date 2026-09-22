use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::process::Command;

use core::ffi::c_int;

use crate::app::core::CoreState;
use crate::app::tmux::global_options;
use crate::config::options::{options_create, options_default, options_free, options_search};
use crate::events::monitor::{
    monitor_add, monitor_create_session, monitor_destroy, monitor_remove, monitor_type,
};
use crate::platform::libc_bindings::fcntl;
use crate::runtime::deadline::{DeadlineKind, DeadlineOwner};
use crate::terminal::input::{input_free, input_init, input_parse_screen, input_pending};
use crate::terminal::screen::{screen, screen_free, screen_init};

use super::*;

const CHILD_ENV: &str = "SOMA_WP9_BACKEND_OWNER_CHILD";
const CHILD_TEST: &str = "runtime::backend::owner_tests::wp9_real_backend_owner_child";
const CYCLES: usize = 32;
const F_GETFD: c_int = 1;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct BackendCounts {
    objects: usize,
    buffers: usize,
    buffered_ios: usize,
    reserved: usize,
    events: usize,
    registrations: usize,
    ready: usize,
}

impl BackendCounts {
    fn with_delta(self, delta: Self) -> Self {
        Self {
            objects: self.objects + delta.objects,
            buffers: self.buffers + delta.buffers,
            buffered_ios: self.buffered_ios + delta.buffered_ios,
            reserved: self.reserved + delta.reserved,
            events: self.events + delta.events,
            registrations: self.registrations + delta.registrations,
            ready: self.ready + delta.ready,
        }
    }
}

fn backend_counts() -> BackendCounts {
    let backend = active().expect("Tokio backend is not active");
    let objects = backend.objects.borrow();
    let mut counts = BackendCounts {
        objects: objects.len(),
        ..BackendCounts::default()
    };
    for object in objects.values() {
        match object {
            Object::Reserved => counts.reserved += 1,
            Object::Buffer(_) => counts.buffers += 1,
            Object::BufferedIo(_) => counts.buffered_ios += 1,
        }
    }
    assert_eq!(
        counts.objects,
        counts.buffers + counts.buffered_ios + counts.reserved,
        "backend object registry count disagrees with its live variants",
    );
    drop(objects);

    let (events, registrations, ready) = backend.host.live_counts();
    counts.events = events;
    counts.registrations = registrations;
    counts.ready = ready;
    counts
}

fn open_fd_count() -> usize {
    std::fs::read_dir("/proc/self/fd")
        .expect("failed to inspect private child FDs")
        .count()
}

fn assert_fd_open(fd: c_int, context: &str) {
    assert_ne!(unsafe { fcntl(fd, F_GETFD) }, -1, "{context}");
}

#[test]
fn wp9_real_backend_owner_reclamation_runs_in_bwrap() {
    let executable = std::env::current_exe().expect("missing current unit-test executable");
    let status = Command::new("/usr/bin/prlimit")
        .args([
            "--core=0",
            "--",
            "/usr/bin/timeout",
            "--signal=TERM",
            "--kill-after=1s",
            "10s",
            "/bin/bash",
            "-c",
            r#"
source "$1/tests/lib/sandbox.sh"
sandbox_require_tools || exit $?
sandbox_new_run wp9-backend-owner || exit $?
printf 'TRACE WP9 backend owner run_root=%s\n' "$SANDBOX_RUN_ROOT"
sandbox_build_bwrap "$SANDBOX_RUN_ROOT" ""
exec "${SANDBOX_BWRAP[@]}" --setenv SOMA_WP9_BACKEND_OWNER_CHILD 1 \
    --chdir /tmp/work -- /usr/bin/timeout --signal=TERM --kill-after=1s 5s \
    "$2" --exact "$3" --nocapture --test-threads=1
"#,
            "wp9-backend-owner",
        ])
        .arg(env!("CARGO_MANIFEST_DIR"))
        .arg(executable)
        .arg(CHILD_TEST)
        .status()
        .expect("failed to launch isolated Tokio backend owner child");
    assert!(
        status.success(),
        "isolated Tokio backend owner child failed: {status}"
    );
}

#[test]
fn wp9_real_backend_owner_child() -> io::Result<()> {
    if std::env::var_os(CHILD_ENV).is_none() {
        return Ok(());
    }

    unsafe { real_owner_lifecycles_reclaim_backend_state() }
}

unsafe fn real_owner_lifecycles_reclaim_backend_state() -> io::Result<()> {
    assert!(
        active().is_none(),
        "fresh child inherited an active Tokio backend"
    );
    assert!(unsafe { global_options.is_null() });
    unsafe {
        global_options = options_create(std::ptr::null_mut());
        let entry = options_search(c"extended-keys".as_ptr());
        assert!(!entry.is_null(), "missing extended-keys option metadata");
        assert!(
            !options_default(global_options, entry).is_null(),
            "failed to initialize parser screen options"
        );
    }
    crate::runtime::bootstrap::block_signals()?;
    start_legacy_for_test()?;
    crate::runtime::bootstrap::restore_signals()?;
    let deadline_runtime = crate::runtime::build_current_thread()?;
    let _deadline_guard = deadline_runtime.enter();

    let baseline = backend_counts();
    assert_eq!(baseline, BackendCounts::default());
    let fd_baseline = open_fd_count();

    unsafe { input_owner_cycles(baseline, fd_baseline) };
    unsafe { monitor_owner_cycles(baseline, fd_baseline) };
    unsafe { direct_backend_owner_cycles(baseline, fd_baseline) };

    assert_eq!(
        backend_counts(),
        baseline,
        "application owners leaked before shutdown"
    );
    assert_eq!(
        open_fd_count(),
        fd_baseline,
        "application owners leaked FDs before shutdown"
    );
    unsafe {
        options_free(global_options);
        global_options = std::ptr::null_mut();
    }
    shutdown();
    assert!(
        active().is_none(),
        "Tokio backend remained active after shutdown"
    );

    eprintln!(
        "WP9 Tokio real-owner counts: proc +1 event/+1 registration; input native pending/no backend objects; monitor native deadline/no backend objects; direct buffer +1 object; direct buffered-I/O +3 objects/+2 events/+1 registration; cycles={CYCLES}"
    );
    Ok(())
}

unsafe fn input_owner_cycles(baseline: BackendCounts, fd_baseline: usize) {
    let core = Box::new(CoreState::new());
    let handle = core.handle();

    for cycle in 0..CYCLES {
        let input = unsafe {
            input_init(
                handle,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        assert!(!input.is_null(), "cycle {cycle}: input_init returned NULL");
        assert_eq!(
            input.addr() % 64,
            0,
            "cycle {cycle}: input_ctx is not 64-byte aligned"
        );
        assert!(unsafe { input_pending(&*input) }.is_empty());

        let live = baseline;
        assert_eq!(
            backend_counts(),
            live,
            "cycle {cycle}: input owner counts differ"
        );
        assert_eq!(open_fd_count(), fd_baseline);
        assert_eq!(unsafe { handle.input_context_count() }, 1);
        let mut screen: screen = unsafe { std::mem::zeroed() };
        unsafe { screen_init(&mut screen, 80, 24, 0) };
        let bytes = b"\x1b]0;owner";
        unsafe {
            input_parse_screen(
                input,
                &mut screen,
                None,
                std::ptr::null_mut(),
                bytes.as_ptr(),
                bytes.len(),
            );
        }
        assert_eq!(unsafe { input_pending(&*input) }, bytes);
        assert_eq!(unsafe { handle.deadline_count() }, 1);
        let terminator = b"\x07";
        unsafe {
            input_parse_screen(
                input,
                &mut screen,
                None,
                std::ptr::null_mut(),
                terminator.as_ptr(),
                terminator.len(),
            );
        }
        assert!(unsafe { input_pending(&*input) }.is_empty());
        assert_eq!(unsafe { handle.deadline_count() }, 0);
        assert_eq!(
            backend_counts(),
            live,
            "cycle {cycle}: parser ground transition changed owner counts"
        );

        unsafe { input_free(input) };
        unsafe { screen_free(&mut screen) };
        assert_eq!(
            backend_counts(),
            baseline,
            "cycle {cycle}: input backend state leaked"
        );
        assert_eq!(open_fd_count(), fd_baseline);
        assert_eq!(unsafe { handle.input_context_count() }, 0);
        assert_eq!(unsafe { handle.deadline_count() }, 0);
    }
}

unsafe fn monitor_owner_cycles(baseline: BackendCounts, fd_baseline: usize) {
    let core = Box::new(CoreState::new());
    let handle = core.handle();
    let mut stale_key = None;

    for cycle in 0..CYCLES {
        let monitor = unsafe {
            monitor_create_session(std::ptr::null_mut(), handle, None, std::ptr::null_mut())
        };
        assert!(
            !monitor.is_null(),
            "cycle {cycle}: monitor_create_session returned NULL"
        );
        let key = unsafe { (*monitor).key.expect("registered monitor missing key") };
        if let Some(stale_key) = stale_key {
            assert_ne!(
                key, stale_key,
                "cycle {cycle}: stale monitor key was reused"
            );
        }
        let registered = unsafe {
            handle.with_registry(|registry| {
                registry.monitor_mut(key).map(|monitor| monitor as *mut _)
            })
        };
        assert_eq!(registered, Some(monitor));
        assert_eq!(backend_counts(), baseline);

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
        let owner = DeadlineOwner::Monitor(key);
        let deadline_order = unsafe { (*monitor).deadline_order };
        assert!(unsafe { handle.is_armed(owner, DeadlineKind::MonitorSubscriptions) });
        assert_eq!(backend_counts(), baseline);
        assert_eq!(open_fd_count(), fd_baseline);

        unsafe { monitor_remove(monitor, c"owner".as_ptr()) };
        assert!(!unsafe { handle.is_armed(owner, DeadlineKind::MonitorSubscriptions) });
        assert_eq!(backend_counts(), baseline);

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
        assert_eq!(unsafe { (*monitor).deadline_order }, deadline_order);
        assert!(unsafe { handle.is_armed(owner, DeadlineKind::MonitorSubscriptions) });
        assert_eq!(backend_counts(), baseline);

        unsafe { monitor_destroy(monitor) };
        assert!(!unsafe { handle.is_armed(owner, DeadlineKind::MonitorSubscriptions) });
        assert!(unsafe { handle.with_registry(|registry| registry.monitor_mut(key).is_none()) });
        assert_eq!(backend_counts(), baseline, "cycle {cycle}: monitor leaked");
        assert_eq!(open_fd_count(), fd_baseline);
        stale_key = Some(key);
    }
}

unsafe fn direct_backend_owner_cycles(baseline: BackendCounts, fd_baseline: usize) {
    for cycle in 0..CYCLES {
        let buffer = unsafe { soma_evbuffer_new() };
        assert!(
            !buffer.is_null(),
            "cycle {cycle}: direct evbuffer allocation failed"
        );
        let buffer_token = unsafe { (*buffer).token };
        assert_eq!(
            backend_counts(),
            baseline.with_delta(BackendCounts {
                objects: 1,
                buffers: 1,
                ..BackendCounts::default()
            }),
            "cycle {cycle}: direct evbuffer count differs",
        );
        assert_eq!(
            unsafe { soma_evbuffer_add(buffer, c"buffer".as_ptr().cast(), 6) },
            0
        );
        unsafe { soma_evbuffer_free(buffer) };
        assert_eq!(
            backend_counts(),
            baseline,
            "cycle {cycle}: direct evbuffer leaked"
        );
        assert!(
            active()
                .and_then(|backend| backend.buffer(buffer_token))
                .is_none()
        );

        let (stream, peer) = UnixStream::pair().expect("failed to create buffered-I/O socketpair");
        stream
            .set_nonblocking(true)
            .expect("failed to make buffered-I/O stream nonblocking");
        peer.set_nonblocking(true)
            .expect("failed to make buffered-I/O peer nonblocking");
        assert_eq!(open_fd_count(), fd_baseline + 2);

        let buffered_io = unsafe {
            soma_bufferevent_new(stream.as_raw_fd(), None, None, None, std::ptr::null_mut())
        };
        assert!(
            !buffered_io.is_null(),
            "cycle {cycle}: direct buffered-I/O allocation failed"
        );
        let buffered_io_token = unsafe { (*buffered_io).token };
        let input = unsafe { soma_bufferevent_get_input(buffered_io) };
        let output = unsafe { soma_bufferevent_get_output(buffered_io) };
        assert!(!input.is_null() && !output.is_null());
        let input_token = unsafe { (*input).token };
        let output_token = unsafe { (*output).token };
        assert_ne!(input_token, output_token);
        assert_eq!(
            backend_counts(),
            baseline.with_delta(BackendCounts {
                objects: 3,
                buffers: 2,
                buffered_ios: 1,
                events: 2,
                registrations: 1,
                ..BackendCounts::default()
            }),
            "cycle {cycle}: direct buffered-I/O owner counts differ",
        );
        assert_eq!(open_fd_count(), fd_baseline + 2);

        unsafe { soma_bufferevent_free(buffered_io) };
        assert_eq!(
            backend_counts(),
            baseline,
            "cycle {cycle}: direct buffered-I/O leaked"
        );
        assert!(
            active()
                .and_then(|backend| backend.buffered_io(buffered_io_token))
                .is_none()
        );
        assert!(
            active()
                .and_then(|backend| backend.buffer(input_token))
                .is_none()
        );
        assert!(
            active()
                .and_then(|backend| backend.buffer(output_token))
                .is_none()
        );
        assert_fd_open(
            stream.as_raw_fd(),
            "buffered-I/O free closed its borrowed FD",
        );
        assert_fd_open(peer.as_raw_fd(), "buffered-I/O free closed the peer FD");
        assert_eq!(open_fd_count(), fd_baseline + 2);

        drop(stream);
        drop(peer);
        assert_eq!(open_fd_count(), fd_baseline);
    }
}
