use std::os::fd::{FromRawFd, IntoRawFd, OwnedFd};
use std::os::unix::net::UnixStream as StdUnixStream;

use tokio::net::UnixStream;

use crate::app::driver::{CoreStep, RoleDriver};
use crate::ipc::owned::{AcceptedConnection, PeerCredentials, PeerMessage, PeerMessageHeader};
use crate::ipc::transport::{PeerLink, PeerRead};
use crate::runtime::flow::ResourceEpoch;
use crate::runtime::identity::ResourceId;
use crate::runtime::io::{ModelLink, QuiesceIntent, ResourceLifecycle, UnregisteredResource};
use crate::runtime::witness::Descriptor;

use crate::app::log::{fatal, log_debug, log_open, log_toggle};
use crate::app::tmux::{getversion, socket_path};
pub use crate::platform::libc_bindings::{
    __sighandler_t, __sigset_t, __socket_type, AF_UNIX, PF_UNSPEC, SA_RESTART, SIG_DFL, SIG_SETMASK, SIGCHLD,
    SIGCONT, SIGHUP, SIGINT, SIGPIPE, SIGQUIT, SIGTERM, SIGTSTP, SIGTTIN, SIGTTOU, SIGUSR1, SIGUSR2, SIGWINCH,
    gid_t, pid_t, sigaction, sigaction_handler as C2Rust_Unnamed_9, sigset_t, size_t, uid_t, uint32_t, utsname,
};
use crate::platform::libc_bindings::{
    close, daemon, fork, free, getpid, intptr_t, libc_sigaction as sigaction, memset, setproctitle, sigemptyset,
    sigprocmask, socketpair, uname,
};
use crate::platform::xmalloc::xstrdup;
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
/// What a role installs to receive one peer's messages. The message is
/// borrowed for the length of the dispatch; `None` is the end of the peer.
pub type PeerDispatch = unsafe fn(Option<&mut PeerMessage>, *mut ::core::ffi::c_void, &mut RoleDriver) -> ();
struct Peer {
    pub parent: *mut tmuxproc,
    pub uid: uid_t,
    pub gid: gid_t,
    pub flags: ::core::ffi::c_int,
    pub dispatchcb: Option<PeerDispatch>,
    pub arg: *mut ::core::ffi::c_void,
    resource: ResourceId,
    source: ResourceEpoch,
    link: PeerLink,
    /// No more I/O and no more dispatches: the peer ended (and its owner was
    /// told with a `None` dispatch) or was cancelled by `proc_shutdown`.
    terminal: bool,
    /// Set by `proc_remove_peer`, which keeps the storage alive until
    /// `proc_retire_peers`; see there.
    removed: bool,
    /// Stamped into every frame header; read once per peer as upstream
    /// `imsg_init` does, not once per message.
    process_id: u32,
}
#[repr(C)]
pub struct tmuxproc {
    _private: [u8; 0],
}
struct Process {
    pub name: *const ::core::ffi::c_char,
    pub exit: ::core::ffi::c_int,
    pub signalcb: Option<unsafe fn(::core::ffi::c_int, &mut crate::app::driver::IoContext<'_>) -> ()>,
    pub original_signal_mask: sigset_t,
    peers: Vec<Box<Peer>>,
    removed_peers: Vec<Box<Peer>>,
    retired_resources: Vec<ResourceId>,
}
pub const PROTOCOL_VERSION: ::core::ffi::c_int = 8 as ::core::ffi::c_int;
pub const PEER_BAD: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;

/// Report the IPC peers. What a peer holds -- encoded frames it has not
/// written, the part of a read it has not decoded, a partial frame, the
/// descriptors any of them carry -- each carries its own witness, so walking
/// the peers here would count those twice. Peer sockets belong to the
/// resource table.
///
/// Only the server role owns a peer list the census can reach, so a role
/// without one leaves the family unreported rather than claiming a zero.
#[cfg(any(test, soma_internal_resource_probe))]
pub(crate) fn census(census: &mut crate::runtime::census::ResourceCensus) {
    if unsafe { crate::app::server::server_proc }.is_null() {
        return;
    }
    census.cover(crate::runtime::census::OwnerFamily::Peer);
}

pub(crate) unsafe fn proc_dispatch_peer_message(
    peer: *mut tmuxpeer,
    message: Option<&mut PeerMessage>,
    driver: &mut RoleDriver,
) -> CoreStep {
    (*peer.cast::<Peer>())
        .dispatchcb
        .expect("non-null function pointer")(message, (*peer.cast::<Peer>()).arg, driver);
    CoreStep::Complete
}

unsafe fn peer_check_version(mut peer: *mut tmuxpeer, header: PeerMessageHeader) -> ::core::ffi::c_int {
    let mut version: ::core::ffi::c_int = 0;
    version = (header.peer_id & 0xff as uint32_t) as ::core::ffi::c_int;
    if header.message_type != msgtype::MSG_VERSION.0 as ::core::ffi::c_int as uint32_t
        && version != PROTOCOL_VERSION
    {
        log_debug(b"peer %p bad version %d\0".as_ptr() as *const ::core::ffi::c_char, peer, version);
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
    if peer.is_null() || (*peer.cast::<Peer>()).flags & PEER_BAD != 0 || (*peer.cast::<Peer>()).terminal {
        return -1 as ::core::ffi::c_int;
    }
    log_debug(
        b"sending message %d to peer %p (%zu bytes)\0".as_ptr() as *const ::core::ffi::c_char,
        r#type.0,
        peer,
        len,
    );
    let payload = if len == 0 {
        &[][..]
    } else {
        ::core::slice::from_raw_parts(buf.cast::<u8>(), len)
    };
    let header = PeerMessageHeader {
        message_type: r#type.0,
        encoded_len: 0,
        peer_id: PROTOCOL_VERSION as u32,
        process_id: (*peer.cast::<Peer>()).process_id,
    };
    let Ok(message) = PeerMessage::try_copy(header, payload, None) else {
        return -1;
    };
    let (header, payload, _) = message.into_parts();
    // The caller hands over a raw descriptor, so this is where the role takes
    // ownership of it and where the census starts counting it.
    let descriptor = (fd >= 0).then(|| Descriptor::owned(OwnedFd::from_raw_fd(fd)));
    let message = PeerMessage::from_parts(header, payload, descriptor);
    if let Err(error) = (*peer.cast::<Peer>())
        .link
        .queue(message)
    {
        // Upstream `imsg_compose` fails without taking the descriptor, so the
        // caller still owns it, as it does when the copy above fails.
        let (_, _, descriptor) = error
            .into_message()
            .into_parts();
        if let Some(descriptor) = descriptor {
            let _ = descriptor
                .release_ownership()
                .into_raw_fd();
        }
        return -1;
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
    setproctitle(b"%s (%s)\0".as_ptr() as *const ::core::ffi::c_char, name, socket_path);
    if uname(&raw mut u) < 0 as ::core::ffi::c_int {
        memset(
            &raw mut u as *mut ::core::ffi::c_void,
            0 as ::core::ffi::c_int,
            ::core::mem::size_of::<utsname>(),
        );
    }
    log_debug(
        b"%s started (%ld): version %s, socket %s, protocol %d\0".as_ptr() as *const ::core::ffi::c_char,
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
        removed_peers: Vec::new(),
        retired_resources: Vec::new(),
    });
    sigprocmask(SIG_SETMASK, ::core::ptr::null::<sigset_t>(), &raw mut tp.original_signal_mask);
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
unsafe fn proc_dispatch_signals(tp: *mut tmuxproc, driver: &mut RoleDriver) -> std::io::Result<usize> {
    let signalcb = (*tp.cast::<Process>())
        .signalcb
        .expect("non-null function pointer");
    driver.dispatch_signal_turn(|io, signum| unsafe { signalcb(signum, io) })
}

unsafe fn proc_find_peer(tp: *mut tmuxproc, source: ResourceEpoch) -> Option<*mut tmuxpeer> {
    (*tp.cast::<Process>())
        .peers
        .iter_mut()
        .find(|peer| peer.source == source)
        .map(|peer| (&mut **peer as *mut Peer).cast::<tmuxpeer>())
}

/// Offer one received message to this peer's dispatcher.
///
/// The role owns the message for exactly the length of the dispatch. A
/// consumer that keeps the descriptor it carried takes the witness out of the
/// message; whatever is still in the message when this returns belonged to
/// nobody, so dropping it here is the one real close.
unsafe fn proc_dispatch_owned_message(peer: *mut tmuxpeer, mut message: PeerMessage, driver: &mut RoleDriver) {
    let header = message.header();
    log_debug(b"peer %p message %d\0".as_ptr() as *const core::ffi::c_char, peer, header.message_type);
    if peer_check_version(peer, header) != 0 {
        return;
    }
    let _ = proc_dispatch_peer_message(peer, Some(&mut message), driver);
}

/// Service the peers whose readiness queued them this turn, then close the
/// peers removed since the last one.
unsafe fn proc_dispatch_peers(tp: *mut tmuxproc, driver: &mut RoleDriver) {
    driver.dispatch_peer_turn(|driver, source| unsafe {
        // A peer removed after it was queued is no longer in the list.
        if let Some(peer) = proc_find_peer(tp, source) {
            proc_service_peer(peer, driver);
        }
    });
    proc_retire_peers(tp, driver);
}

/// One queued peer's share of a turn, in upstream `proc_event_cb` order: one
/// read and every frame it completed, then one write -- which also carries
/// what those dispatches queued -- and a bad peer whose output has drained is
/// ended.
///
/// Any dispatch may remove, kill or end this peer, so each step re-checks.
/// `peer` itself stays valid for the whole call: see `proc_retire_peers`.
unsafe fn proc_service_peer(peer: *mut tmuxpeer, driver: &mut RoleDriver) {
    let state = peer.cast::<Peer>();
    if (*state).terminal {
        return;
    }
    // Step 1: a bad peer reads nothing more.
    if (*state).flags & PEER_BAD == 0 && !proc_read_peer(peer, driver) {
        return proc_end_peer(peer, driver);
    }
    if (*state).removed || (*state).terminal {
        return;
    }
    // Step 2: one write.
    if (*state)
        .link
        .write()
        .is_err()
    {
        return proc_end_peer(peer, driver);
    }
    // Step 3: upstream ends a bad peer once its queue is empty.
    if (*state).flags & PEER_BAD != 0
        && !(*state)
            .link
            .has_pending_output()
    {
        proc_end_peer(peer, driver);
    }
}

/// Read once, then dispatch every frame the read completed while the peer
/// still takes input. Returns `false` when the peer has to end: EOF, an I/O
/// failure or a malformed frame, each of which upstream answers with a `NULL`
/// dispatch.
unsafe fn proc_read_peer(peer: *mut tmuxpeer, driver: &mut RoleDriver) -> bool {
    let state = peer.cast::<Peer>();
    match (*state)
        .link
        .read()
    {
        Ok(PeerRead::NotReady) => return true,
        Ok(PeerRead::Received) => {}
        Ok(PeerRead::Eof) | Err(_) => return false,
    }
    while !(*state).removed && !(*state).terminal && (*state).flags & PEER_BAD == 0 {
        match (*state)
            .link
            .next_message()
        {
            Ok(Some(message)) => proc_dispatch_owned_message(peer, message, driver),
            Ok(None) => break,
            Err(_) => return false,
        }
    }
    true
}

/// The peer stops for good; its owner hears about it through a `None`
/// dispatch.
unsafe fn proc_end_peer(peer: *mut tmuxpeer, driver: &mut RoleDriver) {
    (*peer.cast::<Peer>()).terminal = true;
    let _ = proc_dispatch_peer_message(peer, None, driver);
}

/// Close what `proc_remove_peer` left behind: drop each removed peer, which
/// releases its hold on the socket root, then retire the root.
///
/// This is the only place a peer's storage is freed. It runs after a turn's
/// dispatches have returned, so a dispatch that removed the very peer being
/// serviced leaves that service a valid peer to finish with.
unsafe fn proc_retire_peers(tp: *mut tmuxproc, driver: &mut RoleDriver) {
    let process = &mut *tp.cast::<Process>();
    let mut io = driver.io_context();
    for peer in process
        .removed_peers
        .drain(..)
    {
        let resource = peer.resource;
        drop(peer);
        if matches!(
            io.resources()
                .lifecycle(resource),
            Ok(ResourceLifecycle::Active)
        ) {
            let _ = io
                .resources_mut()
                .begin_quiesce(resource, QuiesceIntent::Close);
        }
        process
            .retired_resources
            .push(resource);
    }
    process
        .retired_resources
        .retain(|&resource| {
            !matches!(
                io.resources_mut()
                    .finish_quiesce(resource),
                Ok(crate::runtime::io::QuiesceOutcome::Closed)
            )
        });
}

/// One round of waiting for progress and dispatching it.
async unsafe fn proc_turn(tp: *mut tmuxproc, driver: &mut RoleDriver) -> std::io::Result<()> {
    driver
        .wait_for_progress()
        .await?;
    proc_dispatch_signals(tp, driver)?;
    proc_dispatch_peers(tp, driver);
    driver.dispatch_io_turn()?;
    Ok(())
}
pub async unsafe fn proc_loop<F>(
    mut tp: *mut tmuxproc,
    driver: &mut RoleDriver,
    mut loopcb: F,
) -> std::io::Result<()>
where
    F: FnMut(&mut RoleDriver) -> ::core::ffi::c_int,
{
    log_debug(b"%s loop enter\0".as_ptr() as *const ::core::ffi::c_char, (*tp.cast::<Process>()).name);
    loop {
        if (*tp.cast::<Process>()).exit != 0 {
            break;
        }
        proc_turn(tp, driver).await?;
        if (*tp.cast::<Process>()).exit != 0 || loopcb(driver) != 0 {
            break;
        }
    }
    log_debug(b"%s loop exit\0".as_ptr() as *const ::core::ffi::c_char, (*tp.cast::<Process>()).name);
    Ok(())
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn proc_exit(mut tp: *mut tmuxproc) {
    (*tp.cast::<Process>()).exit = 1 as ::core::ffi::c_int;
}
pub(crate) const PROC_SIGNAL_DEFAULTS_BEFORE_BACKEND: &[::core::ffi::c_int] = &[SIGPIPE, SIGTSTP];
pub(crate) const PROC_SIGNAL_DEFAULTS_AFTER_BACKEND: &[::core::ffi::c_int] =
    &[SIGINT, SIGQUIT, SIGHUP, SIGCHLD, SIGCONT, SIGTERM, SIGUSR1, SIGUSR2, SIGWINCH];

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
    mut signalcb: Option<unsafe fn(::core::ffi::c_int, &mut crate::app::driver::IoContext<'_>) -> ()>,
) {
    let mut sa: sigaction = sigaction {
        __sigaction_handler: C2Rust_Unnamed_9 {
            sa_handler: None,
        },
        sa_mask: __sigset_t {
            __val: [0; 16],
        },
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
    sa.__sigaction_handler
        .sa_handler = ::core::mem::transmute::<intptr_t, __sighandler_t>(1 as ::core::ffi::c_int as intptr_t);
    sigaction(SIGPIPE, &raw mut sa, ::core::ptr::null_mut::<sigaction>());
    sigaction(SIGTSTP, &raw mut sa, ::core::ptr::null_mut::<sigaction>());
    sigaction(SIGTTIN, &raw mut sa, ::core::ptr::null_mut::<sigaction>());
    sigaction(SIGTTOU, &raw mut sa, ::core::ptr::null_mut::<sigaction>());
    sigaction(SIGQUIT, &raw mut sa, ::core::ptr::null_mut::<sigaction>());
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn proc_clear_signals(_tp: *mut tmuxproc, mut defaults: ::core::ffi::c_int) {
    let mut sa: sigaction = sigaction {
        __sigaction_handler: C2Rust_Unnamed_9 {
            sa_handler: None,
        },
        sa_mask: __sigset_t {
            __val: [0; 16],
        },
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
    sa.__sigaction_handler
        .sa_handler = SIG_DFL;
    reset_signal_dispositions(PROC_SIGNAL_DEFAULTS_BEFORE_BACKEND, &sa);
    if defaults != 0 {
        reset_signal_dispositions(PROC_SIGNAL_DEFAULTS_AFTER_BACKEND, &sa);
    }
}
pub unsafe fn proc_add_peer(
    mut tp: *mut tmuxproc,
    mut fd: ::core::ffi::c_int,
    mut dispatchcb: Option<PeerDispatch>,
    mut arg: *mut ::core::ffi::c_void,
    driver: &mut RoleDriver,
) -> *mut tmuxpeer {
    let std_stream = StdUnixStream::from_raw_fd(fd);
    if std_stream
        .set_nonblocking(true)
        .is_err()
    {
        fatal(
            b"set peer nonblocking\0"
                .as_ptr()
                .cast(),
        );
    }
    let stream = UnixStream::from_std(std_stream).unwrap_or_else(|_| {
        fatal(
            b"register peer stream\0"
                .as_ptr()
                .cast(),
        )
    });
    let connection = AcceptedConnection::new(stream);
    proc_add_peer_connection(tp, connection, dispatchcb, arg, driver)
}

pub(crate) unsafe fn proc_add_peer_connection(
    tp: *mut tmuxproc,
    connection: AcceptedConnection,
    dispatchcb: Option<PeerDispatch>,
    arg: *mut ::core::ffi::c_void,
    driver: &mut RoleDriver,
) -> *mut tmuxpeer {
    let (resource, source, link, credentials) = {
        let mut io = driver.io_context();
        let resource = io
            .resources_mut()
            .try_register(UnregisteredResource::Accepted(connection), ModelLink::Role)
            .unwrap_or_else(|_| {
                fatal(
                    b"register peer root\0"
                        .as_ptr()
                        .cast(),
                )
            });
        let source = io
            .resources()
            .source(resource)
            .expect("new peer root has no epoch");
        let stream = io
            .resources()
            .try_borrow_stream(resource)
            .unwrap_or_else(|_| {
                fatal(
                    b"borrow peer root\0"
                        .as_ptr()
                        .cast(),
                )
            });
        let credentials = io
            .resources()
            .credentials(resource)
            .ok()
            .flatten();
        (resource, source, PeerLink::new(source, stream, io.peer_ready()), credentials)
    };
    let (uid, gid) = match credentials.unwrap_or(PeerCredentials::Unavailable) {
        PeerCredentials::Known {
            uid,
            gid,
        } => (uid, gid),
        PeerCredentials::Unavailable => (!0, !0),
    };
    let mut peer = Box::new(Peer {
        parent: tp,
        uid,
        gid,
        flags: 0,
        dispatchcb,
        arg,
        resource,
        source,
        link,
        terminal: false,
        removed: false,
        process_id: getpid() as u32,
    });
    let peer_ptr = (&mut *peer as *mut Peer).cast::<tmuxpeer>();
    (*tp.cast::<Process>())
        .peers
        .push(peer);
    log_debug(b"add peer %p (%p)\0".as_ptr() as *const ::core::ffi::c_char, peer_ptr, arg);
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
    log_debug(b"remove peer %p\0".as_ptr() as *const ::core::ffi::c_char, peer);
    let mut removed = (*parent.cast::<Process>())
        .peers
        .swap_remove(index);
    removed.removed = true;
    // Upstream closes the socket right here. The root can only retire from a
    // turn, so ask for one: the queued service finds the peer gone and the
    // turn's retire step closes it.
    removed
        .link
        .request_service();
    (*parent.cast::<Process>())
        .removed_peers
        .push(removed);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn proc_kill_peer(mut peer: *mut tmuxpeer) {
    (*peer.cast::<Peer>()).flags |= PEER_BAD;
    // A bad peer ends from its own service once its output has drained, and
    // one with nothing queued may otherwise never be serviced again.
    (*peer.cast::<Peer>())
        .link
        .request_service();
}
pub async unsafe fn proc_flush_peer(mut peer: *mut tmuxpeer, driver: &mut RoleDriver) -> std::io::Result<()> {
    let parent = (*peer.cast::<Peer>()).parent;
    while (*peer.cast::<Peer>())
        .link
        .has_pending_output()
    {
        if (*peer.cast::<Peer>()).terminal {
            return Err(peer_ended_with_output());
        }
        if (*parent.cast::<Process>()).exit != 0 {
            break;
        }
        proc_turn(parent, driver).await?;
    }
    Ok(())
}

fn peer_ended_with_output() -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::BrokenPipe, "peer ended with pending output")
}

/// Flush every peer, then half-close each one and stop servicing it without
/// the `None` dispatch that reports an ended peer.
pub(crate) async unsafe fn proc_shutdown(tp: *mut tmuxproc, driver: &mut RoleDriver) -> std::io::Result<()> {
    // Step 1: wait for every queued frame to be written. A turn's dispatches
    // may remove peers, so the list is searched again after each turn rather
    // than walked through pointers that a retire step may have freed.
    loop {
        let unflushed_ended = (*tp.cast::<Process>())
            .peers
            .iter()
            .find(|peer| {
                peer.link
                    .has_pending_output()
            })
            .map(|peer| peer.terminal);
        match unflushed_ended {
            None => break,
            Some(true) => return Err(peer_ended_with_output()),
            Some(false) => proc_turn(tp, driver).await?,
        }
    }

    // Step 2: half-close. A dispatch below may remove other peers, which keeps
    // their storage until the next retire step, so these pointers stay valid.
    let peers: Vec<*mut Peer> = (*tp.cast::<Process>())
        .peers
        .iter_mut()
        .map(|peer| &mut **peer as *mut Peer)
        .collect();
    for peer in peers {
        if (*peer).removed || (*peer).terminal {
            continue;
        }
        let half_closed = (*peer)
            .link
            .shutdown_write();
        (*peer).terminal = true;
        if half_closed.is_err() {
            let _ = proc_dispatch_peer_message(peer.cast(), None, driver);
        }
    }
    Ok(())
}

pub(crate) unsafe fn proc_free(tp: *mut tmuxproc) {
    if tp.is_null() {
        return;
    }
    let process = Box::from_raw(tp.cast::<Process>());
    free(
        process
            .name
            .cast_mut()
            .cast(),
    );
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
    use crate::runtime::witness::live_counts;

    /// A received message as a dispatch gets it: the role owns both the frame
    /// and the descriptor that arrived with it.
    fn dispatched_message(descriptor: Descriptor<OwnedFd>) -> PeerMessage {
        PeerMessage::from_parts(
            PeerMessageHeader {
                message_type: msgtype::MSG_IDENTIFY_STDIN.0,
                encoded_len: crate::ipc::codec::WIRE_HEADER_LEN as u32,
                peer_id: PROTOCOL_VERSION as u32,
                process_id: 0,
            },
            Vec::new(),
            Some(descriptor),
        )
    }

    /// Cross-check a claimed close. Only a real close makes this read return
    /// zero; the wait is bounded because a child forked by a parallel test can
    /// briefly inherit a copy.
    fn assert_peer_closed(peer: &mut StdUnixStream, still_open: &str) {
        assert_eq!(bounded_peer_read(peer).expect("dispatch test peer read failed"), 0, "{still_open}");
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
        let mut message = dispatched_message(Descriptor::owned(OwnedFd::from(received)));

        // What a consumer that keeps the descriptor does, such as
        // `MSG_IDENTIFY_STDIN` parking it in the client.
        let kept = message
            .take_descriptor()
            .expect("the dispatched message carried no descriptor");
        drop(message);

        assert_eq!(
            live_counts().descriptors,
            baseline + 1,
            "a descriptor its new owner still holds stopped being counted"
        );
        let mut kept = StdUnixStream::from(kept.release_ownership());
        kept.write_all(b"kept")
            .expect("the descriptor a consumer kept was closed instead of handed over");
        let mut received = [0; 4];
        peer.read_exact(&mut received)
            .expect("the descriptor a consumer kept carried no data");
        assert_eq!(&received, b"kept");

        drop(kept);
        assert_peer_closed(&mut peer, "only the consumer's own close may end the descriptor");
    }

    #[test]
    fn a_descriptor_no_consumer_wanted_is_closed_by_its_carrier() {
        let (received, mut peer) = StdUnixStream::pair().expect("failed to create a socket pair");
        let baseline = live_counts().descriptors;

        // Nobody took it out of the message, so the drop is the real close.
        drop(dispatched_message(Descriptor::owned(OwnedFd::from(received))));

        assert_eq!(live_counts().descriptors, baseline, "a closed descriptor is still being counted");
        assert_peer_closed(&mut peer, "a descriptor no consumer wanted was never closed");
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

/// Fused peers serviced by a real role driver: dispatch order, the end of a
/// peer, a dispatch that removes its own peer, a killed peer and shutdown. The
/// driver installs role signal handlers, so this runs in an isolated child.
#[cfg(test)]
mod fused_peer_tests {
    use std::io::{self, Read, Write};
    use std::os::unix::net::UnixStream as StdUnixStream;
    use std::path::Path;
    use std::process::Command;
    use std::time::Duration;

    use tokio::time::timeout;

    use super::*;
    use crate::app::driver::run_role;
    use crate::ipc::codec::WIRE_HEADER_LEN;
    use crate::runtime::witness::live_counts;

    const CHILD_ENV: &str = "SOMA_FUSED_PEER_CHILD";
    const CHILD_TEST: &str = "process::proc::fused_peer_tests::fused_peer_child";

    fn run_isolated_child(environment: &str, test: &str) {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let executable = std::env::current_exe().expect("missing unit-test executable");
        let status = Command::new("/usr/bin/timeout")
            .args([
                "--signal=TERM",
                "--kill-after=2s",
                "10s",
                "/usr/bin/bwrap",
                "--unshare-all",
                "--die-with-parent",
                "--new-session",
                "--ro-bind",
                "/",
                "/",
                "--tmpfs",
                "/tmp",
                "--proc",
                "/proc",
                "--dev",
                "/dev",
                "--clearenv",
                "--setenv",
                "PATH",
                "/bin:/usr/bin",
                "--setenv",
                environment,
                "1",
                "--chdir",
            ])
            .arg(root)
            .arg(executable)
            .args(["--exact", test, "--nocapture", "--test-threads=1"])
            .status()
            .expect("failed to launch isolated fused peer child");
        assert!(status.success(), "isolated fused peer child failed: {status}");
    }

    /// What a test dispatcher saw, in order: message types, and `None` for
    /// the end of the peer.
    struct Recorder {
        seen: Vec<Option<u32>>,
        /// The dispatcher removes `peer` when a message of this type arrives.
        remove_on: Option<u32>,
        peer: *mut tmuxpeer,
    }

    unsafe fn record(
        message: Option<&mut PeerMessage>,
        arg: *mut ::core::ffi::c_void,
        _driver: &mut RoleDriver,
    ) {
        let recorder = arg.cast::<Recorder>();
        let message_type = message.map(|message| {
            message
                .header()
                .message_type
        });
        (*recorder)
            .seen
            .push(message_type);
        if message_type.is_some() && message_type == (*recorder).remove_on {
            proc_remove_peer((*recorder).peer);
        }
    }

    /// Every role installs a signal callback; these turns deliver no signals.
    unsafe fn ignore_signal(_: ::core::ffi::c_int, _: &mut crate::app::driver::IoContext<'_>) {}

    fn wire(message_type: u32, process_id: u32, payload: &[u8]) -> Vec<u8> {
        let length = (WIRE_HEADER_LEN + payload.len()) as u32;
        [message_type, length, PROTOCOL_VERSION as u32, process_id]
            .iter()
            .flat_map(|word| word.to_ne_bytes())
            .chain(
                payload
                    .iter()
                    .copied(),
            )
            .collect()
    }

    fn sent(message_type: u32, payload: &[u8]) -> Vec<u8> {
        wire(message_type, unsafe { getpid() } as u32, payload)
    }

    /// A peer over one end of a new socket pair, dispatching into a new
    /// recorder, and the other end of the pair.
    unsafe fn add_peer(
        tp: *mut tmuxproc,
        driver: &mut RoleDriver,
    ) -> (*mut tmuxpeer, *mut Recorder, StdUnixStream) {
        let (stream, other) = StdUnixStream::pair().expect("failed to create a socket pair");
        stream
            .set_nonblocking(true)
            .expect("failed to make the peer stream nonblocking");
        let stream = UnixStream::from_std(stream).expect("failed to register the peer stream");
        let recorder = Box::into_raw(Box::new(Recorder {
            seen: Vec::new(),
            remove_on: None,
            peer: ::core::ptr::null_mut(),
        }));
        let leases = live_counts().leases;
        let peer =
            proc_add_peer_connection(tp, AcceptedConnection::new(stream), Some(record), recorder.cast(), driver);
        (*recorder).peer = peer;
        assert_eq!(
            driver
                .io_context()
                .resources()
                .tracked_task_count(),
            0
        );
        assert_eq!(live_counts().leases, leases, "a fused peer holds a lease");
        other
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("failed to bound reads of the other end");
        (peer, recorder, other)
    }

    /// Run role turns until `done`, failing if the role stops making progress.
    async unsafe fn turn_until(
        tp: *mut tmuxproc,
        driver: &mut RoleDriver,
        mut done: impl FnMut(&mut RoleDriver) -> bool,
    ) -> io::Result<()> {
        for _ in 0..32 {
            if done(driver) {
                return Ok(());
            }
            timeout(Duration::from_secs(2), proc_turn(tp, driver))
                .await
                .expect("the role made no progress")?;
        }
        panic!("the peer did not get there within bounded turns");
    }

    fn closed(driver: &mut RoleDriver, resource: ResourceId) -> bool {
        matches!(
            driver
                .io_context()
                .resources()
                .lifecycle(resource),
            Ok(ResourceLifecycle::Closed)
        )
    }

    /// Remove `peer` as its owner does outside a dispatch. The removal asks
    /// for a turn of its own, and that turn closes the socket root.
    async unsafe fn remove(
        tp: *mut tmuxproc,
        driver: &mut RoleDriver,
        peer: *mut tmuxpeer,
        recorder: *mut Recorder,
    ) -> io::Result<()> {
        let resource = (*peer.cast::<Peer>()).resource;
        proc_remove_peer(peer);
        drop(Box::from_raw(recorder));
        turn_until(tp, driver, |driver| closed(driver, resource)).await
    }

    async unsafe fn data_is_dispatched_before_the_end_of_the_peer(
        tp: *mut tmuxproc,
        driver: &mut RoleDriver,
    ) -> io::Result<()> {
        let (peer, recorder, mut other) = add_peer(tp, driver);
        other.write_all(&[wire(1, 0, b"first"), wire(2, 0, b"")].concat())?;
        drop(other);

        turn_until(tp, driver, |_| unsafe {
            (*recorder)
                .seen
                .last()
                == Some(&None)
        })
        .await?;
        assert_eq!((*recorder).seen, [Some(1), Some(2), None]);
        assert_eq!(proc_send(peer, msgtype(63), -1, ::core::ptr::null(), 0), -1, "an ended peer took output");
        remove(tp, driver, peer, recorder).await
    }

    /// The dispatch removes the peer it is being called for, in the middle of
    /// a read that holds two more frames. Neither is dispatched, no end is
    /// reported, and the turn that ran the dispatch closes the socket.
    async unsafe fn a_dispatch_that_removes_its_own_peer_stops_its_read(
        tp: *mut tmuxproc,
        driver: &mut RoleDriver,
    ) -> io::Result<()> {
        let (peer, recorder, mut other) = add_peer(tp, driver);
        (*recorder).remove_on = Some(1);
        let resource = (*peer.cast::<Peer>()).resource;
        other.write_all(&[wire(1, 0, b""), wire(2, 0, b""), wire(3, 0, b"")].concat())?;

        turn_until(tp, driver, |_| unsafe {
            !(*recorder)
                .seen
                .is_empty()
        })
        .await?;
        assert_eq!((*recorder).seen, [Some(1)]);
        assert!(closed(driver, resource));
        assert_eq!(other.read(&mut [0; 1])?, 0, "the removed peer's socket stayed open");
        drop(Box::from_raw(recorder));
        Ok(())
    }

    /// Upstream stops reading a bad peer and ends it once its queue drains.
    async unsafe fn a_killed_peer_ends_once_its_output_drains(
        tp: *mut tmuxproc,
        driver: &mut RoleDriver,
    ) -> io::Result<()> {
        let (peer, recorder, mut other) = add_peer(tp, driver);
        assert_eq!(
            proc_send(
                peer,
                msgtype(64),
                -1,
                b"bye"
                    .as_ptr()
                    .cast(),
                3
            ),
            0
        );
        proc_kill_peer(peer);
        assert_eq!(
            proc_send(
                peer,
                msgtype(64),
                -1,
                b"late"
                    .as_ptr()
                    .cast(),
                4
            ),
            -1,
            "a bad peer took output"
        );
        other.write_all(&wire(2, 0, b"ignored"))?;

        turn_until(tp, driver, |_| unsafe {
            !(*recorder)
                .seen
                .is_empty()
        })
        .await?;
        assert_eq!((*recorder).seen, [None]);
        let mut received = vec![0; WIRE_HEADER_LEN + 3];
        other.read_exact(&mut received)?;
        assert_eq!(received, sent(64, b"bye"));
        remove(tp, driver, peer, recorder).await
    }

    /// Shutdown writes everything queued, then half-closes: the other side
    /// reads every frame and then the end of the stream. The peer is cancelled,
    /// not ended, so its owner is never told, and nothing it sends is read.
    async unsafe fn shutdown_flushes_half_closes_and_reports_no_end(
        tp: *mut tmuxproc,
        driver: &mut RoleDriver,
    ) -> io::Result<()> {
        let (peer, recorder, mut other) = add_peer(tp, driver);
        for payload in [&b"one"[..], b"two"] {
            assert_eq!(
                proc_send(
                    peer,
                    msgtype(65),
                    -1,
                    payload
                        .as_ptr()
                        .cast(),
                    payload.len()
                ),
                0
            );
        }
        timeout(Duration::from_secs(5), proc_shutdown(tp, driver))
            .await
            .expect("shutdown did not finish")?;

        let mut received = Vec::new();
        other.read_to_end(&mut received)?;
        assert_eq!(received, [sent(65, b"one"), sent(65, b"two")].concat());

        other.write_all(&wire(2, 0, b"after shutdown"))?;
        for _ in 0..4 {
            match timeout(Duration::from_millis(50), proc_turn(tp, driver)).await {
                Ok(turn) => turn?,
                Err(_) => break,
            }
        }
        assert!(
            (*recorder)
                .seen
                .is_empty(),
            "a cancelled peer was dispatched to"
        );
        remove(tp, driver, peer, recorder).await
    }

    #[test]
    fn fused_peers_dispatch_end_and_shut_down_in_a_fresh_sandbox() {
        run_isolated_child(CHILD_ENV, CHILD_TEST);
    }

    #[test]
    fn fused_peer_child() -> io::Result<()> {
        if std::env::var_os(CHILD_ENV).is_none() {
            return Ok(());
        }

        run_role(|| async {
            let mut driver = RoleDriver::start()?;
            let baseline = live_counts();
            unsafe {
                let tp = proc_prepare(
                    b"fused-peer-test\0"
                        .as_ptr()
                        .cast(),
                );
                (*tp.cast::<Process>()).signalcb = Some(ignore_signal);
                data_is_dispatched_before_the_end_of_the_peer(tp, &mut driver).await?;
                a_dispatch_that_removes_its_own_peer_stops_its_read(tp, &mut driver).await?;
                a_killed_peer_ends_once_its_output_drains(tp, &mut driver).await?;
                shutdown_flushes_half_closes_and_reports_no_end(tp, &mut driver).await?;
                proc_free(tp);
            }
            let counts = live_counts();
            assert_eq!(
                [counts.roots, counts.leases, counts.descriptors, counts.registrations],
                [baseline.roots, baseline.leases, baseline.descriptors, baseline.registrations],
                "a fused peer kept a root, lease, descriptor or registration"
            );
            driver
                .shutdown()
                .await
        })?
    }
}
