//! Client process state, identify/dispatch and terminal/exec teardown, corresponding to tmux `client.c`.

use std::cell::{Cell, RefCell};
use std::ffi::OsStr;
use std::io::{self, IsTerminal};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, IntoRawFd, OwnedFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::{env, fs, process, result};

use bstr::BString;
use nix::sys::signal::{SaFlags, SigAction, SigHandler, SigSet, Signal as NixSignal};
use rustix::process::Signal;
use rustix::termios::{
    ControlModes, InputModes, LocalModes, OptionalActions, OutputModes, SpecialCodeIndex, Termios, tcgetattr,
    ttyname,
};
use rustix::{io as rustix_io, net};
use soma_child::exec::execve_prepared;
use soma_child::exec_signal_state::proc_clear_signals;
use soma_child::prepared_argv::PreparedArgv;
use soma_child::process_environment::ProcessEnvironment;
use soma_child::wait_status;
use soma_client::client_flags::ClientFlags;
use soma_client::file::client_file_registry::FileScope;
use soma_client::file::client_files::ClientFiles;
use soma_client::file::local_files::LocalFiles;
use soma_command::parser;
use soma_control::transport::control_wait_exit;
use soma_error::error::sink_bytes::built_bytes;
use soma_error::error::{ClientError, Error, Message, Result};
use soma_language::arg_value::ArgValue;
use soma_language::command_spec::CmdEntryFlags;
use soma_log::log_bytes::LogBytes;
use soma_log::logger::log_argv_bytes;
use soma_log::{fatal, log_debug};
use soma_platform::os_error::error_text;
use soma_platform::osdep_linux::set_blocking;
use soma_platform::shell::shell_argv0;
use soma_platform::signal_disposition::set_signal_dispositions;
use soma_platform::stdio::{flush_stdout, write_stderr, write_stdout};
use soma_platform::termios::apply_termios;
use soma_platform::{close_from, system};
use soma_proc::process::Process;
use soma_proc::self_signals;
use soma_resource_probe::recorder::imp::record_shutdown_completed;
use soma_runtime::bootstrap_signals::BootstrapSignals;
#[cfg(feature = "usdt-probes")]
use soma_runtime::trace;
use soma_tmux_ipc::message;
use soma_tmux_ipc::message_type::{MessageType, PROTOCOL_VERSION};
use soma_tmux_ipc::outgoing::Outgoing;
use soma_tmux_transport::listener::SOCKET_PATH_CAPACITY;
use soma_tmux_transport::peer_message::PeerMessage;
use soma_tmux_transport::peer_sender::PeerSender;
use soma_tmux_transport::peers::PeerId;
use soma_tty::features::TerminalFeatures;
use soma_tty::term::TermCaps;

use super::server_lock::{LockOutcome, ServerLock};
use crate::core::CoreState;
use crate::core_owner::CoreOwner;
use crate::driver::{IoState, RoleDriver, run_role};
use crate::entry::find_cwd;
use crate::resource_census;
#[cfg(feature = "usdt-probes")]
use crate::role::ROLE_CLIENT;
use crate::role::server::server_start;

/// Pre-runtime startup policy derived from client flags; connect-only never takes a startup lock.
/// Corresponds to the start/no-start/no-fork checks in tmux `client_connect()` and `server_start()`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ServerStartMode {
    ConnectOnly,
    Daemon,
    Foreground,
}

impl ServerStartMode {
    /// Select the startup policy, with no-start taking precedence over both start and no-fork.
    fn from_flags(flags: ClientFlags) -> Self {
        if flags.contains(ClientFlags::NO_START_SERVER) || !flags.contains(ClientFlags::START_SERVER) {
            Self::ConnectOnly
        } else if flags.contains(ClientFlags::NO_FORK) {
            Self::Foreground
        } else {
            Self::Daemon
        }
    }

    /// Port of `client_connect()`: connect to a byte-path Unix socket or start the selected server.
    /// Call before a role runtime exists, with bootstrap signals blocked and flags matching this mode.
    /// After each lock attempt reconnect before startup; unlink a stale socket only with a retained
    /// lock. Success returns a nonblocking inheritable fd and the root; validation/socket/unlink
    /// failure returns the OS error with that same root. Server startup owns the fork/role handoff.
    fn connect(
        self,
        core: CoreOwner,
        path: &[u8],
        flags: ClientFlags,
        signals: BootstrapSignals,
    ) -> result::Result<(OwnedFd, CoreOwner), ClientConnectError> {
        use rustix::net::{AddressFamily, SocketAddrUnix, SocketType};

        let mut locked = false;
        let mut lock = None;
        if path.len() >= SOCKET_PATH_CAPACITY {
            return Err(ClientConnectError::new(core, rustix_io::Errno::NAMETOOLONG.into()));
        }
        let address = match SocketAddrUnix::new(path) {
            Ok(address) => address,
            Err(error) => return Err(ClientConnectError::new(core, error.into())),
        };
        log_debug!("socket is {}", LogBytes::optional(Some(path)));

        loop {
            let descriptor = match net::socket(AddressFamily::UNIX, SocketType::STREAM, None) {
                Ok(descriptor) => descriptor,
                Err(error) => return Err(ClientConnectError::new(core, error.into())),
            };
            log_debug!("trying connect");
            let error = match net::connect(&descriptor, &address) {
                Ok(()) => {
                    set_blocking(descriptor.as_fd(), false);
                    return Ok((descriptor, core));
                }
                Err(error) => io::Error::from(error),
            };
            log_debug!("connect failed: {}", LogBytes::new(&error_text(&error)));
            let transient = matches!(error.kind(), io::ErrorKind::ConnectionRefused | io::ErrorKind::NotFound);
            if !transient || self == ServerStartMode::ConnectOnly {
                return Err(ClientConnectError::new(core, error));
            }
            drop(descriptor);

            if !locked {
                let candidate = built_bytes(|lockfile| {
                    lockfile.bytes(path);
                    lockfile.bytes(b".lock");
                });
                match ServerLock::acquire(candidate) {
                    LockOutcome::Proceed(acquired) => {
                        let lock_fd = acquired
                            .descriptor()
                            .as_raw_fd();
                        log_debug!("got lock ({})", lock_fd);
                        lock = Some(acquired);
                        locked = true;
                    }
                    LockOutcome::Retry => {
                        log_debug!("didn't get lock (-2)");
                    }
                    LockOutcome::Unlocked => {
                        log_debug!("didn't get lock (-1)");
                        locked = true;
                    }
                }
                // A server may have appeared between connect and flock, even when we got the lock.
                continue;
            }

            if lock.is_some()
                && let Err(error) = fs::remove_file(OsStr::from_bytes(path))
                && error.kind() != io::ErrorKind::NotFound
            {
                return Err(ClientConnectError::new(core, error));
            }
            let (descriptor, returned_core) = server_start(core, flags, lock, signals);
            set_blocking(descriptor.as_fd(), false);
            return Ok((descriptor, returned_core));
        }
    }
}

/// A failed pre-runtime connection that still owns the root until diagnostics and mask restoration
/// finish. Keeping the owner prevents its cleanup from running inside the connection error path.
struct ClientConnectError {
    error: io::Error,
    core: CoreOwner,
}

impl ClientConnectError {
    /// Retain the unchanged root alongside the connection error for the client's failure teardown.
    fn new(core: CoreOwner, error: io::Error) -> Self {
        Self {
            error,
            core,
        }
    }

    /// Transfer both values to the parent flow without dropping the root before its diagnostic.
    fn into_parts(self) -> (io::Error, CoreOwner) {
        (self.error, self.core)
    }
}

/// Preserve OS error numbers for client fatal diagnostics, using the historical EINVAL for
/// runtime failures without an OS code. This does not change recoverable connection errors.
fn client_fatal_error(error: io::Error) -> io::Error {
    if error
        .raw_os_error()
        .is_some()
    {
        error
    } else {
        rustix_io::Errno::INVAL.into()
    }
}

/// Owned client exit reason from tmux `client_exitreason`; session/message bytes survive peer teardown.
/// `None` suppresses a reason string without suppressing the control-mode exit marker.
enum ClientExitReason {
    None,
    Detached(BString),
    DetachedHangup(BString),
    LostTty,
    Terminated,
    LostServer,
    Exited,
    ServerExited,
    Message(BString),
}

/// Owned shell and command bytes decoded from tmux `MSG_EXEC`, retained until the exit handshake finishes.
struct ClientExecCommand {
    shell: BString,
    command: BString,
}

/// Process-local client state corresponding to tmux `client.c` globals, not a server-side `struct client`.
/// Owns its peer sender and exit/exec bytes; attachment changes only after `MSG_READY`, and pending
/// exits wait for role-scoped file writes to finish before requesting process shutdown.
pub(crate) struct ClientRole {
    peer: PeerSender,
    flags: Cell<ClientFlags>,
    suspended: Cell<bool>,
    exit_reason: RefCell<ClientExitReason>,
    exit_pending: Cell<bool>,
    exit_value: Cell<i32>,
    exit_type: Cell<Option<MessageType>>,
    exec: RefCell<Option<ClientExecCommand>>,
    attached: Cell<bool>,
    pledge_applied: Cell<bool>,
    shell_command: Option<BString>,
}

/// Command-line choices decided by tmux `client_main()` before connecting, consumed once by role setup.
/// Owns optional `-c` bytes while the remaining fields determine identify and the initial command.
struct ClientStart {
    message_type: MessageType,
    features: TerminalFeatures,
    flags: ClientFlags,
    shell_command: Option<BString>,
}

/// Shell replacement prepared by the client role, owning bytes, optional stdout termios and the
/// pre-bootstrap signal mask. `MSG_EXEC` waits for driver/runtime teardown; `MSG_SHELL` uses the
/// waiting dispatcher's direct handoff, matching tmux's two client exec paths.
struct ClientExec {
    shell: BString,
    command: BString,
    login: bool,
    restore_stdout: Option<Termios>,
    original_signal_mask: SigSet,
}

impl ClientExec {
    /// Port of `client_exec()`: restore optional control termios, prepare owned argv and an environment
    /// with `SHELL`, reset signal dispositions/mask, then restore blocking streams and close extra fds.
    /// `MSG_EXEC` reaches this after runtime teardown; `MSG_SHELL` reaches it directly from waiting
    /// dispatch. Successful exec never returns; exec failure is fatal.
    fn execute(self) -> ! {
        if let Some(saved_tio) = &self.restore_stdout {
            let _ = apply_termios(io::stdout().as_fd(), OptionalActions::Flush, saved_tio);
        }
        soma_log::log_debug!("shell {}, command {}", LogBytes::new(&self.shell), LogBytes::new(&self.command));
        let argv0 = shell_argv0(&self.shell, self.login);
        let inherited_environment = ProcessEnvironment::capture();
        let exec_environment = inherited_environment
            .child_view()
            .with_variable(b"SHELL", &self.shell);
        let argv = PreparedArgv::from_words(&[&argv0, b"-c", &self.command]);
        proc_clear_signals(true);
        let _ = self
            .original_signal_mask
            .thread_set_mask();
        // SAFETY: this single-threaded client relinquishes its extra descriptors before exec;
        // no closed descriptor owner runs Drop, including on fatal exec failure. The captured mask
        // and terminated argv/environment tables stay live until exec or process termination.
        unsafe {
            set_blocking(io::stdin().as_fd(), true);
            set_blocking(io::stdout().as_fd(), true);
            set_blocking(io::stderr().as_fd(), true);
            close_from::close_from(3);
            execve_prepared(&self.shell, argv.child_view(), exec_environment.child_view());
        }
        soma_log::fatal!(io::Error::last_os_error(), "execl failed");
    }
}

/// Completed client-runtime outcome: an ordinary status or owned exec handoff after driver teardown.
enum ClientRoleExit {
    Finished(i32),
    // Ordinary exits do not carry the terminal state and signal mask used only for exec handoff.
    Exec(Box<ClientExec>),
}

