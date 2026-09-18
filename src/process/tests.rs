use std::alloc::{GlobalAlloc, Layout, System};
use std::ffi::{CStr, CString};
use std::fs::{File, Permissions};
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};
use std::time::{Duration, Instant};

use core::ffi::c_int;

use crate::environment::{
    ENVIRON_HIDDEN, environ as TmuxEnvironment, environ_clear, environ_create, environ_free,
    environ_set,
};
use crate::platform::libc_bindings::{
    __errno_location, __sighandler_t, __sigset_t, _exit, ECHILD, F_SETFD, FD_CLOEXEC, SA_RESTART,
    SIG_BLOCK, SIG_DFL, SIG_SETMASK, SIGCHLD, SIGCONT, SIGHUP, SIGINT, SIGPIPE, SIGQUIT, SIGTERM,
    SIGTSTP, SIGTTIN, SIGTTOU, SIGUSR1, SIGUSR2, SIGWINCH, WNOHANG, WUNTRACED, fcntl, fork, getpid,
    intptr_t, kill, libc_sigaction, sigaction, sigaction_handler, sigfillset, sigprocmask,
    sigset_t, waitpid,
};
use crate::process::job::{
    JOB_PTY, JOB_SHOWSTDERR, job as TmuxJob, job_check_died, job_get_event, job_get_status,
    job_run, job_transfer,
};
use crate::process::{
    ChildEnvp, PipePaneSpawnData, PreparedArgv, PreparedEnvironment, PwdMode,
    clear_preparation_allocation_failure, fail_preparation_allocation_at, pipe_pane_child_exec,
};
use crate::runtime::backend::{
    soma_bufferevent_get_input as test_bufferevent_get_input,
    soma_evbuffer_get_length as test_evbuffer_get_length, soma_event_loop as test_event_loop,
};

const CHILD_TEST: &str = "process::tests::process_spawn_contract_child";
pub(crate) const CHILD_DEADLINE: Duration = Duration::from_secs(2);
const SIGKILL: c_int = 9;
const SIGSTOP: c_int = 19;
pub(crate) const ALLOCATOR_FAILURE: c_int = 90;
// Base environment bytes and pointers are allocations 0 and 1. Allocation 2
// is the requested-cwd PWD backing; job argv0 stays on the canonical C allocator.
const JOB_REQUESTED_PWD_BACKING_ALLOCATION: usize = 2;
const F_DUPFD: c_int = 0;
const F_GETFD: c_int = 1;
const INHERITED_FD_MINIMUM: c_int = 200;
const EVLOOP_ONCE: c_int = 0x01;
const EVLOOP_NONBLOCK: c_int = 0x02;
const EXPECTED_RESET_SIGNALS: [c_int; 11] = [
    SIGPIPE, SIGTSTP, SIGINT, SIGQUIT, SIGHUP, SIGCHLD, SIGCONT, SIGTERM, SIGUSR1, SIGUSR2,
    SIGWINCH,
];

static FORBID_CHILD_ALLOCATIONS: AtomicBool = AtomicBool::new(false);
static ALLOCATION_ALLOWED_PID: AtomicUsize = AtomicUsize::new(0);
static JOB_COMPLETED: AtomicBool = AtomicBool::new(false);
static JOB_COMPLETION_STATUS: AtomicUsize = AtomicUsize::new(0);
static JOB_COMPLETION_OUTPUT_LENGTH: AtomicUsize = AtomicUsize::new(0);

fn child_allocations_are_forbidden() -> bool {
    FORBID_CHILD_ALLOCATIONS.load(Ordering::Relaxed)
        && ALLOCATION_ALLOWED_PID.load(Ordering::Relaxed) != unsafe { getpid() } as usize
}

pub(crate) fn fork_allocator_trap_state() -> (bool, usize) {
    (
        FORBID_CHILD_ALLOCATIONS.load(Ordering::Relaxed),
        ALLOCATION_ALLOWED_PID.load(Ordering::Relaxed),
    )
}

struct ForkAwareTestAllocator;

#[global_allocator]
static TEST_ALLOCATOR: ForkAwareTestAllocator = ForkAwareTestAllocator;

unsafe impl GlobalAlloc for ForkAwareTestAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if child_allocations_are_forbidden() {
            _exit(ALLOCATOR_FAILURE);
        }
        System.alloc(layout)
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if child_allocations_are_forbidden() {
            _exit(ALLOCATOR_FAILURE);
        }
        System.alloc_zeroed(layout)
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if child_allocations_are_forbidden() {
            _exit(ALLOCATOR_FAILURE);
        }
        System.realloc(pointer, layout, new_size)
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        if child_allocations_are_forbidden() {
            _exit(ALLOCATOR_FAILURE);
        }
        System.dealloc(pointer, layout);
    }
}

struct SpawnedChild {
    child: OwnedChild,
    pipe: UnixStream,
}

pub(crate) struct OwnedChild {
    pid: c_int,
    reaped: bool,
}

pub(crate) struct ForkAllocatorTrapGuard {
    previous_forbid: bool,
    previous_allowed_pid: usize,
}

#[derive(Clone, Copy)]
enum WaitTarget {
    Exited,
    Stopped,
}

impl OwnedChild {
    pub(crate) fn new(pid: c_int) -> Self {
        Self { pid, reaped: false }
    }

    pub(crate) fn pid(&self) -> c_int {
        self.pid
    }

    pub(crate) fn assert_running(&mut self) {
        let mut status = 0;
        match unsafe { waitpid(self.pid, &raw mut status, WNOHANG) } {
            0 => {}
            result if result == self.pid => {
                self.reaped = true;
                panic!(
                    "child {} exited before parent release: {status:#x}",
                    self.pid
                );
            }
            result => panic!(
                "waitpid({}, WNOHANG) failed with {result}, errno {}",
                self.pid,
                last_errno()
            ),
        }
    }

    pub(crate) fn wait_exited(&mut self) -> c_int {
        self.wait_for(WaitTarget::Exited)
    }

    fn wait_stopped(&mut self) {
        self.wait_for(WaitTarget::Stopped);
    }

