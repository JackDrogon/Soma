//! Production unsafety is the post-fork PTY child trampoline: termios setup,
//! signal dispositions/mask, inherited descriptor closure, exec and `_exit`.
#![allow(unsafe_code)]
#![deny(unused_must_use)]

use crate::platform::libc_bindings::{
    _exit, IUTF8, STDERR_FILENO, STDIN_FILENO, TCSANOW, VERASE, cc_t, closefrom, tcflag_t, tcgetattr, tcsetattr,
    termios,
};
use crate::process::ExecSignalState;
use crate::process::exec::ChildExec;
use std::mem;

#[derive(Clone, Copy)]
pub(crate) struct PaneSpawnData<'a> {
    pub(crate) exec: ChildExec<'a>,
    pub(crate) session_cc: Option<[cc_t; 32]>,
    pub(crate) backspace: cc_t,
    pub(crate) signal_state: ExecSignalState,
}

// Every view borrows storage held by spawn_pane across fdforkpty. The child only
// reads its COW copy, and reaches exec or _exit before any owner can drop.
#[inline(never)]
pub(crate) unsafe fn pane_child_exec(spawn: &PaneSpawnData<'_>) -> ! {
    // SAFETY: forkpty supplied the child-owned standard descriptors. Borrowed
    // spawn data stays immutable in the child's inherited COW storage. Termios,
    // signal and descriptor calls perform no Rust allocation or locking; every
    // failure _exits and no preparation owner or descriptor owner runs Drop.
    let mut now = mem::zeroed::<termios>();
    if tcgetattr(STDIN_FILENO, &raw mut now) != 0 {
        _exit(1);
    }
    if let Some(session_cc) = spawn.session_cc {
        now.c_cc = session_cc;
    }
    now.c_cc[VERASE as usize] = spawn.backspace;
    now.c_iflag |= IUTF8 as tcflag_t;
    if tcsetattr(STDIN_FILENO, TCSANOW, &now) != 0 {
        _exit(1);
    }

    spawn
        .signal_state
        .reset_dispositions();
    closefrom(STDERR_FILENO + 1);
    spawn
        .signal_state
        .restore_mask();
    spawn
        .exec
        .exec_in_child();
    _exit(1);
}

#[cfg(test)]
mod tests {
    use std::ffi::{CStr, CString};
    use std::fs::File;
    use std::io::Read;
    use std::os::fd::AsRawFd;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;
    use std::time::Instant;

    use nix::errno::Errno;
    use nix::fcntl::{FcntlArg, OFlag, fcntl};
    use nix::pty::{ForkptyResult, Winsize, forkpty};
    use nix::sys::signal::{SaFlags, SigAction, SigHandler, SigSet, SigmaskHow, Signal, raise, sigprocmask};
    use nix::sys::termios::{InputFlags, SpecialCharacterIndices, tcgetattr};
    use nix::sys::wait::{WaitPidFlag, waitpid};
    use nix::unistd::Pid;

    use crate::environment::Environment;
    use crate::process::exec::{ChildExec, PreparedExec};
    use crate::process::preparation_faults::{
        clear_preparation_allocation_failure, fail_preparation_allocation_at, preparation_allocation_count,
    };
    use crate::process::tests::{
        ALLOCATOR_FAILURE, CHILD_DEADLINE, ForkAllocatorTrapGuard, OwnedChild, SignalMaskGuard,
        assert_parent_environment_unchanged, fork_allocator_trap_state, parent_environment_snapshot,
        set_environment_entry,
    };
    use crate::process::{
        ExecSignalState, PreparationError, PreparedArgv, PreparedEnvironment, PreparedShellArgv0,
        ProcessEnvironment,
    };

    use super::{PaneSpawnData, pane_child_exec};

    const CHILD_TEST: &str = "process::pane::tests::pane_contract_child";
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

    struct PtyResult {
        output: Vec<u8>,
        status: i32,
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum PaneChildAction {
        Exec,
        ProbeSigpipe,
    }

