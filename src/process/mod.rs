pub(crate) mod exec;
pub mod job;
pub(crate) mod job_driver;
pub(crate) mod pane;
pub mod proc;
#[cfg(test)]
mod tests {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::ffi::{CStr, CString};
    use std::fs::{File, Permissions};
    use std::io::{Read, Write};
    use std::os::fd::{AsRawFd, FromRawFd};
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixStream;
    use std::process::Command;
    use std::ptr;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Barrier};
    use std::time::{Duration, Instant};

    mod exec_conformance {
        use std::ffi::{CString, OsString};
        use std::os::unix::ffi::{OsStrExt, OsStringExt};
        use std::path::{Path, PathBuf};

        use core::ffi::c_char;

        use crate::app::core::test_core;
        use crate::app::driver::{RoleDriver, run_role};
        use crate::environment::Environment;
        use crate::platform::libc_bindings::{getpid, setenv};
        use crate::process::exec::{SearchErrorAction, classify_execvp_search_error};

        use super::{
            ALLOCATOR_FAILURE, ForkAllocatorTrapGuard, exit_code, initialize_job_globals, make_executable,
            run_raw_job, set_environment_entry,
        };

        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        enum ExecSubjectKind {
            Candidate,
        }

        trait ExecConformanceSubject {
            const KIND: ExecSubjectKind;

            async unsafe fn run(
                driver: &mut RoleDriver,
                arguments: &[CString],
                environment: &Environment,
                cwd: *const c_char,
            ) -> (Vec<u8>, i32);
        }

        struct CandidateJob;

        struct CurrentJobHarness;

        impl CurrentJobHarness {
            fn new(core: crate::app::core::CoreHandle) -> Self {
                unsafe { initialize_job_globals(core) };
                Self
            }
        }

        impl ExecConformanceSubject for CandidateJob {
            const KIND: ExecSubjectKind = ExecSubjectKind::Candidate;

            async unsafe fn run(
                driver: &mut RoleDriver,
                arguments: &[CString],
                environment: &Environment,
                cwd: *const c_char,
            ) -> (Vec<u8>, i32) {
                run_raw_job(driver, arguments, Some(environment), cwd).await
            }
        }

        struct ExecFixture {
            root: PathBuf,
            cwd: PathBuf,
            caller_bin: PathBuf,
            selected_bin: PathBuf,
            denied_bin: PathBuf,
        }

        impl ExecFixture {
            fn new() -> Self {
                let root = Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("_ref/tmp")
                    .join(format!("wp2d-exec-conformance-{}", unsafe { getpid() }));
                let cwd = root.join("cwd");
                let caller_bin = root.join("caller-bin");
                let selected_bin = root.join("selected-bin");
                let denied_bin = root.join("denied-bin");
                std::fs::create_dir(&root).expect("failed to create WP2d fixture root");
                for directory in [&cwd, &caller_bin, &selected_bin, &denied_bin] {
                    std::fs::create_dir(directory).expect("failed to create WP2d fixture directory");
                }
                std::fs::create_dir(cwd.join("relative-bin"))
                    .expect("failed to create relative PATH fixture directory");
                Self {
                    root,
                    cwd,
                    caller_bin,
                    selected_bin,
                    denied_bin,
                }
            }

            fn cstring(path: &Path) -> CString {
                CString::new(
                    path.as_os_str()
                        .as_bytes(),
                )
                .expect("fixture path contains NUL")
            }

            fn install(&self, directory: &Path, name: &[u8], body: &[u8], mode: u32) -> PathBuf {
                let path = directory.join(OsString::from_vec(name.to_vec()));
                make_executable(&path, body, mode);
                path
            }

            fn environment(&self, path: Option<&[u8]>, entries: &[(&[u8], &[u8])]) -> Environment {
                let mut environment = Environment::default();
                if let Some(path) = path {
                    set_environment_entry(&mut environment, b"PATH", Some(path), false);
                }
                for (name, value) in entries {
                    set_environment_entry(&mut environment, name, Some(value), false);
                }
                environment
            }
        }

        impl Drop for ExecFixture {
            fn drop(&mut self) {
                std::fs::remove_dir_all(&self.root).expect("failed to remove WP2d fixture root");
            }
        }

        struct ConformanceEvidence {
            subject: ExecSubjectKind,
            scenarios: usize,
        }

        // This adapter calls the actual product job path. Any failed assertion rejects
        // the pinned API/version and its production preparation path.
        pub(super) fn run_candidate_exec_conformance() {
            let core = test_core();
            let _job_harness = CurrentJobHarness::new(core.handle());
            let evidence = run_role(|| async move {
                let mut driver = RoleDriver::start(core).expect("failed to start candidate job driver");
                let evidence = unsafe { run_exec_conformance::<CandidateJob>(&mut driver).await };
                driver
                    .shutdown()
                    .await
                    .expect("candidate job driver shutdown failed");
                evidence
            })
            .expect("failed to create candidate job runtime");
            assert_eq!(evidence.subject, ExecSubjectKind::Candidate);
            assert_eq!(evidence.scenarios, 8);
        }

        async unsafe fn run_exec_conformance<S: ExecConformanceSubject>(
            driver: &mut RoleDriver,
        ) -> ConformanceEvidence {
            let fixture = ExecFixture::new();
            let cwd = ExecFixture::cstring(&fixture.cwd);
            let selected_path = fixture
                .selected_bin
                .as_os_str()
                .as_bytes();
            let caller_path = ExecFixture::cstring(&fixture.caller_bin);
            assert_eq!(setenv(c"PATH".as_ptr(), caller_path.as_ptr(), 1), 0);
            let _allocator_trap = ForkAllocatorTrapGuard::enable();
            let mut scenarios = 0;

            fixture.install(&fixture.caller_bin, b"path-choice", b"#!/bin/sh\nprintf caller-path", 0o755);
            fixture.install(&fixture.selected_bin, b"path-choice", b"#!/bin/sh\nprintf selected-path", 0o755);
            assert_exec::<S>(
                driver,
                &fixture,
                Some(selected_path),
                &cwd,
                &[b"path-choice"],
                b"selected-path",
                0,
                "selected PATH must override caller PATH",
            )
            .await;
            scenarios += 1;

            fixture.install(&fixture.cwd, b"empty-path-probe", b"#!/bin/sh\nprintf empty-path", 0o755);
            assert_exec::<S>(
                driver,
                &fixture,
                Some(b""),
                &cwd,
                &[b"empty-path-probe"],
                b"empty-path",
                0,
                "empty PATH must search the selected cwd",
            )
            .await;
            scenarios += 1;

            assert_exec::<S>(
                driver,
                &fixture,
                None,
                &cwd,
                &[b"sh", b"-c", b"printf unset-path"],
                b"unset-path",
                0,
                "unset PATH must use the fixed GNU default, not caller PATH",
            )
            .await;
            scenarios += 1;

            fixture.install(
                &fixture
                    .cwd
                    .join("relative-bin"),
                b"relative-probe",
                b"#!/bin/sh\nprintf relative-path",
                0o755,
            );
            assert_exec::<S>(
                driver,
                &fixture,
                Some(b"relative-bin"),
                &cwd,
                &[b"relative-probe"],
                b"relative-path",
                0,
                "relative PATH entries must be evaluated after chdir",
            )
            .await;
            scenarios += 1;

            fixture.install(&fixture.denied_bin, b"permission-probe", b"#!/bin/sh\nprintf denied-path", 0o644);
            fixture.install(
                &fixture.selected_bin,
                b"permission-probe",
                b"#!/bin/sh\nprintf eacces-continued",
                0o755,
            );
            let search_path = [
                fixture
                    .denied_bin
                    .as_os_str()
                    .as_bytes(),
                b":".as_slice(),
                fixture
                    .selected_bin
                    .as_os_str()
                    .as_bytes(),
            ]
            .concat();
            assert_exec::<S>(
                driver,
                &fixture,
                Some(&search_path),
                &cwd,
                &[b"permission-probe"],
                b"eacces-continued",
                0,
                "EACCES must continue to later PATH entries",
            )
            .await;
            scenarios += 1;

            assert_exec::<S>(
                driver,
                &fixture,
                Some(
                    fixture
                        .denied_bin
                        .as_os_str()
                        .as_bytes(),
                ),
                &cwd,
                &[b"permission-probe"],
                b"",
                1,
                "final EACCES must remain an asynchronous child exit",
            )
            .await;
            scenarios += 1;

            let enoexec_path =
                fixture.install(&fixture.selected_bin, b"enoexec-probe", b"printf 'enoexec:%s' \"$1\"", 0o755);
            assert_exec::<S>(
                driver,
                &fixture,
                Some(selected_path),
                &cwd,
                &[b"enoexec-probe", b"raw-argv-\xff"],
                b"enoexec:raw-argv-\xff",
                0,
                "ENOEXEC must fall back to /bin/sh without changing raw argv",
            )
            .await;
            assert!(enoexec_path.is_file());
            scenarios += 1;

            let raw_name = b"raw-argv0-\xff";
            let raw_executable = fixture
                .selected_bin
                .join(OsString::from_vec(raw_name.to_vec()));
            std::os::unix::fs::symlink("/bin/sh", &raw_executable)
                .expect("failed to create raw argv0 self-exec fixture");
            let report = fixture
                .root
                .join("raw-exec.report");
            let report_bytes = report
                .as_os_str()
                .as_bytes();
            let environment = fixture.environment(
                Some(selected_path),
                &[(b"SOMA_WP2D_EXEC_REPORT", report_bytes), (b"RAW_ENV", b"raw-env-\xfe")],
            );
            let arguments = [
                CString::new(raw_name.as_slice()).unwrap(),
                CString::new("-c").unwrap(),
                CString::new("printf '%s\\000%s\\000' \"$0\" \"$RAW_ENV\" > \"$SOMA_WP2D_EXEC_REPORT\"")
                    .unwrap(),
            ];
            let (_output, status) = S::run(driver, &arguments, &environment, cwd.as_ptr()).await;
            assert_eq!(exit_code(status), Some(0), "raw argv0 self-exec failed");
            assert_ne!(exit_code(status), Some(ALLOCATOR_FAILURE));
            assert_eq!(
                std::fs::read(report).expect("raw argv0 self-exec did not write its report"),
                [raw_name.as_slice(), b"\0", b"raw-env-\xfe", b"\0"].concat()
            );
            scenarios += 1;

            if S::KIND == ExecSubjectKind::Candidate {
                assert_frozen_execvp_edges::<S>(driver, &fixture, &cwd).await;
            }

            ConformanceEvidence {
                subject: S::KIND,
                scenarios,
            }
        }

        async unsafe fn assert_frozen_execvp_edges<S: ExecConformanceSubject>(
            driver: &mut RoleDriver,
            fixture: &ExecFixture,
            cwd: &CString,
        ) {
            assert_eq!(
                classify_execvp_search_error(nix::errno::Errno::EACCES as i32),
                SearchErrorAction::ContinueAfterAccessDenied
            );
            for errno in [
                nix::errno::Errno::ENOENT as i32,
                nix::errno::Errno::ESTALE as i32,
                nix::errno::Errno::ENOTDIR as i32,
                nix::errno::Errno::ENODEV as i32,
                nix::errno::Errno::ETIMEDOUT as i32,
            ] {
                assert_eq!(classify_execvp_search_error(errno), SearchErrorAction::Continue);
            }
            assert_eq!(classify_execvp_search_error(nix::errno::Errno::EIO as i32), SearchErrorAction::Return);

            let not_directory = fixture
                .root
                .join("not-directory");
            std::fs::write(&not_directory, b"not a directory").unwrap();
            let enotdir_then_selected = [
                not_directory
                    .as_os_str()
                    .as_bytes(),
                b":".as_slice(),
                fixture
                    .selected_bin
                    .as_os_str()
                    .as_bytes(),
            ]
            .concat();
            assert_exec::<S>(
                driver,
                fixture,
                Some(&enotdir_then_selected),
                cwd,
                &[b"path-choice"],
                b"selected-path",
                0,
                "ENOTDIR must continue to a later PATH entry",
            )
            .await;

            let overlong_then_selected = [
                vec![b'x'; 4096],
                b":".to_vec(),
                fixture
                    .selected_bin
                    .as_os_str()
                    .as_bytes()
                    .to_vec(),
            ]
            .concat();
            assert_exec::<S>(
                driver,
                fixture,
                Some(&overlong_then_selected),
                cwd,
                &[b"path-choice"],
                b"selected-path",
                0,
                "an overlong PATH entry must be skipped before a usable entry",
            )
            .await;
            assert_exec::<S>(
                driver,
                fixture,
                Some(b"/bin"),
                cwd,
                &[b""],
                b"",
                1,
                "an empty filename must fail asynchronously",
            )
            .await;
            let long_name = vec![b'n'; 256];
            assert_exec::<S>(
                driver,
                fixture,
                Some(b"/bin"),
                cwd,
                &[&long_name],
                b"",
                1,
                "a filename over NAME_MAX must fail asynchronously",
            )
            .await;
        }

        async unsafe fn assert_exec<S: ExecConformanceSubject>(
            driver: &mut RoleDriver,
            fixture: &ExecFixture,
            path: Option<&[u8]>,
            cwd: &CString,
            arguments: &[&[u8]],
            expected_output: &[u8],
            expected_exit: i32,
            contract: &str,
        ) {
            let environment = fixture.environment(path, &[(b"RAW_ENV", b"raw-env-\xfe")]);
            let arguments = arguments
                .iter()
                .map(|argument| CString::new(*argument).expect("fixture argv contains NUL"))
                .collect::<Vec<_>>();
            let (output, status) = S::run(driver, &arguments, &environment, cwd.as_ptr()).await;
            assert_eq!(exit_code(status), Some(expected_exit), "{contract}");
            assert_ne!(
                exit_code(status),
                Some(ALLOCATOR_FAILURE),
                "{contract}: child allocated, deallocated, or ran allocator-backed Drop"
            );
            assert_eq!(output, expected_output, "{contract}");
        }
    }

    use crate::app::core::test_core;
    use crate::app::driver::{RoleDriver, run_role};
    use crate::environment::Environment;
    use crate::platform::libc_bindings::{
        __errno_location, __sighandler_t, __sigset_t, _PATH_BSHELL, _exit, ECHILD, F_SETFD, FD_CLOEXEC,
        SA_RESTART, SIG_BLOCK, SIG_DFL, SIG_SETMASK, SIGCHLD, SIGCONT, SIGHUP, SIGINT, SIGPIPE, SIGQUIT,
        SIGTERM, SIGTSTP, SIGTTIN, SIGTTOU, SIGUSR1, SIGUSR2, SIGWINCH, WNOHANG, WUNTRACED, fcntl, fork, getpid,
        intptr_t, kill, libc_sigaction, sigaction, sigaction_handler, sigfillset, sigprocmask, sigset_t,
        waitpid,
    };
    use crate::process::exec::{ChildExec, PreparedExec};
    use crate::process::job::{
        JOB_PTY, JOB_SHOWSTDERR, JobCallbacks, job_check_died, job_dispatch, job_run, job_transfer,
    };
    use crate::process::preparation_faults::{
        clear_preparation_allocation_failure, fail_preparation_allocation_at, preparation_allocation_count,
    };
    use crate::process::{
        ChildEnvp, PipePaneSpawnData, PreparedArgv, PreparedEnvironment, ProcessEnvironment, PwdMode,
        pipe_pane_child_exec,
    };
    use crate::runtime::identity::JobId;
    use crate::runtime::io::HandoffEndpoint;

    const CHILD_TEST: &str = "process::tests::process_spawn_contract_child";
    pub(crate) const CHILD_DEADLINE: Duration = Duration::from_secs(2);
    const SIGKILL: i32 = 9;
    const SIGSTOP: i32 = 19;
    pub(crate) const ALLOCATOR_FAILURE: i32 = 90;
    // Command argv pointers are allocation 0, base environment bytes and pointers
    // are 1 and 2, then requested-cwd PWD backing and pointers are 3 and 4.
    const JOB_BASE_ENV_BYTES_ALLOCATION: usize = 1;
    const JOB_BASE_ENV_POINTER_ALLOCATION: usize = 2;
    const JOB_REQUESTED_PWD_BACKING_ALLOCATION: usize = 3;
    const JOB_REQUESTED_PWD_POINTER_ALLOCATION: usize = 4;
    const F_DUPFD: i32 = 0;
    const F_GETFD: i32 = 1;
    const INHERITED_FD_MINIMUM: i32 = 200;
    const EXPECTED_RESET_SIGNALS: [i32; 11] =
        [SIGPIPE, SIGTSTP, SIGINT, SIGQUIT, SIGHUP, SIGCHLD, SIGCONT, SIGTERM, SIGUSR1, SIGUSR2, SIGWINCH];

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
        (FORBID_CHILD_ALLOCATIONS.load(Ordering::Relaxed), ALLOCATION_ALLOWED_PID.load(Ordering::Relaxed))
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
            let mut status = 0;
            match unsafe { waitpid(self.pid, &raw mut status, WNOHANG) } {
                0 => {}
                result if result == self.pid => {
                    self.reaped = true;
                    panic!("child {} exited before parent release: {status:#x}", self.pid);
                }
                result => panic!("waitpid({}, WNOHANG) failed with {result}, errno {}", self.pid, last_errno()),
            }
        }

        pub(crate) fn wait_exited(&mut self) -> i32 {
            self.wait_for(WaitTarget::Exited)
        }

        fn wait_stopped(&mut self) {
            self.wait_for(WaitTarget::Stopped);
        }

        fn wait_for(&mut self, target: WaitTarget) -> i32 {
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
                    result => panic!("waitpid({}) failed with {result}, errno {}", self.pid, last_errno()),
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
                    eprintln!("[wp3 pipe] cleanup waitpid({}) failed, errno {}", self.pid, last_errno());
                    return;
                }
                0 => {}
                result => {
                    eprintln!("[wp3 pipe] cleanup waitpid({}) returned {result}", self.pid);
                    return;
                }
            }

            if unsafe { kill(self.pid, SIGKILL) } == -1 {
                eprintln!("[wp3 pipe] cleanup kill({}) failed, errno {}", self.pid, last_errno());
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
            self.running
                .store(false, Ordering::Release);
            self.handle
                .take()
                .expect("companion thread handle missing")
                .join()
                .expect("active companion thread panicked");
        }
    }

    impl Drop for CompanionThread {
        fn drop(&mut self) {
            self.running
                .store(false, Ordering::Release);
            if let Some(handle) = self
                .handle
                .take()
                && handle
                    .join()
                    .is_err()
            {
                eprintln!("[wp3 pipe] companion thread panicked during cleanup");
            }
        }
    }

    impl SignalMaskGuard {
        pub(crate) fn block_all() -> Self {
            let mut all_signals = sigset_t {
                __val: [0; 16],
            };
            let mut previous = sigset_t {
                __val: [0; 16],
            };
            assert_eq!(unsafe { sigfillset(&raw mut all_signals) }, 0, "sigfillset failed");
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
                unsafe { sigprocmask(SIG_SETMASK, &self.previous, ptr::null_mut()) },
                0,
                "failed to restore signal mask, errno {}",
                last_errno()
            );
            self.active = false;
        }
    }

    impl Drop for SignalMaskGuard {
        fn drop(&mut self) {
            if self.active && unsafe { sigprocmask(SIG_SETMASK, &self.previous, ptr::null_mut()) } == -1 {
                eprintln!("[wp3 pipe] failed to restore signal mask during cleanup, errno {}", last_errno());
            }
        }
    }

    pub(crate) fn last_errno() -> i32 {
        unsafe { *__errno_location() }
    }

    fn private_child(case: &str) -> std::process::ExitStatus {
        let executable = std::env::current_exe().expect("missing current unit-test executable");
        let working_directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("_ref/tmp");
        assert!(working_directory.is_dir(), "missing private child working directory");

        eprintln!("[wp3 pipe] case={case} phase=launch");
        let status = Command::new("/usr/bin/prlimit")
            .args(["--core=0", "--", "/usr/bin/timeout", "--signal=TERM", "--kill-after=1s", "5s"])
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
        assert!(allowed.success(), "allowed allocator control failed: {allowed}");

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
        for case in ["job-preparation", "job-raw-exec", "job-socket-stderr", "job-pty"] {
            let status = private_child(case);
            assert!(status.success(), "private {case} test failed: {status}");
        }
    }

    #[test]
    fn wp2d_exec_conformance_contracts_run_in_private_processes() {
        for case in [
            "wp2d-candidate",
            "job-unselected-env-backing-oom",
            "job-unselected-env-pointer-oom",
            "job-selected-base-bytes-oom",
            "job-selected-base-pointer-oom",
            "job-selected-cwd-backing-oom",
            "job-selected-cwd-pointer-oom",
            "job-selected-argv-pointer-oom",
            "wp2d-prepared-exec-oom",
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

        let case = case
            .to_str()
            .expect("spawn case name is not UTF-8");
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
            "raw-command" => {
                direction_case(b"printf '%s' 'raw-\xff-argument'", false, true, b"", b"raw-\xff-argument")
            }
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
            "wp2d-candidate" => exec_conformance::run_candidate_exec_conformance(),
            "job-unselected-env-backing-oom" => {
                job_unselected_environment_oom_is_ignored(JOB_REQUESTED_PWD_BACKING_ALLOCATION)
            }
            "job-unselected-env-pointer-oom" => {
                job_unselected_environment_oom_is_ignored(JOB_REQUESTED_PWD_POINTER_ALLOCATION)
            }
            "job-selected-base-bytes-oom" => {
                job_selected_environment_oom_is_asynchronous(JOB_BASE_ENV_BYTES_ALLOCATION)
            }
            "job-selected-base-pointer-oom" => {
                job_selected_environment_oom_is_asynchronous(JOB_BASE_ENV_POINTER_ALLOCATION)
            }
            "job-selected-cwd-backing-oom" => {
                job_selected_environment_oom_is_asynchronous(JOB_REQUESTED_PWD_BACKING_ALLOCATION)
            }
            "job-selected-cwd-pointer-oom" => {
                job_selected_environment_oom_is_asynchronous(JOB_REQUESTED_PWD_POINTER_ALLOCATION)
            }
            "job-selected-argv-pointer-oom" => job_selected_argv_oom_is_asynchronous(),
            "wp2d-prepared-exec-oom" => prepared_exec_oom_matrix(),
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
        child_fd_override: Option<i32>,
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

        let mut exec_argv = [
            c"sh"
                .as_ptr()
                .cast_mut(),
            c"-c"
                .as_ptr()
                .cast_mut(),
            command
                .as_ptr()
                .cast_mut(),
        ];
        let prepared_argv = unsafe {
            PreparedArgv::prepare(exec_argv.len() as i32, exec_argv.as_mut_ptr())
                .expect("failed to prepare pipe-pane argv")
        };
        let environment = ProcessEnvironment::capture();
        let environment_view = environment.child_view();
        let prepared_path = unsafe {
            PreparedExec::prepare_path_for(CStr::from_ptr(_PATH_BSHELL.as_ptr()), environment_view)
                .expect("failed to prepare pipe-pane path")
        };
        let prepared_exec = unsafe {
            PreparedExec::prepare(
                prepared_argv.child_view(),
                environment_view,
                &prepared_path,
                CStr::from_ptr(_PATH_BSHELL.as_ptr()),
            )
            .expect("failed to prepare pipe-pane exec")
        };

        let mut signal_mask = SignalMaskGuard::block_all();
        let spawn = PipePaneSpawnData::prepare(
            ChildExec::borrowed(&prepared_exec),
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
        let status = child
            .child
            .wait_exited();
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
        assert_ne!(original_flags, -1, "failed to inspect inherited FD flags, errno {}", last_errno());
        assert_eq!(
            unsafe { fcntl(inherited_fd, F_SETFD, original_flags & !FD_CLOEXEC) },
            0,
            "failed to clear inherited FD CLOEXEC, errno {}",
            last_errno()
        );
        let inheritable_flags = unsafe { fcntl(inherited_fd, F_GETFD) };
        assert_ne!(inheritable_flags, -1, "failed to recheck inherited FD flags, errno {}", last_errno());
        assert_eq!(inheritable_flags & FD_CLOEXEC, 0, "test FD remains CLOEXEC");

        let inherited_fd = inherited.as_raw_fd();
        let command =
            format!("if [ ! -e /proc/self/fd/{inherited_fd} ]; then printf fd-closed; else printf fd-open; fi");
        let plain_exec = Command::new("/bin/sh")
            .args(["-c", &command])
            .output()
            .expect("failed to run inheritable FD negative control");
        assert!(
            plain_exec
                .status
                .success(),
            "plain exec control failed: {plain_exec:?}"
        );
        assert_eq!(plain_exec.stdout, b"fd-open");

        let mut child = spawn_shell(command.as_bytes(), false, true);
        let mut output = Vec::new();
        child
            .pipe
            .read_to_end(&mut output)
            .expect("failed to read closure result");
        let status = child
            .child
            .wait_exited();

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
        let status = child
            .child
            .wait_exited();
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
        child
            .child
            .assert_running();
        child
            .pipe
            .write_all(b"release\n")
            .expect("failed to release waiting shell");
        child
            .pipe
            .shutdown(std::net::Shutdown::Write)
            .expect("failed to finish shell release");
        assert_eq!(
            exit_code(
                child
                    .child
                    .wait_exited()
            ),
            Some(7)
        );
    }

    fn owned_child_kills_and_reaps_on_unwind() {
        let mut spawned = spawn_shell(b"printf R; IFS= read -r release; [ \"$release\" = release ]", true, true);
        let mut ready = [0];
        spawned
            .pipe
            .read_exact(&mut ready)
            .expect("failed to receive unwind-control handshake");
        assert_eq!(ready, *b"R");
        spawned
            .child
            .assert_running();
        let pid = spawned
            .child
            .pid();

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
        assert_eq!(result, -1, "OwnedChild left child {pid} waitable: {status:#x}");
        assert_eq!(errno, ECHILD, "waitpid({pid}) failed with errno {errno}");
    }

    fn signal_dispositions_and_mask_are_preserved() {
        let ignored = unsafe { std::mem::transmute::<intptr_t, __sighandler_t>(1) };
        let ignore_action = sigaction {
            __sigaction_handler: sigaction_handler {
                sa_handler: ignored,
            },
            sa_mask: __sigset_t {
                __val: [0; 16],
            },
            sa_flags: SA_RESTART,
            sa_restorer: None,
        };
        for signal in EXPECTED_RESET_SIGNALS {
            assert_eq!(
                unsafe { libc_sigaction(signal, &ignore_action, ptr::null_mut()) },
                0,
                "failed to install ignored disposition for signal {signal}, errno {}",
                last_errno()
            );
        }
        for signal in [SIGTTIN, SIGTTOU] {
            assert_eq!(
                unsafe { libc_sigaction(signal, &ignore_action, ptr::null_mut()) },
                0,
                "failed to install preserved disposition for signal {signal}, errno {}",
                last_errno()
            );
        }

        let mut parent_mask = SignalMaskGuard::block_all();
        let expected_mask = parent_mask.previous;
        let mut blocked_mask = sigset_t {
            __val: [0; 16],
        };
        assert_eq!(
            unsafe { sigprocmask(SIG_SETMASK, ptr::null(), &raw mut blocked_mask) },
            0,
            "failed to inspect blocked signal mask, errno {}",
            last_errno()
        );
        assert_ne!(
            blocked_mask.__val, expected_mask.__val,
            "signal-mask fixture did not distinguish inherited and restored states"
        );

        let spawn = PipePaneSpawnData::prepare(ChildExec::failed(), expected_mask, [-1, -1], false, false);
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
            sa_mask: __sigset_t {
                __val: [0; 16],
            },
            sa_flags: SA_RESTART,
            sa_restorer: None,
        };
        unsafe { libc_sigaction(SIGCHLD, &default_action, ptr::null_mut()) };
        child.wait_stopped();
        assert_eq!(
            unsafe { kill(child.pid(), SIGCONT) },
            0,
            "failed to continue signal-test child, errno {}",
            last_errno()
        );
        let status = child.wait_exited();

        parent_mask.restore();
        assert_eq!(exit_code(status), Some(0), "signal state status {status:#x}");
    }

    unsafe fn inspect_exec_signal_state(expected_mask: &sigset_t, ignored: __sighandler_t) -> i32 {
        let mut signal_index = 0;
        while signal_index < EXPECTED_RESET_SIGNALS.len() {
            let failure_base = 10 + signal_index as i32 * 5;
            let mut action = sigaction {
                __sigaction_handler: sigaction_handler {
                    sa_handler: ignored,
                },
                sa_mask: __sigset_t {
                    __val: [0; 16],
                },
                sa_flags: 0,
                sa_restorer: None,
            };
            if libc_sigaction(EXPECTED_RESET_SIGNALS[signal_index], ptr::null(), &raw mut action) == -1 {
                return failure_base;
            }
            if action
                .__sigaction_handler
                .sa_handler
                .is_some()
            {
                return failure_base + 1;
            }
            if action.sa_flags & SA_RESTART == 0 {
                return failure_base + 2;
            }
            if action
                .sa_mask
                .__val[0]
                != 0
            {
                return failure_base + 3;
            }
            signal_index += 1;
        }

        for (signal, failure) in [(SIGTTIN, 70), (SIGTTOU, 71)] {
            let mut action = sigaction {
                __sigaction_handler: sigaction_handler {
                    sa_handler: SIG_DFL,
                },
                sa_mask: __sigset_t {
                    __val: [0; 16],
                },
                sa_flags: 0,
                sa_restorer: None,
            };
            if libc_sigaction(signal, ptr::null(), &raw mut action) == -1
                || std::mem::transmute::<__sighandler_t, intptr_t>(
                    action
                        .__sigaction_handler
                        .sa_handler,
                ) != std::mem::transmute::<__sighandler_t, intptr_t>(ignored)
            {
                return failure;
            }
        }

        let mut current_mask = sigset_t {
            __val: [0; 16],
        };
        if sigprocmask(SIG_SETMASK, ptr::null(), &raw mut current_mask) == -1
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
        let status = child
            .child
            .wait_exited();
        worker.finish();

        assert_eq!(exit_code(status), Some(0));
        assert_eq!(output, b"threaded-parent-ok");
    }

    unsafe fn environment_entries(view: ChildEnvp) -> Vec<Vec<u8>> {
        assert!(!view.prep_failed());
        let mut entries = Vec::new();
        let mut pointer = view.pointers();
        while !(*pointer).is_null() {
            entries.push(
                CStr::from_ptr(*pointer)
                    .to_bytes()
                    .to_vec(),
            );
            pointer = pointer.add(1);
        }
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

    fn job_preparation_contracts() {
        unsafe {
            let parent_environment = parent_environment_snapshot();
            let mut environment = Environment::default();
            set_environment_entry(&mut environment, b"ZED", Some(b"last"), false);
            set_environment_entry(&mut environment, b"ALPHA", Some(b"raw-\xff"), false);
            set_environment_entry(&mut environment, b"EMPTY", Some(b""), false);
            set_environment_entry(&mut environment, b"PW", Some(b"prefix"), false);
            set_environment_entry(&mut environment, b"PWD", Some(b"old"), false);
            set_environment_entry(&mut environment, b"PWD-", Some(b"dash"), false);
            set_environment_entry(&mut environment, b"PWD0", Some(b"zero"), false);
            set_environment_entry(&mut environment, b"PX", Some(b"after"), false);
            set_environment_entry(&mut environment, b"RAW-\xfe", Some(b"non-utf8-name"), false);
            set_environment_entry(&mut environment, b"SHELL", Some(b"hidden"), true);
            set_environment_entry(&mut environment, b"HIDDEN", Some(b"secret"), true);
            set_environment_entry(&mut environment, b"", Some(b"empty-name"), false);
            set_environment_entry(&mut environment, b"BAD=NAME", Some(b"invalid"), false);
            set_environment_entry(&mut environment, b"NOVALUE", None, false);

            for allocation in [0, 1] {
                fail_preparation_allocation_at(allocation);
                assert!(
                    PreparedEnvironment::prepare(&environment).is_err(),
                    "base preparation allocation {allocation} unexpectedly succeeded"
                );
                clear_preparation_allocation_failure();
            }
            let prepared = PreparedEnvironment::prepare(&environment).expect("base environment prep failed");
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
                .child_view()
                .with_variable(b"SHELL", b"/bin/custom-shell")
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

            let mut visible_shell_environment = Environment::default();
            set_environment_entry(&mut visible_shell_environment, b"ALPHA", Some(b"first"), false);
            set_environment_entry(&mut visible_shell_environment, b"SHELL", Some(b"old"), false);
            set_environment_entry(&mut visible_shell_environment, b"ZED", Some(b"last"), false);
            let visible_shell = PreparedEnvironment::prepare(&visible_shell_environment).unwrap();
            let visible_base = visible_shell
                .variant(PwdMode::Preserve)
                .unwrap();
            let visible_late = visible_base
                .child_view()
                .with_variable(b"SHELL", b"/bin/new")
                .unwrap();
            assert_eq!(
                environment_entries(visible_late.child_view()),
                [b"ALPHA=first".to_vec(), b"SHELL=/bin/new".to_vec(), b"ZED=last".to_vec(),]
            );

            let raw0 = CString::new(b"raw-\xff".as_slice()).unwrap();
            let raw1 = CString::new(b"second".as_slice()).unwrap();
            let mut raw = [
                raw0.as_ptr()
                    .cast_mut(),
                raw1.as_ptr()
                    .cast_mut(),
            ];
            fail_preparation_allocation_at(0);
            assert!(PreparedArgv::prepare(raw.len() as i32, raw.as_mut_ptr()).is_err());
            clear_preparation_allocation_failure();
            let prepared_argv = PreparedArgv::prepare(raw.len() as i32, raw.as_mut_ptr()).unwrap();
            let child_argv = prepared_argv.child_view();
            assert!(!child_argv.prep_failed());
            assert_eq!(CStr::from_ptr(*child_argv.pointers()).to_bytes(), b"raw-\xff");
            assert_eq!(
                CStr::from_ptr(
                    *child_argv
                        .pointers()
                        .add(1)
                )
                .to_bytes(),
                b"second"
            );
            assert!(
                (*child_argv
                    .pointers()
                    .add(2))
                .is_null()
            );

            fail_preparation_allocation_at(0);
            assert!(
                prepared
                    .variant(PwdMode::Set(c"/unused".as_ptr()))
                    .is_err()
            );
            let selected = prepared
                .variant(PwdMode::Set(c"/selected".as_ptr()))
                .unwrap();
            assert!(
                environment_entries(selected.child_view())
                    .iter()
                    .any(|entry| entry == b"PWD=/selected")
            );
            clear_preparation_allocation_failure();

            let unselected = prepared
                .variant(PwdMode::Set(c"/unused".as_ptr()))
                .unwrap();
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

            assert_parent_environment_unchanged(parent_environment);
        }
    }

    unsafe fn initialize_job_globals(core: crate::app::core::CoreHandle) {
        let state = core.state();
        *state
            .global_environment()
            .borrow_mut() = Environment::default();
        core.state()
            .set_socket_path(
                b"/tmp/wp3-job-test"
                    .as_slice()
                    .into(),
            );
        core.state()
            .with_config_state(|state| state.set_finished(false));
    }

    async unsafe fn run_raw_job(
        driver: &mut RoleDriver,
        arguments: &[CString],
        environment: Option<&Environment>,
        cwd: *const std::ffi::c_char,
    ) -> (Vec<u8>, i32) {
        let mut argv: Vec<*mut std::ffi::c_char> = arguments
            .iter()
            .map(|argument| {
                argument
                    .as_ptr()
                    .cast_mut()
            })
            .collect();
        let parent_environment = parent_environment_snapshot();
        let job = job_run(
            &mut driver.io_context(),
            ptr::null(),
            argv.len() as i32,
            argv.as_mut_ptr(),
            environment,
            ptr::null_mut(),
            cwd,
            JobCallbacks::default(),
            0,
            80,
            24,
        )
        .expect("raw job startup failed");
        let result = transferred_job_output(driver, job).await;
        assert_parent_environment_unchanged(parent_environment);
        result
    }

    async unsafe fn run_command_job(
        driver: &mut RoleDriver,
        command: &CStr,
        flags: i32,
        input: Option<&[u8]>,
    ) -> (Vec<u8>, i32) {
        let job = job_run(
            &mut driver.io_context(),
            command.as_ptr(),
            0,
            ptr::null_mut(),
            None,
            ptr::null_mut(),
            ptr::null(),
            JobCallbacks::default(),
            flags,
            80,
            24,
        )
        .expect("command job startup failed");
        if let Some(input) = input {
            driver
                .io_context()
                .jobs
                .write(job, input)
                .expect("command job input was not accepted");
        }
        transferred_job_output(driver, job).await
    }

    async unsafe fn transferred_job_output(driver: &mut RoleDriver, job: JobId) -> (Vec<u8>, i32) {
        let transfer = loop {
            if let Some(transfer) = job_transfer(&mut driver.io_context(), job).expect("job handoff failed") {
                break transfer;
            }
            driver
                .wait_for_progress()
                .await
                .expect("job handoff made no progress");
            dispatch_job_test_turn(driver);
        };
        let process_id = transfer
            .pid
            .expect("transferred job has already been reaped");
        let mut child = OwnedChild::new(process_id.as_raw());
        let HandoffEndpoint::Stream(stream) = transfer.endpoint else {
            panic!("socket job returned a non-stream endpoint");
        };
        // The test becomes the descriptor's owner and closes it itself, so the
        // census witness is handed over here rather than carried further.
        let mut stream = stream
            .release_ownership()
            .into_std()
            .expect("failed to recover std job stream");
        crate::app::tmux::setblocking(stream.as_raw_fd(), 1);
        stream
            .set_read_timeout(Some(CHILD_DEADLINE))
            .unwrap();
        stream
            .shutdown(std::net::Shutdown::Write)
            .unwrap();
        let mut output = transfer.output;
        stream
            .read_to_end(&mut output)
            .unwrap();
        (output, child.wait_exited())
    }

    unsafe fn dispatch_job_test_turn(driver: &mut RoleDriver) {
        driver
            .dispatch_signal_turn(|_, _| {})
            .expect("job test signal dispatch failed");
        driver
            .dispatch_io_turn()
            .expect("job test I/O dispatch failed");
        job_dispatch(driver);
    }

    fn make_executable(path: &std::path::Path, contents: &[u8], mode: u32) {
        std::fs::write(path, contents).unwrap();
        std::fs::set_permissions(path, Permissions::from_mode(mode)).unwrap();
    }

    fn job_raw_exec_contracts() {
        unsafe {
            let core = test_core();
            initialize_job_globals(core.handle());
            let _allocator_trap = ForkAllocatorTrapGuard::enable();
            run_role(|| async move {
                let mut driver = RoleDriver::start(core).expect("failed to start job test driver");
                let arguments = [
                    CString::new("sh").unwrap(),
                    CString::new("-c").unwrap(),
                    CString::new("printf '%s' \"$1\"").unwrap(),
                    CString::new("sh").unwrap(),
                    CString::new(b"raw-\xff".as_slice()).unwrap(),
                ];
                let (output, status) = run_raw_job(&mut driver, &arguments, None, ptr::null()).await;
                assert_eq!(exit_code(status), Some(0));
                assert_eq!(output, b"raw-\xff");

                let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("_ref/tmp")
                    .join(format!("wp3-job-path-{}", getpid()));
                std::fs::create_dir(&root).unwrap();
                let bin = root.join("relative-bin");
                std::fs::create_dir(&bin).unwrap();
                make_executable(&root.join("empty-path-probe"), b"#!/bin/sh\nprintf empty-path", 0o755);
                make_executable(&bin.join("relative-probe"), b"#!/bin/sh\nprintf relative-path", 0o755);
                make_executable(&bin.join("enoexec-probe"), b"printf enoexec-fallback", 0o755);
                make_executable(&bin.join("denied-probe"), b"#!/bin/sh\nexit 0", 0o644);
                let cwd = CString::new(
                    root.as_os_str()
                        .as_encoded_bytes(),
                )
                .unwrap();

                let mut empty_path = Environment::default();
                set_environment_entry(&mut empty_path, b"PATH", Some(b""), false);
                let args = [CString::new("empty-path-probe").unwrap()];
                let (output, status) = run_raw_job(&mut driver, &args, Some(&empty_path), cwd.as_ptr()).await;
                assert_eq!(exit_code(status), Some(0));
                assert_eq!(output, b"empty-path");

                let mut relative_path = Environment::default();
                set_environment_entry(&mut relative_path, b"PATH", Some(b"relative-bin"), false);
                for (program, expected, expected_status) in [
                    ("relative-probe", b"relative-path".as_slice(), 0),
                    ("enoexec-probe", b"enoexec-fallback".as_slice(), 0),
                    ("denied-probe", b"".as_slice(), 1),
                ] {
                    let args = [CString::new(program).unwrap()];
                    let (output, status) =
                        run_raw_job(&mut driver, &args, Some(&relative_path), cwd.as_ptr()).await;
                    assert_eq!(exit_code(status), Some(expected_status), "program {program}");
                    assert_eq!(output, expected, "program {program}");
                }
                std::fs::remove_dir_all(&root).unwrap();
                driver
                    .shutdown()
                    .await
                    .expect("job test driver shutdown failed");
            })
            .expect("failed to create job test runtime");
        }
    }

    unsafe fn start_preparation_failure_job(
        io: &mut crate::app::driver::IoContext<'_>,
        cwd: &CStr,
        allocation: usize,
    ) -> Option<JobId> {
        fail_preparation_allocation_at(allocation);
        let _allocator_trap = ForkAllocatorTrapGuard::enable();
        let job = job_run(
            io,
            c"printf unselected-candidate-ok".as_ptr(),
            0,
            ptr::null_mut(),
            None,
            ptr::null_mut(),
            cwd.as_ptr(),
            JobCallbacks::default(),
            0,
            80,
            24,
        );
        clear_preparation_allocation_failure();
        job
    }

    fn job_unselected_environment_oom_is_ignored(allocation: usize) {
        unsafe {
            assert_eq!(crate::platform::libc_bindings::setenv(c"HOME".as_ptr(), c"/".as_ptr(), 1), 0);
            let core = test_core();
            initialize_job_globals(core.handle());
            let (output, status) = run_role(|| async move {
                let mut driver = RoleDriver::start(core).expect("failed to start OOM job driver");
                let job = start_preparation_failure_job(
                    &mut driver.io_context(),
                    c"/definitely-missing-wp3-job-cwd",
                    allocation,
                )
                .expect("parent reported an unselected prep failure");
                let result = transferred_job_output(&mut driver, job).await;
                driver
                    .shutdown()
                    .await
                    .expect("OOM job driver shutdown failed");
                result
            })
            .expect("failed to create OOM job runtime");
            assert_eq!(output, b"unselected-candidate-ok");
            assert_eq!(exit_code(status), Some(0));
        }
    }

    fn record_job_completion(job: JobId, io: &mut crate::app::driver::IoContext<'_>) {
        let status = io
            .jobs
            .status(job)
            .expect("a completing job is still registered");
        let output = io
            .jobs
            .take_output(job)
            .expect("a completing job is still registered");
        JOB_COMPLETION_STATUS.store(status as usize, Ordering::SeqCst);
        JOB_COMPLETION_OUTPUT_LENGTH.store(output.len(), Ordering::SeqCst);
        JOB_COMPLETED.store(true, Ordering::SeqCst);
    }

    fn job_selected_environment_oom_is_asynchronous(allocation: usize) {
        unsafe {
            assert_eq!(crate::platform::libc_bindings::setenv(c"HOME".as_ptr(), c"/".as_ptr(), 1), 0);
            let core = test_core();
            initialize_job_globals(core.handle());
            JOB_COMPLETED.store(false, Ordering::SeqCst);
            JOB_COMPLETION_STATUS.store(0, Ordering::SeqCst);
            JOB_COMPLETION_OUTPUT_LENGTH.store(usize::MAX, Ordering::SeqCst);

            let parent_environment = parent_environment_snapshot();
            run_role(|| async move {
                let mut driver = RoleDriver::start(core).expect("failed to start selected OOM driver");
                fail_preparation_allocation_at(allocation);
                let _allocator_trap = ForkAllocatorTrapGuard::enable();
                let job = job_run(
                    &mut driver.io_context(),
                    c"printf selected-command-ran".as_ptr(),
                    0,
                    ptr::null_mut(),
                    None,
                    ptr::null_mut(),
                    c"/".as_ptr(),
                    JobCallbacks {
                        complete: Some(Box::new(|job, io| record_job_completion(job, io))),
                        ..JobCallbacks::default()
                    },
                    0,
                    80,
                    24,
                );
                clear_preparation_allocation_failure();
                let job = job.expect("selected prep OOM became a synchronous startup error");
                let process_id = driver
                    .io_context()
                    .jobs
                    .process_id(job)
                    .expect("new job has no process");
                let pid = process_id.as_raw();
                let mut child = OwnedChild::new(pid);
                let status = child.wait_exited();
                assert_eq!(exit_code(status), Some(1));
                assert_ne!(exit_code(status), Some(ALLOCATOR_FAILURE));
                job_check_died(&mut driver.io_context(), pid, status);
                let deadline = tokio::time::Instant::now() + CHILD_DEADLINE;
                while !JOB_COMPLETED.load(Ordering::SeqCst) {
                    tokio::time::timeout_at(deadline, driver.wait_for_progress())
                        .await
                        .expect("job EOF completion timed out")
                        .expect("job EOF wait failed");
                    dispatch_job_test_turn(&mut driver);
                }
                driver
                    .shutdown()
                    .await
                    .expect("selected OOM driver shutdown failed");
            })
            .expect("failed to create selected OOM runtime");
            assert!(JOB_COMPLETED.load(Ordering::SeqCst), "job EOF completion did not run");
            assert_eq!(exit_code(JOB_COMPLETION_STATUS.load(Ordering::SeqCst) as i32), Some(1));
            assert_eq!(JOB_COMPLETION_OUTPUT_LENGTH.load(Ordering::SeqCst), 0);
            assert_parent_environment_unchanged(parent_environment);
        }
    }

    fn job_selected_argv_oom_is_asynchronous() {
        unsafe {
            let core = test_core();
            initialize_job_globals(core.handle());
            let argument = CString::new("/bin/true").unwrap();
            let mut argv = [argument
                .as_ptr()
                .cast_mut()];
            let parent_environment = parent_environment_snapshot();
            let (output, status) = run_role(|| async move {
                let mut driver = RoleDriver::start(core).expect("failed to start argv OOM driver");
                fail_preparation_allocation_at(0);
                let _allocator_trap = ForkAllocatorTrapGuard::enable();
                let job = job_run(
                    &mut driver.io_context(),
                    ptr::null(),
                    argv.len() as i32,
                    argv.as_mut_ptr(),
                    None,
                    ptr::null_mut(),
                    ptr::null(),
                    JobCallbacks::default(),
                    0,
                    80,
                    24,
                );
                clear_preparation_allocation_failure();
                let job = job.expect("argv pointer preparation OOM became a synchronous startup error");
                let result = transferred_job_output(&mut driver, job).await;
                driver
                    .shutdown()
                    .await
                    .expect("argv OOM driver shutdown failed");
                result
            })
            .expect("failed to create argv OOM runtime");
            assert!(output.is_empty());
            assert_eq!(exit_code(status), Some(1));
            assert_ne!(exit_code(status), Some(ALLOCATOR_FAILURE));
            assert_parent_environment_unchanged(parent_environment);
        }
    }

    fn prepared_exec_oom_matrix() {
        unsafe {
            let mut environment = Environment::default();
            set_environment_entry(&mut environment, b"PATH", Some(b"/bin"), false);
            let prepared_environment = PreparedEnvironment::prepare(&environment).unwrap();
            let selected_environment = prepared_environment
                .variant(PwdMode::Preserve)
                .unwrap();
            let argument = CString::new("/bin/true").unwrap();
            let mut raw = [argument
                .as_ptr()
                .cast_mut()];
            let prepared_argv = PreparedArgv::prepare(1, raw.as_mut_ptr()).unwrap();
            let argv = prepared_argv.child_view();
            let envp = selected_environment.child_view();
            let shell = CStr::from_ptr(_PATH_BSHELL.as_ptr());

            fail_preparation_allocation_at(usize::MAX);
            let counted_path = PreparedExec::prepare_path(argv, envp).unwrap();
            let counted_exec = PreparedExec::prepare(argv, envp, &counted_path, shell).unwrap();
            let allocation_count = preparation_allocation_count();
            clear_preparation_allocation_failure();
            assert_eq!(
                allocation_count, 4,
                "path storage, candidate metadata, and shell fallback must remain fallible"
            );

            let selected_path = PreparedExec::prepare_path(argv, envp).unwrap();
            let selected_exec = PreparedExec::prepare(argv, envp, &selected_path, shell).unwrap();
            for allocation in 0..allocation_count {
                fail_preparation_allocation_at(allocation);
                let failed_path = PreparedExec::prepare_path(argv, envp);
                let failed_exec = failed_path
                    .as_ref()
                    .ok()
                    .and_then(|path| PreparedExec::prepare(argv, envp, path, shell).ok());
                clear_preparation_allocation_failure();
                assert!(failed_exec.is_none(), "prepared exec allocation {allocation} unexpectedly succeeded");

                assert_eq!(
                    exit_code(run_child_exec(ChildExec::failed())),
                    Some(1),
                    "selected prepared-exec OOM {allocation} was not asynchronous"
                );
                assert_eq!(
                    exit_code(run_child_exec(ChildExec::borrowed(&selected_exec))),
                    Some(0),
                    "unselected prepared-exec OOM {allocation} changed the selected branch"
                );
            }
            drop(counted_exec);
        }
    }

    unsafe fn run_child_exec(exec: ChildExec<'_>) -> i32 {
        let _allocator_trap = ForkAllocatorTrapGuard::enable();
        let pid = fork();
        if pid == 0 {
            exec.exec_in_child();
            _exit(1);
        }
        assert_ne!(pid, -1, "prepared-exec fork failed, errno {}", last_errno());
        OwnedChild::new(pid).wait_exited()
    }

    fn job_socket_stderr_contract() {
        unsafe {
            let core = test_core();
            initialize_job_globals(core.handle());
            let _allocator_trap = ForkAllocatorTrapGuard::enable();
            run_role(|| async move {
                let mut driver = RoleDriver::start(core).expect("failed to start command job driver");
                let (output, status) =
                    run_command_job(&mut driver, c"printf stdout; printf stderr >&2", JOB_SHOWSTDERR, None)
                        .await;
                assert_eq!(exit_code(status), Some(0));
                assert_eq!(output, b"stdoutstderr");
                let (output, status) =
                    run_command_job(&mut driver, c"printf stdout; printf hidden >&2", 0, None).await;
                assert_eq!(exit_code(status), Some(0));
                assert_eq!(output, b"stdout");
                let (output, status) = run_command_job(
                    &mut driver,
                    c"IFS= read -r line; printf 'reply:%s' \"$line\"",
                    0,
                    Some(b"queued-input\n"),
                )
                .await;
                assert_eq!(exit_code(status), Some(0));
                assert_eq!(output, b"reply:queued-input");
                driver
                    .shutdown()
                    .await
                    .expect("command job driver shutdown failed");
            })
            .expect("failed to create command job runtime");
        }
    }

    fn job_pty_contract() {
        unsafe {
            let core = test_core();
            initialize_job_globals(core.handle());
            let _allocator_trap = ForkAllocatorTrapGuard::enable();
            run_role(|| async move {
                let mut driver = RoleDriver::start(core).expect("failed to start PTY job driver");
                let job = job_run(
                    &mut driver.io_context(),
                    c"printf pty-output".as_ptr(),
                    0,
                    ptr::null_mut(),
                    None,
                    ptr::null_mut(),
                    ptr::null(),
                    JobCallbacks::default(),
                    JOB_PTY,
                    80,
                    24,
                )
                .expect("PTY job startup failed");
                let transfer = loop {
                    if let Some(transfer) =
                        job_transfer(&mut driver.io_context(), job).expect("PTY handoff failed")
                    {
                        break transfer;
                    }
                    driver
                        .wait_for_progress()
                        .await
                        .expect("PTY handoff wait failed");
                    dispatch_job_test_turn(&mut driver);
                };
                assert!(
                    transfer
                        .tty
                        .starts_with(b"/dev/pts/")
                );
                let HandoffEndpoint::PollableFd(descriptor) = transfer.endpoint else {
                    panic!("PTY job returned a non-pollable endpoint");
                };
                let process_id = transfer
                    .pid
                    .expect("transferred PTY job has already been reaped");
                let mut child = OwnedChild::new(process_id.as_raw());
                let mut file = File::from(descriptor.release_ownership());
                let mut output = transfer.output;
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
                driver
                    .shutdown()
                    .await
                    .expect("PTY job driver shutdown failed");
            })
            .expect("failed to create PTY job runtime");
        }
    }

    fn exit_code(status: i32) -> Option<i32> {
        ((status & 0x7f) == 0).then_some((status >> 8) & 0xff)
    }

    const _: () = {
        assert!(SIG_DFL.is_none());
        assert!(SIGUSR1 != SIGUSR2);
    };
}

use core::ffi::c_char;
use std::ffi::CStr;
use std::os::unix::ffi::OsStringExt;
use std::ptr;

use crate::app::tmux::shell_argv0_name;
use crate::environment::{Environment, EnvironmentEntryView};
use crate::platform::libc_bindings::{
    __sigset_t, _PATH_DEVNULL, _exit, O_RDWR, O_WRONLY, SA_RESTART, SIG_DFL, SIG_SETMASK, STDERR_FILENO,
    STDIN_FILENO, STDOUT_FILENO, chdir, close, closefrom, dup2, open, setpgid, sigaction, sigaction_handler,
    sigprocmask, sigset_t,
};
use crate::process::exec::ChildExec;
use crate::process::proc::{
    PROC_SIGNAL_DEFAULTS_AFTER_BACKEND, PROC_SIGNAL_DEFAULTS_BEFORE_BACKEND, reset_signal_dispositions,
};

#[derive(Debug, Clone, Copy)]
pub(crate) struct PreparationError;

/// Test-only fault injection for exec preparation: fail the Nth allocation point.
#[cfg(test)]
pub(crate) mod preparation_faults {
    use std::sync::atomic::{AtomicUsize, Ordering};

    static ALLOCATION_COUNT: AtomicUsize = AtomicUsize::new(0);
    static FAILURE_AT: AtomicUsize = AtomicUsize::new(usize::MAX);

    pub(crate) fn fail_preparation_allocation_at(index: usize) {
        ALLOCATION_COUNT.store(0, Ordering::SeqCst);
        FAILURE_AT.store(index, Ordering::SeqCst);
    }

    pub(crate) fn clear_preparation_allocation_failure() {
        FAILURE_AT.store(usize::MAX, Ordering::SeqCst);
        ALLOCATION_COUNT.store(0, Ordering::SeqCst);
    }

    pub(crate) fn preparation_allocation_count() -> usize {
        ALLOCATION_COUNT.load(Ordering::SeqCst)
    }

    /// Counts one allocation point; true when it is the one armed to fail.
    pub(super) fn next_allocation_fails() -> bool {
        let index = ALLOCATION_COUNT.fetch_add(1, Ordering::SeqCst);
        FAILURE_AT.load(Ordering::SeqCst) == index
    }
}

fn try_reserve<T>(items: &mut Vec<T>, additional: usize) -> Result<(), PreparationError> {
    if additional == 0 {
        return Ok(());
    }
    preparation_allocation_point()?;
    items
        .try_reserve_exact(additional)
        .map_err(|_| PreparationError)
}

pub(crate) fn preparation_allocation_point() -> Result<(), PreparationError> {
    #[cfg(test)]
    if preparation_faults::next_allocation_fails() {
        return Err(PreparationError);
    }
    Ok(())
}

#[derive(Clone, Copy)]
pub(crate) struct ExecSignalState {
    old_mask: sigset_t,
    default_action: sigaction,
}

impl ExecSignalState {
    pub(crate) fn prepare(old_mask: sigset_t) -> Self {
        Self {
            old_mask,
            default_action: sigaction {
                __sigaction_handler: sigaction_handler {
                    sa_handler: SIG_DFL,
                },
                sa_mask: __sigset_t {
                    __val: [0; 16],
                },
                sa_flags: SA_RESTART,
                sa_restorer: None,
            },
        }
    }

    pub(crate) fn reset_dispositions(&self) {
        reset_signal_dispositions(PROC_SIGNAL_DEFAULTS_BEFORE_BACKEND, &self.default_action);
        reset_signal_dispositions(PROC_SIGNAL_DEFAULTS_AFTER_BACKEND, &self.default_action);
    }

    pub(crate) fn restore_mask(&self) {
        // SAFETY: `old_mask` is the initialized mask captured before fork.
        unsafe { sigprocmask(SIG_SETMASK, &self.old_mask, ptr::null_mut()) };
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ChildCString<'a> {
    value: Option<&'a CStr>,
    prep_failed: bool,
}

impl<'a> ChildCString<'a> {
    pub(crate) fn borrowed(value: Option<&'a CStr>) -> Self {
        Self {
            value,
            prep_failed: false,
        }
    }

    pub(crate) fn failed(value: Option<&'a CStr>) -> Self {
        Self {
            value,
            prep_failed: true,
        }
    }

    pub(crate) fn pointer(self) -> *const c_char {
        self.value
            .map_or(ptr::null(), CStr::as_ptr)
    }

    pub(crate) fn prep_failed(self) -> bool {
        self.prep_failed
    }
}

pub(crate) struct PreparedShellArgv0 {
    bytes: Vec<u8>,
}

impl PreparedShellArgv0 {
    pub(crate) unsafe fn prepare(shell: *const c_char, is_login: bool) -> Result<Self, PreparationError> {
        let name = shell_argv0_name(CStr::from_ptr(shell).to_bytes());
        let length = name.len() + usize::from(is_login) + 1;
        let mut bytes = Vec::new();
        try_reserve(&mut bytes, length)?;
        if is_login {
            bytes.push(b'-');
        }
        bytes.extend_from_slice(name);
        bytes.push(0);
        Ok(Self {
            bytes,
        })
    }

    pub(crate) fn child_view(&self) -> ChildCString<'_> {
        // SAFETY: construction appends exactly one trailing NUL and copies no
        // interior NUL from the selected shell basename.
        let value = unsafe { CStr::from_bytes_with_nul_unchecked(&self.bytes) };
        ChildCString::borrowed(Some(value))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ChildArgv<'a> {
    pointers: Option<&'a [*const c_char]>,
    prep_failed: bool,
}

impl<'a> ChildArgv<'a> {
    pub(crate) fn failed() -> Self {
        Self {
            pointers: None,
            prep_failed: true,
        }
    }

    pub(crate) fn pointers(self) -> *const *const c_char {
        self.pointers
            .map_or(ptr::null(), <[*const c_char]>::as_ptr)
    }

    pub(crate) fn first(self) -> Option<*const c_char> {
        let pointer = self
            .pointers?
            .first()
            .copied()?;
        (!pointer.is_null()).then_some(pointer)
    }

    pub(crate) fn entries(self) -> Option<&'a [*const c_char]> {
        self.pointers
    }

    pub(crate) fn prep_failed(self) -> bool {
        self.prep_failed
    }
}

pub(crate) struct PreparedArgv {
    pointers: Vec<*const c_char>,
}

impl PreparedArgv {
    pub(crate) unsafe fn prepare(argc: i32, argv: *mut *mut c_char) -> Result<Self, PreparationError> {
        let count = usize::try_from(argc).map_err(|_| PreparationError)?;
        let capacity = count + 1;
        let mut pointers = Vec::new();
        try_reserve(&mut pointers, capacity)?;
        for index in 0..count {
            pointers.push((*argv.add(index)).cast_const());
        }
        pointers.push(ptr::null());
        Ok(Self {
            pointers,
        })
    }

    pub(crate) fn child_view(&self) -> ChildArgv<'_> {
        ChildArgv {
            pointers: Some(&self.pointers),
            prep_failed: false,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ChildEnvp<'a> {
    pointers: Option<&'a [*const c_char]>,
    prep_failed: bool,
}

/// A stable NUL-terminated envp snapshot prepared before fork.
pub(crate) struct ProcessEnvironment {
    _environment_bytes: Vec<u8>,
    pointers: Vec<*const c_char>,
}

impl ProcessEnvironment {
    /// Captures the current process environment and builds its pointer table.
    pub(crate) fn capture() -> Self {
        let mut bytes = Vec::new();
        let mut offsets = Vec::new();
        for (name, value) in std::env::vars_os() {
            offsets.push(bytes.len());
            bytes.extend_from_slice(&name.into_vec());
            bytes.push(b'=');
            bytes.extend_from_slice(&value.into_vec());
            bytes.push(0);
        }
        let mut pointers = offsets
            .into_iter()
            .map(|offset| {
                bytes[offset..]
                    .as_ptr()
                    .cast()
            })
            .collect::<Vec<_>>();
        pointers.push(ptr::null());
        Self {
            _environment_bytes: bytes,
            pointers,
        }
    }

    /// Borrows the snapshot for an exec attempt.
    pub(crate) fn child_view(&self) -> ChildEnvp<'_> {
        ChildEnvp::borrowed(&self.pointers)
    }
}

impl<'a> ChildEnvp<'a> {
    pub(crate) fn failed() -> Self {
        Self {
            pointers: None,
            prep_failed: true,
        }
    }

    pub(crate) fn borrowed(pointers: &'a [*const c_char]) -> Self {
        Self {
            pointers: Some(pointers),
            prep_failed: false,
        }
    }

    pub(crate) fn pointers(self) -> *const *const c_char {
        self.pointers
            .map_or(ptr::null(), <[*const c_char]>::as_ptr)
    }

    fn entries(self) -> Option<&'a [*const c_char]> {
        self.pointers
    }

    pub(crate) fn prep_failed(self) -> bool {
        self.prep_failed
    }

    pub(crate) unsafe fn with_variable(
        self,
        name: &[u8],
        value: &[u8],
    ) -> Result<PreparedEnvironmentVariant<'static>, PreparationError> {
        prepare_environment_variant(self, name, value, MissingVariablePosition::End)
    }
}

