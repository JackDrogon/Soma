//! A program on its own terminal: the PTY fork and the post-fork child trampoline. Production unsafety is the fork,
//! termios setup, signal dispositions/mask, inherited descriptor closure, exec and `_exit`.
#![allow(unsafe_code, reason = "audited OS boundary; every unsafe block carries `// SAFETY:`")]
#![allow(
    clippy::multiple_unsafe_ops_per_block,
    reason = "fork and exec sequences share one async-signal-safety argument per block"
)]
#![deny(unused_must_use)]

use std::io;
use std::os::fd::OwnedFd;

use nix::unistd::{ForkResult, fork};
use rustix::stdio::stdin;
use rustix::termios::{InputModes, OptionalActions, SpecialCodeIndex, Termios, Winsize, tcgetattr};
use soma_platform::close_from;
use soma_platform::pty::open_pty;
use soma_platform::termios::apply_termios;
#[cfg(feature = "usdt-probes")]
use soma_runtime::trace;

use crate::exec::_exit;
use crate::exec_signal_state::ExecSignalState;
use crate::prepared_exec::ChildExec;
#[cfg(feature = "usdt-probes")]
use crate::spawn_probe;

/// Immutable child-side views prepared by the fork parent for a pane's PTY exec trampoline.
/// Borrows exec tables and optional saved session control characters; it owns no PID or descriptor.
/// The parent keeps the PTY master and records the child PID for the server reaper, while the child
/// uses its inherited storage only until exec or `_exit`, without running preparation owners' Drop.
#[derive(Clone, Copy)]
pub struct PtySpawnData<'a> {
    /// Frozen executable, argv and envp views whose parent-owned storage must outlive fork.
    pub exec: ChildExec<'a>,
    /// Saved session control characters to copy into PTY settings, or `None` to keep its defaults.
    pub session_termios: Option<&'a Termios>,
    /// Erase character byte installed as the child's terminal VERASE setting.
    pub backspace: u8,
    /// Prepared default dispositions and saved mask applied before the child execs.
    pub signal_state: ExecSignalState,
}

/// Runs the pane child from its installed PTY to `exec` (or `_exit`).
/// Child-side port of `spawn_pane()`: reads PTY termios, optionally copies session control characters,
/// applies the prepared erase byte and forces IUTF8. Then resets signal dispositions,
/// closes inherited descriptors numbered three and above, restores the mask and tries prepared exec.
/// Termios or exec failure exits with status one; descriptor-closure failure aborts the process.
/// Does not reap a PID, release the parent's master, or send a synchronous exec-error report.
///
/// # Safety
/// Call only in the child just forked, after `Pty::login` installed its standard descriptors.
/// Every view in `spawn` must borrow storage the parent prepared before the fork
/// (the child reads its copy-on-write image and never drops it), and the child
/// must make only async-signal-safe calls: it does not allocate, lock or unwind.
#[inline(never)]
unsafe fn pty_child_exec(spawn: &PtySpawnData<'_>) -> ! {
    // SAFETY: Pty::login supplied the child-owned standard descriptors. Borrowed
    // spawn data stays immutable in the child's inherited COW storage. Termios,
    // signal and descriptor calls perform no Rust allocation or locking; every
    // failure _exits or aborts and no preparation owner or descriptor owner runs Drop.
    // Use rustix's constant fd view, not stdio's lazy initialization after fork.
    let stdin = stdin();
    let Ok(mut now) = tcgetattr(stdin) else {
        _exit(1);
    };
    if let Some(session_termios) = spawn.session_termios {
        now.special_codes = session_termios
            .special_codes
            .clone();
    }
    now.special_codes[SpecialCodeIndex::VERASE] = spawn.backspace;
    now.input_modes
        .insert(InputModes::IUTF8);
    if apply_termios(stdin, OptionalActions::Now, &now).is_err() {
        _exit(1);
    }

    spawn
        .signal_state
        .reset_dispositions();
    // SAFETY: only this child's inherited extras are closed; no owner runs Drop before exec/_exit.
    unsafe { close_from::close_from(3) };
    spawn
        .signal_state
        .restore_mask();
    spawn
        .exec
        .exec_in_child();
    _exit(1);
}

