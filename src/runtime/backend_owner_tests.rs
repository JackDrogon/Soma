use std::ffi::CStr;
use std::io::{self, Read, Write};
use std::mem::size_of;
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd};
use std::os::unix::net::UnixStream;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use core::ffi::{c_int, c_short, c_void};

use crate::events::monitor::{
    monitor_add, monitor_create_session, monitor_destroy, monitor_remove, monitor_type,
};
use crate::platform::compat::freezero::freezero;
use crate::platform::libc_bindings::{__errno_location, EBADF, fcntl, free};
use crate::platform::xmalloc::{xcalloc, xstrdup};
use crate::process::job::{C2Rust_Unnamed_37, job as TmuxJob, job_transfer, joblist, pid_t};
use crate::process::proc::{msgtype, proc_add_peer, proc_remove_peer, proc_send, proc_start};
use crate::terminal::input::{input_ctx, input_free, input_init, input_pending, input_reset};

use super::*;

const CHILD_ENV: &str = "SOMA_WP9_BACKEND_OWNER_CHILD";
const CHILD_TEST: &str = "runtime::backend::owner_tests::wp9_real_backend_owner_child";
const CYCLES: usize = 32;
const F_GETFD: c_int = 1;
const EV_TIMEOUT: c_short = 0x01;
const FREE_DATA_MARKER: u64 = 0x5750_3262_4a4f_4221;
const FIXTURE_TTY: &[u8] = b"/dev/pts/wp9\0";

static FREE_CALLBACK_CALLS: AtomicUsize = AtomicUsize::new(0);
static FREE_DATA_WAS_VALID: AtomicBool = AtomicBool::new(false);
static OLD_CALLBACK_CALLS: AtomicUsize = AtomicUsize::new(0);
static NEW_CALLBACK_CALLS: AtomicUsize = AtomicUsize::new(0);

#[repr(C)]
struct FreeCallbackData {
    marker: u64,
}

unsafe extern "C" fn free_fixture_data(data: *mut c_void) {
    let data = data.cast::<FreeCallbackData>();
    FREE_DATA_WAS_VALID.store(
        unsafe { (*data).marker == FREE_DATA_MARKER },
        Ordering::SeqCst,
    );
    FREE_CALLBACK_CALLS.fetch_add(1, Ordering::SeqCst);
    unsafe { freezero(data.cast(), size_of::<FreeCallbackData>()) };
}

unsafe extern "C" fn count_old_data_callback(_: *mut bufferevent, _: *mut c_void) {
    OLD_CALLBACK_CALLS.fetch_add(1, Ordering::SeqCst);
}

unsafe extern "C" fn count_old_event_callback(_: *mut bufferevent, _: c_short, _: *mut c_void) {
    OLD_CALLBACK_CALLS.fetch_add(1, Ordering::SeqCst);
}

unsafe extern "C" fn count_new_data_callback(_: *mut bufferevent, _: *mut c_void) {
    NEW_CALLBACK_CALLS.fetch_add(1, Ordering::SeqCst);
}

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
    crate::runtime::bootstrap::block_signals()?;
    start()?;
    crate::runtime::bootstrap::restore_signals()?;

    let baseline = backend_counts();
    assert_eq!(baseline, BackendCounts::default());
    let fd_baseline = open_fd_count();

    unsafe { proc_peer_owner_cycles(baseline, fd_baseline) };
    unsafe { input_owner_cycles(baseline, fd_baseline) };
    unsafe { monitor_owner_cycles(baseline, fd_baseline) };
    unsafe { direct_backend_owner_cycles(baseline, fd_baseline) };
    unsafe {
        job_transfer_replaces_watcher_without_transferring_fd_ownership(baseline, fd_baseline)
    }?;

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
    shutdown();
    assert!(
        active().is_none(),
        "Tokio backend remained active after shutdown"
    );

    eprintln!(
        "WP9 Tokio real-owner counts: proc +1 event/+1 registration; input +2 events/+1 buffer; monitor +1 event; direct buffer +1 object; direct buffered-I/O +3 objects/+2 events/+1 registration; cycles={CYCLES}"
    );
    Ok(())
}