#[derive(Clone, Copy)]
pub(crate) enum PwdMode {
    Preserve,
    Set(*const c_char),
}

pub(crate) struct PreparedEnvironment {
    bytes: Vec<u8>,
    pointers: Vec<*const c_char>,
}

/// Keeps one stable envp variant alive until the child calls exec.
pub(crate) enum PreparedEnvironmentVariant<'a> {
    Borrowed(&'a PreparedEnvironment),
    Owned {
        _environment_bytes: Vec<u8>,
        pointers: Vec<*const c_char>,
    },
}

// A preserved environment borrows its prepared base. Replaced variables are
// copied into one owned buffer so chained variants never borrow a moved sibling.
// Every owner remains in the parent stack through fork; the child only uses its
// borrowed view and must exec or _exit without running Drop.

impl PreparedEnvironment {
    pub(crate) fn prepare(environment: &Environment) -> Result<Self, PreparationError> {
        let mut byte_count = 0usize;
        let mut entry_count = 0usize;
        for entry in environment.entries() {
            if environment_entry_is_exported(entry) {
                let Some(value) = entry.value() else {
                    continue;
                };
                let name = entry.name();
                byte_count += name.len() + 1 + value.len() + 1;
                entry_count += 1;
            }
        }

        let pointer_count = entry_count + 1;
        let mut bytes = Vec::new();
        let mut pointers = Vec::new();
        try_reserve(&mut bytes, byte_count)?;
        try_reserve(&mut pointers, pointer_count)?;

        for entry in environment.entries() {
            if environment_entry_is_exported(entry) {
                let Some(value) = entry.value() else {
                    continue;
                };
                let offset = bytes.len();
                bytes.extend_from_slice(entry.name());
                bytes.push(b'=');
                bytes.extend_from_slice(&value);
                bytes.push(0);
                pointers.push(offset as *const c_char);
            }
        }

        let base = bytes.as_mut_ptr();
        for pointer in &mut pointers {
            // SAFETY: every stored offset was taken from this same allocation before it was frozen.
            *pointer = unsafe { base.add(*pointer as usize) }.cast();
        }
        pointers.push(ptr::null());
        Ok(Self {
            bytes,
            pointers,
        })
    }