    fn wait_for(&mut self, target: WaitTarget) -> c_int {
        let deadline = Instant::now() + CHILD_DEADLINE;
        let options = WNOHANG
            | match target {
                WaitTarget::Exited => 0,
                WaitTarget::Stopped => WUNTRACED,
            };

        loop {
            let mut status = 0;
            match unsafe { waitpid(self.pid, &raw mut status, options) } {
                result if result == self.pid => match target {
                    WaitTarget::Stopped if status & 0xff == 0x7f => return status,
                    WaitTarget::Stopped => {
                        self.reaped = true;
                        panic!("child {} exited before stopping: {status:#x}", self.pid);
                    }
                    WaitTarget::Exited => {
                        self.reaped = true;
                        return status;
                    }
                },
                0 if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                0 => panic!("child {} exceeded {CHILD_DEADLINE:?}", self.pid),
                result => panic!(
                    "waitpid({}) failed with {result}, errno {}",
                    self.pid,
                    last_errno()
                ),
            }
        }
    }
}

impl Drop for OwnedChild {
    fn drop(&mut self) {
        if self.reaped {
            return;
        }

        let mut status = 0;
        match unsafe { waitpid(self.pid, &raw mut status, WNOHANG) } {
            result if result == self.pid => {
                self.reaped = true;
                return;
            }
            -1 if last_errno() == ECHILD => {
                self.reaped = true;
                return;
            }
            -1 => {
                eprintln!(
                    "[wp3 pipe] cleanup waitpid({}) failed, errno {}",
                    self.pid,
                    last_errno()
                );
                return;
            }
            0 => {}
            result => {
                eprintln!("[wp3 pipe] cleanup waitpid({}) returned {result}", self.pid);
                return;
            }
        }

        if unsafe { kill(self.pid, SIGKILL) } == -1 {
            eprintln!(
                "[wp3 pipe] cleanup kill({}) failed, errno {}",
                self.pid,
                last_errno()
            );
        }

        let deadline = Instant::now() + CHILD_DEADLINE;
        loop {
            match unsafe { waitpid(self.pid, &raw mut status, WNOHANG) } {
                result if result == self.pid => {
                    self.reaped = true;
                    return;
                }
                -1 if last_errno() == ECHILD => {
                    self.reaped = true;
                    return;
                }
                -1 => {
                    eprintln!(
                        "[wp3 pipe] cleanup reap waitpid({}) failed, errno {}",
                        self.pid,
                        last_errno()
                    );
                    return;
                }
                0 if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                0 => {
                    eprintln!(
                        "[wp3 pipe] cleanup could not reap child {} within {CHILD_DEADLINE:?}",
                        self.pid
                    );
                    return;
                }
                result => {
                    eprintln!("[wp3 pipe] cleanup waitpid({}) returned {result}", self.pid);
                    return;
                }
            }
        }
    }
}

impl ForkAllocatorTrapGuard {
    pub(crate) fn enable() -> Self {
        let previous_allowed_pid =
            ALLOCATION_ALLOWED_PID.swap(unsafe { getpid() } as usize, Ordering::Relaxed);
        let previous_forbid = FORBID_CHILD_ALLOCATIONS.swap(true, Ordering::Relaxed);
        Self {
            previous_forbid,
            previous_allowed_pid,
        }
    }
}

impl Drop for ForkAllocatorTrapGuard {
    fn drop(&mut self) {
        FORBID_CHILD_ALLOCATIONS.store(false, Ordering::Relaxed);
        ALLOCATION_ALLOWED_PID.store(self.previous_allowed_pid, Ordering::Relaxed);
        FORBID_CHILD_ALLOCATIONS.store(self.previous_forbid, Ordering::Relaxed);
    }
}

pub(crate) struct SignalMaskGuard {
    previous: sigset_t,
    active: bool,
}

struct CompanionThread {
    running: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl CompanionThread {
    fn start() -> Self {
        let running = Arc::new(AtomicBool::new(true));
        let started = Arc::new(Barrier::new(2));
        let thread_running = Arc::clone(&running);
        let thread_started = Arc::clone(&started);
        let handle = std::thread::spawn(move || {
            thread_started.wait();
            while thread_running.load(Ordering::Acquire) {
                std::thread::yield_now();
            }
        });
        started.wait();
        Self {
            running,
            handle: Some(handle),
        }
    }

    fn finish(mut self) {
        self.running.store(false, Ordering::Release);
        self.handle
            .take()
            .expect("companion thread handle missing")
            .join()
            .expect("active companion thread panicked");
    }
}

impl Drop for CompanionThread {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Release);
        if let Some(handle) = self.handle.take()
            && handle.join().is_err()
        {
            eprintln!("[wp3 pipe] companion thread panicked during cleanup");
        }
    }
}

impl SignalMaskGuard {
    pub(crate) fn block_all() -> Self {
        let mut all_signals = sigset_t { __val: [0; 16] };
        let mut previous = sigset_t { __val: [0; 16] };
        assert_eq!(
            unsafe { sigfillset(&raw mut all_signals) },
            0,
            "sigfillset failed"
        );
        assert_eq!(
            unsafe { sigprocmask(SIG_BLOCK, &all_signals, &raw mut previous) },
            0,
            "failed to block signals, errno {}",
            last_errno()
        );
        Self {
            previous,
            active: true,
        }
    }

    pub(crate) fn previous(&self) -> sigset_t {
        self.previous
    }

    pub(crate) fn restore(&mut self) {
        if !self.active {
            return;
        }
        assert_eq!(
            unsafe { sigprocmask(SIG_SETMASK, &self.previous, std::ptr::null_mut()) },
            0,
            "failed to restore signal mask, errno {}",
            last_errno()
        );
        self.active = false;
    }
}

impl Drop for SignalMaskGuard {
    fn drop(&mut self) {
        if self.active
            && unsafe { sigprocmask(SIG_SETMASK, &self.previous, std::ptr::null_mut()) } == -1
        {
            eprintln!(
                "[wp3 pipe] failed to restore signal mask during cleanup, errno {}",
                last_errno()
            );
        }
    }
}

pub(crate) fn last_errno() -> c_int {
    unsafe { *__errno_location() }
}

fn private_child(case: &str) -> std::process::ExitStatus {
    let executable = std::env::current_exe().expect("missing current unit-test executable");
    let working_directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("_ref/tmp");
    assert!(
        working_directory.is_dir(),
        "missing private child working directory"
    );

    eprintln!("[wp3 pipe] case={case} phase=launch");
    let status = Command::new("/usr/bin/prlimit")
        .args([
            "--core=0",
            "--",
            "/usr/bin/timeout",
            "--signal=TERM",
            "--kill-after=1s",
            "5s",
        ])
        .arg(executable)
        .args(["--exact", CHILD_TEST, "--nocapture", "--test-threads=1"])
        .current_dir(working_directory)
        .env("SOMA_PROCESS_SPAWN_CASE", case)
        .status()
        .unwrap_or_else(|error| panic!("failed to launch private {case} test: {error}"));
    eprintln!("[wp3 pipe] case={case} phase=complete status={status}");
    status
}

