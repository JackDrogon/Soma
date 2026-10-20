#![allow(unsafe_code)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::ffi::CStr;
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream as StdUnixStream;
use std::process::Command;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use nix::sys::signal::{SaFlags, SigAction, SigHandler, SigSet, SigmaskHow, Signal, kill, sigprocmask};
use nix::sys::wait::{WaitPidFlag, WaitStatus, waitpid};
use nix::unistd::{ForkResult, Pid, fork};

use super::{
    _exit, ChildEnvp, ExecSignalState, PeerSender, PeerTarget, PipePaneSpawnData, pipe_pane_child_exec,
};
use crate::kernel::environment::Environment;
use crate::server::ServerIo;

pub(in crate::process) use super::protocol::tests::raw_message_type;

pub(crate) mod allocation_stats {
    use std::sync::atomic::{AtomicU64, Ordering};

    pub(super) static ALLOCATIONS: AtomicU64 = AtomicU64::new(0);

    pub(crate) fn count() -> u64 {
        ALLOCATIONS.load(Ordering::Relaxed)
    }
}

const CHILD_TEST: &str = "process::pipe_pane_spawn_data::tests::process_spawn_contract_child";
pub(crate) const CHILD_DEADLINE: Duration = Duration::from_secs(2);
pub(super) const ALLOCATOR_FAILURE: i32 = 90;
pub(super) const EXPECTED_RESET_SIGNALS: [Signal; 11] = [
    Signal::SIGPIPE,
    Signal::SIGTSTP,
    Signal::SIGINT,
    Signal::SIGQUIT,
    Signal::SIGHUP,
    Signal::SIGCHLD,
    Signal::SIGCONT,
    Signal::SIGTERM,
    Signal::SIGUSR1,
    Signal::SIGUSR2,
    Signal::SIGWINCH,
];

pub(super) static FORBID_CHILD_ALLOCATIONS: AtomicBool = AtomicBool::new(false);
static ALLOCATION_ALLOWED_PID: AtomicUsize = AtomicUsize::new(0);

fn child_allocations_are_forbidden() -> bool {
    FORBID_CHILD_ALLOCATIONS.load(Ordering::Relaxed)
        && ALLOCATION_ALLOWED_PID.load(Ordering::Relaxed) != std::process::id() as usize
}

pub(crate) fn fork_allocator_trap_state() -> (bool, usize) {
    (FORBID_CHILD_ALLOCATIONS.load(Ordering::Relaxed), ALLOCATION_ALLOWED_PID.load(Ordering::Relaxed))
}

struct ForkAwareTestAllocator;

#[global_allocator]
static TEST_ALLOCATOR: ForkAwareTestAllocator = ForkAwareTestAllocator;

// SAFETY: every operation forwards the caller's allocation contract to System;
// the child trap uses only atomic loads and the async-signal-safe _exit.
unsafe impl GlobalAlloc for ForkAwareTestAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if child_allocations_are_forbidden() {
            _exit(ALLOCATOR_FAILURE);
        }
        allocation_stats::ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if child_allocations_are_forbidden() {
            _exit(ALLOCATOR_FAILURE);
        }
        allocation_stats::ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if child_allocations_are_forbidden() {
            _exit(ALLOCATOR_FAILURE);
        }
        allocation_stats::ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        unsafe { System.realloc(pointer, layout, new_size) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        if child_allocations_are_forbidden() {
            _exit(ALLOCATOR_FAILURE);
        }
        unsafe { System.dealloc(pointer, layout) };
    }
}

pub(crate) struct OwnedChild {
    pid: i32,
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
    pub(crate) fn new(pid: i32) -> Self {
        Self {
            pid,
            reaped: false,
        }
    }

    pub(crate) fn pid(&self) -> i32 {
        self.pid
    }

    pub(crate) fn assert_running(&mut self) {
        match waitpid(Pid::from_raw(self.pid), Some(WaitPidFlag::WNOHANG)) {
            Ok(WaitStatus::StillAlive) => {}
            Ok(status) => {
                self.reaped = true;
                panic!("child {} exited before parent release: {status:?}", self.pid);
            }
            Err(error) => panic!("waitpid({}, WNOHANG) failed: {error}", self.pid),
        }
    }