    #[test]
    fn pane_exec_contracts_run_in_private_processes() {
        for case in [
            "argc-zero",
            "argc-one-raw",
            "argc-one-prepared-environment",
            "argc-many-raw",
            "termios-signals",
            "sigpipe-pre-exec",
            "prep-failed",
            "cleanup-controls",
        ] {
            let executable = std::env::current_exe().expect("missing current unit-test executable");
            let working_directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("_ref/tmp");
            assert!(working_directory.is_dir(), "missing private child working directory");

            let output = Command::new("/usr/bin/prlimit")
                .args(["--core=0", "--", "/usr/bin/timeout", "--signal=TERM", "--kill-after=1s", "10s"])
                .arg(executable)
                .args(["--exact", CHILD_TEST, "--nocapture", "--test-threads=1"])
                .current_dir(working_directory)
                .env("SOMA_PANE_SPAWN_CASE", case)
                .output()
                .unwrap_or_else(|error| panic!("failed to launch private pane case {case}: {error}"));
            assert!(
                output
                    .status
                    .success(),
                "private pane case {case} failed: {}\nstdout:\n{}\nstderr:\n{}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(
                output
                    .stdout
                    .windows(b"1 passed".len())
                    .any(|bytes| bytes == b"1 passed"),
                "private pane case {case} selected no test:\n{}",
                String::from_utf8_lossy(&output.stdout)
            );
        }
    }

    #[test]
    fn pane_contract_child() {
        if std::env::var_os("SOMA_PANE_EXEC_PROBE").is_some() {
            verify_exec_probe();
            return;
        }
        let Some(case) = std::env::var_os("SOMA_PANE_SPAWN_CASE") else {
            return;
        };
        match case
            .to_str()
            .expect("pane case name is not UTF-8")
        {
            "argc-zero" => argc_zero_exec(),
            "argc-one-raw" => argc_one_raw_exec(),
            "argc-one-prepared-environment" => argc_one_prepared_environment_exec(),
            "argc-many-raw" => argc_many_raw_exec(),
            "termios-signals" => termios_and_signal_exec(),
            "sigpipe-pre-exec" => sigpipe_is_reset_before_exec(),
            "prep-failed" => preparation_failures_exit_one(),
            "cleanup-controls" => postfork_unwind_and_timeout_cleanup(),
            unknown => panic!("unknown pane spawn case: {unknown}"),
        }
    }

    fn inherited_environment() -> ProcessEnvironment {
        ProcessEnvironment::capture()
    }