#[test]
fn pipe_pane_spawn_contracts_run_in_private_processes() {
    for case in [
        "default",
        "input-only",
        "output-only",
        "both",
        "raw-command",
        "fd-closure",
        "setup-failure",
        "async-nonzero",
        "owned-child-unwind",
        "signals",
        "multithreaded-parent",
    ] {
        let status = private_child(case);
        assert!(status.success(), "private {case} test failed: {status}");
    }
}

#[test]
fn fork_allocator_detector_controls_run_in_private_processes() {
    let allowed = private_child("allocator-allowed");
    assert!(
        allowed.success(),
        "allowed allocator control failed: {allowed}"
    );

    let alloc_forbidden = private_child("allocator-alloc-forbidden");
    assert_eq!(
        alloc_forbidden.code(),
        Some(ALLOCATOR_FAILURE),
        "alloc detector control was not trapped: {alloc_forbidden}"
    );

    let forbidden = private_child("allocator-dealloc-forbidden");
    assert_eq!(
        forbidden.code(),
        Some(ALLOCATOR_FAILURE),
        "dealloc detector control was not trapped: {forbidden}"
    );
}

#[test]
fn job_spawn_contracts_run_in_private_processes() {
    for case in [
        "job-preparation",
        "job-raw-exec",
        "job-unselected-env-oom",
        "job-selected-env-oom",
        "job-socket-stderr",
        "job-pty",
    ] {
        let status = private_child(case);
        assert!(status.success(), "private {case} test failed: {status}");
    }
}

#[test]
fn process_spawn_contract_child() {
    let Some(case) = std::env::var_os("SOMA_PROCESS_SPAWN_CASE") else {
        return;
    };

    let case = case.to_str().expect("spawn case name is not UTF-8");
    eprintln!("[wp3 pipe] case={case} phase=exercise");
    match case {
        "default" => direction_case(
            b"printf hidden-default-output; IFS= read -r line; [ \"$line\" = default-input ]",
            true,
            false,
            b"default-input\n",
            b"",
        ),
        "input-only" => direction_case(
            b"if IFS= read -r line; then exit 4; fi; printf input-only-output; printf hidden-stderr >&2",
            false,
            true,
            b"",
            b"input-only-output",
        ),
        "output-only" => direction_case(
            b"printf hidden-output-only-output; IFS= read -r line; [ \"$line\" = output-only-input ]",
            true,
            false,
            b"output-only-input\n",
            b"",
        ),
        "both" => direction_case(
            b"IFS= read -r line; printf 'reply:%s' \"$line\"; printf hidden-stderr >&2",
            true,
            true,
            b"duplex\n",
            b"reply:duplex",
        ),
        "raw-command" => direction_case(
            b"printf '%s' 'raw-\xff-argument'",
            false,
            true,
            b"",
            b"raw-\xff-argument",
        ),
        "fd-closure" => descriptor_closure_case(),
        "setup-failure" => setup_failure_exits_one(),
        "async-nonzero" => asynchronous_shell_failure_is_not_a_startup_failure(),
        "owned-child-unwind" => owned_child_kills_and_reaps_on_unwind(),
        "signals" => signal_dispositions_and_mask_are_preserved(),
        "multithreaded-parent" => spawn_with_another_active_thread(),
        "allocator-allowed" => allocator_allowed_control(),
        "allocator-alloc-forbidden" => allocator_alloc_forbidden_control(),
        "allocator-dealloc-forbidden" => allocator_dealloc_forbidden_control(),
        "job-preparation" => job_preparation_contracts(),
        "job-raw-exec" => job_raw_exec_contracts(),
        "job-unselected-env-oom" => job_unselected_environment_oom_is_ignored(),
        "job-selected-env-oom" => job_selected_environment_oom_is_asynchronous(),
        "job-socket-stderr" => job_socket_stderr_contract(),
        "job-pty" => job_pty_contract(),
        unknown => panic!("unknown spawn case: {unknown}"),
    }
}

fn allocator_allowed_control() {
    let layout = Layout::new::<u64>();
    let pointer = unsafe { GlobalAlloc::alloc(&TEST_ALLOCATOR, layout) };
    assert!(!pointer.is_null(), "allocator control allocation failed");
    unsafe { GlobalAlloc::dealloc(&TEST_ALLOCATOR, pointer, layout) };
}

fn allocator_alloc_forbidden_control() {
    FORBID_CHILD_ALLOCATIONS.store(true, Ordering::Relaxed);
    let layout = Layout::new::<u64>();
    unsafe { GlobalAlloc::alloc(&TEST_ALLOCATOR, layout) };
    unsafe { _exit(91) };
}

fn allocator_dealloc_forbidden_control() {
    let layout = Layout::new::<u64>();
    let pointer = unsafe { GlobalAlloc::alloc(&TEST_ALLOCATOR, layout) };
    if pointer.is_null() {
        unsafe { _exit(92) };
    }
    FORBID_CHILD_ALLOCATIONS.store(true, Ordering::Relaxed);
    unsafe { GlobalAlloc::dealloc(&TEST_ALLOCATOR, pointer, layout) };
    unsafe { _exit(91) };
}

fn spawn_shell(command: &[u8], pipe_to_stdin: bool, pipe_from_stdout: bool) -> SpawnedChild {
    spawn_shell_with_child_fd(command, pipe_to_stdin, pipe_from_stdout, None)
}

