//! A shell command run as `shell -c command` on a socket pair or its own terminal, with tmux `job_run()`'s
//! cwd fallback. Production unsafety is the fork, descriptor wiring, signal reset, exec and `_exit`.
#![allow(unsafe_code, reason = "audited OS boundary; every unsafe block carries `// SAFETY:`")]
#![allow(
    clippy::multiple_unsafe_ops_per_block,
    reason = "fork and exec sequences share one async-signal-safety argument per block"
)]

use std::os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream as StdUnixStream;
use std::{io, mem, result};

use nix::unistd;
use nix::unistd::ForkResult;
use rustix::fs::{Mode, OFlags, open};
use rustix::io as rustix_io;
use rustix::process::chdir;
use rustix::stdio::{dup2_stderr, dup2_stdin, dup2_stdout};
use rustix::termios::Winsize;
use soma_environ::environment::Environment;
use soma_error::error::{ProcessError, Result};
use soma_log::log_bytes::LogBytes;
use soma_platform::close_from;
use soma_platform::pty::open_pty;
use soma_platform::shell::shell_argv0;
#[cfg(feature = "usdt-probes")]
use soma_runtime::trace;
use soma_text::c_string::c_string_bytes;

use crate::exec::_exit;
use crate::exec_signal_state::ExecSignalState;
use crate::exec_string::ExecString;
use crate::prepared_argv::{ChildArgv, PreparedArgv};
use crate::prepared_environment::{PreparedEnvironment, PreparedEnvironmentVariant};
use crate::prepared_exec::{ChildExec, PreparedExec, PreparedPath};
#[cfg(feature = "usdt-probes")]
use crate::spawn_probe;

/// How the command's standard streams reach the parent.
#[derive(Clone, Copy)]
pub enum ShellStdio {
    /// One end of a socket pair on stdin and stdout; stderr joins it or goes to `/dev/null`.
    Socket {
        /// Whether stderr shares the socket instead of being discarded.
        show_stderr: bool,
    },
    /// A new terminal of this size, which becomes the command's controlling terminal.
    Pty(Winsize),
}

/// A shell command to run; every borrow is copied into parent-side exec tables before fork.
pub struct ShellCommand<'a> {
    /// Raw command bytes passed as the shell's `-c` argument, truncated at the first NUL.
    pub command: &'a [u8],
    /// The validated shell that runs the command.
    pub shell: &'a [u8],
    /// Requested working directory; on failure the child falls back to `home`, then `/`.
    pub cwd: Option<&'a [u8]>,
    /// Fallback working directory, consulted only when `cwd` is given and unusable.
    pub home: Option<&'a [u8]>,
    /// The child's environment before PWD and SHELL are applied.
    pub environment: &'a Environment,
    /// Whether the child's SHELL is replaced with `shell`, after PWD (tmux's `JOB_DEFAULTSHELL`).
    pub set_shell: bool,
}

impl ShellCommand<'_> {
    /// The command as the shell receives it, without the bytes after the first NUL.
    pub fn command_text(&self) -> &[u8] {
        c_string_bytes(self.command)
    }
}

/// Starts the command and returns its pid with the parent's end: the socket, or the terminal's master.
/// The signal mask is blocked across fork and restored on every parent exit.
///
/// # Errors
/// Socket-pair and fork failures; a terminal that cannot be allocated yields `Ok(None)`.
/// Exec failure is asynchronous: the child exits 1.
pub fn spawn_shell(spawn: &ShellCommand<'_>, stdio: ShellStdio) -> Result<Option<(u32, OwnedFd)>> {
    // Step 1: freeze every string and exec table in the parent; the child must never allocate.
    let argv0 = shell_argv0(spawn.shell, false);
    let cwd_image = spawn
        .cwd
        .map(ExecString::new);
    let cwd = cwd_image.as_ref();
    let prepared_argv = PreparedArgv::from_words(&[&argv0, b"-c", spawn.command]);
    let argv_view = prepared_argv.child_view();
    let home_image = spawn
        .home
        .map(ExecString::new);
    let home = home_image.as_ref();

    let prepared_environment = PreparedEnvironment::prepare(spawn.environment);
    let (preserve_env, requested_env, home_env, root_env) =
        environment_variants(&prepared_environment, cwd, home, spawn.shell, spawn.set_shell);
    let shell_fallback = b"/bin/sh";
    let (preserve_path, requested_path, home_path, root_path) =
        path_variants(spawn.shell, &preserve_env, requested_env.as_ref(), home_env.as_ref(), root_env.as_ref());
    let preserve_exec =
        PreparedExec::prepare(argv_view, preserve_env.child_view(), &preserve_path, shell_fallback);
    let requested_exec =
        prepare_optional_exec(argv_view, requested_env.as_ref(), requested_path.as_ref(), shell_fallback);
    let home_exec = prepare_optional_exec(argv_view, home_env.as_ref(), home_path.as_ref(), shell_fallback);
    let root_exec = prepare_optional_exec(argv_view, root_env.as_ref(), root_path.as_ref(), shell_fallback);
    // A missing cwd branch cannot be selected; reuse preserve rather than prepare unused tables.
    let environments =
        environment_candidates(&preserve_exec, requested_exec.as_ref(), home_exec.as_ref(), root_exec.as_ref());

    // Step 2: fork with those owners still live.
    spawn_prepared(spawn.command, spawn.shell, cwd, ChildPath::borrowed(home), environments, stdio)
}

