use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream as StdUnixStream;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, mpsc};

use tokio::net::UnixStream;

use crate::kernel::identity::ResourceId;
use crate::runtime::flow::ResourceEpoch;
use crate::runtime::{
    EndpointReadyQueue, IoResources, ModelLink, QuiesceIntent, QuiesceOutcome, ResourceLifecycle,
    UnregisteredResource,
};
use crate::tmux_transport::{AcceptedConnection, PeerCredentials, PeerMessage};
use crate::tmux_transport::{PeerLink, PeerRead};

use super::PeerSender;
use crate::kernel::model_key::ClientKey;

/// Process-local identity for a peer owned by [`Peers`].
/// Contains a resource generation and I/O epoch, not an OS PID, descriptor number or public client ID.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PeerId(ResourceEpoch);

impl PeerId {
    /// Identifies the peer belonging to a registered resource epoch.
    pub fn new(epoch: ResourceEpoch) -> Self {
        Self(epoch)
    }
}

/// The role's peer table, upstream `struct tmuxproc`'s peer list: active peers, peers removed during dispatch, roots awaiting
/// retirement, and the outbox that lets dispatch queue frames without borrowing the table.
pub struct Peers {
    peers: Vec<Peer>,
    removed_peers: Vec<Peer>,
    retired_resources: Vec<ResourceId>,
    outbox_tx: mpsc::Sender<(PeerId, PeerMessage)>,
    outbox_rx: mpsc::Receiver<(PeerId, PeerMessage)>,
    ready: Arc<EndpointReadyQueue>,
}

/// Role-owned IPC connection state, mirroring upstream `struct tmuxpeer`.
/// Owns credentials, framing buffers and dispatch state while its `PeerLink` holds the socket root.
/// The resource table owns that root; removal defers peer Drop and root retirement until dispatch returns.
/// Bad peers stop accepting input/output but drain already queued frames before terminal notification.
pub struct Peer {
    credentials: PeerCredentials,
    bad: bool,
    dispatch: Option<PeerTarget>,
    resource: ResourceId,
    source: ResourceEpoch,
    link: PeerLink,
    /// No more I/O or dispatches after ending or shutdown.
    terminal: bool,
    sender: PeerSender,
}

impl Peer {
    /// Whether the peer must drain accepted output without reading more frames.
    pub fn is_bad(&self) -> bool {
        self.bad
    }

    /// Whether the peer has permanently stopped I/O and terminal notification.
    pub fn is_terminal(&self) -> bool {
        self.terminal
    }

    /// Whether accepted frames still await a transport write.
    pub fn has_pending_output(&self) -> bool {
        self.link
            .has_pending_output()
    }

    /// Supplies the credentials captured at admission, using `u32::MAX` for both unavailable IDs.
    /// Corresponds to `proc_get_peer_uid()` and `proc_get_peer_gid()`; no fresh credential query occurs.
    pub fn credential_ids(&self) -> (u32, u32) {
        match self.credentials {
            PeerCredentials::Known {
                uid,
                gid,
            } => (uid, gid),
            PeerCredentials::Unavailable => (u32::MAX, u32::MAX),
        }
    }
}

impl Drop for Peer {
    /// Revokes all cloned send capabilities before the link and its retained frames are dropped.
    fn drop(&mut self) {
        self.sender
            .close();
    }
}

/// A role-owned message target. `None` reports the permanent end of the peer.
/// Names the client-process dispatcher or a server-side client key without retaining its model owner.
pub enum PeerTarget {
    Client,
    ServerClient(ClientKey),
}

/// Whether one write leaves the peer in service or requires terminal notification.
pub enum PeerWrite {
    Continue,
    End,
}

use soma_tmux_ipc::FrameHeader;