fn spawn_shell_with_child_fd(
    command: &[u8],
    pipe_to_stdin: bool,
    pipe_from_stdout: bool,
    child_fd_override: Option<c_int>,
) -> SpawnedChild {
    let command = CString::new(command).expect("test command contains NUL");
    let (parent_pipe, child_pipe) = UnixStream::pair().expect("failed to create test socketpair");
    parent_pipe
        .set_read_timeout(Some(CHILD_DEADLINE))
        .expect("failed to set read deadline");
    parent_pipe
        .set_write_timeout(Some(CHILD_DEADLINE))
        .expect("failed to set write deadline");
    let parent_fd = parent_pipe.as_raw_fd();
    let child_fd = child_pipe.as_raw_fd();

    let mut signal_mask = SignalMaskGuard::block_all();
    let spawn = PipePaneSpawnData::prepare(
        command.as_ptr(),
        signal_mask.previous,
        [parent_fd, child_fd_override.unwrap_or(child_fd)],
        pipe_to_stdin,
        pipe_from_stdout,
    );

    let pid = unsafe { fork() };
    if pid == 0 {
        FORBID_CHILD_ALLOCATIONS.store(true, Ordering::Relaxed);
        unsafe { pipe_pane_child_exec(&spawn) };
    }

    if pid == -1 {
        drop(child_pipe);
        signal_mask.restore();
        panic!("fork failed");
    }
    let child = OwnedChild::new(pid);
    drop(child_pipe);
    signal_mask.restore();

    SpawnedChild {
        child,
        pipe: parent_pipe,
    }
}

fn direction_case(
    command: &[u8],
    pipe_to_stdin: bool,
    pipe_from_stdout: bool,
    input: &[u8],
    expected_output: &[u8],
) {
    let mut child = spawn_shell(command, pipe_to_stdin, pipe_from_stdout);
    if !input.is_empty() {
        child
            .pipe
            .write_all(input)
            .expect("failed to write child input");
        child
            .pipe
            .shutdown(std::net::Shutdown::Write)
            .expect("failed to finish child input");
    }

    let mut output = Vec::new();
    if pipe_from_stdout {
        child
            .pipe
            .read_to_end(&mut output)
            .expect("failed to read child output");
    }
    let status = child.child.wait_exited();
    assert_eq!(exit_code(status), Some(0), "child status {status:#x}");
    assert_eq!(output, expected_output);
}

fn descriptor_closure_case() {
    let source = std::fs::File::open("/dev/null").expect("failed to open inherited test FD source");
    let inherited_fd = unsafe { fcntl(source.as_raw_fd(), F_DUPFD, INHERITED_FD_MINIMUM) };
    assert!(
        inherited_fd >= INHERITED_FD_MINIMUM,
        "failed to duplicate a unique high FD, result {inherited_fd}, errno {}",
        last_errno()
    );
    let inherited = unsafe { std::fs::File::from_raw_fd(inherited_fd) };
    let original_flags = unsafe { fcntl(inherited_fd, F_GETFD) };
    assert_ne!(
        original_flags,
        -1,
        "failed to inspect inherited FD flags, errno {}",
        last_errno()
    );
    assert_eq!(
        unsafe { fcntl(inherited_fd, F_SETFD, original_flags & !FD_CLOEXEC) },
        0,
        "failed to clear inherited FD CLOEXEC, errno {}",
        last_errno()
    );
    let inheritable_flags = unsafe { fcntl(inherited_fd, F_GETFD) };
    assert_ne!(
        inheritable_flags,
        -1,
        "failed to recheck inherited FD flags, errno {}",
        last_errno()
    );
    assert_eq!(inheritable_flags & FD_CLOEXEC, 0, "test FD remains CLOEXEC");

    let inherited_fd = inherited.as_raw_fd();
    let command = format!(
        "if [ ! -e /proc/self/fd/{inherited_fd} ]; then printf fd-closed; else printf fd-open; fi"
    );
    let plain_exec = Command::new("/bin/sh")
        .args(["-c", &command])
        .output()
        .expect("failed to run inheritable FD negative control");
    assert!(
        plain_exec.status.success(),
        "plain exec control failed: {plain_exec:?}"
    );
    assert_eq!(plain_exec.stdout, b"fd-open");

    let mut child = spawn_shell(command.as_bytes(), false, true);
    let mut output = Vec::new();
    child
        .pipe
        .read_to_end(&mut output)
        .expect("failed to read closure result");
    let status = child.child.wait_exited();

    assert_eq!(exit_code(status), Some(0));
    assert_eq!(output, b"fd-closed");
    assert_eq!(
        inherited
            .metadata()
            .expect("parent lost inherited FD")
            .len(),
        0
    );
}

fn setup_failure_exits_one() {
    let mut child = spawn_shell_with_child_fd(b"exit 77", true, false, Some(-1));
    let status = child.child.wait_exited();
    assert_eq!(exit_code(status), Some(1));
    assert_ne!(exit_code(status), Some(ALLOCATOR_FAILURE));
}

fn asynchronous_shell_failure_is_not_a_startup_failure() {
    let mut child = spawn_shell(
        b"printf R; IFS= read -r release || exit 6; [ \"$release\" = release ] || exit 6; exit 7",
        true,
        true,
    );
    let mut ready = [0];
    child
        .pipe
        .read_exact(&mut ready)
        .expect("failed to receive shell-ready handshake");
    assert_eq!(ready, *b"R");
    child.child.assert_running();
    child
        .pipe
        .write_all(b"release\n")
        .expect("failed to release waiting shell");
    child
        .pipe
        .shutdown(std::net::Shutdown::Write)
        .expect("failed to finish shell release");
    assert_eq!(exit_code(child.child.wait_exited()), Some(7));
}

fn owned_child_kills_and_reaps_on_unwind() {
    let mut spawned = spawn_shell(
        b"printf R; IFS= read -r release; [ \"$release\" = release ]",
        true,
        true,
    );
    let mut ready = [0];
    spawned
        .pipe
        .read_exact(&mut ready)
        .expect("failed to receive unwind-control handshake");
    assert_eq!(ready, *b"R");
    spawned.child.assert_running();
    let pid = spawned.child.pid();

    eprintln!("[wp3 pipe] case=owned-child-unwind phase=expected-unwind");
    let unwind = std::panic::catch_unwind(move || {
        let _spawned = spawned;
        panic!("expected OwnedChild unwind-control panic");
    });
    eprintln!("[wp3 pipe] case=owned-child-unwind phase=unwind-caught");
    assert!(unwind.is_err(), "unwind control did not panic");

    let _fallback_child = OwnedChild::new(pid);
    let mut status = 0;
    let result = unsafe { waitpid(pid, &raw mut status, WNOHANG) };
    let errno = last_errno();
    assert_eq!(
        result, -1,
        "OwnedChild left child {pid} waitable: {status:#x}"
    );
    assert_eq!(errno, ECHILD, "waitpid({pid}) failed with errno {errno}");
}