/// Prepares one possible child cwd environment without changing its base snapshot.
/// PWD changes first; a replaced SHELL then follows, matching the child-side order in `job_run()`.
/// An unchanged variant borrows the base owner.
fn environment_variant<'a>(
    environment: &'a PreparedEnvironment,
    pwd: Option<&[u8]>,
    shell: &[u8],
    set_shell: bool,
) -> PreparedEnvironmentVariant<'a> {
    let base = match pwd {
        Some(pwd) => environment.with_pwd(pwd),
        None => PreparedEnvironmentVariant::Borrowed(environment),
    };
    if !set_shell {
        return base;
    }
    base.child_view()
        .with_variable(b"SHELL", shell)
}

/// Prepares only reachable cwd outcomes without changing the base environment.
fn environment_variants<'a>(
    prepared_environment: &'a PreparedEnvironment,
    cwd: Option<&ExecString>,
    home: Option<&ExecString>,
    shell: &[u8],
    set_shell: bool,
) -> (
    PreparedEnvironmentVariant<'a>,
    Option<PreparedEnvironmentVariant<'a>>,
    Option<PreparedEnvironmentVariant<'a>>,
    Option<PreparedEnvironmentVariant<'a>>,
) {
    let cwd = cwd.map(ExecString::as_bytes);
    let home = home.map(ExecString::as_bytes);
    let preserve_env = environment_variant(prepared_environment, None, shell, set_shell);
    let requested_env = if cwd.is_some() {
        Some(environment_variant(prepared_environment, cwd, shell, set_shell))
    } else {
        None
    };
    let home_env = if cwd.is_some() && home.is_some() {
        Some(environment_variant(prepared_environment, home, shell, set_shell))
    } else {
        None
    };
    let root_env = if cwd.is_some() {
        Some(environment_variant(prepared_environment, Some(b"/"), shell, set_shell))
    } else {
        None
    };
    (preserve_env, requested_env, home_env, root_env)
}

/// Freezes PATH candidates per reachable environment before any exec table borrows them.
fn path_variants(
    exec_program: &[u8],
    preserve_env: &PreparedEnvironmentVariant<'_>,
    requested_env: Option<&PreparedEnvironmentVariant<'_>>,
    home_env: Option<&PreparedEnvironmentVariant<'_>>,
    root_env: Option<&PreparedEnvironmentVariant<'_>>,
) -> (PreparedPath, Option<PreparedPath>, Option<PreparedPath>, Option<PreparedPath>) {
    let preserve_path = PreparedExec::prepare_path_for(exec_program, preserve_env.child_view());
    let requested_path = requested_env.map(|env| PreparedExec::prepare_path_for(exec_program, env.child_view()));
    let home_path = home_env.map(|env| PreparedExec::prepare_path_for(exec_program, env.child_view()));
    let root_path = root_env.map(|env| PreparedExec::prepare_path_for(exec_program, env.child_view()));
    (preserve_path, requested_path, home_path, root_path)
}

/// Prepares an exec table only for a reachable cwd branch whose environment and PATH both exist.
/// The returned table borrows the frozen parent owners through child exec or `_exit`.
fn prepare_optional_exec<'a>(
    argv: ChildArgv<'a>,
    environment: Option<&'a PreparedEnvironmentVariant<'_>>,
    path: Option<&'a PreparedPath>,
    shell: &[u8],
) -> Option<PreparedExec<'a>> {
    let (Some(environment), Some(path)) = (environment, path) else {
        return None;
    };
    Some(PreparedExec::prepare(argv, environment.child_view(), path, shell))
}