/// Port of tmux `client_main()`: parse startup intent, connect/start the server and run the client role.
/// Consumes the root, blocks signals across pre-runtime startup and restores them before connection
/// diagnostics on failure (status 1). An ordinary exit with nothing left to deliver ends the process with
/// the role status, as upstream `main()` does; other exits return it after teardown. `MSG_EXEC` replaces the
/// process after runtime teardown, while `MSG_SHELL` execs during waiting dispatch. Bootstrap/runtime
/// failures retain upstream fatal diagnostics.
pub(crate) fn client_main(
    core: CoreOwner,
    arguments: &[&[u8]],
    shell_command: Option<BString>,
    mut flags: ClientFlags,
    features: TerminalFeatures,
) -> i32 {
    // Step 1: parse startup intent before blocking bootstrap signals or opening the peer.
    let message_type = initial_client_message(&core, arguments, shell_command.is_some(), &mut flags);
    // Step 2: retain the root through connection errors and restore the original signal mask first.
    let signals = BootstrapSignals::block().unwrap_or_else(|error| {
        soma_log::fatal!(client_fatal_error(error), "blocking signals for Tokio bootstrap failed")
    });
    let process = {
        let socket_path = core
            .server_borrow()
            .socket_path();
        let socket_path = socket_path
            .borrow()
            .clone();
        Process::start(&socket_path, b"client", signals.original(), PROTOCOL_VERSION)
    };
    flags.insert(ClientFlags::WRITE_ACK);
    soma_log::log_debug!("flags are {:#x}", flags.bits());
    let socket_path = {
        let socket_path = core
            .server_borrow()
            .socket_path();
        socket_path
            .borrow()
            .clone()
    };
    let start_mode = ServerStartMode::from_flags(flags);
    let (connected_fd, core) = match start_mode.connect(core, &socket_path, flags, signals) {
        Ok(connected) => connected,
        Err(failure) => {
            if let Err(error) = signals.restore() {
                soma_log::fatal!(client_fatal_error(error), "restoring signals after Tokio connect failed");
            }
            let (connect_error, failed_core) = failure.into_parts();
            let error = if connect_error.kind() == io::ErrorKind::ConnectionRefused {
                Error::from(ClientError::ConnectionServerMissing {
                    path: socket_path.clone(),
                })
            } else {
                Error::from(ClientError::ConnectionConnect {
                    path: socket_path.clone(),
                    source: connect_error,
                })
            };
            write_stderr(&[&error.message(), b"\n"]);
            drop(failed_core);
            return 1;
        }
    };
    // Step 3: execute any owned exec handoff only after the role runtime has been destroyed.
    let start = ClientStart {
        message_type,
        features,
        flags,
        shell_command,
    };
    let role_main = || client_role_main(core, process, arguments, connected_fd, start, signals);
    let role_exit = match run_role(role_main) {
        Ok(Ok(role_exit)) => role_exit,
        Ok(Err(exitval)) => return exitval,
        Err(error) => {
            soma_log::fatal!(client_fatal_error(error), "creating Tokio client runtime failed");
        }
    };
    match role_exit {
        ClientRoleExit::Finished(exitval) => exitval,
        ClientRoleExit::Exec(exec) => (*exec).execute(),
    }
}

/// Port of `client_main()`'s initial message selection and START_SERVER inference.
/// Parsing errors remain deferred to the server; only successful command metadata affects flags.
fn initial_client_message(
    core: &CoreState,
    arguments: &[&[u8]],
    shell_command: bool,
    flags: &mut ClientFlags,
) -> MessageType {
    if shell_command {
        flags.insert(ClientFlags::START_SERVER);
        MessageType::MSG_SHELL
    } else if arguments.is_empty() {
        flags.insert(ClientFlags::START_SERVER);
        MessageType::MSG_COMMAND
    } else {
        let values: Vec<ArgValue> = arguments
            .iter()
            .copied()
            .map(ArgValue::from)
            .collect();
        let parsed = parser::entry::parse_arguments(core.command_borrow(), &values, None);
        if let Ok(list) = parsed
            && list.any_have(CmdEntryFlags::START_SERVER)
        {
            flags.insert(ClientFlags::START_SERVER);
        }
        MessageType::MSG_COMMAND
    }
}

/// Runtime-owned portion of tmux `client_main()`: install peer/signal state, identify, send the initial
/// command and drive file/peer events. Terminfo, termios and command setup failures return status 1.
/// A finished role with nothing left to deliver exits the process here; otherwise teardown closes file
/// owners, shuts down the process, joins driver tasks and captures exit/exec state before dropping the
/// driver, and the caller executes a prepared handoff only after leaving the runtime.
async fn client_role_main(
    core: CoreOwner,
    process: Process,
    arguments: &[&[u8]],
    fd: OwnedFd,
    start: ClientStart,
    signals: BootstrapSignals,
) -> result::Result<ClientRoleExit, i32> {
    // Step 1: publish the peer/role before reaping children and restoring bootstrap signals.
    let ClientStart {
        message_type,
        features,
        flags,
        shell_command,
    } = start;

    #[cfg(feature = "usdt-probes")]
    trace::runtime_start(|| ROLE_CLIENT);
    let root = core.shared_state();
    let state = root.as_ref();
    let mut driver = match RoleDriver::start(core) {
        Ok(driver) => driver,
        Err(error) => {
            fatal!(client_fatal_error(error), "starting Tokio client backend failed");
        }
    };
    driver.install_process(process, client_signal);
    let peer = driver
        .peers_mut()
        .add_peer_fd(fd)
        .unwrap_or_else(|error| {
            let step = error.step();
            fatal!(error.into_io_error(), "{}", step)
        });
    // Installed before any turn: the driver routes the peer's frames to the role holding it.
    state.install_client_role(ClientRole::new(peer, flags, shell_command));
    client_signal(state, Signal::CHILD.as_raw(), driver.io_state());
    if let Err(error) = signals.restore() {
        fatal!(client_fatal_error(error), "restoring Tokio client signals failed");
    }
    #[cfg(feature = "usdt-probes")]
    trace::runtime_ready(|| ROLE_CLIENT);

    // Step 2: identify and flush before the first command and file-draining process loop.
    let role_result = run_client_protocol(state, &mut driver, arguments, features, message_type).await;
    // Step 3: upstream `main()` exits as soon as `client_main()` returns. With nothing left to deliver, teardown
    // would only release what process exit releases, and closing the open streams would add MSG_WRITE_DONE.
    let role_result = match role_result {
        Ok(saved_tio) if nothing_left_to_deliver(state, &driver) => exit_finished_role(state, saved_tio),
        role_result => role_result,
    };
    // Step 4: owners close before peers, tasks join before final exec/status state is captured.
    let role_exit = finish_client_role(state, &mut driver, role_result).await;
    drop(driver);
    drop(root);
    record_shutdown_completed(resource_census::after_owners);
    #[cfg(feature = "usdt-probes")]
    trace::runtime_stopped();
    role_exit
}

/// Runs `client_main()`'s identify, initial-command and process-loop phases after peer admission.
/// # Errors
/// Returns status 1 after terminfo/termios/command diagnostics; driver failures retain fatal diagnostics.
async fn run_client_protocol(
    core: &CoreState,
    driver: &mut RoleDriver,
    arguments: &[&[u8]],
    features: TerminalFeatures,
    message_type: MessageType,
) -> result::Result<Option<Termios>, i32> {
    // Step 1: capture terminal identity before applying control-mode termios.
    let cwd = if let Some(cwd) = find_cwd() {
        cwd
    } else if let Some(home) = core
        .client_borrow()
        .home()
        .get()
    {
        home
    } else {
        b"/".as_slice()
            .into()
    };
    let stdin = io::stdin();
    let tty_name = ttyname(&stdin, Vec::new())
        .unwrap_or_default()
        .into_bytes();
    let term_name = env::var_os("TERM").unwrap_or_default();
    let term_name = term_name.into_vec();
    let caps = if stdin.is_terminal() && !term_name.is_empty() {
        match TermCaps::identify_capabilities(&term_name) {
            Ok(caps) => caps,
            Err(cause) => {
                write_stderr(&[&cause.message(), b"\n"]);
                return Err(1);
            }
        }
    } else {
        Vec::new()
    };

    let flags = core.with_client_role(ClientRole::flags);
    let saved_tio = prepare_control_terminal(stdin.as_fd(), flags)?;

    // Step 2: flush every identify frame before sending the initial command.
    let capabilities: Vec<&[u8]> = caps
        .iter()
        .map(|capability| capability.as_slice())
        .collect();
    core.with_client_role(|role| {
        role.send_identify(&tty_name, &term_name, &capabilities, &cwd, features);
    });
    let peer_id = core.with_client_role(|role| {
        role.peer
            .id()
    });
    if let Err(error) = RoleDriver::flush_peer(driver, peer_id).await {
        let lost_server = core.with_client_role(ClientRole::lost_server);
        if error.kind() == io::ErrorKind::BrokenPipe && lost_server {
            return Ok(saved_tio);
        }
        fatal!(client_fatal_error(error), "flushing client identify messages failed");
    }
    send_initial_command(core, message_type, arguments)?;

    // Step 3: file completion dispatch precedes exit admission on every process turn.
    if let Err(error) = RoleDriver::run_process(driver, |driver| {
        dispatch_client_files(core, driver);
        0
    })
    .await
    {
        fatal!(client_fatal_error(error), "Tokio client role loop failed");
    }
    Ok(saved_tio)
}

/// Dispatches a bounded file-completion turn before admitting a pending client process exit.
/// Freezes the same cutoff as the original client role loop; unfinished writes keep the process alive.
fn dispatch_client_files(state: &CoreState, driver: &mut RoleDriver) {
    let mut file_remaining = driver.file_done_turn_cutoff();
    driver.dispatch_file_work(&mut file_remaining);
    if state.with_client_role(ClientRole::exit_pending)
        && !ClientFiles::new(state.client_borrow()).write_left(FileScope::Role)
    {
        driver
            .process_mut()
            .request_exit();
    }
}

/// Sends the first command only after identify has flushed; shell requests retain their ignored-send policy.
/// # Errors
/// Prints encoding/send diagnostics and returns status 1 without entering the process loop.
fn send_initial_command(
    core: &CoreState,
    message_type: MessageType,
    arguments: &[&[u8]],
) -> result::Result<(), i32> {
    if message_type == MessageType::MSG_COMMAND {
        log_argv_bytes(
            arguments
                .iter()
                .copied(),
            "cmd_pack_argv",
        );
        let outgoing = match message::command::Command::encode(arguments) {
            Ok(outgoing) => outgoing,
            Err(message::command::CommandTooLong) => {
                let error = Error::from(ClientError::ConnectionCommandTooLong);
                write_stderr(&[&error.message(), b"\n"]);
                return Err(1);
            }
        };
        if let Err(error) = core.with_client_role(|role| role.send(&outgoing)) {
            write_stderr(&[&error.message(), b"\n"]);
            return Err(1);
        }
    } else if message_type == MessageType::MSG_SHELL {
        let _ = core.with_client_role(|role| role.send(&message::command::ShellRequest.encode()));
    }
    Ok(())
}

/// Port of `client_main()`'s control-control termios setup, preserving its zeroed-mode baseline.
/// # Errors
/// Prints the terminal-attribute diagnostic and returns status 1 if the original termios cannot be read.
fn prepare_control_terminal(stdin: BorrowedFd<'_>, flags: ClientFlags) -> result::Result<Option<Termios>, i32> {
    if flags.intersects(ClientFlags::CONTROL_CONTROL) {
        let saved_tio = tcgetattr(stdin).map_err(|error| {
            let error = Error::from(ClientError::ConnectionTerminalAttributes {
                source: error.into(),
            });
            write_stderr(&[&error.message(), b"\n"]);
            1
        })?;
        // rustix has no zero constructor: set every mode and named code, so saved flags never leak in.
        let mut tio = saved_tio.clone();
        tio.input_modes = InputModes::ICRNL | InputModes::IXANY;
        tio.output_modes = OutputModes::OPOST | OutputModes::ONLCR;
        tio.control_modes = ControlModes::CREAD | ControlModes::CS8 | ControlModes::HUPCL;
        tio.local_modes = LocalModes::empty();
        tio.line_discipline = 0;
        for index in [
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
        ] {
            tio.special_codes[index] = 0;
        }
        let _ = tio.set_speed(0);
        tio.special_codes[SpecialCodeIndex::VMIN] = 1;
        // glibc's cfsetispeed aliases the output baud; CIBAUD stays zero and input follows output.
        let _ = tio.set_output_speed(saved_tio.output_speed());
        let _ = apply_termios(stdin, OptionalActions::Now, &tio);
        Ok(Some(saved_tio))
    } else {
        Ok(None)
    }
}

/// Whether a finished role can end the process now: no `MSG_EXEC` handoff, no frame waiting for the socket and
/// no stream other than an open write with every accepted byte written.
fn nothing_left_to_deliver(state: &CoreState, driver: &RoleDriver) -> bool {
    state.with_client_role(ClientRole::exit_type) != Some(MessageType::MSG_EXEC)
        && !driver.has_pending_peer_output()
        && ClientFiles::new(state.client_borrow()).only_idle_writes(FileScope::Role)
}

/// Prints the exit tail and restores the terminal, then exits with the role status without tearing down
/// owners, peers, tasks or the root, as upstream `main()` exits straight after `client_main()`.
fn exit_finished_role(state: &CoreState, saved_tio: Option<Termios>) -> ! {
    let status = state.with_client_role(|role| role.finish(saved_tio));
    #[cfg(feature = "usdt-probes")]
    {
        trace::runtime_stop();
        trace::runtime_stopped();
    }
    process::exit(status)
}

/// Closes file owners, peers and tasks before choosing the owned exit/exec handoff.
/// # Errors
/// Preserves a prior setup status after teardown; transport failures retain their fatal diagnostics.
async fn finish_client_role(
    state: &CoreState,
    driver: &mut RoleDriver,
    role_result: result::Result<Option<Termios>, i32>,
) -> result::Result<ClientRoleExit, i32> {
    // File owners must close before peer shutdown; join tasks before taking the final exec state.
    #[cfg(feature = "usdt-probes")]
    trace::runtime_stop();
    if let Err(error) = driver
        .close_pending_owners()
        .await
    {
        fatal!(client_fatal_error(error), "closing client file owners failed");
    }
    let shutdown_result = driver
        .shutdown_peers()
        .await;
    driver.shutdown();

    let original_signal_mask = driver
        .process_mut()
        .original_signal_mask();
    let lost_server = state.with_client_role(ClientRole::lost_server);
    if let Err(error) = shutdown_result
        && (!lost_server || error.kind() != io::ErrorKind::BrokenPipe)
    {
        fatal!(client_fatal_error(error), "flushing Tokio client role failed");
    }

    let exit_type = state.with_client_role(|role| role.exit_type());
    match role_result {
        Err(exitval) => Err(exitval),
        Ok(saved_tio) if exit_type == Some(MessageType::MSG_EXEC) => {
            let (command, flags) = state.with_client_role(|role| (role.take_exec(), role.flags()));
            let restore_stdout = if flags.intersects(ClientFlags::CONTROL_CONTROL) {
                saved_tio
            } else {
                None
            };
            let exec = ClientExec {
                shell: command.shell,
                command: command.command,
                login: flags.intersects(ClientFlags::LOGIN),
                restore_stdout,
                original_signal_mask,
            };
            Ok(ClientRoleExit::Exec(Box::new(exec)))
        }
        Ok(saved_tio) => Ok(ClientRoleExit::Finished(state.with_client_role(|role| role.finish(saved_tio)))),
    }
}