fn signal_dispositions_and_mask_are_preserved() {
    let ignored = unsafe { std::mem::transmute::<intptr_t, __sighandler_t>(1) };
    let ignore_action = sigaction {
        __sigaction_handler: sigaction_handler {
            sa_handler: ignored,
        },
        sa_mask: __sigset_t { __val: [0; 16] },
        sa_flags: SA_RESTART,
        sa_restorer: None,
    };
    for signal in EXPECTED_RESET_SIGNALS {
        assert_eq!(
            unsafe { libc_sigaction(signal, &ignore_action, std::ptr::null_mut()) },
            0,
            "failed to install ignored disposition for signal {signal}, errno {}",
            last_errno()
        );
    }
    for signal in [SIGTTIN, SIGTTOU] {
        assert_eq!(
            unsafe { libc_sigaction(signal, &ignore_action, std::ptr::null_mut()) },
            0,
            "failed to install preserved disposition for signal {signal}, errno {}",
            last_errno()
        );
    }

    let mut parent_mask = SignalMaskGuard::block_all();
    let expected_mask = parent_mask.previous;
    let mut blocked_mask = sigset_t { __val: [0; 16] };
    assert_eq!(
        unsafe { sigprocmask(SIG_SETMASK, std::ptr::null(), &raw mut blocked_mask) },
        0,
        "failed to inspect blocked signal mask, errno {}",
        last_errno()
    );
    assert_ne!(
        blocked_mask.__val, expected_mask.__val,
        "signal-mask fixture did not distinguish inherited and restored states"
    );

    let spawn = PipePaneSpawnData::prepare(c"exit".as_ptr(), expected_mask, [-1, -1], false, false);
    let pid = unsafe { fork() };
    if pid == 0 {
        FORBID_CHILD_ALLOCATIONS.store(true, Ordering::Relaxed);
        unsafe {
            let signal_state = spawn.signal_state();
            signal_state.reset_dispositions();
            signal_state.restore_mask();
            let result = inspect_exec_signal_state(&expected_mask, ignored);
            if kill(getpid(), SIGSTOP) == -1 {
                _exit(81);
            }
            _exit(result);
        }
    }
    assert_ne!(pid, -1, "fork failed");
    let mut child = OwnedChild::new(pid);

    let default_action = sigaction {
        __sigaction_handler: sigaction_handler {
            sa_handler: SIG_DFL,
        },
        sa_mask: __sigset_t { __val: [0; 16] },
        sa_flags: SA_RESTART,
        sa_restorer: None,
    };
    unsafe { libc_sigaction(SIGCHLD, &default_action, std::ptr::null_mut()) };
    child.wait_stopped();
    assert_eq!(
        unsafe { kill(child.pid(), SIGCONT) },
        0,
        "failed to continue signal-test child, errno {}",
        last_errno()
    );
    let status = child.wait_exited();

    parent_mask.restore();
    assert_eq!(
        exit_code(status),
        Some(0),
        "signal state status {status:#x}"
    );
}

unsafe fn inspect_exec_signal_state(expected_mask: &sigset_t, ignored: __sighandler_t) -> c_int {
    let mut signal_index = 0;
    while signal_index < EXPECTED_RESET_SIGNALS.len() {
        let failure_base = 10 + signal_index as c_int * 5;
        let mut action = sigaction {
            __sigaction_handler: sigaction_handler {
                sa_handler: ignored,
            },
            sa_mask: __sigset_t { __val: [0; 16] },
            sa_flags: 0,
            sa_restorer: None,
        };
        if libc_sigaction(
            EXPECTED_RESET_SIGNALS[signal_index],
            std::ptr::null(),
            &raw mut action,
        ) == -1
        {
            return failure_base;
        }
        if action.__sigaction_handler.sa_handler.is_some() {
            return failure_base + 1;
        }
        if action.sa_flags & SA_RESTART == 0 {
            return failure_base + 2;
        }
        if action.sa_mask.__val[0] != 0 {
            return failure_base + 3;
        }
        signal_index += 1;
    }

    for (signal, failure) in [(SIGTTIN, 70), (SIGTTOU, 71)] {
        let mut action = sigaction {
            __sigaction_handler: sigaction_handler {
                sa_handler: SIG_DFL,
            },
            sa_mask: __sigset_t { __val: [0; 16] },
            sa_flags: 0,
            sa_restorer: None,
        };
        if libc_sigaction(signal, std::ptr::null(), &raw mut action) == -1
            || std::mem::transmute::<__sighandler_t, intptr_t>(
                action.__sigaction_handler.sa_handler,
            ) != std::mem::transmute::<__sighandler_t, intptr_t>(ignored)
        {
            return failure;
        }
    }

    let mut current_mask = sigset_t { __val: [0; 16] };
    if sigprocmask(SIG_SETMASK, std::ptr::null(), &raw mut current_mask) == -1
        || current_mask.__val != expected_mask.__val
    {
        return 80;
    }
    0
}

fn spawn_with_another_active_thread() {
    let worker = CompanionThread::start();

    let mut child = spawn_shell(b"printf threaded-parent-ok", false, true);
    let mut output = Vec::new();
    child
        .pipe
        .read_to_end(&mut output)
        .expect("failed to read threaded result");
    let status = child.child.wait_exited();
    worker.finish();

    assert_eq!(exit_code(status), Some(0));
    assert_eq!(output, b"threaded-parent-ok");
}

unsafe fn environment_entries(view: ChildEnvp) -> Vec<Vec<u8>> {
    assert!(!view.prep_failed());
    let mut entries = Vec::new();
    let mut pointer = view.pointers();
    while !(*pointer).is_null() {
        entries.push(CStr::from_ptr(*pointer).to_bytes().to_vec());
        pointer = pointer.add(1);
    }
    entries
}

pub(crate) unsafe fn parent_environment_snapshot() -> (*mut *mut std::ffi::c_char, Vec<Vec<u8>>) {
    let pointer = crate::platform::libc_bindings::environ;
    let entries = environment_entries(ChildEnvp::from_raw_for_test(pointer));
    (pointer, entries)
}

pub(crate) unsafe fn assert_parent_environment_unchanged(
    before: (*mut *mut std::ffi::c_char, Vec<Vec<u8>>),
) {
    let after_pointer = crate::platform::libc_bindings::environ;
    assert_eq!(after_pointer, before.0, "parent environ pointer changed");
    assert_eq!(
        environment_entries(ChildEnvp::from_raw_for_test(after_pointer)),
        before.1,
        "parent environ contents changed"
    );
}