    pub(crate) fn child_view(&self) -> ChildEnvp<'_> {
        ChildEnvp::borrowed(&self.pointers)
    }

    pub(crate) unsafe fn variant(
        &self,
        pwd: PwdMode,
    ) -> Result<PreparedEnvironmentVariant<'_>, PreparationError> {
        match pwd {
            PwdMode::Preserve => Ok(PreparedEnvironmentVariant::Borrowed(self)),
            PwdMode::Set(value) => {
                let value = CStr::from_ptr(value).to_bytes();
                prepare_environment_variant(self.child_view(), b"PWD", value, MissingVariablePosition::Sorted)
            }
        }
    }
}

impl PreparedEnvironmentVariant<'_> {
    pub(crate) fn child_view(&self) -> ChildEnvp<'_> {
        let pointers = match self {
            PreparedEnvironmentVariant::Borrowed(environment) => &environment.pointers,
            PreparedEnvironmentVariant::Owned {
                pointers,
                ..
            } => pointers,
        };
        ChildEnvp::borrowed(pointers)
    }
}

#[derive(Clone, Copy)]
enum MissingVariablePosition {
    Sorted,
    End,
}

fn environment_entry_is_exported(entry: EnvironmentEntryView) -> bool {
    if entry.is_hidden()
        || entry
            .value()
            .is_none()
    {
        return false;
    }
    let name = entry.name();
    !name.is_empty() && !name.contains(&b'=')
}