/// Port of `client_signal()`, receiving standard signals on the role thread. Reap all children for
/// SIGCHLD; before attachment TERM/HUP request exit, while attached signals update reasons and send
/// exit/resize/wakeup messages. CONT resets SIGTSTP before wakeup and clears suspension afterward.
fn client_signal(state: &CoreState, signal: i32, io_state: &mut IoState) {
    use crate::role::signal as role_signal;

    let signal = Signal::from_named_raw(signal).expect("driver delivers standard signals");
    soma_log::log_debug!("client_signal: {}", role_signal::name(signal));
    if signal == Signal::CHILD {
        loop {
            match wait_status::reap_child() {
                Ok(Some(_)) => {}
                Ok(None) => return,
                Err(error) => soma_log::log_debug!("waitpid failed: {}", LogBytes::new(&error_text(&error))),
            }
        }
    }
    if !state.with_client_role(|role| role.is_attached()) {
        if matches!(signal, Signal::TERM | Signal::HUP) {
            io_state
                .process()
                .request_exit();
        }
        return;
    }
    match signal {
        Signal::HUP => {
            state.with_client_role(|role| {
                role.set_exit_reason(ClientExitReason::LostTty);
                role.set_exit_value(1);
                let _ = role.send(&message::lifecycle::Exiting.encode());
            });
        }
        Signal::TERM => {
            state.with_client_role(|role| {
                if !role.is_suspended() {
                    role.set_exit_reason(ClientExitReason::Terminated);
                }
                role.set_exit_value(1);
                let _ = role.send(&message::lifecycle::Exiting.encode());
            });
        }
        Signal::WINCH => {
            state.with_client_role(|role| {
                let _ = role.send(&message::lifecycle::Resize.encode());
            });
        }
        Signal::CONT => {
            let action = SigAction::new(SigHandler::SigIgn, SaFlags::SA_RESTART, SigSet::empty());
            set_signal_dispositions(&[NixSignal::SIGTSTP], &action);
            state.with_client_role(|role| {
                let _ = role.send(&message::lifecycle::Wakeup.encode());
            });
            state.with_client_role(|role| role.set_suspended(false));
        }
        _ => {}
    }
}
/// Port of `client_dispatch()`: route a peer message according to attachment state, or request exit
/// on EOF. EOF records unexpected server loss only when no file-draining exit is already pending.
pub(crate) fn client_dispatch(state: &CoreState, message: Option<&mut PeerMessage>, driver: &mut RoleDriver) {
    let process = driver
        .io_state()
        .process();
    let Some(message) = message else {
        state.with_client_role(|role| {
            if !role.exit_pending() {
                role.set_exit_reason(ClientExitReason::LostServer);
                role.set_exit_value(1);
            }
        });
        process.request_exit();
        return;
    };
    if state.with_client_role(|role| role.is_attached()) {
        state.with_client_role(|role| role.dispatch_attached(message, process));
    } else {
        state.with_client_role(|role| role.dispatch_wait(state, message, process));
    };
}
impl ClientRole {
    /// Initialize the waiting role around its registered peer, retaining `-c` bytes for `MSG_SHELL`.
    fn new(peer: PeerSender, flags: ClientFlags, shell_command: Option<BString>) -> Self {
        Self {
            peer,
            flags: Cell::new(flags),
            suspended: Cell::new(false),
            exit_reason: RefCell::new(ClientExitReason::None),
            exit_pending: Cell::new(false),
            exit_value: Cell::new(0),
            exit_type: Cell::new(None),
            exec: RefCell::new(None),
            attached: Cell::new(false),
            pledge_applied: Cell::new(false),
            shell_command,
        }
    }

    /// The role's connection to the server; its frames come to `client_dispatch`.
    pub(crate) fn peer_id(&self) -> PeerId {
        self.peer
            .id()
    }

    /// Port of `client_exit_message()`: render the current reason as owned bytes, or omit it for `None`.
    /// Does not advance the exit handshake or perform output.
    fn exit_message(&self) -> Option<BString> {
        let reason = RefCell::borrow(&self.exit_reason);
        let message = match &*reason {
            ClientExitReason::None => return None,
            ClientExitReason::Detached(session) => {
                let mut message = b"detached (from session ".to_vec();
                message.extend_from_slice(session);
                message.push(b')');
                message
            }
            ClientExitReason::DetachedHangup(session) => {
                let mut message = b"detached and SIGHUP (from session ".to_vec();
                message.extend_from_slice(session);
                message.push(b')');
                message
            }
            ClientExitReason::LostTty => Error::from(ClientError::ConnectionTerminalLost).message(),
            ClientExitReason::Terminated => b"terminated".to_vec(),
            ClientExitReason::LostServer => Error::from(ClientError::ConnectionServerLost).message(),
            ClientExitReason::Exited => b"exited".to_vec(),
            ClientExitReason::ServerExited => b"server exited".to_vec(),
            ClientExitReason::Message(message) => message.to_vec(),
        };
        Some(message.into())
    }

    fn flags(&self) -> ClientFlags {
        Cell::get(&self.flags)
    }

    fn is_suspended(&self) -> bool {
        Cell::get(&self.suspended)
    }

    fn exit_pending(&self) -> bool {
        Cell::get(&self.exit_pending)
    }

    fn exit_value(&self) -> i32 {
        Cell::get(&self.exit_value)
    }

    fn exit_type(&self) -> Option<MessageType> {
        Cell::get(&self.exit_type)
    }

    fn is_attached(&self) -> bool {
        Cell::get(&self.attached)
    }

    fn pledge_applied(&self) -> bool {
        Cell::get(&self.pledge_applied)
    }

    /// Distinguish an established reason from the initial state so `MSG_EXIT` need not overwrite it.
    fn has_exit_reason(&self) -> bool {
        !matches!(
            *self
                .exit_reason
                .borrow(),
            ClientExitReason::None
        )
    }

    /// Identify peer-loss teardown, where an expected broken pipe must not become a second fatal error.
    fn lost_server(&self) -> bool {
        matches!(
            *self
                .exit_reason
                .borrow(),
            ClientExitReason::LostServer
        )
    }

    /// Copy the owned `-c` bytes for `MSG_SHELL`; the command-line path must have supplied them.
    fn shell_command(&self) -> BString {
        self.shell_command
            .clone()
            .expect("shell message requires the -c command")
    }

    fn set_flags(&self, flags: ClientFlags) {
        Cell::set(&self.flags, flags);
    }

    fn set_suspended(&self, suspended: bool) {
        self.suspended
            .set(suspended);
    }

    fn set_exit_pending(&self) {
        self.exit_pending
            .set(true);
    }

    fn set_exit_value(&self, exit_value: i32) {
        self.exit_value
            .set(exit_value);
    }

    fn set_exit_type(&self, exit_type: MessageType) {
        self.exit_type
            .set(Some(exit_type));
    }

    fn set_attached(&self) {
        self.attached
            .set(true);
    }

    fn set_pledge_applied(&self) {
        self.pledge_applied
            .set(true);
    }

    /// Replace the owned reason without changing exit status, pending writes or the process exit request.
    fn set_exit_reason(&self, reason: ClientExitReason) {
        *self
            .exit_reason
            .borrow_mut() = reason;
    }

    fn set_exec(&self, exec: ClientExecCommand) {
        *self
            .exec
            .borrow_mut() = Some(exec);
    }

    /// Consume the exec bytes once after `MSG_EXEC` has established the exit type and handshake.
    fn take_exec(&self) -> ClientExecCommand {
        self.exec
            .borrow_mut()
            .take()
            .expect("MSG_EXEC exit requires owned exec data")
    }

    /// Queue a descriptor-free peer message, mapping send failure to the client command-send error.
    fn send(&self, message: &Outgoing) -> Result<()> {
        self.peer
            .send(message, None)
            .map_err(|_| ClientError::ConnectionCommandSend.into())
    }

    /// Port of `client_send_identify()`: queue flags (twice), terminal/cwd/capabilities, duplicated
    /// stdin/stdout, pid and environment in wire order, ending with `MSG_IDENTIFY_DONE`.
    /// Oversized environment entries are skipped; send failures are ignored as upstream, and failed
    /// descriptor sends relinquish Rust ownership. Duplication failure is fatal; flushing is separate.
    fn send_identify(
        &self,
        tty_name: &[u8],
        term_name: &[u8],
        capabilities: &[&[u8]],
        cwd: &[u8],
        features: TerminalFeatures,
    ) {
        let peer = &self.peer;
        let flags = self
            .flags()
            .bits();
        let feature_bits = features.bits();
        let flags = message::identify::IdentifyLongFlags {
            flags,
        };
        let _ = peer.send(&flags.encode(), None);
        let _ = peer.send(&flags.encode(), None);
        let term = message::identify::IdentifyTerm {
            term: term_name,
        };
        let _ = peer.send(&term.encode(), None);
        let features = message::identify::IdentifyFeatures {
            features: feature_bits,
        };
        let _ = peer.send(&features.encode(), None);
        let tty_name = message::identify::IdentifyTtyName {
            name: tty_name,
        };
        let _ = peer.send(&tty_name.encode(), None);
        let cwd = message::identify::IdentifyCwd {
            cwd,
        };
        let _ = peer.send(&cwd.encode(), None);
        for capability in capabilities {
            let term_info = message::identify::IdentifyTermInfo {
                capability,
            };
            let _ = peer.send(&term_info.encode(), None);
        }
        let stdin = rustix_io::dup(io::stdin()).unwrap_or_else(|error| soma_log::fatal!(error, "dup failed"));
        if let Err(Some(stdin)) = peer.send(&message::identify::IdentifyStdin.encode(), Some(stdin)) {
            let _ = stdin.into_raw_fd();
        }
        let stdout = rustix_io::dup(io::stdout()).unwrap_or_else(|error| soma_log::fatal!(error, "dup failed"));
        if let Err(Some(stdout)) = peer.send(&message::identify::IdentifyStdout.encode(), Some(stdout)) {
            let _ = stdout.into_raw_fd();
        }
        let pid = process::id() as i32;
        let pid = message::identify::IdentifyClientPid {
            pid,
        };
        let _ = peer.send(&pid.encode(), None);
        for (name, value) in env::vars_os() {
            let mut variable = name.into_vec();
            variable.push(b'=');
            variable.extend_from_slice(&value.into_vec());
            let entry = message::identify::IdentifyEnviron {
                entry: &variable,
            };
            if entry.fits() {
                let _ = peer.send(&entry.encode(), None);
            }
        }
        let _ = peer.send(&message::identify::IdentifyDone.encode(), None);
    }

    /// Port of the exit tail of `client_main()`: print the reason and control framing, optionally wait
    /// for control input, and restore saved control termios before making all standard streams blocking.
    /// Attached `MSG_DETACHKILL` sends SIGHUP to a non-init parent; returns the retained wire exit status.
    fn finish(&self, saved_tio: Option<Termios>) -> i32 {
        let (exit_message, attached, exit_type, flags, exit_value) =
            (self.exit_message(), self.is_attached(), self.exit_type(), self.flags(), self.exit_value());
        let stdout_is_terminal = io::stdout().is_terminal();
        if attached {
            if stdout_is_terminal && let Some(message) = &exit_message {
                write_stdout(&[b"[", message, b"]\n"]);
            }
            if exit_type == Some(MessageType::MSG_DETACHKILL) {
                let _ = self_signals::hang_up_parent();
            }
        } else if flags.intersects(ClientFlags::CONTROL) {
            if let Some(message) = &exit_message {
                write_stdout(&[b"%exit ", message, b"\n"]);
            } else {
                write_stdout(&[b"%exit\n"]);
            }
            flush_stdout();
            if flags.intersects(ClientFlags::CONTROL_WAIT_EXIT) {
                let stdin = io::stdin();
                control_wait_exit::control_wait_exit(stdin.as_fd());
            }
            if flags.intersects(ClientFlags::CONTROL_CONTROL) {
                write_stdout(&[b"\x1B\\"]);
                flush_stdout();
                if let Some(saved_tio) = saved_tio {
                    let _ = apply_termios(io::stdout().as_fd(), OptionalActions::Flush, &saved_tio);
                }
            }
        } else if let Some(message) = &exit_message {
            write_stderr(&[message, b"\n"]);
        }
        set_blocking(io::stdin().as_fd(), true);
        set_blocking(io::stdout().as_fd(), true);
        set_blocking(io::stderr().as_fd(), true);
        if attached
            && !stdout_is_terminal
            && let Some(message) = &exit_message
        {
            write_stdout(&[b"[", message, b"]\n"]);
        }
        exit_value
    }

