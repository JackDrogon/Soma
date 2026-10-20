use super::{_exit, ExecSignalState};
use crate::process::ChildExec;
use nix::sys::signal::SigSet;
use nix::unistd::{Pid, setpgid};
use rustix::fs::{Mode, OFlags, open};
use rustix::stdio::{dup2_stderr, dup2_stdin, dup2_stdout};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd};

/// Pipe-pane child bootstrap inputs borrowing parent-owned pipe descriptors and exec tables.
/// Direction flags choose stdin/stdout wiring; unselected streams go to `/dev/null`.
/// All owners remain live through fork and must not be dropped in the child.
pub struct PipePaneSpawnData<'a> {
    exec: ChildExec<'a>,
    signal_state: ExecSignalState,
    parent_pipe: BorrowedFd<'a>,
    child_pipe: BorrowedFd<'a>,
    pipe_to_stdin: bool,
    pipe_from_stdout: bool,
}

impl<'a> PipePaneSpawnData<'a> {
    /// Borrows parent-owned sockets and exec storage that remain live in both fork branches.
    pub fn prepare(
        exec: ChildExec<'a>,
        old_mask: SigSet,
        pipes: [BorrowedFd<'a>; 2],
        pipe_to_stdin: bool,
        pipe_from_stdout: bool,
    ) -> Self {
        Self {
            exec,
            signal_state: ExecSignalState::prepare(old_mask),
            parent_pipe: pipes[0],
            child_pipe: pipes[1],
            pipe_to_stdin,
            pipe_from_stdout,
        }
    }
}

/// Runs the pipe-pane child from `fork` to `exec` (or `_exit`).
///
/// # Safety
/// Call only in the child `fork` just created, before anything else runs there.
/// The prepared exec view in `spawn` must borrow parent-owned storage kept alive
/// through the fork (the child reads its copy-on-write image and never drops it),
/// and the child must make only async-signal-safe calls: it does not allocate,
/// lock or unwind.
#[inline(never)]
#[allow(unsafe_code)]
pub unsafe fn pipe_pane_child_exec(spawn: &PipePaneSpawnData<'_>) -> ! {
    // SAFETY: preparation owners outlive fork in the parent and this child
    // only reads their COW copy. Descriptor setup uses async-signal-safe calls;
    // no allocation, locks or Drop run before exec or the unconditional _exit.
    spawn
        .signal_state
        .reset_dispositions();
    spawn
        .signal_state
        .restore_mask();
    // SAFETY: only the child's inherited descriptor copies are closed; the parent
    // retains ownership. No owners run Drop after close_from, and all setup is async-signal-safe.
    unsafe {
        rustix::io::close(
            spawn
                .parent_pipe
                .as_raw_fd(),
        );

        if setpgid(Pid::from_raw(0), Pid::from_raw(0)).is_err() {
            _exit(1);
        }

        let Ok(null_fd) = open(c"/dev/null", OFlags::WRONLY, Mode::empty()) else {
            _exit(1);
        };
        let child = spawn.child_pipe;
        let stdin = if spawn.pipe_to_stdin { child } else { null_fd.as_fd() };
        if dup2_stdin(stdin).is_err() {
            _exit(1);
        }
        let stdout = if spawn.pipe_from_stdout { child } else { null_fd.as_fd() };
        if dup2_stdout(stdout).is_err() {
            _exit(1);
        }
        if spawn.pipe_from_stdout && child.as_raw_fd() != 1 {
            rustix::io::close(child.as_raw_fd());
        }
        if dup2_stderr(&null_fd).is_err() {
            _exit(1);
        }
        // The inherited descriptor owners never run Drop after close_from.
        std::mem::forget(null_fd);
        crate::platform::close_from(3);
    }
    spawn
        .exec
        .exec_in_child();
    _exit(1);
}

#[cfg(test)]
pub(crate) mod tests {
    use std::ffi::{CStr, CString};
    use std::fs::Permissions;
    use std::io::{self, Read, Write};
    use std::os::fd::{AsFd, AsRawFd};
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixStream;
    use std::process::Command;
    use std::ptr;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Barrier};

    mod exec_conformance {
        use std::ffi::{CStr, CString, OsString};
        use std::os::unix::ffi::{OsStrExt, OsStringExt};
        use std::path::{Path, PathBuf};

