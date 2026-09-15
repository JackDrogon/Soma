#![cfg(not(feature = "tokio-backend"))]

use std::ffi::{CStr, c_void};
use std::io::{Read, Write};
use std::mem::size_of;
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd};
use std::os::unix::net::UnixStream;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use core::ffi::{c_int, c_short};
use soma::src::compat::freezero::freezero;
use soma::src::job::{
    C2Rust_Unnamed_37, EV_READ, EV_WRITE, bufferevent, job, job_transfer, joblist, pid_t,
};
use soma::src::xmalloc::{xcalloc, xstrdup};

const EVLOOP_ONCE: c_int = 0x01;
const EVLOOP_NONBLOCK: c_int = 0x02;
const FREE_DATA_MARKER: u64 = 0x5750_3262_4a4f_4221;
const FIXTURE_TTY: &[u8] = b"/dev/pts/wp2b\0";

static FREE_CALLBACK_CALLS: AtomicUsize = AtomicUsize::new(0);
static FREE_DATA_WAS_VALID: AtomicBool = AtomicBool::new(false);
static OLD_CALLBACK_CALLS: AtomicUsize = AtomicUsize::new(0);
static NEW_CALLBACK_CALLS: AtomicUsize = AtomicUsize::new(0);

#[repr(C)]
struct FreeCallbackData {
    marker: u64,
}