    /// Port of `client_dispatch_exit_message()`: apply present wire status and reason fields while
    /// preserving omitted values. Invalid partial status is fatal before either field changes.
    fn dispatch_exit_message(&self, payload: &[u8]) {
        let Ok(update) = message::lifecycle::Exit::decode(payload) else {
            soma_log::fatalx!("bad MSG_EXIT size");
        };
        if let Some(exit_value) = update.status {
            self.set_exit_value(exit_value);
        }
        if let Some(exit_message) = update.message {
            self.set_exit_reason(ClientExitReason::Message(BString::from(exit_message)));
        }
    }

    /// Port of `client_dispatch_wait()`: commit the first-message pledge marker, then handle startup,
    /// role-scoped files and exit messages before `MSG_READY`. Pending exit waits for file writes;
    /// `MSG_SHELL` executes immediately with the saved mask. Malformed recognized payloads are fatal.
    fn dispatch_wait(&self, state: &CoreState, message: &mut PeerMessage, process: &mut Process) {
        // Step 1: commit the first-message marker before dispatch, even for unknown frames.
        if !self.pledge_applied() {
            self.set_pledge_applied();
        }
        let header = message.header();
        // Step 2: finish this message's handshake or file effects before the next peer frame.
        match MessageType::try_from(header.message_type).ok() {
            Some(MessageType::MSG_EXIT | MessageType::MSG_SHUTDOWN) => {
                self.dispatch_exit_message(message.payload());
                self.set_exit_pending();
                if !ClientFiles::new(state.client_borrow()).write_left(FileScope::Role) {
                    process.request_exit();
                }
            }
            Some(MessageType::MSG_READY) => {
                if message::lifecycle::Ready::decode(message.payload()).is_err() {
                    soma_log::fatalx!("bad MSG_READY size");
                }
                self.set_attached();
                let _ = self.send(&message::lifecycle::Resize.encode());
            }
            Some(MessageType::MSG_VERSION) => {
                if message::lifecycle::Version::decode(message.payload()).is_err() {
                    soma_log::fatalx!("bad MSG_VERSION size");
                }
                let error = Error::from(ClientError::ConnectionProtocolMismatch {
                    client: PROTOCOL_VERSION,
                    server: header.version(),
                });
                write_stderr(&[&error.message(), b"\n"]);
                self.set_exit_value(1);
                process.request_exit();
            }
            Some(MessageType::MSG_FLAGS) => {
                self.dispatch_flags(message.payload());
            }
            Some(MessageType::MSG_SHELL) => {
                self.dispatch_shell(message.payload(), process);
            }
            Some(MessageType::MSG_DETACH | MessageType::MSG_DETACHKILL) => {
                let _ = self.send(&message::lifecycle::Exiting.encode());
            }
            Some(MessageType::MSG_EXITED) => {
                process.request_exit();
            }
            Some(
                kind @ (MessageType::MSG_READ_OPEN
                | MessageType::MSG_READ_CANCEL
                | MessageType::MSG_WRITE_OPEN
                | MessageType::MSG_WRITE
                | MessageType::MSG_WRITE_CLOSE),
            ) => {
                self.dispatch_file(state, kind, message);
            }
            Some(MessageType::MSG_OLDSTDERR | MessageType::MSG_OLDSTDIN | MessageType::MSG_OLDSTDOUT) => {
                let error = Error::from(ClientError::ConnectionServerTooOld);
                write_stderr(&[&error.message(), b"\n"]);
                process.request_exit();
            }
            _ => {
                soma_log::log_debug!("unknown message type {}", header.message_type);
            }
        };
    }
    /// Port of `client_dispatch_attached()`: update owned flags/reason/exec state and send the exit
    /// handshake, or suspend/run a lock command with upstream signal behavior. `MSG_EXITED` requests
    /// process exit; malformed recognized payloads are fatal and unknown types only produce a log.
    fn dispatch_attached(&self, message: &mut PeerMessage, process: &mut Process) {
        // Step 1: decode only this frame; attachment has already selected the valid message set.
        let header = message.header();
        // Step 2: preserve state-update, peer-handshake and signal/lock effect order within each arm.
        match MessageType::try_from(header.message_type).ok() {
            Some(MessageType::MSG_FLAGS) => {
                self.dispatch_flags(message.payload());
            }
            Some(kind @ (MessageType::MSG_DETACH | MessageType::MSG_DETACHKILL)) => {
                let Ok(detach) = message::lifecycle::Detach::decode(kind, message.payload()) else {
                    soma_log::fatalx!("bad MSG_DETACH string");
                };
                let session = BString::from(detach.session);
                let exit_reason = if kind == MessageType::MSG_DETACHKILL {
                    ClientExitReason::DetachedHangup(session)
                } else {
                    ClientExitReason::Detached(session)
                };
                self.set_exit_type(kind);
                self.set_exit_reason(exit_reason);
                let _ = self.send(&message::lifecycle::Exiting.encode());
            }
            Some(MessageType::MSG_EXEC) => {
                let Ok(exec) = message::lifecycle::Exec::decode(message.payload()) else {
                    soma_log::fatalx!("bad MSG_EXEC string");
                };
                self.set_exec(ClientExecCommand {
                    command: BString::from(exec.command),
                    shell: BString::from(exec.shell),
                });
                self.set_exit_type(MessageType::MSG_EXEC);
                let _ = self.send(&message::lifecycle::Exiting.encode());
            }
            Some(MessageType::MSG_EXIT) => {
                self.dispatch_exit_message(message.payload());
                if !self.has_exit_reason() {
                    self.set_exit_reason(ClientExitReason::Exited);
                }
                let _ = self.send(&message::lifecycle::Exiting.encode());
            }
            Some(MessageType::MSG_EXITED) => {
                if message::lifecycle::Exited::decode(message.payload()).is_err() {
                    soma_log::fatalx!("bad MSG_EXITED size");
                }
                process.request_exit();
            }
            Some(MessageType::MSG_SHUTDOWN) => {
                if message::lifecycle::Shutdown::decode(message.payload()).is_err() {
                    soma_log::fatalx!("bad MSG_SHUTDOWN size");
                }
                let _ = self.send(&message::lifecycle::Exiting.encode());
                self.set_exit_reason(ClientExitReason::ServerExited);
                self.set_exit_value(1);
            }
            Some(MessageType::MSG_SUSPEND) => {
                if message::lifecycle::Suspend::decode(message.payload()).is_err() {
                    soma_log::fatalx!("bad MSG_SUSPEND size");
                }
                let action = SigAction::new(SigHandler::SigDfl, SaFlags::SA_RESTART, SigSet::empty());
                set_signal_dispositions(&[NixSignal::SIGTSTP], &action);
                self.set_suspended(true);
                let _ = self_signals::stop_self();
            }
            Some(MessageType::MSG_LOCK) => {
                self.dispatch_lock(message.payload());
            }
            _ => {
                soma_log::log_debug!("unknown message type {}", header.message_type);
            }
        };
    }

    /// Validates native-width flags before replacing them and logging, identically in both attachment states.
    fn dispatch_flags(&self, payload: &[u8]) {
        let Ok(flags) = message::lifecycle::Flags::decode(payload) else {
            soma_log::fatalx!("bad MSG_FLAGS string");
        };
        let flags = ClientFlags::from_bits_retain(flags.flags);
        self.set_flags(flags);
        soma_log::log_debug!("new flags are {:#x}", flags.bits());
    }

    /// Executes the waiting state's shell response immediately, using its original signal mask.
    /// # Panics
    /// The initiating `-c` request must have retained its command bytes.
    fn dispatch_shell(&self, payload: &[u8], process: &Process) -> ! {
        let Ok(shell) = message::command::Shell::decode(payload) else {
            soma_log::fatalx!("bad MSG_SHELL string");
        };
        let shell = BString::from(shell.shell);
        let command = self.shell_command();
        let flags = self.flags();
        let original_signal_mask = process.original_signal_mask();
        ClientExec {
            shell,
            command,
            login: flags.intersects(ClientFlags::LOGIN),
            restore_stdout: None,
            original_signal_mask,
        }
        .execute();
    }

    /// Routes one waiting-state file frame; opens preserve inherited standard-stream ownership policy.
    /// # Panics
    /// The waiting dispatcher must pass one of its five file message types.
    fn dispatch_file(&self, core: &CoreState, kind: MessageType, message: &PeerMessage) {
        let files = LocalFiles::new(core.client_borrow());
        // A control client keeps using its own stdio for the protocol, so it does not close the stream it hands out.
        let close_received = !self
            .flags()
            .intersects(ClientFlags::CONTROL);
        match kind {
            MessageType::MSG_READ_OPEN => files.read_open(&self.peer, message, true, close_received),
            MessageType::MSG_READ_CANCEL => files.read_cancel(message),
            MessageType::MSG_WRITE_OPEN => files.write_open(&self.peer, message, true, close_received),
            MessageType::MSG_WRITE => files.write_data(message),
            MessageType::MSG_WRITE_CLOSE => files.write_close(message),
            _ => unreachable!("waiting file dispatch received a non-file message"),
        }
    }