pub(crate) unsafe fn set_environment_entry(
    environment: *mut TmuxEnvironment,
    name: &[u8],
    value: Option<&[u8]>,
    flags: c_int,
) {
    let name = CString::new(name).expect("test environment name contains NUL");
    match value {
        Some(value) => {
            let value = CString::new(value).expect("test environment value contains NUL");
            environ_set(
                environment,
                name.as_ptr(),
                flags,
                c"%s".as_ptr(),
                value.as_ptr(),
            );
        }
        None => environ_clear(environment, name.as_ptr()),
    }
}

fn job_preparation_contracts() {
    unsafe {
        let before_pointer = crate::platform::libc_bindings::environ;
        let before_entries = environment_entries(ChildEnvp::from_raw_for_test(before_pointer));
        let environment = environ_create();
        set_environment_entry(environment, b"ZED", Some(b"last"), 0);
        set_environment_entry(environment, b"ALPHA", Some(b"raw-\xff"), 0);
        set_environment_entry(environment, b"EMPTY", Some(b""), 0);
        set_environment_entry(environment, b"PW", Some(b"prefix"), 0);
        set_environment_entry(environment, b"PWD", Some(b"old"), 0);
        set_environment_entry(environment, b"PWD-", Some(b"dash"), 0);
        set_environment_entry(environment, b"PWD0", Some(b"zero"), 0);
        set_environment_entry(environment, b"PX", Some(b"after"), 0);
        set_environment_entry(environment, b"RAW-\xfe", Some(b"non-utf8-name"), 0);
        set_environment_entry(environment, b"SHELL", Some(b"hidden"), ENVIRON_HIDDEN);
        set_environment_entry(environment, b"HIDDEN", Some(b"secret"), ENVIRON_HIDDEN);
        set_environment_entry(environment, b"", Some(b"empty-name"), 0);
        set_environment_entry(environment, b"BAD=NAME", Some(b"invalid"), 0);
        set_environment_entry(environment, b"NOVALUE", None, 0);

        for allocation in [0, 1] {
            fail_preparation_allocation_at(allocation);
            assert!(
                PreparedEnvironment::prepare(environment).is_err(),
                "base preparation allocation {allocation} unexpectedly succeeded"
            );
            clear_preparation_allocation_failure();
        }
        let prepared =
            PreparedEnvironment::prepare(environment).expect("base environment prep failed");
        assert_eq!(
            environment_entries(prepared.child_view()),
            [
                b"ALPHA=raw-\xff".to_vec(),
                b"EMPTY=".to_vec(),
                b"PW=prefix".to_vec(),
                b"PWD=old".to_vec(),
                b"PWD-=dash".to_vec(),
                b"PWD0=zero".to_vec(),
                b"PX=after".to_vec(),
                b"RAW-\xfe=non-utf8-name".to_vec(),
                b"ZED=last".to_vec(),
            ]
        );

        let pwd = CString::new(b"/raw/\xfe".as_slice()).unwrap();
        let pwd_variant = prepared
            .variant(PwdMode::Set(pwd.as_ptr()))
            .expect("PWD variant prep failed");
        assert_eq!(
            environment_entries(pwd_variant.child_view()),
            [
                b"ALPHA=raw-\xff".to_vec(),
                b"EMPTY=".to_vec(),
                b"PW=prefix".to_vec(),
                b"PWD=/raw/\xfe".to_vec(),
                b"PWD-=dash".to_vec(),
                b"PWD0=zero".to_vec(),
                b"PX=after".to_vec(),
                b"RAW-\xfe=non-utf8-name".to_vec(),
                b"ZED=last".to_vec(),
            ]
        );
        let late_shell = pwd_variant
            .job_default_shell_variant(c"/bin/custom-shell".as_ptr())
            .expect("late SHELL variant prep failed");
        assert_eq!(
            environment_entries(late_shell.child_view()),
            [
                b"ALPHA=raw-\xff".to_vec(),
                b"EMPTY=".to_vec(),
                b"PW=prefix".to_vec(),
                b"PWD=/raw/\xfe".to_vec(),
                b"PWD-=dash".to_vec(),
                b"PWD0=zero".to_vec(),
                b"PX=after".to_vec(),
                b"RAW-\xfe=non-utf8-name".to_vec(),
                b"ZED=last".to_vec(),
                b"SHELL=/bin/custom-shell".to_vec(),
            ]
        );

        let visible_shell_environment = environ_create();
        set_environment_entry(visible_shell_environment, b"ALPHA", Some(b"first"), 0);
        set_environment_entry(visible_shell_environment, b"SHELL", Some(b"old"), 0);
        set_environment_entry(visible_shell_environment, b"ZED", Some(b"last"), 0);
        let visible_shell = PreparedEnvironment::prepare(visible_shell_environment).unwrap();
        let visible_base = visible_shell.variant(PwdMode::Preserve).unwrap();
        let visible_late = visible_base
            .job_default_shell_variant(c"/bin/new".as_ptr())
            .unwrap();
        assert_eq!(
            environment_entries(visible_late.child_view()),
            [
                b"ALPHA=first".to_vec(),
                b"SHELL=/bin/new".to_vec(),
                b"ZED=last".to_vec(),
            ]
        );

        let raw0 = CString::new(b"raw-\xff".as_slice()).unwrap();
        let raw1 = CString::new(b"second".as_slice()).unwrap();
        let mut raw = [raw0.as_ptr().cast_mut(), raw1.as_ptr().cast_mut()];
        fail_preparation_allocation_at(0);
        assert!(PreparedArgv::prepare(raw.len() as c_int, raw.as_mut_ptr()).is_err());
        clear_preparation_allocation_failure();
        let prepared_argv = PreparedArgv::prepare(raw.len() as c_int, raw.as_mut_ptr()).unwrap();
        let child_argv = prepared_argv.child_view();
        assert!(!child_argv.prep_failed());
        assert_eq!(
            CStr::from_ptr(*child_argv.pointers()).to_bytes(),
            b"raw-\xff"
        );
        assert_eq!(
            CStr::from_ptr(*child_argv.pointers().add(1)).to_bytes(),
            b"second"
        );
        assert!((*child_argv.pointers().add(2)).is_null());

        fail_preparation_allocation_at(0);
        assert!(prepared.variant(PwdMode::Set(c"/unused".as_ptr())).is_err());
        let selected = prepared
            .variant(PwdMode::Set(c"/selected".as_ptr()))
            .unwrap();
        assert!(
            environment_entries(selected.child_view())
                .iter()
                .any(|entry| entry == b"PWD=/selected")
        );
        clear_preparation_allocation_failure();

        let unselected = prepared.variant(PwdMode::Set(c"/unused".as_ptr())).unwrap();
        fail_preparation_allocation_at(0);
        assert!(
            prepared
                .variant(PwdMode::Set(c"/selected".as_ptr()))
                .is_err()
        );
        assert!(
            environment_entries(unselected.child_view())
                .iter()
                .any(|entry| entry == b"PWD=/unused")
        );
        clear_preparation_allocation_failure();

        let after_pointer = crate::platform::libc_bindings::environ;
        assert_eq!(after_pointer, before_pointer);
        assert_eq!(
            environment_entries(ChildEnvp::from_raw_for_test(after_pointer)),
            before_entries
        );
        environ_free(visible_shell_environment);
        environ_free(environment);
    }
}