        use crate::app::core::test_support::test_core;
        use crate::app::driver::{RoleDriver, run_role};
        use crate::kernel::environment::Environment;
        use crate::process::exec::{SearchErrorAction, classify_execvp_search_error};

        use super::{
            ALLOCATOR_FAILURE, ForkAllocatorTrapGuard, exit_code, initialize_job_globals, make_executable,
            run_prepared_exec, set_environment_entry,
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

        struct CandidateExec;

        struct CurrentJobHarness;

        impl CurrentJobHarness {
            fn new(core: &crate::app::core::CoreState) -> Self {
                initialize_job_globals(core);
                Self
            }
        }

        impl ExecConformanceSubject for CandidateExec {
            const KIND: ExecSubjectKind = ExecSubjectKind::Candidate;

            async fn run(
                _driver: &mut RoleDriver,
                arguments: &[CString],
                environment: &Environment,
                cwd: &CStr,
            ) -> (Vec<u8>, i32) {
                run_prepared_exec(arguments, Some(environment), Some(cwd))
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

        // Exercise the product exec preparation and child path directly: jobs now only launch shell commands.
        pub(super) fn run_candidate_exec_conformance() {
            let core = test_core();
            let _job_harness = CurrentJobHarness::new(&core);
            let evidence = run_role(|| async move {
                let mut driver = RoleDriver::start(core).expect("failed to start candidate job driver");
                let evidence = run_exec_conformance::<CandidateExec>(&mut driver).await;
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
                classify_execvp_search_error(&std::io::Error::from(rustix::io::Errno::ACCESS)),
                SearchErrorAction::ContinueAfterAccessDenied
            );
            for errno in [
                rustix::io::Errno::NOENT,
                rustix::io::Errno::STALE,
                rustix::io::Errno::NOTDIR,
                rustix::io::Errno::NODEV,
                rustix::io::Errno::TIMEDOUT,
            ] {
                assert_eq!(
                    classify_execvp_search_error(&std::io::Error::from(errno)),
                    SearchErrorAction::Continue
                );
            }
            assert_eq!(
                classify_execvp_search_error(&std::io::Error::from(rustix::io::Errno::IO)),
                SearchErrorAction::Return
            );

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

    use crate::app::core::test_support::test_core;
    use crate::app::driver::{RoleDriver, run_role};
    use crate::kernel::environment::Environment;
    use crate::kernel::geometry::Size;
    use crate::kernel::identity::JobId;
    use crate::process::{ChildExec, PreparedExec};
    use crate::process::{
        ExecSignalState, PipePaneSpawnData, PreparedArgv, PreparedEnvironment, ProcessEnvironment,
    };
    use crate::process::{
        JobCommand, JobDrive, JobFlags, JobNotifications, JobSpec, drive_job, finish_job_complete,
        job_check_died,
    };
    use nix::sys::signal::{SaFlags, SigAction, SigHandler, SigSet, Signal, kill};
    use nix::sys::wait::{WaitPidFlag, waitpid};
    use nix::unistd::Pid;
    use rustix::io::{FdFlags, dup, fcntl_getfd, fcntl_setfd};

    use crate::process::test_support::{
        ALLOCATOR_FAILURE, CHILD_DEADLINE, EXPECTED_RESET_SIGNALS, FORBID_CHILD_ALLOCATIONS,
        ForkAllocatorTrapGuard, ForkChildAction, OwnedChild, SignalMaskGuard,
        assert_parent_environment_unchanged, environment_entries, fork_test_child, last_errno,
        parent_environment_snapshot, private_child, set_environment_entry, signal_action,
    };
    const TEST_JOB_SIZE: Size = Size {
        width: 80,
        height: 24,
    };

    mod given_child_descriptors {
        use super::*;
        use rustix::fs::{Mode, OFlags, open};

        /// Given child-side null descriptors, when opened and duplicated, then access modes and inheritance survive.
        #[test]
        fn null_descriptors_keep_access_modes_and_no_cloexec() {
            // Given
            for flags in [OFlags::RDWR, OFlags::WRONLY] {
                // When
                let descriptor = open(c"/dev/null", flags, Mode::empty()).unwrap();
                let duplicate = dup(&descriptor).unwrap();

                // Then
                assert_eq!(fcntl_getfd(&descriptor).unwrap(), FdFlags::empty());
                assert_eq!(fcntl_getfd(&duplicate).unwrap(), FdFlags::empty());
                let mut file = std::fs::File::from(duplicate);
                file.write_all(b"discarded")
                    .unwrap();
                let read = file.read(&mut [0]);
                if flags == OFlags::RDWR {
                    assert_eq!(read.unwrap(), 0);
                } else {
                    assert_eq!(
                        read.unwrap_err()
                            .raw_os_error(),
                        Some(rustix::io::Errno::BADF.raw_os_error())
                    );
                }
            }
        }
    }

    const INHERITED_FD_MINIMUM: i32 = 200;
    struct SpawnedChild {
        child: OwnedChild,
        pipe: UnixStream,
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
    fn wp2d_exec_conformance_contracts_run_in_private_processes() {
        let status = private_child("wp2d-candidate");
        assert!(status.success(), "private exec conformance test failed: {status}");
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
        spawn_shell_with_setup_failure(command, pipe_to_stdin, pipe_from_stdout, false)
    }

    fn spawn_shell_with_setup_failure(
        command: &[u8],
        pipe_to_stdin: bool,
        pipe_from_stdout: bool,
        fail_open: bool,
    ) -> SpawnedChild {
        let command = CString::new(command).expect("test command contains NUL");
        let (parent_pipe, child_pipe) = UnixStream::pair().expect("failed to create test socketpair");
        parent_pipe
            .set_read_timeout(Some(CHILD_DEADLINE))
            .expect("failed to set read deadline");
        parent_pipe
            .set_write_timeout(Some(CHILD_DEADLINE))
            .expect("failed to set write deadline");
        let prepared_argv = PreparedArgv::from_words(&[c"sh", c"-c", command.as_c_str()]);
        let environment = ProcessEnvironment::capture();
        let environment_view = environment.child_view();
        let prepared_path = PreparedExec::prepare_path_for(c"/bin/sh", environment_view);
        let prepared_exec =
            PreparedExec::prepare(prepared_argv.child_view(), environment_view, &prepared_path, c"/bin/sh");

        let mut signal_mask = SignalMaskGuard::block_all();
        let spawn = PipePaneSpawnData::prepare(
            ChildExec::borrowed(&prepared_exec),
            signal_mask.previous(),
            [parent_pipe.as_fd(), child_pipe.as_fd()],
            pipe_to_stdin,
            pipe_from_stdout,
        );

        let child = fork_test_child(ForkChildAction::PipePane {
            spawn: &spawn,
            fail_open,
            cwd: None,
        });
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
        let original_flags = fcntl_getfd(&inherited).expect("failed to inspect inherited FD flags");
        fcntl_setfd(&inherited, original_flags & !FdFlags::CLOEXEC)
            .expect("failed to clear inherited FD CLOEXEC");
        let inheritable_flags = fcntl_getfd(&inherited).expect("failed to recheck inherited FD flags");
        assert!(!inheritable_flags.contains(FdFlags::CLOEXEC), "test FD remains CLOEXEC");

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
        let mut child = spawn_shell_with_setup_failure(b"exit 77", true, false, true);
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
        let result = waitpid(Pid::from_raw(pid), Some(WaitPidFlag::WNOHANG)).map_err(io::Error::from);
        assert!(result.is_err(), "OwnedChild left child {pid} waitable: {result:?}");
        assert_eq!(
            result
                .unwrap_err()
                .raw_os_error(),
            Some(rustix::io::Errno::CHILD.raw_os_error()),
            "waitpid({pid}) did not report ECHILD"
        );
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
        let expected_mask = parent_mask.previous();
        let blocked_mask = SigSet::thread_get_mask().expect("failed to inspect blocked signal mask");
        assert_ne!(
            blocked_mask, expected_mask,
            "signal-mask fixture did not distinguish inherited and restored states"
        );

        let signal_state = ExecSignalState::prepare(parent_mask.previous());
        let mut child = fork_test_child(ForkChildAction::SignalState {
            signal_state: &signal_state,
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

        let prepared = PreparedEnvironment::prepare(&environment);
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
        let pwd_variant = prepared.with_pwd(&pwd);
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
            .with_variable(b"SHELL", b"/bin/custom-shell");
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
        let visible_shell = PreparedEnvironment::prepare(&visible_shell_environment);
        let visible_base = visible_shell.child_view();
        let visible_late = visible_base.with_variable(b"SHELL", b"/bin/new");
        assert_eq!(
            environment_entries(visible_late.child_view()),
            [b"ALPHA=first".to_vec(), b"SHELL=/bin/new".to_vec(), b"ZED=last".to_vec(),]
        );

        let raw0 = CString::new(b"raw-\xff".as_slice()).unwrap();
        let raw1 = CString::new(b"second".as_slice()).unwrap();
        let words = [raw0.as_c_str(), raw1.as_c_str()];
        let prepared_argv = PreparedArgv::from_words(&words);
        let child_argv = prepared_argv.child_view();
        let pointers = child_argv.entries();
        assert_eq!(pointers[0], raw0.as_ptr());
        assert_eq!(raw0.to_bytes(), b"raw-\xff");
        assert_eq!(pointers[1], raw1.as_ptr());
        assert_eq!(raw1.to_bytes(), b"second");
        assert!(pointers[2].is_null());

        let selected = prepared.with_pwd(c"/selected");
        assert!(
            environment_entries(selected.child_view())
                .iter()
                .any(|entry| entry == b"PWD=/selected")
        );
        let unselected = prepared.with_pwd(c"/unused");
        assert!(
            environment_entries(unselected.child_view())
                .iter()
                .any(|entry| entry == b"PWD=/unused")
        );

        assert_parent_environment_unchanged(parent_environment);
    }

    fn initialize_job_globals(core: &crate::app::core::CoreState) {
        let globals = core
            .mux_borrow()
            .globals();
        *globals
            .global_environment()
            .borrow_mut() = Environment::default();
        core.set_socket_path(
            b"/tmp/wp3-job-test"
                .as_slice()
                .into(),
        );
        assert!(
            !core
                .client_borrow()
                .config()
                .is_finished()
        );
    }

    fn run_prepared_exec(
        arguments: &[CString],
        environment: Option<&Environment>,
        cwd: Option<&CStr>,
    ) -> (Vec<u8>, i32) {
        let words: Vec<_> = arguments
            .iter()
            .map(|argument| argument.as_c_str())
            .collect();
        let parent_environment = parent_environment_snapshot();
        let prepared_argv = PreparedArgv::from_words(&words);
        let environment = PreparedEnvironment::prepare(
            &environment
                .cloned()
                .unwrap_or_default(),
        );
        let selected_environment = match cwd {
            Some(cwd) => environment.with_pwd(cwd),
            None => crate::process::PreparedEnvironmentVariant::Borrowed(&environment),
        };
        let envp = selected_environment.child_view();
        let path = PreparedExec::prepare_path_for(words[0], envp);
        let exec = PreparedExec::prepare(prepared_argv.child_view(), envp, &path, c"/bin/sh");
        let (mut parent, child) = UnixStream::pair().expect("exec socketpair");
        parent
            .set_read_timeout(Some(CHILD_DEADLINE))
            .expect("exec read deadline");
        let mut mask = SignalMaskGuard::block_all();
        let spawn = PipePaneSpawnData::prepare(
            ChildExec::borrowed(&exec),
            mask.previous(),
            [parent.as_fd(), child.as_fd()],
            false,
            true,
        );
        let mut process = fork_test_child(ForkChildAction::PipePane {
            spawn: &spawn,
            fail_open: false,
            cwd,
        });
        drop(child);
        mask.restore();
        let mut output = Vec::new();
        parent
            .read_to_end(&mut output)
            .expect("exec output");
        let status = process.wait_exited();
        assert_parent_environment_unchanged(parent_environment);
        (output, status)
    }

    async fn run_command_job(
        core: &crate::app::core::CoreState,
        driver: &mut RoleDriver,
        command: &CStr,
        flags: JobFlags,
        input: Option<&[u8]>,
    ) -> (Vec<u8>, i32) {
        let job = driver
            .io_context()
            .run_job(
                core.server_borrow(),
                JobSpec {
                    flags,
                    size: TEST_JOB_SIZE,
                    ..JobSpec::new(JobCommand::Shell(command.to_bytes()))
                },
                JobNotifications::COMPLETE,
            )
            .expect("command job startup failed");
        if let Some(input) = input {
            let mut io = driver.io_context();
            io.process_io()
                .jobs_mut()
                .write(job, input)
                .expect("command job input was not accepted");
        }
        completed_job_output(core, driver, job).await
    }

    async fn completed_job_output(
        core: &crate::app::core::CoreState,
        driver: &mut RoleDriver,
        job: JobId,
    ) -> (Vec<u8>, i32) {
        use nix::sys::wait::{WaitPidFlag, WaitStatus, waitpid};

        let mut reaped = false;
        tokio::time::timeout(CHILD_DEADLINE, async {
            loop {
                if !reaped {
                    let status = match waitpid(None, Some(WaitPidFlag::WNOHANG)).expect("job child wait") {
                        WaitStatus::Exited(pid, code) => Some((pid, code << 8)),
                        WaitStatus::Signaled(pid, signal, _) => Some((pid, signal as i32)),
                        WaitStatus::StillAlive => None,
                        status => panic!("unexpected job child status: {status:?}"),
                    };
                    if let Some((pid, status)) = status {
                        job_check_died(
                            driver
                                .io_context()
                                .process_io()
                                .jobs_mut(),
                            pid.as_raw(),
                            status,
                        );
                        reaped = true;
                    }
                }
                dispatch_job_test_turn(core, driver);
                let mut io = driver.io_context();
                let io = io.process_io();
                let (jobs, resources) = io.jobs_and_resources();
                if let Some(step) = drive_job(jobs, resources, job) {
                    let JobDrive::Complete(delivery) = step else {
                        panic!("job released without completion")
                    };
                    let status = io
                        .jobs()
                        .status(job)
                        .expect("completed job status");
                    let output = io
                        .jobs_mut()
                        .take_output(job)
                        .expect("completed job output");
                    let (jobs, resources) = io.jobs_and_resources();
                    if let Some(released) = finish_job_complete(jobs, resources, delivery) {
                        crate::command::jobs::release(core.command_borrow(), released);
                    }
                    return (output, status);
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

    fn dispatch_job_test_turn(core: &crate::app::core::CoreState, driver: &mut RoleDriver) {
        driver
            .dispatch_signal_turn(|_, _| {})
            .expect("job test signal dispatch failed");
        driver
            .dispatch_io_turn()
            .expect("job test I/O dispatch failed");
        driver.dispatch_job_turn(|io, event| crate::command::jobs::event(core.command_borrow(), io, event));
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
            let (output, status) = run_prepared_exec(&arguments, None, None);
            assert_eq!(exit_code(status), Some(0));
            assert_eq!(output, b"raw-\xff");

            let root = std::path::Path::new(env!("SOMA_REPO_ROOT"))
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
            let (output, status) = run_prepared_exec(&args, Some(&empty_path), Some(&cwd));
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
                let (output, status) = run_prepared_exec(&args, Some(&relative_path), Some(&cwd));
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

    fn job_socket_stderr_contract() {
        {
            let core = test_core();
            initialize_job_globals(&core);
            let _allocator_trap = ForkAllocatorTrapGuard::enable();
            run_role(|| async move {
                let root = core.shared_state();
                let mut driver = RoleDriver::start(core).expect("failed to start command job driver");
                let (output, status) = run_command_job(
                    &root,
                    &mut driver,
                    c"printf stdout; printf stderr >&2",
                    JobFlags::SHOWSTDERR,
                    None,
                )
                .await;
                assert_eq!(exit_code(status), Some(0));
                assert_eq!(output, b"stdoutstderr");
                let (output, status) = run_command_job(
                    &root,
                    &mut driver,
                    c"printf stdout; printf hidden >&2",
                    JobFlags::empty(),
                    None,
                )
                .await;
                assert_eq!(exit_code(status), Some(0));
                assert_eq!(output, b"stdout");
                let (output, status) = run_command_job(
                    &root,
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
                let root = core.shared_state();
                let mut driver = RoleDriver::start(core).expect("failed to start PTY job driver");
                let job = driver
                    .io_context()
                    .run_job(
                        root.server_borrow(),
                        JobSpec {
                            flags: JobFlags::PTY,
                            size: TEST_JOB_SIZE,
                            ..JobSpec::new(JobCommand::Shell(b"printf pty-output"))
                        },
                        JobNotifications::COMPLETE,
                    )
                    .expect("PTY job startup failed");
                let (output, status) = completed_job_output(&root, &mut driver, job).await;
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