unsafe fn prepare_environment_variant(
    source: ChildEnvp<'_>,
    name: &[u8],
    value: &[u8],
    missing_position: MissingVariablePosition,
) -> Result<PreparedEnvironmentVariant<'static>, PreparationError> {
    if source.prep_failed() {
        return Err(PreparationError);
    }
    let source_pointers = source
        .entries()
        .ok_or(PreparationError)?;
    let source_count = source_pointers
        .iter()
        .take_while(|pointer| !pointer.is_null())
        .count();
    let existing = source_pointers[..source_count]
        .iter()
        .position(|pointer| environment_name(*pointer) == name);
    let replacement_length = name.len() + 1 + value.len() + 1;
    let source_bytes = source_pointers[..source_count]
        .iter()
        .map(|pointer| environment_entry(*pointer).len())
        .sum::<usize>();
    let replaced_length = existing.map_or(0, |index| environment_entry(source_pointers[index]).len());
    let byte_count = source_bytes - replaced_length + replacement_length;
    let capacity = source_count + usize::from(existing.is_none()) + 1;
    let mut bytes = Vec::new();
    let mut pointers = Vec::new();
    try_reserve(&mut bytes, byte_count)?;
    try_reserve(&mut pointers, capacity)?;

    let mut inserted = false;
    for index in 0..source_count {
        let pointer = source_pointers[index];
        let pointer_name = environment_name(pointer);
        if existing == Some(index) {
            append_environment_variable(&mut bytes, &mut pointers, name, value);
            inserted = true;
        } else {
            if !inserted && matches!(missing_position, MissingVariablePosition::Sorted) && pointer_name > name {
                append_environment_variable(&mut bytes, &mut pointers, name, value);
                inserted = true;
            }
            append_environment_entry(&mut bytes, &mut pointers, environment_entry(pointer));
        }
    }
    if !inserted {
        append_environment_variable(&mut bytes, &mut pointers, name, value);
    }
    let base = bytes.as_ptr();
    for pointer in &mut pointers {
        *pointer = base
            .add(*pointer as usize)
            .cast();
    }
    pointers.push(ptr::null());
    Ok(PreparedEnvironmentVariant::Owned {
        _environment_bytes: bytes,
        pointers,
    })
}

