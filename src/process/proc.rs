#![allow(unsafe_code)]

use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream as StdUnixStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};

use bstr::BString;
use nix::sys::signal::{SaFlags, SigAction, SigHandler, SigSet, Signal};
use nix::unistd::ForkResult;
use rustix::net::{AddressFamily, SocketFlags, SocketType};
use tokio::net::UnixStream;

use crate::app::driver::{IoContext, RoleDriver};
use crate::app::log::LogBytes;
use crate::ipc::codec::{MAX_IMSGSIZE, WIRE_HEADER_LEN};
use crate::ipc::owned::{AcceptedConnection, PeerCredentials, PeerMessage, PeerMessageHeader};
use crate::ipc::transport::{PeerLink, PeerRead};
use crate::mux::model::ClientKey;
use crate::runtime::flow::ResourceEpoch;
use crate::runtime::identity::ResourceId;
use crate::runtime::io::{ModelLink, QuiesceIntent, ResourceLifecycle, UnregisteredResource};
use crate::runtime::witness::Descriptor;

use crate::app::log::{log_open, log_toggle};
use crate::app::tmux::getversion;
use crate::platform::compat::setproctitle::set_process_title;
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct MessageType(u32);
impl MessageType {
    pub const MSG_VERSION: Self = Self(12);
    pub const MSG_IDENTIFY_FLAGS: Self = Self(100);
    pub const MSG_IDENTIFY_TERM: Self = Self(101);
    pub const MSG_IDENTIFY_TTYNAME: Self = Self(102);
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

impl From<MessageType> for u32 {
    fn from(kind: MessageType) -> Self {
        kind.0
    }
}

impl TryFrom<u32> for MessageType {
    type Error = u32;