/// Opens the PTY and enters the allocation-free child trampoline; only the parent returns owned storage.
/// Marks the attempt with the pane spawn probes: start before the PTY opens, then the child pid or
/// `-1` with the OS error once the parent knows the outcome.
/// The caller blocks signals and keeps every child view alive until fork completes.
/// # Errors
/// Returns PTY/fork OS errors without performing model cleanup or restoring the signal mask.
pub fn fork_pty(size: Winsize, spawn: &PtySpawnData<'_>) -> io::Result<(u32, OwnedFd)> {
    #[cfg(feature = "usdt-probes")]
    trace::spawn_start(|| spawn_probe::PANE);
    let forked = open_and_fork(size, spawn);
    #[cfg(feature = "usdt-probes")]
    trace::spawn_parent(|| match &forked {
        Ok((pid, _)) => (spawn_probe::PANE, pid.cast_signed(), 0),
        Err(error) => (
            spawn_probe::PANE,
            -1,
            error
                .raw_os_error()
                .unwrap_or(0),
        ),
    });
    forked
}

/// The PTY open and fork behind `fork_pty()`, without probes.
fn open_and_fork(size: Winsize, spawn: &PtySpawnData<'_>) -> io::Result<(u32, OwnedFd)> {
    // As with forkpty's null termios argument, only saved control codes are inherited in the child.
    let pty = open_pty(None, Some(size)).map_err(io::Error::from)?;
    // SAFETY: signals are blocked and every child input is prepared. The child only installs its
    // PTY and enters the allocation-free trampoline, which execs or `_exit`s.
    match unsafe { fork() }.map_err(io::Error::from)? {
        // SAFETY: the child reads its COW copy of the parent's prepared storage.
        ForkResult::Child => unsafe {
            if pty
                .login()
                .is_err()
            {
                _exit(1);
            }
            pty_child_exec(spawn)
        },
        ForkResult::Parent {
            child,
        } => {
            let (master, slave) = pty.into_parts();
            drop(slave);
            Ok((
                child
                    .as_raw()
                    .unsigned_abs(),
                master,
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::io::Read;
    use std::os::fd::AsRawFd;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::PermissionsExt;
    use std::time::Instant;
    use std::{any, env, fs, panic, path, process, thread, time};

    use nix::libc;
    use nix::sys::signal::{SaFlags, SigAction, SigHandler, SigSet, SigmaskHow, Signal, raise, sigprocmask};
    use nix::unistd::{ForkResult, fork};
    use rustix::fs::{OFlags, fcntl_getfl, fcntl_setfl};
    use rustix::process::{Pid, WaitOptions};
    use rustix::termios::Winsize;
    use rustix::{io as rustix_io, process as rustix_process};
    use soma_environ::environment::Environment;
    use soma_platform::pty::open_pty;
    use soma_test_harness::allocator::{ForkAllocatorTrapGuard, fork_allocator_trap_state};
    use soma_test_harness::child_test;
    use soma_test_harness::child_test::ChildTest;
    use soma_test_harness::fork::{CHILD_DEADLINE, OwnedChild, SignalMaskGuard};

    use super::*;
    use crate::exec_signal_state::ExecSignalState;
    use crate::prepared_argv::PreparedArgv;
    use crate::prepared_environment::PreparedEnvironment;
    use crate::prepared_exec::{ChildExec, PreparedExec};
    use crate::prepared_shell_argv0::PreparedShellArgv0;
    use crate::process_environment::ProcessEnvironment;
    use crate::test_fixtures::{
        assert_parent_environment_unchanged, parent_environment_snapshot, set_environment_entry,
    };

    const CHILD_TEST: &str = "pty_spawn::tests::pane_contract_child";
    const CONTROL_CODES: [SpecialCodeIndex; 17] = [
        SpecialCodeIndex::VINTR,
        SpecialCodeIndex::VQUIT,
        SpecialCodeIndex::VERASE,
        SpecialCodeIndex::VKILL,
        SpecialCodeIndex::VEOF,
        SpecialCodeIndex::VTIME,
        SpecialCodeIndex::VMIN,
        SpecialCodeIndex::VSWTC,
        SpecialCodeIndex::VSTART,
        SpecialCodeIndex::VSTOP,
        SpecialCodeIndex::VSUSP,
        SpecialCodeIndex::VEOL,
        SpecialCodeIndex::VREPRINT,
        SpecialCodeIndex::VDISCARD,
        SpecialCodeIndex::VWERASE,
        SpecialCodeIndex::VLNEXT,
        SpecialCodeIndex::VEOL2,
    ];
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
        use soma_test_harness::child_test;
        for case in [
            "argc-zero",
            "argc-one-raw",
            "argc-one-prepared-environment",
            "argc-many-raw",
            "termios-signals",
            "sigpipe-pre-exec",
            "cleanup-controls",
        ] {
            let working_directory = child_test::repo_root().join("_ref/tmp");
            assert!(working_directory.is_dir(), "missing private child working directory");

            let child = ChildTest::new(CHILD_TEST)
                .no_core_dumps()
                .current_dir(working_directory)
                .env("SOMA_PANE_SPAWN_CASE", case);
            let output = child.output();
            assert!(
                output
                    .status
                    .success(),
                "private pane case {case} failed: {}\nstdout:\n{}\nstderr:\n{}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }

    #[test]
    fn pane_contract_child() {
        use std::env;
        if env::var_os("SOMA_PANE_EXEC_PROBE").is_some() {
            verify_exec_probe();
            return;
        }
        let Some(case) = env::var_os("SOMA_PANE_SPAWN_CASE") else {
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
            "cleanup-controls" => postfork_unwind_and_timeout_cleanup(),
            unknown => panic!("unknown pane spawn case: {unknown}"),
        }
    }

    fn inherited_environment() -> ProcessEnvironment {
        ProcessEnvironment::capture()
    }

    fn base_spawn<'a>(exec: ChildExec<'a>) -> PtySpawnData<'a> {
        PtySpawnData {
            exec,
            session_termios: None,
            backspace: 0x7f,
            signal_state: ExecSignalState::prepare(SigSet::empty()),
        }
    }

    // The parent owns the master and the child installs the slave before entering its trampoline.
    fn fork_in_pty<F>(mut spawn: PtySpawnData<'_>, action: PaneChildAction, after_fork: F) -> (OwnedChild, File)
    where
        F: FnOnce(i32, i32),
    {
        let child_mask = match action {
            PaneChildAction::Exec => current_signal_mask(),
            PaneChildAction::ProbeSigpipe => SigSet::empty(),
        };
        let mut signal_mask = SignalMaskGuard::block_all();
        spawn.signal_state = ExecSignalState::prepare(child_mask);
        let _allocator_trap = ForkAllocatorTrapGuard::enable();
        let size = Winsize {
            ws_row: 24,
            ws_col: 80,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        let pty = open_pty(None, Some(size)).expect("open pane PTY");
        // SAFETY: fork has no safe API. Child storage stays live and immutable;
        // both child branches only make async-signal-safe calls and never unwind,
        // allocate or drop parent-owned values before exec or _exit.
        let (pid, master) = unsafe {
            match fork().expect("fork failed") {
                ForkResult::Child => {
                    if pty
                        .login()
                        .is_err()
                    {
                        _exit(1);
                    }
                    match action {
                        PaneChildAction::Exec => pty_child_exec(&spawn),
                        PaneChildAction::ProbeSigpipe => {
                            spawn
                                .signal_state
                                .reset_dispositions();
                            spawn
                                .signal_state
                                .restore_mask();
                            if raise(Signal::SIGPIPE).is_err() {
                                libc::_exit(81);
                            }
                            libc::_exit(82);
                        }
                    }
                }
                ForkResult::Parent {
                    child,
                } => {
                    let child = Pid::from_raw(child.as_raw()).expect("fork returned a nonzero child PID");
                    let (master, slave) = pty.into_parts();
                    drop(slave);
                    (child.as_raw_pid(), master)
                }
            }
        };
        let child = OwnedChild::new(pid);
        let file = File::from(master);
        after_fork(pid, file.as_raw_fd());

        let flags = fcntl_getfl(&file).expect("failed to inspect pane PTY flags") | OFlags::NONBLOCK;
        fcntl_setfl(&file, flags).expect("failed to make pane PTY nonblocking");
        signal_mask.restore();
        (child, file)
    }

    fn run_in_pty(spawn: PtySpawnData<'_>) -> PtyResult {
        let original_mask = SigSet::thread_get_mask().expect("failed to read parent mask");
        let (mut child, mut file) = fork_in_pty(spawn, PaneChildAction::Exec, |_, _| {});
        assert_eq!(
            SigSet::thread_get_mask().expect("failed to read restored parent mask"),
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
                Err(error) if error.raw_os_error() == Some(rustix_io::Errno::IO.raw_os_error()) => break,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock && Instant::now() < deadline => {
                    thread::sleep(time::Duration::from_millis(5));
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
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
        let path = child_test::repo_root()
            .join("_ref/tmp")
            .join(format!("wp3-pane-login-shell-{}", process::id()));
        fs::write(&path, b"#!/bin/sh\nprintf argc-zero").expect("failed to write login-shell probe");
        let path_bytes = path
            .as_os_str()
            .as_bytes();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700))
            .expect("failed to chmod login-shell probe");
        let argv0 = PreparedShellArgv0::prepare(path_bytes, true);
        let argv0 = argv0.as_bytes();
        assert_eq!(argv0, format!("-wp3-pane-login-shell-{}", process::id()).as_bytes());
        let argv = PreparedArgv::from_words(&[argv0]);
        let environment = inherited_environment();
        let environment_view = environment.child_view();
        let prepared_path = PreparedExec::prepare_path_for(path_bytes, environment_view);
        let prepared_exec =
            PreparedExec::prepare(argv.child_view(), environment_view, &prepared_path, b"/bin/sh");
        let spawn = base_spawn(ChildExec::borrowed(&prepared_exec));
        let result = run_in_pty(spawn);
        fs::remove_file(path).expect("failed to remove login-shell probe");
        assert_eq!(exit_code(result.status), Some(0));
        assert_eq!(result.output, b"argc-zero");
    }

    fn argc_one_raw_exec() {
        let parent_environment = parent_environment_snapshot();
        let command = b"printf 'argc-one-raw-\xff'";
        let argv0 = PreparedShellArgv0::prepare(b"/bin/sh", false);
        let argv0 = argv0.as_bytes();
        let argv = PreparedArgv::from_words(&[argv0, b"-c", command]);
        let environment = inherited_environment();
        let environment_view = environment.child_view();
        let prepared_path = PreparedExec::prepare_path_for(b"/bin/sh", environment_view);
        let prepared_exec =
            PreparedExec::prepare(argv.child_view(), environment_view, &prepared_path, b"/bin/sh");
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
        let prepared_environment = PreparedEnvironment::prepare(&environment);
        let argv0 = PreparedShellArgv0::prepare(b"/bin/sh", false);
        let argv0 = argv0.as_bytes();
        let argv = PreparedArgv::from_words(&[argv0, b"-c", b"printf '%s' \"$PANE_PREPARED_RAW\""]);
        let environment_view = prepared_environment.child_view();
        let prepared_path = PreparedExec::prepare_path_for(b"/bin/sh", environment_view);
        let prepared_exec =
            PreparedExec::prepare(argv.child_view(), environment_view, &prepared_path, b"/bin/sh");
        let spawn = base_spawn(ChildExec::borrowed(&prepared_exec));

        let result = run_in_pty(spawn);

        assert_eq!(exit_code(result.status), Some(0));
        assert_eq!(result.output, b"prepared-\xff");
        assert_parent_environment_unchanged(parent_environment);
    }

    fn argc_many_raw_exec() {
        let raw_argument = b"argc-many-raw-\xfe";
        let argv = PreparedArgv::from_words(&[b"/bin/sh", b"-c", b"printf '%s' \"$1\"", b"sh", raw_argument]);
        let environment = inherited_environment();
        let environment_view = environment.child_view();
        let prepared_path = PreparedExec::prepare_path_for(b"/bin/sh", environment_view);
        let prepared_exec =
            PreparedExec::prepare(argv.child_view(), environment_view, &prepared_path, b"/bin/sh");
        let spawn = base_spawn(ChildExec::borrowed(&prepared_exec));
        let result = run_in_pty(spawn);
        assert_eq!(exit_code(result.status), Some(0));
        assert_eq!(result.output, b"argc-many-raw-\xfe");
    }

    fn termios_and_signal_exec() {
        install_ignored_signal_fixture();
        let executable = env::current_exe().expect("missing probe executable");
        let executable = executable
            .as_os_str()
            .as_bytes();
        let test_name = CHILD_TEST.as_bytes();
        let argv =
            PreparedArgv::from_words(&[executable, b"--exact", test_name, b"--nocapture", b"--test-threads=1"]);
        let environment = inherited_environment();
        let environment = environment
            .child_view()
            .with_variable(b"SOMA_PANE_EXEC_PROBE", b"1");
        let environment_view = environment.child_view();
        let prepared_path = PreparedExec::prepare_path_for(executable, environment_view);
        let prepared_exec =
            PreparedExec::prepare(argv.child_view(), environment_view, &prepared_path, b"/bin/sh");
        let mut spawn = base_spawn(ChildExec::borrowed(&prepared_exec));
        let (_master, slave) = open_pty(None, None)
            .unwrap()
            .into_parts();
        let mut settings = tcgetattr(&slave).unwrap();
        settings
            .input_modes
            .remove(InputModes::IUTF8);
        for index in CONTROL_CODES {
            settings.special_codes[index] = 0;
        }
        settings.special_codes[SpecialCodeIndex::VINTR] = 0x13;
        settings.special_codes[SpecialCodeIndex::VERASE] = 0x08;
        spawn.session_termios = Some(&settings);
        spawn.backspace = 0x7f;
        let mut original_mask = SigSet::empty();
        sigprocmask(SigmaskHow::SIG_SETMASK, Some(&SigSet::empty()), Some(&mut original_mask))
            .expect("failed to clear probe mask");
        let result = run_in_pty(spawn);
        sigprocmask(SigmaskHow::SIG_SETMASK, Some(&original_mask), None).expect("failed to restore probe mask");
        child_test::assert_one_test_ran(CHILD_TEST, &result.output, &[]);
        assert_eq!(exit_code(result.status), Some(0), "probe output: {:?}", result.output);
    }

    fn sigpipe_is_reset_before_exec() {
        install_ignored_signal_fixture();
        let argv = PreparedArgv::from_words(&[b"/bin/true"]);
        let environment = inherited_environment();
        let environment_view = environment.child_view();
        let path = PreparedExec::prepare_path_for(b"/bin/true", environment_view);
        let exec = PreparedExec::prepare(argv.child_view(), environment_view, &path, b"/bin/sh");
        let spawn = base_spawn(ChildExec::borrowed(&exec));
        let (mut child, _pty) = fork_in_pty(spawn, PaneChildAction::ProbeSigpipe, |_, _| {});
        let status = child.wait_exited();
        {
            use rustix::process::Signal;

            assert_eq!(status & 0x7f, Signal::PIPE.as_raw(), "SIGPIPE pre-exec probe status {status:#x}");
        }
    }

    fn install_ignored_signal_fixture() {
        let action = SigAction::new(SigHandler::SigIgn, SaFlags::SA_RESTART, SigSet::empty());
        let signals = EXPECTED_RESET_SIGNALS
            .into_iter()
            .chain([Signal::SIGTTIN, Signal::SIGTTOU]);
        let signals: Vec<_> = signals
            .filter(|signal| *signal != Signal::SIGCHLD)
            .collect();
        use soma_platform::signal_disposition::set_signal_dispositions;
        set_signal_dispositions(&signals, &action);
        let (ignored, caught) = signal_disposition_masks();
        for signal in signals {
            let bit = 1u64 << (signal as u32 - 1);
            assert_ne!(ignored & bit, 0, "signal {signal} was not ignored by the fixture");
            assert_eq!(caught & bit, 0, "signal {signal} retained a handler in the fixture");
        }
    }

    fn verify_exec_probe() {
        let tty_name = fs::read_link("/proc/self/fd/0").expect("pane tty name");
        assert_eq!(tty_name.parent(), Some(path::Path::new("/dev/pts")));
        let terminal_number = tty_name
            .file_name()
            .unwrap()
            .as_bytes();
        assert!(
            terminal_number
                .iter()
                .all(u8::is_ascii_digit),
            "pane tty name: {tty_name:?}"
        );
        for descriptor in [1, 2] {
            assert_eq!(
                fs::read_link(format!("/proc/self/fd/{descriptor}")).unwrap(),
                tty_name,
                "pane standard descriptors must share the slave"
            );
        }
        let now = tcgetattr(io::stdin()).expect("failed to read child termios");
        assert!(
            now.input_modes
                .contains(InputModes::IUTF8),
            "pane forces IUTF8 even when the saved session modes omit it"
        );
        for index in CONTROL_CODES {
            let expected = if index == SpecialCodeIndex::VERASE {
                0x7f
            } else if index == SpecialCodeIndex::VINTR {
                0x13
            } else {
                0
            };
            assert_eq!(now.special_codes[index], expected, "unexpected control code {index:?}");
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
        let status = fs::read_to_string("/proc/self/status").expect("failed to read signal dispositions");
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

    fn postfork_unwind_and_timeout_cleanup() {
        let argv0 = PreparedShellArgv0::prepare(b"/bin/sh", false);
        let argv0 = argv0.as_bytes();
        let argv = PreparedArgv::from_words(&[argv0, b"-c", b"read release"]);
        let environment = inherited_environment();
        let environment_view = environment.child_view();
        let prepared_path = PreparedExec::prepare_path_for(b"/bin/sh", environment_view);
        let prepared_exec =
            PreparedExec::prepare(argv.child_view(), environment_view, &prepared_path, b"/bin/sh");
        let spawn = base_spawn(ChildExec::borrowed(&prepared_exec));
        let original_mask = current_signal_mask();
        let original_allocator_state = fork_allocator_trap_state();

        let enabled_parent_allowed_state = {
            let _allocator_trap = ForkAllocatorTrapGuard::enable();
            let state = fork_allocator_trap_state();
            assert_eq!(state, (true, process::id() as usize));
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
        let unwind = panic::catch_unwind(panic::AssertUnwindSafe(|| {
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
        let timeout = panic::catch_unwind(panic::AssertUnwindSafe(|| {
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
        let error = rustix_process::waitpid(Pid::from_raw(pid), WaitOptions::NOHANG)
            .map_err(io::Error::from)
            .expect_err("child remained waitable after unwind");
        assert_eq!(
            error.raw_os_error(),
            Some(rustix_io::Errno::CHILD.raw_os_error()),
            "child {pid} was not reaped"
        );
        // A closed fd cannot become a BorrowedFd; observe the Linux fd table instead.
        let error = fs::symlink_metadata(format!("/proc/self/fd/{fd}"))
            .expect_err("PTY descriptor remained open after unwind");
        assert_eq!(error.kind(), io::ErrorKind::NotFound, "PTY fd {fd} failed with unexpected error");
    }

    fn panic_message(payload: Box<dyn any::Any + Send>) -> String {
        match payload.downcast::<String>() {
            Ok(message) => *message,
            Err(payload) => match payload.downcast::<&'static str>() {
                Ok(message) => (*message).to_owned(),
                Err(_) => "non-string panic payload".to_owned(),
            },
        }
    }
}