    pub(crate) fn wait_exited(&mut self) -> i32 {
        self.wait_for(WaitTarget::Exited)
    }

    pub(super) fn wait_stopped(&mut self) {
        self.wait_for(WaitTarget::Stopped);
    }

    fn wait_for(&mut self, target: WaitTarget) -> i32 {
        let deadline = Instant::now() + CHILD_DEADLINE;
        let options = WaitPidFlag::WNOHANG
            | match target {
                WaitTarget::Exited => WaitPidFlag::empty(),
                WaitTarget::Stopped => WaitPidFlag::WUNTRACED,
            };

        loop {
            let status = waitpid(Pid::from_raw(self.pid), Some(options)).expect("child waitpid failed");
            if status == WaitStatus::StillAlive {
                assert!(Instant::now() < deadline, "child {} exceeded {CHILD_DEADLINE:?}", self.pid);
                std::thread::sleep(Duration::from_millis(5));
                continue;
            }
            if let (WaitTarget::Stopped, WaitStatus::Stopped(_, signal)) = (target, status) {
                return ((signal as i32) << 8) | 0x7f;
            }
            self.reaped = true;
            assert!(
                matches!(target, WaitTarget::Exited),
                "child {} exited before stopping: {status:?}",
                self.pid
            );
            return match status {
                WaitStatus::Exited(_, code) => code << 8,
                WaitStatus::Signaled(_, signal, core_dumped) => (signal as i32) | (i32::from(core_dumped) << 7),
                status => panic!("unexpected child status: {status:?}"),
            };
        }
    }
}