unsafe fn initialize_job_globals() -> *mut TmuxEnvironment {
    crate::runtime::bootstrap::block_signals()
        .expect("failed to block signals for Tokio test backend");
    crate::runtime::backend::start().expect("failed to start Tokio test backend");
    crate::runtime::bootstrap::restore_signals()
        .expect("failed to restore signals after Tokio test backend start");
    let environment = environ_create();
    crate::app::tmux::global_environ = environment;
    crate::app::tmux::socket_path = c"/tmp/wp3-job-test".as_ptr();
    crate::config::cfg::cfg_finished = 0;
    environment
}

unsafe fn release_job_globals(environment: *mut TmuxEnvironment) {
    crate::app::tmux::global_environ = std::ptr::null_mut();
    environ_free(environment);
    crate::runtime::backend::shutdown();
}

unsafe fn run_raw_job(
    arguments: &[CString],
    environment: *mut TmuxEnvironment,
    cwd: *const std::ffi::c_char,
) -> (Vec<u8>, c_int) {
    let mut argv: Vec<*mut std::ffi::c_char> = arguments
        .iter()
        .map(|argument| argument.as_ptr().cast_mut())
        .collect();
    let parent_environment = parent_environment_snapshot();
    let job = job_run(
        std::ptr::null(),
        argv.len() as c_int,
        argv.as_mut_ptr(),
        environment,
        std::ptr::null_mut(),
        cwd,
        None,
        None,
        None,
        std::ptr::null_mut(),
        0,
        80,
        24,
    );
    assert!(!job.is_null(), "raw job startup failed");
    let result = transferred_job_output(job);
    assert_parent_environment_unchanged(parent_environment);
    result
}

unsafe fn run_command_job(command: &CStr, flags: c_int) -> (Vec<u8>, c_int) {
    let job = job_run(
        command.as_ptr(),
        0,
        std::ptr::null_mut(),
        std::ptr::null_mut(),
        std::ptr::null_mut(),
        std::ptr::null(),
        None,
        None,
        None,
        std::ptr::null_mut(),
        flags,
        80,
        24,
    );
    assert!(!job.is_null(), "command job startup failed");
    transferred_job_output(job)
}

unsafe fn transferred_job_output(job: *mut TmuxJob) -> (Vec<u8>, c_int) {
    let mut pid = 0;
    let fd = job_transfer(job, &raw mut pid, std::ptr::null_mut(), 0);
    let mut child = OwnedChild::new(pid);
    let mut stream = UnixStream::from_raw_fd(fd);
    crate::app::tmux::setblocking(stream.as_raw_fd(), 1);
    stream.set_read_timeout(Some(CHILD_DEADLINE)).unwrap();
    stream.shutdown(std::net::Shutdown::Write).unwrap();
    let mut output = Vec::new();
    stream.read_to_end(&mut output).unwrap();
    (output, child.wait_exited())
}

fn make_executable(path: &std::path::Path, contents: &[u8], mode: u32) {
    std::fs::write(path, contents).unwrap();
    std::fs::set_permissions(path, Permissions::from_mode(mode)).unwrap();
}

fn job_raw_exec_contracts() {
    unsafe {
        let global = initialize_job_globals();
        let _allocator_trap = ForkAllocatorTrapGuard::enable();
        let arguments = [
            CString::new("sh").unwrap(),
            CString::new("-c").unwrap(),
            CString::new("printf '%s' \"$1\"").unwrap(),
            CString::new("sh").unwrap(),
            CString::new(b"raw-\xff".as_slice()).unwrap(),
        ];
        let (output, status) = run_raw_job(&arguments, std::ptr::null_mut(), std::ptr::null());
        assert_eq!(exit_code(status), Some(0));
        assert_eq!(output, b"raw-\xff");

        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("_ref/tmp")
            .join(format!("wp3-job-path-{}", getpid()));
        std::fs::create_dir(&root).unwrap();
        let bin = root.join("relative-bin");
        std::fs::create_dir(&bin).unwrap();
        make_executable(
            &root.join("empty-path-probe"),
            b"#!/bin/sh\nprintf empty-path",
            0o755,
        );
        make_executable(
            &bin.join("relative-probe"),
            b"#!/bin/sh\nprintf relative-path",
            0o755,
        );
        make_executable(
            &bin.join("enoexec-probe"),
            b"printf enoexec-fallback",
            0o755,
        );
        make_executable(&bin.join("denied-probe"), b"#!/bin/sh\nexit 0", 0o644);
        let cwd = CString::new(root.as_os_str().as_encoded_bytes()).unwrap();

        let empty_path = environ_create();
        set_environment_entry(empty_path, b"PATH", Some(b""), 0);
        let args = [CString::new("empty-path-probe").unwrap()];
        let (output, status) = run_raw_job(&args, empty_path, cwd.as_ptr());
        assert_eq!(exit_code(status), Some(0));
        assert_eq!(output, b"empty-path");
        environ_free(empty_path);

        let relative_path = environ_create();
        set_environment_entry(relative_path, b"PATH", Some(b"relative-bin"), 0);
        for (program, expected, expected_status) in [
            ("relative-probe", b"relative-path".as_slice(), 0),
            ("enoexec-probe", b"enoexec-fallback".as_slice(), 0),
            ("denied-probe", b"".as_slice(), 1),
        ] {
            let args = [CString::new(program).unwrap()];
            let (output, status) = run_raw_job(&args, relative_path, cwd.as_ptr());
            assert_eq!(
                exit_code(status),
                Some(expected_status),
                "program {program}"
            );
            assert_eq!(output, expected, "program {program}");
        }
        environ_free(relative_path);
        std::fs::remove_dir_all(&root).unwrap();
        release_job_globals(global);
    }
}