unsafe fn job_transfer_replaces_watcher_without_transferring_fd_ownership(
    baseline: BackendCounts,
    fd_baseline: usize,
) -> io::Result<()> {
    FREE_CALLBACK_CALLS.store(0, Ordering::SeqCst);
    FREE_DATA_WAS_VALID.store(false, Ordering::SeqCst);
    OLD_CALLBACK_CALLS.store(0, Ordering::SeqCst);
    NEW_CALLBACK_CALLS.store(0, Ordering::SeqCst);

    let (reader, mut writer) = UnixStream::pair()?;
    reader.set_nonblocking(true)?;
    writer.set_nonblocking(true)?;
    assert_eq!(open_fd_count(), fd_baseline + 2);

    let job = unsafe { xcalloc(1, size_of::<TmuxJob>()).cast::<TmuxJob>() };
    let follower = unsafe { xcalloc(1, size_of::<TmuxJob>()).cast::<TmuxJob>() };
    let free_data = unsafe { xcalloc(1, size_of::<FreeCallbackData>()).cast::<FreeCallbackData>() };
    unsafe { (*free_data).marker = FREE_DATA_MARKER };

    unsafe {
        (*job).state = C2Rust_Unnamed_37::JOB_RUNNING;
        (*job).cmd = xstrdup(c"job-transfer-fixture".as_ptr());
        (*job).pid = -1;
        std::ptr::copy_nonoverlapping(
            FIXTURE_TTY.as_ptr().cast(),
            (*job).tty.as_mut_ptr(),
            FIXTURE_TTY.len(),
        );
        (*job).fd = reader.into_raw_fd();
        (*job).freecb = Some(free_fixture_data);
        (*job).data = free_data.cast();
    }
    let fixture_fd = unsafe { (*job).fd };

    let old_buffered_io = unsafe {
        soma_bufferevent_new(
            fixture_fd,
            Some(count_old_data_callback),
            Some(count_old_data_callback),
            Some(count_old_event_callback),
            std::ptr::null_mut(),
        )
    };
    assert!(!old_buffered_io.is_null());
    assert_eq!(
        unsafe { soma_bufferevent_enable(old_buffered_io, EV_READ | EV_WRITE) },
        0,
    );
    let old_token = unsafe { (*old_buffered_io).token };
    unsafe { (*job).event = old_buffered_io };

    let mut jobs = joblist { lh_first: job };
    unsafe {
        (*job).entry.le_next = follower;
        (*job).entry.le_prev = &raw mut jobs.lh_first;
        (*follower).entry.le_prev = &raw mut (*job).entry.le_next;
    }
    writer.write_all(b"primed")?;

    let mut transferred_pid: pid_t = 0;
    let mut transferred_tty = [0; 32];
    let transferred_fd = unsafe {
        job_transfer(
            job,
            &raw mut transferred_pid,
            transferred_tty.as_mut_ptr(),
            transferred_tty.len(),
        )
    };

    assert_eq!(jobs.lh_first, follower);
    assert_eq!(unsafe { (*follower).entry.le_prev }, &raw mut jobs.lh_first);
    assert_eq!(transferred_pid, -1);
    assert_eq!(
        unsafe { CStr::from_ptr(transferred_tty.as_ptr()) }.to_bytes(),
        &FIXTURE_TTY[..FIXTURE_TTY.len() - 1],
    );
    assert_eq!(transferred_fd, fixture_fd);
    assert_eq!(FREE_CALLBACK_CALLS.load(Ordering::SeqCst), 1);
    assert!(FREE_DATA_WAS_VALID.load(Ordering::SeqCst));
    assert!(
        active()
            .expect("Tokio backend disappeared after job transfer")
            .buffered_io(old_token)
            .is_none(),
        "job transfer retained the old buffered-I/O watcher",
    );
    assert_eq!(backend_counts(), baseline);

    let _ = active()
        .expect("Tokio backend disappeared after job transfer")
        .host
        .event_loop(WaitMode::NonBlock)?;
    assert_eq!(OLD_CALLBACK_CALLS.load(Ordering::SeqCst), 0);

    let mut transferred = unsafe { UnixStream::from_raw_fd(transferred_fd) };
    let mut primed = [0; 6];
    transferred.read_exact(&mut primed)?;
    assert_eq!(&primed, b"primed");
    writer.write_all(b"direct")?;
    let mut direct = [0; 6];
    transferred.read_exact(&mut direct)?;
    assert_eq!(&direct, b"direct");

    let replacement = unsafe {
        soma_bufferevent_new(
            transferred.as_raw_fd(),
            Some(count_new_data_callback),
            None,
            None,
            std::ptr::null_mut(),
        )
    };
    assert!(!replacement.is_null());
    assert_eq!(unsafe { soma_bufferevent_enable(replacement, EV_READ) }, 0);
    writer.write_all(b"new-owner")?;
    assert_eq!(
        active()
            .expect("Tokio backend disappeared before replacement dispatch")
            .host
            .event_loop(WaitMode::NonBlock)?,
        LoopOutcome::Dispatched,
    );
    assert_eq!(NEW_CALLBACK_CALLS.load(Ordering::SeqCst), 1);
    assert_eq!(OLD_CALLBACK_CALLS.load(Ordering::SeqCst), 0);
    unsafe { soma_bufferevent_free(replacement) };
    assert_eq!(backend_counts(), baseline);

    writer.write_all(b"after")?;
    let mut after = [0; 5];
    transferred.read_exact(&mut after)?;
    assert_eq!(&after, b"after");
    assert_fd_open(
        transferred.as_raw_fd(),
        "replacement watcher release closed the transferred FD",
    );
    assert_eq!(FREE_CALLBACK_CALLS.load(Ordering::SeqCst), 1);
    assert_eq!(OLD_CALLBACK_CALLS.load(Ordering::SeqCst), 0);

    unsafe { freezero(follower.cast(), size_of::<TmuxJob>()) };
    drop(transferred);
    drop(writer);
    assert_eq!(open_fd_count(), fd_baseline);
    Ok(())
}