    fn try_from(wire: u32) -> Result<Self, Self::Error> {
        match wire {
            12 | 100..=102 | 104..=112 | 200..=218 | 300..=308 => Ok(Self(wire)),
            _ => Err(wire),
        }
    }
}
/// Process-local identity for a peer owned by a [`Process`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PeerId(ResourceEpoch);

/// A role-owned message target. `None` reports the permanent end of the peer.
pub(crate) enum PeerDispatch {
    Client,
    ServerClient(ClientKey),
}

impl PeerDispatch {
    fn call(&mut self, message: Option<&mut PeerMessage>, driver: &mut RoleDriver) {
        match self {
            Self::Client => crate::app::client::client_dispatch(message, driver),
            Self::ServerClient(client) => {
                crate::app::server_client::server_client_dispatch(*client, message, driver)
            }
        }
    }
}

pub(crate) struct Peer {
    credentials: PeerCredentials,
    bad: bool,
    dispatch: Option<PeerDispatch>,
    resource: ResourceId,
    source: ResourceEpoch,
    link: PeerLink,
    /// No more I/O or dispatches after ending or shutdown.
    terminal: bool,
    sender: PeerSender,
}

pub(crate) type SignalCallback = fn(i32, &mut IoContext<'_>);

pub(crate) struct Process {
    name: BString,
    exit_requested: bool,
    signal_callback: Option<SignalCallback>,
    original_signal_mask: SigSet,
    peers: Vec<Peer>,
    removed_peers: Vec<Peer>,
    retired_resources: Vec<ResourceId>,
    outbox_tx: mpsc::Sender<(PeerId, PeerMessage)>,
    outbox_rx: mpsc::Receiver<(PeerId, PeerMessage)>,
}

/// A peer's send capability; dispatch can queue output without borrowing the process.
#[derive(Clone)]
pub(crate) struct PeerSender {
    id: PeerId,
    open: Arc<AtomicBool>,
    tx: mpsc::Sender<(PeerId, PeerMessage)>,
    process_id: u32,
}

// The frozen identify-lifecycle harness (tests/e2e/check-identify-lifecycle.py) parses this exact form.
#[allow(clippy::unnecessary_cast, reason = "the read-only identify-lifecycle harness matches `<n> as`")]
pub const PROTOCOL_VERSION: u32 = 8 as u32;

impl PeerSender {
    pub(crate) fn id(&self) -> PeerId {
        self.id
    }

    pub(crate) fn close(&self) {
        self.open
            .store(false, Ordering::Release);
    }

    pub(crate) fn send(
        &self,
        message_type: MessageType,
        payload: &[u8],
        descriptor: Option<OwnedFd>,
    ) -> Result<(), Option<OwnedFd>> {
        if !self
            .open
            .load(Ordering::Acquire)
            || payload.len() > MAX_IMSGSIZE as usize - WIRE_HEADER_LEN
        {
            return Err(descriptor);
        }
        let wire = u32::from(message_type);
        crate::log_debug!("sending message {} to peer {:p} ({} bytes)", wire, self, payload.len());
        let header = PeerMessageHeader {
            message_type: wire,
            encoded_len: 0,
            peer_id: PROTOCOL_VERSION,
            process_id: self.process_id,
        };
        let descriptor = descriptor.map(Descriptor::owned);
        let message = PeerMessage::new(header, payload, descriptor);
        self.tx
            .send((self.id, message))
            .map_err(|error| {
                error
                    .0
                    .1
                    .into_parts()
                    .2
                    .map(Descriptor::release_ownership)
            })
    }
}

impl Peer {
    pub(crate) fn credential_ids(&self) -> (u32, u32) {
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
    pub(crate) fn original_signal_mask(&self) -> SigSet {
        self.original_signal_mask
    }

    pub(crate) fn request_exit(&mut self) {
        self.exit_requested = true;
    }

    pub(crate) fn toggle_log(&self) {
        log_toggle(&self.name);
    }

    pub(crate) fn peer(&self, id: PeerId) -> Option<&Peer> {
        self.peers
            .iter()
            .find(|peer| peer.source == id.0)
    }

    fn peer_mut(&mut self, id: PeerId) -> Option<&mut Peer> {
        self.peers
            .iter_mut()
            .find(|peer| peer.source == id.0)
    }

    fn drain_outbox(&mut self) {
        while let Ok((id, message)) = self
            .outbox_rx
            .try_recv()
        {
            if let Some(peer) = self.peer_mut(id)
                && !peer.terminal
            {
                // Frames accepted before kill still drain, just as the old peer queue did.
                let _ = peer
                    .link
                    .queue(message);
            }
        }
    }
}

/// Report the IPC peers. What a peer holds -- encoded frames it has not
/// written, the part of a read it has not decoded, a partial frame, the
/// descriptors any of them carry -- each carries its own witness, so walking
/// the peers here would count those twice. Peer sockets belong to the
/// resource table.
///
/// A driver whose role has not installed its process (it has no signal callback) owns no
/// peer list, so it leaves this family unreported rather than claiming a zero. A role with an
/// empty peer list does report it: zero peers is then a real count.
#[cfg(soma_internal_resource_probe)]
pub(crate) fn census(io: &IoContext<'_>, census: &mut crate::runtime::census::ResourceCensus) {
    if io
        .process_state()
        .signal_callback
        .is_none()
    {
        return;
    }
    census.cover(crate::runtime::census::OwnerFamily::Peer);
}

fn dispatch_peer_message(id: PeerId, message: Option<&mut PeerMessage>, driver: &mut RoleDriver) {
    let Some(peer) = driver
        .process_mut()
        .peer_mut(id)
    else {
        return;
    };
    let mut dispatch = peer
        .dispatch
        .take()
        .expect("peer dispatch is already active");
    dispatch.call(message, driver);
    if let Some(peer) = driver
        .process_mut()
        .peer_mut(id)
    {
        peer.dispatch = Some(dispatch);
    }
    remove_if_client_lost(id, &mut driver.io_context());
}

/// `ClientView::lost` has only the root, so it takes the client's sender instead of removing the
/// peer; a server-client peer its client no longer holds is removed here, before it is serviced
/// again, as upstream removes it at once. Returns whether the peer was removed.
fn remove_if_client_lost(id: PeerId, io: &mut IoContext<'_>) -> bool {
    let key = match io
        .process()
        .peer(id)
        .and_then(|peer| {
            peer.dispatch
                .as_ref()
        }) {
        Some(PeerDispatch::ServerClient(key)) => *key,
        _ => return false,
    };
    let lost = io
        .core()
        .with_registry(|registry| {
            registry
                .client(key)
                .is_none_or(|client| client.peer_id() != Some(id))
        });
    if lost {
        io.process()
            .remove_peer(id);
    }
    lost
}

impl Process {
    pub(crate) fn start(
        core: &crate::app::core::CoreState,
        name: &[u8],
        original_mask: SigSet,
        signal_callback: SignalCallback,
    ) -> Self {
        let socket_path = core.socket_path();
        log_open(name);
        let mut title = Vec::with_capacity(name.len() + socket_path.len() + 3);
        title.extend_from_slice(name);
        title.extend_from_slice(b" (");
        title.extend_from_slice(&socket_path);
        title.push(b')');
        set_process_title(&title);
        crate::log_debug!(
            "{} started ({}): version {}, socket {}, protocol {}",
            LogBytes(name),
            std::process::id(),
            LogBytes(getversion()),
            LogBytes(&socket_path),
            PROTOCOL_VERSION
        );
        let system = rustix::system::uname();
        crate::log_debug!(
            "on {} {} {}",
            LogBytes(
                system
                    .sysname()
                    .to_bytes()
            ),
            LogBytes(
                system
                    .release()
                    .to_bytes()
            ),
            LogBytes(
                system
                    .version()
                    .to_bytes()
            )
        );
        crate::log_debug!("using Rust terminfo");
        let mut process = Self::prepare(name);
        process.original_signal_mask = original_mask;
        process.set_signals(signal_callback);
        process
    }

    fn prepare(name: &[u8]) -> Self {
        Self {
            name: BString::from(name),
            ..Self::default()
        }
    }
}

impl Default for Process {
    fn default() -> Self {
        let (outbox_tx, outbox_rx) = mpsc::channel();
        Self {
            name: BString::default(),
            exit_requested: false,
            signal_callback: None,
            original_signal_mask: SigSet::empty(),
            peers: Vec::new(),
            removed_peers: Vec::new(),
            retired_resources: Vec::new(),
            outbox_tx,
            outbox_rx,
        }
    }
}

impl Drop for Peer {
    fn drop(&mut self) {
        self.sender
            .close();
    }
}

fn proc_dispatch_signals(signal_callback: SignalCallback, driver: &mut RoleDriver) -> std::io::Result<usize> {
    driver.dispatch_signal_turn(|io, signum| signal_callback(signum, io))
}

/// Offer one received message to this peer's dispatcher.
///
/// The role owns the message for exactly the length of the dispatch. A
/// consumer that keeps the descriptor it carried takes the witness out of the
/// message; whatever is still in the message when this returns belonged to
/// nobody, so dropping it here is the one real close.
fn dispatch_owned_message(id: PeerId, mut message: PeerMessage, driver: &mut RoleDriver) {
    let header = message.header();
    crate::log_debug!("peer {id:?} message {}", header.message_type);
    if !driver
        .process_mut()
        .check_version(id, header)
    {
        return;
    }
    dispatch_peer_message(id, Some(&mut message), driver);
}

/// One queued peer's share of a turn, in upstream `proc_event_cb` order: one
/// read and every frame it completed, then one write -- which also carries
/// what those dispatches queued -- and a bad peer whose output has drained is
/// ended.
///
/// Any dispatch may remove, kill or end this peer, so each step re-checks.
fn service_peer(id: PeerId, driver: &mut RoleDriver) {
    if remove_if_client_lost(id, &mut driver.io_context()) {
        return;
    }
    let Some(peer) = driver
        .process_mut()
        .peer(id)
    else {
        return;
    };
    if peer.terminal {
        return;
    }
    // Step 1: a bad peer reads nothing more.
    if !peer.bad && !read_peer(id, driver) {
        return end_peer(id, driver);
    }
    driver
        .process_mut()
        .drain_outbox();
    let Some(peer) = driver
        .process_mut()
        .peer_mut(id)
    else {
        return;
    };
    if peer.terminal {
        return;
    }
    // Step 2: one write.
    if peer
        .link
        .write()
        .is_err()
    {
        return end_peer(id, driver);
    }
    // Step 3: upstream ends a bad peer once its queue is empty.
    if peer.bad
        && !peer
            .link
            .has_pending_output()
    {
        end_peer(id, driver);
    }
}

/// Read once, then dispatch every frame the read completed while the peer
/// still takes input. Returns `false` when the peer has to end: EOF, an I/O
/// failure or a malformed frame, each of which upstream answers with a `NULL`
/// dispatch.
fn read_peer(id: PeerId, driver: &mut RoleDriver) -> bool {
    let Some(peer) = driver
        .process_mut()
        .peer_mut(id)
    else {
        return true;
    };
    match peer
        .link
        .read()
    {
        Ok(PeerRead::NotReady) => return true,
        Ok(PeerRead::Received) => {}
        Ok(PeerRead::Eof) | Err(_) => return false,
    }
    loop {
        let Some(peer) = driver
            .process_mut()
            .peer_mut(id)
        else {
            return true;
        };
        if peer.terminal || peer.bad {
            return true;
        }
        match peer
            .link
            .next_message()
        {
            Ok(Some(message)) => dispatch_owned_message(id, message, driver),
            Ok(None) => break,
            Err(_) => return false,
        }
    }
    true
}

/// The peer stops for good; its owner hears about it through a `None`
/// dispatch.
fn end_peer(id: PeerId, driver: &mut RoleDriver) {
    let Some(peer) = driver
        .process_mut()
        .peer_mut(id)
    else {
        return;
    };
    peer.terminal = true;
    peer.sender
        .open
        .store(false, Ordering::Release);
    dispatch_peer_message(id, None, driver);
}

/// Close what `remove_peer` left behind: drop each removed peer, which
/// releases its hold on the socket root, then retire the root.
///
/// Socket roots retire only after the turn's dispatches have returned.
impl Process {
    fn retire_peers(io: &mut IoContext<'_>) {
        // Peers whose client was lost outside their own service this turn (`remove_peer`
        // swap-removes, so a removal re-checks the same index).
        let mut index = 0;
        while let Some(id) = io
            .process()
            .peers
            .get(index)
            .map(|peer| PeerId(peer.source))
        {
            if !remove_if_client_lost(id, io) {
                index += 1;
            }
        }
        while let Some(peer) = io
            .process()
            .removed_peers
            .pop()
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
            io.process()
                .retired_resources
                .push(resource);
        }
        let mut retired = std::mem::take(
            &mut io
                .process()
                .retired_resources,
        );
        retired.retain(|&resource| {
            !matches!(
                io.resources_mut()
                    .finish_quiesce(resource),
                Ok(crate::runtime::io::QuiesceOutcome::Closed)
            )
        });
        io.process()
            .retired_resources = retired;
    }

    fn check_version(&mut self, id: PeerId, header: PeerMessageHeader) -> bool {
        let version = header.peer_id & 0xff;
        if header.message_type == u32::from(MessageType::MSG_VERSION) || version == PROTOCOL_VERSION {
            return true;
        }
        crate::log_debug!("peer {id:?} bad version {version}");
        self.drain_outbox();
        if let Some(peer) = self.peer(id) {
            let _ = peer
                .sender
                .send(MessageType::MSG_VERSION, &[], None);
        }
        self.drain_outbox();
        self.kill_peer(id);
        false
    }
}

/// One round of waiting for progress and dispatching it.
async fn proc_turn(driver: &mut RoleDriver) -> std::io::Result<()> {
    driver
        .process_mut()
        .drain_outbox();
    driver
        .wait_for_progress()
        .await?;
    if let Some(signal_callback) = driver
        .process_mut()
        .signal_callback
    {
        proc_dispatch_signals(signal_callback, driver)?;
    }
    driver.dispatch_peer_turn(|driver, source| service_peer(PeerId(source), driver));
    Process::retire_peers(&mut driver.io_context());
    driver.dispatch_io_turn()?;
    Process::retire_peers(&mut driver.io_context());
    driver
        .process_mut()
        .drain_outbox();
    Ok(())
}
impl Process {
    pub(crate) async fn run<F>(driver: &mut RoleDriver, mut loopcb: F) -> std::io::Result<()>
    where
        F: FnMut(&mut RoleDriver) -> i32,
    {
        crate::log_debug!(
            "{} loop enter",
            LogBytes(
                &driver
                    .process_mut()
                    .name
            )
        );
        loop {
            if driver
                .process_mut()
                .exit_requested
            {
                break;
            }
            proc_turn(driver).await?;
            let exit = driver
                .process_mut()
                .exit_requested
                || loopcb(driver) != 0;
            Self::retire_peers(&mut driver.io_context());
            driver
                .process_mut()
                .drain_outbox();
            if exit {
                break;
            }
        }
        crate::log_debug!(
            "{} loop exit",
            LogBytes(
                &driver
                    .process_mut()
                    .name
            )
        );
        Ok(())
    }
}

pub(crate) const PROC_SIGNAL_DEFAULTS_BEFORE_BACKEND: &[Signal] = &[Signal::SIGPIPE, Signal::SIGTSTP];
pub(crate) const PROC_SIGNAL_DEFAULTS_AFTER_BACKEND: &[Signal] = &[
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
const PROC_SIGNAL_IGNORED: &[Signal] =
    &[Signal::SIGPIPE, Signal::SIGTSTP, Signal::SIGTTIN, Signal::SIGTTOU, Signal::SIGQUIT];

pub(crate) fn reset_signal_dispositions(signals: &[Signal], action: &SigAction) {
    for signal in signals {
        // SAFETY: callers install only SigDfl or SigIgn, never a Rust handler.
        // The initialized action stays live; sigaction is async-signal-safe,
        // does not allocate or lock, and is also used by the post-fork child.
        let _ = unsafe { nix::sys::signal::sigaction(*signal, action) };
    }
}

impl Process {
    fn set_signals(&mut self, signal_callback: SignalCallback) {
        self.signal_callback = Some(signal_callback);
        let action = SigAction::new(SigHandler::SigIgn, SaFlags::SA_RESTART, SigSet::empty());
        reset_signal_dispositions(PROC_SIGNAL_IGNORED, &action);
    }
}

pub fn proc_clear_signals(defaults: bool) {
    let action = SigAction::new(SigHandler::SigDfl, SaFlags::SA_RESTART, SigSet::empty());
    reset_signal_dispositions(PROC_SIGNAL_DEFAULTS_BEFORE_BACKEND, &action);
    if defaults {
        reset_signal_dispositions(PROC_SIGNAL_DEFAULTS_AFTER_BACKEND, &action);
    }
}

impl Process {
    pub(crate) fn add_peer_fd(
        descriptor: OwnedFd,
        dispatch: PeerDispatch,
        io: &mut IoContext<'_>,
    ) -> PeerSender {
        let std_stream = StdUnixStream::from(descriptor);
        std_stream
            .set_nonblocking(true)
            .unwrap_or_else(|error| crate::fatal!(error, "set peer nonblocking"));
        let stream = UnixStream::from_std(std_stream)
            .unwrap_or_else(|error| crate::fatal!(error, "register peer stream"));
        let connection = AcceptedConnection::new(stream);
        Self::add_peer(connection, dispatch, io)
    }

    pub(crate) fn add_peer(
        connection: AcceptedConnection,
        dispatch: PeerDispatch,
        io: &mut IoContext<'_>,
    ) -> PeerSender {
        let (resource, source, link, credentials) = {
            let resource = io
                .resources_mut()
                .try_register(UnregisteredResource::Accepted(connection), ModelLink::Role)
                .unwrap_or_else(|_| crate::fatal!(io::Error::last_os_error(), "register peer root"));
            let source = io
                .resources()
                .source(resource)
                .expect("new peer root has no epoch");
            let stream = io
                .resources()
                .try_borrow_stream(resource)
                .unwrap_or_else(|_| crate::fatal!(io::Error::last_os_error(), "borrow peer root"));
            let credentials = io
                .resources()
                .credentials(resource)
                .ok()
                .flatten();
            (resource, source, PeerLink::new(source, stream, io.peer_ready()), credentials)
        };
        let credentials = credentials.unwrap_or(PeerCredentials::Unavailable);
        let sender = PeerSender {
            id: PeerId(source),
            open: Arc::new(AtomicBool::new(true)),
            tx: io
                .process()
                .outbox_tx
                .clone(),
            process_id: std::process::id(),
        };
        let peer = Peer {
            credentials,
            bad: false,
            dispatch: Some(dispatch),
            resource,
            source,
            link,
            terminal: false,
            sender: sender.clone(),
        };
        crate::log_debug!("add peer {:p}", &peer);
        io.process()
            .peers
            .push(peer);
        sender
    }

    pub(crate) fn remove_peer(&mut self, peer_id: PeerId) {
        let Some(index) = self
            .peers
            .iter()
            .position(|candidate| candidate.source == peer_id.0)
        else {
            return;
        };
        let removed = self
            .peers
            .swap_remove(index);
        crate::log_debug!("remove peer {:p}", &removed);
        removed
            .sender
            .open
            .store(false, Ordering::Release);
        // Upstream closes the socket right here. The root can only retire from a
        // turn, so ask for one: the queued service finds the peer gone and the
        // turn's retire step closes it.
        removed
            .link
            .request_service();
        self.removed_peers
            .push(removed);
    }

    pub(crate) fn kill_peer(&mut self, peer_id: PeerId) {
        let Some(peer) = self.peer_mut(peer_id) else {
            return;
        };
        peer.bad = true;
        peer.sender
            .open
            .store(false, Ordering::Release);
        // A bad peer ends from its own service once its output has drained, and
        // one with nothing queued may otherwise never be serviced again.
        peer.link
            .request_service();
    }

    pub(crate) async fn flush_peer(driver: &mut RoleDriver, peer_id: PeerId) -> std::io::Result<()> {
        loop {
            let process = driver.process_mut();
            process.drain_outbox();
            let Some(peer) = process.peer(peer_id) else {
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
            if process.exit_requested {
                break;
            }
            proc_turn(driver).await?;
        }
        Ok(())
    }
}

fn peer_ended_with_output() -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::BrokenPipe, "peer ended with pending output")
}

/// Flush every peer, then half-close each one and stop servicing it without
/// the `None` dispatch that reports an ended peer.
impl Process {
    pub(crate) async fn shutdown(driver: &mut RoleDriver) -> std::io::Result<()> {
        // Step 1: wait for every queued frame to be written. A turn's dispatches
        // may remove peers, so the list is searched again after each turn rather
        // than walked through pointers that a retire step may have freed.
        loop {
            let process = driver.process_mut();
            process.drain_outbox();
            let peers = &process.peers;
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
                Some(false) => proc_turn(driver).await?,
            }
        }

        // Step 2: half-close. A dispatch may remove another peer, so retain stable
        // identities and re-resolve each peer before touching it.
        let peers: Vec<PeerId> = driver
            .process_mut()
            .peers
            .iter()
            .map(|peer| PeerId(peer.source))
            .collect();
        for peer_id in peers {
            let Some(peer) = driver
                .process_mut()
                .peer_mut(peer_id)
            else {
                continue;
            };
            if peer.terminal {
                continue;
            }
            let half_closed = peer
                .link
                .shutdown_write();
            peer.terminal = true;
            peer.sender
                .open
                .store(false, Ordering::Release);
            if half_closed.is_err() {
                dispatch_peer_message(peer_id, None, driver);
            }
        }
        Ok(())
    }
}

pub(crate) enum DaemonFork {
    Parent(OwnedFd),
    Child(OwnedFd),
}

/// # Safety
/// Called before the role runtime starts, with no other threads or held locks.
/// The daemon child resumes Rust only under that single-threaded bootstrap contract.
pub unsafe fn proc_fork_and_daemon() -> DaemonFork {
    let (parent, child) =
        rustix::net::socketpair(AddressFamily::UNIX, SocketType::STREAM, SocketFlags::empty(), None)
            .map_err(io::Error::from)
            .unwrap_or_else(|error| crate::fatal!(error, "socketpair failed"));
    // SAFETY: the caller has unbound the core before this pre-runtime fork;
    // no other thread or lock can be inherited. Each branch drops only its
    // unused socket owner, closing it exactly once without allocation.
    match unsafe { nix::unistd::fork() } {
        Err(error) => crate::fatal!(error, "fork failed"),
        Ok(ForkResult::Child) => {
            drop(parent);
            nix::unistd::daemon(true, false).unwrap_or_else(|error| crate::fatal!(error, "daemon failed"));
            DaemonFork::Child(child)
        }
        Ok(ForkResult::Parent {
            ..
        }) => {
            drop(child);
            DaemonFork::Parent(parent)
        }
    }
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
    #[cfg(soma_internal_resource_probe)]
    use crate::runtime::witness::live_counts;

    /// A received message as a dispatch gets it: the role owns both the frame
    /// and the descriptor that arrived with it.
    fn dispatched_message(descriptor: Descriptor<OwnedFd>) -> PeerMessage {
        PeerMessage::from_parts(
            PeerMessageHeader {
                message_type: MessageType::MSG_IDENTIFY_STDIN.0,
                encoded_len: crate::ipc::codec::WIRE_HEADER_LEN as u32,
                peer_id: PROTOCOL_VERSION,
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
        #[cfg(soma_internal_resource_probe)]
        let baseline = live_counts().descriptors;

        // Nobody took it out of the message, so the drop is the real close.
        drop(dispatched_message(Descriptor::owned(OwnedFd::from(received))));

        #[cfg(soma_internal_resource_probe)]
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
    use crate::app::core::CoreState;
    use crate::app::driver::run_role;
    use crate::app::server_client::{Client, ClientFlags, ClientView, create_client};
    use crate::ipc::codec::WIRE_HEADER_LEN;
    #[cfg(soma_internal_resource_probe)]
    use crate::runtime::witness::live_counts;

    const CHILD_ENV: &str = "SOMA_FUSED_PEER_CHILD";
    const CHILD_TEST: &str = "process::proc::fused_peer_tests::fused_peer_child";

    pub(super) fn run_isolated_child(environment: &str, test: &str) {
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

    /// Every role installs a signal callback; these turns deliver no signals.
    fn ignore_signal(_: i32, _: &mut crate::app::driver::IoContext<'_>) {}

    /// Given a local socket, when accepted, then its immutable credentials match the sender.
    fn credentials_are_captured_at_accept(driver: &mut RoleDriver) {
        // Given
        let (stream, _other) = StdUnixStream::pair().expect("credential socket pair");
        stream
            .set_nonblocking(true)
            .expect("nonblocking credential socket");
        let stream = UnixStream::from_std(stream).expect("register credential socket");
        // When
        let peer =
            Process::add_peer(AcceptedConnection::new(stream), PeerDispatch::Client, &mut driver.io_context());
        // Then
        assert_eq!(
            driver
                .process_mut()
                .peer(peer.id())
                .expect("accepted peer")
                .credential_ids(),
            (rustix::process::getuid().as_raw(), rustix::process::getgid().as_raw())
        );
        driver
            .process_mut()
            .remove_peer(peer.id());
        Process::retire_peers(&mut driver.io_context());
    }

    fn wire(message_type: u32, process_id: u32, payload: &[u8]) -> Vec<u8> {
        let length = (WIRE_HEADER_LEN + payload.len()) as u32;
        [message_type, length, PROTOCOL_VERSION, process_id]
            .iter()
            .flat_map(|word| word.to_ne_bytes())
            .chain(
                payload
                    .iter()
                    .copied(),
            )
            .collect()
    }

    pub(super) fn sent(message_type: u32, payload: &[u8]) -> Vec<u8> {
        wire(message_type, std::process::id(), payload)
    }

    /// A production server client retained so its state remains observable after peer loss.
    fn add_peer(core: &CoreState, driver: &mut RoleDriver) -> (PeerSender, ClientKey, StdUnixStream) {
        let (stream, other) = StdUnixStream::pair().expect("failed to create a socket pair");
        stream
            .set_nonblocking(true)
            .expect("failed to make the peer stream nonblocking");
        let stream = UnixStream::from_std(stream).expect("failed to register the peer stream");
        #[cfg(soma_internal_resource_probe)]
        let leases = live_counts().leases;
        let key = create_client(core, AcceptedConnection::new(stream), driver);
        let client = ClientView::new(core, key);
        client.retain();
        let peer = client
            .read(Client::peer_sender)
            .expect("new client has no peer");
        assert!(
            driver
                .process_mut()
                .peer(peer.id())
                .is_some()
        );
        assert_eq!(
            driver
                .io_context()
                .resources()
                .tracked_task_count(),
            0
        );
        #[cfg(soma_internal_resource_probe)]
        assert_eq!(live_counts().leases, leases, "a fused peer holds a lease");
        other
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("failed to bound reads of the other end");
        (peer, key, other)
    }

    /// Run role turns until `done`, failing if the role stops making progress.
    async fn turn_until(
        driver: &mut RoleDriver,
        mut done: impl FnMut(&mut RoleDriver) -> bool,
    ) -> io::Result<()> {
        for _ in 0..32 {
            if done(driver) {
                return Ok(());
            }
            timeout(Duration::from_secs(2), proc_turn(driver))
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
    async fn remove(driver: &mut RoleDriver, peer_id: PeerId) -> io::Result<()> {
        let resource = driver
            .process_mut()
            .peer(peer_id)
            .expect("test peer disappeared before removal")
            .resource;
        driver
            .process_mut()
            .remove_peer(peer_id);
        assert!(
            driver
                .process_mut()
                .peer(peer_id)
                .is_none()
        );
        turn_until(driver, |driver| closed(driver, resource)).await
    }

    /// Given queued identify frames, when serviced, then every capability arrives in wire order before EOF.
    async fn data_is_dispatched_before_the_end_of_the_peer(
        core: &CoreState,
        driver: &mut RoleDriver,
    ) -> io::Result<()> {
        // Given
        let (peer, key, mut other) = add_peer(core, driver);
        let client = ClientView::new(core, key);
        let resource = driver
            .process_mut()
            .peer(peer.id())
            .unwrap()
            .resource;
        other.write_all(
            &[
                wire(MessageType::MSG_IDENTIFY_TERMINFO.0, 0, b"first\0"),
                wire(MessageType::MSG_IDENTIFY_TERMINFO.0, 0, b"second\0"),
            ]
            .concat(),
        )?;

        // When / Then
        turn_until(driver, |_| {
            client.read(|client| {
                client
                    .term_caps()
                    .len()
                    == 2
            })
        })
        .await?;
        client.read(|client| {
            assert_eq!(client.term_caps(), [BString::from("first"), BString::from("second")]);
            assert!(
                !client
                    .flags()
                    .contains(ClientFlags::DEAD),
                "data dispatch ended the client"
            );
        });
        other.write_all(&wire(MessageType::MSG_IDENTIFY_CLIENTPID.0, 0, &317_i32.to_ne_bytes()))?;
        drop(other);

        turn_until(driver, |driver| closed(driver, resource)).await?;
        client.read(|client| {
            assert_eq!(
                client
                    .pid()
                    .as_raw(),
                317,
                "EOF overtook a buffered identify frame"
            );
            assert!(
                client
                    .flags()
                    .contains(ClientFlags::DEAD),
                "EOF did not notify the client"
            );
            assert!(
                client
                    .peer_id()
                    .is_none(),
                "the ended client kept its peer"
            );
        });
        assert!(
            peer.send(MessageType(63), &[], None)
                .is_err(),
            "an ended peer took output"
        );
        assert!(
            driver
                .process_mut()
                .peer(peer.id())
                .is_none(),
            "the lost client's peer was not removed"
        );
        client.release();
        Ok(())
    }

    /// Given an invalid frame before valid ones, when dispatch kills its peer, then later frames stay unread.
    async fn an_invalid_message_stops_its_peers_read(
        core: &CoreState,
        driver: &mut RoleDriver,
    ) -> io::Result<()> {
        // Given
        let (peer, key, mut other) = add_peer(core, driver);
        let client = ClientView::new(core, key);
        let resource = driver
            .process_mut()
            .peer(peer.id())
            .expect("test peer disappeared during dispatch")
            .resource;
        other.write_all(
            &[
                wire(MessageType::MSG_IDENTIFY_CLIENTPID.0, 0, b""),
                wire(MessageType::MSG_IDENTIFY_CLIENTPID.0, 0, &111_i32.to_ne_bytes()),
                wire(MessageType::MSG_IDENTIFY_CLIENTPID.0, 0, &222_i32.to_ne_bytes()),
            ]
            .concat(),
        )?;

        // When / Then
        turn_until(driver, |driver| closed(driver, resource)).await?;
        client.read(|client| {
            assert_eq!(
                client
                    .pid()
                    .as_raw(),
                0,
                "dispatch continued after the invalid frame"
            );
            assert!(
                client
                    .flags()
                    .contains(ClientFlags::DEAD),
                "the killed peer did not end its client"
            );
            assert!(
                client
                    .peer_id()
                    .is_none(),
                "the lost client kept its peer"
            );
        });
        assert!(closed(driver, resource));
        assert_eq!(other.read(&mut [0; 1])?, 0, "the removed peer's socket stayed open");
        client.release();
        Ok(())
    }

    /// Upstream stops reading a bad peer and ends it once its queue drains.
    async fn a_killed_peer_ends_once_its_output_drains(
        core: &CoreState,
        driver: &mut RoleDriver,
    ) -> io::Result<()> {
        let (peer, key, mut other) = add_peer(core, driver);
        let client = ClientView::new(core, key);
        let resource = driver
            .process_mut()
            .peer(peer.id())
            .unwrap()
            .resource;
        assert!(
            peer.send(MessageType(64), b"bye", None)
                .is_ok()
        );
        driver
            .process_mut()
            .kill_peer(peer.id());
        assert!(
            peer.send(MessageType(64), b"late", None)
                .is_err(),
            "a bad peer took output"
        );
        other.write_all(&wire(MessageType::MSG_IDENTIFY_CLIENTPID.0, 0, &111_i32.to_ne_bytes()))?;

        turn_until(driver, |driver| closed(driver, resource)).await?;
        client.read(|client| {
            assert_eq!(
                client
                    .pid()
                    .as_raw(),
                0,
                "a killed peer dispatched input"
            );
            assert!(
                client
                    .flags()
                    .contains(ClientFlags::DEAD),
                "the drained peer did not end its client"
            );
        });
        let mut received = vec![0; WIRE_HEADER_LEN + 3];
        other.read_exact(&mut received)?;
        assert_eq!(received, sent(64, b"bye"));
        // Closing with unread input may reset the socket after its queued output was delivered.
        match other.read(&mut [0; 1]) {
            Ok(0) => {}
            Err(error) if error.kind() == io::ErrorKind::ConnectionReset => {}
            result => panic!("the drained peer's socket did not close: {result:?}"),
        }
        client.release();
        Ok(())
    }

    /// Shutdown writes everything queued, then half-closes: the other side
    /// reads every frame and then the end of the stream. The peer is cancelled,
    /// not ended, so its owner is never told, and nothing it sends is read.
    async fn shutdown_flushes_half_closes_and_reports_no_end(
        core: &CoreState,
        driver: &mut RoleDriver,
    ) -> io::Result<()> {
        let (peer, key, mut other) = add_peer(core, driver);
        let client = ClientView::new(core, key);
        for payload in [&b"one"[..], b"two"] {
            assert!(
                peer.send(MessageType(65), payload, None)
                    .is_ok()
            );
        }
        timeout(Duration::from_secs(5), Process::shutdown(driver))
            .await
            .expect("shutdown did not finish")?;

        let mut received = Vec::new();
        other.read_to_end(&mut received)?;
        assert_eq!(received, [sent(65, b"one"), sent(65, b"two")].concat());

        other.write_all(&wire(MessageType::MSG_IDENTIFY_CLIENTPID.0, 0, &111_i32.to_ne_bytes()))?;
        for _ in 0..4 {
            match timeout(Duration::from_millis(50), proc_turn(driver)).await {
                Ok(turn) => turn?,
                Err(_) => break,
            }
        }
        client.read(|client| {
            assert_eq!(
                client
                    .pid()
                    .as_raw(),
                0,
                "a cancelled peer dispatched input"
            );
            assert!(
                !client
                    .flags()
                    .contains(ClientFlags::DEAD),
                "shutdown reported peer end"
            );
            assert_eq!(client.peer_id(), Some(peer.id()), "shutdown detached the client's peer");
        });
        remove(driver, peer.id()).await?;
        client.lost();
        client.release();
        Ok(())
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
            let owner = crate::app::core::test_support::test_core();
            let core = owner.shared_state();
            let definition = crate::config::options::OptionDef::find(b"extended-keys").unwrap();
            core.global_options()
                .borrow_mut()
                .set_default(&core, definition);
            let mut driver = RoleDriver::start(owner)?;
            #[cfg(soma_internal_resource_probe)]
            let baseline = live_counts();
            credentials_are_captured_at_accept(&mut driver);
            *driver.process_mut() = Process::prepare(b"fused-peer-test");
            driver
                .process_mut()
                .signal_callback = Some(ignore_signal);
            eprintln!("TRACE fused peer: ordered identify frames and EOF");
            data_is_dispatched_before_the_end_of_the_peer(&core, &mut driver).await?;
            driver.dispatch_deferred_frees();
            eprintln!("TRACE fused peer: invalid message stops the read");
            an_invalid_message_stops_its_peers_read(&core, &mut driver).await?;
            driver.dispatch_deferred_frees();
            eprintln!("TRACE fused peer: killed peer drains output");
            a_killed_peer_ends_once_its_output_drains(&core, &mut driver).await?;
            driver.dispatch_deferred_frees();
            eprintln!("TRACE fused peer: shutdown half-closes without dispatch");
            shutdown_flushes_half_closes_and_reports_no_end(&core, &mut driver).await?;
            driver.dispatch_deferred_frees();
            *driver.process_mut() = Process::default();
            #[cfg(soma_internal_resource_probe)]
            {
                let counts = live_counts();
                assert_eq!(
                    [counts.roots, counts.leases, counts.descriptors, counts.registrations],
                    [baseline.roots, baseline.leases, baseline.descriptors, baseline.registrations],
                    "a fused peer kept a root, lease, descriptor or registration"
                );
            }
            driver
                .shutdown()
                .await
        })?
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;

    /// A closed socket peer of the test's own role, for role-state tests that do not perform I/O.
    /// Taking the caller's `IoContext` keeps one role root per thread.
    pub(crate) fn closed_sender(io: &mut IoContext<'_>) -> PeerSender {
        let (stream, _other) = StdUnixStream::pair().unwrap();
        let sender = Process::add_peer_fd(OwnedFd::from(stream), PeerDispatch::Client, io);
        sender.close();
        sender
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod message_types {
        use super::*;

        /// Given all protocol constants, when written to a header, then each retains its fixed wire number.
        #[test]
        fn protocol_constants_keep_their_wire_numbers() {
            // Given
            let cases = [
                (MessageType::MSG_VERSION, 12),
                (MessageType::MSG_IDENTIFY_FLAGS, 100),
                (MessageType::MSG_IDENTIFY_TERM, 101),
                (MessageType::MSG_IDENTIFY_TTYNAME, 102),
                (MessageType::MSG_IDENTIFY_STDIN, 104),
                (MessageType::MSG_IDENTIFY_ENVIRON, 105),
                (MessageType::MSG_IDENTIFY_DONE, 106),
                (MessageType::MSG_IDENTIFY_CLIENTPID, 107),
                (MessageType::MSG_IDENTIFY_CWD, 108),
                (MessageType::MSG_IDENTIFY_FEATURES, 109),
                (MessageType::MSG_IDENTIFY_STDOUT, 110),
                (MessageType::MSG_IDENTIFY_LONGFLAGS, 111),
                (MessageType::MSG_IDENTIFY_TERMINFO, 112),
                (MessageType::MSG_COMMAND, 200),
                (MessageType::MSG_DETACH, 201),
                (MessageType::MSG_DETACHKILL, 202),
                (MessageType::MSG_EXIT, 203),
                (MessageType::MSG_EXITED, 204),
                (MessageType::MSG_EXITING, 205),
                (MessageType::MSG_LOCK, 206),
                (MessageType::MSG_READY, 207),
                (MessageType::MSG_RESIZE, 208),
                (MessageType::MSG_SHELL, 209),
                (MessageType::MSG_SHUTDOWN, 210),
                (MessageType::MSG_OLDSTDERR, 211),
                (MessageType::MSG_OLDSTDIN, 212),
                (MessageType::MSG_OLDSTDOUT, 213),
                (MessageType::MSG_SUSPEND, 214),
                (MessageType::MSG_UNLOCK, 215),
                (MessageType::MSG_WAKEUP, 216),
                (MessageType::MSG_EXEC, 217),
                (MessageType::MSG_FLAGS, 218),
                (MessageType::MSG_READ_OPEN, 300),
                (MessageType::MSG_READ, 301),
                (MessageType::MSG_READ_DONE, 302),
                (MessageType::MSG_WRITE_OPEN, 303),
                (MessageType::MSG_WRITE, 304),
                (MessageType::MSG_WRITE_READY, 305),
                (MessageType::MSG_WRITE_CLOSE, 306),
                (MessageType::MSG_READ_CANCEL, 307),
                (MessageType::MSG_WRITE_DONE, 308),
            ];
            // When / Then
            for (kind, wire) in cases {
                assert_eq!(u32::from(kind), wire);
                assert!(MessageType::try_from(wire) == Ok(kind), "wire type {wire}");
            }
            for wire in 0..=309 {
                let expected = cases
                    .iter()
                    .find(|(_, number)| *number == wire)
                    .map(|(kind, _)| *kind);
                assert!(MessageType::try_from(wire).ok() == expected, "wire type {wire}");
            }
            for wire in [0, 103, 113, 199, 219, 299, 309, u32::MAX] {
                assert!(MessageType::try_from(wire) == Err(wire), "unknown wire type {wire}");
            }
        }
    }

    mod outbox {
        use std::io::{Read, Write};
        use std::os::fd::AsRawFd;
        use std::time::Duration;

        use super::*;
        use crate::app::driver::run_role;
        use crate::ipc::codec::{MAX_IMSGSIZE, WIRE_HEADER_LEN};

        /// Given a live peer, when a frame is sent and versions are checked, then wire version eight uses its low byte.
        #[test]
        fn protocol_eight_is_sent_and_checked_in_the_low_byte() {
            run_case("protocol_eight_is_sent_and_checked_in_the_low_byte", |driver, sender, other| {
                // Given
                let header = PeerMessageHeader {
                    message_type: MessageType::MSG_IDENTIFY_DONE.0,
                    encoded_len: 0,
                    peer_id: 0x0108,
                    process_id: 0,
                };
                // When / Then
                assert!(
                    driver
                        .process_mut()
                        .check_version(sender.id(), header),
                    "high version bits were checked"
                );
                assert!(
                    sender
                        .send(MessageType::MSG_IDENTIFY_DONE, &[], None)
                        .is_ok()
                );
                let process = driver.process_mut();
                process.drain_outbox();
                let peer = process
                    .peer_mut(sender.id())
                    .unwrap();
                peer.link
                    .write()
                    .unwrap();
                let mut wire = [0; WIRE_HEADER_LEN];
                other
                    .read_exact(&mut wire)
                    .unwrap();
                assert_eq!(&wire[8..12], &8u32.to_ne_bytes(), "wire protocol version changed");

                let mismatch = PeerMessageHeader {
                    peer_id: 7,
                    ..header
                };
                assert!(
                    driver
                        .process_mut()
                        .check_version(
                            sender.id(),
                            PeerMessageHeader {
                                message_type: MessageType::MSG_VERSION.0,
                                ..mismatch
                            },
                        ),
                    "mismatch responses must be accepted"
                );
                assert!(
                    !driver
                        .process_mut()
                        .check_version(sender.id(), mismatch),
                    "old version was accepted"
                );
                assert!(
                    sender
                        .send(MessageType::MSG_IDENTIFY_DONE, &[], None)
                        .is_err(),
                    "bad peer stayed open"
                );
            });
        }

        /// Given a live peer, when killed, then a rejected send returns its descriptor unchanged.
        #[test]
        fn killed_peer_returns_the_descriptor() {
            run_case("killed_peer_returns_the_descriptor", |driver, peer, _| {
                let (descriptor, mut other) = StdUnixStream::pair().unwrap();
                let descriptor = OwnedFd::from(descriptor);
                let raw = descriptor.as_raw_fd();
                driver
                    .process_mut()
                    .kill_peer(peer.id());
                let returned = peer
                    .send(MessageType(64), b"late", Some(descriptor))
                    .unwrap_err()
                    .unwrap();
                assert_eq!(returned.as_raw_fd(), raw, "rejection replaced the descriptor");
                let mut stream = StdUnixStream::from(returned);
                stream
                    .write_all(b"kept")
                    .unwrap();
                let mut bytes = [0; 4];
                other
                    .read_exact(&mut bytes)
                    .unwrap();
                assert_eq!(&bytes, b"kept", "rejection closed the descriptor");
            });
        }

        /// Given a live peer, when a frame exceeds the wire limit, then its descriptor stays with the caller.
        #[test]
        fn oversized_frame_returns_the_descriptor() {
            run_case("oversized_frame_returns_the_descriptor", |_, peer, _| {
                let (descriptor, _other) = StdUnixStream::pair().unwrap();
                let descriptor = OwnedFd::from(descriptor);
                let raw = descriptor.as_raw_fd();
                let payload = vec![0; MAX_IMSGSIZE as usize - WIRE_HEADER_LEN + 1];
                let returned = peer
                    .send(MessageType(64), &payload, Some(descriptor))
                    .unwrap_err()
                    .unwrap();
                assert_eq!(returned.as_raw_fd(), raw, "oversized send consumed the descriptor");
            });
        }

        /// Given two callers, when their sends alternate, then complete frames keep FIFO order on the wire.
        #[test]
        fn two_senders_keep_fifo_order_on_the_wire() {
            run_case("two_senders_keep_fifo_order_on_the_wire", |driver, first, other| {
                let second = first.clone();
                for (sender, kind, payload) in
                    [(&first, 64, b"one"), (&second, 65, b"two"), (&first, 64, b"end")]
                {
                    assert!(
                        sender
                            .send(MessageType(kind), payload, None)
                            .is_ok()
                    );
                }
                let process = driver.process_mut();
                process.drain_outbox();
                let peer = process
                    .peer_mut(first.id())
                    .unwrap();
                peer.link
                    .write()
                    .unwrap();
                assert!(
                    !peer
                        .link
                        .has_pending_output(),
                    "small frames did not drain"
                );
                let expected = [
                    fused_peer_tests::sent(64, b"one"),
                    fused_peer_tests::sent(65, b"two"),
                    fused_peer_tests::sent(64, b"end"),
                ]
                .concat();
                let mut received = vec![0; expected.len()];
                other
                    .read_exact(&mut received)
                    .unwrap();
                assert_eq!(received, expected, "senders reordered the wire frames");
            });
        }

        /// Real socket inputs in the existing isolated role harness, without production test hooks.
        fn run_case(name: &str, check: impl FnOnce(&mut RoleDriver, PeerSender, &mut StdUnixStream)) {
            const ENV: &str = "SOMA_OUTBOX_CHILD";
            if std::env::var_os(ENV).is_none() {
                fused_peer_tests::run_isolated_child(ENV, &format!("process::proc::tests::outbox::{name}"));
                return;
            }
            run_role(|| async {
                let mut driver = RoleDriver::start(crate::app::core::test_support::test_core()).unwrap();
                *driver.process_mut() = Process::prepare(b"outbox-test");
                let (stream, mut other) = StdUnixStream::pair().unwrap();
                stream
                    .set_nonblocking(true)
                    .unwrap();
                other
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                let stream = UnixStream::from_std(stream).unwrap();
                stream
                    .writable()
                    .await
                    .unwrap();
                let peer = Process::add_peer(
                    AcceptedConnection::new(stream),
                    PeerDispatch::Client,
                    &mut driver.io_context(),
                );
                let id = peer.id();
                check(&mut driver, peer, &mut other);
                driver
                    .process_mut()
                    .remove_peer(id);
                Process::retire_peers(&mut driver.io_context());
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }
}