impl Peers {
    /// An empty table whose peer links wake the role through `ready`.
    pub fn new(ready: Arc<EndpointReadyQueue>) -> Self {
        let (outbox_tx, outbox_rx) = mpsc::channel();
        Self {
            peers: Vec::new(),
            removed_peers: Vec::new(),
            retired_resources: Vec::new(),
            outbox_tx,
            outbox_rx,
            ready,
        }
    }
    /// Report the IPC peers. What a peer holds -- encoded frames it has not
    /// written, the part of a read it has not decoded, a partial frame, the
    /// descriptors any of them carry -- each carries its own witness, so walking
    /// the peers here would count those twice. Peer sockets belong to the
    /// resource table.
    ///
    /// A driver whose role has not initialized its process owns no
    /// peer list, so it leaves this family unreported rather than claiming a zero. A role with an
    /// empty peer list does report it: zero peers is then a real count.
    #[cfg(soma_internal_resource_probe)]
    pub fn census(&self, census: &mut crate::runtime::census::ResourceCensus) {
        census.cover(crate::runtime::census::OwnerFamily::Peer);
    }

    /// Resolves an active-list peer by its full resource epoch; removed or stale identities yield `None`.
    pub fn peer(&self, id: PeerId) -> Option<&super::Peer> {
        self.peers
            .iter()
            .find(|peer| peer.source == id.0)
    }

    /// Resolves the peer currently occupying an active-list slot; removal swap-fills that slot.
    pub fn peer_id_at(&self, index: usize) -> Option<PeerId> {
        self.peers
            .get(index)
            .map(|peer| PeerId(peer.source))
    }

    /// Snapshots stable identities for operations whose dispatches can remove other peers.
    pub fn peer_ids(&self) -> Vec<PeerId> {
        self.peers
            .iter()
            .map(|peer| PeerId(peer.source))
            .collect()
    }

    /// Returns the server-client identity only while its dispatch target is installed.
    pub fn peer_client(&self, id: PeerId) -> Option<ClientKey> {
        match self
            .peer(id)?
            .dispatch
            .as_ref()
        {
            Some(PeerTarget::ServerClient(client)) => Some(*client),
            _ => None,
        }
    }

    /// Finds the first peer with accepted output, preserving active-list order during shutdown.
    pub fn first_pending_peer(&self) -> Option<&Peer> {
        self.peers
            .iter()
            .find(|peer| peer.has_pending_output())
    }

    /// Exclusively resolves an active-list peer, rejecting absent or stale resource epochs with `None`.
    fn peer_mut(&mut self, id: PeerId) -> Option<&mut Peer> {
        self.peers
            .iter_mut()
            .find(|peer| peer.source == id.0)
    }

    /// Takes the target out before role dispatch; an absent peer has no delivery.
    /// Reentrant dispatch of the same peer violates the taken-target invariant.
    pub fn begin_peer_dispatch(&mut self, id: PeerId) -> Option<PeerTarget> {
        let peer = self.peer_mut(id)?;
        Some(
            peer.dispatch
                .take()
                .expect("peer dispatch is already active"),
        )
    }

    /// Returns the dispatched target only to the same surviving peer epoch.
    pub fn finish_peer_dispatch(&mut self, id: PeerId, target: PeerTarget) {
        if let Some(peer) = self.peer_mut(id) {
            peer.dispatch = Some(target);
        }
    }

    /// Reads once without dispatching frames; a removed peer has no pending read.
    /// EOF and I/O failure remain distinct from an incomplete or unavailable frame.
    pub fn read_peer(&mut self, id: PeerId) -> io::Result<PeerRead> {
        let Some(peer) = self.peer_mut(id) else {
            return Ok(PeerRead::NotReady);
        };
        peer.link
            .read()
    }

    /// Takes one owned frame while input is allowed, retaining partial frames in the link.
    /// A removed, bad or terminal peer yields no frame, not a terminal delivery.
    pub fn next_frame(&mut self, id: PeerId) -> io::Result<Option<PeerMessage>> {
        let Some(peer) = self.peer_mut(id) else {
            return Ok(None);
        };
        if peer.terminal || peer.bad {
            return Ok(None);
        }
        peer.link
            .next_message()
    }