    /// Runs the attached lock command with libc signal handling, then acknowledges unlock.
    fn dispatch_lock(&self, payload: &[u8]) {
        let Ok(lock) = message::lifecycle::Lock::decode(payload) else {
            soma_log::fatalx!("bad MSG_LOCK string");
        };
        system::system(lock.command);
        let _ = self.send(&message::lifecycle::Unlock.encode());
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::net;
    use std::{process, time};

    use soma_child::process_environment::ProcessEnvironment;
    use soma_runtime::runtime_startup;
    use soma_text::c_string::c_string_bytes;
    use soma_tmux_ipc::frame;
    use soma_tmux_ipc::frame::WIRE_HEADER_LEN;
    use tokio::runtime;

    use super::*;

    /// A live client-process peer whose other socket end observes production sends.
    fn connected_role(driver: &mut RoleDriver, flags: ClientFlags) -> (ClientRole, net::UnixStream) {
        let (socket, peer) = net::UnixStream::pair().unwrap();
        peer.set_read_timeout(Some(time::Duration::from_secs(2)))
            .unwrap();
        let sender = driver
            .peers_mut()
            .add_peer_fd(socket.into())
            .unwrap();
        (ClientRole::new(sender, flags, None), peer)
    }

    /// Read a complete socket frame without using the production payload encoders or decoders.
    fn read_frame(peer: &mut net::UnixStream) -> (u32, Vec<u8>) {
        use std::io::Read;

        let mut header = [0; WIRE_HEADER_LEN];
        peer.read_exact(&mut header)
            .unwrap();
        let kind = u32::from_ne_bytes(
            header[..4]
                .try_into()
                .unwrap(),
        );
        let length = u32::from_ne_bytes(
            header[4..8]
                .try_into()
                .unwrap(),
        ) & !frame::IMSG_FD_MARK;
        assert!((WIRE_HEADER_LEN as u32..=16_384).contains(&length), "invalid frame length {length}");
        assert_eq!(&header[8..12], &8_u32.to_ne_bytes(), "frame version");
        assert_eq!(&header[12..16], &process::id().to_ne_bytes(), "frame process ID");
        let mut payload = vec![0; length as usize - WIRE_HEADER_LEN];
        peer.read_exact(&mut payload)
            .unwrap();
        (kind, payload)
    }

    mod initial_command {
        use std::io::Read;
        use std::os::unix::net::UnixStream;
        use std::time::Duration;

        use soma_test_harness::child_test::ChildTest;

        use super::*;

        /// Given a live client peer, when the initial shell request is sent, then its frame is empty.
        #[test]
        fn shell_request_has_an_empty_payload() {
            use crate::core::test_support as test_fixtures;
            run_role(|| async {
                // Given
                let owner = test_fixtures::test_core();
                let core = owner.shared_state();
                let mut driver = RoleDriver::start(owner).unwrap();
                let (role, mut peer) = connected_role(&mut driver, ClientFlags::empty());
                let peer_id = role
                    .peer
                    .id();
                core.install_client_role(role);

                // When
                assert_eq!(send_initial_command(&core, MessageType::MSG_SHELL, &[]), Ok(()));
                driver
                    .flush_peer(peer_id)
                    .await
                    .unwrap();

                // Then
                assert_eq!(read_frame(&mut peer), (209, Vec::new()));
                driver.shutdown();
            })
            .unwrap();
        }

        /// Each boundary distinguishes packing failure from send rejection, including the stderr diagnostic.
        #[test]
        fn payload_limits_preserve_send_results_and_stderr() {
            use std::fs;

            use soma_test_harness::child_run;
            // Given
            let root = child_run::new_run_root("initial-command");
            for (size, stderr) in [
                (16_368, b"".as_slice()),
                (16_369, b"failed to send command\n"),
                (16_384, b"failed to send command\n"),
                (16_385, b"command too long\n"),
            ] {
                let child =
                    ChildTest::new("role::client::client_role::tests::initial_command::payload_limit_child")
                        .env("SOMA_INITIAL_COMMAND_PAYLOAD", size.to_string())
                        .env("LC_ALL", "C")
                        .current_dir(&root)
                        .timeout(Duration::from_secs(8));

                // When
                let output = child.output();

                // Then
                assert!(
                    output
                        .status
                        .success(),
                    "payload {size}: {:?}\n{}",
                    output.status,
                    String::from_utf8_lossy(&output.stderr)
                );
                assert_eq!(output.stderr, stderr, "payload {size} diagnostic");
            }
            fs::remove_dir_all(root).unwrap();
        }

        /// A subprocess captures real stderr without redirecting the parent test's standard descriptors.
        #[test]
        fn payload_limit_child() {
            use std::{env, process};

            use tokio::time;

            use crate::core::test_support as test_fixtures;
            let Ok(size) = env::var("SOMA_INITIAL_COMMAND_PAYLOAD") else {
                return;
            };
            let size: usize = size
                .parse()
                .unwrap();
            run_role(|| async {
                // Given
                let owner = test_fixtures::test_core();
                let core = owner.shared_state();
                let mut driver = RoleDriver::start(owner).unwrap();
                let (socket, mut peer) = UnixStream::pair().unwrap();
                peer.set_nonblocking(true)
                    .unwrap();
                let sender = driver
                    .peers_mut()
                    .add_peer_fd(socket.into())
                    .unwrap();
                let peer_id = sender.id();
                core.install_client_role(ClientRole::new(sender, ClientFlags::empty(), None));
                let word = vec![b'x'; size - 4 - 1];

                // When
                let result = send_initial_command(&core, MessageType::MSG_COMMAND, &[&word]);
                time::timeout(Duration::from_secs(2), driver.flush_peer(peer_id))
                    .await
                    .unwrap()
                    .unwrap();

                // Then
                assert_eq!(result, if size == 16_368 { Ok(()) } else { Err(1) }, "payload {size}");
                if size == 16_368 {
                    let mut header = [0; WIRE_HEADER_LEN];
                    peer.read_exact(&mut header)
                        .unwrap();
                    let expected_header =
                        [200_u32, (WIRE_HEADER_LEN + size) as u32, PROTOCOL_VERSION, process::id()];
                    assert_eq!(
                        header.as_slice(),
                        expected_header
                            .map(u32::to_ne_bytes)
                            .concat()
                    );
                    let mut payload = vec![0; size];
                    peer.read_exact(&mut payload)
                        .unwrap();
                    let mut expected = 1_i32
                        .to_ne_bytes()
                        .to_vec();
                    expected.extend_from_slice(&vec![b'x'; size - 4 - 1]);
                    expected.push(0);
                    assert_eq!(payload, expected);
                }
                assert_eq!(
                    peer.read(&mut [0])
                        .unwrap_err()
                        .kind(),
                    io::ErrorKind::WouldBlock
                );
                driver.shutdown();
            })
            .unwrap();
        }
    }

    mod server_start_mode {
        use super::super::{
            BootstrapSignals, ClientFlags, LockOutcome, ServerLock, ServerStartMode, client_fatal_error,
        };

        mod connecting {
            use std::os::unix::ffi::OsStrExt;
            use std::os::unix::net::UnixListener;
            use std::time::Duration;
            use std::{ffi, fs, path, process};

            use bstr::BString;
            use soma_log::logger::{log_add_level, log_close, log_open};
            use soma_test_harness::child_run::new_run_root;
            use soma_test_harness::child_test;
            use soma_test_harness::child_test::ChildTest;

            use super::*;
            use crate::core::test_support::test_core;

            /// Given a held startup lock, when another client contends, then it waits and retries with exact log text.
            #[test]
            fn connect_and_lock_errors_keep_verbose_text_and_retry_policy() {
                use std::fs;
                // Given
                let root = new_run_root("client-errors");
                let child = ChildTest::new(
                    "role::client::client_role::tests::server_start_mode::connecting::error_text_child",
                )
                .env("SOMA_CLIENT_ERROR_TEXT_CHILD", "1")
                .env("LC_ALL", "C")
                .current_dir(&root)
                .timeout(Duration::from_secs(8));
                // When
                let output = child.output();
                // Then
                assert!(
                    output
                        .status
                        .success(),
                    "client error child: {}",
                    String::from_utf8_lossy(&output.stderr)
                );
                let log = fs::read_dir(&root)
                    .unwrap()
                    .map(|entry| {
                        entry
                            .unwrap()
                            .path()
                    })
                    .find(|path| {
                        path.extension()
                            .is_some_and(|extension| extension == "log")
                    })
                    .expect("client error log");
                let log = fs::read_to_string(log).unwrap();
                for expected in [
                    "connect failed: No such file or directory",
                    "connect failed: Connection refused",
                    "open failed: No such file or directory",
                    "flock failed: Resource temporarily unavailable",
                    "flock succeeded",
                ] {
                    assert!(log.contains(expected), "missing {expected:?}: {log}");
                }
                assert!(!log.contains("(os error"), "OS numbers leaked into verbose text: {log}");
                fs::remove_dir_all(root).unwrap();
            }

            /// A child isolates the logger, signal mask and socket paths from other tests.
            #[test]
            fn error_text_child() {
                use std::sync::mpsc;
                use std::sync::mpsc::RecvTimeoutError;
                use std::{env, path, thread};

                use rustix::{fs, io as rustix_io};
                if env::var_os("SOMA_CLIENT_ERROR_TEXT_CHILD").is_none() {
                    return;
                }
                log_add_level();
                log_open(b"client");
                let listener = UnixListener::bind("refused").unwrap();
                drop(listener);
                for (path, expected) in [(b"missing".as_slice(), 2), (b"refused", 111)] {
                    let core = test_core();
                    let signals = BootstrapSignals::block().unwrap();
                    let result = ServerStartMode::ConnectOnly.connect(core, path, ClientFlags::empty(), signals);
                    signals
                        .restore()
                        .unwrap();
                    let Err(failure) = result else {
                        panic!("failed socket connected")
                    };
                    assert_eq!(
                        failure
                            .error
                            .raw_os_error(),
                        Some(expected)
                    );
                }
                assert!(matches!(ServerLock::acquire("missing/lock".into()), LockOutcome::Unlocked));
                let LockOutcome::Proceed(held) = ServerLock::acquire("startup.lock".into()) else {
                    panic!("initial startup lock failed")
                };
                assert_eq!(rustix_io::fcntl_getfd(held.descriptor()).unwrap(), rustix_io::FdFlags::empty());
                assert_eq!(
                    fs::fcntl_getfl(held.descriptor()).unwrap(),
                    fs::OFlags::WRONLY | fs::OFlags::LARGEFILE
                );
                let (sender, receiver) = mpsc::channel();
                let waiter = thread::spawn(move || {
                    sender
                        .send(matches!(ServerLock::acquire("startup.lock".into()), LockOutcome::Retry))
                        .unwrap();
                });
                assert!(
                    matches!(receiver.recv_timeout(Duration::from_millis(50)), Err(RecvTimeoutError::Timeout)),
                    "contending lock did not wait"
                );
                drop(held);
                assert!(
                    receiver
                        .recv_timeout(Duration::from_secs(2))
                        .unwrap(),
                    "contention did not retry"
                );
                waiter
                    .join()
                    .unwrap();
                let LockOutcome::Proceed(lock) = ServerLock::acquire("startup.lock".into()) else {
                    panic!("retry left the startup lock held")
                };
                lock.release();
                assert!(!path::Path::new("startup.lock").exists(), "release kept the lock path");
                log_close();
            }

            /// Given a non-OS runtime failure, when converted for fatal output, then the EINVAL fallback is retained.
            #[test]
            fn runtime_failures_keep_the_invalid_argument_fallback() {
                use std::io;
                // Given
                let errors = [io::Error::from_raw_os_error(5), io::Error::other("runtime stopped")];
                // When / Then
                for (error, expected) in errors
                    .into_iter()
                    .zip([5, 22])
                {
                    assert_eq!(client_fatal_error(error).raw_os_error(), Some(expected));
                }
            }

            /// A private socket/lock directory, removed after the descriptors it contains are closed.
            struct ConnectFixture(path::PathBuf);

            impl ConnectFixture {
                fn new() -> Self {
                    let path = child_test::repo_root()
                        .join("_ref/tmp")
                        .join(format!("app-connect-{}", process::id()));
                    fs::create_dir_all(&path).expect("connect fixture directory");
                    Self(path)
                }

                fn path(&self, name: &[u8]) -> BString {
                    let path = self
                        .0
                        .join(ffi::OsStr::from_bytes(name));
                    BString::from(
                        path.as_os_str()
                            .as_bytes(),
                    )
                }
            }

            impl Drop for ConnectFixture {
                fn drop(&mut self) {
                    fs::remove_dir_all(&self.0).expect("connect fixture cleanup");
                }
            }

            /// Given a path that fills sun_path, when connecting, then length validation preserves the root.
            #[test]
            fn oversized_paths_fail_before_connecting_or_starting_a_server() {
                use rustix::io as rustix_io;
                // Given
                let core = test_core();
                let path = vec![b'x'; 108];
                // When
                let signals = BootstrapSignals::block().unwrap();
                let result = ServerStartMode::ConnectOnly.connect(core, &path, ClientFlags::empty(), signals);
                signals
                    .restore()
                    .unwrap();
                // Then
                let Err(error) = result else {
                    panic!("oversized path connected")
                };
                let (error, core) = error.into_parts();
                assert_eq!(
                    error.raw_os_error(),
                    Some(rustix_io::Errno::NAMETOOLONG.raw_os_error()),
                    "path length error"
                );
                let socket_path = core
                    .server_borrow()
                    .socket_path();
                let socket_path = socket_path
                    .borrow()
                    .clone();
                assert!(socket_path.is_empty(), "failure changed the root");
            }

            /// Given no server and connect-only mode, when connecting, then no lock file or server is created.
            #[test]
            fn connect_only_preserves_the_missing_socket_error() {
                use std::fs;

                use rustix::io as rustix_io;
                // Given
                let fixture = ConnectFixture::new();
                let path = fixture.path(b"absent");
                let core = test_core();
                // When
                let signals = BootstrapSignals::block().unwrap();
                let result = ServerStartMode::ConnectOnly.connect(core, &path, ClientFlags::empty(), signals);
                signals
                    .restore()
                    .unwrap();
                // Then
                let Err(error) = result else {
                    panic!("missing socket connected")
                };
                assert_eq!(
                    error
                        .error
                        .raw_os_error(),
                    Some(rustix_io::Errno::NOENT.raw_os_error()),
                    "missing socket error"
                );
                assert_eq!(
                    fs::read_dir(&fixture.0)
                        .unwrap()
                        .count(),
                    0,
                    "connect-only created a lock"
                );
            }

            /// Given a listening socket with non-UTF-8 path bytes, when connecting, then the client fd is nonblocking.
            #[test]
            fn connected_descriptors_preserve_path_bytes_and_nonblocking_mode() {
                use std::ffi;

                use rustix::{fs, io as rustix_io};
                // Given
                let fixture = ConnectFixture::new();
                let path = fixture.path(b"socket-\xff");
                let listener = UnixListener::bind(ffi::OsStr::from_bytes(&path)).unwrap();
                let core = test_core();
                // When
                let signals = BootstrapSignals::block().unwrap();
                let result = ServerStartMode::ConnectOnly.connect(core, &path, ClientFlags::empty(), signals);
                signals
                    .restore()
                    .unwrap();
                let (fd, _core) = match result {
                    Ok(connected) => connected,
                    Err(error) => panic!("connect failed: {}", error.error),
                };
                // Then
                let flags = fs::fcntl_getfl(&fd).unwrap();
                assert!(flags.contains(fs::OFlags::NONBLOCK), "connected fd is blocking");
                assert_eq!(
                    rustix_io::fcntl_getfd(&fd),
                    Ok(rustix_io::FdFlags::empty()),
                    "connected fd is close-on-exec"
                );
                drop(fd);
                drop(listener);
            }

            /// Given no lock directory, when taking the startup lock, then startup remains allowed without a lock.
            #[test]
            fn an_unopenable_lock_path_allows_unlocked_startup() {
                // Given
                let fixture = ConnectFixture::new();
                let path = fixture.path(b"absent/lock");
                // When
                let result = ServerLock::acquire(path);
                // Then
                assert!(matches!(result, LockOutcome::Unlocked), "unopenable lock changed startup policy");
            }
        }

        #[test]
        fn server_start_mode_makes_connect_and_daemon_choices_explicit() {
            assert_eq!(ServerStartMode::from_flags(ClientFlags::empty()), ServerStartMode::ConnectOnly);
            assert_eq!(ServerStartMode::from_flags(ClientFlags::START_SERVER), ServerStartMode::Daemon);
            assert_eq!(
                ServerStartMode::from_flags(ClientFlags::START_SERVER | ClientFlags::NO_FORK),
                ServerStartMode::Foreground
            );
            assert_eq!(
                ServerStartMode::from_flags(ClientFlags::START_SERVER | ClientFlags::NO_START_SERVER),
                ServerStartMode::ConnectOnly
            );
        }
    }

    mod signals {
        use std::os::unix::process::CommandExt;
        use std::process::Command;

        use rustix::process::test_kill_process;

        use super::*;

        /// Given an attached role, when each sending signal is dispatched, then its complete reply reaches the peer.
        #[test]
        fn attached_signals_send_exact_empty_frames() {
            use std::{env, fs};

            use soma_test_harness::child_run;

            use crate::core::test_support as test_fixtures;
            const ENV: &str = "SOMA_CLIENT_SIGNAL_FRAMES";
            if env::var_os(ENV).is_none() {
                let root = child_run::new_run_root("client-signal-frames");
                let output = child_run::run_child(
                    &root,
                    ENV,
                    "role::client::client_role::tests::signals::attached_signals_send_exact_empty_frames",
                );
                assert!(
                    output
                        .status
                        .success(),
                    "signal child: {output:?}"
                );
                assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"), "child did not run");
                fs::remove_dir_all(root).unwrap();
                return;
            }
            run_role(|| async {
                // Given
                let owner = test_fixtures::test_core();
                let core = owner.shared_state();
                let mut driver = RoleDriver::start(owner).unwrap();
                let (role, mut peer) = connected_role(&mut driver, ClientFlags::LOGIN);
                let peer_id = role
                    .peer
                    .id();
                role.set_attached();
                core.install_client_role(role);

                for (signal, reply) in
                    [(Signal::HUP, 205), (Signal::TERM, 205), (Signal::WINCH, 208), (Signal::CONT, 216)]
                {
                    // When
                    client_signal(&core, signal.as_raw(), driver.io_state());
                    driver
                        .flush_peer(peer_id)
                        .await
                        .unwrap();

                    // Then
                    assert_eq!(read_frame(&mut peer), (reply, Vec::new()), "signal {signal:?}");
                }
                driver.shutdown();
            })
            .unwrap();
        }

        /// Given a suspended attached role, when TERM and CONT arrive, then its reason survives and it wakes.
        #[test]
        fn suspended_termination_preserves_reason_and_continue_wakes() {
            use soma_runtime::runtime_startup;

            use crate::core::test_support as test_fixtures;
            // Given
            let owner = test_fixtures::test_core();
            let core = owner.shared_state();
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let mut driver = RoleDriver::start(owner).unwrap();
            let role = client_role(&mut driver);
            role.set_attached();
            role.set_suspended(true);
            role.set_exit_reason(ClientExitReason::Detached(
                b"work"
                    .as_slice()
                    .into(),
            ));
            core.install_client_role(role);
            // When
            client_signal(&core, Signal::TERM.as_raw(), driver.io_state());
            // Then
            core.with_client_role(|role| {
                assert_eq!(
                    role.exit_message()
                        .unwrap(),
                    BString::from("detached (from session work)")
                );
                assert_eq!(role.exit_value(), 1, "termination status");
                assert!(role.is_suspended(), "TERM resumed the role");
            });
            // When
            client_signal(&core, Signal::CONT.as_raw(), driver.io_state());
            // Then
            assert!(!core.with_client_role(ClientRole::is_suspended), "CONT did not resume the role");
        }

        /// Given a child in another process group, when SIGCHLD is handled, then it is reaped and ECHILD ends.
        #[test]
        fn child_reaping_is_not_limited_to_the_client_process_group() {
            use rustix::process::WaitId;
            use rustix::{io as rustix_io, process};

            use crate::core::test_support as test_fixtures;
            // Given
            let owner = test_fixtures::test_core();
            let core = owner.shared_state();
            let (_runtime, mut driver) = role_driver(owner);
            let mut command = Command::new("/bin/sh");
            command
                .args(["-c", "exit 23"])
                .process_group(0);
            let mut child = command
                .spawn()
                .unwrap();
            let pid = process::Pid::from_raw(child.id() as i32).unwrap();
            let options = process::WaitIdOptions::EXITED | process::WaitIdOptions::NOWAIT;
            process::waitid(WaitId::Pid(pid), options).unwrap();
            // When
            client_signal(&core, Signal::CHILD.as_raw(), driver.io_state());
            client_signal(&core, Signal::CHILD.as_raw(), driver.io_state());
            // Then
            assert_eq!(
                child
                    .try_wait()
                    .unwrap_err()
                    .raw_os_error(),
                Some(rustix_io::Errno::CHILD.raw_os_error()),
                "child not reaped"
            );
            assert_eq!(
                test_kill_process(pid)
                    .map_err(io::Error::from)
                    .unwrap_err()
                    .raw_os_error(),
                Some(rustix_io::Errno::SRCH.raw_os_error()),
                "child remains"
            );
        }
    }

    mod control_terminal {
        use std::io::{Read, Write};
        use std::os::unix::ffi::OsStrExt;
        use std::os::unix::net::UnixListener;
        use std::process::{Command, Stdio};
        use std::time::{Duration, Instant};

        use rustix::termios::{ControlModes, InputModes, OutputModes, SpecialCodeIndex, tcgetattr};
        use soma_test_harness::child_test::ChildTest;

        use super::*;

        /// Given controlled identity and environment bytes, when identifying, then every frame matches in wire order.
        #[test]
        fn identify_sequence_has_exact_payloads() {
            use std::{env, fs, process};

            use soma_test_harness::child_run;

            use crate::core::test_support as test_fixtures;
            const ENV: &str = "SOMA_IDENTIFY_FRAME_CHILD";
            if env::var_os(ENV).is_none() {
                let root = child_run::new_run_root("identify-frames");
                let output = ChildTest::new(
                    "role::client::client_role::tests::control_terminal::identify_sequence_has_exact_payloads",
                )
                .env_clear()
                .env(ENV, "1")
                .env("EMPTY", "")
                .env("RAW", OsStr::from_bytes(b"value-\xff"))
                .env("TERM", "screen")
                .current_dir(&root)
                .timeout(Duration::from_secs(8))
                .output();
                assert!(
                    output
                        .status
                        .success(),
                    "identify child: {output:?}"
                );
                fs::remove_dir_all(root).unwrap();
                return;
            }
            run_role(|| async {
                // Given
                let owner = test_fixtures::test_core();
                let core = owner.shared_state();
                let mut driver = RoleDriver::start(owner).unwrap();
                let flags = ClientFlags::from_bits_retain(0x8000_0040_0000_2002);
                let (role, mut peer) = connected_role(&mut driver, flags);
                let peer_id = role.peer_id();
                // Installed as in production: the driver routes the peer to the role that holds it.
                core.install_client_role(role);
                let term = b"xterm-\xfe";

                // When
                core.with_client_role(|role| {
                    role.send_identify(
                        b"/dev/pts/7",
                        term,
                        &[b"clear=\\E[H\\E[2J", b"colors=256"],
                        b"/work-\xff",
                        TerminalFeatures::from_bits_retain(0x40105),
                    );
                });
                driver
                    .flush_peer(peer_id)
                    .await
                    .unwrap();

                // Then
                let flags = 0x8000_0040_0000_2002_u64.to_ne_bytes();
                let features = 0x40105_i32.to_ne_bytes();
                let pid = (process::id() as i32).to_ne_bytes();
                let expected: [(u32, &[u8]); 11] = [
                    (111, &flags),
                    (111, &flags),
                    (101, b"xterm-\xfe\0"),
                    (109, &features),
                    (102, b"/dev/pts/7\0"),
                    (108, b"/work-\xff\0"),
                    (112, b"clear=\\E[H\\E[2J\0"),
                    (112, b"colors=256\0"),
                    (104, b""),
                    (110, b""),
                    (107, &pid),
                ];
                for (kind, payload) in expected {
                    assert_eq!(read_frame(&mut peer), (kind, payload.to_vec()));
                }
                // Environment iteration order is not a protocol guarantee; its entries and position are.
                let mut environment = Vec::new();
                for _ in 0..4 {
                    let (kind, payload) = read_frame(&mut peer);
                    assert_eq!(kind, 105);
                    environment.push(payload);
                }
                environment.sort();
                assert_eq!(
                    environment,
                    [
                        b"EMPTY=\0".to_vec(),
                        b"RAW=value-\xff\0".to_vec(),
                        b"SOMA_IDENTIFY_FRAME_CHILD=1\0".to_vec(),
                        b"TERM=screen\0".to_vec(),
                    ]
                );
                assert_eq!(read_frame(&mut peer), (106, Vec::new()));
                driver.shutdown();
            })
            .unwrap();
        }

        /// Given a real PTY client, when control mode starts and exits, then raw flags and saved state agree.
        #[test]
        fn control_control_preserves_zero_based_raw_mode_and_restores_the_terminal() {
            use std::{env, fs, thread};

            use soma_platform::pty;
            use soma_test_harness::child_run;
            use soma_tmux_ipc::frame;
            // Given
            let root = child_run::new_run_root("client-terminal");
            let path = root.join("socket");
            let listener = UnixListener::bind(&path).unwrap();
            listener
                .set_nonblocking(true)
                .unwrap();
            let (_master, slave) = pty::open_pty(None, None)
                .unwrap()
                .into_parts();
            let saved = tcgetattr(&slave).unwrap();
            let mut command = Command::new("/usr/bin/timeout");
            command
                .args(["--kill-after=1s", "8s"])
                .arg(env::current_exe().unwrap())
                .args([
                    "--exact",
                    "role::client::client_role::tests::control_terminal::client_child",
                    "--nocapture",
                ]);
            command
                .env("SOMA_CLIENT_TERMINAL_SOCKET", "socket")
                .env("TERM", "")
                .env("LC_ALL", "C");
            command.current_dir(&root);
            command
                .stdin(Stdio::from(
                    slave
                        .as_fd()
                        .try_clone_to_owned()
                        .unwrap(),
                ))
                .stdout(Stdio::from(
                    slave
                        .as_fd()
                        .try_clone_to_owned()
                        .unwrap(),
                ))
                .stderr(Stdio::piped());
            let child = command
                .spawn()
                .unwrap();
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut peer = loop {
                match listener.accept() {
                    Ok((peer, _)) => break peer,
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                        assert!(Instant::now() < deadline, "client did not connect");
                        thread::yield_now();
                    }
                    Err(error) => panic!("client accept: {error}"),
                }
            };
            peer.set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut tty_name = Vec::new();
            // When
            loop {
                let mut header = [0; WIRE_HEADER_LEN];
                peer.read_exact(&mut header)
                    .unwrap();
                let message_type = MessageType::try_from(u32::from_ne_bytes(
                    header[..4]
                        .try_into()
                        .unwrap(),
                ))
                .unwrap();
                let length = u32::from_ne_bytes(
                    header[4..8]
                        .try_into()
                        .unwrap(),
                ) & !frame::IMSG_FD_MARK;
                let mut payload = vec![0; length as usize - WIRE_HEADER_LEN];
                peer.read_exact(&mut payload)
                    .unwrap();
                if message_type == MessageType::MSG_IDENTIFY_TTYNAME {
                    tty_name = payload;
                } else if message_type == MessageType::MSG_IDENTIFY_TERM {
                    assert_eq!(payload, b"\0", "empty TERM changed");
                } else if message_type == MessageType::MSG_IDENTIFY_DONE {
                    break;
                }
            }
            // Then
            let expected_name = ttyname(&slave, Vec::new()).unwrap();
            assert_eq!(c_string_bytes(&tty_name), expected_name.as_bytes(), "tty name");
            let raw = tcgetattr(&slave).unwrap();
            assert_eq!(raw.input_modes, InputModes::ICRNL | InputModes::IXANY, "control input flags");
            assert_eq!(raw.output_modes, OutputModes::OPOST | OutputModes::ONLCR, "control output flags");
            assert!(
                raw.local_modes
                    .is_empty(),
                "saved local flags leaked into raw mode"
            );
            assert_eq!(raw.special_codes[SpecialCodeIndex::VMIN], 1, "minimum read");
            assert_eq!(raw.special_codes[SpecialCodeIndex::VTIME], 0, "read timer");
            assert_eq!(raw.input_speed(), saved.input_speed());
            assert_eq!(raw.output_speed(), saved.output_speed());
            assert_eq!(raw.line_discipline, 0, "control line discipline");
            for index in [
                SpecialCodeIndex::VINTR,
                SpecialCodeIndex::VQUIT,
                SpecialCodeIndex::VERASE,
                SpecialCodeIndex::VKILL,
                SpecialCodeIndex::VEOF,
                SpecialCodeIndex::VTIME,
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
            ] {
                assert_eq!(raw.special_codes[index], 0, "control code {index:?}");
            }
            // Linux's baud encodings are not exposed as rustix mode constants.
            let output_baud_mask = ControlModes::from_bits_retain(0x100f);
            let speed_mask = ControlModes::from_bits_retain(0x100f_100f);
            assert_eq!(
                raw.control_modes & !speed_mask,
                ControlModes::CREAD | ControlModes::CS8 | ControlModes::HUPCL,
                "control flags inherited non-speed bits"
            );
            assert_eq!(raw.control_modes & speed_mask, saved.control_modes & output_baud_mask, "baud bits");
            // When
            let mut exit = Vec::new();
            for word in [u32::from(MessageType::MSG_EXIT), WIRE_HEADER_LEN as u32, PROTOCOL_VERSION, 0] {
                exit.extend_from_slice(&word.to_ne_bytes());
            }
            peer.write_all(&exit)
                .unwrap();
            let output = child
                .wait_with_output()
                .unwrap();
            // Then
            assert!(
                output
                    .status
                    .success(),
                "client failed: {:?}\n{}",
                output.status,
                String::from_utf8_lossy(&output.stderr)
            );
            let restored = tcgetattr(&slave).unwrap();
            assert_eq!(format!("{restored:?}"), format!("{saved:?}"), "terminal was not restored");
            fs::remove_dir_all(root).unwrap();
        }

        /// A subprocess owns standard descriptors and signal dispositions, never those of the parent test.
        #[test]
        fn client_child() {
            use std::{env, process};

            use crate::core::test_support as test_fixtures;
            let Some(path) = env::var_os("SOMA_CLIENT_TERMINAL_SOCKET") else {
                return;
            };
            let core = test_fixtures::test_core();
            core.set_socket_path(
                path.into_vec()
                    .into(),
            );
            // The parent checks the status: like `main()`, the child exits with it, whether or not the
            // client already ended the process itself.
            process::exit(client_main(
                core,
                &[],
                None,
                ClientFlags::CONTROL | ClientFlags::CONTROL_CONTROL,
                TerminalFeatures::empty(),
            ));
        }
    }