fn append_environment_entry(bytes: &mut Vec<u8>, pointers: &mut Vec<*const c_char>, entry: &[u8]) {
    pointers.push(bytes.len() as *const c_char);
    bytes.extend_from_slice(entry);
}

fn append_environment_variable(
    bytes: &mut Vec<u8>,
    pointers: &mut Vec<*const c_char>,
    name: &[u8],
    value: &[u8],
) {
    pointers.push(bytes.len() as *const c_char);
    bytes.extend_from_slice(name);
    bytes.push(b'=');
    bytes.extend_from_slice(value);
    bytes.push(0);
}

unsafe fn environment_name<'a>(pointer: *const c_char) -> &'a [u8] {
    let entry = environment_entry(pointer);
    let bytes = &entry[..entry.len() - 1];
    let equals = bytes
        .iter()
        .position(|byte| *byte == b'=')
        .unwrap_or(bytes.len());
    &bytes[..equals]
}

unsafe fn environment_entry<'a>(pointer: *const c_char) -> &'a [u8] {
    CStr::from_ptr(pointer).to_bytes_with_nul()
}

#[derive(Clone, Copy)]
pub(crate) struct JobEnvironment<'a> {
    exec: ChildExec<'a>,
}

impl<'a> JobEnvironment<'a> {
    pub(crate) fn new(exec: ChildExec<'a>) -> Self {
        Self {
            exec,
        }
    }

