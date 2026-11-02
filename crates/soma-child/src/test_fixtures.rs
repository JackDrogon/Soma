#![allow(unsafe_code, reason = "audited OS boundary; every unsafe block carries `// SAFETY:`")]
#![allow(
    clippy::multiple_unsafe_ops_per_block,
    reason = "fork and exec sequences share one async-signal-safety argument per block"
)]

use std::time::Duration;
use std::{env, ffi, io, process, ptr};

use nix::libc;
use nix::sys::signal::{SaFlags, SigAction, SigHandler, SigSet, Signal};
use nix::unistd::{ForkResult, fork};
use rustix::process as rustix_process;
use rustix::process::{Pid, Resource};
use soma_environ::environment::Environment;
use soma_test_harness::child_test::ChildTest;
use soma_test_harness::fork::OwnedChild;
use soma_test_harness::{allocator, child_test};

use crate::child_envp::ChildEnvp;
use crate::exec::_exit;
use crate::exec_signal_state::ExecSignalState;
use crate::exec_string::ExecString;
use crate::pipe_spawn::{PipeSpawnData, pipe_child_exec};

const CHILD_TEST: &str = "pipe_spawn::tests::process_spawn_contract_child";
pub(crate) const EXPECTED_RESET_SIGNALS: [Signal; 11] = [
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

pub(crate) fn last_errno() -> i32 {
    io::Error::last_os_error()
        .raw_os_error()
        .unwrap()
}

/// Reruns one spawn case in a private child process, so fork probes never touch the test harness's threads.
pub(crate) fn private_child(case: &str) -> process::ExitStatus {
    let working_directory = child_test::repo_root().join("_ref/tmp");
    assert!(working_directory.is_dir(), "missing private child working directory");

    eprintln!("[wp3 pipe] case={case} phase=launch");
    let mut child = ChildTest::new(CHILD_TEST)
        .no_core_dumps()
        .timeout(Duration::from_secs(5))
        .current_dir(&working_directory);
    child = child.env("SOMA_PROCESS_SPAWN_CASE", case);
    if case == "wp2d-candidate" {
        // Configure the isolated process before it starts any Rust threads.
        let root = working_directory.join(format!("wp2d-exec-conformance-{}", process::id()));
        child = child
            .env("PATH", root.join("caller-bin"))
            .env("SOMA_EXEC_FIXTURE_ROOT", root);
    }
    let output = child.output();
    eprintln!("{}", String::from_utf8_lossy(&output.stdout));
    eprintln!("{}", String::from_utf8_lossy(&output.stderr));
    let status = output.status;
    eprintln!("[wp3 pipe] case={case} phase=complete status={status}");
    status
}

// nix cannot query a disposition without replacing it. Keep the libc query
// together with installation so the fixture never fabricates a handler pointer.
pub(crate) fn signal_action(signal: Signal, action: Option<&SigAction>) -> io::Result<(libc::sigaction, bool)> {
    let action = action
        .copied()
        .map(libc::sigaction::from);
    let default = SigAction::new(SigHandler::SigDfl, SaFlags::empty(), SigSet::empty());
    let mut previous = libc::sigaction::from(default);
    // SAFETY: initialized action storage stays live; callers only install
    // SigIgn/SigDfl, never a Rust handler. Querying with null changes nothing.
    // The fixed Linux signal range includes real-time signals absent from nix::Signal.
    unsafe {
        let result = libc::sigaction(
            signal as i32,
            action
                .as_ref()
                .map_or(ptr::null(), ptr::from_ref),
            &mut previous,
        );
        if result != 0 {
            return Err(io::Error::last_os_error());
        }
        let mask_empty = (1..=64).all(|signum| libc::sigismember(&previous.sa_mask, signum) == 0);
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
        if action.sa_sigaction != libc::SIG_DFL {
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
        if action.sa_sigaction != libc::SIG_IGN {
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

pub(crate) enum ForkChildAction<'a> {
    Pipe {
        spawn: &'a PipeSpawnData<'a>,
        fail_open: bool,
        cwd: Option<&'a ExecString>,
    },
    SignalState {
        signal_state: &'a ExecSignalState,
        expected_mask: &'a SigSet,
    },
}

// Both child paths share the same fork/exec safety and allocator contract.
pub(crate) fn fork_test_child(action: ForkChildAction<'_>) -> OwnedChild {
    // SAFETY: parent-owned preparations remain live until the child exits.
    // The child only runs allocation-free, async-signal-safe probes/trampolines
    // and always execs or _exits, without returning to Rust or running Drop.
    let pid = unsafe {
        match fork() {
            Ok(ForkResult::Parent {
                child,
            }) => Ok(Pid::from_raw(child.as_raw()).expect("fork returned a nonzero child PID")),
            Ok(ForkResult::Child) => {
                allocator::forbid_child_allocations();
                match action {
                    ForkChildAction::Pipe {
                        spawn,
                        fail_open,
                        cwd,
                    } => {
                        if let Some(cwd) = cwd
                            && cwd
                                .chdir()
                                .is_err()
                        {
                            _exit(1);
                        }
                        if fail_open {
                            // Force EMFILE at the real /dev/null open boundary, without fabricating an FD.
                            let limit = rustix_process::Rlimit {
                                current: Some(0),
                                maximum: Some(0),
                            };
                            if rustix_process::setrlimit(Resource::Nofile, limit).is_err() {
                                _exit(82);
                            }
                        }
                        pipe_child_exec(spawn)
                    }
                    ForkChildAction::SignalState {
                        signal_state,
                        expected_mask,
                    } => {
                        use rustix::process::Signal;

                        signal_state.reset_dispositions();
                        signal_state.restore_mask();
                        let result = inspect_exec_signal_state(expected_mask);
                        let pid = Pid::from_raw(process::id() as i32).expect("current process PID is nonzero");
                        if rustix_process::kill_process(pid, Signal::STOP).is_err() {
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
    OwnedChild::new(pid.as_raw_pid())
}

pub(crate) fn environment_entries(view: ChildEnvp<'_>) -> Vec<Vec<u8>> {
    // Check the actual OS table against its backing storage without dereferencing it.
    let pointers = view.pointers();
    let mut entries = Vec::new();
    for (index, bytes) in view
        .entries()
        .enumerate()
    {
        assert_eq!(bytes.last(), Some(&0), "prepared environment entry has no terminal NUL");
        let entry = &bytes[..bytes.len() - 1];
        assert!(!entry.contains(&0), "prepared environment entry contains an interior NUL");
        assert_eq!(pointers[index], bytes.as_ptr(), "environment pointer does not match its backing");
        entries.push(entry.to_vec());
    }
    assert_eq!(pointers.len(), entries.len() + 1);
    assert!(pointers[entries.len()].is_null());
    entries
}

pub(crate) fn parent_environment_snapshot() -> Vec<(ffi::OsString, ffi::OsString)> {
    env::vars_os().collect()
}

pub(crate) fn assert_parent_environment_unchanged(before: Vec<(ffi::OsString, ffi::OsString)>) {
    assert_eq!(env::vars_os().collect::<Vec<_>>(), before, "parent environment changed");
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
