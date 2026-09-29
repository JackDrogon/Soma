use crate::app::core::{CoreHandle, CoreOwner};
use crate::app::driver::{RoleDriver, run_role};
use crate::app::file::{
    file_dispatch, file_read_cancel, file_read_open, file_write_close, file_write_data, file_write_left,
    file_write_open,
};
use crate::app::server_client::ClientFlags;
pub use crate::app::server_client::{Client, CommandMessageHeader};
use crate::command::arguments::args_from_vector;
use crate::command::cmd::{CmdEntryFlags, cmd_pack_argv};
use crate::command::cmd_parse::cmd_parse_from_arguments;
use crate::ipc::owned::PeerMessage;
use crate::mux::model::FileScope;
use crate::platform::libc_bindings::{
    cfgetispeed, cfgetospeed, cfmakeraw, cfsetispeed, cfsetospeed, close, closefrom, connect, dup, flock, free,
    getenv, getpid, getppid, intptr_t, isatty, kill, libc_sigaction as sigaction, memset, open, sigemptyset,
    sigprocmask, socket, strlcpy, strsignal, system, tcgetattr, tcsetattr, ttyname, unlink, waitpid,
};
pub use crate::process::proc::MessageType;
use crate::process::proc::{
    PeerId, Process, proc_add_peer, proc_clear_signals, proc_exit, proc_flush_peer, proc_loop,
    proc_original_signal_mask, proc_shutdown, proc_start,
};
use bstr::BString;
use nix::errno::Errno;
use std::cell::{Cell, RefCell};
use std::ffi::CStr;
use std::io::IsTerminal;
use std::os::fd::{FromRawFd, IntoRawFd, OwnedFd};
use std::os::unix::ffi::OsStringExt;
use std::{mem, ptr};

use crate::app::server::server_start;
use crate::app::tmux::{c_bytes, find_cwd, find_home, setblocking, shell_argv0};
use crate::control::control_wait_exit;
use crate::ipc::codec::{MAX_IMSGSIZE, WIRE_HEADER_LEN};
use crate::platform::bytes::{build_c_string_or_fatal, c_string_bytes};
pub use crate::platform::libc_bindings::{
    __CONST_SOCKADDR_ARG, __sighandler_t, __sigset_t, __socket_type, cc_t, sa_family_t, sigaction,
    sigaction_handler as C2Rust_Unnamed_10, sockaddr, sockaddr_un, socklen_t, tcflag_t, termios,
    termios_input_speed as C2Rust_Unnamed_12, termios_output_speed as C2Rust_Unnamed_11,
};
pub use crate::platform::libc_bindings::{
    AF_UNIX, CREAD, CS8, EINVAL, HUPCL, ICRNL, IXANY, LOCK_EX, LOCK_NB, O_CREAT, O_WRONLY, ONLCR, OPOST,
    SA_RESTART, SIG_DFL, SIG_SETMASK, SIGCHLD, SIGCONT, SIGHUP, SIGTERM, SIGTSTP, SIGWINCH, STDERR_FILENO,
    STDIN_FILENO, STDOUT_FILENO, TCSAFLUSH, TCSANOW, VMIN, VTIME, WAIT_ANY, WNOHANG,
};
use crate::platform::xmalloc::xmalloc;
use crate::platform::{flush_stdout, write_stderr, write_stdout};
use crate::process::ProcessEnvironment;
use crate::process::exec::execve_direct;
use crate::terminal::tty_term::{tty_term_free_list, tty_term_read_list};
pub const PROTOCOL_VERSION: i32 = 8 as i32;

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

struct ClientExecCommand {
    shell: BString,
    command: BString,
}

struct ClientExitUpdate {
    exit_value: Option<i32>,
    message: Option<BString>,
}

/// Process-local client-role state, distinct from each server-side `client`.
pub(crate) struct ClientRole {
    process: Cell<*mut Process>,
    peer: Cell<Option<PeerId>>,
    flags: Cell<ClientFlags>,
    suspended: Cell<bool>,
    exit_reason: RefCell<ClientExitReason>,
    exit_pending: Cell<bool>,
    exit_value: Cell<i32>,
    exit_type: Cell<MessageType>,
    exec: RefCell<Option<ClientExecCommand>>,
    attached: Cell<bool>,
    pledge_applied: Cell<bool>,
    shell_command: Option<BString>,
}