    pub(crate) fn failed() -> Self {
        Self {
            exec: ChildExec::failed(),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct JobEnvironmentCandidates<'a> {
    pub(crate) preserve: JobEnvironment<'a>,
    pub(crate) requested: JobEnvironment<'a>,
    pub(crate) home: JobEnvironment<'a>,
    pub(crate) root: JobEnvironment<'a>,
}

// Raw views in this data borrow parent-side preparation owners kept alive
// through fork. The child must terminate with exec or _exit, never via Drop.
pub(crate) struct JobSpawnData<'a> {
    signal_state: ExecSignalState,
    parent_fd: i32,
    child_fd: i32,
    pty: bool,
    show_stderr: bool,
    cwd: ChildCString<'a>,
    home: ChildCString<'a>,
    environments: JobEnvironmentCandidates<'a>,
}

impl<'a> JobSpawnData<'a> {
    pub(crate) fn prepare(
        signal_state: ExecSignalState,
        socket_fds: [i32; 2],
        pty: bool,
        show_stderr: bool,
        cwd: ChildCString<'a>,
        home: ChildCString<'a>,
        environments: JobEnvironmentCandidates<'a>,
    ) -> Self {
        Self {
            signal_state,
            parent_fd: socket_fds[0],
            child_fd: socket_fds[1],
            pty,
            show_stderr,
            cwd,
            home,
            environments,
        }
    }
}

#[inline(never)]
pub(crate) unsafe fn job_child_exec(spawn: &JobSpawnData<'_>) -> ! {
    spawn
        .signal_state
        .reset_dispositions();
    spawn
        .signal_state
        .restore_mask();

    let mut environment = spawn
        .environments
        .preserve;
    let cwd = spawn
        .cwd
        .pointer();
    let home = spawn
        .home
        .pointer();
    if !cwd.is_null() {
        if chdir(cwd) == 0 {
            environment = spawn
                .environments
                .requested;
        } else if !home.is_null() {
            if spawn
                .home
                .prep_failed()
            {
                _exit(1);
            }
            if chdir(home) == 0 {
                environment = spawn
                    .environments
                    .home;
            } else if chdir(c"/".as_ptr()) == 0 {
                environment = spawn
                    .environments
                    .root;
            } else {
                _exit(1);
            }
        } else if chdir(c"/".as_ptr()) == 0 {
            environment = spawn
                .environments
                .root;
        } else {
            _exit(1);
        }
    }
    if !spawn.pty {
        let mut do_close = true;
        if dup2(spawn.child_fd, STDIN_FILENO) == -1 {
            _exit(1);
        }
        do_close = do_close && spawn.child_fd != STDIN_FILENO;
        if dup2(spawn.child_fd, STDOUT_FILENO) == -1 {
            _exit(1);
        }
        do_close = do_close && spawn.child_fd != STDOUT_FILENO;
        if spawn.show_stderr {
            if dup2(spawn.child_fd, STDERR_FILENO) == -1 {
                _exit(1);
            }
            do_close = do_close && spawn.child_fd != STDERR_FILENO;
        } else {
            let null_fd = open(_PATH_DEVNULL.as_ptr(), O_RDWR);
            if null_fd == -1 || dup2(null_fd, STDERR_FILENO) == -1 {
                _exit(1);
            }
            if null_fd != STDERR_FILENO {
                close(null_fd);
            }
        }
        if do_close {
            close(spawn.child_fd);
        }
        close(spawn.parent_fd);
    }
    closefrom(STDERR_FILENO + 1);

    environment
        .exec
        .exec_in_child();
    _exit(1);
}

pub(crate) struct PipePaneSpawnData<'a> {
    exec: ChildExec<'a>,
    signal_state: ExecSignalState,
    parent_pipe_fd: i32,
    child_pipe_fd: i32,
    pipe_to_stdin: bool,
    pipe_from_stdout: bool,
}