/// Borrows the cwd-specific exec owners for child selection; unreachable branches reuse the preserve view.
fn environment_candidates<'a>(
    preserve: &'a PreparedExec<'a>,
    requested: Option<&'a PreparedExec<'a>>,
    home: Option<&'a PreparedExec<'a>>,
    root: Option<&'a PreparedExec<'a>>,
) -> EnvironmentCandidates<'a> {
    EnvironmentCandidates {
        preserve: ChildExec::borrowed(preserve),
        requested: ChildExec::borrowed(requested.unwrap_or(preserve)),
        home: ChildExec::borrowed(home.unwrap_or(preserve)),
        root: ChildExec::borrowed(root.unwrap_or(preserve)),
    }
}

/// Child bootstrap inputs borrowing parent-owned descriptors, cwd strings and exec storage.
/// Owners remain live through fork; the child must terminate with exec or `_exit`, never Drop.
struct ShellSpawnData<'a> {
    signal_state: ExecSignalState,
    sockets: Option<[BorrowedFd<'a>; 2]>,
    show_stderr: bool,
    cwd: ChildPath<'a>,
    home: ChildPath<'a>,
    environments: EnvironmentCandidates<'a>,
}

/// Optional prepared path borrowed from parent-owned storage through child cwd selection.
/// Copying this view does not create an owner that could run Drop after fork.
#[derive(Clone, Copy)]
struct ChildPath<'a> {
    value: Option<&'a ExecString>,
}

impl<'a> ChildPath<'a> {
    /// Borrows an optional parent-owned string without copying its bytes.
    fn borrowed(value: Option<&'a ExecString>) -> Self {
        Self {
            value,
        }
    }
}

/// Prebuilt exec attempts for unchanged cwd, requested cwd, HOME fallback and root fallback.
/// Child cwd selection uses only these borrowed views, never prepares a new environment.
#[derive(Clone, Copy)]
struct EnvironmentCandidates<'a> {
    preserve: ChildExec<'a>,
    requested: ChildExec<'a>,
    home: ChildExec<'a>,
    root: ChildExec<'a>,
}

/// Distinguishes fork failure from terminal setup failure at the OS boundary.
/// The parent restores its signal mask before reporting either outcome.
enum SpawnFailure {
    Fork(io::Error),
    Pty(io::Error),
}

/// Runs the parent-side fork phase with frozen preparation owners still live.
/// # Errors
/// Socket-pair and fork errors propagate after mask restoration; terminal allocation failure yields `Ok(None)`.
fn spawn_prepared(
    command: &[u8],
    shell: &[u8],
    cwd: Option<&ExecString>,
    home: ChildPath<'_>,
    environments: EnvironmentCandidates<'_>,
    stdio: ShellStdio,
) -> Result<Option<(u32, OwnedFd)>> {
    let signal_state = ExecSignalState::block_all();
    #[cfg(feature = "usdt-probes")]
    trace::spawn_start(|| spawn_probe::JOB);
    let sockets = socket_pair(stdio, signal_state)?;
    let spawned = fork_command(signal_state, ChildPath::borrowed(cwd), home, environments, stdio, sockets);
    #[cfg(feature = "usdt-probes")]
    if let Err(error) = &spawned {
        let (SpawnFailure::Fork(error) | SpawnFailure::Pty(error)) = error;
        trace::spawn_parent(|| {
            (
                spawn_probe::JOB,
                -1,
                error
                    .raw_os_error()
                    .expect("job fork OS error"),
            )
        });
    }
    let cwd_log = match cwd {
        None => LogBytes::new(b""),
        Some(cwd) => LogBytes::new(cwd.as_bytes()),
    };
    soma_log::log_debug!(
        "job_run: cmd={}, cwd={}, shell={}",
        LogBytes::new(c_string_bytes(command)),
        cwd_log,
        LogBytes::new(shell)
    );
    let (process_id, descriptor) = match spawned {
        Ok(spawned) => spawned,
        Err(error) => {
            signal_state.restore_mask();
            return match error {
                SpawnFailure::Fork(source) => Err(ProcessError::JobFork {
                    source,
                }
                .into()),
                SpawnFailure::Pty(_source) => Ok(None),
            };
        }
    };
    #[cfg(feature = "usdt-probes")]
    trace::spawn_parent(|| (spawn_probe::JOB, process_id.cast_signed(), 0));
    signal_state.restore_mask();
    Ok(Some((process_id, descriptor)))
}