unsafe fn start_preparation_failure_job(cwd: &CStr) -> *mut TmuxJob {
    fail_preparation_allocation_at(JOB_REQUESTED_PWD_BACKING_ALLOCATION);
    let _allocator_trap = ForkAllocatorTrapGuard::enable();
    let job = job_run(
        c"printf unselected-candidate-ok".as_ptr(),
        0,
        std::ptr::null_mut(),
        std::ptr::null_mut(),
        std::ptr::null_mut(),
        cwd.as_ptr(),
        None,
        None,
        None,
        std::ptr::null_mut(),
        0,
        80,
        24,
    );
    clear_preparation_allocation_failure();
    job
}

fn job_unselected_environment_oom_is_ignored() {
    unsafe {
        assert_eq!(
            crate::platform::libc_bindings::setenv(c"HOME".as_ptr(), c"/".as_ptr(), 1),
            0
        );
        let global = initialize_job_globals();
        let job = start_preparation_failure_job(c"/definitely-missing-wp3-job-cwd");
        assert!(!job.is_null(), "parent reported an unselected prep failure");
        let (output, status) = transferred_job_output(job);
        assert_eq!(output, b"unselected-candidate-ok");
        assert_eq!(exit_code(status), Some(0));
        release_job_globals(global);
    }
}

unsafe extern "C" fn record_job_completion(job: *mut TmuxJob) {
    JOB_COMPLETION_STATUS.store(job_get_status(job) as usize, Ordering::SeqCst);
    let input = test_bufferevent_get_input(job_get_event(job));
    JOB_COMPLETION_OUTPUT_LENGTH.store(test_evbuffer_get_length(input), Ordering::SeqCst);
    JOB_COMPLETED.store(true, Ordering::SeqCst);
}

fn job_selected_environment_oom_is_asynchronous() {
    unsafe {
        assert_eq!(
            crate::platform::libc_bindings::setenv(c"HOME".as_ptr(), c"/".as_ptr(), 1),
            0
        );
        let global = initialize_job_globals();
        JOB_COMPLETED.store(false, Ordering::SeqCst);
        JOB_COMPLETION_STATUS.store(0, Ordering::SeqCst);
        JOB_COMPLETION_OUTPUT_LENGTH.store(usize::MAX, Ordering::SeqCst);

        let parent_environment = parent_environment_snapshot();
        fail_preparation_allocation_at(JOB_REQUESTED_PWD_BACKING_ALLOCATION);
        let _allocator_trap = ForkAllocatorTrapGuard::enable();
        let job = job_run(
            c"printf selected-command-ran".as_ptr(),
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            c"/".as_ptr(),
            None,
            Some(record_job_completion),
            None,
            std::ptr::null_mut(),
            0,
            80,
            24,
        );
        clear_preparation_allocation_failure();
        assert!(
            !job.is_null(),
            "selected prep OOM became a synchronous startup error"
        );

        let pid = (*job).pid;
        let mut child = OwnedChild::new(pid);
        let status = child.wait_exited();
        assert_eq!(exit_code(status), Some(1));
        assert_ne!(exit_code(status), Some(ALLOCATOR_FAILURE));
        job_check_died(pid, status);

        let deadline = Instant::now() + CHILD_DEADLINE;
        while !JOB_COMPLETED.load(Ordering::SeqCst) && Instant::now() < deadline {
            assert_ne!(test_event_loop(EVLOOP_ONCE | EVLOOP_NONBLOCK), -1);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            JOB_COMPLETED.load(Ordering::SeqCst),
            "job EOF completion did not run"
        );
        assert_eq!(
            exit_code(JOB_COMPLETION_STATUS.load(Ordering::SeqCst) as c_int),
            Some(1)
        );
        assert_eq!(JOB_COMPLETION_OUTPUT_LENGTH.load(Ordering::SeqCst), 0);
        assert_parent_environment_unchanged(parent_environment);
        release_job_globals(global);
    }
}

fn job_socket_stderr_contract() {
    unsafe {
        let global = initialize_job_globals();
        let _allocator_trap = ForkAllocatorTrapGuard::enable();
        let (output, status) = run_command_job(c"printf stdout; printf stderr >&2", JOB_SHOWSTDERR);
        assert_eq!(exit_code(status), Some(0));
        assert_eq!(output, b"stdoutstderr");
        let (output, status) = run_command_job(c"printf stdout; printf hidden >&2", 0);
        assert_eq!(exit_code(status), Some(0));
        assert_eq!(output, b"stdout");
        release_job_globals(global);
    }
}

fn job_pty_contract() {
    unsafe {
        let global = initialize_job_globals();
        let _allocator_trap = ForkAllocatorTrapGuard::enable();
        let job = job_run(
            c"printf pty-output".as_ptr(),
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null(),
            None,
            None,
            None,
            std::ptr::null_mut(),
            JOB_PTY,
            80,
            24,
        );
        assert!(!job.is_null(), "PTY job startup failed");
        let mut pid = 0;
        let mut tty = [0; 32];
        let fd = job_transfer(job, &raw mut pid, tty.as_mut_ptr(), tty.len());
        let mut child = OwnedChild::new(pid);
        let mut file = File::from_raw_fd(fd);
        assert!(
            CStr::from_ptr(tty.as_ptr())
                .to_bytes()
                .starts_with(b"/dev/pts/")
        );
        let mut output = Vec::new();
        let deadline = Instant::now() + CHILD_DEADLINE;
        while Instant::now() < deadline
            && !output
                .windows(b"pty-output".len())
                .any(|w| w == b"pty-output")
        {
            let mut bytes = [0; 128];
            match file.read(&mut bytes) {
                Ok(0) => break,
                Ok(count) => output.extend_from_slice(&bytes[..count]),
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(error) if error.raw_os_error() == Some(5) => break,
                Err(error) => panic!("PTY read failed: {error}"),
            }
        }
        assert_eq!(exit_code(child.wait_exited()), Some(0));
        assert!(
            output
                .windows(b"pty-output".len())
                .any(|w| w == b"pty-output")
        );
        release_job_globals(global);
    }
}

fn exit_code(status: c_int) -> Option<c_int> {
    ((status & 0x7f) == 0).then_some((status >> 8) & 0xff)
}

const _: () = {
    assert!(SIG_DFL.is_none());
    assert!(SIGUSR1 != SIGUSR2);
};