impl<'a> PipePaneSpawnData<'a> {
    pub(crate) fn prepare(
        exec: ChildExec<'a>,
        old_mask: sigset_t,
        pipe_fds: [i32; 2],
        pipe_to_stdin: bool,
        pipe_from_stdout: bool,
    ) -> Self {
        Self {
            exec,
            signal_state: ExecSignalState::prepare(old_mask),
            parent_pipe_fd: pipe_fds[0],
            child_pipe_fd: pipe_fds[1],
            pipe_to_stdin,
            pipe_from_stdout,
        }
    }

    pub(crate) fn signal_state(&self) -> ExecSignalState {
        self.signal_state
    }
}

// The prepared exec view borrows parent-owned storage kept alive through fork.
#[inline(never)]
pub(crate) unsafe fn pipe_pane_child_exec(spawn: &PipePaneSpawnData<'_>) -> ! {
    spawn
        .signal_state
        .reset_dispositions();
    spawn
        .signal_state
        .restore_mask();
    close(spawn.parent_pipe_fd);

    if setpgid(0, 0) == -1 {
        _exit(1);
    }

    let null_fd = open(_PATH_DEVNULL.as_ptr(), O_WRONLY);
    if spawn.pipe_to_stdin {
        if dup2(spawn.child_pipe_fd, STDIN_FILENO) == -1 {
            _exit(1);
        }
    } else if dup2(null_fd, STDIN_FILENO) == -1 {
        _exit(1);
    }
    if spawn.pipe_from_stdout {
        if dup2(spawn.child_pipe_fd, STDOUT_FILENO) == -1 {
            _exit(1);
        }
        if spawn.child_pipe_fd != STDOUT_FILENO {
            close(spawn.child_pipe_fd);
        }
    } else if dup2(null_fd, STDOUT_FILENO) == -1 {
        _exit(1);
    }
    if dup2(null_fd, STDERR_FILENO) == -1 {
        _exit(1);
    }
    closefrom(STDERR_FILENO + 1);

    spawn
        .exec
        .exec_in_child();
    _exit(1);
}