unsafe fn proc_peer_owner_cycles(baseline: BackendCounts, fd_baseline: usize) {
    unsafe {
        crate::app::tmux::socket_path = c"/tmp/work/sockets/wp9-owner.sock".as_ptr();
    }

    for cycle in 0..CYCLES {
        assert_eq!(
            backend_counts(),
            baseline,
            "cycle {cycle}: dirty proc baseline"
        );
        let process = unsafe { proc_start(c"wp9-owner".as_ptr()) };
        assert!(
            !process.is_null(),
            "cycle {cycle}: proc_start returned NULL"
        );
        assert_eq!(
            backend_counts(),
            baseline,
            "cycle {cycle}: proc_start created backend state"
        );

        let (peer_end, writer) =
            UnixStream::pair().expect("failed to create owned peer socketpair");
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
        assert!(
            !peer.is_null(),
            "cycle {cycle}: proc_add_peer returned NULL"
        );
        let old_event = unsafe { (*peer).event };
        assert_eq!(
            backend_counts(),
            baseline.with_delta(BackendCounts {
                events: 1,
                registrations: 1,
                ..BackendCounts::default()
            }),
            "cycle {cycle}: proc peer did not own one event and one FD registration",
        );
        assert_eq!(unsafe { soma_event_initialized(&raw const old_event) }, 1);
        assert_fd_open(peer_fd, "proc peer FD was closed before owner destruction");

        let fd_sources_before_send = active()
            .expect("Tokio backend disappeared")
            .host
            .fd_source_creations_for_test();
        assert_eq!(
            unsafe { proc_send(peer, msgtype::MSG_COMMAND, -1, std::ptr::null(), 0) },
            0,
        );
        let fd_sources_after_first_send = active()
            .expect("Tokio backend disappeared")
            .host
            .fd_source_creations_for_test();
        assert_eq!(fd_sources_after_first_send, fd_sources_before_send + 1);
        for _ in 0..2 {
            assert_eq!(
                unsafe { proc_send(peer, msgtype::MSG_COMMAND, -1, std::ptr::null(), 0) },
                0,
            );
        }
        assert_eq!(
            active()
                .expect("Tokio backend disappeared")
                .host
                .fd_source_creations_for_test(),
            fd_sources_after_first_send,
            "queue-nonempty sends recreated the same peer FD source",
        );

        unsafe { soma_event_del(&raw mut (*peer).event) };
        active()
            .expect("Tokio backend disappeared")
            .host
            .fail_next_capacity_for_test();
        assert_eq!(
            unsafe { soma_event_add(&raw mut (*peer).event, std::ptr::null()) },
            -1
        );
        assert_eq!(
            unsafe { *__errno_location() },
            crate::platform::libc_bindings::ENOMEM
        );
        assert_eq!(
            unsafe { soma_event_pending(&raw const (*peer).event, EV_WRITE, std::ptr::null_mut()) },
            0
        );
        assert_eq!(
            unsafe { proc_send(peer, msgtype::MSG_COMMAND, -1, std::ptr::null(), 0) },
            0
        );
        assert_eq!(
            unsafe { soma_event_pending(&raw const (*peer).event, EV_WRITE, std::ptr::null_mut()) },
            c_int::from(EV_WRITE),
            "nonempty queue did not restore write interest after a failed arm",
        );

        unsafe { proc_remove_peer(peer) };
        assert_eq!(
            backend_counts(),
            baseline,
            "cycle {cycle}: proc peer backend state leaked"
        );
        assert_eq!(unsafe { soma_event_initialized(&raw const old_event) }, 0);
        unsafe { *__errno_location() = 0 };
        assert_eq!(unsafe { fcntl(peer_fd, F_GETFD) }, -1);
        assert_eq!(unsafe { *__errno_location() }, EBADF);
        assert_fd_open(
            writer_fd,
            "proc peer destruction closed the unowned socket end",
        );
        assert_eq!(open_fd_count(), fd_baseline + 1);

        drop(writer);
        assert_eq!(open_fd_count(), fd_baseline);
        unsafe { free((*process).name.cast_mut().cast()) };
        unsafe { free(process.cast::<c_void>()) };
        assert_eq!(
            backend_counts(),
            baseline,
            "cycle {cycle}: proc fixture cleanup changed backend state"
        );
    }
}