/// Creates the socket pair only after signals are blocked, preserving the fork-failure trace boundary.
/// # Errors
/// Restores the signal mask before propagating socket-pair failure.
fn socket_pair(stdio: ShellStdio, signal_state: ExecSignalState) -> Result<Option<(OwnedFd, OwnedFd)>> {
    let ShellStdio::Socket {
        ..
    } = stdio
    else {
        return Ok(None);
    };
    match StdUnixStream::pair() {
        Ok((parent, child)) => Ok(Some((parent.into(), child.into()))),
        Err(error) => {
            #[cfg(feature = "usdt-probes")]
            trace::spawn_parent(|| {
                (
                    spawn_probe::JOB,
                    -1,
                    error
                        .raw_os_error()
                        .expect("socketpair OS error"),
                )
            });
            signal_state.restore_mask();
            Err(ProcessError::JobSocketPair {
                source: error,
            }
            .into())
        }
    }
}

/// Forks one socket or terminal child using only frozen bootstrap inputs; only the parent returns.
/// # Errors
/// Separates terminal allocation from fork failure so the parent retains its original error mapping.
fn fork_command(
    signal_state: ExecSignalState,
    cwd: ChildPath<'_>,
    home: ChildPath<'_>,
    environments: EnvironmentCandidates<'_>,
    stdio: ShellStdio,
    sockets: Option<(OwnedFd, OwnedFd)>,
) -> result::Result<(u32, OwnedFd), SpawnFailure> {
    let show_stderr = matches!(
        stdio,
        ShellStdio::Socket {
            show_stderr: true
        }
    );
    // SAFETY: argv, envp, cwd and signal actions are frozen before fork. The
    // child branches immediately enter shell_child_exec, which only performs
    // async-signal-safe calls and execs or _exits without allocation, locks or
    // Drop. The parent alone keeps the terminal master (the child installs the slave
    // as glibc's forkpty does); the socket owners stay live through fork and
    // each unused end closes once.
    unsafe {
        if let Some((parent, child)) = sockets {
            let spawn_data = ShellSpawnData {
                signal_state,
                sockets: Some([parent.as_fd(), child.as_fd()]),
                show_stderr,
                cwd,
                home,
                environments,
            };
            return match unistd::fork() {
                Err(error) => Err(SpawnFailure::Fork(error.into())),
                Ok(ForkResult::Child) => shell_child_exec(&spawn_data),
                Ok(ForkResult::Parent {
                    child: pid,
                }) => {
                    let pid = pid
                        .as_raw()
                        .unsigned_abs();
                    drop(child);
                    Ok((pid, parent))
                }
            };
        }
        let ShellStdio::Pty(size) = stdio else {
            unreachable!("a socket command always has its socket pair")
        };
        let spawn_data = ShellSpawnData {
            signal_state,
            sockets: None,
            show_stderr,
            cwd,
            home,
            environments,
        };
        let pty = open_pty(None, Some(size)).map_err(|error| SpawnFailure::Pty(error.into()))?;
        match unistd::fork() {
            Err(error) => Err(SpawnFailure::Fork(error.into())),
            Ok(ForkResult::Child) => {
                if pty
                    .login()
                    .is_err()
                {
                    _exit(1);
                }
                shell_child_exec(&spawn_data)
            }
            // The parent's slave closes here; the child holds its own.
            Ok(ForkResult::Parent {
                child,
            }) => {
                let child = child
                    .as_raw()
                    .unsigned_abs();
                let (master, slave) = pty.into_parts();
                drop(slave);
                Ok((child, master))
            }
        }
    }
}