    /// Writes once, requesting an end only when a bad peer's accepted output has drained.
    /// Removed and terminal peers do no I/O; write failures retain their transport error.
    pub fn write_peer(&mut self, id: PeerId) -> io::Result<PeerWrite> {
        let Some(peer) = self.peer_mut(id) else {
            return Ok(PeerWrite::Continue);
        };
        if peer.terminal {
            return Ok(PeerWrite::Continue);
        }
        peer.link
            .write()?;
        if peer.bad
            && !peer
                .link
                .has_pending_output()
        {
            return Ok(PeerWrite::End);
        }
        Ok(PeerWrite::Continue)
    }

    /// Marks a surviving peer terminal and revokes sends before its owner is notified.
    /// Returns whether there is a peer to notify; dispatch itself holds no process borrow.
    pub fn end_peer(&mut self, id: PeerId) -> bool {
        let Some(peer) = self.peer_mut(id) else {
            return false;
        };
        peer.terminal = true;
        peer.sender
            .close();
        true
    }

    /// Transfers an owned startup/connected socket into Tokio, then creates a fused role peer.
    /// Descriptor must be a Unix stream; requires the role runtime. Nonblocking setup or registration
    /// failure is fatal. Port of `proc_add_peer()`'s descriptor entry, with no per-peer task spawned.
    pub fn add_peer_fd(
        &mut self,
        descriptor: OwnedFd,
        dispatch: PeerTarget,
        resources: &mut IoResources,
    ) -> PeerSender {
        let std_stream = StdUnixStream::from(descriptor);
        std_stream
            .set_nonblocking(true)
            .unwrap_or_else(|error| crate::fatal!(error, "set peer nonblocking"));
        let stream = UnixStream::from_std(std_stream)
            .unwrap_or_else(|error| crate::fatal!(error, "register peer stream"));
        let connection = AcceptedConnection::new(stream);
        self.add_peer(connection, dispatch, resources)
    }

    /// Takes an admitted connection into the driver resource table and appends its synchronous peer.
    /// Port of `proc_add_peer()`: retains captured credentials and creates a framing link plus cloned
    /// send capability. Resource registration or socket borrowing failure is fatal; the table keeps
    /// socket ownership while the peer holds its fused link, without a task or separate fd registration.
    pub fn add_peer(
        &mut self,
        connection: AcceptedConnection,
        dispatch: PeerTarget,
        resources: &mut IoResources,
    ) -> PeerSender {
        let (stream, credentials) = connection.into_parts();
        let (resource, source, link) = {
            let resource = resources
                .try_register(UnregisteredResource::Stream(stream), ModelLink::Role)
                .unwrap_or_else(|_| crate::fatal!(io::Error::last_os_error(), "register peer root"));
            let source = resources
                .source(resource)
                .expect("new peer root has no epoch");
            let stream = resources
                .try_borrow_stream(resource)
                .unwrap_or_else(|_| crate::fatal!(io::Error::last_os_error(), "borrow peer root"));
            (resource, source, PeerLink::new(source, stream, &self.ready))
        };
        let sender = PeerSender::new(
            PeerId(source),
            Arc::new(AtomicBool::new(true)),
            self.outbox_tx
                .clone(),
            std::process::id(),
        );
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
        self.peers
            .push(peer);
        sender
    }

    /// Removes a peer from service, revokes sends and requests a turn to retire its deferred allocation.
    /// Port of `proc_remove_peer()`; absent IDs are a no-op. Does not issue terminal dispatch or close
    /// the root inside a callback: peer Drop and socket retirement occur at the next safe point.
    pub fn remove_peer(&mut self, peer_id: PeerId) {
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
            .close();
        // Upstream closes the socket right here. The root can only retire from a
        // turn, so ask for one: the queued service finds the peer gone and the
        // turn's retire step closes it.
        removed
            .link
            .request_service();
        self.removed_peers
            .push(removed);
    }