unsafe fn input_owner_cycles(baseline: BackendCounts, fd_baseline: usize) {
    assert_eq!(core::mem::offset_of!(input_ctx, cell), 0x58);
    assert_eq!(core::mem::offset_of!(input_ctx, last), 0x310);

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
        assert_eq!(
            input.addr() % 64,
            0,
            "cycle {cycle}: input_ctx is not 64-byte aligned"
        );
        let request_event = unsafe { (*input).request_timer };
        let ground_event = unsafe { (*input).ground_timer };
        let pending = unsafe { input_pending(input) };
        assert!(!pending.is_null());
        let buffer_token = unsafe { (*pending).token };

        let live = baseline.with_delta(BackendCounts {
            objects: 1,
            buffers: 1,
            events: 2,
            ..BackendCounts::default()
        });
        assert_eq!(
            backend_counts(),
            live,
            "cycle {cycle}: input owner counts differ"
        );
        assert_eq!(open_fd_count(), fd_baseline);
        assert_eq!(
            unsafe { soma_event_initialized(&raw const request_event) },
            1
        );
        assert_eq!(
            unsafe { soma_event_initialized(&raw const ground_event) },
            1
        );
        assert!(
            active()
                .and_then(|backend| backend.buffer(buffer_token))
                .is_some()
        );

        let bytes = b"owner";
        assert_eq!(
            unsafe { soma_evbuffer_add(pending, bytes.as_ptr().cast(), bytes.len()) },
            0,
        );
        assert_eq!(unsafe { soma_evbuffer_get_length(pending) }, bytes.len());
        unsafe { input_reset(input, 0) };
        assert_eq!(
            backend_counts(),
            live,
            "cycle {cycle}: input_reset changed owner counts"
        );

        unsafe { input_free(input) };
        assert_eq!(
            backend_counts(),
            baseline,
            "cycle {cycle}: input backend state leaked"
        );
        assert_eq!(open_fd_count(), fd_baseline);
        assert_eq!(
            unsafe { soma_event_initialized(&raw const request_event) },
            0
        );
        assert_eq!(
            unsafe { soma_event_initialized(&raw const ground_event) },
            0
        );
        assert!(
            active()
                .and_then(|backend| backend.buffer(buffer_token))
                .is_none()
        );
    }
}

unsafe fn monitor_owner_cycles(baseline: BackendCounts, fd_baseline: usize) {
    for cycle in 0..CYCLES {
        let monitor =
            unsafe { monitor_create_session(std::ptr::null_mut(), None, std::ptr::null_mut()) };
        assert!(
            !monitor.is_null(),
            "cycle {cycle}: monitor_create_session returned NULL"
        );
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
        let timer = unsafe { (*monitor).timer };
        let live = baseline.with_delta(BackendCounts {
            events: 1,
            ..BackendCounts::default()
        });
        assert_eq!(
            backend_counts(),
            live,
            "cycle {cycle}: monitor timer counts differ"
        );
        assert_eq!(open_fd_count(), fd_baseline);
        assert_eq!(unsafe { soma_event_initialized(&raw const timer) }, 1);
        assert_ne!(
            unsafe { soma_event_pending(&raw const timer, EV_TIMEOUT, std::ptr::null_mut()) },
            0,
        );

        unsafe { monitor_remove(monitor, c"owner".as_ptr()) };
        assert_eq!(
            backend_counts(),
            live,
            "cycle {cycle}: monitor_remove released its reusable owner"
        );
        assert_eq!(unsafe { soma_event_initialized(&raw const timer) }, 1);
        assert_eq!(
            unsafe { soma_event_pending(&raw const timer, EV_TIMEOUT, std::ptr::null_mut()) },
            0,
        );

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
        assert_eq!(unsafe { (*monitor).timer.token }, timer.token);
        assert_eq!(backend_counts(), live);

        unsafe { monitor_destroy(monitor) };
        assert_eq!(
            backend_counts(),
            baseline,
            "cycle {cycle}: monitor backend state leaked"
        );
        assert_eq!(open_fd_count(), fd_baseline);
        assert_eq!(unsafe { soma_event_initialized(&raw const timer) }, 0);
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
