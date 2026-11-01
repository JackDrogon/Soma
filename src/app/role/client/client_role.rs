//! Client process state, identify/dispatch and terminal/exec teardown, corresponding to tmux `client.c`.

use super::server_lock::{LockOutcome, ServerLock};
use crate::app::role::server::server_start;

use crate::app::CoreOwner;
use crate::app::core::CoreState;
use crate::app::driver::{IoState, RoleDriver, run_role};
use crate::client::file::FileScope;
use crate::client::file::{
    ClientFiles, file_read_cancel, file_read_open, file_write_close, file_write_data, file_write_open,
};
use crate::language::ArgValue;
use crate::language::CmdEntryFlags;
use crate::process::exec::execve_prepared;
use crate::process::{PreparedArgv, ProcessEnvironment, proc_clear_signals};
use crate::process::{Process, reset_signal_dispositions};
use crate::server::ServerIo;
use crate::tmux_transport::{PeerId, PeerMessage, PeerSender, SOCKET_PATH_CAPACITY};
use crate::tty::features::TerminalFeatures;
use bstr::BString;
use nix::sys::signal::{SaFlags, SigAction, SigHandler, SigSet, Signal, kill};
use nix::unistd::Pid;
use rustix::process::{WaitOptions, wait};
use rustix::termios::{
    ControlModes, InputModes, LocalModes, OptionalActions, OutputModes, SpecialCodeIndex, Termios, tcgetattr,
    ttyname,
};
use soma_tmux_ipc::message;
use soma_tmux_ipc::{MessageType, Outgoing};
use std::cell::{Cell, RefCell};
use std::io::{self, IsTerminal};
use std::process;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, IntoRawFd, OwnedFd};
use std::os::unix::ffi::OsStringExt;