    fn base_spawn<'a>(exec: ChildExec<'a>) -> PaneSpawnData<'a> {
        PaneSpawnData {
            exec,
            session_cc: None,
            backspace: 0x7f,
            signal_state: ExecSignalState::with_mask(SigSet::empty()),
        }
    }

    // fdforkpty only forwards to forkpty; the typed result owns the parent's master.
    fn fork_in_pty<F>(mut spawn: PaneSpawnData<'_>, action: PaneChildAction, after_fork: F) -> (OwnedChild, File)
    where
        F: FnOnce(i32, i32),
    {
        let child_mask = match action {
            PaneChildAction::Exec => current_signal_mask(),
            PaneChildAction::ProbeSigpipe => SigSet::empty(),
        };
        let mut signal_mask = SignalMaskGuard::block_all();
        spawn.signal_state = ExecSignalState::with_mask(child_mask);
        let _allocator_trap = ForkAllocatorTrapGuard::enable();
        let size = Winsize {
            ws_row: 24,
            ws_col: 80,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        // SAFETY: forkpty has no safe API. Child storage stays live and immutable;
        // both child branches only make async-signal-safe calls and never unwind,
        // allocate or drop parent-owned values before exec or _exit.
        let (pid, master) = unsafe {
            match forkpty(Some(&size), None).expect("forkpty failed") {
                ForkptyResult::Child => match action {
                    PaneChildAction::Exec => pane_child_exec(&spawn),
                    PaneChildAction::ProbeSigpipe => {
                        spawn
                            .signal_state
                            .reset_dispositions();
                        spawn
                            .signal_state
                            .restore_mask();
                        if raise(Signal::SIGPIPE).is_err() {
                            nix::libc::_exit(81);
                        }
                        nix::libc::_exit(82);
                    }
                },
                ForkptyResult::Parent {
                    child,
                    master,
                } => (child.as_raw(), master),
            }
        };
        let child = OwnedChild::new(pid);
        let file = File::from(master);
        after_fork(pid, file.as_raw_fd());

        let flags = fcntl(&file, FcntlArg::F_GETFL).expect("failed to inspect pane PTY flags");
        let flags = OFlag::from_bits_truncate(flags) | OFlag::O_NONBLOCK;
        fcntl(&file, FcntlArg::F_SETFL(flags)).expect("failed to make pane PTY nonblocking");
        signal_mask.restore();
        (child, file)
    }

    fn run_in_pty(spawn: PaneSpawnData<'_>) -> PtyResult {
        let original_mask = nix::sys::signal::SigSet::thread_get_mask().expect("failed to read parent mask");
        let (mut child, mut file) = fork_in_pty(spawn, PaneChildAction::Exec, |_, _| {});
        assert_eq!(
            nix::sys::signal::SigSet::thread_get_mask().expect("failed to read restored parent mask"),
            original_mask,
            "successful PTY spawn changed the parent signal mask"
        );
        let status = child.wait_exited();
        let deadline = Instant::now() + CHILD_DEADLINE;
        let mut output = Vec::new();
        let mut buffer = [0; 1024];
        loop {
            match file.read(&mut buffer) {
                Ok(0) => break,
                Ok(count) => output.extend_from_slice(&buffer[..count]),
                Err(error) if error.raw_os_error() == Some(Errno::EIO as i32) => break,
                Err(error)
                    if error.raw_os_error() == Some(Errno::EAGAIN as i32) && Instant::now() < deadline =>
                {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                Err(error) if error.raw_os_error() == Some(Errno::EAGAIN as i32) => {
                    panic!("pane PTY did not close within {CHILD_DEADLINE:?}: {error}")
                }
                Err(error) => panic!("failed to read pane PTY: {error}"),
            }
        }
        PtyResult {
            output,
            status,
        }
    }

    fn exit_code(status: i32) -> Option<i32> {
        if status & 0x7f == 0 {
            Some((status >> 8) & 0xff)
        } else {
            None
        }
    }

    fn argc_zero_exec() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("_ref/tmp")
            .join(format!("wp3-pane-login-shell-{}", std::process::id()));
        std::fs::write(&path, b"#!/bin/sh\nprintf argc-zero").expect("failed to write login-shell probe");
        let path_c = CString::new(
            path.as_os_str()
                .as_bytes(),
        )
        .expect("probe path contains NUL");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700))
            .expect("failed to chmod login-shell probe");
        let argv0 = prepare_shell_argv0(&path_c, true).expect("failed to prepare login argv0");
        let argv0 = CStr::from_bytes_with_nul(&argv0.bytes).expect("prepared login argv0 contains NUL");
        assert_eq!(argv0.to_bytes(), format!("-wp3-pane-login-shell-{}", std::process::id()).as_bytes());
        let argv = PreparedArgv::from_words(&[argv0]).unwrap();
        let environment = inherited_environment();
        let environment_view = environment.child_view();
        let prepared_path = PreparedExec::prepare_path_for(path_c.as_c_str(), environment_view).unwrap();
        let prepared_exec =
            PreparedExec::prepare(argv.child_view(), environment_view, &prepared_path, c"/bin/sh").unwrap();
        let spawn = base_spawn(ChildExec::borrowed(&prepared_exec));
        let result = run_in_pty(spawn);
        std::fs::remove_file(path).expect("failed to remove login-shell probe");
        assert_eq!(exit_code(result.status), Some(0));
        assert_eq!(result.output, b"argc-zero");
    }

    fn argc_one_raw_exec() {
        let parent_environment = parent_environment_snapshot();
        let command = CString::new(b"printf 'argc-one-raw-\xff'".as_slice()).expect("raw command contains NUL");
        let argv0 = prepare_shell_argv0(c"/bin/sh", false).expect("failed to prepare command argv0");
        let argv0 = CStr::from_bytes_with_nul(&argv0.bytes).expect("prepared command argv0 contains NUL");
        let argv = PreparedArgv::from_words(&[argv0, c"-c", &command]).unwrap();
        let environment = inherited_environment();
        let environment_view = environment.child_view();
        let prepared_path = PreparedExec::prepare_path_for(c"/bin/sh", environment_view).unwrap();
        let prepared_exec =
            PreparedExec::prepare(argv.child_view(), environment_view, &prepared_path, c"/bin/sh").unwrap();
        let spawn = base_spawn(ChildExec::borrowed(&prepared_exec));
        let result = run_in_pty(spawn);
        assert_eq!(exit_code(result.status), Some(0));
        assert_eq!(result.output, b"argc-one-raw-\xff");
        assert_parent_environment_unchanged(parent_environment);
    }

    fn argc_one_prepared_environment_exec() {
        let parent_environment = parent_environment_snapshot();
        let mut environment = Environment::default();
        set_environment_entry(&mut environment, b"PANE_PREPARED_RAW", Some(b"prepared-\xff"), false);
        let prepared_environment =
            PreparedEnvironment::prepare(&environment).expect("base pane environment preparation failed");
        let argv0 = prepare_shell_argv0(c"/bin/sh", false).expect("failed to prepare command argv0");
        let argv0 = CStr::from_bytes_with_nul(&argv0.bytes).expect("prepared command argv0 contains NUL");
        let argv = PreparedArgv::from_words(&[argv0, c"-c", c"printf '%s' \"$PANE_PREPARED_RAW\""]).unwrap();
        let environment_view = prepared_environment.child_view();
        let prepared_path = PreparedExec::prepare_path_for(c"/bin/sh", environment_view).unwrap();
        let prepared_exec =
            PreparedExec::prepare(argv.child_view(), environment_view, &prepared_path, c"/bin/sh").unwrap();
        let spawn = base_spawn(ChildExec::borrowed(&prepared_exec));

        let result = run_in_pty(spawn);

        assert_eq!(exit_code(result.status), Some(0));
        assert_eq!(result.output, b"prepared-\xff");
        assert_parent_environment_unchanged(parent_environment);
    }

    fn argc_many_raw_exec() {
        let raw_argument = CString::new(b"argc-many-raw-\xfe".as_slice()).unwrap();
        let argv = PreparedArgv::from_words(&[c"/bin/sh", c"-c", c"printf '%s' \"$1\"", c"sh", &raw_argument])
            .expect("failed to prepare many argv");
        let environment = inherited_environment();
        let environment_view = environment.child_view();
        let prepared_path = PreparedExec::prepare_path_for(c"/bin/sh", environment_view).unwrap();
        let prepared_exec =
            PreparedExec::prepare(argv.child_view(), environment_view, &prepared_path, c"/bin/sh").unwrap();
        let spawn = base_spawn(ChildExec::borrowed(&prepared_exec));
        let result = run_in_pty(spawn);
        assert_eq!(exit_code(result.status), Some(0));
        assert_eq!(result.output, b"argc-many-raw-\xfe");
    }

    // The production constructor is pointer-only; keep its synchronous copy at
    // one borrowed boundary rather than dropping its coverage from the PTY tests.
    fn prepare_shell_argv0(shell: &CStr, is_login: bool) -> Result<PreparedShellArgv0, PreparationError> {
        // SAFETY: shell is a live CStr; preparation copies its bytes before returning.
        unsafe { PreparedShellArgv0::prepare(shell.as_ptr(), is_login) }
    }

    fn termios_and_signal_exec() {
        install_ignored_signal_fixture();
        let executable = std::env::current_exe().expect("missing probe executable");
        let executable = CString::new(
            executable
                .as_os_str()
                .as_bytes(),
        )
        .expect("probe executable path contains NUL");
        let test_name = CString::new(CHILD_TEST).unwrap();
        let argv = PreparedArgv::from_words(&[
            &executable,
            c"--exact",
            &test_name,
            c"--nocapture",
            c"--test-threads=1",
        ])
        .expect("failed to prepare probe argv");
        let environment = inherited_environment();
        let environment = environment
            .child_view()
            .with_variable(b"SOMA_PANE_EXEC_PROBE", b"1")
            .expect("failed to prepare probe environment");
        let environment_view = environment.child_view();
        let prepared_path = PreparedExec::prepare_path(argv.child_view(), environment_view).unwrap();
        let prepared_exec =
            PreparedExec::prepare(argv.child_view(), environment_view, &prepared_path, c"/bin/sh").unwrap();
        let mut spawn = base_spawn(ChildExec::borrowed(&prepared_exec));
        spawn.session_cc = Some([0; 32]);
        spawn.backspace = 0x7f;
        let mut original_mask = SigSet::empty();
        sigprocmask(SigmaskHow::SIG_SETMASK, Some(&SigSet::empty()), Some(&mut original_mask))
            .expect("failed to clear probe mask");
        let result = run_in_pty(spawn);
        sigprocmask(SigmaskHow::SIG_SETMASK, Some(&original_mask), None).expect("failed to restore probe mask");
        assert_eq!(exit_code(result.status), Some(0), "probe output: {:?}", result.output);
    }

    fn sigpipe_is_reset_before_exec() {
        install_ignored_signal_fixture();
        let spawn = base_spawn(ChildExec::failed());
        let (mut child, _pty) = fork_in_pty(spawn, PaneChildAction::ProbeSigpipe, |_, _| {});
        let status = child.wait_exited();
        assert_eq!(status & 0x7f, Signal::SIGPIPE as i32, "SIGPIPE pre-exec probe status {status:#x}");
    }

    fn install_ignored_signal_fixture() {
        let action = SigAction::new(SigHandler::SigIgn, SaFlags::SA_RESTART, SigSet::empty());
        let signals = EXPECTED_RESET_SIGNALS
            .into_iter()
            .chain([Signal::SIGTTIN, Signal::SIGTTOU]);
        let signals: Vec<_> = signals
            .filter(|signal| *signal != Signal::SIGCHLD)
            .collect();
        crate::process::proc::reset_signal_dispositions(&signals, &action);
        let (ignored, caught) = signal_disposition_masks();
        for signal in signals {
            let bit = 1u64 << (signal as u32 - 1);
            assert_ne!(ignored & bit, 0, "signal {signal} was not ignored by the fixture");
            assert_eq!(caught & bit, 0, "signal {signal} retained a handler in the fixture");
        }
    }

    fn verify_exec_probe() {
        let now = tcgetattr(std::io::stdin()).expect("failed to read child termios");
        assert!(
            now.input_flags
                .contains(InputFlags::IUTF8)
        );
        for (index, value) in now
            .control_chars
            .into_iter()
            .enumerate()
        {
            let expected = if index == SpecialCharacterIndices::VERASE as usize {
                0x7f
            } else {
                0
            };
            assert_eq!(value, expected, "unexpected c_cc[{index}]");
        }

        let (ignored, caught) = signal_disposition_masks();
        for signal in EXPECTED_RESET_SIGNALS {
            // Rust's test runtime installs SIG_IGN for SIGPIPE during exec startup.
            if signal == Signal::SIGPIPE {
                continue;
            }
            let bit = 1u64 << (signal as u32 - 1);
            assert_eq!((ignored | caught) & bit, 0, "signal {signal} was not reset");
        }
        for signal in [Signal::SIGTTIN, Signal::SIGTTOU] {
            let bit = 1u64 << (signal as u32 - 1);
            assert_ne!(ignored & bit, 0, "signal {signal} was unexpectedly reset");
        }
        assert_eq!(current_signal_mask(), SigSet::empty(), "child signal mask was not restored");
    }

    // Linux exposes ignored and caught dispositions without installing a handler;
    // absence from both masks is SIG_DFL, so the probe need not call unsafe sigaction.
    fn signal_disposition_masks() -> (u64, u64) {
        let status = std::fs::read_to_string("/proc/self/status").expect("failed to read signal dispositions");
        let mut ignored = None;
        let mut caught = None;
        for line in status.lines() {
            if let Some(value) = line.strip_prefix("SigIgn:\t") {
                ignored = Some(u64::from_str_radix(value, 16).expect("invalid ignored signal mask"));
            }
            if let Some(value) = line.strip_prefix("SigCgt:\t") {
                caught = Some(u64::from_str_radix(value, 16).expect("invalid caught signal mask"));
            }
        }
        (ignored.expect("missing ignored signal mask"), caught.expect("missing caught signal mask"))
    }

    fn preparation_failures_exit_one() {
        let parent_environment = parent_environment_snapshot();
        let mut environment = Environment::default();
        set_environment_entry(&mut environment, b"PANE_OOM", Some(b"selected"), false);
        let prepared_environment =
            PreparedEnvironment::prepare(&environment).expect("base pane environment preparation failed");
        fail_preparation_allocation_at(0);
        let selected_environment = prepared_environment
            .with_pwd(c"/")
            .ok();
        let environment_allocations = preparation_allocation_count();
        clear_preparation_allocation_failure();
        assert!(selected_environment.is_none(), "selected environment OOM was not injected");
        assert_eq!(environment_allocations, 1);
        let environment_failure = base_spawn(ChildExec::failed());
        assert_async_exit_one(environment_failure);

        fail_preparation_allocation_at(0);
        let prepared_argv = PreparedArgv::from_words(&[c"/bin/sh", c"-c"]).ok();
        let argv_allocations = preparation_allocation_count();
        clear_preparation_allocation_failure();
        assert!(prepared_argv.is_none(), "argv OOM was not injected");
        assert_eq!(argv_allocations, 1);
        let argv_failure = base_spawn(ChildExec::failed());
        assert_async_exit_one(argv_failure);

        fail_preparation_allocation_at(0);
        let prepared_argv0 = prepare_shell_argv0(c"/bin/sh", false).ok();
        let argv0_allocations = preparation_allocation_count();
        clear_preparation_allocation_failure();
        assert!(prepared_argv0.is_none(), "command argv0 OOM was not injected");
        assert_eq!(argv0_allocations, 1);
        let single_argv0_failure = base_spawn(ChildExec::failed());
        assert_async_exit_one(single_argv0_failure);

        fail_preparation_allocation_at(0);
        let prepared_login_argv0 = prepare_shell_argv0(c"/bin/sh", true).ok();
        let login_argv0_allocations = preparation_allocation_count();
        clear_preparation_allocation_failure();
        assert!(prepared_login_argv0.is_none(), "login argv0 OOM was not injected");
        assert_eq!(login_argv0_allocations, 1);
        let login_argv0_failure = base_spawn(ChildExec::failed());
        assert_async_exit_one(login_argv0_failure);

        assert_parent_environment_unchanged(parent_environment);
    }

    fn postfork_unwind_and_timeout_cleanup() {
        let argv0 = prepare_shell_argv0(c"/bin/sh", false).expect("failed to prepare cleanup-control argv0");
        let argv0 =
            CStr::from_bytes_with_nul(&argv0.bytes).expect("prepared cleanup-control argv0 contains NUL");
        let argv = PreparedArgv::from_words(&[argv0, c"-c", c"read release"]).unwrap();
        let environment = inherited_environment();
        let environment_view = environment.child_view();
        let prepared_path = PreparedExec::prepare_path_for(c"/bin/sh", environment_view).unwrap();
        let prepared_exec =
            PreparedExec::prepare(argv.child_view(), environment_view, &prepared_path, c"/bin/sh").unwrap();
        let spawn = base_spawn(ChildExec::borrowed(&prepared_exec));
        let original_mask = current_signal_mask();
        let original_allocator_state = fork_allocator_trap_state();

        let enabled_parent_allowed_state = {
            let _allocator_trap = ForkAllocatorTrapGuard::enable();
            let state = fork_allocator_trap_state();
            assert_eq!(state, (true, std::process::id() as usize));
            let allocation_probe = Box::new(1u8);
            assert_eq!(*allocation_probe, 1, "parent allocation failed with the PID-aware trap enabled");
            state
        };
        assert_ne!(
            enabled_parent_allowed_state, original_allocator_state,
            "allocator state control did not distinguish the enabled parent-allowed trap"
        );
        assert_eq!(fork_allocator_trap_state(), original_allocator_state);

        let mut unwind_process = (-1, -1);
        let unwind = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _process = fork_in_pty(spawn, PaneChildAction::Exec, |pid, fd| {
                unwind_process = (pid, fd);
                panic!("expected postfork unwind control");
            });
        }));
        assert!(unwind.is_err(), "postfork unwind control did not panic");
        assert_process_cleaned(unwind_process);
        assert_eq!(current_signal_mask(), original_mask);
        assert_eq!(fork_allocator_trap_state(), original_allocator_state);

        let mut timeout_process = (-1, -1);
        let timeout = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let (mut child, pty) = fork_in_pty(spawn, PaneChildAction::Exec, |_, _| {});
            timeout_process = (child.pid(), pty.as_raw_fd());
            child.assert_running();
            child.wait_exited();
        }));
        let timeout_message = panic_message(timeout.expect_err("timeout control did not panic"));
        assert!(
            timeout_message.contains("exceeded"),
            "cleanup control failed for the wrong reason: {timeout_message}"
        );
        assert_process_cleaned(timeout_process);
        assert_eq!(current_signal_mask(), original_mask);
        assert_eq!(fork_allocator_trap_state(), original_allocator_state);

        let allocation_probe = Box::new(1u8);
        assert_eq!(*allocation_probe, 1, "parent allocation failed after cleanup");
    }

    fn current_signal_mask() -> SigSet {
        SigSet::thread_get_mask().expect("failed to read current signal mask")
    }

    fn assert_process_cleaned((pid, fd): (i32, i32)) {
        assert!(pid > 0, "cleanup control did not observe a child");
        assert!(fd >= 0, "cleanup control did not observe a PTY");
        let _fallback_child = OwnedChild::new(pid);
        assert_eq!(
            waitpid(Pid::from_raw(pid), Some(WaitPidFlag::WNOHANG)),
            Err(Errno::ECHILD),
            "child {pid} remained waitable after unwind"
        );
        // A closed fd cannot become a BorrowedFd; observe the Linux fd table instead.
        let error = std::fs::symlink_metadata(format!("/proc/self/fd/{fd}"))
            .expect_err("PTY descriptor remained open after unwind");
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound, "PTY fd {fd} failed with unexpected error");
    }

    fn panic_message(payload: Box<dyn std::any::Any + Send>) -> String {
        match payload.downcast::<String>() {
            Ok(message) => *message,
            Err(payload) => match payload.downcast::<&'static str>() {
                Ok(message) => (*message).to_owned(),
                Err(_) => "non-string panic payload".to_owned(),
            },
        }
    }

    fn assert_async_exit_one(spawn: PaneSpawnData<'_>) {
        let result = run_in_pty(spawn);
        assert_eq!(exit_code(result.status), Some(1));
        assert_ne!(exit_code(result.status), Some(ALLOCATOR_FAILURE));
        assert!(
            result
                .output
                .is_empty()
        );
    }
}