impl ClientRole {
    fn new(process: *mut Process, flags: ClientFlags, shell_command: Option<BString>) -> Self {
        Self {
            process: Cell::new(process),
            peer: Cell::new(None),
            flags: Cell::new(flags),
            suspended: Cell::new(false),
            exit_reason: RefCell::new(ClientExitReason::None),
            exit_pending: Cell::new(false),
            exit_value: Cell::new(0),
            exit_type: Cell::new(MessageType(0)),
            exec: RefCell::new(None),
            attached: Cell::new(false),
            pledge_applied: Cell::new(false),
            shell_command,
        }
    }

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
            ClientExitReason::LostTty => b"lost tty".to_vec(),
            ClientExitReason::Terminated => b"terminated".to_vec(),
            ClientExitReason::LostServer => b"server exited unexpectedly".to_vec(),
            ClientExitReason::Exited => b"exited".to_vec(),
            ClientExitReason::ServerExited => b"server exited".to_vec(),
            ClientExitReason::Message(message) => message.to_vec(),
        };
        Some(message.into())
    }

    fn process(&self) -> *mut Process {
        self.process
            .get()
    }
    fn clear_process(&self) {
        self.process
            .set(ptr::null_mut());
    }
    fn peer(&self) -> PeerId {
        self.peer
            .get()
            .expect("client role peer is not installed")
    }
    fn set_peer(&self, peer: PeerId) {
        self.peer
            .set(Some(peer));
    }

    fn send(&self, message_type: MessageType, payload: &[u8]) -> Result<(), ()> {
        // SAFETY: the client role process outlives its state and only this role thread accesses it.
        let process = unsafe { &mut *self.process() };
        let Some(peer) = process.peer_mut(self.peer()) else {
            return Err(());
        };
        peer.send(message_type, payload, None)
            .map_err(|_| ())
    }

    fn flags(&self) -> ClientFlags {
        Cell::get(&self.flags)
    }

    fn set_flags(&self, flags: ClientFlags) {
        Cell::set(&self.flags, flags);
    }

    fn is_suspended(&self) -> bool {
        Cell::get(&self.suspended)
    }

    fn set_suspended(&self, suspended: bool) {
        self.suspended
            .set(suspended);
    }

    fn exit_pending(&self) -> bool {
        Cell::get(&self.exit_pending)
    }

    fn set_exit_pending(&self) {
        self.exit_pending
            .set(true);
    }

    fn exit_value(&self) -> i32 {
        Cell::get(&self.exit_value)
    }

    fn set_exit_value(&self, exit_value: i32) {
        self.exit_value
            .set(exit_value);
    }

    fn exit_type(&self) -> MessageType {
        Cell::get(&self.exit_type)
    }

    fn set_exit_type(&self, exit_type: MessageType) {
        self.exit_type
            .set(exit_type);
    }

    fn is_attached(&self) -> bool {
        Cell::get(&self.attached)
    }

    fn set_attached(&self) {
        self.attached
            .set(true);
    }

    fn pledge_applied(&self) -> bool {
        Cell::get(&self.pledge_applied)
    }

    fn set_pledge_applied(&self) {
        self.pledge_applied
            .set(true);
    }

    fn set_exit_reason(&self, reason: ClientExitReason) {
        *self
            .exit_reason
            .borrow_mut() = reason;
    }

    fn has_exit_reason(&self) -> bool {
        !matches!(
            *self
                .exit_reason
                .borrow(),
            ClientExitReason::None
        )
    }

    fn lost_server(&self) -> bool {
        matches!(
            *self
                .exit_reason
                .borrow(),
            ClientExitReason::LostServer
        )
    }

    fn shell_command(&self) -> BString {
        self.shell_command
            .clone()
            .expect("shell message requires the -c command")
    }

    fn set_exec(&self, exec: ClientExecCommand) {
        *self
            .exec
            .borrow_mut() = Some(exec);
    }

    fn take_exec(&self) -> ClientExecCommand {
        self.exec
            .borrow_mut()
            .take()
            .expect("MSG_EXEC exit requires owned exec data")
    }
}

enum ClientRoleExit {
    Finished(i32),
    Exec(ClientExec),
}

