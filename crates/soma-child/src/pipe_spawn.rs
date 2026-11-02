use std::os::fd::{AsFd, AsRawFd, BorrowedFd};
use std::{io as std_io, mem};

use nix::sys::signal::SigSet;
use nix::unistd::{ForkResult, fork};
use rustix::fs::{Mode, OFlags, open};
use rustix::stdio::{dup2_stderr, dup2_stdin, dup2_stdout};
use rustix::{io, process};
use soma_platform::close_from;

use super::exec::_exit;
use super::exec_signal_state::ExecSignalState;
use crate::prepared_exec::ChildExec;

/// Pipe-pane child bootstrap inputs borrowing parent-owned pipe descriptors and exec tables.
/// Direction flags choose stdin/stdout wiring; unselected streams go to `/dev/null`.
/// All owners remain live through fork and must not be dropped in the child.
pub struct PipeSpawnData<'a> {
    exec: ChildExec<'a>,
    signal_state: ExecSignalState,
    parent_pipe: BorrowedFd<'a>,
    child_pipe: BorrowedFd<'a>,
    pipe_to_stdin: bool,
    pipe_from_stdout: bool,
}

impl<'a> PipeSpawnData<'a> {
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

/// Forks the pipe child, which wires its streams and execs `spawn`; returns the child's pid.
/// The caller blocks signals across this call and keeps every view in `spawn` alive until it returns.
///
/// # Errors
/// `fork()` failure; exec failure is asynchronous and the child exits 1.
#[allow(unsafe_code, reason = "audited OS boundary; the unsafe block carries `// SAFETY:`")]
pub fn fork_pipe(spawn: &PipeSpawnData<'_>) -> std_io::Result<u32> {
    // SAFETY: every child input is prepared and signals are blocked. Only the parent resumes Rust;
    // the child enters the allocation-free trampoline, which execs or `_exit`s without Drop.
    match unsafe { fork() }.map_err(std_io::Error::from)? {
        // SAFETY: this is the child `fork` just created, reading its copy of the prepared storage.
        ForkResult::Child => unsafe { pipe_child_exec(spawn) },
        ForkResult::Parent {
            child,
        } => Ok(child
            .as_raw()
            .unsigned_abs()),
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
#[allow(unsafe_code, reason = "audited OS boundary; every unsafe block carries `// SAFETY:`")]
#[allow(
    clippy::multiple_unsafe_ops_per_block,
    reason = "fork and exec sequences share one async-signal-safety argument per block"
)]
pub(crate) unsafe fn pipe_child_exec(spawn: &PipeSpawnData<'_>) -> ! {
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
        io::close(
            spawn
                .parent_pipe
                .as_raw_fd(),
        );

        if process::setpgid(None, None).is_err() {
            _exit(1);
        }

        let Ok(null_fd) = open("/dev/null", OFlags::WRONLY, Mode::empty()) else {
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
            io::close(child.as_raw_fd());
        }
        if dup2_stderr(&null_fd).is_err() {
            _exit(1);
        }
        // The inherited descriptor owners never run Drop after close_from.
        mem::forget(null_fd);
        close_from::close_from(3);
    }
    spawn
        .exec
        .exec_in_child();
    _exit(1);
}

