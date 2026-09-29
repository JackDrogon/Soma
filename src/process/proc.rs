use std::os::fd::{FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream as StdUnixStream;
use std::ptr;

use bstr::BString;
use tokio::net::UnixStream;

use crate::app::driver::RoleDriver;
use crate::app::log::LogBytes;
use crate::ipc::owned::{AcceptedConnection, PeerCredentials, PeerMessage, PeerMessageHeader};
use crate::ipc::transport::{PeerLink, PeerRead};
use crate::mux::model::ClientKey;
use crate::runtime::flow::ResourceEpoch;
use crate::runtime::identity::ResourceId;
use crate::runtime::io::{ModelLink, QuiesceIntent, ResourceLifecycle, UnregisteredResource};
use crate::runtime::witness::Descriptor;

use crate::app::log::{log_open, log_toggle};
use crate::app::tmux::{c_bytes, getversion};
use crate::platform::bytes::build_c_string_or_fatal;
pub use crate::platform::libc_bindings::{
    __sighandler_t, __socket_type, AF_UNIX, PF_UNSPEC, SA_RESTART, SIG_DFL, SIG_SETMASK, SIGCHLD, SIGCONT,
    SIGHUP, SIGINT, SIGPIPE, SIGQUIT, SIGTERM, SIGTSTP, SIGTTIN, SIGTTOU, SIGUSR1, SIGUSR2, SIGWINCH, sigaction,
    sigset_t, utsname,
};
use crate::platform::libc_bindings::{
    close, daemon, fork, libc_sigaction as sigaction, setproctitle, sigemptyset, sigprocmask, socketpair, uname,
};
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct MessageType(pub u32);
impl MessageType {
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
/// Process-local identity for a peer owned by a [`Process`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PeerId(ResourceEpoch);

/// A role-owned message target. `None` reports the permanent end of the peer.
pub(crate) enum PeerDispatch {
    Client,
    ServerClient(crate::app::core::CoreHandle, ClientKey),
    #[cfg(test)]
    Test(Box<dyn FnMut(Option<&mut PeerMessage>, &mut RoleDriver)>),
}

impl PeerDispatch {
    unsafe fn call(&mut self, message: Option<&mut PeerMessage>, driver: &mut RoleDriver) {
        match self {
            Self::Client => crate::app::client::client_dispatch(message, driver),
            Self::ServerClient(core, client) => {
                // End the registry borrow before reentrant client dispatch.
                let client_pointer = core
                    .with_registry(|registry| {
                        registry
                            .client_mut(*client)
                            .map(|client| client as *mut crate::app::server_client::Client)
                    })
                    .expect("live peer client is no longer registered");
                crate::app::server_client::server_client_dispatch(client_pointer, message, driver)
            }
            #[cfg(test)]
            Self::Test(dispatch) => dispatch(message, driver),
        }
    }
}

pub struct Peer {
    credentials: PeerCredentials,
    bad: bool,
    dispatch: Option<PeerDispatch>,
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

pub(crate) type SignalCallback = unsafe fn(i32, &mut crate::app::driver::IoContext<'_>);

pub struct Process {
    name: BString,
    exit_requested: bool,
    signal_callback: Option<SignalCallback>,
    original_signal_mask: sigset_t,
    peers: Vec<Box<Peer>>,
    removed_peers: Vec<Box<Peer>>,
    retired_resources: Vec<ResourceId>,
}

// The frozen identify-lifecycle harness (tests/e2e/check-identify-lifecycle.py) parses this exact form.
pub const PROTOCOL_VERSION: i32 = 8 as i32;

impl Peer {
    pub(crate) fn send(
        &mut self,
        message_type: MessageType,
        payload: &[u8],
        descriptor: Option<OwnedFd>,
    ) -> Result<(), Option<OwnedFd>> {
        if self.bad || self.terminal {
            return Err(descriptor);
        }
        crate::log_debug!("sending message {} to peer {:p} ({} bytes)", message_type.0, self, payload.len());
        let header = PeerMessageHeader {
            message_type: message_type.0,
            encoded_len: 0,
            peer_id: PROTOCOL_VERSION as u32,
            process_id: self.process_id,
        };
        let descriptor = descriptor.map(Descriptor::owned);
        let message = PeerMessage::try_copy(header, payload, descriptor).map_err(|error| {
            error
                .into_descriptor()
                .map(Descriptor::release_ownership)
        })?;
        self.link
            .queue(message)
            .map_err(|error| {
                error
                    .into_message()
                    .into_parts()
                    .2
                    .map(Descriptor::release_ownership)
            })
    }

    fn credential_ids(&self) -> (u32, u32) {
        match self.credentials {
            PeerCredentials::Known {
                uid,
                gid,
            } => (uid, gid),
            PeerCredentials::Unavailable => (u32::MAX, u32::MAX),
        }
    }
}

impl Process {
    pub(crate) fn peer(&self, id: PeerId) -> Option<&Peer> {
        self.peers
            .iter()
            .find(|peer| peer.source == id.0)
            .map(Box::as_ref)
    }

    pub(crate) fn peer_mut(&mut self, id: PeerId) -> Option<&mut Peer> {
        self.peers
            .iter_mut()
            .find(|peer| peer.source == id.0)
            .map(Box::as_mut)
    }
}

/// Report the IPC peers. What a peer holds -- encoded frames it has not
/// written, the part of a read it has not decoded, a partial frame, the
/// descriptors any of them carry -- each carries its own witness, so walking
/// the peers here would count those twice. Peer sockets belong to the
/// resource table.
///
/// Only the server role owns a peer list the census can reach, so a role
/// without one leaves the family unreported rather than claiming a zero.
pub(crate) fn census(census: &mut crate::runtime::census::ResourceCensus) {
    // SAFETY: the role thread is the sole reader and writer of the server
    // process pointer while a census runs between turns.
    if crate::app::server::server_proc().is_null() {
        return;
    }
    census.cover(crate::runtime::census::OwnerFamily::Peer);
}

unsafe fn proc_dispatch_peer_message(
    peer: *mut Peer,
    message: Option<&mut PeerMessage>,
    driver: &mut RoleDriver,
) {
    // Move the handler out so self-removal cannot alias the peer.
    let mut dispatch = (*peer)
        .dispatch
        .take()
        .expect("peer dispatch is already active");
    dispatch.call(message, driver);
    (*peer).dispatch = Some(dispatch);
}

fn peer_check_version(peer: &mut Peer, header: PeerMessageHeader) -> bool {
    let version = (header.peer_id & 0xff) as i32;
    if header.message_type != MessageType::MSG_VERSION.0 as i32 as u32 && version != PROTOCOL_VERSION {
        crate::log_debug!("peer {:p} bad version {version}", peer);
        let _ = peer.send(MessageType::MSG_VERSION, &[], None);
        peer.bad = true;
        return false;
    }
    true
}

pub unsafe fn proc_start(name: &[u8], original_mask: sigset_t, signal_callback: SignalCallback) -> Box<Process> {
    let mut system: utsname = std::mem::zeroed();
    let socket_path = crate::app::core::current_core()
        .state()
        .socket_path();
    let socket_path = build_c_string_or_fatal(|value| value.bytes(&socket_path));
    let process_name = build_c_string_or_fatal(|value| value.bytes(name));
    log_open(name);
    setproctitle(c"%s (%s)".as_ptr(), process_name.as_ptr(), socket_path.as_ptr());
    if uname(&raw mut system) < 0 {
        system = std::mem::zeroed();
    }
    crate::log_debug!(
        "{} started ({}): version {}, socket {}, protocol {}",
        LogBytes(name),
        std::process::id(),
        LogBytes(c_bytes!(getversion())),
        LogBytes(socket_path.as_bytes()),
        PROTOCOL_VERSION
    );
    let system_name = c_bytes!((&raw const system.sysname).cast());
    let system_release = c_bytes!((&raw const system.release).cast());
    let system_version = c_bytes!((&raw const system.version).cast());
    crate::log_debug!("on {} {} {}", LogBytes(system_name), LogBytes(system_release), LogBytes(system_version));
    crate::log_debug!("using Rust terminfo");
    let mut process = proc_prepare(name);
    proc_set_original_signal_mask(&mut process, original_mask);
    proc_set_signals(&mut process, signal_callback);
    process
}

unsafe fn proc_prepare(name: &[u8]) -> Box<Process> {
    let mut process = Box::new(Process {
        name: BString::from(name),
        exit_requested: false,
        signal_callback: None,
        original_signal_mask: std::mem::zeroed(),
        peers: Vec::new(),
        removed_peers: Vec::new(),
        retired_resources: Vec::new(),
    });
    sigprocmask(SIG_SETMASK, ptr::null(), &raw mut process.original_signal_mask);
    process
}

pub(crate) fn proc_set_original_signal_mask(process: &mut Process, mask: sigset_t) {
    process.original_signal_mask = mask;
}

pub(crate) unsafe fn proc_original_signal_mask(process: *mut Process) -> sigset_t {
    (*process).original_signal_mask
}

fn proc_dispatch_signals(signal_callback: SignalCallback, driver: &mut RoleDriver) -> std::io::Result<usize> {
    // SAFETY: proc_set_signals installed this callback for the current
    // role, and dispatch supplies its live role-local I/O context.
    driver.dispatch_signal_turn(|io, signum| unsafe { signal_callback(signum, io) })
}

/// Offer one received message to this peer's dispatcher.
///
/// The role owns the message for exactly the length of the dispatch. A
/// consumer that keeps the descriptor it carried takes the witness out of the
/// message; whatever is still in the message when this returns belonged to
/// nobody, so dropping it here is the one real close.
unsafe fn proc_dispatch_owned_message(peer: *mut Peer, mut message: PeerMessage, driver: &mut RoleDriver) {
    let header = message.header();
    crate::log_debug!("peer {peer:p} message {}", header.message_type);
    if !peer_check_version(&mut *peer, header) {
        return;
    }
    proc_dispatch_peer_message(peer, Some(&mut message), driver);
}

/// Service the peers whose readiness queued them this turn, then close the
/// peers removed since the last one.
unsafe fn proc_dispatch_peers(tp: *mut Process, driver: &mut RoleDriver) {
    // SAFETY: `tp` remains alive for the role turn. A callback may remove a
    // peer, so lookup is repeated by epoch instead of retaining a reference.
    driver.dispatch_peer_turn(|driver, source| unsafe {
        // A peer removed after it was queued is no longer in the list.
        if let Some(peer) = (*tp).peer_mut(PeerId(source)) {
            proc_service_peer(peer, driver);
        }
    });
    proc_retire_peers(&mut *tp, driver);
}

/// One queued peer's share of a turn, in upstream `proc_event_cb` order: one
/// read and every frame it completed, then one write -- which also carries
/// what those dispatches queued -- and a bad peer whose output has drained is
/// ended.
///
/// Any dispatch may remove, kill or end this peer, so each step re-checks.
/// `peer` itself stays valid for the whole call: see `proc_retire_peers`.
unsafe fn proc_service_peer(peer: *mut Peer, driver: &mut RoleDriver) {
    if (*peer).terminal {
        return;
    }
    // Step 1: a bad peer reads nothing more.
    if !(*peer).bad && !proc_read_peer(peer, driver) {
        return proc_end_peer(peer, driver);
    }
    if (*peer).removed || (*peer).terminal {
        return;
    }
    // Step 2: one write.
    if (*peer)
        .link
        .write()
        .is_err()
    {
        return proc_end_peer(peer, driver);
    }
    // Step 3: upstream ends a bad peer once its queue is empty.
    if (*peer).bad
        && !(*peer)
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
unsafe fn proc_read_peer(peer: *mut Peer, driver: &mut RoleDriver) -> bool {
    match (*peer)
        .link
        .read()
    {
        Ok(PeerRead::NotReady) => return true,
        Ok(PeerRead::Received) => {}
        Ok(PeerRead::Eof) | Err(_) => return false,
    }
    while !(*peer).removed && !(*peer).terminal && !(*peer).bad {
        match (*peer)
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
unsafe fn proc_end_peer(peer: *mut Peer, driver: &mut RoleDriver) {
    (*peer).terminal = true;
    proc_dispatch_peer_message(peer, None, driver);
}

/// Close what `proc_remove_peer` left behind: drop each removed peer, which
/// releases its hold on the socket root, then retire the root.
///
/// This is the only place a peer's storage is freed. It runs after a turn's
/// dispatches have returned, so a dispatch that removed the very peer being
/// serviced leaves that service a valid peer to finish with.
fn proc_retire_peers(process: &mut Process, driver: &mut RoleDriver) {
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
async unsafe fn proc_turn(tp: *mut Process, driver: &mut RoleDriver) -> std::io::Result<()> {
    driver
        .wait_for_progress()
        .await?;
    let signal_callback = (*tp)
        .signal_callback
        .expect("non-null function pointer");
    proc_dispatch_signals(signal_callback, driver)?;
    proc_dispatch_peers(tp, driver);
    driver.dispatch_io_turn()?;
    Ok(())
}
pub async unsafe fn proc_loop<F>(
    mut tp: *mut Process,
    driver: &mut RoleDriver,
    mut loopcb: F,
) -> std::io::Result<()>
where
    F: FnMut(&mut RoleDriver) -> i32,
{
    crate::log_debug!("{} loop enter", LogBytes(&(*tp).name));
    loop {
        if (*tp).exit_requested {
            break;
        }
        proc_turn(tp, driver).await?;
        if (*tp).exit_requested || loopcb(driver) != 0 {
            break;
        }
    }
    crate::log_debug!("{} loop exit", LogBytes(&(*tp).name));
    Ok(())
}

pub unsafe fn proc_exit(process: *mut Process) {
    (*process).exit_requested = true;
}
pub(crate) const PROC_SIGNAL_DEFAULTS_BEFORE_BACKEND: &[i32] = &[SIGPIPE, SIGTSTP];
pub(crate) const PROC_SIGNAL_DEFAULTS_AFTER_BACKEND: &[i32] =
    &[SIGINT, SIGQUIT, SIGHUP, SIGCHLD, SIGCONT, SIGTERM, SIGUSR1, SIGUSR2, SIGWINCH];
const PROC_SIGNAL_IGNORED: &[i32] = &[SIGPIPE, SIGTSTP, SIGTTIN, SIGTTOU, SIGQUIT];

pub(crate) fn reset_signal_dispositions(signals: &[i32], action: &sigaction) {
    for signal in signals {
        // SAFETY: `signal` comes from the fixed supported-signal tables and
        // `action` stays live for each disposition update.
        unsafe { sigaction(*signal, action, ptr::null_mut()) };
    }
}

unsafe fn signal_action(handler: __sighandler_t) -> sigaction {
    let mut action: sigaction = std::mem::zeroed();
    sigemptyset(&raw mut action.sa_mask);
    action.sa_flags = SA_RESTART;
    action
        .__sigaction_handler
        .sa_handler = handler;
    action
}

pub fn proc_set_signals(process: &mut Process, signal_callback: SignalCallback) {
    process.signal_callback = Some(signal_callback);
    // SAFETY: POSIX defines the function-pointer value 1 as SIG_IGN on this
    // fixed libc ABI; the signal table only contains supported signals.
    let ignore = unsafe { std::mem::transmute::<usize, __sighandler_t>(1) };
    let action = unsafe { signal_action(ignore) };
    reset_signal_dispositions(PROC_SIGNAL_IGNORED, &action);
}

pub fn proc_clear_signals(defaults: bool) {
    // SAFETY: SIG_DFL is a valid disposition and both fixed signal tables only
    // contain process signals supported by this build.
    let action = unsafe { signal_action(SIG_DFL) };
    reset_signal_dispositions(PROC_SIGNAL_DEFAULTS_BEFORE_BACKEND, &action);
    if defaults {
        reset_signal_dispositions(PROC_SIGNAL_DEFAULTS_AFTER_BACKEND, &action);
    }
}

pub unsafe fn proc_add_peer(
    process: *mut Process,
    descriptor_fd: i32,
    dispatch: PeerDispatch,
    driver: &mut RoleDriver,
) -> PeerId {
    let std_stream = StdUnixStream::from_raw_fd(descriptor_fd);
    if std_stream
        .set_nonblocking(true)
        .is_err()
    {
        crate::fatal!(nix::errno::Errno::last(), "set peer nonblocking");
    }
    let stream = UnixStream::from_std(std_stream)
        .unwrap_or_else(|_| crate::fatal!(nix::errno::Errno::last(), "register peer stream"));
    let connection = AcceptedConnection::new(stream);
    proc_add_peer_connection(process, connection, dispatch, driver)
}

pub(crate) unsafe fn proc_add_peer_connection(
    process: *mut Process,
    connection: AcceptedConnection,
    dispatch: PeerDispatch,
    driver: &mut RoleDriver,
) -> PeerId {
    let (resource, source, link, credentials) = {
        let mut io = driver.io_context();
        let resource = io
            .resources_mut()
            .try_register(UnregisteredResource::Accepted(connection), ModelLink::Role)
            .unwrap_or_else(|_| crate::fatal!(nix::errno::Errno::last(), "register peer root"));
        let source = io
            .resources()
            .source(resource)
            .expect("new peer root has no epoch");
        let stream = io
            .resources()
            .try_borrow_stream(resource)
            .unwrap_or_else(|_| crate::fatal!(nix::errno::Errno::last(), "borrow peer root"));
        let credentials = io
            .resources()
            .credentials(resource)
            .ok()
            .flatten();
        (resource, source, PeerLink::new(source, stream, io.peer_ready()), credentials)
    };
    let credentials = credentials.unwrap_or(PeerCredentials::Unavailable);
    let mut peer = Box::new(Peer {
        credentials,
        bad: false,
        dispatch: Some(dispatch),
        resource,
        source,
        link,
        terminal: false,
        removed: false,
        process_id: std::process::id(),
    });
    let peer_pointer = &mut *peer as *mut Peer;
    (*process)
        .peers
        .push(peer);
    crate::log_debug!("add peer {peer_pointer:p}");
    PeerId(source)
}

pub fn proc_remove_peer(process: &mut Process, peer_id: PeerId) {
    let Some(index) = process
        .peers
        .iter()
        .position(|candidate| candidate.source == peer_id.0)
    else {
        return;
    };
    let mut removed = process
        .peers
        .swap_remove(index);
    crate::log_debug!("remove peer {:p}", &*removed);
    removed.removed = true;
    // Upstream closes the socket right here. The root can only retire from a
    // turn, so ask for one: the queued service finds the peer gone and the
    // turn's retire step closes it.
    removed
        .link
        .request_service();
    process
        .removed_peers
        .push(removed);
}

pub fn proc_kill_peer(process: &mut Process, peer_id: PeerId) {
    let Some(peer) = process.peer_mut(peer_id) else {
        return;
    };
    peer.bad = true;
    // A bad peer ends from its own service once its output has drained, and
    // one with nothing queued may otherwise never be serviced again.
    peer.link
        .request_service();
}

pub async unsafe fn proc_flush_peer(
    process: *mut Process,
    peer_id: PeerId,
    driver: &mut RoleDriver,
) -> std::io::Result<()> {
    loop {
        let Some(peer) = (*process).peer(peer_id) else {
            return Err(peer_ended_with_output());
        };
        if !peer
            .link
            .has_pending_output()
        {
            break;
        }
        if peer.terminal {
            return Err(peer_ended_with_output());
        }
        if (*process).exit_requested {
            break;
        }
        proc_turn(process, driver).await?;
    }
    Ok(())
}

fn peer_ended_with_output() -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::BrokenPipe, "peer ended with pending output")
}

/// Flush every peer, then half-close each one and stop servicing it without
/// the `None` dispatch that reports an ended peer.
pub(crate) async unsafe fn proc_shutdown(tp: *mut Process, driver: &mut RoleDriver) -> std::io::Result<()> {
    // Step 1: wait for every queued frame to be written. A turn's dispatches
    // may remove peers, so the list is searched again after each turn rather
    // than walked through pointers that a retire step may have freed.
    loop {
        let peers = &(*tp).peers;
        let unflushed_ended = peers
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

    // Step 2: half-close. A dispatch may remove another peer, so retain stable
    // identities and re-resolve each peer before touching it.
    let peers: Vec<PeerId> = (*tp)
        .peers
        .iter()
        .map(|peer| PeerId(peer.source))
        .collect();
    for peer_id in peers {
        let Some(peer) = (*tp).peer_mut(peer_id) else {
            continue;
        };
        if peer.removed || peer.terminal {
            continue;
        }
        let half_closed = peer
            .link
            .shutdown_write();
        peer.terminal = true;
        if half_closed.is_err() {
            proc_dispatch_peer_message(peer, None, driver);
        }
    }
    Ok(())
}

pub unsafe fn proc_toggle_log(process: *mut Process) {
    log_toggle(&(*process).name);
}

pub(crate) enum DaemonFork {
    Parent(i32),
    Child(i32),
}

pub unsafe fn proc_fork_and_daemon() -> DaemonFork {
    let mut pair = [0; 2];
    if socketpair(AF_UNIX, __socket_type::SOCK_STREAM.0 as i32, PF_UNSPEC, pair.as_mut_ptr()) != 0 {
        crate::fatal!(nix::errno::Errno::last(), "socketpair failed");
    }
    match fork() {
        -1 => {
            crate::fatal!(nix::errno::Errno::last(), "fork failed");
        }
        0 => {
            close(pair[0usize]);
            if daemon(1, 0) != 0 {
                crate::fatal!(nix::errno::Errno::last(), "daemon failed");
            }
            DaemonFork::Child(pair[1])
        }
        _ => {
            close(pair[1usize]);
            DaemonFork::Parent(pair[0])
        }
    }
}

pub fn proc_get_peer_uid(process: &Process, peer_id: PeerId) -> u32 {
    let peer = process
        .peer(peer_id)
        .expect("live client peer is no longer registered");
    let (user_id, _) = peer.credential_ids();
    user_id
}

pub fn proc_get_peer_gid(process: &Process, peer_id: PeerId) -> u32 {
    let peer = process
        .peer(peer_id)
        .expect("live client peer is no longer registered");
    let (_, group_id) = peer.credential_ids();
    group_id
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
    use std::io::{ErrorKind, Read};
    use std::os::unix::net::UnixStream as StdUnixStream;
    use std::time::Duration;

    use super::*;
    use crate::runtime::witness::live_counts;

    /// A received message as a dispatch gets it: the role owns both the frame
    /// and the descriptor that arrived with it.
    fn dispatched_message(descriptor: Descriptor<OwnedFd>) -> PeerMessage {
        PeerMessage::from_parts(
            PeerMessageHeader {
                message_type: MessageType::MSG_IDENTIFY_STDIN.0,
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

    #[cfg(soma_internal_resource_probe)]
    #[test]
    fn a_descriptor_a_consumer_kept_survives_the_dispatch_that_delivered_it() {
        use std::io::Write;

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
        process: *mut Process,
        peer: Option<PeerId>,
    }

    unsafe fn record(recorder: *mut Recorder, message: Option<&mut PeerMessage>) {
        let message_type = message.map(|message| {
            message
                .header()
                .message_type
        });
        (*recorder)
            .seen
            .push(message_type);
        if message_type.is_some() && message_type == (*recorder).remove_on {
            proc_remove_peer(
                &mut *(*recorder).process,
                (*recorder)
                    .peer
                    .expect("recorder peer is not installed"),
            );
        }
    }

    /// Every role installs a signal callback; these turns deliver no signals.
    fn ignore_signal(_: i32, _: &mut crate::app::driver::IoContext<'_>) {}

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
        wire(message_type, std::process::id(), payload)
    }

    /// A peer over one end of a new socket pair, dispatching into a new
    /// recorder, and the other end of the pair.
    unsafe fn add_peer(tp: *mut Process, driver: &mut RoleDriver) -> (PeerId, *mut Recorder, StdUnixStream) {
        let (stream, other) = StdUnixStream::pair().expect("failed to create a socket pair");
        stream
            .set_nonblocking(true)
            .expect("failed to make the peer stream nonblocking");
        let stream = UnixStream::from_std(stream).expect("failed to register the peer stream");
        let recorder = Box::into_raw(Box::new(Recorder {
            seen: Vec::new(),
            remove_on: None,
            process: tp,
            peer: None,
        }));
        let leases = live_counts().leases;
        let peer_id = proc_add_peer_connection(
            tp,
            AcceptedConnection::new(stream),
            PeerDispatch::Test(Box::new(move |message, _driver| unsafe { record(recorder, message) })),
            driver,
        );
        (*recorder).peer = Some(peer_id);
        assert!(
            (*tp)
                .peer(peer_id)
                .is_some()
        );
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
        (peer_id, recorder, other)
    }

    /// Run role turns until `done`, failing if the role stops making progress.
    async unsafe fn turn_until(
        tp: *mut Process,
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
        tp: *mut Process,
        driver: &mut RoleDriver,
        peer_id: PeerId,
        recorder: *mut Recorder,
    ) -> io::Result<()> {
        let resource = (*tp)
            .peer(peer_id)
            .expect("test peer disappeared before removal")
            .resource;
        proc_remove_peer(&mut *tp, peer_id);
        assert!(
            (*tp)
                .peer(peer_id)
                .is_none()
        );
        drop(Box::from_raw(recorder));
        turn_until(tp, driver, |driver| closed(driver, resource)).await
    }

    async unsafe fn data_is_dispatched_before_the_end_of_the_peer(
        tp: *mut Process,
        driver: &mut RoleDriver,
    ) -> io::Result<()> {
        let (peer_id, recorder, mut other) = add_peer(tp, driver);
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
        assert!(
            (*tp)
                .peer_mut(peer_id)
                .expect("ended peer disappeared before removal")
                .send(MessageType(63), &[], None)
                .is_err(),
            "an ended peer took output"
        );
        remove(tp, driver, peer_id, recorder).await
    }

    /// The dispatch removes the peer it is being called for, in the middle of
    /// a read that holds two more frames. Neither is dispatched, no end is
    /// reported, and the turn that ran the dispatch closes the socket.
    async unsafe fn a_dispatch_that_removes_its_own_peer_stops_its_read(
        tp: *mut Process,
        driver: &mut RoleDriver,
    ) -> io::Result<()> {
        let (peer_id, recorder, mut other) = add_peer(tp, driver);
        (*recorder).remove_on = Some(1);
        let resource = (*tp)
            .peer(peer_id)
            .expect("test peer disappeared during dispatch")
            .resource;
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
        tp: *mut Process,
        driver: &mut RoleDriver,
    ) -> io::Result<()> {
        let (peer_id, recorder, mut other) = add_peer(tp, driver);
        assert!(
            (*tp)
                .peer_mut(peer_id)
                .expect("test peer disappeared before send")
                .send(MessageType(64), b"bye", None)
                .is_ok()
        );
        proc_kill_peer(&mut *tp, peer_id);
        assert!(
            (*tp)
                .peer_mut(peer_id)
                .expect("killed peer disappeared before service")
                .send(MessageType(64), b"late", None)
                .is_err(),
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
        remove(tp, driver, peer_id, recorder).await
    }

    /// Shutdown writes everything queued, then half-closes: the other side
    /// reads every frame and then the end of the stream. The peer is cancelled,
    /// not ended, so its owner is never told, and nothing it sends is read.
    async unsafe fn shutdown_flushes_half_closes_and_reports_no_end(
        tp: *mut Process,
        driver: &mut RoleDriver,
    ) -> io::Result<()> {
        let (peer_id, recorder, mut other) = add_peer(tp, driver);
        for payload in [&b"one"[..], b"two"] {
            assert!(
                (*tp)
                    .peer_mut(peer_id)
                    .expect("shutdown peer disappeared before send")
                    .send(MessageType(65), payload, None)
                    .is_ok()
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
        remove(tp, driver, peer_id, recorder).await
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
            let mut driver = RoleDriver::start(crate::app::core::test_core())?;
            let baseline = live_counts();
            unsafe {
                let mut process = proc_prepare(b"fused-peer-test");
                process.signal_callback = Some(ignore_signal);
                let tp = process.as_mut() as *mut Process;
                data_is_dispatched_before_the_end_of_the_peer(tp, &mut driver).await?;
                a_dispatch_that_removes_its_own_peer_stops_its_read(tp, &mut driver).await?;
                a_killed_peer_ends_once_its_output_drains(tp, &mut driver).await?;
                shutdown_flushes_half_closes_and_reports_no_end(tp, &mut driver).await?;
                drop(process);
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
