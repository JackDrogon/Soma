use std::collections::VecDeque;
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd};
use std::os::unix::net::UnixStream as StdUnixStream;

use tokio::net::UnixStream;
use tokio::sync::{mpsc, watch};

use crate::app::driver::{CoreStep, PeerDriverEvent, RoleDriver};
pub use crate::ipc::imsg::{imsg, imsg_hdr};
use crate::ipc::imsg_buffer::{
    ibuf, ibuf_add, ibuf_data, ibuf_fd_get, ibuf_fd_set, ibuf_free, ibuf_open, ibuf_skip,
};
use crate::ipc::owned::{AcceptedConnection, PeerCredentials, PeerMessage, PeerMessageHeader};
use crate::ipc::transport::{
    PeerOutputSender, PeerTerminalCause, PeerTransport, peer_output_channel,
};
use crate::runtime::flow::ResourceFlowProducer;
use crate::runtime::identity::ResourceId;
use crate::runtime::io::{
    IoTaskKind, ModelLink, QuiesceIntent, ResourceLifecycle, TaskMetadata, UnregisteredResource,
};
use crate::runtime::witness::Descriptor;

unsafe extern "C" {
    unsafe fn xstrdup(_: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    static mut socket_path: *const ::core::ffi::c_char;
    unsafe fn getversion() -> *const ::core::ffi::c_char;
    unsafe fn log_open(_: *const ::core::ffi::c_char);
    unsafe fn log_toggle(_: *const ::core::ffi::c_char);
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
    unsafe fn fatal(_: *const ::core::ffi::c_char, ...) -> !;
}
pub use crate::platform::libc_bindings::{
    __sighandler_t, __sigset_t, __socket_type, AF_UNIX, PF_UNSPEC, SA_RESTART, SIG_DFL,
    SIG_SETMASK, SIGCHLD, SIGCONT, SIGHUP, SIGINT, SIGPIPE, SIGQUIT, SIGTERM, SIGTSTP, SIGTTIN,
    SIGTTOU, SIGUSR1, SIGUSR2, SIGWINCH, gid_t, pid_t, sigaction,
    sigaction_handler as C2Rust_Unnamed_9, sigset_t, size_t, uid_t, uint32_t, utsname,
};
use crate::platform::libc_bindings::{
    close, daemon, fork, free, getpid, intptr_t, libc_sigaction as sigaction, memset, setproctitle,
    sigemptyset, sigprocmask, socketpair, uname,
};
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct msgtype(pub ::core::ffi::c_uint);
impl msgtype {
    pub const MSG_VERSION: Self = Self(12);
    pub const MSG_IDENTIFY_FLAGS: Self = Self(100);
    pub const MSG_IDENTIFY_TERM: Self = Self(101);
    pub const MSG_IDENTIFY_TTYNAME: Self = Self(102);
    pub const MSG_IDENTIFY_OLDCWD: Self = Self(103);
    pub const MSG_IDENTIFY_STDIN: Self = Self(104);
    pub const MSG_IDENTIFY_ENVIRON: Self = Self(105);
    pub const MSG_IDENTIFY_DONE: Self = Self(106);
    pub const MSG_IDENTIFY_CLIENTPID: Self = Self(107);
    pub const MSG_IDENTIFY_CWD: Self = Self(108);
    pub const MSG_IDENTIFY_FEATURES: Self = Self(109);
    pub const MSG_IDENTIFY_STDOUT: Self = Self(110);
    pub const MSG_IDENTIFY_LONGFLAGS: Self = Self(111);
    pub const MSG_IDENTIFY_TERMINFO: Self = Self(112);
    pub const MSG_COMMAND: Self = Self(200);
    pub const MSG_DETACH: Self = Self(201);
    pub const MSG_DETACHKILL: Self = Self(202);
    pub const MSG_EXIT: Self = Self(203);
    pub const MSG_EXITED: Self = Self(204);
    pub const MSG_EXITING: Self = Self(205);
    pub const MSG_LOCK: Self = Self(206);
    pub const MSG_READY: Self = Self(207);
    pub const MSG_RESIZE: Self = Self(208);
    pub const MSG_SHELL: Self = Self(209);
    pub const MSG_SHUTDOWN: Self = Self(210);
    pub const MSG_OLDSTDERR: Self = Self(211);
    pub const MSG_OLDSTDIN: Self = Self(212);
    pub const MSG_OLDSTDOUT: Self = Self(213);
    pub const MSG_SUSPEND: Self = Self(214);
    pub const MSG_UNLOCK: Self = Self(215);
    pub const MSG_WAKEUP: Self = Self(216);
    pub const MSG_EXEC: Self = Self(217);
    pub const MSG_FLAGS: Self = Self(218);
    pub const MSG_READ_OPEN: Self = Self(300);
    pub const MSG_READ: Self = Self(301);
    pub const MSG_READ_DONE: Self = Self(302);
    pub const MSG_WRITE_OPEN: Self = Self(303);
    pub const MSG_WRITE: Self = Self(304);
    pub const MSG_WRITE_READY: Self = Self(305);
    pub const MSG_WRITE_CLOSE: Self = Self(306);
    pub const MSG_READ_CANCEL: Self = Self(307);
    pub const MSG_WRITE_DONE: Self = Self(308);
}
#[repr(C)]
pub struct tmuxpeer {
    _private: [u8; 0],
}
struct Peer {
    pub parent: *mut tmuxproc,
    pub uid: uid_t,
    pub gid: gid_t,
    pub flags: ::core::ffi::c_int,
    pub dispatchcb: Option<unsafe fn(*mut imsg, *mut ::core::ffi::c_void, &mut RoleDriver) -> ()>,
    pub arg: *mut ::core::ffi::c_void,
    resource: ResourceId,
    output: Option<PeerOutputSender>,
    backlog: VecDeque<PeerMessage>,
    cancel: watch::Sender<bool>,
    writes_completed: watch::Receiver<u64>,
    shutdown_wr: watch::Receiver<bool>,
    writes_accepted: u64,
    terminal: bool,
}
#[repr(C)]
pub struct tmuxproc {
    _private: [u8; 0],
}
struct Process {
    pub name: *const ::core::ffi::c_char,
    pub exit: ::core::ffi::c_int,
    pub signalcb:
        Option<unsafe fn(::core::ffi::c_int, &mut crate::app::driver::IoContext<'_>) -> ()>,
    pub original_signal_mask: sigset_t,
    peers: Vec<Box<Peer>>,
    retired_resources: Vec<ResourceId>,
}
pub const PROTOCOL_VERSION: ::core::ffi::c_int = 8 as ::core::ffi::c_int;
pub const PEER_BAD: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;

/// Report what IPC peers still hold: queued messages, their payload, and the
/// descriptors those messages carry. Peer sockets, tasks and leases belong to
/// the resource table.
///
/// Only the server role owns a peer list the census can reach, so a role
/// without one leaves the family unreported rather than claiming a zero.
#[cfg(any(test, soma_internal_resource_probe))]
pub(crate) fn census(census: &mut crate::runtime::census::ResourceCensus) {
    let process = unsafe { crate::app::server::server_proc };
    if process.is_null() {
        return;
    }
    // SAFETY: `server_proc` points at the server role's process for the whole
    // role lifetime, and the census runs on that role's thread.
    for peer in unsafe { &(*process.cast::<Process>()).peers } {
        for message in &peer.backlog {
            message.census(census);
        }
    }
    census.cover(crate::runtime::census::OwnerFamily::Peer);
}

pub(crate) unsafe fn proc_dispatch_peer_message(
    peer: *mut tmuxpeer,
    message: *mut imsg,
    driver: &mut RoleDriver,
) -> CoreStep {
    (*peer.cast::<Peer>())
        .dispatchcb
        .expect("non-null function pointer")(message, (*peer.cast::<Peer>()).arg, driver);
    CoreStep::Complete
}

unsafe extern "C" fn peer_check_version(
    mut peer: *mut tmuxpeer,
    mut imsg: *mut imsg,
) -> ::core::ffi::c_int {
    let mut version: ::core::ffi::c_int = 0;
    version = ((*imsg).hdr.peerid & 0xff as uint32_t) as ::core::ffi::c_int;
    if (*imsg).hdr.r#type != msgtype::MSG_VERSION.0 as ::core::ffi::c_int as uint32_t
        && version != PROTOCOL_VERSION
    {
        log_debug(
            b"peer %p bad version %d\0".as_ptr() as *const ::core::ffi::c_char,
            peer,
            version,
        );
        proc_send(
            peer,
            msgtype::MSG_VERSION,
            -1 as ::core::ffi::c_int,
            ::core::ptr::null::<::core::ffi::c_void>(),
            0 as size_t,
        );
        (*peer.cast::<Peer>()).flags |= PEER_BAD;
        return -1 as ::core::ffi::c_int;
    }
    return 0 as ::core::ffi::c_int;
}
pub unsafe fn proc_send(
    mut peer: *mut tmuxpeer,
    mut r#type: msgtype,
    mut fd: ::core::ffi::c_int,
    mut buf: *const ::core::ffi::c_void,
    mut len: size_t,
) -> ::core::ffi::c_int {
    if peer.is_null()
        || (*peer.cast::<Peer>()).flags & PEER_BAD != 0
        || (*peer.cast::<Peer>()).terminal
        || (*peer.cast::<Peer>())
            .output
            .as_ref()
            .is_none_or(PeerOutputSender::is_closed)
    {
        return -1 as ::core::ffi::c_int;
    }
    log_debug(
        b"sending message %d to peer %p (%zu bytes)\0".as_ptr() as *const ::core::ffi::c_char,
        r#type.0,
        peer,
        len,
    );
    if (*peer.cast::<Peer>()).backlog.try_reserve(1).is_err() {
        return -1 as ::core::ffi::c_int;
    }
    let payload = if len == 0 {
        &[][..]
    } else {
        ::core::slice::from_raw_parts(buf.cast::<u8>(), len)
    };
    let header = PeerMessageHeader {
        message_type: r#type.0,
        encoded_len: 0,
        peer_id: PROTOCOL_VERSION as u32,
        process_id: getpid() as u32,
    };
    let Ok(message) = PeerMessage::try_copy(header, payload, None) else {
        return -1;
    };
    let (header, payload, _) = message.into_parts();
    // The caller hands over a raw descriptor, so this is where the role takes
    // ownership of it and where the census starts counting it.
    let descriptor = (fd >= 0).then(|| Descriptor::owned(OwnedFd::from_raw_fd(fd)));
    let message = PeerMessage::from_parts(header, payload, descriptor);
    (*peer.cast::<Peer>()).writes_accepted = (*peer.cast::<Peer>()).writes_accepted.wrapping_add(1);
    if !(*peer.cast::<Peer>()).backlog.is_empty() {
        (*peer.cast::<Peer>()).backlog.push_back(message);
    } else if let Err(error) = (*peer.cast::<Peer>())
        .output
        .as_ref()
        .expect("active peer has no output route")
        .try_send(message)
    {
        match error {
            mpsc::error::TrySendError::Full(message) => {
                (*peer.cast::<Peer>()).backlog.push_back(message)
            }
            mpsc::error::TrySendError::Closed(_) => {
                (*peer.cast::<Peer>()).terminal = true;
                return -1;
            }
        }
    }
    0
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn proc_start(mut name: *const ::core::ffi::c_char) -> *mut tmuxproc {
    let mut u: utsname = utsname {
        sysname: [0; 65],
        nodename: [0; 65],
        release: [0; 65],
        version: [0; 65],
        machine: [0; 65],
        domainname: [0; 65],
    };
    log_open(name);
    setproctitle(
        b"%s (%s)\0".as_ptr() as *const ::core::ffi::c_char,
        name,
        socket_path,
    );
    if uname(&raw mut u) < 0 as ::core::ffi::c_int {
        memset(
            &raw mut u as *mut ::core::ffi::c_void,
            0 as ::core::ffi::c_int,
            ::core::mem::size_of::<utsname>(),
        );
    }
    log_debug(
        b"%s started (%ld): version %s, socket %s, protocol %d\0".as_ptr()
            as *const ::core::ffi::c_char,
        name,
        getpid() as ::core::ffi::c_long,
        getversion(),
        socket_path,
        PROTOCOL_VERSION,
    );
    log_debug(
        b"on %s %s %s\0".as_ptr() as *const ::core::ffi::c_char,
        &raw mut u.sysname as *mut ::core::ffi::c_char,
        &raw mut u.release as *mut ::core::ffi::c_char,
        &raw mut u.version as *mut ::core::ffi::c_char,
    );
    log_debug(b"using Rust terminfo\0".as_ptr() as *const ::core::ffi::c_char);
    return proc_prepare(name);
}
unsafe fn proc_prepare(mut name: *const ::core::ffi::c_char) -> *mut tmuxproc {
    let mut tp = Box::new(Process {
        name: xstrdup(name),
        exit: 0,
        signalcb: None,
        original_signal_mask: ::core::mem::zeroed(),
        peers: Vec::new(),
        retired_resources: Vec::new(),
    });
    sigprocmask(
        SIG_SETMASK,
        ::core::ptr::null::<sigset_t>(),
        &raw mut tp.original_signal_mask,
    );
    Box::into_raw(tp).cast()
}
pub(crate) unsafe fn proc_set_original_signal_mask(mut tp: *mut tmuxproc, mask: sigset_t) {
    (*tp.cast::<Process>()).original_signal_mask = mask;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn proc_restore_signal_mask(mut tp: *mut tmuxproc) {
    sigprocmask(
        SIG_SETMASK,
        &raw mut (*tp.cast::<Process>()).original_signal_mask,
        ::core::ptr::null_mut::<sigset_t>(),
    );
}
unsafe fn proc_dispatch_signals(
    tp: *mut tmuxproc,
    driver: &mut RoleDriver,
) -> std::io::Result<usize> {
    let signalcb = (*tp.cast::<Process>())
        .signalcb
        .expect("non-null function pointer");
    driver.dispatch_signal_turn(|io, signum| unsafe { signalcb(signum, io) })
}

unsafe fn proc_pump_peer_output(tp: *mut tmuxproc) {
    for peer in &mut (*tp.cast::<Process>()).peers {
        while let Some(message) = peer.backlog.pop_front() {
            let Some(output) = peer.output.as_ref() else {
                peer.backlog.push_front(message);
                break;
            };
            match output.try_send(message) {
                Ok(()) => {}
                Err(mpsc::error::TrySendError::Full(message)) => {
                    peer.backlog.push_front(message);
                    break;
                }
                Err(mpsc::error::TrySendError::Closed(_)) => {
                    peer.terminal = true;
                    peer.backlog.clear();
                    break;
                }
            }
        }
    }
}

unsafe fn proc_find_peer(tp: *mut tmuxproc, resource: ResourceId) -> Option<*mut tmuxpeer> {
    (*tp.cast::<Process>())
        .peers
        .iter_mut()
        .find(|peer| peer.resource == resource)
        .map(|peer| (&mut **peer as *mut Peer).cast::<tmuxpeer>())
}

unsafe fn proc_dispatch_owned_message(
    peer: *mut tmuxpeer,
    message: PeerMessage,
    driver: &mut RoleDriver,
) {
    let (header, payload, descriptor) = message.into_parts();
    let total = ::core::mem::size_of::<imsg_hdr>() + payload.len();
    let buffer = ibuf_open(total);
    if buffer.is_null() {
        (*peer.cast::<Peer>()).terminal = true;
        proc_dispatch_peer_message(peer, ::core::ptr::null_mut(), driver);
        return;
    }
    let header = imsg_hdr {
        r#type: header.message_type,
        len: header.encoded_len,
        peerid: header.peer_id,
        pid: header.process_id,
    };
    if ibuf_add(
        buffer,
        (&raw const header).cast::<core::ffi::c_void>(),
        ::core::mem::size_of::<imsg_hdr>(),
    ) == -1
        || ibuf_add(
            buffer,
            payload.as_ptr().cast::<core::ffi::c_void>(),
            payload.len(),
        ) == -1
    {
        ibuf_free(buffer);
        (*peer.cast::<Peer>()).terminal = true;
        proc_dispatch_peer_message(peer, ::core::ptr::null_mut(), driver);
        return;
    }
    if let Some(descriptor) = descriptor.as_ref() {
        // The buffer only borrows the descriptor for the length of this
        // dispatch. Whether it survives depends on the consumer, which is not
        // known until the dispatch returns, so the carrier keeps owning it.
        ibuf_fd_set(buffer, descriptor.as_raw_fd());
    }
    let _ = ibuf_skip(buffer, ::core::mem::size_of::<imsg_hdr>());
    let mut legacy = imsg {
        hdr: header,
        data: if payload.is_empty() {
            core::ptr::null_mut()
        } else {
            ibuf_data(buffer)
        },
        buf: buffer,
    };
    log_debug(
        b"peer %p message %d\0".as_ptr() as *const core::ffi::c_char,
        peer,
        legacy.hdr.r#type,
    );
    if peer_check_version(peer, &raw mut legacy) == 0 {
        let _ = proc_dispatch_peer_message(peer, &raw mut legacy, driver);
    }
    settle_dispatched_descriptor(buffer, descriptor);
}

/// Free the dispatch buffer and settle who owns the descriptor it carried.
///
/// A consumer that keeps a received descriptor takes it out of the buffer and
/// becomes its owner: `server_client_dispatch_identify` parks it in the client,
/// where the client walk of the census goes on counting it. A descriptor no
/// consumer wanted is still the carrier's, and taking it back before the buffer
/// is freed is what keeps the carrier's drop the one real close instead of a
/// second one.
unsafe fn settle_dispatched_descriptor(buffer: *mut ibuf, descriptor: Option<Descriptor<OwnedFd>>) {
    let consumer_kept_it = ibuf_fd_get(buffer) < 0;
    ibuf_free(buffer);
    let Some(descriptor) = descriptor else {
        return;
    };
    if consumer_kept_it {
        let _ = descriptor.release_ownership().into_raw_fd();
        return;
    }
    // Nobody wanted it, so dropping the carrier here is the real close.
    drop(descriptor);
}

unsafe fn proc_dispatch_peer_events(tp: *mut tmuxproc, driver: &mut RoleDriver) {
    for _ in 0..64 {
        let Some(event) = driver.take_peer_event() else {
            break;
        };
        match event {
            PeerDriverEvent::Message(input) => {
                if let Some(peer) = proc_find_peer(tp, input.source.resource()) {
                    if (*peer.cast::<Peer>()).flags & PEER_BAD == 0 {
                        proc_dispatch_owned_message(peer, input.message, driver);
                    }
                }
            }
            PeerDriverEvent::Terminal(terminal) => {
                {
                    let mut io = driver.io_context();
                    if matches!(
                        io.resources().lifecycle(terminal.source.resource()),
                        Ok(ResourceLifecycle::Active)
                    ) {
                        let _ = io
                            .resources_mut()
                            .begin_quiesce(terminal.source.resource(), QuiesceIntent::Close);
                    }
                }
                if let Some(peer) = proc_find_peer(tp, terminal.source.resource()) {
                    (*peer.cast::<Peer>()).terminal = true;
                    if !matches!(terminal.cause, PeerTerminalCause::Cancelled) {
                        let _ = proc_dispatch_peer_message(peer, core::ptr::null_mut(), driver);
                    }
                }
            }
        }
    }
    proc_pump_peer_output(tp);
    let drained_bad: Vec<*mut tmuxpeer> = (*tp.cast::<Process>())
        .peers
        .iter_mut()
        .filter(|peer| {
            peer.flags & PEER_BAD != 0
                && !peer.terminal
                && peer.backlog.is_empty()
                && *peer.writes_completed.borrow() == peer.writes_accepted
        })
        .map(|peer| (&mut **peer as *mut Peer).cast::<tmuxpeer>())
        .collect();
    for peer in drained_bad {
        (*peer.cast::<Peer>()).terminal = true;
        let _ = proc_dispatch_peer_message(peer, core::ptr::null_mut(), driver);
    }
    (*tp.cast::<Process>())
        .retired_resources
        .retain(|resource| {
            !matches!(
                driver
                    .io_context()
                    .resources_mut()
                    .finish_quiesce(*resource),
                Ok(crate::runtime::io::QuiesceOutcome::Closed)
            )
        });
}
pub async unsafe fn proc_loop<F>(
    mut tp: *mut tmuxproc,
    driver: &mut RoleDriver,
    mut loopcb: F,
) -> std::io::Result<()>
where
    F: FnMut(&mut RoleDriver) -> ::core::ffi::c_int,
{
    log_debug(
        b"%s loop enter\0".as_ptr() as *const ::core::ffi::c_char,
        (*tp.cast::<Process>()).name,
    );
    loop {
        if (*tp.cast::<Process>()).exit != 0 {
            break;
        }
        driver.wait_for_progress().await?;
        proc_dispatch_signals(tp, driver)?;
        proc_dispatch_peer_events(tp, driver);
        driver.dispatch_legacy_turn()?;
        driver.dispatch_io_turn()?;
        if (*tp.cast::<Process>()).exit != 0 || loopcb(driver) != 0 {
            break;
        }
    }
    log_debug(
        b"%s loop exit\0".as_ptr() as *const ::core::ffi::c_char,
        (*tp.cast::<Process>()).name,
    );
    Ok(())
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn proc_exit(mut tp: *mut tmuxproc) {
    (*tp.cast::<Process>()).exit = 1 as ::core::ffi::c_int;
}
pub(crate) const PROC_SIGNAL_DEFAULTS_BEFORE_BACKEND: &[::core::ffi::c_int] = &[SIGPIPE, SIGTSTP];
pub(crate) const PROC_SIGNAL_DEFAULTS_AFTER_BACKEND: &[::core::ffi::c_int] = &[
    SIGINT, SIGQUIT, SIGHUP, SIGCHLD, SIGCONT, SIGTERM, SIGUSR1, SIGUSR2, SIGWINCH,
];

pub(crate) unsafe fn reset_signal_dispositions(signals: &[::core::ffi::c_int], action: &sigaction) {
    let mut signal = signals.as_ptr();
    let end = signal.add(signals.len());
    while signal != end {
        sigaction(*signal, action, ::core::ptr::null_mut::<sigaction>());
        signal = signal.add(1);
    }
}
pub unsafe fn proc_prepare_signals(
    mut tp: *mut tmuxproc,
    mut signalcb: Option<
        unsafe fn(::core::ffi::c_int, &mut crate::app::driver::IoContext<'_>) -> (),
    >,
) {
    let mut sa: sigaction = sigaction {
        __sigaction_handler: C2Rust_Unnamed_9 { sa_handler: None },
        sa_mask: __sigset_t { __val: [0; 16] },
        sa_flags: 0,
        sa_restorer: None,
    };
    (*tp.cast::<Process>()).signalcb = signalcb;
    memset(
        &raw mut sa as *mut ::core::ffi::c_void,
        0 as ::core::ffi::c_int,
        ::core::mem::size_of::<sigaction>(),
    );
    sigemptyset(&raw mut sa.sa_mask);
    sa.sa_flags = SA_RESTART;
    sa.__sigaction_handler.sa_handler =
        ::core::mem::transmute::<intptr_t, __sighandler_t>(1 as ::core::ffi::c_int as intptr_t);
    sigaction(SIGPIPE, &raw mut sa, ::core::ptr::null_mut::<sigaction>());
    sigaction(SIGTSTP, &raw mut sa, ::core::ptr::null_mut::<sigaction>());
    sigaction(SIGTTIN, &raw mut sa, ::core::ptr::null_mut::<sigaction>());
    sigaction(SIGTTOU, &raw mut sa, ::core::ptr::null_mut::<sigaction>());
    sigaction(SIGQUIT, &raw mut sa, ::core::ptr::null_mut::<sigaction>());
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn proc_clear_signals(_tp: *mut tmuxproc, mut defaults: ::core::ffi::c_int) {
    let mut sa: sigaction = sigaction {
        __sigaction_handler: C2Rust_Unnamed_9 { sa_handler: None },
        sa_mask: __sigset_t { __val: [0; 16] },
        sa_flags: 0,
        sa_restorer: None,
    };
    memset(
        &raw mut sa as *mut ::core::ffi::c_void,
        0 as ::core::ffi::c_int,
        ::core::mem::size_of::<sigaction>(),
    );
    sigemptyset(&raw mut sa.sa_mask);
    sa.sa_flags = SA_RESTART;
    sa.__sigaction_handler.sa_handler = SIG_DFL;
    reset_signal_dispositions(PROC_SIGNAL_DEFAULTS_BEFORE_BACKEND, &sa);
    if defaults != 0 {
        reset_signal_dispositions(PROC_SIGNAL_DEFAULTS_AFTER_BACKEND, &sa);
    }
}
pub unsafe fn proc_add_peer(
    mut tp: *mut tmuxproc,
    mut fd: ::core::ffi::c_int,
    mut dispatchcb: Option<unsafe fn(*mut imsg, *mut ::core::ffi::c_void, &mut RoleDriver) -> ()>,
    mut arg: *mut ::core::ffi::c_void,
    driver: &mut RoleDriver,
) -> *mut tmuxpeer {
    let std_stream = StdUnixStream::from_raw_fd(fd);
    if std_stream.set_nonblocking(true).is_err() {
        fatal(b"set peer nonblocking\0".as_ptr().cast());
    }
    let stream = UnixStream::from_std(std_stream)
        .unwrap_or_else(|_| fatal(b"register peer stream\0".as_ptr().cast()));
    let connection = AcceptedConnection::new(stream);
    proc_add_peer_connection(tp, connection, dispatchcb, arg, driver)
}

pub(crate) unsafe fn proc_add_peer_connection(
    tp: *mut tmuxproc,
    connection: AcceptedConnection,
    dispatchcb: Option<unsafe fn(*mut imsg, *mut ::core::ffi::c_void, &mut RoleDriver) -> ()>,
    arg: *mut ::core::ffi::c_void,
    driver: &mut RoleDriver,
) -> *mut tmuxpeer {
    let (resource, source, lease, input, terminal, data, credentials) = {
        let mut io = driver.io_context();
        let resource = io
            .resources_mut()
            .try_register(UnregisteredResource::Accepted(connection), ModelLink::Role)
            .unwrap_or_else(|_| fatal(b"register peer root\0".as_ptr().cast()));
        let source = io
            .resources()
            .source(resource)
            .expect("new peer root has no epoch");
        let lease = io
            .resources()
            .try_lease_transport(resource)
            .unwrap_or_else(|_| fatal(b"lease peer root\0".as_ptr().cast()));
        let credentials = io.resources().credentials(resource).ok().flatten();
        (
            resource,
            source,
            lease,
            io.peer_input(),
            io.peer_terminal(),
            io.data_entry(),
            credentials,
        )
    };
    let (uid, gid) = match credentials.unwrap_or(PeerCredentials::Unavailable) {
        PeerCredentials::Known { uid, gid } => (uid, gid),
        PeerCredentials::Unavailable => (!0, !0),
    };
    let (output, output_receiver) = peer_output_channel();
    let (cancel, cancel_receiver) = watch::channel(false);
    let (writes_sender, writes_completed) = watch::channel(0);
    let (shutdown_sender, shutdown_wr) = watch::channel(false);
    let transport = PeerTransport::new(
        source,
        lease,
        output_receiver,
        input,
        terminal,
        cancel_receiver,
        writes_sender,
        shutdown_sender,
        ResourceFlowProducer::new(source, data),
    );
    driver
        .try_spawn_io_task(
            TaskMetadata::new(source, IoTaskKind::Transport),
            transport.run(),
        )
        .unwrap_or_else(|_| fatal(b"spawn peer transport\0".as_ptr().cast()));
    let mut peer = Box::new(Peer {
        parent: tp,
        uid,
        gid,
        flags: 0,
        dispatchcb,
        arg,
        resource,
        output: Some(output),
        backlog: VecDeque::new(),
        cancel,
        writes_completed,
        shutdown_wr,
        writes_accepted: 0,
        terminal: false,
    });
    let peer_ptr = (&mut *peer as *mut Peer).cast::<tmuxpeer>();
    (*tp.cast::<Process>()).peers.push(peer);
    log_debug(
        b"add peer %p (%p)\0".as_ptr() as *const ::core::ffi::c_char,
        peer_ptr,
        arg,
    );
    peer_ptr
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn proc_remove_peer(mut peer: *mut tmuxpeer) {
    if peer.is_null() {
        return;
    }
    let parent = (*peer.cast::<Peer>()).parent;
    let Some(index) = (*parent.cast::<Process>())
        .peers
        .iter()
        .position(|candidate| core::ptr::eq(&**candidate, peer.cast::<Peer>()))
    else {
        return;
    };
    log_debug(
        b"remove peer %p\0".as_ptr() as *const ::core::ffi::c_char,
        peer,
    );
    let removed = (*parent.cast::<Process>()).peers.swap_remove(index);
    removed.cancel.send_replace(true);
    (*parent.cast::<Process>())
        .retired_resources
        .push(removed.resource);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn proc_kill_peer(mut peer: *mut tmuxpeer) {
    (*peer.cast::<Peer>()).flags |= PEER_BAD;
}
pub async unsafe fn proc_flush_peer(
    mut peer: *mut tmuxpeer,
    driver: &mut RoleDriver,
) -> std::io::Result<()> {
    proc_flush_peer_inner(peer, driver, true).await
}

async unsafe fn proc_flush_peer_inner(
    mut peer: *mut tmuxpeer,
    driver: &mut RoleDriver,
    stop_on_exit: bool,
) -> std::io::Result<()> {
    loop {
        proc_pump_peer_output((*peer.cast::<Peer>()).parent);
        if (*peer.cast::<Peer>()).backlog.is_empty()
            && *(*peer.cast::<Peer>()).writes_completed.borrow()
                == (*peer.cast::<Peer>()).writes_accepted
        {
            break;
        }
        if (*peer.cast::<Peer>()).terminal {
            return Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "peer transport terminated with pending output",
            ));
        }
        if stop_on_exit && (*(*peer.cast::<Peer>()).parent.cast::<Process>()).exit != 0 {
            break;
        }
        driver.wait_for_progress().await?;
        proc_dispatch_signals((*peer.cast::<Peer>()).parent, driver)?;
        proc_dispatch_peer_events((*peer.cast::<Peer>()).parent, driver);
        driver.dispatch_legacy_turn()?;
        driver.dispatch_io_turn()?;
    }
    Ok(())
}

pub(crate) async unsafe fn proc_shutdown(
    tp: *mut tmuxproc,
    driver: &mut RoleDriver,
) -> std::io::Result<()> {
    let peers: Vec<*mut tmuxpeer> = (*tp.cast::<Process>())
        .peers
        .iter_mut()
        .map(|peer| (&mut **peer as *mut Peer).cast::<tmuxpeer>())
        .collect();
    for peer in peers {
        proc_flush_peer_inner(peer, driver, false).await?;
    }
    for peer in &mut (*tp.cast::<Process>()).peers {
        peer.output.take();
    }
    while (*tp.cast::<Process>())
        .peers
        .iter()
        .any(|peer| !*peer.shutdown_wr.borrow() && !peer.terminal)
    {
        tokio::task::yield_now().await;
        proc_dispatch_peer_events(tp, driver);
        driver.dispatch_io_turn()?;
    }
    for peer in &(*tp.cast::<Process>()).peers {
        peer.cancel.send_replace(true);
    }
    Ok(())
}

pub(crate) unsafe fn proc_free(tp: *mut tmuxproc) {
    if tp.is_null() {
        return;
    }
    let process = Box::from_raw(tp.cast::<Process>());
    for peer in &process.peers {
        peer.cancel.send_replace(true);
    }
    free(process.name.cast_mut().cast());
    drop(process);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn proc_toggle_log(mut tp: *mut tmuxproc) {
    log_toggle((*tp.cast::<Process>()).name);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn proc_fork_and_daemon(mut fd: *mut ::core::ffi::c_int) -> pid_t {
    let mut pid: pid_t = 0;
    let mut pair: [::core::ffi::c_int; 2] = [0; 2];
    if socketpair(
        AF_UNIX,
        __socket_type::SOCK_STREAM.0 as ::core::ffi::c_int,
        PF_UNSPEC,
        &raw mut pair as *mut ::core::ffi::c_int,
    ) != 0 as ::core::ffi::c_int
    {
        fatal(b"socketpair failed\0".as_ptr() as *const ::core::ffi::c_char);
    }
    pid = fork() as pid_t;
    match pid {
        -1 => {
            fatal(b"fork failed\0".as_ptr() as *const ::core::ffi::c_char);
        }
        0 => {
            close(pair[0usize]);
            *fd = pair[1usize];
            if daemon(1 as ::core::ffi::c_int, 0 as ::core::ffi::c_int) != 0 as ::core::ffi::c_int {
                fatal(b"daemon failed\0".as_ptr() as *const ::core::ffi::c_char);
            }
            return 0 as pid_t;
        }
        _ => {
            close(pair[1usize]);
            *fd = pair[0usize];
            return pid;
        }
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn proc_get_peer_uid(mut peer: *mut tmuxpeer) -> uid_t {
    return (*peer.cast::<Peer>()).uid;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn proc_get_peer_gid(mut peer: *mut tmuxpeer) -> gid_t {
    return (*peer.cast::<Peer>()).gid;
}

/// What happens to a descriptor a peer message carried, once the dispatch it
/// was offered to is over.
///
/// Both outcomes are checked on the socket itself rather than on the
/// bookkeeping: a descriptor a consumer kept has to still carry data, and one
/// nobody wanted has to make its peer see EOF. The witness counts are checked
/// against a baseline because they are per-thread and cumulative.
#[cfg(test)]
mod received_descriptor_tests {
    use std::io::{ErrorKind, Read, Write};
    use std::os::unix::net::UnixStream as StdUnixStream;
    use std::time::Duration;

    use super::*;
    use crate::ipc::imsg_buffer::ibuf_fd_avail;
    use crate::runtime::witness::live_counts;

    /// The buffer a dispatch hands to the legacy consumer, carrying the
    /// received descriptor for the length of that dispatch.
    unsafe fn dispatch_buffer(descriptor: &Descriptor<OwnedFd>) -> *mut ibuf {
        let buffer = ibuf_open(::core::mem::size_of::<imsg_hdr>());
        assert!(!buffer.is_null(), "failed to open a dispatch test buffer");
        ibuf_fd_set(buffer, descriptor.as_raw_fd());
        assert_eq!(ibuf_fd_avail(buffer), 1);
        buffer
    }

    /// Cross-check a claimed close. Only a real close makes this read return
    /// zero; the wait is bounded because a child forked by a parallel test can
    /// briefly inherit a copy.
    fn assert_peer_closed(peer: &mut StdUnixStream, still_open: &str) {
        assert_eq!(
            bounded_peer_read(peer).expect("dispatch test peer read failed"),
            0,
            "{still_open}"
        );
    }

    fn bounded_peer_read(peer: &mut StdUnixStream) -> std::io::Result<usize> {
        peer.set_nonblocking(false)
            .expect("failed to make a dispatch test peer blocking");
        peer.set_read_timeout(Some(Duration::from_secs(5)))
            .expect("failed to bound the dispatch descriptor close observation");
        peer.read(&mut [0_u8; 1])
    }

    #[test]
    fn a_descriptor_a_consumer_kept_survives_the_dispatch_that_delivered_it() {
        let (received, mut peer) = StdUnixStream::pair().expect("failed to create a socket pair");
        let baseline = live_counts().descriptors;
        let descriptor = Descriptor::owned(OwnedFd::from(received));
        let raw = descriptor.as_raw_fd();

        unsafe {
            let buffer = dispatch_buffer(&descriptor);
            // What `imsg_get_fd` does for a consumer that keeps the
            // descriptor, such as `MSG_IDENTIFY_STDIN`.
            assert_eq!(ibuf_fd_get(buffer), raw);
            settle_dispatched_descriptor(buffer, Some(descriptor));
        }

        assert_eq!(
            live_counts().descriptors,
            baseline,
            "the carrier kept counting a descriptor it no longer owns"
        );
        let mut kept = unsafe { StdUnixStream::from_raw_fd(raw) };
        kept.write_all(b"kept")
            .expect("the descriptor a consumer kept was closed instead of handed over");
        let mut received = [0; 4];
        peer.read_exact(&mut received)
            .expect("the descriptor a consumer kept carried no data");
        assert_eq!(&received, b"kept");

        drop(kept);
        assert_peer_closed(
            &mut peer,
            "only the consumer's own close may end the descriptor",
        );
    }

    #[test]
    fn a_descriptor_no_consumer_wanted_is_closed_by_its_carrier() {
        let (received, mut peer) = StdUnixStream::pair().expect("failed to create a socket pair");
        let baseline = live_counts().descriptors;
        let descriptor = Descriptor::owned(OwnedFd::from(received));

        unsafe {
            let buffer = dispatch_buffer(&descriptor);
            settle_dispatched_descriptor(buffer, Some(descriptor));
        }

        assert_eq!(
            live_counts().descriptors,
            baseline,
            "a closed descriptor is still being counted"
        );
        assert_peer_closed(
            &mut peer,
            "a descriptor no consumer wanted was never closed",
        );
    }

    /// The bounded check must not treat a still-open copy as EOF. A timeout or
    /// WouldBlock here is the leak being rejected, not a close.
    #[test]
    fn a_retained_descriptor_is_rejected_by_the_bounded_eof_check() {
        let (_held, mut peer) = StdUnixStream::pair().expect("failed to create a socket pair");
        let error = bounded_peer_read(&mut peer).expect_err("a retained descriptor produced EOF");
        assert!(
            error.kind() == ErrorKind::TimedOut || error.kind() == ErrorKind::WouldBlock,
            "bounded EOF check accepted a retained descriptor: {error:?}"
        );
    }
}