#[cfg(test)]
pub(crate) mod tests {
    use std::fs::Permissions;
    use std::io::{self, Read, Write};
    use std::net::Shutdown;
    use std::os::fd::{AsFd, AsRawFd};
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixStream;
    use std::process::Command;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Barrier};
    use std::{fs, hint, panic, path, process, ptr, thread};

    use nix::libc;
    use rustix::{io as rustix_io, process as rustix_process};
    use soma_test_harness::{allocator, child_test};

    use crate::prepared_environment::PreparedEnvironmentVariant;

    mod exec_conformance {
        use std::ffi::OsString;
        use std::os::unix::ffi::{OsStrExt, OsStringExt};
        use std::os::unix::fs as unix_fs;
        use std::path::{Path, PathBuf};
        use std::{env, fs, io};

        use rustix::io as rustix_io;
        use soma_environ::environment::Environment;
        use soma_test_harness::local_runtime::run_local;

        use super::{
            ALLOCATOR_FAILURE, ForkAllocatorTrapGuard, exit_code, make_executable, run_prepared_exec,
            set_environment_entry,
        };
        use crate::exec::{SearchErrorAction, classify_execvp_search_error};

        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        enum ExecSubjectKind {
            Candidate,
        }

        trait ExecConformanceSubject {
            const KIND: ExecSubjectKind;

            async fn run(arguments: &[&[u8]], environment: &Environment, cwd: &[u8]) -> (Vec<u8>, i32);
        }

        struct CandidateExec;

        impl ExecConformanceSubject for CandidateExec {
            const KIND: ExecSubjectKind = ExecSubjectKind::Candidate;

            async fn run(arguments: &[&[u8]], environment: &Environment, cwd: &[u8]) -> (Vec<u8>, i32) {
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
                    env::var_os("SOMA_EXEC_FIXTURE_ROOT").expect("missing private exec fixture root"),
                );
                let cwd = root.join("cwd");
                let caller_bin = root.join("caller-bin");
                let selected_bin = root.join("selected-bin");
                let denied_bin = root.join("denied-bin");
                fs::create_dir(&root).expect("failed to create WP2d fixture root");
                for directory in [&cwd, &caller_bin, &selected_bin, &denied_bin] {
                    fs::create_dir(directory).expect("failed to create WP2d fixture directory");
                }
                fs::create_dir(cwd.join("relative-bin"))
                    .expect("failed to create relative PATH fixture directory");
                Self {
                    root,
                    cwd,
                    caller_bin,
                    selected_bin,
                    denied_bin,
                }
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
                fs::remove_dir_all(&self.root).expect("failed to remove WP2d fixture root");
            }
        }

        struct ConformanceEvidence {
            subject: ExecSubjectKind,
            scenarios: usize,
        }

        // Exercise the product exec preparation and child path directly: jobs now only launch shell commands.
        pub(super) fn run_candidate_exec_conformance() {
            let evidence = run_local(|| async { run_exec_conformance::<CandidateExec>().await })
                .expect("failed to create candidate job runtime");
            assert_eq!(evidence.subject, ExecSubjectKind::Candidate);
            assert_eq!(evidence.scenarios, 8);
        }

        async fn run_exec_conformance<S: ExecConformanceSubject>() -> ConformanceEvidence {
            let fixture = ExecFixture::new();
            let cwd = fixture
                .cwd
                .as_os_str()
                .as_bytes();
            let selected_path = fixture
                .selected_bin
                .as_os_str()
                .as_bytes();
            let _allocator_trap = ForkAllocatorTrapGuard::enable();
            let mut scenarios = 0;

            fixture.install(&fixture.caller_bin, b"path-choice", b"#!/bin/sh\nprintf caller-path", 0o755);
            fixture.install(&fixture.selected_bin, b"path-choice", b"#!/bin/sh\nprintf selected-path", 0o755);
            assert_exec::<S>(
                &fixture,
                Some(selected_path),
                cwd,
                &[b"path-choice"],
                (b"selected-path", 0),
                "selected PATH must override caller PATH",
            )
            .await;
            scenarios += 1;

            fixture.install(&fixture.cwd, b"empty-path-probe", b"#!/bin/sh\nprintf empty-path", 0o755);
            assert_exec::<S>(
                &fixture,
                Some(b""),
                cwd,
                &[b"empty-path-probe"],
                (b"empty-path", 0),
                "empty PATH must search the selected cwd",
            )
            .await;
            scenarios += 1;

            assert_exec::<S>(
                &fixture,
                None,
                cwd,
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
                &fixture,
                Some(b"relative-bin"),
                cwd,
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
                &fixture,
                Some(&search_path),
                cwd,
                &[b"permission-probe"],
                (b"eacces-continued", 0),
                "EACCES must continue to later PATH entries",
            )
            .await;
            scenarios += 1;

            assert_exec::<S>(
                &fixture,
                Some(
                    fixture
                        .denied_bin
                        .as_os_str()
                        .as_bytes(),
                ),
                cwd,
                &[b"permission-probe"],
                (b"", 1),
                "final EACCES must remain an asynchronous child exit",
            )
            .await;
            scenarios += 1;

            let enoexec_path =
                fixture.install(&fixture.selected_bin, b"enoexec-probe", b"printf 'enoexec:%s' \"$1\"", 0o755);
            assert_exec::<S>(
                &fixture,
                Some(selected_path),
                cwd,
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
            unix_fs::symlink("/bin/sh", &raw_executable).expect("failed to create raw argv0 self-exec fixture");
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
            let arguments: &[&[u8]] =
                &[raw_name, b"-c", b"printf '%s\\000%s\\000' \"$0\" \"$RAW_ENV\" > \"$SOMA_WP2D_EXEC_REPORT\""];
            let (_output, status) = S::run(arguments, &environment, cwd).await;
            assert_eq!(exit_code(status), Some(0), "raw argv0 self-exec failed");
            assert_ne!(exit_code(status), Some(ALLOCATOR_FAILURE));
            assert_eq!(
                fs::read(report).expect("raw argv0 self-exec did not write its report"),
                [raw_name.as_slice(), b"\0", b"raw-env-\xfe", b"\0"].concat()
            );
            scenarios += 1;

            if S::KIND == ExecSubjectKind::Candidate {
                assert_frozen_execvp_edges::<S>(&fixture, cwd).await;
            }

            ConformanceEvidence {
                subject: S::KIND,
                scenarios,
            }
        }

        async fn assert_frozen_execvp_edges<S: ExecConformanceSubject>(fixture: &ExecFixture, cwd: &[u8]) {
            assert_eq!(
                classify_execvp_search_error(&io::Error::from(rustix_io::Errno::ACCESS)),
                SearchErrorAction::ContinueAfterAccessDenied
            );
            for errno in [
                rustix_io::Errno::NOENT,
                rustix_io::Errno::STALE,
                rustix_io::Errno::NOTDIR,
                rustix_io::Errno::NODEV,
                rustix_io::Errno::TIMEDOUT,
            ] {
                assert_eq!(classify_execvp_search_error(&io::Error::from(errno)), SearchErrorAction::Continue);
            }
            assert_eq!(
                classify_execvp_search_error(&io::Error::from(rustix_io::Errno::IO)),
                SearchErrorAction::Return
            );

            let not_directory = fixture
                .root
                .join("not-directory");
            fs::write(&not_directory, b"not a directory").unwrap();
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
                fixture,
                Some(&overlong_then_selected),
                cwd,
                &[b"path-choice"],
                (b"selected-path", 0),
                "an overlong PATH entry must be skipped before a usable entry",
            )
            .await;
            assert_exec::<S>(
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
            fixture: &ExecFixture,
            path: Option<&[u8]>,
            cwd: &[u8],
            arguments: &[&[u8]],
            expected: (&[u8], i32),
            contract: &str,
        ) {
            let environment = fixture.environment(path, &[(b"RAW_ENV", b"raw-env-\xfe")]);
            let (output, status) = S::run(arguments, &environment, cwd).await;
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

    use nix::sys::signal::{SaFlags, SigAction, SigHandler, SigSet, Signal};
    use rustix::io::{FdFlags, dup, fcntl_getfd, fcntl_setfd};
    use rustix::process::{Pid, WaitOptions};
    use soma_environ::environment::Environment;
    use soma_test_harness::allocator::{ALLOCATOR_FAILURE, ForkAllocatorTrapGuard};
    use soma_test_harness::fork::{CHILD_DEADLINE, OwnedChild, SignalMaskGuard};

    use crate::exec_signal_state::ExecSignalState;
    use crate::exec_string::ExecString;
    use crate::pipe_spawn::PipeSpawnData;
    use crate::prepared_argv::PreparedArgv;
    use crate::prepared_environment::PreparedEnvironment;
    use crate::prepared_exec::{ChildExec, PreparedExec};
    use crate::process_environment::ProcessEnvironment;
    use crate::test_fixtures::{
        EXPECTED_RESET_SIGNALS, ForkChildAction, assert_parent_environment_unchanged, environment_entries,
        fork_test_child, last_errno, parent_environment_snapshot, private_child, set_environment_entry,
        signal_action,
    };

    mod given_child_descriptors {
        use rustix::fs::{Mode, OFlags, open};

        use super::*;

        /// Given child-side null descriptors, when opened and duplicated, then access modes and inheritance survive.
        #[test]
        fn null_descriptors_keep_access_modes_and_no_cloexec() {
            use std::fs;

            use rustix::io;
            // Given
            for flags in [OFlags::RDWR, OFlags::WRONLY] {
                // When
                let descriptor = open("/dev/null", flags, Mode::empty()).unwrap();
                let duplicate = dup(&descriptor).unwrap();

                // Then
                assert_eq!(fcntl_getfd(&descriptor).unwrap(), FdFlags::empty());
                assert_eq!(fcntl_getfd(&duplicate).unwrap(), FdFlags::empty());
                let mut file = fs::File::from(duplicate);
                file.write_all(b"discarded")
                    .unwrap();
                let read = file.read(&mut [0]);
                if flags == OFlags::RDWR {
                    assert_eq!(read.unwrap(), 0);
                } else {
                    assert_eq!(
                        read.unwrap_err()
                            .raw_os_error(),
                        Some(io::Errno::BADF.raw_os_error())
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
        handle: Option<thread::JoinHandle<()>>,
    }

    impl CompanionThread {
        fn start() -> Self {
            let running = Arc::new(AtomicBool::new(true));
            let started = Arc::new(Barrier::new(2));
            let thread_running = Arc::clone(&running);
            let thread_started = Arc::clone(&started);
            let handle = thread::spawn(move || {
                thread_started.wait();
                while thread_running.load(Ordering::Acquire) {
                    thread::yield_now();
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
            "exec-preparation",
            "exec-raw",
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
        use std::env;
        let Some(case) = env::var_os("SOMA_PROCESS_SPAWN_CASE") else {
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
            "exec-preparation" => exec_preparation_contracts(),
            "exec-raw" => exec_raw_contracts(),
            "wp2d-candidate" => exec_conformance::run_candidate_exec_conformance(),
            unknown => panic!("unknown spawn case: {unknown}"),
        }
    }

    fn allocator_allowed_control() {
        let allocation = hint::black_box(Box::new(0_u64));
        let pointer = hint::black_box(ptr::from_ref(allocation.as_ref()));
        assert!(!pointer.is_null(), "allocator control allocation failed");
        drop(hint::black_box(allocation));
    }

    fn allocator_alloc_forbidden_control() {
        allocator::forbid_child_allocations();
        hint::black_box(Box::new(0_u64));
        process::exit(91);
    }

    fn allocator_dealloc_forbidden_control() {
        let allocation = hint::black_box(Box::new(0_u64));
        allocator::forbid_child_allocations();
        drop(hint::black_box(allocation));
        process::exit(91);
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
        let (parent_pipe, child_pipe) = UnixStream::pair().expect("failed to create test socketpair");
        parent_pipe
            .set_read_timeout(Some(CHILD_DEADLINE))
            .expect("failed to set read deadline");
        parent_pipe
            .set_write_timeout(Some(CHILD_DEADLINE))
            .expect("failed to set write deadline");
        let prepared_argv = PreparedArgv::from_words(&[b"sh", b"-c", command]);
        let environment = ProcessEnvironment::capture();
        let environment_view = environment.child_view();
        let prepared_path = PreparedExec::prepare_path_for(b"/bin/sh", environment_view);
        let prepared_exec =
            PreparedExec::prepare(prepared_argv.child_view(), environment_view, &prepared_path, b"/bin/sh");

        let mut signal_mask = SignalMaskGuard::block_all();
        let spawn = PipeSpawnData::prepare(
            ChildExec::borrowed(&prepared_exec),
            signal_mask.previous(),
            [parent_pipe.as_fd(), child_pipe.as_fd()],
            pipe_to_stdin,
            pipe_from_stdout,
        );

        let child = fork_test_child(ForkChildAction::Pipe {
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
                .shutdown(Shutdown::Write)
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
        let source = fs::File::open("/dev/null").expect("failed to open inherited test FD source");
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
            fs::File::from(inherited)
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
            .shutdown(Shutdown::Write)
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
        let unwind = panic::catch_unwind(move || {
            let _spawned = spawned;
            panic!("expected OwnedChild unwind-control panic");
        });
        eprintln!("[wp3 pipe] case=owned-child-unwind phase=unwind-caught");
        assert!(unwind.is_err(), "unwind control did not panic");

        let _fallback_child = OwnedChild::new(pid);
        let result = rustix_process::waitpid(Pid::from_raw(pid), WaitOptions::NOHANG).map_err(io::Error::from);
        assert!(result.is_err(), "OwnedChild left child {pid} waitable: {result:?}");
        assert_eq!(
            result
                .unwrap_err()
                .raw_os_error(),
            Some(rustix_io::Errno::CHILD.raw_os_error()),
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
        {
            use rustix::process::Signal;

            let pid = Pid::from_raw(child.pid()).expect("test child PID is nonzero");
            rustix_process::kill_process(pid, Signal::CONT).expect("failed to continue signal-test child");
        }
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

    fn exec_preparation_contracts() {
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

        let pwd = b"/raw/\xfe";
        let pwd_variant = prepared.with_pwd(pwd);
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

        let raw0 = b"raw-\xff".as_slice();
        let raw1 = b"second".as_slice();
        let words = [raw0, raw1];
        let prepared_argv = PreparedArgv::from_words(&words);
        let child_argv = prepared_argv.child_view();
        let pointers = child_argv.entries();
        // Entries pointing at owned NUL-terminated copies of these words is proven in `prepared_argv.rs`.
        assert_eq!(pointers.len(), words.len() + 1);
        assert!(!pointers[0].is_null() && !pointers[1].is_null());
        assert!(pointers[2].is_null());

        let selected = prepared.with_pwd(b"/selected");
        assert!(
            environment_entries(selected.child_view())
                .iter()
                .any(|entry| entry == b"PWD=/selected")
        );
        let unselected = prepared.with_pwd(b"/unused");
        assert!(
            environment_entries(unselected.child_view())
                .iter()
                .any(|entry| entry == b"PWD=/unused")
        );

        assert_parent_environment_unchanged(parent_environment);
    }

    fn run_prepared_exec(
        arguments: &[&[u8]],
        environment: Option<&Environment>,
        cwd: Option<&[u8]>,
    ) -> (Vec<u8>, i32) {
        let parent_environment = parent_environment_snapshot();
        let prepared_argv = PreparedArgv::from_words(arguments);
        let environment = PreparedEnvironment::prepare(
            &environment
                .cloned()
                .unwrap_or_default(),
        );
        let selected_environment = match cwd {
            Some(cwd) => environment.with_pwd(cwd),
            None => PreparedEnvironmentVariant::Borrowed(&environment),
        };
        let envp = selected_environment.child_view();
        let path = PreparedExec::prepare_path_for(arguments[0], envp);
        let exec = PreparedExec::prepare(prepared_argv.child_view(), envp, &path, b"/bin/sh");
        let cwd_image = cwd.map(ExecString::new);
        let (mut parent, child) = UnixStream::pair().expect("exec socketpair");
        parent
            .set_read_timeout(Some(CHILD_DEADLINE))
            .expect("exec read deadline");
        let mut mask = SignalMaskGuard::block_all();
        let spawn = PipeSpawnData::prepare(
            ChildExec::borrowed(&exec),
            mask.previous(),
            [parent.as_fd(), child.as_fd()],
            false,
            true,
        );
        let mut process = fork_test_child(ForkChildAction::Pipe {
            spawn: &spawn,
            fail_open: false,
            cwd: cwd_image.as_ref(),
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

    fn make_executable(path: &path::Path, contents: &[u8], mode: u32) {
        fs::write(path, contents).unwrap();
        fs::set_permissions(path, Permissions::from_mode(mode)).unwrap();
    }

    fn exec_raw_contracts() {
        let _allocator_trap = ForkAllocatorTrapGuard::enable();
        let arguments: &[&[u8]] = &[b"sh", b"-c", b"printf '%s' \"$1\"", b"sh", b"raw-\xff"];
        let (output, status) = run_prepared_exec(arguments, None, None);
        assert_eq!(exit_code(status), Some(0));
        assert_eq!(output, b"raw-\xff");

        let root = child_test::repo_root()
            .join("_ref/tmp")
            .join(format!("wp3-job-path-{}", process::id()));
        fs::create_dir(&root).unwrap();
        let bin = root.join("relative-bin");
        fs::create_dir(&bin).unwrap();
        make_executable(&root.join("empty-path-probe"), b"#!/bin/sh\nprintf empty-path", 0o755);
        make_executable(&bin.join("relative-probe"), b"#!/bin/sh\nprintf relative-path", 0o755);
        make_executable(&bin.join("enoexec-probe"), b"printf enoexec-fallback", 0o755);
        make_executable(&bin.join("denied-probe"), b"#!/bin/sh\nexit 0", 0o644);
        let cwd = root
            .as_os_str()
            .as_encoded_bytes();

        let mut empty_path = Environment::default();
        set_environment_entry(&mut empty_path, b"PATH", Some(b""), false);
        let args: &[&[u8]] = &[b"empty-path-probe"];
        let (output, status) = run_prepared_exec(args, Some(&empty_path), Some(cwd));
        assert_eq!(exit_code(status), Some(0));
        assert_eq!(output, b"empty-path");

        let mut relative_path = Environment::default();
        set_environment_entry(&mut relative_path, b"PATH", Some(b"relative-bin"), false);
        for (program, expected, expected_status) in [
            ("relative-probe", b"relative-path".as_slice(), 0),
            ("enoexec-probe", b"enoexec-fallback".as_slice(), 0),
            ("denied-probe", b"".as_slice(), 1),
        ] {
            let args = [program.as_bytes()];
            let (output, status) = run_prepared_exec(&args, Some(&relative_path), Some(cwd));
            assert_eq!(exit_code(status), Some(expected_status), "program {program}");
            assert_eq!(output, expected, "program {program}");
        }
        fs::remove_dir_all(&root).unwrap();
    }

    fn exit_code(status: i32) -> Option<i32> {
        ((status & 0x7f) == 0).then_some((status >> 8) & 0xff)
    }

    const _: () = {
        use rustix::process::Signal;

        assert!(libc::SIG_DFL == 0);
        assert!(Signal::USR1.as_raw() != Signal::USR2.as_raw());
    };
}
