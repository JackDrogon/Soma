pub(crate) mod exec;
pub mod job;
pub(crate) mod job_driver;
pub(crate) mod pane;
pub mod proc;
#[cfg(test)]
#[allow(unsafe_code)]
pub(crate) mod tests {
    pub(crate) mod allocation_stats {
        use std::sync::atomic::{AtomicU64, Ordering};

        pub(super) static ALLOCATIONS: AtomicU64 = AtomicU64::new(0);

        pub(crate) fn count() -> u64 {
            ALLOCATIONS.load(Ordering::Relaxed)
        }
    }

    use std::alloc::{GlobalAlloc, Layout, System};
    use std::ffi::{CStr, CString};
    use std::fs::Permissions;
    use std::io::{Read, Write};
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixStream;
    use std::process::Command;
    use std::ptr;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Barrier};
    use std::time::{Duration, Instant};

    mod exec_conformance {
        use std::ffi::{CStr, CString, OsString};
        use std::os::unix::ffi::{OsStrExt, OsStringExt};
        use std::path::{Path, PathBuf};

        use crate::app::core::test_core;
        use crate::app::driver::{RoleDriver, run_role};
        use crate::environment::Environment;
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

            async fn run(
                driver: &mut RoleDriver,
                arguments: &[CString],
                environment: &Environment,
                cwd: &CStr,
            ) -> (Vec<u8>, i32);
        }

        struct CandidateJob;

        struct CurrentJobHarness;

        impl CurrentJobHarness {
            fn new(core: &crate::app::core::CoreState) -> Self {
                initialize_job_globals(core);
                Self
            }
        }

        impl ExecConformanceSubject for CandidateJob {
            const KIND: ExecSubjectKind = ExecSubjectKind::Candidate;

            async fn run(
                driver: &mut RoleDriver,
                arguments: &[CString],
                environment: &Environment,
                cwd: &CStr,
            ) -> (Vec<u8>, i32) {
                run_raw_job(driver, arguments, Some(environment), Some(cwd)).await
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
                let root = PathBuf::from(
                    std::env::var_os("SOMA_EXEC_FIXTURE_ROOT").expect("missing private exec fixture root"),
                );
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
            let _job_harness = CurrentJobHarness::new(&core);
            let evidence = run_role(|| async move {
                let mut driver = RoleDriver::start(core).expect("failed to start candidate job driver");
                let evidence = run_exec_conformance::<CandidateJob>(&mut driver).await;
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

        async fn run_exec_conformance<S: ExecConformanceSubject>(
            driver: &mut RoleDriver,
        ) -> ConformanceEvidence {
            let fixture = ExecFixture::new();
            let cwd = ExecFixture::cstring(&fixture.cwd);
            let selected_path = fixture
                .selected_bin
                .as_os_str()
                .as_bytes();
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
                (b"selected-path", 0),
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
                (b"empty-path", 0),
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
                (b"unset-path", 0),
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
                (b"relative-path", 0),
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
                (b"eacces-continued", 0),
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
                (b"", 1),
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
                (b"enoexec:raw-argv-\xff", 0),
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
            let (_output, status) = S::run(driver, &arguments, &environment, &cwd).await;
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

        async fn assert_frozen_execvp_edges<S: ExecConformanceSubject>(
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
                (b"selected-path", 0),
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
                (b"selected-path", 0),
                "an overlong PATH entry must be skipped before a usable entry",
            )
            .await;
            assert_exec::<S>(
                driver,
                fixture,
                Some(b"/bin"),
                cwd,
                &[b""],
                (b"", 1),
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
                (b"", 1),
                "a filename over NAME_MAX must fail asynchronously",
            )
            .await;
        }

        async fn assert_exec<S: ExecConformanceSubject>(
            driver: &mut RoleDriver,
            fixture: &ExecFixture,
            path: Option<&[u8]>,
            cwd: &CString,
            arguments: &[&[u8]],
            expected: (&[u8], i32),
            contract: &str,
        ) {
            let environment = fixture.environment(path, &[(b"RAW_ENV", b"raw-env-\xfe")]);
            let arguments = arguments
                .iter()
                .map(|argument| CString::new(*argument).expect("fixture argv contains NUL"))
                .collect::<Vec<_>>();
            let (output, status) = S::run(driver, &arguments, &environment, cwd).await;
            let (expected_output, expected_exit) = expected;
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
    use crate::geometry::Size;
    use crate::platform::libc_bindings::{_exit, sigset_t};
    use crate::process::exec::{ChildExec, PreparedExec};
    use crate::process::job::{JobCallbacks, JobCommand, JobFlags, job_check_died, job_dispatch, job_run};
    use crate::process::preparation_faults::{
        clear_preparation_allocation_failure, fail_preparation_allocation_at, preparation_allocation_count,
    };
    use crate::process::{
        ChildEnvp, ExecSignalState, PipePaneSpawnData, PreparedArgv, PreparedEnvironment, ProcessEnvironment,
        pipe_pane_child_exec,
    };
    use crate::runtime::identity::JobId;
    use nix::errno::Errno;
    use nix::fcntl::{FcntlArg, FdFlag, fcntl};
    use nix::sys::signal::{SaFlags, SigAction, SigHandler, SigSet, SigmaskHow, Signal, kill, sigprocmask};
    use nix::sys::wait::{WaitPidFlag, WaitStatus, waitpid};
    use nix::unistd::{ForkResult, Pid, dup, fork, getpid};
    use std::cell::RefCell;
    use std::rc::Rc;

    const CHILD_TEST: &str = "process::tests::process_spawn_contract_child";
    pub(crate) const CHILD_DEADLINE: Duration = Duration::from_secs(2);
    pub(crate) const ALLOCATOR_FAILURE: i32 = 90;

    mod given_prepared_process_inputs {
        use super::*;

        #[test]
        fn raw_arguments_keep_their_borrowed_strings_and_terminal_null() {
            let first = CString::new(b"raw-\xff".as_slice()).unwrap();
            let second = c"second";
            let prepared = PreparedArgv::from_words(&[first.as_c_str(), second]).unwrap();
            let view = prepared.child_view();

            assert!(!view.prep_failed());
            assert_eq!(
                view.entries()
                    .unwrap(),
                &[first.as_ptr(), second.as_ptr(), ptr::null()]
            );
        }

        #[test]
        fn replacing_pwd_keeps_raw_environment_bytes_and_leaves_the_base_unchanged() {
            let mut environment = Environment::default();
            environment.set(b"PWD", b"old", false);
            environment.set(b"RAW", b"value-\xfe", false);
            let prepared = PreparedEnvironment::prepare(&environment).unwrap();
            let selected = prepared
                .with_pwd(c"/selected")
                .unwrap();
            let base_view = prepared.child_view();
            let selected_view = selected.child_view();
            let base_pointers = base_view
                .pointers
                .unwrap();
            let selected_pointers = selected_view
                .pointers
                .unwrap();

            assert_eq!(
                base_view
                    .bytes
                    .unwrap(),
                b"PWD=old\0RAW=value-\xfe\0"
            );
            assert_eq!(
                selected_view
                    .bytes
                    .unwrap(),
                b"PWD=/selected\0RAW=value-\xfe\0"
            );
            assert!(
                base_pointers
                    .last()
                    .unwrap()
                    .is_null()
            );
            assert!(
                selected_pointers
                    .last()
                    .unwrap()
                    .is_null()
            );
        }
    }
    // Command argv pointers are allocation 0, base environment bytes and pointers
    // are 1 and 2, then requested-cwd PWD backing and pointers are 3 and 4.
    const JOB_BASE_ENV_BYTES_ALLOCATION: usize = 1;
    const JOB_BASE_ENV_POINTER_ALLOCATION: usize = 2;
    const JOB_REQUESTED_PWD_BACKING_ALLOCATION: usize = 3;
    const JOB_REQUESTED_PWD_POINTER_ALLOCATION: usize = 4;
    const INHERITED_FD_MINIMUM: i32 = 200;
    const EXPECTED_RESET_SIGNALS: [Signal; 11] = [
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

    static FORBID_CHILD_ALLOCATIONS: AtomicBool = AtomicBool::new(false);
    static ALLOCATION_ALLOWED_PID: AtomicUsize = AtomicUsize::new(0);
    static JOB_COMPLETED: AtomicBool = AtomicBool::new(false);
    static JOB_COMPLETION_STATUS: AtomicUsize = AtomicUsize::new(0);
    static JOB_COMPLETION_OUTPUT_LENGTH: AtomicUsize = AtomicUsize::new(0);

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
            System.alloc(layout)
        }

        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            if child_allocations_are_forbidden() {
                _exit(ALLOCATOR_FAILURE);
            }
            allocation_stats::ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
            System.alloc_zeroed(layout)
        }

        unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
            if child_allocations_are_forbidden() {
                _exit(ALLOCATOR_FAILURE);
            }
            allocation_stats::ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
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

        fn wait_stopped(&mut self) {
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
                    WaitStatus::Signaled(_, signal, core_dumped) => {
                        (signal as i32) | (i32::from(core_dumped) << 7)
                    }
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
                match waitpid(pid, Some(WaitPidFlag::WNOHANG)) {
                    Ok(WaitStatus::Exited(..) | WaitStatus::Signaled(..)) | Err(Errno::ECHILD) => {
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
            let previous_allowed_pid =
                ALLOCATION_ALLOWED_PID.swap(std::process::id() as usize, Ordering::Relaxed);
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
            let mut previous = SigSet::empty();
            sigprocmask(SigmaskHow::SIG_BLOCK, Some(&SigSet::all()), Some(&mut previous))
                .expect("failed to block signals");
            Self {
                previous,
                active: true,
            }
        }

        pub(crate) fn previous(&self) -> sigset_t {
            signal_mask_bits(
                self.previous
                    .as_ref(),
            )
        }

        pub(crate) fn restore(&mut self) {
            if !self.active {
                return;
            }
            sigprocmask(SigmaskHow::SIG_SETMASK, Some(&self.previous), None)
                .expect("failed to restore signal mask");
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
        Errno::last_raw()
    }

    // The production child ABI still consumes the fixed Linux signal-mask mirror.
    fn signal_mask_bits(mask: &nix::libc::sigset_t) -> sigset_t {
        // SAFETY: both types are the same Linux x86_64 libc sigset_t layout.
        // Copy all bits, including real-time signals absent from nix::Signal.
        unsafe { std::mem::transmute(*mask) }
    }

    fn private_child(case: &str) -> std::process::ExitStatus {
        let executable = std::env::current_exe().expect("missing current unit-test executable");
        let working_directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("_ref/tmp");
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
        let allocation = std::hint::black_box(Box::new(0_u64));
        let pointer = std::hint::black_box(ptr::from_ref(allocation.as_ref()));
        assert!(!pointer.is_null(), "allocator control allocation failed");
        drop(std::hint::black_box(allocation));
    }

    fn allocator_alloc_forbidden_control() {
        FORBID_CHILD_ALLOCATIONS.store(true, Ordering::Relaxed);
        std::hint::black_box(Box::new(0_u64));
        std::process::exit(91);
    }

    fn allocator_dealloc_forbidden_control() {
        let allocation = std::hint::black_box(Box::new(0_u64));
        FORBID_CHILD_ALLOCATIONS.store(true, Ordering::Relaxed);
        drop(std::hint::black_box(allocation));
        std::process::exit(91);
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

        let prepared_argv = PreparedArgv::from_words(&[c"sh", c"-c", command.as_c_str()])
            .expect("failed to prepare pipe-pane argv");
        let environment = ProcessEnvironment::capture();
        let environment_view = environment.child_view();
        let prepared_path = PreparedExec::prepare_path_for(c"/bin/sh", environment_view)
            .expect("failed to prepare pipe-pane path");
        let prepared_exec =
            PreparedExec::prepare(prepared_argv.child_view(), environment_view, &prepared_path, c"/bin/sh")
                .expect("failed to prepare pipe-pane exec");

        let mut signal_mask = SignalMaskGuard::block_all();
        let spawn = PipePaneSpawnData::prepare(
            ChildExec::borrowed(&prepared_exec),
            signal_mask.previous(),
            [parent_fd, child_fd_override.unwrap_or(child_fd)],
            pipe_to_stdin,
            pipe_from_stdout,
        );

        let child = fork_test_child(ForkChildAction::PipePane(&spawn));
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
        // Keep low duplicates alive until dup supplies a uniquely owned high FD.
        // Unlike F_DUPFD, this safe API returns ownership without from_raw_fd.
        let mut low_descriptors = Vec::with_capacity(INHERITED_FD_MINIMUM as usize);
        let inherited = loop {
            let descriptor = dup(&source).expect("failed to duplicate inherited test FD");
            if descriptor.as_raw_fd() >= INHERITED_FD_MINIMUM {
                break descriptor;
            }
            low_descriptors.push(descriptor);
        };
        drop(low_descriptors);
        let inherited_fd = inherited.as_raw_fd();
        assert!(
            inherited_fd >= INHERITED_FD_MINIMUM,
            "failed to duplicate a unique high FD, result {inherited_fd}, errno {}",
            last_errno()
        );
        let original_flags = fcntl(&inherited, FcntlArg::F_GETFD).expect("failed to inspect inherited FD flags");
        assert_ne!(original_flags, -1, "failed to inspect inherited FD flags, errno {}", last_errno());
        let original_flags = FdFlag::from_bits_retain(original_flags);
        assert_eq!(
            fcntl(&inherited, FcntlArg::F_SETFD(original_flags & !FdFlag::FD_CLOEXEC))
                .expect("failed to clear inherited FD CLOEXEC"),
            0,
            "failed to clear inherited FD CLOEXEC, errno {}",
            last_errno()
        );
        let inheritable_flags =
            fcntl(&inherited, FcntlArg::F_GETFD).expect("failed to recheck inherited FD flags");
        assert_ne!(inheritable_flags, -1, "failed to recheck inherited FD flags, errno {}", last_errno());
        assert_eq!(inheritable_flags & FdFlag::FD_CLOEXEC.bits(), 0, "test FD remains CLOEXEC");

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
            std::fs::File::from(inherited)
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
        let result = waitpid(Pid::from_raw(pid), Some(WaitPidFlag::WNOHANG));
        assert!(result.is_err(), "OwnedChild left child {pid} waitable: {result:?}");
        assert_eq!(result, Err(Errno::ECHILD), "waitpid({pid}) did not report ECHILD");
    }

    fn signal_dispositions_and_mask_are_preserved() {
        let ignore_action = SigAction::new(SigHandler::SigIgn, SaFlags::SA_RESTART, SigSet::empty());
        for signal in EXPECTED_RESET_SIGNALS {
            signal_action(signal, Some(&ignore_action)).expect("failed to install ignored disposition");
        }
        for signal in [Signal::SIGTTIN, Signal::SIGTTOU] {
            signal_action(signal, Some(&ignore_action)).expect("failed to install preserved disposition");
        }

        let mut parent_mask = SignalMaskGuard::block_all();
        let expected_mask = parent_mask.previous;
        let blocked_mask = SigSet::thread_get_mask().expect("failed to inspect blocked signal mask");
        assert_ne!(
            blocked_mask, expected_mask,
            "signal-mask fixture did not distinguish inherited and restored states"
        );

        let spawn =
            PipePaneSpawnData::prepare(ChildExec::failed(), parent_mask.previous(), [-1, -1], false, false);
        let mut child = fork_test_child(ForkChildAction::SignalState {
            signal_state: &spawn.signal_state,
            expected_mask: &expected_mask,
        });

        let default_action = SigAction::new(SigHandler::SigDfl, SaFlags::SA_RESTART, SigSet::empty());
        signal_action(Signal::SIGCHLD, Some(&default_action)).expect("failed to restore SIGCHLD disposition");
        child.wait_stopped();
        kill(Pid::from_raw(child.pid()), Signal::SIGCONT).expect("failed to continue signal-test child");
        let status = child.wait_exited();

        parent_mask.restore();
        assert_eq!(exit_code(status), Some(0), "signal state status {status:#x}");
    }

    // nix cannot query a disposition without replacing it. Keep the libc query
    // together with installation so the fixture never fabricates a handler pointer.
    fn signal_action(signal: Signal, action: Option<&SigAction>) -> nix::Result<nix::libc::sigaction> {
        let action = action
            .copied()
            .map(nix::libc::sigaction::from);
        let default = SigAction::new(SigHandler::SigDfl, SaFlags::empty(), SigSet::empty());
        let mut previous = nix::libc::sigaction::from(default);
        // SAFETY: initialized action storage stays live; callers only install
        // SigIgn/SigDfl, never a Rust handler. Querying with null changes nothing.
        let result = unsafe {
            nix::libc::sigaction(
                signal as i32,
                action
                    .as_ref()
                    .map_or(ptr::null(), ptr::from_ref),
                &mut previous,
            )
        };
        Errno::result(result)?;
        Ok(previous)
    }

    fn inspect_exec_signal_state(expected_mask: &SigSet) -> i32 {
        for (signal_index, signal) in EXPECTED_RESET_SIGNALS
            .into_iter()
            .enumerate()
        {
            let failure_base = 10 + signal_index as i32 * 5;
            let Ok(action) = signal_action(signal, None) else {
                return failure_base;
            };
            if action.sa_sigaction != nix::libc::SIG_DFL {
                return failure_base + 1;
            }
            if action.sa_flags & SaFlags::SA_RESTART.bits() == 0 {
                return failure_base + 2;
            }
            if signal_mask_bits(&action.sa_mask).__val[0] != 0 {
                return failure_base + 3;
            }
        }

        for (signal, failure) in [(Signal::SIGTTIN, 70), (Signal::SIGTTOU, 71)] {
            let Ok(action) = signal_action(signal, None) else {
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

    enum ForkChildAction<'a> {
        PipePane(&'a PipePaneSpawnData<'a>),
        Exec(ChildExec<'a>),
        SignalState {
            signal_state: &'a ExecSignalState,
            expected_mask: &'a SigSet,
        },
    }

    // All three child paths share the same fork/exec safety and allocator contract.
    fn fork_test_child(action: ForkChildAction<'_>) -> OwnedChild {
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
                        ForkChildAction::PipePane(spawn) => pipe_pane_child_exec(spawn),
                        ForkChildAction::Exec(exec) => {
                            exec.exec_in_child();
                            _exit(1);
                        }
                        ForkChildAction::SignalState {
                            signal_state,
                            expected_mask,
                        } => {
                            signal_state.reset_dispositions();
                            signal_state.restore_mask();
                            let result = inspect_exec_signal_state(expected_mask);
                            if kill(getpid(), Signal::SIGSTOP).is_err() {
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

    fn environment_entries(view: ChildEnvp<'_>) -> Vec<Vec<u8>> {
        assert!(!view.prep_failed());
        // Check the actual OS table against its backing storage without dereferencing it.
        let pointers = view
            .pointers
            .expect("prepared environment pointer table");
        let bytes = view
            .bytes
            .expect("prepared environment backing storage");
        let mut entries = Vec::new();
        for (index, bytes) in bytes
            .split_inclusive(|byte| *byte == 0)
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

    fn job_preparation_contracts() {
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
            .with_pwd(&pwd)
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
        let visible_base = visible_shell.child_view();
        let visible_late = visible_base
            .with_variable(b"SHELL", b"/bin/new")
            .unwrap();
        assert_eq!(
            environment_entries(visible_late.child_view()),
            [b"ALPHA=first".to_vec(), b"SHELL=/bin/new".to_vec(), b"ZED=last".to_vec(),]
        );

        let raw0 = CString::new(b"raw-\xff".as_slice()).unwrap();
        let raw1 = CString::new(b"second".as_slice()).unwrap();
        let words = [raw0.as_c_str(), raw1.as_c_str()];
        fail_preparation_allocation_at(0);
        assert!(PreparedArgv::from_words(&words).is_err());
        clear_preparation_allocation_failure();
        let prepared_argv = PreparedArgv::from_words(&words).unwrap();
        let child_argv = prepared_argv.child_view();
        assert!(!child_argv.prep_failed());
        let pointers = child_argv
            .entries()
            .unwrap();
        assert_eq!(pointers[0], raw0.as_ptr());
        assert_eq!(raw0.to_bytes(), b"raw-\xff");
        assert_eq!(pointers[1], raw1.as_ptr());
        assert_eq!(raw1.to_bytes(), b"second");
        assert!(pointers[2].is_null());

        fail_preparation_allocation_at(0);
        assert!(
            prepared
                .with_pwd(c"/unused")
                .is_err()
        );
        let selected = prepared
            .with_pwd(c"/selected")
            .unwrap();
        assert!(
            environment_entries(selected.child_view())
                .iter()
                .any(|entry| entry == b"PWD=/selected")
        );
        clear_preparation_allocation_failure();

        let unselected = prepared
            .with_pwd(c"/unused")
            .unwrap();
        fail_preparation_allocation_at(0);
        assert!(
            prepared
                .with_pwd(c"/selected")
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

    fn initialize_job_globals(core: &crate::app::core::CoreState) {
        *core
            .global_environment()
            .borrow_mut() = Environment::default();
        core.set_socket_path(
            b"/tmp/wp3-job-test"
                .as_slice()
                .into(),
        );
        core.with_config_state(|state| state.set_finished(false));
    }

    type CapturedJobOutput = Rc<RefCell<Option<(Vec<u8>, i32)>>>;

    /// Observes completion through the callbacks used by real job consumers.
    fn job_output_capture() -> (JobCallbacks, CapturedJobOutput) {
        let captured = Rc::new(RefCell::new(None));
        let completed = Rc::clone(&captured);
        let callbacks = JobCallbacks {
            complete: Some(Box::new(move |job, io| {
                let status = io
                    .jobs
                    .status(job)
                    .expect("completed job status");
                let output = io
                    .jobs
                    .take_output(job)
                    .expect("completed job output");
                *completed.borrow_mut() = Some((output, status));
            })),
            ..Default::default()
        };
        (callbacks, captured)
    }

    async fn run_raw_job(
        driver: &mut RoleDriver,
        arguments: &[CString],
        environment: Option<&Environment>,
        cwd: Option<&CStr>,
    ) -> (Vec<u8>, i32) {
        let argv: Vec<bstr::BString> = arguments
            .iter()
            .map(|argument| bstr::BString::from(argument.to_bytes()))
            .collect();
        let parent_environment = parent_environment_snapshot();
        let (callbacks, captured) = job_output_capture();
        let job = job_run(
            &mut driver.io_context(),
            JobCommand::Argv(&argv),
            environment,
            None,
            cwd.map(CStr::to_bytes),
            callbacks,
            JobFlags::empty(),
            Size {
                width: 80,
                height: 24,
            },
        )
        .expect("raw job startup failed");
        let result = completed_job_output(driver, job, captured).await;
        assert_parent_environment_unchanged(parent_environment);
        result
    }

    async fn run_command_job(
        driver: &mut RoleDriver,
        command: &CStr,
        flags: JobFlags,
        input: Option<&[u8]>,
    ) -> (Vec<u8>, i32) {
        let (callbacks, captured) = job_output_capture();
        let job = job_run(
            &mut driver.io_context(),
            JobCommand::Shell(command.to_bytes()),
            None,
            None,
            None,
            callbacks,
            flags,
            Size {
                width: 80,
                height: 24,
            },
        )
        .expect("command job startup failed");
        if let Some(input) = input {
            driver
                .io_context()
                .jobs
                .write(job, input)
                .expect("command job input was not accepted");
        }
        completed_job_output(driver, job, captured).await
    }

    async fn completed_job_output(
        driver: &mut RoleDriver,
        job: JobId,
        captured: CapturedJobOutput,
    ) -> (Vec<u8>, i32) {
        use nix::sys::wait::{WaitPidFlag, WaitStatus, waitpid};

        let pid = driver
            .io_context()
            .jobs
            .process_id(job)
            .expect("job child pid");
        let mut reaped = false;
        tokio::time::timeout(CHILD_DEADLINE, async {
            loop {
                if !reaped {
                    let status = match waitpid(pid, Some(WaitPidFlag::WNOHANG)).expect("job child wait") {
                        WaitStatus::Exited(_, code) => Some(code << 8),
                        WaitStatus::Signaled(_, signal, _) => Some(signal as i32),
                        WaitStatus::StillAlive => None,
                        status => panic!("unexpected job child status: {status:?}"),
                    };
                    if let Some(status) = status {
                        job_check_died(&mut driver.io_context(), pid.as_raw(), status);
                        reaped = true;
                    }
                }
                dispatch_job_test_turn(driver);
                if let Some(output) = captured
                    .borrow_mut()
                    .take()
                {
                    return output;
                }
                driver
                    .wait_for_progress()
                    .await
                    .expect("job completion made no progress");
            }
        })
        .await
        .expect("job completion timed out")
    }

    fn dispatch_job_test_turn(driver: &mut RoleDriver) {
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
        let core = test_core();
        initialize_job_globals(&core);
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
            let (output, status) = run_raw_job(&mut driver, &arguments, None, None).await;
            assert_eq!(exit_code(status), Some(0));
            assert_eq!(output, b"raw-\xff");

            let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("_ref/tmp")
                .join(format!("wp3-job-path-{}", std::process::id()));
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
            let (output, status) = run_raw_job(&mut driver, &args, Some(&empty_path), Some(&cwd)).await;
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
                let (output, status) = run_raw_job(&mut driver, &args, Some(&relative_path), Some(&cwd)).await;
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

    fn start_preparation_failure_job(
        io: &mut crate::app::driver::IoContext<'_>,
        cwd: &CStr,
        allocation: usize,
    ) -> (Option<JobId>, CapturedJobOutput) {
        let (callbacks, captured) = job_output_capture();
        fail_preparation_allocation_at(allocation);
        let _allocator_trap = ForkAllocatorTrapGuard::enable();
        let job = job_run(
            io,
            JobCommand::Shell(b"printf unselected-candidate-ok"),
            None,
            None,
            Some(cwd.to_bytes()),
            callbacks,
            JobFlags::empty(),
            Size {
                width: 80,
                height: 24,
            },
        );
        clear_preparation_allocation_failure();
        (job, captured)
    }

    fn job_unselected_environment_oom_is_ignored(allocation: usize) {
        let core = test_core();
        initialize_job_globals(&core);
        let (output, status) = run_role(|| async move {
            let mut driver = RoleDriver::start(core).expect("failed to start OOM job driver");
            let (job, captured) = start_preparation_failure_job(
                &mut driver.io_context(),
                c"/definitely-missing-wp3-job-cwd",
                allocation,
            );
            let job = job.expect("parent reported an unselected prep failure");
            let result = completed_job_output(&mut driver, job, captured).await;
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
        let core = test_core();
        initialize_job_globals(&core);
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
                JobCommand::Shell(b"printf selected-command-ran"),
                None,
                None,
                Some(b"/"),
                JobCallbacks {
                    complete: Some(Box::new(record_job_completion)),
                    ..JobCallbacks::default()
                },
                JobFlags::empty(),
                Size {
                    width: 80,
                    height: 24,
                },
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

    fn job_selected_argv_oom_is_asynchronous() {
        {
            let core = test_core();
            initialize_job_globals(&core);
            let argv = [bstr::BString::from("/bin/true")];
            let parent_environment = parent_environment_snapshot();
            let (output, status) = run_role(|| async move {
                let mut driver = RoleDriver::start(core).expect("failed to start argv OOM driver");
                fail_preparation_allocation_at(0);
                let _allocator_trap = ForkAllocatorTrapGuard::enable();
                let (callbacks, captured) = job_output_capture();
                let job = job_run(
                    &mut driver.io_context(),
                    JobCommand::Argv(&argv),
                    None,
                    None,
                    None,
                    callbacks,
                    JobFlags::empty(),
                    Size {
                        width: 80,
                        height: 24,
                    },
                );
                clear_preparation_allocation_failure();
                let job = job.expect("argv pointer preparation OOM became a synchronous startup error");
                let result = completed_job_output(&mut driver, job, captured).await;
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
        let mut environment = Environment::default();
        set_environment_entry(&mut environment, b"PATH", Some(b"/bin"), false);
        let prepared_environment = PreparedEnvironment::prepare(&environment).unwrap();
        let argument = CString::new("/bin/true").unwrap();
        let prepared_argv = PreparedArgv::from_words(&[argument.as_c_str()]).unwrap();
        let argv = prepared_argv.child_view();
        let envp = prepared_environment.child_view();
        let shell = c"/bin/sh";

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

    fn run_child_exec(exec: ChildExec<'_>) -> i32 {
        let _allocator_trap = ForkAllocatorTrapGuard::enable();
        fork_test_child(ForkChildAction::Exec(exec)).wait_exited()
    }

    fn job_socket_stderr_contract() {
        {
            let core = test_core();
            initialize_job_globals(&core);
            let _allocator_trap = ForkAllocatorTrapGuard::enable();
            run_role(|| async move {
                let mut driver = RoleDriver::start(core).expect("failed to start command job driver");
                let (output, status) = run_command_job(
                    &mut driver,
                    c"printf stdout; printf stderr >&2",
                    JobFlags::SHOWSTDERR,
                    None,
                )
                .await;
                assert_eq!(exit_code(status), Some(0));
                assert_eq!(output, b"stdoutstderr");
                let (output, status) =
                    run_command_job(&mut driver, c"printf stdout; printf hidden >&2", JobFlags::empty(), None)
                        .await;
                assert_eq!(exit_code(status), Some(0));
                assert_eq!(output, b"stdout");
                let (output, status) = run_command_job(
                    &mut driver,
                    c"IFS= read -r line; printf 'reply:%s' \"$line\"",
                    JobFlags::empty(),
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
        {
            let core = test_core();
            initialize_job_globals(&core);
            let _allocator_trap = ForkAllocatorTrapGuard::enable();
            run_role(|| async move {
                let mut driver = RoleDriver::start(core).expect("failed to start PTY job driver");
                let (callbacks, captured) = job_output_capture();
                let job = job_run(
                    &mut driver.io_context(),
                    JobCommand::Shell(b"printf pty-output"),
                    None,
                    None,
                    None,
                    callbacks,
                    JobFlags::PTY,
                    Size {
                        width: 80,
                        height: 24,
                    },
                )
                .expect("PTY job startup failed");
                let (output, status) = completed_job_output(&mut driver, job, captured).await;
                assert_eq!(exit_code(status), Some(0));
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
        assert!(nix::libc::SIG_DFL == 0);
        assert!(Signal::SIGUSR1 as i32 != Signal::SIGUSR2 as i32);
    };
}

use core::ffi::c_char;
use std::ffi::CStr;
use std::os::unix::ffi::OsStringExt;
use std::ptr;

use nix::sys::signal::{SaFlags, SigAction, SigHandler, SigSet, SigmaskHow};

use crate::app::tmux::shell_argv0_name;
use crate::environment::{Environment, EnvironmentEntryView};
use crate::platform::libc_bindings::{
    _PATH_DEVNULL, _exit, O_RDWR, O_WRONLY, STDERR_FILENO, STDIN_FILENO, STDOUT_FILENO, chdir, close, closefrom,
    dup2, open, setpgid, sigset_t,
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
    old_mask: SigSet,
    default_action: SigAction,
}

impl ExecSignalState {
    #[allow(unsafe_code)]
    pub(crate) fn prepare(old_mask: sigset_t) -> Self {
        // SAFETY: the initialized mask uses the fixed Linux libc ABI mirror.
        // Conversion only copies its bits, with no allocation, locks or handler.
        let old_mask = unsafe {
            SigSet::from_sigset_t_unchecked(std::mem::transmute::<sigset_t, nix::libc::sigset_t>(old_mask))
        };
        Self::with_mask(old_mask)
    }

    /// Blocks signals in the spawning thread; both fork branches restore the
    /// saved mask explicitly, so the child never runs a restoring destructor.
    pub(crate) fn block_all() -> Self {
        let mut old_mask = SigSet::empty();
        let _ = nix::sys::signal::sigprocmask(SigmaskHow::SIG_BLOCK, Some(&SigSet::all()), Some(&mut old_mask));
        Self::with_mask(old_mask)
    }

    fn with_mask(old_mask: SigSet) -> Self {
        Self {
            old_mask,
            default_action: SigAction::new(SigHandler::SigDfl, SaFlags::SA_RESTART, SigSet::empty()),
        }
    }

    pub(crate) fn reset_dispositions(&self) {
        reset_signal_dispositions(PROC_SIGNAL_DEFAULTS_BEFORE_BACKEND, &self.default_action);
        reset_signal_dispositions(PROC_SIGNAL_DEFAULTS_AFTER_BACKEND, &self.default_action);
    }

    pub(crate) fn restore_mask(&self) {
        let _ = nix::sys::signal::sigprocmask(SigmaskHow::SIG_SETMASK, Some(&self.old_mask), None);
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
    #[allow(unsafe_code)]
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
        let value = CStr::from_bytes_with_nul(&self.bytes).expect("prepared shell basename contains NUL");
        ChildCString::borrowed(Some(value))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ChildArgv<'a> {
    pointers: Option<&'a [*const c_char]>,
    program: Option<&'a CStr>,
    prep_failed: bool,
}

impl<'a> ChildArgv<'a> {
    pub(crate) fn failed() -> Self {
        Self {
            pointers: None,
            program: None,
            prep_failed: true,
        }
    }

    pub(crate) fn pointers(self) -> *const *const c_char {
        self.pointers
            .map_or(ptr::null(), <[*const c_char]>::as_ptr)
    }

    pub(crate) fn entries(self) -> Option<&'a [*const c_char]> {
        self.pointers
    }

    pub(crate) fn prep_failed(self) -> bool {
        self.prep_failed
    }
}

pub(crate) struct PreparedArgv<'a> {
    pointers: Vec<*const c_char>,
    program: Option<&'a CStr>,
}

impl<'a> PreparedArgv<'a> {
    /// # Safety
    /// `argv` has `argc` initialized entries; its non-null strings are valid,
    /// immutable C strings for `'a`, including through fork and child exec.
    #[allow(unsafe_code)]
    pub(crate) unsafe fn prepare(argc: i32, argv: *mut *mut c_char) -> Result<Self, PreparationError> {
        let count = usize::try_from(argc).map_err(|_| PreparationError)?;
        if count == 0 {
            return Self::prepare_strings(std::iter::empty());
        }
        let pointers = std::slice::from_raw_parts(argv, count);
        Self::prepare_strings(
            pointers
                .iter()
                .map(|&pointer| {
                    if pointer.is_null() {
                        None
                    } else {
                        Some(CStr::from_ptr(pointer))
                    }
                }),
        )
    }

    pub(crate) fn from_words(words: &[&'a CStr]) -> Result<Self, PreparationError> {
        Self::prepare_strings(
            words
                .iter()
                .copied()
                .map(Some),
        )
    }

    fn prepare_strings(
        mut strings: impl ExactSizeIterator<Item = Option<&'a CStr>>,
    ) -> Result<Self, PreparationError> {
        let count = strings.len();
        let mut pointers = Vec::new();
        try_reserve(&mut pointers, count + 1)?;
        let program = strings
            .next()
            .flatten();
        if count != 0 {
            pointers.push(program.map_or(ptr::null(), CStr::as_ptr));
        }
        pointers.extend(strings.map(|string| string.map_or(ptr::null(), CStr::as_ptr)));
        pointers.push(ptr::null());
        Ok(Self {
            pointers,
            program,
        })
    }

    pub(crate) fn child_view(&self) -> ChildArgv<'_> {
        ChildArgv {
            pointers: Some(&self.pointers),
            program: self.program,
            prep_failed: false,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ChildEnvp<'a> {
    pointers: Option<&'a [*const c_char]>,
    bytes: Option<&'a [u8]>,
    prep_failed: bool,
}

/// A stable NUL-terminated envp snapshot prepared before fork.
pub(crate) struct ProcessEnvironment {
    bytes: Vec<u8>,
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
            bytes,
            pointers,
        }
    }

    /// Borrows the snapshot for an exec attempt.
    pub(crate) fn child_view(&self) -> ChildEnvp<'_> {
        ChildEnvp::borrowed(&self.bytes, &self.pointers)
    }
}

impl<'a> ChildEnvp<'a> {
    pub(crate) fn failed() -> Self {
        Self {
            pointers: None,
            bytes: None,
            prep_failed: true,
        }
    }

    fn borrowed(bytes: &'a [u8], pointers: &'a [*const c_char]) -> Self {
        Self {
            pointers: Some(pointers),
            bytes: Some(bytes),
            prep_failed: false,
        }
    }

    pub(crate) fn pointers(self) -> *const *const c_char {
        self.pointers
            .map_or(ptr::null(), <[*const c_char]>::as_ptr)
    }

    fn entries(self) -> Option<impl Iterator<Item = &'a [u8]> + Clone> {
        Some(
            self.bytes?
                .split_inclusive(|byte| *byte == 0),
        )
    }

    pub(crate) fn prep_failed(self) -> bool {
        self.prep_failed
    }

    pub(crate) fn with_variable(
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
        bytes: Vec<u8>,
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
                pointers.push(
                    bytes[offset..]
                        .as_ptr()
                        .cast(),
                );
            }
        }

        // The complete byte count was reserved before any pointer was taken;
        // later entries cannot relocate this exec table's backing allocation.
        pointers.push(ptr::null());
        Ok(Self {
            bytes,
            pointers,
        })
    }

    pub(crate) fn child_view(&self) -> ChildEnvp<'_> {
        ChildEnvp::borrowed(&self.bytes, &self.pointers)
    }

    #[allow(unsafe_code)]
    pub(crate) unsafe fn variant(
        &self,
        pwd: PwdMode,
    ) -> Result<PreparedEnvironmentVariant<'_>, PreparationError> {
        match pwd {
            PwdMode::Preserve => Ok(PreparedEnvironmentVariant::Borrowed(self)),
            PwdMode::Set(value) => self.with_pwd(CStr::from_ptr(value)),
        }
    }

    pub(crate) fn with_pwd(&self, value: &CStr) -> Result<PreparedEnvironmentVariant<'_>, PreparationError> {
        prepare_environment_variant(self.child_view(), b"PWD", value.to_bytes(), MissingVariablePosition::Sorted)
    }
}

impl PreparedEnvironmentVariant<'_> {
    pub(crate) fn child_view(&self) -> ChildEnvp<'_> {
        let (bytes, pointers) = match self {
            PreparedEnvironmentVariant::Borrowed(environment) => (&environment.bytes, &environment.pointers),
            PreparedEnvironmentVariant::Owned {
                bytes,
                pointers,
            } => (bytes, pointers),
        };
        ChildEnvp::borrowed(bytes, pointers)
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

fn prepare_environment_variant(
    source: ChildEnvp<'_>,
    name: &[u8],
    value: &[u8],
    missing_position: MissingVariablePosition,
) -> Result<PreparedEnvironmentVariant<'static>, PreparationError> {
    if source.prep_failed() {
        return Err(PreparationError);
    }
    let source_entries = source
        .entries()
        .ok_or(PreparationError)?;
    let source_count = source_entries
        .clone()
        .count();
    let existing = source_entries
        .clone()
        .position(|entry| environment_name(entry) == name);
    // Keep the exported C-string prefix, including for raw late SHELL values.
    let value = crate::platform::bytes::c_string_bytes(value);
    let replacement_length = name.len() + 1 + value.len() + 1;
    let source_bytes = source_entries
        .clone()
        .map(<[u8]>::len)
        .sum::<usize>();
    let replaced_length = match existing {
        Some(index) => source_entries
            .clone()
            .nth(index)
            .expect("indexed environment entry disappeared")
            .len(),
        None => 0,
    };
    let byte_count = source_bytes - replaced_length + replacement_length;
    let capacity = source_count + usize::from(existing.is_none()) + 1;
    let mut bytes = Vec::new();
    let mut pointers = Vec::new();
    try_reserve(&mut bytes, byte_count)?;
    try_reserve(&mut pointers, capacity)?;

    let mut inserted = false;
    for (index, entry) in source_entries.enumerate() {
        let pointer_name = environment_name(entry);
        if existing == Some(index) {
            append_environment_variable(&mut bytes, &mut pointers, name, value);
            inserted = true;
        } else {
            if !inserted && matches!(missing_position, MissingVariablePosition::Sorted) && pointer_name > name {
                append_environment_variable(&mut bytes, &mut pointers, name, value);
                inserted = true;
            }
            append_environment_entry(&mut bytes, &mut pointers, entry);
        }
    }
    if !inserted {
        append_environment_variable(&mut bytes, &mut pointers, name, value);
    }
    pointers.push(ptr::null());
    Ok(PreparedEnvironmentVariant::Owned {
        bytes,
        pointers,
    })
}

fn append_environment_entry(bytes: &mut Vec<u8>, pointers: &mut Vec<*const c_char>, entry: &[u8]) {
    let offset = bytes.len();
    bytes.extend_from_slice(entry);
    pointers.push(
        bytes[offset..]
            .as_ptr()
            .cast(),
    );
}

fn append_environment_variable(
    bytes: &mut Vec<u8>,
    pointers: &mut Vec<*const c_char>,
    name: &[u8],
    value: &[u8],
) {
    let offset = bytes.len();
    bytes.extend_from_slice(name);
    bytes.push(b'=');
    bytes.extend_from_slice(value);
    bytes.push(0);
    pointers.push(
        bytes[offset..]
            .as_ptr()
            .cast(),
    );
}

fn environment_name(entry: &[u8]) -> &[u8] {
    let bytes = &entry[..entry.len() - 1];
    let equals = bytes
        .iter()
        .position(|byte| *byte == b'=')
        .unwrap_or(bytes.len());
    &bytes[..equals]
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
#[allow(unsafe_code)]
pub(crate) unsafe fn job_child_exec(spawn: &JobSpawnData<'_>) -> ! {
    // SAFETY: all borrowed strings, tables and masks were prepared in the
    // parent and stay immutable in this child's COW image. Only POSIX child
    // setup calls run here, with no allocation, locks or Rust destructors;
    // descriptor copies are closed only after dup2 and failure always _exits.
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
}

// The prepared exec view borrows parent-owned storage kept alive through fork.
#[inline(never)]
#[allow(unsafe_code)]
pub(crate) unsafe fn pipe_pane_child_exec(spawn: &PipePaneSpawnData<'_>) -> ! {
    // SAFETY: preparation owners outlive fork in the parent and this child
    // only reads their COW copy. Descriptor setup uses async-signal-safe calls;
    // no allocation, locks or Drop run before exec or the unconditional _exit.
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
