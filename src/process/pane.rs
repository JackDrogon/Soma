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
    use std::os::fd::{AsRawFd, FromRawFd};
    use std::os::unix::ffi::OsStrExt;
    use std::process::Command;
    use std::ptr;
    use std::time::Instant;

    use core::ffi::c_int;

    use crate::environment::Environment;
    use crate::platform::libc_bindings::{
        __sighandler_t, __sigset_t, _PATH_BSHELL, EAGAIN, EBADF, ECHILD, EIO, F_GETFL, F_SETFL, IUTF8,
        O_NONBLOCK, SA_RESTART, SIG_DFL, SIG_SETMASK, SIGCHLD, SIGCONT, SIGHUP, SIGINT, SIGPIPE, SIGQUIT,
        SIGTERM, SIGTSTP, SIGTTIN, SIGTTOU, SIGUSR1, SIGUSR2, SIGWINCH, VERASE, WNOHANG, chmod, fcntl, getpid,
        intptr_t, kill, libc_sigaction, sigaction, sigaction_handler, sigemptyset, sigprocmask, sigset_t,
        waitpid, winsize,
    };
    use crate::process::exec::{ChildExec, PreparedExec};
    use crate::process::preparation_faults::{
        clear_preparation_allocation_failure, fail_preparation_allocation_at, preparation_allocation_count,
    };
    use crate::process::tests::{
        ALLOCATOR_FAILURE, CHILD_DEADLINE, ForkAllocatorTrapGuard, OwnedChild, SignalMaskGuard,
        assert_parent_environment_unchanged, fork_allocator_trap_state, last_errno, parent_environment_snapshot,
        set_environment_entry,
    };
    use crate::process::{
        ExecSignalState, PreparedArgv, PreparedEnvironment, PreparedShellArgv0, ProcessEnvironment, PwdMode,
    };

    use super::{PaneSpawnData, pane_child_exec};

    const CHILD_TEST: &str = "process::pane::tests::pane_contract_child";
    const EXPECTED_RESET_SIGNALS: [c_int; 11] =
        [SIGPIPE, SIGTSTP, SIGINT, SIGQUIT, SIGHUP, SIGCHLD, SIGCONT, SIGTERM, SIGUSR1, SIGUSR2, SIGWINCH];

    struct PtyResult {
        output: Vec<u8>,
        status: c_int,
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
            signal_state: ExecSignalState::prepare(sigset_t {
                __val: [0; 16],
            }),
        }
    }

    // The full spawn_pane object graph is source-guarded below; runtime probes use
    // its exact preparers, fdforkpty boundary, and private child trampoline.
    unsafe fn fork_in_pty<F>(
        mut spawn: PaneSpawnData<'_>,
        action: PaneChildAction,
        after_fork: F,
    ) -> (OwnedChild, File)
    where
        F: FnOnce(c_int, c_int),
    {
        let mut signal_mask = SignalMaskGuard::block_all();
        let mut child_mask = signal_mask.previous();
        if action == PaneChildAction::ProbeSigpipe {
            assert_eq!(sigemptyset(&raw mut child_mask), 0);
        }
        spawn.signal_state = ExecSignalState::prepare(child_mask);
        let _allocator_trap = ForkAllocatorTrapGuard::enable();
        let mut master = -1;
        let mut size = winsize {
            ws_row: 24,
            ws_col: 80,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        let pid = crate::platform::compat::fdforkpty::fdforkpty(
            crate::platform::compat::fdforkpty::INT_MAX,
            &raw mut master,
            ptr::null_mut(),
            ptr::null_mut(),
            &raw mut size,
        );
        if pid == 0 {
            match action {
                PaneChildAction::Exec => pane_child_exec(&spawn),
                PaneChildAction::ProbeSigpipe => {
                    spawn
                        .signal_state
                        .reset_dispositions();
                    spawn
                        .signal_state
                        .restore_mask();
                    if kill(getpid(), SIGPIPE) == -1 {
                        crate::platform::libc_bindings::_exit(81);
                    }
                    crate::platform::libc_bindings::_exit(82);
                }
            }
        }
        if pid == -1 {
            signal_mask.restore();
            panic!("fdforkpty failed, errno {}", last_errno());
        }
        let child = OwnedChild::new(pid);
        let file = File::from_raw_fd(master);
        after_fork(pid, master);

        let flags = fcntl(file.as_raw_fd(), F_GETFL);
        assert_ne!(flags, -1, "failed to inspect pane PTY flags, errno {}", last_errno());
        assert_eq!(
            fcntl(file.as_raw_fd(), F_SETFL, flags | O_NONBLOCK),
            0,
            "failed to make pane PTY nonblocking, errno {}",
            last_errno()
        );
        signal_mask.restore();
        (child, file)
    }

    unsafe fn run_in_pty(spawn: PaneSpawnData<'_>) -> PtyResult {
        let (mut child, mut file) = fork_in_pty(spawn, PaneChildAction::Exec, |_, _| {});
        let status = child.wait_exited();
        let deadline = Instant::now() + CHILD_DEADLINE;
        let mut output = Vec::new();
        let mut buffer = [0; 1024];
        loop {
            match file.read(&mut buffer) {
                Ok(0) => break,
                Ok(count) => output.extend_from_slice(&buffer[..count]),
                Err(error) if error.raw_os_error() == Some(EIO) => break,
                Err(error) if error.raw_os_error() == Some(EAGAIN) && Instant::now() < deadline => {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                Err(error) if error.raw_os_error() == Some(EAGAIN) => {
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

    fn exit_code(status: c_int) -> Option<c_int> {
        if status & 0x7f == 0 {
            Some((status >> 8) & 0xff)
        } else {
            None
        }
    }

    fn argc_zero_exec() {
        unsafe {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("_ref/tmp")
                .join(format!("wp3-pane-login-shell-{}", getpid()));
            std::fs::write(&path, b"#!/bin/sh\nprintf argc-zero").expect("failed to write login-shell probe");
            let path_c = CString::new(
                path.as_os_str()
                    .as_bytes(),
            )
            .expect("probe path contains NUL");
            assert_eq!(chmod(path_c.as_ptr(), 0o700), 0, "failed to chmod login-shell probe");
            let argv0 =
                PreparedShellArgv0::prepare(path_c.as_ptr(), true).expect("failed to prepare login argv0");
            assert_eq!(
                CStr::from_ptr(
                    argv0
                        .child_view()
                        .pointer()
                )
                .to_bytes(),
                format!("-wp3-pane-login-shell-{}", getpid()).as_bytes()
            );
            let mut raw = [argv0
                .child_view()
                .pointer()
                .cast_mut()];
            let argv = PreparedArgv::prepare(1, raw.as_mut_ptr()).unwrap();
            let environment = inherited_environment();
            let environment_view = environment.child_view();
            let prepared_path = PreparedExec::prepare_path_for(path_c.as_c_str(), environment_view).unwrap();
            let prepared_exec = PreparedExec::prepare(
                argv.child_view(),
                environment_view,
                &prepared_path,
                CStr::from_ptr(_PATH_BSHELL.as_ptr()),
            )
            .unwrap();
            let spawn = base_spawn(ChildExec::borrowed(&prepared_exec));
            let result = run_in_pty(spawn);
            std::fs::remove_file(path).expect("failed to remove login-shell probe");
            assert_eq!(exit_code(result.status), Some(0));
            assert_eq!(result.output, b"argc-zero");
        }
    }

    fn argc_one_raw_exec() {
        unsafe {
            let parent_environment = parent_environment_snapshot();
            let command =
                CString::new(b"printf 'argc-one-raw-\xff'".as_slice()).expect("raw command contains NUL");
            let argv0 = PreparedShellArgv0::prepare(c"/bin/sh".as_ptr(), false)
                .expect("failed to prepare command argv0");
            let mut raw = [
                argv0
                    .child_view()
                    .pointer()
                    .cast_mut(),
                c"-c"
                    .as_ptr()
                    .cast_mut(),
                command
                    .as_ptr()
                    .cast_mut(),
            ];
            let argv = PreparedArgv::prepare(raw.len() as c_int, raw.as_mut_ptr()).unwrap();
            let environment = inherited_environment();
            let environment_view = environment.child_view();
            let prepared_path =
                PreparedExec::prepare_path_for(CStr::from_ptr(c"/bin/sh".as_ptr()), environment_view).unwrap();
            let prepared_exec = PreparedExec::prepare(
                argv.child_view(),
                environment_view,
                &prepared_path,
                CStr::from_ptr(_PATH_BSHELL.as_ptr()),
            )
            .unwrap();
            let spawn = base_spawn(ChildExec::borrowed(&prepared_exec));
            let result = run_in_pty(spawn);
            assert_eq!(exit_code(result.status), Some(0));
            assert_eq!(result.output, b"argc-one-raw-\xff");
            assert_parent_environment_unchanged(parent_environment);
        }
    }

    fn argc_one_prepared_environment_exec() {
        unsafe {
            let parent_environment = parent_environment_snapshot();
            let mut environment = Environment::default();
            set_environment_entry(&mut environment, b"PANE_PREPARED_RAW", Some(b"prepared-\xff"), false);
            let prepared_environment =
                PreparedEnvironment::prepare(&environment).expect("base pane environment preparation failed");
            let selected_environment = prepared_environment
                .variant(PwdMode::Preserve)
                .expect("pane environment variant preparation failed");
            let argv0 = PreparedShellArgv0::prepare(c"/bin/sh".as_ptr(), false)
                .expect("failed to prepare command argv0");
            let mut raw = [
                argv0
                    .child_view()
                    .pointer()
                    .cast_mut(),
                c"-c"
                    .as_ptr()
                    .cast_mut(),
                c"printf '%s' \"$PANE_PREPARED_RAW\""
                    .as_ptr()
                    .cast_mut(),
            ];
            let argv = PreparedArgv::prepare(raw.len() as c_int, raw.as_mut_ptr()).unwrap();
            let environment_view = selected_environment.child_view();
            let prepared_path =
                PreparedExec::prepare_path_for(CStr::from_ptr(c"/bin/sh".as_ptr()), environment_view).unwrap();
            let prepared_exec = PreparedExec::prepare(
                argv.child_view(),
                environment_view,
                &prepared_path,
                CStr::from_ptr(_PATH_BSHELL.as_ptr()),
            )
            .unwrap();
            let spawn = base_spawn(ChildExec::borrowed(&prepared_exec));

            let result = run_in_pty(spawn);

            assert_eq!(exit_code(result.status), Some(0));
            assert_eq!(result.output, b"prepared-\xff");
            assert_parent_environment_unchanged(parent_environment);
        }
    }

    fn argc_many_raw_exec() {
        unsafe {
            let arguments = [
                CString::new("/bin/sh").unwrap(),
                CString::new("-c").unwrap(),
                CString::new("printf '%s' \"$1\"").unwrap(),
                CString::new("sh").unwrap(),
                CString::new(b"argc-many-raw-\xfe".as_slice()).unwrap(),
            ];
            let mut raw = arguments
                .iter()
                .map(|argument| {
                    argument
                        .as_ptr()
                        .cast_mut()
                })
                .collect::<Vec<_>>();
            let argv = PreparedArgv::prepare(raw.len() as c_int, raw.as_mut_ptr())
                .expect("failed to prepare many argv");
            let environment = inherited_environment();
            let environment_view = environment.child_view();
            let prepared_path =
                PreparedExec::prepare_path_for(CStr::from_ptr(c"/bin/sh".as_ptr()), environment_view).unwrap();
            let prepared_exec = PreparedExec::prepare(
                argv.child_view(),
                environment_view,
                &prepared_path,
                CStr::from_ptr(_PATH_BSHELL.as_ptr()),
            )
            .unwrap();
            let spawn = base_spawn(ChildExec::borrowed(&prepared_exec));
            let result = run_in_pty(spawn);
            assert_eq!(exit_code(result.status), Some(0));
            assert_eq!(result.output, b"argc-many-raw-\xfe");
        }
    }

    fn termios_and_signal_exec() {
        unsafe {
            install_ignored_signal_fixture();
            assert_eq!(
                crate::platform::libc_bindings::setenv(c"SOMA_PANE_EXEC_PROBE".as_ptr(), c"1".as_ptr(), 1),
                0
            );
            let executable = std::env::current_exe().expect("missing probe executable");
            let executable = CString::new(
                executable
                    .as_os_str()
                    .as_bytes(),
            )
            .expect("probe executable path contains NUL");
            let test_name = CString::new(CHILD_TEST).unwrap();
            let arguments = [
                executable,
                CString::new("--exact").unwrap(),
                test_name,
                CString::new("--nocapture").unwrap(),
                CString::new("--test-threads=1").unwrap(),
            ];
            let mut raw = arguments
                .iter()
                .map(|argument| {
                    argument
                        .as_ptr()
                        .cast_mut()
                })
                .collect::<Vec<_>>();
            let argv = PreparedArgv::prepare(raw.len() as c_int, raw.as_mut_ptr())
                .expect("failed to prepare probe argv");
            let environment = inherited_environment();
            let environment_view = environment.child_view();
            let prepared_path = PreparedExec::prepare_path(argv.child_view(), environment_view).unwrap();
            let prepared_exec = PreparedExec::prepare(
                argv.child_view(),
                environment_view,
                &prepared_path,
                CStr::from_ptr(_PATH_BSHELL.as_ptr()),
            )
            .unwrap();
            let mut spawn = base_spawn(ChildExec::borrowed(&prepared_exec));
            spawn.session_cc = Some([0; 32]);
            spawn.backspace = 0x7f;
            let mut empty_mask = sigset_t {
                __val: [0; 16],
            };
            let mut original_mask = sigset_t {
                __val: [0; 16],
            };
            assert_eq!(sigemptyset(&raw mut empty_mask), 0);
            assert_eq!(sigprocmask(SIG_SETMASK, &empty_mask, &raw mut original_mask), 0);
            let result = run_in_pty(spawn);
            assert_eq!(sigprocmask(SIG_SETMASK, &original_mask, ptr::null_mut()), 0);
            assert_eq!(exit_code(result.status), Some(0), "probe output: {:?}", result.output);
        }
    }

    fn sigpipe_is_reset_before_exec() {
        unsafe {
            install_ignored_signal_fixture();
            let spawn = base_spawn(ChildExec::failed());
            let (mut child, _pty) = fork_in_pty(spawn, PaneChildAction::ProbeSigpipe, |_, _| {});
            let status = child.wait_exited();
            assert_eq!(status & 0x7f, SIGPIPE, "SIGPIPE pre-exec probe status {status:#x}");
        }
    }

    unsafe fn install_ignored_signal_fixture() {
        let ignored = std::mem::transmute::<intptr_t, __sighandler_t>(1);
        let action = sigaction {
            __sigaction_handler: sigaction_handler {
                sa_handler: ignored,
            },
            sa_mask: __sigset_t {
                __val: [0; 16],
            },
            sa_flags: SA_RESTART,
            sa_restorer: None,
        };
        for signal in EXPECTED_RESET_SIGNALS
            .into_iter()
            .chain([SIGTTIN, SIGTTOU])
        {
            if signal != SIGCHLD {
                assert_eq!(libc_sigaction(signal, &action, ptr::null_mut()), 0);
            }
        }
    }

    fn verify_exec_probe() {
        unsafe {
            let mut now = std::mem::zeroed::<crate::platform::libc_bindings::termios>();
            assert_eq!(crate::platform::libc_bindings::tcgetattr(0, &raw mut now), 0);
            assert_ne!(now.c_iflag & IUTF8 as crate::platform::libc_bindings::tcflag_t, 0);
            for (index, value) in now
                .c_cc
                .into_iter()
                .enumerate()
            {
                let expected = if index == VERASE as usize { 0x7f } else { 0 };
                assert_eq!(value, expected, "unexpected c_cc[{index}]");
            }

            for signal in EXPECTED_RESET_SIGNALS {
                // Rust's test runtime installs SIG_IGN for SIGPIPE during exec startup.
                if signal == SIGPIPE {
                    continue;
                }
                let mut action = std::mem::zeroed::<sigaction>();
                assert_eq!(libc_sigaction(signal, ptr::null(), &raw mut action), 0);
                assert_eq!(
                    std::mem::transmute::<__sighandler_t, intptr_t>(
                        action
                            .__sigaction_handler
                            .sa_handler
                    ),
                    std::mem::transmute::<__sighandler_t, intptr_t>(SIG_DFL),
                    "signal {signal} was not reset"
                );
            }
            for signal in [SIGTTIN, SIGTTOU] {
                let mut action = std::mem::zeroed::<sigaction>();
                assert_eq!(libc_sigaction(signal, ptr::null(), &raw mut action), 0);
                assert_eq!(
                    std::mem::transmute::<__sighandler_t, intptr_t>(
                        action
                            .__sigaction_handler
                            .sa_handler
                    ),
                    1,
                    "signal {signal} was unexpectedly reset"
                );
            }
            let mut mask = sigset_t {
                __val: [0; 16],
            };
            assert_eq!(sigprocmask(SIG_SETMASK, ptr::null(), &raw mut mask), 0);
            let mut empty = sigset_t {
                __val: [0; 16],
            };
            assert_eq!(sigemptyset(&raw mut empty), 0);
            assert_eq!(mask.__val, empty.__val, "child signal mask was not restored");
        }
    }

    fn preparation_failures_exit_one() {
        unsafe {
            let parent_environment = parent_environment_snapshot();
            let mut environment = Environment::default();
            set_environment_entry(&mut environment, b"PANE_OOM", Some(b"selected"), false);
            let prepared_environment =
                PreparedEnvironment::prepare(&environment).expect("base pane environment preparation failed");
            fail_preparation_allocation_at(0);
            let selected_environment = prepared_environment
                .variant(PwdMode::Set(c"/".as_ptr()))
                .ok();
            let environment_allocations = preparation_allocation_count();
            clear_preparation_allocation_failure();
            assert!(selected_environment.is_none(), "selected environment OOM was not injected");
            assert_eq!(environment_allocations, 1);
            let environment_failure = base_spawn(ChildExec::failed());
            assert_async_exit_one(environment_failure);

            let arguments = [CString::new("/bin/sh").unwrap(), CString::new("-c").unwrap()];
            let mut raw = arguments
                .iter()
                .map(|argument| {
                    argument
                        .as_ptr()
                        .cast_mut()
                })
                .collect::<Vec<_>>();
            fail_preparation_allocation_at(0);
            let prepared_argv = PreparedArgv::prepare(raw.len() as c_int, raw.as_mut_ptr()).ok();
            let argv_allocations = preparation_allocation_count();
            clear_preparation_allocation_failure();
            assert!(prepared_argv.is_none(), "argv OOM was not injected");
            assert_eq!(argv_allocations, 1);
            let argv_failure = base_spawn(ChildExec::failed());
            assert_async_exit_one(argv_failure);

            fail_preparation_allocation_at(0);
            let prepared_argv0 = PreparedShellArgv0::prepare(c"/bin/sh".as_ptr(), false).ok();
            let argv0_allocations = preparation_allocation_count();
            clear_preparation_allocation_failure();
            assert!(prepared_argv0.is_none(), "command argv0 OOM was not injected");
            assert_eq!(argv0_allocations, 1);
            let single_argv0_failure = base_spawn(ChildExec::failed());
            assert_async_exit_one(single_argv0_failure);

            fail_preparation_allocation_at(0);
            let prepared_login_argv0 = PreparedShellArgv0::prepare(c"/bin/sh".as_ptr(), true).ok();
            let login_argv0_allocations = preparation_allocation_count();
            clear_preparation_allocation_failure();
            assert!(prepared_login_argv0.is_none(), "login argv0 OOM was not injected");
            assert_eq!(login_argv0_allocations, 1);
            let login_argv0_failure = base_spawn(ChildExec::failed());
            assert_async_exit_one(login_argv0_failure);

            assert_parent_environment_unchanged(parent_environment);
        }
    }

    fn postfork_unwind_and_timeout_cleanup() {
        unsafe {
            let argv0 = PreparedShellArgv0::prepare(c"/bin/sh".as_ptr(), false)
                .expect("failed to prepare cleanup-control argv0");
            let mut raw = [
                argv0
                    .child_view()
                    .pointer()
                    .cast_mut(),
                c"-c"
                    .as_ptr()
                    .cast_mut(),
                c"read release"
                    .as_ptr()
                    .cast_mut(),
            ];
            let argv = PreparedArgv::prepare(raw.len() as c_int, raw.as_mut_ptr()).unwrap();
            let environment = inherited_environment();
            let environment_view = environment.child_view();
            let prepared_path =
                PreparedExec::prepare_path_for(CStr::from_ptr(c"/bin/sh".as_ptr()), environment_view).unwrap();
            let prepared_exec = PreparedExec::prepare(
                argv.child_view(),
                environment_view,
                &prepared_path,
                CStr::from_ptr(_PATH_BSHELL.as_ptr()),
            )
            .unwrap();
            let spawn = base_spawn(ChildExec::borrowed(&prepared_exec));
            let original_mask = current_signal_mask();
            let original_allocator_state = fork_allocator_trap_state();

            let enabled_parent_allowed_state = {
                let _allocator_trap = ForkAllocatorTrapGuard::enable();
                let state = fork_allocator_trap_state();
                assert_eq!(state, (true, getpid() as usize));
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
            assert_eq!(current_signal_mask().__val, original_mask.__val);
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
            assert_eq!(current_signal_mask().__val, original_mask.__val);
            assert_eq!(fork_allocator_trap_state(), original_allocator_state);

            let allocation_probe = Box::new(1u8);
            assert_eq!(*allocation_probe, 1, "parent allocation failed after cleanup");
        }
    }

    unsafe fn current_signal_mask() -> sigset_t {
        let mut mask = sigset_t {
            __val: [0; 16],
        };
        assert_eq!(sigprocmask(SIG_SETMASK, ptr::null(), &raw mut mask), 0);
        mask
    }

    unsafe fn assert_process_cleaned((pid, fd): (c_int, c_int)) {
        assert!(pid > 0, "cleanup control did not observe a child");
        assert!(fd >= 0, "cleanup control did not observe a PTY");
        let _fallback_child = OwnedChild::new(pid);
        let mut status = 0;
        let result = waitpid(pid, &raw mut status, WNOHANG);
        let errno = last_errno();
        assert_eq!(result, -1, "child {pid} remained waitable after unwind: {status:#x}");
        assert_eq!(errno, ECHILD, "waitpid({pid}) failed with errno {errno}");
        assert_eq!(fcntl(fd, F_GETFL), -1, "PTY fd {fd} remained open after unwind");
        assert_eq!(last_errno(), EBADF, "PTY fd {fd} failed with unexpected errno");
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

    unsafe fn assert_async_exit_one(spawn: PaneSpawnData<'_>) {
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