use crate::app::main::find_cwd;
#[cfg(feature = "usdt-probes")]
use crate::app::role::ROLE_CLIENT;
use crate::control::control_wait_exit;
use crate::fatal;
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::error::{ClientError, Error, Message, Result};
use crate::log_debug;
use crate::platform::apply_termios;
use crate::platform::bytes::{built_bytes, error_text};
use crate::platform::log::{LogBytes, log_argv_bytes};
use crate::platform::shell::shell_argv0;
use crate::platform::{close_from, flush_stdout, set_blocking, write_stderr, write_stdout};
use crate::resource_probe::record_shutdown_completed;
use crate::runtime::BootstrapSignals;
#[cfg(feature = "usdt-probes")]
use crate::runtime::trace;
use crate::tty::term::TermCaps;
use soma_tmux_ipc::PROTOCOL_VERSION;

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
    ) -> std::result::Result<(OwnedFd, CoreOwner), ClientConnectError> {
        use rustix::net::{AddressFamily, SocketAddrUnix, SocketType};

        let mut locked = false;
        let mut lock = None;
        if path.len() >= SOCKET_PATH_CAPACITY {
            return Err(ClientConnectError::new(core, rustix::io::Errno::NAMETOOLONG.into()));
        }
        let address = match SocketAddrUnix::new(path) {
            Ok(address) => address,
            Err(error) => return Err(ClientConnectError::new(core, error.into())),
        };
        log_debug!("socket is {}", LogBytes::optional(Some(path)));

        loop {
            let descriptor = match rustix::net::socket(AddressFamily::UNIX, SocketType::STREAM, None) {
                Ok(descriptor) => descriptor,
                Err(error) => return Err(ClientConnectError::new(core, error.into())),
            };
            log_debug!("trying connect");
            let error = match rustix::net::connect(&descriptor, &address) {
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
                && let Err(error) = rustix::fs::unlink(path).map_err(io::Error::from)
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
        rustix::io::Errno::INVAL.into()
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
            let _ = apply_termios(std::io::stdout().as_fd(), OptionalActions::Flush, saved_tio);
        }
        crate::log_debug!("shell {}, command {}", LogBytes::new(&self.shell), LogBytes::new(&self.command));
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
            set_blocking(std::io::stdin().as_fd(), true);
            set_blocking(std::io::stdout().as_fd(), true);
            set_blocking(std::io::stderr().as_fd(), true);
            close_from(3);
            execve_prepared(&self.shell, argv.child_view(), exec_environment.child_view());
        }
        crate::fatal!(io::Error::last_os_error(), "execl failed");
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
/// diagnostics on failure (status 1). Ordinary exit returns the role status; `MSG_EXEC` replaces the
/// process after runtime teardown, while `MSG_SHELL` execs during waiting dispatch. Bootstrap/runtime
/// failures retain upstream fatal diagnostics.
pub fn client_main(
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
        crate::fatal!(client_fatal_error(error), "blocking signals for Tokio bootstrap failed")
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
    crate::log_debug!("flags are {:#x}", flags.bits());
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
                crate::fatal!(client_fatal_error(error), "restoring signals after Tokio connect failed");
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
            crate::fatal!(client_fatal_error(error), "creating Tokio client runtime failed");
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
    core: &crate::app::core::CoreState,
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
        let parsed = crate::command::parser::parse_arguments(core.command_borrow(), &values, None);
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
/// Teardown closes file owners, shuts down the process, joins driver tasks and captures exit/exec state
/// before dropping the driver; the caller executes a prepared handoff only after leaving the runtime.
async fn client_role_main(
    core: CoreOwner,
    process: Process,
    arguments: &[&[u8]],
    fd: OwnedFd,
    start: ClientStart,
    signals: BootstrapSignals,
) -> std::result::Result<ClientRoleExit, i32> {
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
    let (mut io, peers) = driver.io_context_and_peers();
    let resources = io
        .io()
        .resources_mut();
    let peer = peers
        .add_peer_fd(fd, resources)
        .unwrap_or_else(|error| {
            let step = error.step();
            fatal!(error.into_io_error(), "{}", step)
        });
    // Installed before any turn: the driver routes the peer's frames to the role holding it.
    state.install_client_role(ClientRole::new(peer, flags, shell_command));
    client_signal(state, Signal::SIGCHLD as i32, driver.io_state());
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
    record_shutdown_completed(crate::app::resource_census::after_owners);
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
) -> std::result::Result<Option<Termios>, i32> {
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
    let stdin = std::io::stdin();
    let tty_name = ttyname(&stdin, Vec::new())
        .unwrap_or_default()
        .into_bytes();
    let term_name = std::env::var_os("TERM").unwrap_or_default();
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
    let mut io = driver.io_context();
    if state.with_client_role(ClientRole::exit_pending)
        && !ClientFiles::new(state.client_borrow()).write_left(FileScope::Role)
    {
        io.process_io()
            .process()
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
) -> std::result::Result<(), i32> {
    if message_type == MessageType::MSG_COMMAND {
        log_argv_bytes(
            arguments
                .iter()
                .copied(),
            "cmd_pack_argv",
        );
        let outgoing = match message::Command::encode(arguments) {
            Ok(outgoing) => outgoing,
            Err(message::CommandTooLong) => {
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
        let _ = core.with_client_role(|role| role.send(&message::ShellRequest.encode()));
    }
    Ok(())
}

/// Port of `client_main()`'s control-control termios setup, preserving its zeroed-mode baseline.
/// # Errors
/// Prints the terminal-attribute diagnostic and returns status 1 if the original termios cannot be read.
fn prepare_control_terminal(
    stdin: BorrowedFd<'_>,
    flags: ClientFlags,
) -> std::result::Result<Option<Termios>, i32> {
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
    role_result: std::result::Result<Option<Termios>, i32>,
) -> std::result::Result<ClientRoleExit, i32> {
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
    if let Err(error) = driver
        .shutdown()
        .await
    {
        fatal!(client_fatal_error(error), "joining Tokio client tasks failed");
    }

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
    let signal = Signal::try_from(signal).expect("driver delivers standard signals");
    crate::log_debug!("client_signal: {}", signal.as_str());
    if signal == Signal::SIGCHLD {
        loop {
            match wait(WaitOptions::NOHANG) {
                Ok(Some(_)) => {}
                Ok(None) | Err(rustix::io::Errno::CHILD) => return,
                Err(error) => {
                    crate::log_debug!("waitpid failed: {}", LogBytes::new(&error_text(&error.into())))
                }
            }
        }
    }
    let mut io = io_state.context();
    if !state.with_client_role(|role| role.is_attached()) {
        if matches!(signal, Signal::SIGTERM | Signal::SIGHUP) {
            io.process_io()
                .process()
                .request_exit();
        }
        return;
    }
    match signal {
        Signal::SIGHUP => {
            state.with_client_role(|role| {
                role.set_exit_reason(ClientExitReason::LostTty);
                role.set_exit_value(1);
                let _ = role.send(&message::Exiting.encode());
            });
        }
        Signal::SIGTERM => {
            state.with_client_role(|role| {
                if !role.is_suspended() {
                    role.set_exit_reason(ClientExitReason::Terminated);
                }
                role.set_exit_value(1);
                let _ = role.send(&message::Exiting.encode());
            });
        }
        Signal::SIGWINCH => {
            state.with_client_role(|role| {
                let _ = role.send(&message::Resize.encode());
            });
        }
        Signal::SIGCONT => {
            let action = SigAction::new(SigHandler::SigIgn, SaFlags::SA_RESTART, SigSet::empty());
            reset_signal_dispositions(&[Signal::SIGTSTP], &action);
            state.with_client_role(|role| {
                let _ = role.send(&message::Wakeup.encode());
            });
            state.with_client_role(|role| role.set_suspended(false));
        }
        _ => {}
    }
}
/// Port of `client_dispatch()`: route a peer message according to attachment state, or request exit
/// on EOF. EOF records unexpected server loss only when no file-draining exit is already pending.
pub(crate) fn client_dispatch(state: &CoreState, message: Option<&mut PeerMessage>, driver: &mut RoleDriver) {
    let mut io = driver.io_context();
    let Some(message) = message else {
        state.with_client_role(|role| {
            if !role.exit_pending() {
                role.set_exit_reason(ClientExitReason::LostServer);
                role.set_exit_value(1);
            }
        });
        io.process_io()
            .process()
            .request_exit();
        return;
    };
    if state.with_client_role(|role| role.is_attached()) {
        state.with_client_role(|role| role.dispatch_attached(message, &mut io));
    } else {
        state.with_client_role(|role| role.dispatch_wait(state, message, &mut io));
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
        let flags = message::IdentifyLongFlags {
            flags,
        };
        let _ = peer.send(&flags.encode(), None);
        let _ = peer.send(&flags.encode(), None);
        let term = message::IdentifyTerm {
            term: term_name,
        };
        let _ = peer.send(&term.encode(), None);
        let features = message::IdentifyFeatures {
            features: feature_bits,
        };
        let _ = peer.send(&features.encode(), None);
        let tty_name = message::IdentifyTtyName {
            name: tty_name,
        };
        let _ = peer.send(&tty_name.encode(), None);
        let cwd = message::IdentifyCwd {
            cwd,
        };
        let _ = peer.send(&cwd.encode(), None);
        for capability in capabilities {
            let term_info = message::IdentifyTermInfo {
                capability,
            };
            let _ = peer.send(&term_info.encode(), None);
        }
        let stdin = rustix::io::dup(std::io::stdin()).unwrap_or_else(|error| crate::fatal!(error, "dup failed"));
        if let Err(Some(stdin)) = peer.send(&message::IdentifyStdin.encode(), Some(stdin)) {
            let _ = stdin.into_raw_fd();
        }
        let stdout =
            rustix::io::dup(std::io::stdout()).unwrap_or_else(|error| crate::fatal!(error, "dup failed"));
        if let Err(Some(stdout)) = peer.send(&message::IdentifyStdout.encode(), Some(stdout)) {
            let _ = stdout.into_raw_fd();
        }
        let pid = std::process::id() as i32;
        let pid = message::IdentifyClientPid {
            pid,
        };
        let _ = peer.send(&pid.encode(), None);
        for (name, value) in std::env::vars_os() {
            let mut variable = name.into_vec();
            variable.push(b'=');
            variable.extend_from_slice(&value.into_vec());
            let entry = message::IdentifyEnviron {
                entry: &variable,
            };
            if entry.fits() {
                let _ = peer.send(&entry.encode(), None);
            }
        }
        let _ = peer.send(&message::IdentifyDone.encode(), None);
    }

    /// Port of the exit tail of `client_main()`: print the reason and control framing, optionally wait
    /// for control input, and restore saved control termios before making all standard streams blocking.
    /// Attached `MSG_DETACHKILL` sends SIGHUP to a non-init parent; returns the retained wire exit status.
    fn finish(&self, saved_tio: Option<Termios>) -> i32 {
        let (exit_message, attached, exit_type, flags, exit_value) =
            (self.exit_message(), self.is_attached(), self.exit_type(), self.flags(), self.exit_value());
        let stdout_is_terminal = std::io::stdout().is_terminal();
        if attached {
            if stdout_is_terminal && let Some(message) = &exit_message {
                write_stdout(&[b"[", message, b"]\n"]);
            }
            let parent = Pid::parent();
            if exit_type == Some(MessageType::MSG_DETACHKILL) && parent.as_raw() > 1 {
                let _ = kill(parent, Signal::SIGHUP);
            }
        } else if flags.intersects(ClientFlags::CONTROL) {
            if let Some(message) = &exit_message {
                write_stdout(&[b"%exit ", message, b"\n"]);
            } else {
                write_stdout(&[b"%exit\n"]);
            }
            flush_stdout();
            if flags.intersects(ClientFlags::CONTROL_WAIT_EXIT) {
                let stdin = std::io::stdin();
                control_wait_exit(stdin.as_fd());
            }
            if flags.intersects(ClientFlags::CONTROL_CONTROL) {
                write_stdout(&[b"\x1B\\"]);
                flush_stdout();
                if let Some(saved_tio) = saved_tio {
                    let _ = apply_termios(std::io::stdout().as_fd(), OptionalActions::Flush, &saved_tio);
                }
            }
        } else if let Some(message) = &exit_message {
            write_stderr(&[message, b"\n"]);
        }
        set_blocking(std::io::stdin().as_fd(), true);
        set_blocking(std::io::stdout().as_fd(), true);
        set_blocking(std::io::stderr().as_fd(), true);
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
        let Ok(update) = message::Exit::decode(payload) else {
            crate::fatalx!("bad MSG_EXIT size");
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
    fn dispatch_wait(&self, state: &CoreState, message: &mut PeerMessage, io: &mut ServerIo<'_>) {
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
                    io.process_io()
                        .process()
                        .request_exit();
                }
            }
            Some(MessageType::MSG_READY) => {
                if message::Ready::decode(message.payload()).is_err() {
                    crate::fatalx!("bad MSG_READY size");
                }
                self.set_attached();
                let _ = self.send(&message::Resize.encode());
            }
            Some(MessageType::MSG_VERSION) => {
                if message::Version::decode(message.payload()).is_err() {
                    crate::fatalx!("bad MSG_VERSION size");
                }
                let error = Error::from(ClientError::ConnectionProtocolMismatch {
                    client: PROTOCOL_VERSION,
                    server: header.version(),
                });
                write_stderr(&[&error.message(), b"\n"]);
                self.set_exit_value(1);
                io.process_io()
                    .process()
                    .request_exit();
            }
            Some(MessageType::MSG_FLAGS) => {
                self.dispatch_flags(message.payload());
            }
            Some(MessageType::MSG_SHELL) => {
                self.dispatch_shell(message.payload(), io);
            }
            Some(MessageType::MSG_DETACH | MessageType::MSG_DETACHKILL) => {
                let _ = self.send(&message::Exiting.encode());
            }
            Some(MessageType::MSG_EXITED) => {
                io.process_io()
                    .process()
                    .request_exit();
            }
            Some(
                kind @ (MessageType::MSG_READ_OPEN
                | MessageType::MSG_READ_CANCEL
                | MessageType::MSG_WRITE_OPEN
                | MessageType::MSG_WRITE
                | MessageType::MSG_WRITE_CLOSE),
            ) => {
                self.dispatch_file(state, kind, message, io);
            }
            Some(MessageType::MSG_OLDSTDERR | MessageType::MSG_OLDSTDIN | MessageType::MSG_OLDSTDOUT) => {
                let error = Error::from(ClientError::ConnectionServerTooOld);
                write_stderr(&[&error.message(), b"\n"]);
                io.process_io()
                    .process()
                    .request_exit();
            }
            _ => {
                crate::log_debug!("unknown message type {}", header.message_type);
            }
        };
    }
    /// Port of `client_dispatch_attached()`: update owned flags/reason/exec state and send the exit
    /// handshake, or suspend/run a lock command with upstream signal behavior. `MSG_EXITED` requests
    /// process exit; malformed recognized payloads are fatal and unknown types only produce a log.
    fn dispatch_attached(&self, message: &mut PeerMessage, io: &mut ServerIo<'_>) {
        // Step 1: decode only this frame; attachment has already selected the valid message set.
        let header = message.header();
        // Step 2: preserve state-update, peer-handshake and signal/lock effect order within each arm.
        match MessageType::try_from(header.message_type).ok() {
            Some(MessageType::MSG_FLAGS) => {
                self.dispatch_flags(message.payload());
            }
            Some(kind @ (MessageType::MSG_DETACH | MessageType::MSG_DETACHKILL)) => {
                let Ok(detach) = message::Detach::decode(kind, message.payload()) else {
                    crate::fatalx!("bad MSG_DETACH string");
                };
                let session = BString::from(detach.session);
                let exit_reason = if kind == MessageType::MSG_DETACHKILL {
                    ClientExitReason::DetachedHangup(session)
                } else {
                    ClientExitReason::Detached(session)
                };
                self.set_exit_type(kind);
                self.set_exit_reason(exit_reason);
                let _ = self.send(&message::Exiting.encode());
            }
            Some(MessageType::MSG_EXEC) => {
                let Ok(exec) = message::Exec::decode(message.payload()) else {
                    crate::fatalx!("bad MSG_EXEC string");
                };
                self.set_exec(ClientExecCommand {
                    command: BString::from(exec.command),
                    shell: BString::from(exec.shell),
                });
                self.set_exit_type(MessageType::MSG_EXEC);
                let _ = self.send(&message::Exiting.encode());
            }
            Some(MessageType::MSG_EXIT) => {
                self.dispatch_exit_message(message.payload());
                if !self.has_exit_reason() {
                    self.set_exit_reason(ClientExitReason::Exited);
                }
                let _ = self.send(&message::Exiting.encode());
            }
            Some(MessageType::MSG_EXITED) => {
                if message::Exited::decode(message.payload()).is_err() {
                    crate::fatalx!("bad MSG_EXITED size");
                }
                io.process_io()
                    .process()
                    .request_exit();
            }
            Some(MessageType::MSG_SHUTDOWN) => {
                if message::Shutdown::decode(message.payload()).is_err() {
                    crate::fatalx!("bad MSG_SHUTDOWN size");
                }
                let _ = self.send(&message::Exiting.encode());
                self.set_exit_reason(ClientExitReason::ServerExited);
                self.set_exit_value(1);
            }
            Some(MessageType::MSG_SUSPEND) => {
                if message::Suspend::decode(message.payload()).is_err() {
                    crate::fatalx!("bad MSG_SUSPEND size");
                }
                let action = SigAction::new(SigHandler::SigDfl, SaFlags::SA_RESTART, SigSet::empty());
                reset_signal_dispositions(&[Signal::SIGTSTP], &action);
                self.set_suspended(true);
                let _ = kill(Pid::this(), Signal::SIGTSTP);
            }
            Some(MessageType::MSG_LOCK) => {
                self.dispatch_lock(message.payload());
            }
            _ => {
                crate::log_debug!("unknown message type {}", header.message_type);
            }
        };
    }

    /// Validates native-width flags before replacing them and logging, identically in both attachment states.
    fn dispatch_flags(&self, payload: &[u8]) {
        let Ok(flags) = message::Flags::decode(payload) else {
            crate::fatalx!("bad MSG_FLAGS string");
        };
        let flags = ClientFlags::from_bits_retain(flags.flags);
        self.set_flags(flags);
        crate::log_debug!("new flags are {:#x}", flags.bits());
    }

    /// Executes the waiting state's shell response immediately, using its original signal mask.
    /// # Panics
    /// The initiating `-c` request must have retained its command bytes.
    fn dispatch_shell(&self, payload: &[u8], io: &mut ServerIo<'_>) -> ! {
        let Ok(shell) = message::Shell::decode(payload) else {
            crate::fatalx!("bad MSG_SHELL string");
        };
        let shell = BString::from(shell.shell);
        let command = self.shell_command();
        let flags = self.flags();
        let original_signal_mask = io
            .process_io()
            .process()
            .original_signal_mask();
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
    fn dispatch_file(&self, core: &CoreState, kind: MessageType, message: &PeerMessage, io: &mut ServerIo<'_>) {
        let core = core.client_borrow();
        let events = io.file_events();
        let io = io.io();
        match kind {
            MessageType::MSG_READ_OPEN => {
                let peer = &self.peer;
                let flags = self.flags();
                file_read_open(
                    core,
                    io,
                    events,
                    peer,
                    message,
                    true,
                    !flags.intersects(ClientFlags::CONTROL),
                    false,
                    crate::client::file::spawn_file_task,
                );
            }
            MessageType::MSG_READ_CANCEL => file_read_cancel(core, io, message),
            MessageType::MSG_WRITE_OPEN => {
                let peer = &self.peer;
                let flags = self.flags();
                file_write_open(
                    core,
                    io,
                    events,
                    peer,
                    message,
                    true,
                    !flags.intersects(ClientFlags::CONTROL),
                    false,
                    crate::client::file::spawn_file_task,
                );
            }
            MessageType::MSG_WRITE => file_write_data(core, io, message),
            MessageType::MSG_WRITE_CLOSE => file_write_close(core, io, message),
            _ => unreachable!("waiting file dispatch received a non-file message"),
        }
    }

    /// Runs the attached lock command with libc signal handling, then acknowledges unlock.
    fn dispatch_lock(&self, payload: &[u8]) {
        let Ok(lock) = message::Lock::decode(payload) else {
            crate::fatalx!("bad MSG_LOCK string");
        };
        crate::platform::system(lock.command);
        let _ = self.send(&message::Unlock.encode());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::ProcessEnvironment;
    use crate::text::c_string_bytes;
    use soma_tmux_ipc::WIRE_HEADER_LEN;

    /// A live client-process peer whose other socket end observes production sends.
    fn connected_role(
        driver: &mut RoleDriver,
        flags: ClientFlags,
    ) -> (ClientRole, std::os::unix::net::UnixStream) {
        let (socket, peer) = std::os::unix::net::UnixStream::pair().unwrap();
        peer.set_read_timeout(Some(std::time::Duration::from_secs(2)))
            .unwrap();
        let (mut io, peers) = driver.io_context_and_peers();
        let resources = io
            .io()
            .resources_mut();
        let sender = peers
            .add_peer_fd(socket.into(), resources)
            .unwrap();
        (ClientRole::new(sender, flags, None), peer)
    }

    /// Read a complete socket frame without using the production payload encoders or decoders.
    fn read_frame(peer: &mut std::os::unix::net::UnixStream) -> (u32, Vec<u8>) {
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
        ) & !soma_tmux_ipc::IMSG_FD_MARK;
        assert!((WIRE_HEADER_LEN as u32..=16_384).contains(&length), "invalid frame length {length}");
        assert_eq!(&header[8..12], &8_u32.to_ne_bytes(), "frame version");
        assert_eq!(&header[12..16], &std::process::id().to_ne_bytes(), "frame process ID");
        let mut payload = vec![0; length as usize - WIRE_HEADER_LEN];
        peer.read_exact(&mut payload)
            .unwrap();
        (kind, payload)
    }

    mod initial_command {
        use super::*;
        use soma_test_harness::ChildTest;
        use std::io::Read;
        use std::os::unix::net::UnixStream;
        use std::time::Duration;

        /// Given a live client peer, when the initial shell request is sent, then its frame is empty.
        #[test]
        fn shell_request_has_an_empty_payload() {
            run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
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
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Each boundary distinguishes packing failure from send rejection, including the stderr diagnostic.
        #[test]
        fn payload_limits_preserve_send_results_and_stderr() {
            // Given
            let root = soma_test_harness::new_run_root("initial-command");
            for (size, stderr) in [
                (16_368, b"".as_slice()),
                (16_369, b"failed to send command\n"),
                (16_384, b"failed to send command\n"),
                (16_385, b"command too long\n"),
            ] {
                let child = ChildTest::new(
                    "app::role::client::client_role::tests::initial_command::payload_limit_child",
                )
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
            std::fs::remove_dir_all(root).unwrap();
        }

        /// A subprocess captures real stderr without redirecting the parent test's standard descriptors.
        #[test]
        fn payload_limit_child() {
            let Ok(size) = std::env::var("SOMA_INITIAL_COMMAND_PAYLOAD") else {
                return;
            };
            let size: usize = size
                .parse()
                .unwrap();
            crate::app::driver::run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                let core = owner.shared_state();
                let mut driver = RoleDriver::start(owner).unwrap();
                let (socket, mut peer) = UnixStream::pair().unwrap();
                peer.set_nonblocking(true)
                    .unwrap();
                let sender = {
                    let (mut io, peers) = driver.io_context_and_peers();
                    let resources = io
                        .io()
                        .resources_mut();
                    peers
                        .add_peer_fd(socket.into(), resources)
                        .unwrap()
                };
                let peer_id = sender.id();
                core.install_client_role(ClientRole::new(sender, ClientFlags::empty(), None));
                let word = vec![b'x'; size - 4 - 1];

                // When
                let result = send_initial_command(&core, MessageType::MSG_COMMAND, &[&word]);
                tokio::time::timeout(Duration::from_secs(2), driver.flush_peer(peer_id))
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
                        [200_u32, (WIRE_HEADER_LEN + size) as u32, PROTOCOL_VERSION, std::process::id()];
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
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }

    mod server_start_mode {
        use super::super::{
            BootstrapSignals, ClientFlags, LockOutcome, ServerLock, ServerStartMode, client_fatal_error,
        };

        mod connecting {
            use super::*;
            use crate::app::core::test_support::test_core;
            use crate::platform::log::{log_add_level, log_close, log_open};
            use bstr::BString;
            use soma_test_harness::ChildTest;
            use soma_test_harness::new_run_root;
            use std::os::unix::ffi::OsStrExt;
            use std::os::unix::net::UnixListener;
            use std::time::Duration;

            /// Given a held startup lock, when another client contends, then it waits and retries with exact log text.
            #[test]
            fn connect_and_lock_errors_keep_verbose_text_and_retry_policy() {
                // Given
                let root = new_run_root("client-errors");
                let child = ChildTest::new(
                    "app::role::client::client_role::tests::server_start_mode::connecting::error_text_child",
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
                let log = std::fs::read_dir(&root)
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
                let log = std::fs::read_to_string(log).unwrap();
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
                std::fs::remove_dir_all(root).unwrap();
            }

            /// A child isolates the logger, signal mask and socket paths from other tests.
            #[test]
            fn error_text_child() {
                if std::env::var_os("SOMA_CLIENT_ERROR_TEXT_CHILD").is_none() {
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
                assert_eq!(rustix::io::fcntl_getfd(held.descriptor()).unwrap(), rustix::io::FdFlags::empty());
                assert_eq!(
                    rustix::fs::fcntl_getfl(held.descriptor()).unwrap(),
                    rustix::fs::OFlags::WRONLY | rustix::fs::OFlags::LARGEFILE
                );
                let (sender, receiver) = std::sync::mpsc::channel();
                let waiter = std::thread::spawn(move || {
                    sender
                        .send(matches!(ServerLock::acquire("startup.lock".into()), LockOutcome::Retry))
                        .unwrap();
                });
                assert!(
                    matches!(
                        receiver.recv_timeout(std::time::Duration::from_millis(50)),
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout)
                    ),
                    "contending lock did not wait"
                );
                drop(held);
                assert!(
                    receiver
                        .recv_timeout(std::time::Duration::from_secs(2))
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
                assert!(!std::path::Path::new("startup.lock").exists(), "release kept the lock path");
                log_close();
            }

            /// Given a non-OS runtime failure, when converted for fatal output, then the EINVAL fallback is retained.
            #[test]
            fn runtime_failures_keep_the_invalid_argument_fallback() {
                // Given
                let errors = [std::io::Error::from_raw_os_error(5), std::io::Error::other("runtime stopped")];
                // When / Then
                for (error, expected) in errors
                    .into_iter()
                    .zip([5, 22])
                {
                    assert_eq!(client_fatal_error(error).raw_os_error(), Some(expected));
                }
            }

            /// A private socket/lock directory, removed after the descriptors it contains are closed.
            struct ConnectFixture(std::path::PathBuf);

            impl ConnectFixture {
                fn new() -> Self {
                    let path = soma_test_harness::repo_root()
                        .join("_ref/tmp")
                        .join(format!("app-connect-{}", std::process::id()));
                    std::fs::create_dir_all(&path).expect("connect fixture directory");
                    Self(path)
                }

                fn path(&self, name: &[u8]) -> BString {
                    let path = self
                        .0
                        .join(std::ffi::OsStr::from_bytes(name));
                    BString::from(
                        path.as_os_str()
                            .as_bytes(),
                    )
                }
            }

            impl Drop for ConnectFixture {
                fn drop(&mut self) {
                    std::fs::remove_dir_all(&self.0).expect("connect fixture cleanup");
                }
            }

            /// Given a path that fills sun_path, when connecting, then length validation preserves the root.
            #[test]
            fn oversized_paths_fail_before_connecting_or_starting_a_server() {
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
                    Some(rustix::io::Errno::NAMETOOLONG.raw_os_error()),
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
                    Some(rustix::io::Errno::NOENT.raw_os_error()),
                    "missing socket error"
                );
                assert_eq!(
                    std::fs::read_dir(&fixture.0)
                        .unwrap()
                        .count(),
                    0,
                    "connect-only created a lock"
                );
            }

            /// Given a listening socket with non-UTF-8 path bytes, when connecting, then the client fd is nonblocking.
            #[test]
            fn connected_descriptors_preserve_path_bytes_and_nonblocking_mode() {
                // Given
                let fixture = ConnectFixture::new();
                let path = fixture.path(b"socket-\xff");
                let listener = UnixListener::bind(std::ffi::OsStr::from_bytes(&path)).unwrap();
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
                let flags = rustix::fs::fcntl_getfl(&fd).unwrap();
                assert!(flags.contains(rustix::fs::OFlags::NONBLOCK), "connected fd is blocking");
                assert_eq!(
                    rustix::io::fcntl_getfd(&fd),
                    Ok(rustix::io::FdFlags::empty()),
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
        use super::*;
        use nix::sys::signal::kill;
        use nix::unistd::Pid;
        use std::os::unix::process::CommandExt;
        use std::process::Command;

        /// Given an attached role, when each sending signal is dispatched, then its complete reply reaches the peer.
        #[test]
        fn attached_signals_send_exact_empty_frames() {
            const ENV: &str = "SOMA_CLIENT_SIGNAL_FRAMES";
            if std::env::var_os(ENV).is_none() {
                let root = soma_test_harness::new_run_root("client-signal-frames");
                let output = soma_test_harness::run_child(
                    &root,
                    ENV,
                    "app::role::client::client_role::tests::signals::attached_signals_send_exact_empty_frames",
                );
                assert!(
                    output
                        .status
                        .success(),
                    "signal child: {output:?}"
                );
                assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"), "child did not run");
                std::fs::remove_dir_all(root).unwrap();
                return;
            }
            run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                let core = owner.shared_state();
                let mut driver = RoleDriver::start(owner).unwrap();
                let (role, mut peer) = connected_role(&mut driver, ClientFlags::LOGIN);
                let peer_id = role
                    .peer
                    .id();
                role.set_attached();
                core.install_client_role(role);

                for (signal, reply) in [
                    (Signal::SIGHUP, 205),
                    (Signal::SIGTERM, 205),
                    (Signal::SIGWINCH, 208),
                    (Signal::SIGCONT, 216),
                ] {
                    // When
                    client_signal(&core, signal as i32, driver.io_state());
                    driver
                        .flush_peer(peer_id)
                        .await
                        .unwrap();

                    // Then
                    assert_eq!(read_frame(&mut peer), (reply, Vec::new()), "signal {signal}");
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given a suspended attached role, when TERM and CONT arrive, then its reason survives and it wakes.
        #[test]
        fn suspended_termination_preserves_reason_and_continue_wakes() {
            // Given
            let owner = crate::app::core::test_support::test_core();
            let core = owner.shared_state();
            let runtime = crate::runtime::build_current_thread().unwrap();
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
            client_signal(&core, Signal::SIGTERM as i32, driver.io_state());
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
            client_signal(&core, Signal::SIGCONT as i32, driver.io_state());
            // Then
            assert!(!core.with_client_role(ClientRole::is_suspended), "CONT did not resume the role");
        }

        /// Given a child in another process group, when SIGCHLD is handled, then it is reaped and ECHILD ends.
        #[test]
        fn child_reaping_is_not_limited_to_the_client_process_group() {
            // Given
            let owner = crate::app::core::test_support::test_core();
            let core = owner.shared_state();
            let (_runtime, mut driver) = role_driver(owner);
            let mut command = Command::new("/bin/sh");
            command
                .args(["-c", "exit 23"])
                .process_group(0);
            let mut child = command
                .spawn()
                .unwrap();
            let pid = rustix::process::Pid::from_raw(child.id() as i32).unwrap();
            let options = rustix::process::WaitIdOptions::EXITED | rustix::process::WaitIdOptions::NOWAIT;
            rustix::process::waitid(rustix::process::WaitId::Pid(pid), options).unwrap();
            // When
            client_signal(&core, Signal::SIGCHLD as i32, driver.io_state());
            client_signal(&core, Signal::SIGCHLD as i32, driver.io_state());
            // Then
            assert_eq!(
                child
                    .try_wait()
                    .unwrap_err()
                    .raw_os_error(),
                Some(rustix::io::Errno::CHILD.raw_os_error()),
                "child not reaped"
            );
            assert_eq!(
                kill(Pid::from_raw(child.id() as i32), None)
                    .map_err(io::Error::from)
                    .unwrap_err()
                    .raw_os_error(),
                Some(rustix::io::Errno::SRCH.raw_os_error()),
                "child remains"
            );
        }
    }

    mod control_terminal {
        use super::*;
        use rustix::termios::{ControlModes, InputModes, OutputModes, SpecialCodeIndex, tcgetattr};
        use soma_test_harness::ChildTest;
        use std::io::{Read, Write};
        use std::os::unix::ffi::OsStrExt;
        use std::os::unix::net::UnixListener;
        use std::process::{Command, Stdio};
        use std::time::{Duration, Instant};

        /// Given controlled identity and environment bytes, when identifying, then every frame matches in wire order.
        #[test]
        fn identify_sequence_has_exact_payloads() {
            const ENV: &str = "SOMA_IDENTIFY_FRAME_CHILD";
            if std::env::var_os(ENV).is_none() {
                let root = soma_test_harness::new_run_root("identify-frames");
                let output = ChildTest::new(
                    "app::role::client::client_role::tests::control_terminal::identify_sequence_has_exact_payloads",
                )
                    .env_clear()
                    .env(ENV, "1")
                    .env("EMPTY", "")
                    .env("RAW", std::ffi::OsStr::from_bytes(b"value-\xff"))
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
                std::fs::remove_dir_all(root).unwrap();
                return;
            }
            run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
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
                let pid = (std::process::id() as i32).to_ne_bytes();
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
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given a real PTY client, when control mode starts and exits, then raw flags and saved state agree.
        #[test]
        fn control_control_preserves_zero_based_raw_mode_and_restores_the_terminal() {
            // Given
            let root = soma_test_harness::new_run_root("client-terminal");
            let path = root.join("socket");
            let listener = UnixListener::bind(&path).unwrap();
            listener
                .set_nonblocking(true)
                .unwrap();
            let (_master, slave) = crate::platform::pty::open_pty(None, None)
                .unwrap()
                .into_parts();
            let saved = tcgetattr(&slave).unwrap();
            let mut command = Command::new("/usr/bin/timeout");
            command
                .args(["--kill-after=1s", "8s"])
                .arg(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "app::role::client::client_role::tests::control_terminal::client_child",
                    "--nocapture",
                ]);
            command
                .env("SOMA_CLIENT_TERMINAL_SOCKET", "socket")
                .env("TERM", "")
                .env("LC_ALL", "C");
            command.current_dir(&root);
            command
                .stdin(Stdio::from(rustix::io::dup(&slave).unwrap()))
                .stdout(Stdio::from(rustix::io::dup(&slave).unwrap()))
                .stderr(Stdio::piped());
            let child = command
                .spawn()
                .unwrap();
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut peer = loop {
                match listener.accept() {
                    Ok((peer, _)) => break peer,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(Instant::now() < deadline, "client did not connect");
                        std::thread::yield_now();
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
                ) & !soma_tmux_ipc::IMSG_FD_MARK;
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
            let expected_name = rustix::termios::ttyname(&slave, Vec::new()).unwrap();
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
            std::fs::remove_dir_all(root).unwrap();
        }

        /// A subprocess owns standard descriptors and signal dispositions, never those of the parent test.
        #[test]
        fn client_child() {
            let Some(path) = std::env::var_os("SOMA_CLIENT_TERMINAL_SOCKET") else {
                return;
            };
            let core = crate::app::core::test_support::test_core();
            core.set_socket_path(
                path.into_vec()
                    .into(),
            );
            let status = client_main(
                core,
                &[],
                None,
                ClientFlags::CONTROL | ClientFlags::CONTROL_CONTROL,
                TerminalFeatures::empty(),
            );
            assert_eq!(status, 0, "control client status");
        }
    }

    mod command_exit {
        use std::io::{Read, Write};
        use std::os::unix::net::{UnixListener, UnixStream};
        use std::process;
        use std::process::{Command, Stdio};
        use std::time::{Duration, Instant};

        use soma_tmux_ipc as frame;

        use super::*;

        const SOCKET_ENV: &str = "SOMA_COMMAND_EXIT_SOCKET";
        const CHILD: &str = "app::role::client::client_role::tests::command_exit::client_child";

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

            use soma_test_harness as child_run;
            use soma_test_harness as child_test;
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
                &message::WriteOpen {
                    stream: 1,
                    fd: 1,
                    flags: 0,
                    path: None,
                }
                .encode(),
            );
            for chunk in output.chunks(16_000) {
                frames.extend(server_frame(
                    &message::WriteData {
                        stream: 1,
                        data: chunk,
                    }
                    .encode(),
                ));
            }
            frames.extend(server_frame(
                &message::Exit {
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

            use crate::app::core::test_support as test_fixtures;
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
        use super::*;
        use crate::tmux_transport::test_support::received_message;
        use soma_tmux_ipc::FrameHeader;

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
            run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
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
                driver
                    .shutdown()
                    .await
                    .unwrap();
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
            let owner = crate::app::core::test_support::test_core();
            let core = owner.shared_state();
            let runtime = crate::runtime::build_current_thread().unwrap();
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
            // Given
            let owner = crate::app::core::test_support::test_core();
            let core = owner.shared_state();
            let runtime = crate::runtime::build_current_thread().unwrap();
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
            let owner = crate::app::core::test_support::test_core();
            let core = owner.shared_state();
            let runtime = crate::runtime::build_current_thread().unwrap();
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
            // Given
            let core = crate::app::core::test_support::test_core();
            let root = core.shared_state();
            let runtime = crate::runtime::build_current_thread().unwrap();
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
            // Given
            let core = crate::app::core::test_support::test_core();
            let root = core.shared_state();
            let runtime = crate::runtime::build_current_thread().unwrap();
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
            root.with_client_role(|role| role.dispatch_attached(&mut message, &mut driver.io_context()));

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
            // Given
            let owner = crate::app::core::test_support::test_core();
            let core = owner.shared_state();
            let runtime = crate::runtime::build_current_thread().unwrap();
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
            // Given
            let core = crate::app::core::test_support::test_core();
            let root = core.shared_state();
            let runtime = tokio::runtime::Builder::new_current_thread()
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
            root.with_client_role(|role| role.dispatch_wait(&root, &mut message, &mut driver.io_context()));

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
        use crate::tmux_transport::test_support::closed_sender;
        let (mut io, peers) = driver.io_context_and_peers();
        let sender = closed_sender(
            peers,
            io.io()
                .resources_mut(),
        );
        ClientRole::new(sender, ClientFlags::LOGIN, Some(BString::from(b"printf \xff".as_slice())))
    }

    /// A role driver for tests that only need a role state, never its I/O.
    fn role_driver(owner: CoreOwner) -> (tokio::runtime::Runtime, RoleDriver) {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let driver = {
            let _entered = runtime.enter();
            RoleDriver::start(owner).unwrap()
        };
        (runtime, driver)
    }

    #[test]
    fn explicit_exec_environment_does_not_mutate_the_client_process() {
        let before = std::env::vars_os().collect::<Vec<_>>();
        let inherited = ProcessEnvironment::capture();
        let inherited = inherited.child_view();
        let _exec_environment = inherited.with_variable(b"SHELL", b"/bin/explicit");

        assert_eq!(std::env::vars_os().collect::<Vec<_>>(), before);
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
        let (runtime, mut driver) = role_driver(crate::app::core::test_support::test_core());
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
        let (runtime, mut driver) = role_driver(crate::app::core::test_support::test_core());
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
}