    mod command_exit {
        use std::io::{Read, Write};
        use std::os::unix::net::{UnixListener, UnixStream};
        use std::process;
        use std::process::{Command, Stdio};
        use std::time::{Duration, Instant};

        use soma_tmux_ipc::frame;

        use super::*;

        const SOCKET_ENV: &str = "SOMA_COMMAND_EXIT_SOCKET";
        const CHILD: &str = "role::client::client_role::tests::command_exit::client_child";

        /// Reads one frame the client sent, or `None` once the client has closed its socket.
        fn read_client_frame(peer: &mut UnixStream) -> Option<u32> {
            let mut header = [0; WIRE_HEADER_LEN];
            match peer.read_exact(&mut header) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return None,
                Err(error) => panic!("client frame: {error}"),
            }
            let kind = u32::from_ne_bytes(
                header[..4]
                    .try_into()
                    .unwrap(),
            );
            let length = u32::from_ne_bytes(
                header[4..8]
                    .try_into()
                    .unwrap(),
            ) & !frame::IMSG_FD_MARK;
            let mut payload = vec![0; length as usize - WIRE_HEADER_LEN];
            peer.read_exact(&mut payload)
                .unwrap();
            Some(kind)
        }

        /// Frames one message as the server sends it.
        fn server_frame(message: &Outgoing) -> Vec<u8> {
            let payload = message.payload();
            let header =
                frame::FrameHeader::outgoing(message.message_type(), process::id()).encode(payload.len(), false);
            [&header[..], payload].concat()
        }