impl Drop for OwnedChild {
    fn drop(&mut self) {
        if self.reaped {
            return;
        }

        let deadline = Instant::now() + CHILD_DEADLINE;
        let pid = Pid::from_raw(self.pid);
        let mut kill_sent = false;
        loop {
            match waitpid(pid, Some(WaitPidFlag::WNOHANG)).map_err(io::Error::from) {
                Ok(WaitStatus::Exited(..) | WaitStatus::Signaled(..)) => {
                    self.reaped = true;
                    return;
                }
                Err(error) if error.raw_os_error() == Some(rustix::io::Errno::CHILD.raw_os_error()) => {
                    self.reaped = true;
                    return;
                }
                Err(error) => {
                    eprintln!("[wp3 pipe] cleanup waitpid({pid}) failed: {error}");
                    return;
                }
                Ok(WaitStatus::StillAlive) if Instant::now() < deadline => {
                    if !kill_sent {
                        if let Err(error) = kill(pid, Signal::SIGKILL) {
                            eprintln!("[wp3 pipe] cleanup kill({pid}) failed: {error}");
                        }
                        kill_sent = true;
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
                Ok(WaitStatus::StillAlive) => {
                    eprintln!("[wp3 pipe] cleanup could not reap child {pid} within {CHILD_DEADLINE:?}");
                    return;
                }
                Ok(status) => {
                    eprintln!("[wp3 pipe] cleanup waitpid({pid}) returned {status:?}");
                    return;
                }
            }
        }
    }
}

impl ForkAllocatorTrapGuard {
    pub(crate) fn enable() -> Self {
        let previous_allowed_pid = ALLOCATION_ALLOWED_PID.swap(std::process::id() as usize, Ordering::Relaxed);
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
    previous: SigSet,
    active: bool,
}

impl SignalMaskGuard {
    pub(crate) fn block_all() -> Self {
        let mut previous = SigSet::empty();
        sigprocmask(SigmaskHow::SIG_BLOCK, Some(&SigSet::all()), Some(&mut previous))
            .expect("failed to block signals");
        Self {
            previous,
            active: true,
        }
    }

    pub(crate) fn previous(&self) -> SigSet {
        self.previous
    }

    pub(crate) fn restore(&mut self) {
        if !self.active {
            return;
        }
        sigprocmask(SigmaskHow::SIG_SETMASK, Some(&self.previous), None).expect("failed to restore signal mask");
        self.active = false;
    }
}

impl Drop for SignalMaskGuard {
    fn drop(&mut self) {
        if self.active
            && let Err(error) = sigprocmask(SigmaskHow::SIG_SETMASK, Some(&self.previous), None)
        {
            eprintln!("[wp3 pipe] failed to restore signal mask during cleanup: {error}");
        }
    }
}

pub(crate) fn last_errno() -> i32 {
    io::Error::last_os_error()
        .raw_os_error()
        .unwrap()
}

pub(super) fn private_child(case: &str) -> std::process::ExitStatus {
    let executable = std::env::current_exe().expect("missing current unit-test executable");
    let working_directory = std::path::Path::new(env!("SOMA_REPO_ROOT")).join("_ref/tmp");
    assert!(working_directory.is_dir(), "missing private child working directory");

    eprintln!("[wp3 pipe] case={case} phase=launch");
    let mut command = Command::new("/usr/bin/prlimit");
    command
        .args(["--core=0", "--", "/usr/bin/timeout", "--signal=TERM", "--kill-after=1s", "5s"])
        .arg(executable)
        .args(["--exact", CHILD_TEST, "--nocapture", "--test-threads=1"])
        .current_dir(&working_directory)
        .env("SOMA_PROCESS_SPAWN_CASE", case);
    if case == "wp2d-candidate" {
        // Configure the isolated process before it starts any Rust threads.
        let root = working_directory.join(format!("wp2d-exec-conformance-{}", std::process::id()));
        command.env("PATH", root.join("caller-bin"));
        command.env("SOMA_EXEC_FIXTURE_ROOT", root);
    }
    if case.starts_with("job-unselected-env-")
        || case.starts_with("job-selected-base-")
        || case.starts_with("job-selected-cwd-")
    {
        command.env("HOME", "/");
    }
    let status = command
        .status()
        .unwrap_or_else(|error| panic!("failed to launch private {case} test: {error}"));
    eprintln!("[wp3 pipe] case={case} phase=complete status={status}");
    status
}

// nix cannot query a disposition without replacing it. Keep the libc query
// together with installation so the fixture never fabricates a handler pointer.
pub(super) fn signal_action(
    signal: Signal,
    action: Option<&SigAction>,
) -> io::Result<(nix::libc::sigaction, bool)> {
    let action = action
        .copied()
        .map(nix::libc::sigaction::from);
    let default = SigAction::new(SigHandler::SigDfl, SaFlags::empty(), SigSet::empty());
    let mut previous = nix::libc::sigaction::from(default);
    // SAFETY: initialized action storage stays live; callers only install
    // SigIgn/SigDfl, never a Rust handler. Querying with null changes nothing.
    // The fixed Linux signal range includes real-time signals absent from nix::Signal.
    unsafe {
        let result = nix::libc::sigaction(
            signal as i32,
            action
                .as_ref()
                .map_or(ptr::null(), ptr::from_ref),
            &mut previous,
        );
        if result != 0 {
            return Err(io::Error::last_os_error());
        }
        let mask_empty = (1..=64).all(|signum| nix::libc::sigismember(&previous.sa_mask, signum) == 0);
        Ok((previous, mask_empty))
    }
}

fn inspect_exec_signal_state(expected_mask: &SigSet) -> i32 {
    for (signal_index, signal) in EXPECTED_RESET_SIGNALS
        .into_iter()
        .enumerate()
    {
        let failure_base = 10 + signal_index as i32 * 5;
        let Ok((action, mask_empty)) = signal_action(signal, None) else {
            return failure_base;
        };
        if action.sa_sigaction != nix::libc::SIG_DFL {
            return failure_base + 1;
        }
        if action.sa_flags & SaFlags::SA_RESTART.bits() == 0 {
            return failure_base + 2;
        }
        if !mask_empty {
            return failure_base + 3;
        }
    }

    for (signal, failure) in [(Signal::SIGTTIN, 70), (Signal::SIGTTOU, 71)] {
        let Ok((action, _)) = signal_action(signal, None) else {
            return failure;
        };
        if action.sa_sigaction != nix::libc::SIG_IGN {
            return failure;
        }
    }

    let Ok(current_mask) = SigSet::thread_get_mask() else {
        return 80;
    };
    if current_mask != *expected_mask {
        return 80;
    }
    0
}

pub(super) enum ForkChildAction<'a> {
    PipePane {
        spawn: &'a PipePaneSpawnData<'a>,
        fail_open: bool,
        cwd: Option<&'a CStr>,
    },
    SignalState {
        signal_state: &'a ExecSignalState,
        expected_mask: &'a SigSet,
    },
}

// Both child paths share the same fork/exec safety and allocator contract.
pub(super) fn fork_test_child(action: ForkChildAction<'_>) -> OwnedChild {
    // SAFETY: parent-owned preparations remain live until the child exits.
    // The child only runs allocation-free, async-signal-safe probes/trampolines
    // and always execs or _exits, without returning to Rust or running Drop.
    let pid = unsafe {
        match fork() {
            Ok(ForkResult::Parent {
                child,
            }) => Ok(child),
            Ok(ForkResult::Child) => {
                FORBID_CHILD_ALLOCATIONS.store(true, Ordering::Relaxed);
                match action {
                    ForkChildAction::PipePane {
                        spawn,
                        fail_open,
                        cwd,
                    } => {
                        if let Some(cwd) = cwd
                            && rustix::process::chdir(cwd).is_err()
                        {
                            _exit(1);
                        }
                        if fail_open {
                            // Force EMFILE at the real /dev/null open boundary, without fabricating an FD.
                            let limit = rustix::process::Rlimit {
                                current: Some(0),
                                maximum: Some(0),
                            };
                            if rustix::process::setrlimit(rustix::process::Resource::Nofile, limit).is_err() {
                                _exit(82);
                            }
                        }
                        pipe_pane_child_exec(spawn)
                    }
                    ForkChildAction::SignalState {
                        signal_state,
                        expected_mask,
                    } => {
                        signal_state.reset_dispositions();
                        signal_state.restore_mask();
                        let result = inspect_exec_signal_state(expected_mask);
                        if kill(Pid::from_raw(std::process::id() as i32), Signal::SIGSTOP).is_err() {
                            _exit(81);
                        }
                        _exit(result);
                    }
                }
            }
            Err(error) => Err(error),
        }
    }
    .expect("test child fork failed");
    OwnedChild::new(pid.as_raw())
}

pub(super) fn environment_entries(view: ChildEnvp<'_>) -> Vec<Vec<u8>> {
    // Check the actual OS table against its backing storage without dereferencing it.
    let pointers = view.pointers();
    let mut entries = Vec::new();
    for (index, bytes) in view
        .entries()
        .enumerate()
    {
        let entry = CStr::from_bytes_with_nul(bytes).expect("prepared environment entry contains NUL");
        assert_eq!(pointers[index], entry.as_ptr(), "environment pointer does not match its backing");
        entries.push(
            entry
                .to_bytes()
                .to_vec(),
        );
    }
    assert_eq!(pointers.len(), entries.len() + 1);
    assert!(pointers[entries.len()].is_null());
    entries
}

pub(crate) fn parent_environment_snapshot() -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
    std::env::vars_os().collect()
}

pub(crate) fn assert_parent_environment_unchanged(before: Vec<(std::ffi::OsString, std::ffi::OsString)>) {
    assert_eq!(std::env::vars_os().collect::<Vec<_>>(), before, "parent environment changed");
}

pub(crate) fn set_environment_entry(
    environment: &mut Environment,
    name: &[u8],
    value: Option<&[u8]>,
    hidden: bool,
) {
    match value {
        Some(value) => environment.set(name, value, hidden),
        None => environment.clear(name),
    }
}

/// A closed socket peer of the test's own role, for role-state tests that do not perform I/O.
/// Taking the caller's `ServerIo` keeps one role root per thread.
pub(crate) fn closed_sender(io: &mut ServerIo<'_>) -> PeerSender {
    let (stream, _other) = StdUnixStream::pair().unwrap();
    let (process, resources, ready) = io
        .process_io()
        .process_resources_and_peer_ready();
    let sender = process.add_peer_fd(OwnedFd::from(stream), PeerTarget::Client, resources, ready);
    sender.close();
    sender
}