/// Called only in the just-forked child with live preparation owners; no allocation,
/// locks or unwinding are permitted. Failed cwd fallbacks or descriptor setup exit 1;
/// exec failure also exits 1 without running parent-owned destructors.
#[inline(never)]
fn shell_child_exec(spawn: &ShellSpawnData<'_>) -> ! {
    // Step 1: restore child signal policy before choosing the cwd-specific frozen environment.
    spawn
        .signal_state
        .reset_dispositions();
    spawn
        .signal_state
        .restore_mask();

    let exec = shell_child_environment(spawn);
    // Step 2: wire standard descriptors and close inherited extras before executing the prepared command.
    // SAFETY: these inherited descriptors are valid until closed after dup2; their
    // owners never run Drop in the child. close and close_from are async-signal-safe.
    unsafe {
        if let Some([parent, child]) = spawn.sockets {
            let mut close_child = true;
            if dup2_stdin(child).is_err() {
                _exit(1);
            }
            close_child = close_child && child.as_raw_fd() != 0;
            if dup2_stdout(child).is_err() {
                _exit(1);
            }
            close_child = close_child && child.as_raw_fd() != 1;
            if spawn.show_stderr {
                if dup2_stderr(child).is_err() {
                    _exit(1);
                }
                close_child = close_child && child.as_raw_fd() != 2;
            } else {
                let Ok(null_fd) = open("/dev/null", OFlags::RDWR, Mode::empty()) else {
                    _exit(1);
                };
                if dup2_stderr(&null_fd).is_err() {
                    _exit(1);
                }
                if null_fd.as_raw_fd() != 2 {
                    drop(null_fd);
                } else {
                    mem::forget(null_fd);
                }
            }
            if close_child {
                rustix_io::close(child.as_raw_fd());
            }
            rustix_io::close(parent.as_raw_fd());
        }
        close_from::close_from(3);
    }
    // Step 3: a failed exec exits immediately, never unwinding through parent preparation owners.
    exec.exec_in_child();
    _exit(1);
}

/// Port of `job_run()`'s child cwd fallback; selects only parent-prepared exec tables.
/// Called after fork: no allocation, locks, owner destruction or unwinding is allowed; failed fallbacks exit 1.
fn shell_child_environment<'a>(spawn: &ShellSpawnData<'a>) -> ChildExec<'a> {
    let environments = spawn.environments;
    let Some(cwd) = spawn
        .cwd
        .value
    else {
        return environments.preserve;
    };
    if cwd
        .chdir()
        .is_ok()
    {
        return environments.requested;
    }
    if let Some(home) = spawn
        .home
        .value
        && home
            .chdir()
            .is_ok()
    {
        return environments.home;
    }
    if chdir("/").is_ok() {
        return environments.root;
    }
    _exit(1);
}

#[cfg(test)]
mod tests {
    use soma_environ::environment::Environment;

    use super::*;
    use crate::test_fixtures::environment_entries;

    /// C job.c:142–153,182–185 exports selected PWD before replacing or appending the configured SHELL.
    #[test]
    fn cwd_variants_apply_pwd_before_late_shell_without_mutating_the_snapshot() {
        for inherited_shell in [None, Some(b"inherited-\xff".as_slice())] {
            let mut environment = Environment::default();
            environment.set(b"Z_LAST", b"raw-\xfe", false);
            if let Some(shell) = inherited_shell {
                environment.set(b"SHELL", shell, false);
            }
            let prepared = PreparedEnvironment::prepare(&environment);
            let before = environment_entries(prepared.child_view());
            let (requested_cwd, home_dir) = (ExecString::new(b"/requested"), ExecString::new(b"/home"));
            let (preserved, requested, home, root) =
                environment_variants(&prepared, Some(&requested_cwd), Some(&home_dir), b"/bin/sh", true);

            let shell_and_last = if inherited_shell.is_some() {
                [b"SHELL=/bin/sh".to_vec(), b"Z_LAST=raw-\xfe".to_vec()]
            } else {
                [b"Z_LAST=raw-\xfe".to_vec(), b"SHELL=/bin/sh".to_vec()]
            };
            assert_eq!(environment_entries(preserved.child_view()), shell_and_last);
            for (variant, pwd) in
                [(requested, b"PWD=/requested".as_slice()), (home, b"PWD=/home"), (root, b"PWD=/")]
            {
                let mut expected = vec![pwd.to_vec()];
                expected.extend_from_slice(&shell_and_last);
                assert_eq!(
                    environment_entries(
                        variant
                            .unwrap()
                            .child_view()
                    ),
                    expected
                );
            }

            let unchanged_shell = environment_variant(&prepared, Some(b"/requested"), b"/bin/sh", false);
            let mut expected = vec![b"PWD=/requested".to_vec()];
            expected.extend_from_slice(&before);
            assert_eq!(environment_entries(unchanged_shell.child_view()), expected);
            assert_eq!(environment_entries(prepared.child_view()), before);
        }
    }
}