struct ClientExec {
    shell: BString,
    command: BString,
    login: bool,
    restore_stdout: Option<termios>,
    original_signal_mask: __sigset_t,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ServerStartMode {
    ConnectOnly,
    Daemon,
    Foreground,
}

impl ServerStartMode {
    fn from_flags(flags: ClientFlags) -> Self {
        if flags.contains(ClientFlags::NO_START_SERVER) || !flags.contains(ClientFlags::START_SERVER) {
            Self::ConnectOnly
        } else if flags.contains(ClientFlags::NO_FORK) {
            Self::Foreground
        } else {
            Self::Daemon
        }
    }
}

enum LockOutcome {
    Proceed(i32),
    Retry,
    Unlocked,
}

struct ClientConnectError {
    error: Errno,
    core: CoreOwner,
}

fn io_errno(error: &std::io::Error) -> Errno {
    Errno::from_raw(
        error
            .raw_os_error()
            .unwrap_or(EINVAL),
    )
}

unsafe fn client_get_lock(lockfile: *mut ::core::ffi::c_char) -> LockOutcome {
    crate::log_debug!("lock file is {}", crate::app::log::LogBytes::c_str(lockfile));
    let lock_fd = open(lockfile, O_WRONLY | O_CREAT, 0o600);
    if lock_fd == -1 {
        crate::log_debug!("open failed: {}", Errno::last().desc());
        return LockOutcome::Unlocked;
    }
    if flock(lock_fd, LOCK_EX | LOCK_NB) == -1 {
        let error = Errno::last();
        crate::log_debug!("flock failed: {}", error.desc());
        if error != Errno::EAGAIN {
            return LockOutcome::Proceed(lock_fd);
        }
        while flock(lock_fd, LOCK_EX) == -1 && Errno::last() == Errno::EINTR {}
        close(lock_fd);
        return LockOutcome::Retry;
    }
    crate::log_debug!("flock succeeded");
    LockOutcome::Proceed(lock_fd)
}

unsafe fn client_connect(
    mut core: CoreOwner,
    path: *const ::core::ffi::c_char,
    start_mode: ServerStartMode,
    flags: ClientFlags,
) -> Result<(i32, CoreOwner), ClientConnectError> {
    let mut sa: sockaddr_un = sockaddr_un {
        sun_family: 0,
        sun_path: [0; 108],
    };
    let mut lock_fd = -1;
    let mut locked = false;
    let mut lockfile = None;
    sa.sun_family = AF_UNIX as sa_family_t;
    let size = strlcpy(
        &raw mut sa.sun_path as *mut ::core::ffi::c_char,
        path,
        sa.sun_path
            .len(),
    );
    if size >= size_of::<[::core::ffi::c_char; 108]>() {
        return Err(ClientConnectError {
            error: Errno::ENAMETOOLONG,
            core,
        });
    }
    crate::log_debug!("socket is {}", crate::app::log::LogBytes::c_str(path));
    loop {
        let fd = socket(AF_UNIX, __socket_type::SOCK_STREAM.0 as i32, 0);
        if fd == -1 {
            return Err(ClientConnectError {
                error: Errno::last(),
                core,
            });
        }
        crate::log_debug!("trying connect");
        if connect(
            fd,
            __CONST_SOCKADDR_ARG {
                __sockaddr__: (&raw mut sa).cast::<sockaddr>(),
            },
            size_of::<sockaddr_un>() as socklen_t,
        ) != -1
        {
            if lock_fd >= 0 {
                close(lock_fd);
            }
            setblocking(fd, 0);
            return Ok((fd, core));
        }
        let error = Errno::last();
        crate::log_debug!("connect failed: {}", error.desc());
        let transient = matches!(error, Errno::ECONNREFUSED | Errno::ENOENT);
        if !transient || start_mode == ServerStartMode::ConnectOnly {
            if lock_fd >= 0 {
                close(lock_fd);
            }
            close(fd);
            return Err(ClientConnectError {
                error,
                core,
            });
        }
        close(fd);
        if !locked {
            let candidate = build_c_string_or_fatal(|lockfile| {
                lockfile.c_str(path);
                lockfile.bytes(b".lock");
            });
            let lockfile_pointer = candidate
                .as_ptr()
                .cast_mut();
            lockfile = Some(candidate);
            match client_get_lock(lockfile_pointer) {
                LockOutcome::Proceed(acquired_fd) => {
                    lock_fd = acquired_fd;
                    crate::log_debug!("got lock ({lock_fd})");
                    locked = true;
                }
                LockOutcome::Retry => {
                    crate::log_debug!("didn't get lock (-2)");
                    lockfile = None;
                }
                LockOutcome::Unlocked => {
                    crate::log_debug!("didn't get lock (-1)");
                    lockfile = None;
                    locked = true;
                }
            }
            continue;
        }
        if lock_fd >= 0 && unlink(path) != 0 && Errno::last() != Errno::ENOENT {
            let error = Errno::last();
            close(lock_fd);
            return Err(ClientConnectError {
                error,
                core,
            });
        }
        let lockfile_pointer = match &lockfile {
            Some(lockfile) => lockfile
                .as_ptr()
                .cast_mut(),
            None => ptr::null_mut(),
        };
        let (server_fd, returned_core) = server_start(core, flags, lock_fd, lockfile_pointer);
        if lock_fd >= 0 {
            close(lock_fd);
        }
        setblocking(server_fd, 0);
        return Ok((server_fd, returned_core));
    }
}
unsafe fn client_exit(core: CoreHandle) {
    if !file_write_left(core, FileScope::Role) {
        let process = core
            .state()
            .with_client_role(|role| role.process());
        proc_exit(process);
    }
}
pub unsafe fn client_main(
    core: CoreOwner,
    argc: i32,
    argv: *mut *mut ::core::ffi::c_char,
    shell_command: Option<BString>,
    mut flags: ClientFlags,
    features: crate::terminal::tty_features::TerminalFeatures,
) -> i32 {
    let message_type = if shell_command.is_some() {
        flags.insert(ClientFlags::START_SERVER);
        MessageType::MSG_SHELL
    } else if argc == 0 as i32 {
        flags.insert(ClientFlags::START_SERVER);
        MessageType::MSG_COMMAND
    } else {
        let values = args_from_vector(argc, argv);
        let parsed = cmd_parse_from_arguments(&values, ptr::null_mut());
        if let Ok(list) = parsed
            && list.any_have(CmdEntryFlags::START_SERVER)
        {
            flags.insert(ClientFlags::START_SERVER);
        }
        MessageType::MSG_COMMAND
    };
    if let Err(error) = crate::runtime::bootstrap::block_signals() {
        crate::fatal!(io_errno(&error), "blocking signals for Tokio bootstrap failed");
    }
    let original_signal_mask =
        crate::runtime::bootstrap::original_mask().expect("Tokio client created outside bootstrap signal guard");
    let mut process_owner = proc_start(b"client", original_signal_mask, client_signal);
    let process = process_owner.as_mut() as *mut Process;
    flags.insert(ClientFlags::WRITE_ACK);
    crate::log_debug!("flags are {:#x}", flags.bits());
    let socket_path = core
        .handle()
        .state()
        .socket_path();
    let socket_path = build_c_string_or_fatal(|value| value.bytes(&socket_path));
    let start_mode = ServerStartMode::from_flags(flags);
    let (connected_fd, core) = match client_connect(core, socket_path.as_ptr(), start_mode, flags) {
        Ok(connected) => connected,
        Err(failure) => {
            if let Err(error) = crate::runtime::bootstrap::restore_signals() {
                crate::fatal!(io_errno(&error), "restoring signals after Tokio connect failed");
            }
            if failure.error == Errno::ECONNREFUSED {
                write_stderr(&[b"no server running on ", socket_path.as_bytes(), b"\n"]);
            } else {
                let error = failure
                    .error
                    .desc()
                    .as_bytes();
                write_stderr(&[b"error connecting to ", socket_path.as_bytes(), b" (", error, b")\n"]);
            }
            drop(failure.core);
            return 1 as i32;
        }
    };
    core.install_client_role(ClientRole::new(process, flags, shell_command));
    let role_main = || client_role_main(core, process_owner, argc, argv, connected_fd, message_type, features);
    let role_exit = match run_role(role_main) {
        Ok(Ok(role_exit)) => role_exit,
        Ok(Err(exitval)) => return exitval,
        Err(error) => {
            crate::fatal!(io_errno(&error), "creating Tokio client runtime failed");
        }
    };
    match role_exit {
        ClientRoleExit::Finished(exitval) => exitval,
        ClientRoleExit::Exec(exec) => client_exec(exec),
    }
}

unsafe fn client_finish(core: CoreHandle, mut saved_tio: termios) -> i32 {
    let state = core.state();
    let (exit_message, attached, exit_type, flags, exit_value) = state.with_client_role(|role| {
        (role.exit_message(), role.is_attached(), role.exit_type(), role.flags(), role.exit_value())
    });
    let stdout_is_terminal = std::io::stdout().is_terminal();
    if attached {
        if stdout_is_terminal && let Some(message) = &exit_message {
            write_stdout(&[b"[", message, b"]\n"]);
        }
        let ppid = getppid();
        if exit_type == MessageType::MSG_DETACHKILL && ppid > 1 {
            kill(ppid, SIGHUP);
        }
    } else if flags.intersects(ClientFlags::CONTROL) {
        if let Some(message) = &exit_message {
            write_stdout(&[b"%exit ", message, b"\n"]);
        } else {
            write_stdout(&[b"%exit\n"]);
        }
        flush_stdout();
        if flags.intersects(ClientFlags::CONTROL_WAIT_EXIT) {
            control_wait_exit(STDIN_FILENO);
        }
        if flags.intersects(ClientFlags::CONTROL_CONTROL) {
            write_stdout(&[b"\x1B\\"]);
            flush_stdout();
            tcsetattr(STDOUT_FILENO, TCSAFLUSH, &raw mut saved_tio as *const termios);
        }
    } else if let Some(message) = &exit_message {
        write_stderr(&[message, b"\n"]);
    }
    setblocking(STDIN_FILENO, 1 as i32);
    setblocking(STDOUT_FILENO, 1 as i32);
    setblocking(STDERR_FILENO, 1 as i32);
    if attached
        && !stdout_is_terminal
        && let Some(message) = &exit_message
    {
        write_stdout(&[b"[", message, b"]\n"]);
    }
    exit_value
}

async unsafe fn client_role_main(
    core: CoreOwner,
    process_owner: Box<Process>,
    argc: i32,
    argv: *mut *mut ::core::ffi::c_char,
    fd: i32,
    message_type: MessageType,
    features: crate::terminal::tty_features::TerminalFeatures,
) -> Result<ClientRoleExit, i32> {
    #[cfg(feature = "usdt-probes")]
    crate::runtime::trace::probes::runtime__start!(|| crate::runtime::trace::ROLE_CLIENT);
    let mut driver = match RoleDriver::start(core) {
        Ok(driver) => driver,
        Err(error) => {
            crate::fatal!(io_errno(&error), "starting Tokio client backend failed");
        }
    };
    client_signal(SIGCHLD, &mut driver.io_context());
    if let Err(error) = crate::runtime::bootstrap::restore_signals() {
        crate::fatal!(io_errno(&error), "restoring Tokio client signals failed");
    }
    #[cfg(feature = "usdt-probes")]
    crate::runtime::trace::probes::runtime__ready!(|| crate::runtime::trace::ROLE_CLIENT);

    let core = driver
        .io_context()
        .core_handle();
    let state = core.state();
    let process = state.with_client_role(|role| role.process());
    let peer_id = proc_add_peer(process, fd, crate::process::proc::PeerDispatch::Client, &mut driver);
    state.with_client_role(|role| role.set_peer(peer_id));
    let role_result: Result<termios, i32> = async {
        let cwd = if let Some(cwd) = find_cwd() {
            cwd
        } else if let Some(home) = find_home() {
            home
        } else {
            b"/".as_slice()
                .into()
        };
        let mut ttynam: *const ::core::ffi::c_char = ttyname(STDIN_FILENO);
        if ttynam.is_null() {
            ttynam = b"\0".as_ptr() as *const ::core::ffi::c_char;
        }
        let mut termname: *const ::core::ffi::c_char = getenv(b"TERM\0".as_ptr() as *const ::core::ffi::c_char);
        if termname.is_null() {
            termname = b"\0".as_ptr() as *const ::core::ffi::c_char;
        }
        if 0 as i32 != 0 as i32 {
            crate::fatal!(Errno::last(), "pledge failed");
        }

        let mut caps = ptr::null_mut();
        let mut cause = ptr::null_mut();
        let mut ncaps = 0 as u32;
        if isatty(STDIN_FILENO) != 0
            && *termname as i32 != '\0' as i32
            && tty_term_read_list(termname, STDIN_FILENO, &raw mut caps, &raw mut ncaps, &raw mut cause)
                != 0 as i32
        {
            write_stderr(&[c_bytes!(cause), b"\n"]);
            free(cause as *mut ::core::ffi::c_void);
            return Err(1);
        }
        let mut tio = termios {
            c_iflag: 0,
            c_oflag: 0,
            c_cflag: 0,
            c_lflag: 0,
            c_line: 0,
            c_cc: [0; 32],
            c2rust_unnamed: C2Rust_Unnamed_12 {
                __ispeed: 0,
            },
            c2rust_unnamed_0: C2Rust_Unnamed_11 {
                __ospeed: 0,
            },
        };
        let mut saved_tio = tio;
        let flags = state.with_client_role(|role| role.flags());
        if flags.intersects(ClientFlags::CONTROL_CONTROL) {
            if tcgetattr(STDIN_FILENO, &raw mut saved_tio) != 0 as i32 {
                write_stderr(&[
                    b"tcgetattr failed: ",
                    Errno::last()
                        .desc()
                        .as_bytes(),
                    b"\n",
                ]);
                return Err(1);
            }
            cfmakeraw(&raw mut tio);
            tio.c_iflag = (ICRNL | IXANY) as tcflag_t;
            tio.c_oflag = (OPOST | ONLCR) as tcflag_t;
            tio.c_cflag = (CREAD | CS8 | HUPCL) as tcflag_t;
            tio.c_cc[VMIN as usize] = 1 as cc_t;
            tio.c_cc[VTIME as usize] = 0 as cc_t;
            cfsetispeed(&raw mut tio, cfgetispeed(&raw mut saved_tio as *const termios));
            cfsetospeed(&raw mut tio, cfgetospeed(&raw mut saved_tio as *const termios));
            tcsetattr(STDIN_FILENO, TCSANOW, &raw mut tio as *const termios);
        }

        client_send_identify(core, ttynam, termname, caps, ncaps, &cwd, features);
        tty_term_free_list(caps, ncaps);
        let peer_id = state.with_client_role(ClientRole::peer);
        if let Err(error) = proc_flush_peer(process, peer_id, &mut driver).await {
            let lost_server = state.with_client_role(ClientRole::lost_server);
            if error.kind() == std::io::ErrorKind::BrokenPipe && lost_server {
                return Ok(saved_tio);
            }
            crate::fatal!(io_errno(&error), "flushing client identify messages failed");
        }
        let peer_id = state.with_client_role(ClientRole::peer);

        if message_type == MessageType::MSG_COMMAND {
            let mut size = 0usize;
            let arguments = std::slice::from_raw_parts(argv, argc as usize);
            for &argument in arguments {
                size += c_bytes!(argument).len() + 1;
            }
            if size > (MAX_IMSGSIZE as usize) - size_of::<CommandMessageHeader>() {
                write_stderr(&[b"command too long\n"]);
                return Err(1);
            }
            let data = xmalloc(size_of::<CommandMessageHeader>() + size) as *mut CommandMessageHeader;
            (*data).argc = argc;
            if cmd_pack_argv(argc, argv, data.offset(1) as *mut ::core::ffi::c_char, size) != 0 as i32 {
                write_stderr(&[b"command too long\n"]);
                free(data as *mut ::core::ffi::c_void);
                return Err(1);
            }
            let message_size = size + size_of::<CommandMessageHeader>();
            let payload = std::slice::from_raw_parts(data.cast(), message_size);
            let peer = (*process)
                .peer_mut(peer_id)
                .expect("client command peer is no longer registered");
            if peer
                .send(message_type, payload, None)
                .is_err()
            {
                write_stderr(&[b"failed to send command\n"]);
                free(data as *mut ::core::ffi::c_void);
                return Err(1);
            }
            free(data as *mut ::core::ffi::c_void);
        } else if message_type == MessageType::MSG_SHELL {
            let peer = (*process)
                .peer_mut(peer_id)
                .expect("client shell peer is no longer registered");
            let _ = peer.send(message_type, &[], None);
        }

        if let Err(error) = proc_loop(process, &mut driver, |driver| {
            let mut file_remaining = driver.file_done_turn_cutoff();
            file_dispatch(driver, &mut file_remaining);
            0
        })
        .await
        {
            crate::fatal!(io_errno(&error), "Tokio client role loop failed");
        }
        Ok(saved_tio)
    }
    .await;
    #[cfg(feature = "usdt-probes")]
    crate::runtime::trace::probes::runtime__stop!(|| ());
    if let Err(error) = driver
        .close_pending_owners()
        .await
    {
        crate::fatal!(io_errno(&error), "closing client file owners failed");
    }
    let shutdown_result = proc_shutdown(process, &mut driver).await;
    if let Err(error) = driver
        .shutdown()
        .await
    {
        crate::fatal!(io_errno(&error), "joining Tokio client tasks failed");
    }
    let lost_server = state.with_client_role(ClientRole::lost_server);
    if let Err(error) = shutdown_result
        && (!lost_server || error.kind() != std::io::ErrorKind::BrokenPipe)
    {
        crate::fatal!(io_errno(&error), "flushing Tokio client role failed");
    }
    let exit_type = state.with_client_role(|role| role.exit_type());
    let role_exit = match role_result {
        Err(exitval) => Err(exitval),
        Ok(saved_tio) if exit_type == MessageType::MSG_EXEC => {
            let (command, flags) = state.with_client_role(|role| (role.take_exec(), role.flags()));
            let restore_stdout = if flags.intersects(ClientFlags::CONTROL_CONTROL) {
                Some(saved_tio)
            } else {
                None
            };
            let exec = ClientExec {
                shell: command.shell,
                command: command.command,
                login: flags.intersects(ClientFlags::LOGIN),
                restore_stdout,
                original_signal_mask: proc_original_signal_mask(process),
            };
            Ok(ClientRoleExit::Exec(exec))
        }
        Ok(saved_tio) => Ok(ClientRoleExit::Finished(client_finish(core, saved_tio))),
    };
    drop(process_owner);
    state.with_client_role(|role| role.clear_process());
    drop(driver);
    crate::runtime::probe::record_shutdown_completed();
    #[cfg(feature = "usdt-probes")]
    crate::runtime::trace::probes::runtime__stopped!(|| ());
    role_exit
}

unsafe fn client_send_identify(
    core: CoreHandle,
    tty_name: *const ::core::ffi::c_char,
    term_name: *const ::core::ffi::c_char,
    caps: *mut *mut ::core::ffi::c_char,
    cap_count: u32,
    cwd: &[u8],
    features: crate::terminal::tty_features::TerminalFeatures,
) {
    let (process, peer_id, client_flags) = core
        .state()
        .with_client_role(|role| (role.process(), role.peer(), role.flags()));
    let peer = (*process)
        .peer_mut(peer_id)
        .expect("client identify peer is no longer registered");
    let flags = client_flags.bits();
    let client_flag_bits = client_flags.bits();
    let feature_bits = features.bits();
    let _ = peer.send(MessageType::MSG_IDENTIFY_LONGFLAGS, &flags.to_ne_bytes(), None);
    let _ = peer.send(MessageType::MSG_IDENTIFY_LONGFLAGS, &client_flag_bits.to_ne_bytes(), None);
    let term_name = CStr::from_ptr(term_name).to_bytes_with_nul();
    let _ = peer.send(MessageType::MSG_IDENTIFY_TERM, term_name, None);
    let _ = peer.send(MessageType::MSG_IDENTIFY_FEATURES, &feature_bits.to_ne_bytes(), None);
    let tty_name = CStr::from_ptr(tty_name).to_bytes_with_nul();
    let _ = peer.send(MessageType::MSG_IDENTIFY_TTYNAME, tty_name, None);
    let cwd = build_c_string_or_fatal(|writer| writer.bytes(cwd));
    let _ = peer.send(MessageType::MSG_IDENTIFY_CWD, cwd.as_bytes_with_nul(), None);
    if cap_count != 0 {
        let caps = std::slice::from_raw_parts(caps, cap_count as usize);
        for &cap in caps {
            let cap = CStr::from_ptr(cap).to_bytes_with_nul();
            let _ = peer.send(MessageType::MSG_IDENTIFY_TERMINFO, cap, None);
        }
    }
    let stdin_fd = dup(STDIN_FILENO);
    if stdin_fd == -1 {
        crate::fatal!(Errno::last(), "dup failed");
    }
    let stdin = OwnedFd::from_raw_fd(stdin_fd);
    if let Err(Some(stdin)) = peer.send(MessageType::MSG_IDENTIFY_STDIN, &[], Some(stdin)) {
        let _ = stdin.into_raw_fd();
    }
    let stdout_fd = dup(STDOUT_FILENO);
    if stdout_fd == -1 {
        crate::fatal!(Errno::last(), "dup failed");
    }
    let stdout = OwnedFd::from_raw_fd(stdout_fd);
    if let Err(Some(stdout)) = peer.send(MessageType::MSG_IDENTIFY_STDOUT, &[], Some(stdout)) {
        let _ = stdout.into_raw_fd();
    }
    let pid = getpid();
    let _ = peer.send(MessageType::MSG_IDENTIFY_CLIENTPID, &pid.to_ne_bytes(), None);
    for (name, value) in std::env::vars_os() {
        let mut variable = name.into_vec();
        variable.push(b'=');
        variable.extend_from_slice(&value.into_vec());
        let variable = build_c_string_or_fatal(|writer| writer.bytes(&variable));
        let variable_len = variable
            .as_bytes_with_nul()
            .len();
        if variable_len <= (MAX_IMSGSIZE as usize) - WIRE_HEADER_LEN {
            let _ = peer.send(MessageType::MSG_IDENTIFY_ENVIRON, variable.as_bytes_with_nul(), None);
        }
    }
    let _ = peer.send(MessageType::MSG_IDENTIFY_DONE, &[], None);
}
unsafe fn client_exec(mut exec: ClientExec) -> ! {
    if let Some(saved_tio) = exec
        .restore_stdout
        .as_mut()
    {
        tcsetattr(STDOUT_FILENO, TCSAFLUSH, saved_tio);
    }
    let shell = build_c_string_or_fatal(|writer| writer.bytes(&exec.shell));
    let command = build_c_string_or_fatal(|writer| writer.bytes(&exec.command));
    crate::log_debug!(
        "shell {}, command {}",
        crate::app::log::LogBytes::new(&exec.shell),
        crate::app::log::LogBytes::new(&exec.command)
    );
    let argv0 = shell_argv0(&exec.shell, exec.login);
    let inherited_environment = ProcessEnvironment::capture();
    let exec_environment = inherited_environment
        .child_view()
        .with_variable(b"SHELL", &exec.shell)
        .unwrap_or_else(|_| crate::fatal!(Errno::ENOMEM, "preparing client exec environment"));
    let argv0 = build_c_string_or_fatal(|writer| writer.bytes(&argv0));
    let argv = [argv0.as_ptr(), c"-c".as_ptr(), command.as_ptr(), ptr::null()];
    proc_clear_signals(true);
    sigprocmask(SIG_SETMASK, &exec.original_signal_mask, ptr::null_mut());
    setblocking(STDIN_FILENO, 1 as i32);
    setblocking(STDOUT_FILENO, 1 as i32);
    setblocking(STDERR_FILENO, 1 as i32);
    closefrom(STDERR_FILENO + 1 as i32);
    execve_direct(
        shell.as_c_str(),
        argv.as_ptr(),
        exec_environment
            .child_view()
            .pointers()
            .cast(),
    );
    crate::fatal!(Errno::last(), "execl failed");
}
unsafe fn client_signal(sig: i32, io: &mut crate::app::driver::IoContext<'_>) {
    let mut sigact: sigaction = sigaction {
        __sigaction_handler: C2Rust_Unnamed_10 {
            sa_handler: None,
        },
        sa_mask: __sigset_t {
            __val: [0; 16],
        },
        sa_flags: 0,
        sa_restorer: None,
    };
    let mut status = 0;
    crate::log_debug!("client_signal: {}", crate::app::log::LogBytes::c_str(strsignal(sig)));
    let core = io.core_handle();
    let state = core.state();
    if sig == SIGCHLD {
        loop {
            let pid = waitpid(WAIT_ANY, &raw mut status, WNOHANG);
            if pid == 0 {
                break;
            }
            if pid != -1 {
                continue;
            }
            let error = Errno::last();
            if error == Errno::ECHILD {
                break;
            }
            crate::log_debug!("waitpid failed: {}", error.desc());
        }
    } else if !state.with_client_role(|role| role.is_attached()) {
        if sig == SIGTERM || sig == SIGHUP {
            let process = state.with_client_role(|role| role.process());
            proc_exit(process);
        }
    } else {
        match sig {
            SIGHUP => {
                state.with_client_role(|role| {
                    role.set_exit_reason(ClientExitReason::LostTty);
                    role.set_exit_value(1);
                    let _ = role.send(MessageType::MSG_EXITING, &[]);
                });
            }
            SIGTERM => {
                state.with_client_role(|role| {
                    if !role.is_suspended() {
                        role.set_exit_reason(ClientExitReason::Terminated);
                    }
                    role.set_exit_value(1);
                    let _ = role.send(MessageType::MSG_EXITING, &[]);
                });
            }
            SIGWINCH => {
                state.with_client_role(|role| {
                    let _ = role.send(MessageType::MSG_RESIZE, &[]);
                });
            }
            SIGCONT => {
                memset(&raw mut sigact as *mut ::core::ffi::c_void, 0 as i32, size_of::<sigaction>());
                sigemptyset(&raw mut sigact.sa_mask);
                sigact.sa_flags = SA_RESTART;
                sigact
                    .__sigaction_handler
                    .sa_handler = mem::transmute::<intptr_t, __sighandler_t>(1 as intptr_t);
                if sigaction(SIGTSTP, &raw mut sigact, ptr::null_mut()) != 0 as i32 {
                    crate::fatal!(Errno::last(), "sigaction failed");
                }
                state.with_client_role(|role| {
                    let _ = role.send(MessageType::MSG_WAKEUP, &[]);
                });
                state.with_client_role(|role| role.set_suspended(false));
            }
            _ => {}
        }
    };
}
unsafe fn client_file_check_cb(
    core: CoreHandle,
    _c: *mut Client,
    _event: crate::app::file::ClientFileEvent<'_>,
) -> usize {
    if core
        .state()
        .with_client_role(|role| role.exit_pending())
    {
        client_exit(core);
    }
    0
}
pub(crate) unsafe fn client_dispatch(message: Option<&mut PeerMessage>, driver: &mut RoleDriver) {
    let core = driver
        .io_context()
        .core_handle();
    let state = core.state();
    let Some(message) = message else {
        let process = state.with_client_role(|role| {
            if !role.exit_pending() {
                role.set_exit_reason(ClientExitReason::LostServer);
                role.set_exit_value(1);
            }
            role.process()
        });
        proc_exit(process);
        return;
    };
    if state.with_client_role(|role| role.is_attached()) {
        client_dispatch_attached(core, message);
    } else {
        client_dispatch_wait(core, message, driver);
    };
}
unsafe fn client_dispatch_exit_message(core: CoreHandle, payload: &[u8]) {
    let Some(update) = client_exit_from_wire(payload) else {
        crate::fatalx!("bad MSG_EXIT size");
    };
    core.state()
        .with_client_role(|role| {
            if let Some(exit_value) = update.exit_value {
                role.set_exit_value(exit_value);
            }
            if let Some(exit_message) = update.message {
                role.set_exit_reason(ClientExitReason::Message(exit_message));
            }
        });
}

fn client_exit_from_wire(payload: &[u8]) -> Option<ClientExitUpdate> {
    if payload.len() < size_of::<i32>() && !payload.is_empty() {
        return None;
    }
    let exit_value = if payload.len() >= size_of::<i32>() {
        let bytes = payload[..size_of::<i32>()]
            .try_into()
            .expect("validated exit status changed length");
        Some(i32::from_ne_bytes(bytes))
    } else {
        None
    };
    let exit_message = if payload.len() > size_of::<i32>() {
        let message = &payload[size_of::<i32>()..payload.len() - 1];
        Some(BString::from(c_string_bytes(message)))
    } else {
        None
    };
    Some(ClientExitUpdate {
        exit_value,
        message: exit_message,
    })
}

fn client_exec_from_wire(payload: &[u8]) -> Option<ClientExecCommand> {
    if payload.last() != Some(&0) {
        return None;
    }
    let command_end = payload
        .iter()
        .position(|byte| *byte == 0)?;
    if command_end + 1 == payload.len() {
        return None;
    }
    Some(ClientExecCommand {
        command: BString::from(&payload[..command_end]),
        shell: BString::from(c_string_bytes(&payload[command_end + 1..])),
    })
}

fn client_flags_from_wire(payload: &[u8]) -> ClientFlags {
    let bytes = payload
        .try_into()
        .expect("validated client flags payload changed length");
    ClientFlags::from_bits_retain(u64::from_ne_bytes(bytes))
}

unsafe fn client_dispatch_wait(core: CoreHandle, message: &mut PeerMessage, driver: &mut RoleDriver) {
    let state = core.state();
    if !state.with_client_role(|role| role.pledge_applied()) {
        if 0 as i32 != 0 as i32 {
            crate::fatal!(Errno::last(), "pledge failed");
        }
        state.with_client_role(|role| role.set_pledge_applied());
    }
    let header = message.header();
    let payload_length = message
        .payload()
        .len();
    match MessageType(header.message_type) {
        MessageType::MSG_EXIT | MessageType::MSG_SHUTDOWN => {
            client_dispatch_exit_message(core, message.payload());
            state.with_client_role(|role| role.set_exit_pending());
            client_exit(core);
        }
        MessageType::MSG_READY => {
            if payload_length != 0 {
                crate::fatalx!("bad MSG_READY size");
            }
            state.with_client_role(|role| {
                role.set_attached();
                let _ = role.send(MessageType::MSG_RESIZE, &[]);
            });
        }
        MessageType::MSG_VERSION => {
            if payload_length != 0 {
                crate::fatalx!("bad MSG_VERSION size");
            }
            let client_version = PROTOCOL_VERSION.to_string();
            let server_version = (header.peer_id & 0xff).to_string();
            write_stderr(&[
                b"protocol version mismatch (client ",
                client_version.as_bytes(),
                b", server ",
                server_version.as_bytes(),
                b")\n",
            ]);
            let process = state.with_client_role(|role| {
                role.set_exit_value(1);
                role.process()
            });
            proc_exit(process);
        }
        MessageType::MSG_FLAGS => {
            if payload_length != size_of::<u64>() {
                crate::fatalx!("bad MSG_FLAGS string");
            }
            let flags = client_flags_from_wire(message.payload());
            state.with_client_role(|role| role.set_flags(flags));
            crate::log_debug!("new flags are {:#x}", flags.bits());
        }
        MessageType::MSG_SHELL => {
            if message
                .payload()
                .last()
                != Some(&0)
            {
                crate::fatalx!("bad MSG_SHELL string");
            }
            let shell = BString::from(c_string_bytes(message.payload()));
            let (command, flags, process) =
                state.with_client_role(|role| (role.shell_command(), role.flags(), role.process()));
            client_exec(ClientExec {
                shell,
                command,
                login: flags.intersects(ClientFlags::LOGIN),
                restore_stdout: None,
                original_signal_mask: proc_original_signal_mask(process),
            });
        }
        MessageType::MSG_DETACH | MessageType::MSG_DETACHKILL => {
            state.with_client_role(|role| {
                let _ = role.send(MessageType::MSG_EXITING, &[]);
            });
        }
        MessageType::MSG_EXITED => {
            let process = state.with_client_role(|role| role.process());
            proc_exit(process);
        }
        MessageType::MSG_READ_OPEN => {
            let (process, peer, flags) =
                state.with_client_role(|role| (role.process(), role.peer(), role.flags()));
            file_read_open(
                core,
                &mut driver.io_context(),
                process,
                peer,
                message,
                true,
                !flags.intersects(ClientFlags::CONTROL),
                Some(Box::new(|core, client, event| client_file_check_cb(core, client, event))),
            );
        }
        MessageType::MSG_READ_CANCEL => {
            file_read_cancel(core, &mut driver.io_context(), message);
        }
        MessageType::MSG_WRITE_OPEN => {
            let (process, peer, flags) =
                state.with_client_role(|role| (role.process(), role.peer(), role.flags()));
            file_write_open(
                core,
                &mut driver.io_context(),
                process,
                peer,
                message,
                true,
                !flags.intersects(ClientFlags::CONTROL),
                Some(Box::new(|core, client, event| client_file_check_cb(core, client, event))),
            );
        }
        MessageType::MSG_WRITE => {
            file_write_data(core, &mut driver.io_context(), message);
        }
        MessageType::MSG_WRITE_CLOSE => {
            file_write_close(core, &mut driver.io_context(), message);
        }
        MessageType::MSG_OLDSTDERR | MessageType::MSG_OLDSTDIN | MessageType::MSG_OLDSTDOUT => {
            write_stderr(&[b"server version is too old for client\n"]);
            let process = state.with_client_role(|role| role.process());
            proc_exit(process);
        }
        _ => {
            crate::log_debug!("unknown message type {}", header.message_type);
        }
    };
}
unsafe fn client_dispatch_attached(core: CoreHandle, message: &mut PeerMessage) {
    let state = core.state();
    let mut sigact: sigaction = sigaction {
        __sigaction_handler: C2Rust_Unnamed_10 {
            sa_handler: None,
        },
        sa_mask: __sigset_t {
            __val: [0; 16],
        },
        sa_flags: 0,
        sa_restorer: None,
    };
    let header = message.header();
    let payload_length = message
        .payload()
        .len();
    match MessageType(header.message_type) {
        MessageType::MSG_FLAGS => {
            if payload_length != size_of::<u64>() {
                crate::fatalx!("bad MSG_FLAGS string");
            }
            let flags = client_flags_from_wire(message.payload());
            state.with_client_role(|role| role.set_flags(flags));
            crate::log_debug!("new flags are {:#x}", flags.bits());
        }
        MessageType::MSG_DETACH | MessageType::MSG_DETACHKILL => {
            if message
                .payload()
                .last()
                != Some(&0)
            {
                crate::fatalx!("bad MSG_DETACH string");
            }
            let session = BString::from(c_string_bytes(message.payload()));
            let exit_reason = if header.message_type == MessageType::MSG_DETACHKILL.0 {
                ClientExitReason::DetachedHangup(session)
            } else {
                ClientExitReason::Detached(session)
            };
            state.with_client_role(|role| {
                role.set_exit_type(MessageType(header.message_type));
                role.set_exit_reason(exit_reason);
                let _ = role.send(MessageType::MSG_EXITING, &[]);
            });
        }
        MessageType::MSG_EXEC => {
            let Some(exec) = client_exec_from_wire(message.payload()) else {
                crate::fatalx!("bad MSG_EXEC string");
            };
            state.with_client_role(|role| {
                role.set_exec(exec);
                role.set_exit_type(MessageType(header.message_type));
                let _ = role.send(MessageType::MSG_EXITING, &[]);
            });
        }
        MessageType::MSG_EXIT => {
            client_dispatch_exit_message(core, message.payload());
            state.with_client_role(|role| {
                if !role.has_exit_reason() {
                    role.set_exit_reason(ClientExitReason::Exited);
                }
                let _ = role.send(MessageType::MSG_EXITING, &[]);
            });
        }
        MessageType::MSG_EXITED => {
            if payload_length != 0 {
                crate::fatalx!("bad MSG_EXITED size");
            }
            let process = state.with_client_role(|role| role.process());
            proc_exit(process);
        }
        MessageType::MSG_SHUTDOWN => {
            if payload_length != 0 {
                crate::fatalx!("bad MSG_SHUTDOWN size");
            }
            state.with_client_role(|role| {
                let _ = role.send(MessageType::MSG_EXITING, &[]);
                role.set_exit_reason(ClientExitReason::ServerExited);
                role.set_exit_value(1);
            });
        }
        MessageType::MSG_SUSPEND => {
            if payload_length != 0 {
                crate::fatalx!("bad MSG_SUSPEND size");
            }
            sigemptyset(&raw mut sigact.sa_mask);
            sigact.sa_flags = SA_RESTART;
            sigact
                .__sigaction_handler
                .sa_handler = SIG_DFL;
            if sigaction(SIGTSTP, &raw mut sigact, ptr::null_mut()) != 0 as i32 {
                crate::fatal!(Errno::last(), "sigaction failed");
            }
            state.with_client_role(|role| role.set_suspended(true));
            kill(getpid(), SIGTSTP);
        }
        MessageType::MSG_LOCK => {
            if message
                .payload()
                .last()
                != Some(&0)
            {
                crate::fatalx!("bad MSG_LOCK string");
            }
            let data = message
                .payload_mut()
                .as_mut_ptr()
                .cast();
            system(data);
            state.with_client_role(|role| {
                let _ = role.send(MessageType::MSG_UNLOCK, &[]);
            });
        }
        _ => {
            crate::log_debug!("unknown message type {}", header.message_type);
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client_role() -> ClientRole {
        ClientRole::new(ptr::null_mut(), ClientFlags::LOGIN, Some(BString::from(b"printf \xff".as_slice())))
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

    #[test]
    fn explicit_exec_environment_does_not_mutate_the_client_process() {
        let before = std::env::vars_os().collect::<Vec<_>>();
        let inherited = ProcessEnvironment::capture();
        let _exec_environment = unsafe {
            inherited
                .child_view()
                .with_variable(b"SHELL", b"/bin/explicit")
                .unwrap()
        };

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
        let role = client_role();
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
    fn exit_message_wire_data_keeps_status_and_c_string_semantics() {
        let status = 42_i32.to_ne_bytes();
        let mut payload = status.to_vec();
        payload.extend_from_slice(b"reason\0ignored");

        let update = client_exit_from_wire(&payload).unwrap();
        assert_eq!(update.exit_value, Some(42));
        let message = update
            .message
            .unwrap();
        assert_eq!(message, BString::from(b"reason".as_slice()));
        assert!(client_exit_from_wire(&[]).is_some());
        assert!(client_exit_from_wire(&[1, 2, 3]).is_none());
    }

    #[test]
    fn exec_wire_data_and_shell_command_are_owned_bytes() {
        let role = client_role();
        let exec = client_exec_from_wire(b"echo \xff\0/bin/sh\0trailing\0").unwrap();
        assert_eq!(exec.command, BString::from(b"echo \xff".as_slice()));
        assert_eq!(exec.shell, BString::from(b"/bin/sh".as_slice()));
        assert_eq!(role.shell_command(), BString::from(b"printf \xff".as_slice()));

        role.set_exec(exec);
        let exec = role.take_exec();
        drop(role);
        assert_eq!(exec.command, BString::from(b"echo \xff".as_slice()));
        assert_eq!(exec.shell, BString::from(b"/bin/sh".as_slice()));
        assert!(client_exec_from_wire(b"command\0").is_none());
        assert!(client_exec_from_wire(b"command\0/bin/sh").is_none());
    }
}