        /// Given a command client whose stdout pipe is full when `MSG_EXIT` arrives, when the server exits it,
        /// then every byte reaches stdout, the wire status and reason survive and, as upstream, the client sends
        /// only `MSG_WRITE_READY` after its command: leaving does not close the stream with `MSG_WRITE_DONE`.
        #[test]
        fn exit_with_unwritten_output_delivers_it_without_closing_the_stream() {
            use std::{env, fs, thread};

            use soma_test_harness::{child_run, child_test};
            // Given
            let root = child_run::new_run_root("command-exit");
            let listener = UnixListener::bind(root.join("socket")).unwrap();
            listener
                .set_nonblocking(true)
                .unwrap();
            let mut command = Command::new("/usr/bin/timeout");
            command
                .args(["--kill-after=1s", "8s"])
                .arg(env::current_exe().unwrap())
                .args(["--exact", CHILD, "--nocapture"]);
            command
                .env(SOCKET_ENV, "socket")
                .env("TERM", "")
                .env("LC_ALL", "C")
                .current_dir(&root);
            command
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            let mut child = command
                .spawn()
                .unwrap();
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut peer = loop {
                match listener.accept() {
                    Ok((peer, _)) => break peer,
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                        assert!(Instant::now() < deadline, "client did not connect");
                        thread::yield_now();
                    }
                    Err(error) => panic!("client accept: {error}"),
                }
            };
            peer.set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            while read_client_frame(&mut peer).expect("client closed before its command")
                != u32::from(MessageType::MSG_COMMAND)
            {}
            // More than a pipe holds, so bytes are still unwritten when MSG_EXIT is dispatched.
            let marker = b"<<soma-command-exit>>";
            let mut output = marker.to_vec();
            output.extend((0..192_000).map(|index| b'a' + (index % 26) as u8));
            let mut frames = server_frame(
                &message::file::WriteOpen {
                    stream: 1,
                    fd: 1,
                    flags: 0,
                    path: None,
                }
                .encode(),
            );
            for chunk in output.chunks(16_000) {
                frames.extend(server_frame(
                    &message::file::WriteData {
                        stream: 1,
                        data: chunk,
                    }
                    .encode(),
                ));
            }
            frames.extend(server_frame(
                &message::lifecycle::Exit {
                    status: 3,
                    message: Some(b"bye"),
                }
                .encode(),
            ));

            // When
            peer.write_all(&frames)
                .unwrap();
            let mut stdout = Vec::new();
            child
                .stdout
                .take()
                .unwrap()
                .read_to_end(&mut stdout)
                .unwrap();
            let mut sent = Vec::new();
            while let Some(kind) = read_client_frame(&mut peer) {
                sent.push(kind);
            }
            let result = child
                .wait_with_output()
                .unwrap();

            // Then
            child_test::assert_one_test_ran(CHILD, &stdout, &result.stderr);
            assert_eq!(
                result
                    .status
                    .code(),
                Some(3),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
            let start = stdout
                .windows(marker.len())
                .position(|window| window == marker)
                .expect("client output missing");
            assert!(stdout[start..].starts_with(&output), "client output was cut short");
            assert!(
                result
                    .stderr
                    .windows(4)
                    .any(|window| window == b"bye\n"),
                "exit reason missing"
            );
            assert_eq!(sent, [u32::from(MessageType::MSG_WRITE_READY)], "frames after the command");
            fs::remove_dir_all(root).unwrap();
        }