unsafe extern "C" {
    #[link_name = "soma_event_init"]
    fn facade_event_init() -> *mut c_void;
    #[link_name = "soma_event_loop"]
    fn facade_event_loop(flags: c_int) -> c_int;
    #[link_name = "soma_bufferevent_new"]
    fn facade_bufferevent_new(
        fd: c_int,
        read_callback: Option<unsafe extern "C" fn(*mut bufferevent, *mut c_void)>,
        write_callback: Option<unsafe extern "C" fn(*mut bufferevent, *mut c_void)>,
        event_callback: Option<unsafe extern "C" fn(*mut bufferevent, c_short, *mut c_void)>,
        argument: *mut c_void,
    ) -> *mut bufferevent;
    #[link_name = "soma_bufferevent_free"]
    fn facade_bufferevent_free(buffer_event: *mut bufferevent);
    #[link_name = "soma_bufferevent_enable"]
    fn facade_bufferevent_enable(buffer_event: *mut bufferevent, events: c_short) -> c_int;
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

unsafe extern "C" fn count_old_data_callback(
    _buffer_event: *mut bufferevent,
    _argument: *mut c_void,
) {
    OLD_CALLBACK_CALLS.fetch_add(1, Ordering::SeqCst);
}

unsafe extern "C" fn count_old_event_callback(
    _buffer_event: *mut bufferevent,
    _events: c_short,
    _argument: *mut c_void,
) {
    OLD_CALLBACK_CALLS.fetch_add(1, Ordering::SeqCst);
}

unsafe extern "C" fn count_new_data_callback(
    _buffer_event: *mut bufferevent,
    _argument: *mut c_void,
) {
    NEW_CALLBACK_CALLS.fetch_add(1, Ordering::SeqCst);
}

fn run_isolated_child(test_name: &str, environment: &str) {
    let test_executable = std::env::current_exe().expect("missing current test executable");
    let status = Command::new("/usr/bin/timeout")
        .args(["--signal=TERM", "--kill-after=1s", "5s"])
        .arg(test_executable)
        .args(["--exact", test_name, "--nocapture"])
        .env(environment, "1")
        .status()
        .expect("failed to launch isolated job_transfer test");
    assert!(status.success(), "isolated job_transfer test failed: {status}");
}

#[test]
fn actual_job_transfer_contract_in_private_process() {
    run_isolated_child("job_transfer_contract_child", "SOMA_JOB_TRANSFER_CHILD");
}

#[test]
fn job_transfer_contract_child() {
    if std::env::var_os("SOMA_JOB_TRANSFER_CHILD").is_none() {
        return;
    }

    FREE_CALLBACK_CALLS.store(0, Ordering::SeqCst);
    FREE_DATA_WAS_VALID.store(false, Ordering::SeqCst);
    OLD_CALLBACK_CALLS.store(0, Ordering::SeqCst);
    NEW_CALLBACK_CALLS.store(0, Ordering::SeqCst);

    // This fixture covers transfer teardown directly; it does not exercise job_run startup.
    unsafe {
        assert!(!facade_event_init().is_null());

        let (reader, mut writer) = UnixStream::pair().expect("failed to create socketpair");
        reader
            .set_nonblocking(true)
            .expect("failed to make reader nonblocking");
        writer
            .set_nonblocking(true)
            .expect("failed to make writer nonblocking");

        let job_ptr = xcalloc(1, size_of::<job>()).cast::<job>();
        let follower = xcalloc(1, size_of::<job>()).cast::<job>();
        let free_data = xcalloc(1, size_of::<FreeCallbackData>()).cast::<FreeCallbackData>();
        (*free_data).marker = FREE_DATA_MARKER;

        (*job_ptr).state = C2Rust_Unnamed_37::JOB_RUNNING;
        (*job_ptr).cmd = xstrdup(b"job-transfer-fixture\0".as_ptr().cast());
        (*job_ptr).pid = -1;
        std::ptr::copy_nonoverlapping(
            FIXTURE_TTY.as_ptr().cast(),
            (*job_ptr).tty.as_mut_ptr(),
            FIXTURE_TTY.len(),
        );
        // The C fixture is the sole FD owner until job_transfer returns it.
        (*job_ptr).fd = reader.into_raw_fd();
        let fixture_fd = (*job_ptr).fd;
        (*job_ptr).freecb = Some(free_fixture_data);
        (*job_ptr).data = free_data.cast();

        let old_buffer_event = facade_bufferevent_new(
            fixture_fd,
            Some(count_old_data_callback),
            Some(count_old_data_callback),
            Some(count_old_event_callback),
            std::ptr::null_mut(),
        );
        assert!(!old_buffer_event.is_null());
        assert_eq!(
            facade_bufferevent_enable(old_buffer_event, (EV_READ | EV_WRITE) as c_short),
            0,
        );
        (*job_ptr).event = old_buffer_event;

        let mut jobs = joblist { lh_first: job_ptr };
        (*job_ptr).entry.le_next = follower;
        (*job_ptr).entry.le_prev = &raw mut jobs.lh_first;
        (*follower).entry.le_prev = &raw mut (*job_ptr).entry.le_next;

        writer
            .write_all(b"primed")
            .expect("failed to prime old bufferevent readiness");

        let mut transferred_pid: pid_t = 0;
        let mut transferred_tty = [0; 32];
        let transferred_fd = job_transfer(
            job_ptr,
            &raw mut transferred_pid,
            transferred_tty.as_mut_ptr(),
            transferred_tty.len(),
        );

        assert_eq!(jobs.lh_first, follower);
        assert_eq!((*follower).entry.le_prev, &raw mut jobs.lh_first);
        assert_eq!(transferred_pid, -1);
        assert_eq!(
            CStr::from_ptr(transferred_tty.as_ptr()).to_bytes(),
            &FIXTURE_TTY[..FIXTURE_TTY.len() - 1],
        );
        assert_eq!(transferred_fd, fixture_fd);
        assert_eq!(FREE_CALLBACK_CALLS.load(Ordering::SeqCst), 1);
        assert!(FREE_DATA_WAS_VALID.load(Ordering::SeqCst));

        assert_ne!(facade_event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK), -1);
        assert_eq!(OLD_CALLBACK_CALLS.load(Ordering::SeqCst), 0);

        let mut transferred = UnixStream::from_raw_fd(transferred_fd);
        let mut primed = [0; 6];
        transferred
            .read_exact(&mut primed)
            .expect("transferred FD could not read primed bytes");
        assert_eq!(&primed, b"primed");

        writer
            .write_all(b"direct")
            .expect("failed to write fresh bytes after transfer");
        let mut direct = [0; 6];
        transferred
            .read_exact(&mut direct)
            .expect("transferred FD could not read fresh bytes");
        assert_eq!(&direct, b"direct");

        // The replacement BEv borrows the FD from this one adopted owner.
        let new_buffer_event = facade_bufferevent_new(
            transferred.as_raw_fd(),
            Some(count_new_data_callback),
            None,
            None,
            std::ptr::null_mut(),
        );
        assert!(!new_buffer_event.is_null());
        assert_eq!(
            facade_bufferevent_enable(new_buffer_event, EV_READ as c_short),
            0,
        );
        writer
            .write_all(b"new-owner")
            .expect("failed to prime new bufferevent owner");
        assert_eq!(facade_event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK), 0);
        assert_eq!(NEW_CALLBACK_CALLS.load(Ordering::SeqCst), 1);
        assert_eq!(OLD_CALLBACK_CALLS.load(Ordering::SeqCst), 0);
        facade_bufferevent_free(new_buffer_event);

        writer
            .write_all(b"after")
            .expect("failed to write after new bufferevent release");
        let mut after = [0; 5];
        transferred
            .read_exact(&mut after)
            .expect("new bufferevent owner closed the transferred FD");
        assert_eq!(&after, b"after");
        assert_eq!(FREE_CALLBACK_CALLS.load(Ordering::SeqCst), 1);
        assert_eq!(OLD_CALLBACK_CALLS.load(Ordering::SeqCst), 0);

        freezero(follower.cast(), size_of::<job>());
    }
}