    /// Marks a peer bad, revokes new sends and schedules service of already queued output.
    /// Port of `proc_kill_peer()`; absent IDs are a no-op. The service path stops reads and reports
    /// terminal `None` once queued frames drain, rather than dropping accepted output immediately.
    pub fn kill_peer(&mut self, peer_id: PeerId) {
        let Some(peer) = self.peer_mut(peer_id) else {
            return;
        };
        peer.bad = true;
        peer.sender
            .close();
        // A bad peer ends from its own service once its output has drained, and
        // one with nothing queued may otherwise never be serviced again.
        peer.link
            .request_service();
    }

    /// Half-closes a surviving peer and revokes sends even if the syscall fails.
    /// Missing or terminal peers do nothing; the caller decides how to notify the owner on failure.
    pub fn shutdown_peer(&mut self, id: PeerId) -> io::Result<()> {
        let Some(peer) = self.peer_mut(id) else { return Ok(()) };
        if peer.terminal {
            return Ok(());
        }
        let half_closed = peer
            .link
            .shutdown_write();
        peer.terminal = true;
        peer.sender
            .close();
        half_closed
    }

    /// Moves accepted frames into live peer write queues in outbox order without invoking dispatch.
    /// Already accepted frames still drain for bad peers; absent or terminal peers drop frames and
    /// their descriptors, as do frames rejected by the transport queue.
    pub fn drain_outbox(&mut self) {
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

    /// Drops deferred peer holds, then tries to close their resource roots.
    /// Must run after dispatch returns. Roots not yet through their close barrier remain in the
    /// retirement list for a later turn; this does not reap child processes.
    pub fn retire_peers(&mut self, resources: &mut IoResources) {
        while let Some(peer) = self
            .removed_peers
            .pop()
        {
            let resource = peer.resource;
            drop(peer);
            if matches!(resources.lifecycle(resource), Ok(ResourceLifecycle::Active)) {
                let _ = resources.begin_quiesce(resource, QuiesceIntent::Close);
            }
            self.retired_resources
                .push(resource);
        }
        let mut retired = std::mem::take(&mut self.retired_resources);
        retired.retain(|&resource| !matches!(resources.finish_quiesce(resource), Ok(QuiesceOutcome::Closed)));
        self.retired_resources = retired;
    }

    /// Accepts version messages or headers whose low peer-ID byte matches the fixed protocol version.
    /// Port of `peer_check_version()`: mismatch queues a version response before marking the peer bad,
    /// then returns false so the rejected frame is never dispatched. The response send may fail.
    pub fn check_version(&mut self, id: PeerId, header: FrameHeader) -> bool {
        if soma_tmux_ipc::version_accepted(header) {
            return true;
        }
        let version = header.version();
        crate::log_debug!("peer {id:?} bad version {version}");
        self.drain_outbox();
        if let Some(peer) = self.peer(id) {
            let _ = peer
                .sender
                .send(&soma_tmux_ipc::message::Version.encode(), None);
        }
        self.drain_outbox();
        self.kill_peer(id);
        false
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
    use crate::runtime::witness::Descriptor;
    use soma_tmux_ipc::{MessageType, PROTOCOL_VERSION};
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
            FrameHeader {
                message_type: u32::from(MessageType::MSG_IDENTIFY_STDIN),
                encoded_len: soma_tmux_ipc::WIRE_HEADER_LEN as u32,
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
    use crate::kernel::client_flags::ClientFlags;
    use crate::kernel::model_key::ClientKey;
    use std::io::{self, Read, Write};
    use std::os::unix::net::UnixStream as StdUnixStream;
    use std::time::Duration;

    use bstr::BString;
    use nix::sys::signal::SigSet;
    use tokio::time::timeout;

    use super::*;
    use crate::app::core::CoreState;
    use crate::app::driver::{RoleDriver, run_role};
    use crate::client::{Client, ClientView};
    use crate::process::Process;
    #[cfg(soma_internal_resource_probe)]
    use crate::runtime::witness::live_counts;
    use crate::server::client_lifecycle::create as create_client;
    use crate::test_support::run_isolated_child;
    use soma_tmux_ipc::{MessageType, PROTOCOL_VERSION, WIRE_HEADER_LEN, message};

    const CHILD_ENV: &str = "SOMA_FUSED_PEER_CHILD";
    const CHILD_TEST: &str = "tmux_transport::peers::fused_peer_tests::fused_peer_child";

    /// Every role installs a signal callback; these turns deliver no signals.
    fn ignore_signal(_: &crate::app::core::CoreState, _: i32, _: &mut crate::app::driver::IoState) {}

    /// Given a local socket, when accepted, then its immutable credentials match the sender.
    fn credentials_are_captured_at_accept(driver: &mut RoleDriver) {
        // Given
        let (stream, _other) = StdUnixStream::pair().expect("credential socket pair");
        stream
            .set_nonblocking(true)
            .expect("nonblocking credential socket");
        let stream = UnixStream::from_std(stream).expect("register credential socket");
        // When
        let (mut io, peers) = driver.io_context_and_peers();
        let peer = peers.add_peer(
            AcceptedConnection::new(stream),
            PeerTarget::Client,
            io.io()
                .resources_mut(),
        );
        // Then
        assert_eq!(
            driver
                .peers_mut()
                .peer(peer.id())
                .expect("accepted peer")
                .credential_ids(),
            (rustix::process::getuid().as_raw(), rustix::process::getgid().as_raw())
        );
        driver
            .peers_mut()
            .remove_peer(peer.id());
        driver.retire_peers();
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

    /// The frame this process sends; tests tell frames apart by type and payload only, not by their meaning.
    pub(super) fn sent(message_type: MessageType, payload: &[u8]) -> Vec<u8> {
        wire(u32::from(message_type), std::process::id(), payload)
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
        let (mut io, peers) = driver.io_context_and_peers();
        let key = create_client(core.server_borrow(), AcceptedConnection::new(stream), peers, io.process_io());
        let client = ClientView::new(core.client_borrow(), key);
        client.retain();
        let peer_id = client
            .read(Client::peer_id)
            .expect("new client has no peer");
        // The test sends server frames through the registered peer's own sender, not the client's.
        let registered = driver
            .peers_mut()
            .peer(peer_id)
            .expect("new client's peer is not registered");
        let peer = registered
            .sender
            .clone();
        let mut io = driver.io_context();
        assert_eq!(
            io.io()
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
            timeout(Duration::from_secs(2), driver.process_turn())
                .await
                .expect("the role made no progress")?;
        }
        panic!("the peer did not get there within bounded turns");
    }

    fn closed(driver: &mut RoleDriver, resource: ResourceId) -> bool {
        let mut io = driver.io_context();
        matches!(
            io.io()
                .resources()
                .lifecycle(resource),
            Ok(ResourceLifecycle::Closed)
        )
    }

    /// Remove `peer` as its owner does outside a dispatch. The removal asks
    /// for a turn of its own, and that turn closes the socket root.
    async fn remove(driver: &mut RoleDriver, peer_id: PeerId) -> io::Result<()> {
        let resource = driver
            .peers_mut()
            .peer(peer_id)
            .expect("test peer disappeared before removal")
            .resource;
        driver
            .peers_mut()
            .remove_peer(peer_id);
        assert!(
            driver
                .peers_mut()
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
        let client = ClientView::new(core.client_borrow(), key);
        let resource = driver
            .peers_mut()
            .peer(peer.id())
            .unwrap()
            .resource;
        other.write_all(
            &[
                wire(u32::from(MessageType::MSG_IDENTIFY_TERMINFO), 0, b"first\0"),
                wire(u32::from(MessageType::MSG_IDENTIFY_TERMINFO), 0, b"second\0"),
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
        other.write_all(&wire(u32::from(MessageType::MSG_IDENTIFY_CLIENTPID), 0, &317_i32.to_ne_bytes()))?;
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
            peer.send(&message::Ready.encode(), None)
                .is_err(),
            "an ended peer took output"
        );
        assert!(
            driver
                .peers_mut()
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
        let client = ClientView::new(core.client_borrow(), key);
        let resource = driver
            .peers_mut()
            .peer(peer.id())
            .expect("test peer disappeared during dispatch")
            .resource;
        other.write_all(
            &[
                wire(u32::from(MessageType::MSG_IDENTIFY_CLIENTPID), 0, b""),
                wire(u32::from(MessageType::MSG_IDENTIFY_CLIENTPID), 0, &111_i32.to_ne_bytes()),
                wire(u32::from(MessageType::MSG_IDENTIFY_CLIENTPID), 0, &222_i32.to_ne_bytes()),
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
        let client = ClientView::new(core.client_borrow(), key);
        let resource = driver
            .peers_mut()
            .peer(peer.id())
            .unwrap()
            .resource;
        assert!(
            peer.send_payload(MessageType::MSG_EXIT, b"bye", None)
                .is_ok()
        );
        driver
            .peers_mut()
            .kill_peer(peer.id());
        assert!(
            peer.send_payload(MessageType::MSG_EXIT, b"late", None)
                .is_err(),
            "a bad peer took output"
        );
        other.write_all(&wire(u32::from(MessageType::MSG_IDENTIFY_CLIENTPID), 0, &111_i32.to_ne_bytes()))?;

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
        assert_eq!(received, sent(MessageType::MSG_EXIT, b"bye"));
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
        let client = ClientView::new(core.client_borrow(), key);
        for payload in [&b"one"[..], b"two"] {
            assert!(
                peer.send_payload(MessageType::MSG_LOCK, payload, None)
                    .is_ok()
            );
        }
        timeout(Duration::from_secs(5), driver.shutdown_peers())
            .await
            .expect("shutdown did not finish")?;

        let mut received = Vec::new();
        other.read_to_end(&mut received)?;
        assert_eq!(
            received,
            [sent(MessageType::MSG_LOCK, b"one"), sent(MessageType::MSG_LOCK, b"two")].concat()
        );

        other.write_all(&wire(u32::from(MessageType::MSG_IDENTIFY_CLIENTPID), 0, &111_i32.to_ne_bytes()))?;
        for _ in 0..4 {
            match timeout(Duration::from_millis(50), driver.process_turn()).await {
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
        crate::server::server_client_lost(core.server_borrow(), key);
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
            let globals = core
                .mux_borrow()
                .globals();
            globals
                .global_options()
                .borrow_mut()
                .set_default(definition, None);
            let mut driver = RoleDriver::start(owner)?;
            #[cfg(soma_internal_resource_probe)]
            let baseline = live_counts();
            credentials_are_captured_at_accept(&mut driver);
            driver.install_process(
                Process::start(b"", b"fused-peer-test", SigSet::empty(), PROTOCOL_VERSION),
                ignore_signal,
            );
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
            *driver.peers_mut() = Peers::new(Arc::default());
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
mod tests {
    use super::*;
    use soma_tmux_ipc::{MessageType, message};

    mod peer_contracts {
        use std::io::Read;
        use std::time::Duration;

        use super::*;
        use crate::app::driver::run_role;

        /// Exercises only transport-owned steps; role orchestration is tested beside the driver.
        #[test]
        fn removed_dispatch_target_is_not_restored_and_retirement_closes_the_root() {
            run_role(|| async {
                let mut process = Peers::new(Arc::default());
                let mut resources = IoResources::default();
                let (stream, mut other) = StdUnixStream::pair().unwrap();
                other
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                let sender = process.add_peer_fd(stream.into(), PeerTarget::Client, &mut resources);
                let resource = process
                    .peer(sender.id())
                    .unwrap()
                    .resource;
                let target = process
                    .begin_peer_dispatch(sender.id())
                    .unwrap();
                assert!(
                    process
                        .peer(sender.id())
                        .unwrap()
                        .dispatch
                        .is_none()
                );
                process.finish_peer_dispatch(sender.id(), target);
                assert!(matches!(
                    process
                        .peer(sender.id())
                        .unwrap()
                        .dispatch,
                    Some(PeerTarget::Client)
                ));

                let target = process
                    .begin_peer_dispatch(sender.id())
                    .unwrap();
                process.remove_peer(sender.id());
                assert!(
                    process
                        .peer(sender.id())
                        .is_none()
                );
                assert!(
                    process.removed_peers[0]
                        .dispatch
                        .is_none()
                );
                assert!(matches!(resources.lifecycle(resource), Ok(ResourceLifecycle::Active)));
                process.finish_peer_dispatch(sender.id(), target);
                assert!(
                    process.removed_peers[0]
                        .dispatch
                        .is_none(),
                    "restored a removed target"
                );
                assert!(
                    process
                        .next_frame(sender.id())
                        .unwrap()
                        .is_none()
                );
                assert!(
                    sender
                        .send(&message::IdentifyDone.encode(), None)
                        .is_err()
                );

                process.retire_peers(&mut resources);
                assert!(
                    process
                        .removed_peers
                        .is_empty()
                );
                assert!(
                    process
                        .retired_resources
                        .is_empty()
                );
                assert!(matches!(resources.lifecycle(resource), Ok(ResourceLifecycle::Closed)));
                assert_eq!(
                    other
                        .read(&mut [0])
                        .unwrap(),
                    0
                );
            })
            .unwrap();
        }

        #[test]
        fn write_failure_preserves_output_until_explicit_terminal_retirement() {
            run_role(|| async {
                let mut process = Peers::new(Arc::default());
                let mut resources = IoResources::default();
                let (stream, other) = StdUnixStream::pair().unwrap();
                stream
                    .set_nonblocking(true)
                    .unwrap();
                let stream = UnixStream::from_std(stream).unwrap();
                stream
                    .writable()
                    .await
                    .unwrap();
                let sender =
                    process.add_peer(AcceptedConnection::new(stream), PeerTarget::Client, &mut resources);
                rustix::net::shutdown(&other, rustix::net::Shutdown::Read).unwrap();
                sender
                    .send_payload(MessageType::MSG_IDENTIFY_DONE, b"write-error", None)
                    .unwrap();
                process.drain_outbox();
                let error = match process.write_peer(sender.id()) {
                    Err(error) => error,
                    Ok(_) => panic!("write to a half-closed socket succeeded"),
                };
                assert_eq!(error.raw_os_error(), Some(rustix::io::Errno::PIPE.raw_os_error()));
                assert!(
                    process
                        .peer(sender.id())
                        .unwrap()
                        .has_pending_output()
                );
                assert!(process.end_peer(sender.id()));
                assert!(
                    process
                        .peer(sender.id())
                        .unwrap()
                        .is_terminal()
                );
                assert!(matches!(process.write_peer(sender.id()), Ok(PeerWrite::Continue)));
                assert!(
                    process
                        .peer(sender.id())
                        .unwrap()
                        .has_pending_output()
                );
                assert!(
                    sender
                        .send(&message::IdentifyDone.encode(), None)
                        .is_err()
                );
                process.remove_peer(sender.id());
                process.retire_peers(&mut resources);
            })
            .unwrap();
        }
    }

    mod outbox {
        use std::io::{Read, Write};
        use std::os::fd::AsRawFd;
        use std::time::Duration;

        use super::*;
        use crate::app::driver::{RoleDriver, run_role};
        use crate::test_support::run_isolated_child;
        use soma_tmux_ipc::{MAX_IMSGSIZE, WIRE_HEADER_LEN};

        /// Given an old-version header, when rejected, then the actual peer receives an empty version response.
        #[test]
        fn version_mismatch_sends_an_exact_empty_frame() {
            run_case("version_mismatch_sends_an_exact_empty_frame", |driver, sender, other| {
                // Given
                let header = FrameHeader {
                    message_type: 106,
                    encoded_len: 16,
                    peer_id: 7,
                    process_id: 0,
                };

                // When
                let process = driver.peers_mut();
                assert!(!process.check_version(sender.id(), header));
                assert!(matches!(process.write_peer(sender.id()), Ok(PeerWrite::End)));
                let mut received = [0; 16];
                other
                    .read_exact(&mut received)
                    .unwrap();

                // Then
                let expected = [12_u32, 16, 8, std::process::id()]
                    .map(u32::to_ne_bytes)
                    .concat();
                assert_eq!(received.as_slice(), expected, "version mismatch response frame");
            });
        }

        /// Given a live peer, when a frame is sent and versions are checked, then wire version eight uses its low byte.
        #[test]
        fn protocol_eight_is_sent_and_checked_in_the_low_byte() {
            run_case("protocol_eight_is_sent_and_checked_in_the_low_byte", |driver, sender, other| {
                // Given
                let header = FrameHeader {
                    message_type: u32::from(MessageType::MSG_IDENTIFY_DONE),
                    encoded_len: 0,
                    peer_id: 0x0108,
                    process_id: 0,
                };
                // When / Then
                assert!(
                    driver
                        .peers_mut()
                        .check_version(sender.id(), header),
                    "high version bits were checked"
                );
                assert!(
                    sender
                        .send(&message::IdentifyDone.encode(), None)
                        .is_ok()
                );
                let process = driver.peers_mut();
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

                let mismatch = FrameHeader {
                    peer_id: 7,
                    ..header
                };
                assert!(
                    driver
                        .peers_mut()
                        .check_version(
                            sender.id(),
                            FrameHeader {
                                message_type: u32::from(MessageType::MSG_VERSION),
                                ..mismatch
                            },
                        ),
                    "mismatch responses must be accepted"
                );
                assert!(
                    !driver
                        .peers_mut()
                        .check_version(sender.id(), mismatch),
                    "old version was accepted"
                );
                assert!(
                    sender
                        .send(&message::IdentifyDone.encode(), None)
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
                    .peers_mut()
                    .kill_peer(peer.id());
                let returned = peer
                    .send_payload(MessageType::MSG_EXIT, b"late", Some(descriptor))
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
                    .send_payload(MessageType::MSG_EXIT, &payload, Some(descriptor))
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
                for (sender, kind, payload) in [
                    (&first, MessageType::MSG_EXIT, b"one"),
                    (&second, MessageType::MSG_LOCK, b"two"),
                    (&first, MessageType::MSG_EXIT, b"end"),
                ] {
                    assert!(
                        sender
                            .send_payload(kind, payload, None)
                            .is_ok()
                    );
                }
                let process = driver.peers_mut();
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
                    fused_peer_tests::sent(MessageType::MSG_EXIT, b"one"),
                    fused_peer_tests::sent(MessageType::MSG_LOCK, b"two"),
                    fused_peer_tests::sent(MessageType::MSG_EXIT, b"end"),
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
                run_isolated_child(ENV, &format!("tmux_transport::peers::tests::outbox::{name}"));
                return;
            }
            run_role(|| async {
                let mut driver = RoleDriver::start(crate::app::core::test_support::test_core()).unwrap();
                *driver.peers_mut() = Peers::new(Arc::default());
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
                let (mut io, peers) = driver.io_context_and_peers();
                let peer = peers.add_peer(
                    AcceptedConnection::new(stream),
                    PeerTarget::Client,
                    io.io()
                        .resources_mut(),
                );
                let id = peer.id();
                check(&mut driver, peer, &mut other);
                driver
                    .peers_mut()
                    .remove_peer(id);
                driver.retire_peers();
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }
}