        /// A subprocess runs the client on the test's descriptors and exits with its status, as `main()` does.
        #[test]
        fn client_child() {
            use std::{env, process};

            use crate::core::test_support as test_fixtures;
            let Some(path) = env::var_os(SOCKET_ENV) else {
                return;
            };
            let core = test_fixtures::test_core();
            core.set_socket_path(
                path.into_vec()
                    .into(),
            );
            let arguments: [&[u8]; 1] = [b"list-sessions"];
            process::exit(client_main(core, &arguments, None, ClientFlags::empty(), TerminalFeatures::empty()));
        }
    }

    mod dispatch {
        use soma_runtime::runtime_startup;
        use soma_tmux_ipc::frame::FrameHeader;

        use super::*;
        use crate::core::test_support as test_fixtures;
        use crate::test_fixtures::received_message;

        fn wire_message(message_type: u32, payload: &[u8]) -> PeerMessage {
            received_message(
                FrameHeader {
                    message_type,
                    encoded_len: (WIRE_HEADER_LEN + payload.len()) as u32,
                    peer_id: PROTOCOL_VERSION,
                    process_id: 0,
                },
                payload,
                None,
            )
        }

        /// Given a live peer, when waiting and attached requests arrive, then each production reply is byte-exact.
        #[test]
        fn dispatch_replies_have_exact_empty_payloads() {
            use crate::core::test_support as test_fixtures;
            run_role(|| async {
                // Given
                let owner = test_fixtures::test_core();
                let core = owner.shared_state();
                let mut driver = RoleDriver::start(owner).unwrap();
                let (role, mut peer) = connected_role(&mut driver, ClientFlags::LOGIN);
                let peer_id = role
                    .peer
                    .id();
                core.install_client_role(role);

                // When / Then
                for kind in [201, 202] {
                    client_dispatch(&core, Some(&mut wire_message(kind, b"session\0")), &mut driver);
                    driver
                        .flush_peer(peer_id)
                        .await
                        .unwrap();
                    assert_eq!(read_frame(&mut peer), (205, Vec::new()), "waiting detach {kind}");
                }
                client_dispatch(&core, Some(&mut wire_message(207, b"")), &mut driver);
                driver
                    .flush_peer(peer_id)
                    .await
                    .unwrap();
                assert_eq!(read_frame(&mut peer), (208, Vec::new()));
                assert!(core.with_client_role(ClientRole::is_attached));

                let exit_status = 7_i32.to_ne_bytes();
                let requests: [(u32, &[u8], u32); 6] = [
                    (201, b"session\0", 205),
                    (202, b"session\0", 205),
                    (217, b"printf ok\0/bin/sh\0", 205),
                    (203, &exit_status, 205),
                    (210, b"", 205),
                    (206, b"exit 0\0", 215),
                ];
                for (kind, payload, reply) in requests {
                    client_dispatch(&core, Some(&mut wire_message(kind, payload)), &mut driver);
                    driver
                        .flush_peer(peer_id)
                        .await
                        .unwrap();
                    assert_eq!(read_frame(&mut peer), (reply, Vec::new()), "attached request {kind}");
                }
                driver.shutdown();
            })
            .unwrap();
        }

        /// Given a waiting client, when unknown wire types arrive, then only its pledge state changes.
        #[test]
        fn unknown_types_leave_waiting_clients_running() {
            assert_unknown_types_leave_client_running(false);
        }

        /// Given an attached client, when unknown wire types arrive, then its role state does not change.
        #[test]
        fn unknown_types_leave_attached_clients_running() {
            assert_unknown_types_leave_client_running(true);
        }

        fn assert_unknown_types_leave_client_running(attached: bool) {
            // Given
            let owner = test_fixtures::test_core();
            let core = owner.shared_state();
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let mut driver = RoleDriver::start(owner).unwrap();
            core.install_client_role(client_role(&mut driver));
            if attached {
                core.with_client_role(ClientRole::set_attached);
            }

            // When
            for wire in [0, 100, 103, 113, 199, 200, 219, 299, 309, u32::MAX] {
                client_dispatch(&core, Some(&mut wire_message(wire, b"ignored-\xff")), &mut driver);
            }

            // Then
            core.with_client_role(|role| {
                assert_eq!(role.is_attached(), attached);
                assert_eq!(role.pledge_applied(), !attached);
                assert_eq!(role.flags(), ClientFlags::LOGIN);
                assert_eq!(role.exit_value(), 0);
                assert!(!role.exit_pending());
                assert_eq!(role.exit_message(), None);
            });
        }

        /// Given a waiting client, when an exit arrives, then raw reason and status are retained before exit.
        #[test]
        fn waiting_exit_keeps_wire_status_and_reason() {
            assert_exit_wire_status_and_reason(false, 203);
        }

        /// Given a waiting client, when shutdown arrives, then it uses the same status and reason payload as exit.
        #[test]
        fn waiting_shutdown_keeps_wire_status_and_reason() {
            assert_exit_wire_status_and_reason(false, 210);
        }

        /// Given a waiting client with a reason, when shutdown contains only a status, then the reason survives.
        #[test]
        fn waiting_four_byte_shutdown_preserves_the_previous_reason() {
            use soma_runtime::runtime_startup;

            use crate::core::test_support as test_fixtures;
            // Given
            let owner = test_fixtures::test_core();
            let core = owner.shared_state();
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let mut driver = RoleDriver::start(owner).unwrap();
            core.install_client_role(client_role(&mut driver));
            core.with_client_role(|role| {
                role.set_exit_value(3);
                role.set_exit_reason(ClientExitReason::Message(BString::from(b"previous-\xff")));
            });

            // When
            client_dispatch(&core, Some(&mut wire_message(210, &7_i32.to_ne_bytes())), &mut driver);

            // Then
            core.with_client_role(|role| {
                assert_eq!(role.exit_value(), 7);
                assert_eq!(role.exit_message(), Some(BString::from(b"previous-\xff")));
                assert!(role.exit_pending());
                assert!(role.pledge_applied());
                assert!(!role.is_attached());
            });
            assert!(
                driver
                    .process_mut()
                    .exit_requested()
            );
        }

        /// Given an attached client, when exit arrives, then status and reason survive without marking exit pending.
        #[test]
        fn attached_exit_keeps_wire_status_and_reason() {
            assert_exit_wire_status_and_reason(true, 203);
        }

        fn assert_exit_wire_status_and_reason(attached: bool, wire: u32) {
            // Given
            let owner = test_fixtures::test_core();
            let core = owner.shared_state();
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let mut driver = RoleDriver::start(owner).unwrap();
            core.install_client_role(client_role(&mut driver));
            if attached {
                core.with_client_role(ClientRole::set_attached);
            }
            let mut payload = 7_i32
                .to_ne_bytes()
                .to_vec();
            payload.extend_from_slice(b"reason-\xff\0");

            // When
            client_dispatch(&core, Some(&mut wire_message(wire, &payload)), &mut driver);

            // Then
            core.with_client_role(|role| {
                assert_eq!(role.exit_value(), 7);
                assert_eq!(role.exit_message(), Some(BString::from(b"reason-\xff")));
                assert_eq!(role.exit_pending(), !attached);
                assert_eq!(role.pledge_applied(), !attached);
            });
        }

        /// Given an existing exit, when an empty payload arrives, then status and reason survive.
        #[test]
        fn empty_exit_keeps_the_previous_status_and_reason() {
            use soma_runtime::runtime_startup;

            use crate::core::test_support as test_fixtures;
            // Given
            let core = test_fixtures::test_core();
            let root = core.shared_state();
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let mut driver = RoleDriver::start(core).unwrap();
            root.install_client_role(client_role(&mut driver));
            root.with_client_role(|role| {
                role.set_exit_value(7);
                role.set_exit_reason(ClientExitReason::Message(BString::from(b"reason-\xff")));
            });

            // When
            root.with_client_role(|role| role.dispatch_exit_message(&[]));

            // Then
            root.with_client_role(|role| {
                assert_eq!(role.exit_value(), 7);
                assert_eq!(role.exit_message(), Some(BString::from(b"reason-\xff")));
            });
        }

        /// Given an attached role, when server flags arrive, then every wire bit is retained without process access.
        #[test]
        fn attached_flags_preserve_unknown_wire_bits() {
            use soma_runtime::runtime_startup;

            use crate::core::test_support as test_fixtures;
            // Given
            let core = test_fixtures::test_core();
            let root = core.shared_state();
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let mut driver = RoleDriver::start(core).unwrap();
            root.install_client_role(client_role(&mut driver));
            let flags = ClientFlags::CONTROL.bits() | (1_u64 << 63);
            let mut message = received_message(
                FrameHeader {
                    message_type: u32::from(MessageType::MSG_FLAGS),
                    encoded_len: (WIRE_HEADER_LEN + size_of::<u64>()) as u32,
                    peer_id: PROTOCOL_VERSION,
                    process_id: 0,
                },
                &flags.to_ne_bytes(),
                None,
            );

            // When
            root.with_client_role(|role| role.dispatch_attached(&mut message, driver.process_mut()));

            // Then
            assert_eq!(
                root.with_client_role(|role| role
                    .flags()
                    .bits()),
                flags,
                "wire flags"
            );
        }

        /// Given an attached role, when READY carries a byte, then it is ignored without changing exit state.
        #[test]
        fn attached_ready_with_nonempty_payload_is_ignored() {
            use soma_runtime::runtime_startup;

            use crate::core::test_support as test_fixtures;
            // Given
            let owner = test_fixtures::test_core();
            let core = owner.shared_state();
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let mut driver = RoleDriver::start(owner).unwrap();
            core.install_client_role(client_role(&mut driver));
            core.with_client_role(|role| {
                role.set_attached();
                role.set_exit_value(7);
                role.set_exit_reason(ClientExitReason::Message(BString::from(b"reason-\xff")));
            });

            // When
            client_dispatch(&core, Some(&mut wire_message(207, b"x")), &mut driver);

            // Then
            core.with_client_role(|role| {
                assert!(role.is_attached());
                assert_eq!(role.exit_value(), 7);
                assert_eq!(role.exit_message(), Some(BString::from(b"reason-\xff")));
                assert!(!role.exit_pending());
            });
        }

        /// Given a waiting role, when server flags arrive, then pledge state is committed and wire bits survive.
        #[test]
        fn waiting_flags_commit_pledge_and_preserve_wire_bits() {
            use tokio::runtime;

            use crate::core::test_support as test_fixtures;
            // Given
            let core = test_fixtures::test_core();
            let root = core.shared_state();
            let runtime = runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let mut driver = RoleDriver::start(core).unwrap();
            root.install_client_role(client_role(&mut driver));
            let flags = ClientFlags::LOGIN.bits() | (1_u64 << 63);
            let mut message = received_message(
                FrameHeader {
                    message_type: u32::from(MessageType::MSG_FLAGS),
                    encoded_len: (WIRE_HEADER_LEN + size_of::<u64>()) as u32,
                    peer_id: PROTOCOL_VERSION,
                    process_id: 0,
                },
                &flags.to_ne_bytes(),
                None,
            );

            // When
            let process = driver
                .io_state()
                .process();
            root.with_client_role(|role| role.dispatch_wait(&root, &mut message, process));

            // Then
            root.with_client_role(|role| {
                assert!(role.pledge_applied(), "waiting dispatch did not commit pledge state");
                assert_eq!(
                    role.flags()
                        .bits(),
                    flags,
                    "wire flags"
                );
            });
        }
    }

    fn client_role(driver: &mut RoleDriver) -> ClientRole {
        use std::os::unix::net::UnixStream;

        let (socket, peer) = UnixStream::pair().unwrap();
        let sender = driver
            .peers_mut()
            .add_peer_fd(socket.into())
            .unwrap();
        drop(peer);
        ClientRole::new(sender, ClientFlags::LOGIN, Some(BString::from(b"printf \xff".as_slice())))
    }

    /// A role driver for tests that only need a role state, never its I/O.
    fn role_driver(owner: CoreOwner) -> (runtime::Runtime, RoleDriver) {
        let runtime = runtime_startup::build_current_thread().unwrap();
        let driver = {
            let _entered = runtime.enter();
            RoleDriver::start(owner).unwrap()
        };
        (runtime, driver)
    }

    #[test]
    fn explicit_exec_environment_does_not_mutate_the_client_process() {
        use std::env;
        let before = env::vars_os().collect::<Vec<_>>();
        let inherited = ProcessEnvironment::capture();
        let inherited = inherited.child_view();
        let _exec_environment = inherited.with_variable(b"SHELL", b"/bin/explicit");

        assert_eq!(env::vars_os().collect::<Vec<_>>(), before);
    }

    fn assert_exit_message(role: &ClientRole, reason: ClientExitReason, expected: &[u8]) {
        role.set_exit_reason(reason);
        let message = role
            .exit_message()
            .unwrap();
        assert_eq!(&message[..], expected);
    }

    #[test]
    fn exit_reasons_keep_client_messages_exact() {
        use crate::core::test_support as test_fixtures;
        let (runtime, mut driver) = role_driver(test_fixtures::test_core());
        let _entered = runtime.enter();
        let role = client_role(&mut driver);
        assert_eq!(role.exit_message(), None);

        assert_exit_message(
            &role,
            ClientExitReason::Detached(BString::from(b"work".as_slice())),
            b"detached (from session work)",
        );
        assert_exit_message(
            &role,
            ClientExitReason::DetachedHangup(BString::from(b"work".as_slice())),
            b"detached and SIGHUP (from session work)",
        );
        assert_exit_message(&role, ClientExitReason::Exited, b"exited");
        assert_exit_message(&role, ClientExitReason::LostTty, b"lost tty");
        assert_exit_message(&role, ClientExitReason::Terminated, b"terminated");
        assert_exit_message(&role, ClientExitReason::LostServer, b"server exited unexpectedly");
        assert_exit_message(&role, ClientExitReason::ServerExited, b"server exited");
        assert_exit_message(&role, ClientExitReason::Message(BString::from(b"custom".as_slice())), b"custom");
    }

    #[test]
    fn exec_wire_data_and_shell_command_are_owned_bytes() {
        use crate::core::test_support as test_fixtures;
        let (runtime, mut driver) = role_driver(test_fixtures::test_core());
        let _entered = runtime.enter();
        let role = client_role(&mut driver);
        let exec = ClientExecCommand {
            command: BString::from(b"echo \xff".as_slice()),
            shell: BString::from(b"/bin/sh".as_slice()),
        };
        assert_eq!(role.shell_command(), BString::from(b"printf \xff".as_slice()));

        role.set_exec(exec);
        let exec = role.take_exec();
        drop(role);
        assert_eq!(exec.command, BString::from(b"echo \xff".as_slice()));
        assert_eq!(exec.shell, BString::from(b"/bin/sh".as_slice()));
    }

    /// The server end of a client process's connection, collecting whole frames without blocking the role's thread.
    struct FileServer {
        socket: net::UnixStream,
        bytes: Vec<u8>,
    }

    impl FileServer {
        /// Takes what has arrived and returns the complete frames, as `(type, payload)`.
        fn frames(&mut self) -> Vec<(u32, Vec<u8>)> {
            use std::io::{ErrorKind, Read};

            let mut chunk = [0; 4096];
            loop {
                match self
                    .socket
                    .read(&mut chunk)
                {
                    Ok(0) => break,
                    Ok(read) => self
                        .bytes
                        .extend_from_slice(&chunk[..read]),
                    Err(error) if error.kind() == ErrorKind::WouldBlock => break,
                    Err(error) => panic!("server socket failed: {error}"),
                }
            }
            let mut frames = Vec::new();
            while self
                .bytes
                .len()
                >= WIRE_HEADER_LEN
            {
                let kind = u32::from_ne_bytes(
                    self.bytes[..4]
                        .try_into()
                        .unwrap(),
                );
                let length = u32::from_ne_bytes(
                    self.bytes[4..8]
                        .try_into()
                        .unwrap(),
                ) as usize;
                if self
                    .bytes
                    .len()
                    < length
                {
                    break;
                }
                let frame: Vec<u8> = self
                    .bytes
                    .drain(..length)
                    .collect();
                frames.push((kind, frame[WIRE_HEADER_LEN..].to_vec()));
            }
            frames
        }
    }

    /// Connects a client process to its server with the role installed before any turn, as `client_main` does, so
    /// the role holds the peer and its turns keep it.
    fn file_client(state: &CoreState, driver: &mut RoleDriver) -> (PeerSender, FileServer) {
        let (socket, remote) = net::UnixStream::pair().unwrap();
        remote
            .set_nonblocking(true)
            .unwrap();
        let peer = driver
            .peers_mut()
            .add_peer_fd(socket.into())
            .unwrap();
        state.install_client_role(ClientRole::new(peer.clone(), ClientFlags::empty(), None));
        let server = FileServer {
            socket: remote,
            bytes: Vec::new(),
        };
        (peer, server)
    }

    /// A file frame as peer dispatch delivers it; the file operations read only its payload.
    fn file_message(payload: &[u8]) -> PeerMessage {
        use soma_tmux_ipc::frame::FrameHeader;

        use crate::test_fixtures::received_message;

        received_message(
            FrameHeader {
                message_type: 0,
                encoded_len: 0,
                peer_id: 8,
                process_id: 0,
            },
            payload,
            None,
        )
    }

    /// Runs the role loop's file pass and process turns until `done` sees the frames it waits for. The streams opened
    /// before the first turn, as a dispatch in the previous turn opens them, so the file pass comes first.
    async fn run_file_passes(
        state: &CoreState,
        driver: &mut RoleDriver,
        server: &mut FileServer,
        mut done: impl FnMut(&[(u32, Vec<u8>)]) -> bool,
    ) -> Vec<(u32, Vec<u8>)> {
        use tokio::time::timeout;

        let mut frames = Vec::new();
        let finished = timeout(time::Duration::from_secs(2), async {
            while !done(&frames) {
                dispatch_client_files(state, driver);
                driver
                    .process_turn()
                    .await
                    .unwrap();
                frames.extend(server.frames());
            }
        })
        .await;
        assert!(finished.is_ok(), "the file pass did not finish the stream; frames so far: {frames:?}");
        frames
    }

    /// A read stream started by the file pass sends the file's bytes, then MSG_READ_DONE, and its record is released.
    #[test]
    fn the_file_pass_reads_a_stream_to_the_server_and_releases_it() {
        use std::fs;

        use soma_test_harness::child_run;
        use soma_tmux_ipc::message::file::ReadOpen;

        use crate::core::test_support;
        use crate::driver::run_role;

        let root_dir = child_run::new_run_root("client-file-read");
        let path = root_dir.join("payload");
        fs::write(&path, b"raw\0\xff").unwrap();
        run_role(|| async {
            // Given
            let owner = test_support::test_core();
            let root = owner.shared_state();
            let mut driver = RoleDriver::start(owner).unwrap();
            let (peer, mut server) = file_client(&root, &mut driver);
            let open = ReadOpen {
                stream: 5,
                fd: -1,
                path: Some(
                    path.as_os_str()
                        .as_encoded_bytes(),
                ),
            }
            .encode();
            LocalFiles::new(root.client_borrow()).read_open(&peer, &file_message(open.payload()), false, false);

            // When
            let done = u32::from(MessageType::MSG_READ_DONE);
            let frames = run_file_passes(&root, &mut driver, &mut server, |frames| {
                frames
                    .iter()
                    .any(|(kind, _)| *kind == done)
            })
            .await;
            run_file_passes(&root, &mut driver, &mut server, |_| {
                root.client_borrow()
                    .files()
                    .with_registry(|registry| {
                        registry
                            .client_file_keys_all()
                            .count()
                    })
                    == 0
            })
            .await;

            // Then
            let stream = 5_i32.to_ne_bytes();
            assert_eq!(
                frames,
                [
                    (u32::from(MessageType::MSG_READ), [stream.as_slice(), b"raw\0\xff"].concat()),
                    (done, [stream, 0_i32.to_ne_bytes()].concat()),
                ]
            );
        })
        .unwrap();
        fs::remove_dir_all(root_dir).unwrap();
    }

    /// A write stream the server closes before its bytes reach the file finishes once the file pass writes them.
    #[test]
    fn the_file_pass_finishes_a_closed_write_after_writing_its_bytes() {
        use std::fs;

        use soma_test_harness::child_run;
        use soma_tmux_ipc::message::file::{WriteData, WriteOpen};

        use crate::core::test_support;
        use crate::driver::run_role;

        let root_dir = child_run::new_run_root("client-file-write");
        let path = root_dir.join("payload");
        run_role(|| async {
            // Given
            let owner = test_support::test_core();
            let root = owner.shared_state();
            let mut driver = RoleDriver::start(owner).unwrap();
            let (peer, mut server) = file_client(&root, &mut driver);
            let files = LocalFiles::new(root.client_borrow());
            let open = WriteOpen {
                stream: 5,
                fd: -1,
                flags: 0,
                path: Some(
                    path.as_os_str()
                        .as_encoded_bytes(),
                ),
            }
            .encode();
            files.write_open(&peer, &file_message(open.payload()), false, false);
            let data = WriteData {
                stream: 5,
                data: b"raw\0\xff",
            }
            .encode();
            files.write_data(&file_message(data.payload()));
            files.write_close(&file_message(&5_i32.to_ne_bytes()));
            assert!(
                ClientFiles::new(root.client_borrow()).write_left(FileScope::Role),
                "close waits for the queued bytes"
            );

            // When
            let done = u32::from(MessageType::MSG_WRITE_DONE);
            let frames = run_file_passes(&root, &mut driver, &mut server, |frames| {
                frames
                    .iter()
                    .any(|(kind, _)| *kind == done)
            })
            .await;

            // Then
            assert_eq!(fs::read(&path).unwrap(), b"raw\0\xff");
            let ok = [5_i32.to_ne_bytes(), 0_i32.to_ne_bytes()].concat();
            assert_eq!(frames, [(u32::from(MessageType::MSG_WRITE_READY), ok.clone()), (done, ok)]);
        })
        .unwrap();
        fs::remove_dir_all(root_dir).unwrap();
    }
}
