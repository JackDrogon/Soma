use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream as StdUnixStream;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, mpsc};
use std::{error, fmt, io, mem, process};

use soma_runtime::flow::write_protocol::ResourceEpoch;
use soma_runtime::identity::ResourceId;
use soma_runtime::io_resources::io_resources::{IoResources, UnregisteredResource};
use soma_runtime::io_resources::lifecycle::{QuiesceIntent, QuiesceOutcome, ResourceLifecycle};
use soma_runtime::native_endpoint::endpoint_ready_queue::EndpointReadyQueue;
use soma_tmux_ipc::message;
use tokio::net::UnixStream;

use super::peer_sender::PeerSender;
use crate::accepted_connection::{AcceptedConnection, PeerCredentials};
use crate::peer_link::{PeerLink, PeerRead};
use crate::peer_message::PeerMessage;

/// Process-local identity for a peer owned by [`Peers`].
/// Contains a resource generation and I/O epoch, not an OS PID, descriptor number or public client ID.
///
/// # Examples
///
/// ```
/// use soma_tmux_transport::peers::{PeerId, Peers};
/// # let runtime = soma_runtime::runtime_startup::build_current_thread()?;
/// # let _entered = runtime.enter();
/// # let mut resources = soma_runtime::io_resources::io_resources::IoResources::default();
/// # let mut peers = Peers::new(std::sync::Arc::default());
/// # let (ours, _theirs) = std::os::unix::net::UnixStream::pair()?;
/// # let sender = peers.add_peer_fd(ours.into(), &mut resources)?;
/// let id: PeerId = sender.id();
/// let cloned_sender = sender.clone();
/// assert_eq!(id, cloned_sender.id());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PeerId(ResourceEpoch);

impl PeerId {
    /// Identifies the peer belonging to a registered resource epoch.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_transport::peers::{PeerId, Peers};
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread()?;
    /// # let _entered = runtime.enter();
    /// # let mut resources = soma_runtime::io_resources::io_resources::IoResources::default();
    /// # let mut peers = Peers::new(std::sync::Arc::default());
    /// # let (ours, _theirs) = std::os::unix::net::UnixStream::pair()?;
    /// # let sender = peers.add_peer_fd(ours.into(), &mut resources)?;
    /// let resource = peers
    ///     .peer(sender.id())
    ///     .unwrap()
    ///     .resource();
    /// let epoch = resources
    ///     .source(resource)
    ///     .unwrap();
    /// assert_eq!(PeerId::new(epoch), sender.id());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn new(epoch: ResourceEpoch) -> Self {
        Self(epoch)
    }

    /// Names the peer's registered resource independently of where its state is stored.
    pub(super) fn resource(self) -> ResourceId {
        self.0
            .resource()
    }
}

/// The role's peer table, upstream `struct tmuxproc`'s peer list: active peers, peers removed during dispatch, roots awaiting
/// retirement, and the outbox that lets dispatch queue frames without borrowing the table.
/// It does not know whom a peer's frames go to: the owner that keeps the peer's [`PeerSender`] decides.
///
/// # Examples
///
/// ```
/// use soma_tmux_transport::peers::Peers;
/// # let runtime = soma_runtime::runtime_startup::build_current_thread()?;
/// # let _entered = runtime.enter();
/// let mut resources = soma_runtime::io_resources::io_resources::IoResources::default();
/// let mut peers = Peers::new(std::sync::Arc::default());
/// let (ours, _theirs) = std::os::unix::net::UnixStream::pair()?;
/// let sender = peers.add_peer_fd(ours.into(), &mut resources)?;
/// assert_eq!(peers.peer_ids(), vec![sender.id()]);
///
/// peers.remove_peer(sender.id());
/// peers.retire_peers(&mut resources);
/// assert!(
///     peers
///         .peer_ids()
///         .is_empty()
/// );
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct Peers {
    peers: Vec<Peer>,
    removed_peers: Vec<Peer>,
    retired_resources: Vec<ResourceId>,
    outbox_tx: mpsc::Sender<(PeerId, PeerMessage)>,
    outbox_rx: mpsc::Receiver<(PeerId, PeerMessage)>,
    ready: Arc<EndpointReadyQueue>,
}

/// Role-owned IPC connection state, mirroring upstream `struct tmuxpeer`.
/// Owns credentials and framing buffers while its `PeerLink` holds the socket root.
/// The resource table owns that root; removal defers peer Drop and root retirement until dispatch returns.
/// Bad peers stop accepting input/output but drain already queued frames before terminal notification.
///
/// # Examples
///
/// ```
/// use soma_tmux_transport::peers::{Peer, Peers};
/// # let runtime = soma_runtime::runtime_startup::build_current_thread()?;
/// # let _entered = runtime.enter();
/// # let mut resources = soma_runtime::io_resources::io_resources::IoResources::default();
/// # let mut peers = Peers::new(std::sync::Arc::default());
/// # let (ours, _theirs) = std::os::unix::net::UnixStream::pair()?;
/// # let sender = peers.add_peer_fd(ours.into(), &mut resources)?;
/// let peer: &Peer = peers
///     .peer(sender.id())
///     .unwrap();
/// assert!(!peer.is_bad());
/// assert!(!peer.is_terminal());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct Peer {
    credentials: PeerCredentials,
    bad: bool,
    resource: ResourceId,
    source: ResourceEpoch,
    link: PeerLink,
    /// No more I/O or dispatches after ending or shutdown.
    terminal: bool,
    sender: PeerSender,
}

impl Peer {
    /// Whether the peer must drain accepted output without reading more frames.
    ///
    /// # Examples
    ///
    /// ```
    /// # use soma_tmux_transport::peers::Peers;
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread()?;
    /// # let _entered = runtime.enter();
    /// # let mut resources = soma_runtime::io_resources::io_resources::IoResources::default();
    /// # let mut peers = Peers::new(std::sync::Arc::default());
    /// # let (ours, _theirs) = std::os::unix::net::UnixStream::pair()?;
    /// # let sender = peers.add_peer_fd(ours.into(), &mut resources)?;
    /// assert!(
    ///     !peers
    ///         .peer(sender.id())
    ///         .unwrap()
    ///         .is_bad()
    /// );
    /// peers.kill_peer(sender.id());
    /// let peer = peers
    ///     .peer(sender.id())
    ///     .unwrap();
    /// assert!(peer.is_bad());
    /// assert!(!peer.is_terminal());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn is_bad(&self) -> bool {
        self.bad
    }

    /// Whether the peer has permanently stopped I/O and terminal notification.
    ///
    /// # Examples
    ///
    /// ```
    /// # use soma_tmux_transport::peers::Peers;
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread()?;
    /// # let _entered = runtime.enter();
    /// # let mut resources = soma_runtime::io_resources::io_resources::IoResources::default();
    /// # let mut peers = Peers::new(std::sync::Arc::default());
    /// # let (ours, _theirs) = std::os::unix::net::UnixStream::pair()?;
    /// # let sender = peers.add_peer_fd(ours.into(), &mut resources)?;
    /// assert!(
    ///     !peers
    ///         .peer(sender.id())
    ///         .unwrap()
    ///         .is_terminal()
    /// );
    /// assert!(peers.end_peer(sender.id()));
    /// assert!(
    ///     peers
    ///         .peer(sender.id())
    ///         .unwrap()
    ///         .is_terminal()
    /// );
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn is_terminal(&self) -> bool {
        self.terminal
    }

    /// The resource root that holds this peer's socket; it closes once the peer is removed and retired.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::io_resources::lifecycle::ResourceLifecycle;
    /// # use soma_tmux_transport::peers::Peers;
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread()?;
    /// # let _entered = runtime.enter();
    /// # let mut resources = soma_runtime::io_resources::io_resources::IoResources::default();
    /// # let mut peers = Peers::new(std::sync::Arc::default());
    /// # let (ours, _theirs) = std::os::unix::net::UnixStream::pair()?;
    /// # let sender = peers.add_peer_fd(ours.into(), &mut resources)?;
    /// let resource = peers
    ///     .peer(sender.id())
    ///     .unwrap()
    ///     .resource();
    /// assert!(matches!(resources.lifecycle(resource), Ok(ResourceLifecycle::Active)));
    /// peers.remove_peer(sender.id());
    /// peers.retire_peers(&mut resources);
    /// assert!(matches!(resources.lifecycle(resource), Ok(ResourceLifecycle::Closed)));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn resource(&self) -> ResourceId {
        self.resource
    }

    /// Whether accepted frames still await a transport write.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message;
    /// # use soma_tmux_transport::peers::Peers;
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread()?;
    /// # let _entered = runtime.enter();
    /// # let mut resources = soma_runtime::io_resources::io_resources::IoResources::default();
    /// # let mut peers = Peers::new(std::sync::Arc::default());
    /// # let (ours, _theirs) = std::os::unix::net::UnixStream::pair()?;
    /// # let sender = peers.add_peer_fd(ours.into(), &mut resources)?;
    /// assert!(
    ///     !peers
    ///         .peer(sender.id())
    ///         .unwrap()
    ///         .has_pending_output()
    /// );
    /// sender
    ///     .send(&message::lifecycle::Version.encode(), None)
    ///     .unwrap();
    /// peers.drain_outbox();
    /// assert!(
    ///     peers
    ///         .peer(sender.id())
    ///         .unwrap()
    ///         .has_pending_output()
    /// );
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn has_pending_output(&self) -> bool {
        self.link
            .has_pending_output()
    }

    /// Supplies the credentials captured at admission, using `u32::MAX` for both unavailable IDs.
    /// Corresponds to `proc_get_peer_uid()` and `proc_get_peer_gid()`; no fresh credential query occurs.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_transport::accepted_connection::AcceptedConnection;
    /// use soma_tmux_transport::peers::Peers;
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread()?;
    /// # let _entered = runtime.enter();
    /// # let mut resources = soma_runtime::io_resources::io_resources::IoResources::default();
    /// # let mut peers = Peers::new(std::sync::Arc::default());
    /// # let (ours, _theirs) = std::os::unix::net::UnixStream::pair()?;
    /// # ours.set_nonblocking(true)?;
    /// # let stream = tokio::net::UnixStream::from_std(ours)?;
    /// let credentials = stream.peer_cred()?;
    /// let sender = peers.add_peer(AcceptedConnection::new(stream), &mut resources);
    /// let peer = peers
    ///     .peer(sender.id())
    ///     .unwrap();
    /// assert_eq!(peer.credential_ids(), (credentials.uid(), credentials.gid()));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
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

/// Whether one write leaves the peer in service or requires terminal notification.
///
/// # Examples
///
/// ```
/// use soma_tmux_transport::peers::{PeerWrite, Peers};
/// # let runtime = soma_runtime::runtime_startup::build_current_thread()?;
/// # let _entered = runtime.enter();
/// # let mut resources = soma_runtime::io_resources::io_resources::IoResources::default();
/// # let mut peers = Peers::new(std::sync::Arc::default());
/// # let (ours, _theirs) = std::os::unix::net::UnixStream::pair()?;
/// # let sender = peers.add_peer_fd(ours.into(), &mut resources)?;
/// assert!(matches!(peers.write_peer(sender.id())?, PeerWrite::Continue));
/// peers.kill_peer(sender.id());
/// assert!(matches!(peers.write_peer(sender.id())?, PeerWrite::End));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub enum PeerWrite {
    /// No terminal notification is due; the peer remains available for later I/O.
    Continue,
    /// A bad peer has drained its pending output and now requires terminal notification.
    End,
}

/// A raw socket could not become a peer; upstream treats both failures as fatal.
///
/// # Examples
///
/// ```
/// use std::io;
///
/// use soma_tmux_transport::peers::AddPeerError;
///
/// let error = AddPeerError::Register(io::Error::from(io::ErrorKind::Other));
/// assert_eq!(error.step(), "register peer stream");
/// assert!(std::error::Error::source(&error).is_some());
/// assert_eq!(
///     error
///         .into_io_error()
///         .kind(),
///     io::ErrorKind::Other
/// );
/// ```
#[derive(Debug)]
pub enum AddPeerError {
    /// Making the socket nonblocking failed.
    Nonblocking(io::Error),
    /// Registering the socket with the Tokio reactor failed.
    Register(io::Error),
}

impl AddPeerError {
    /// The failed step as the fatal message names it.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::io;
    ///
    /// use soma_tmux_transport::peers::AddPeerError;
    ///
    /// let nonblocking = AddPeerError::Nonblocking(io::Error::from(io::ErrorKind::PermissionDenied));
    /// let register = AddPeerError::Register(io::Error::from(io::ErrorKind::Other));
    /// assert_eq!(nonblocking.step(), "set peer nonblocking");
    /// assert_eq!(register.step(), "register peer stream");
    /// ```
    pub fn step(&self) -> &'static str {
        match self {
            Self::Nonblocking(_) => "set peer nonblocking",
            Self::Register(_) => "register peer stream",
        }
    }

    /// The OS error behind the failed step.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::io;
    ///
    /// use soma_tmux_transport::peers::AddPeerError;
    ///
    /// let error =
    ///     AddPeerError::Nonblocking(io::Error::new(io::ErrorKind::PermissionDenied, "denied"));
    /// let original = error.into_io_error();
    /// assert_eq!(original.kind(), io::ErrorKind::PermissionDenied);
    /// assert_eq!(original.to_string(), "denied");
    /// ```
    pub fn into_io_error(self) -> io::Error {
        match self {
            Self::Nonblocking(error) | Self::Register(error) => error,
        }
    }
}

impl fmt::Display for AddPeerError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (Self::Nonblocking(error) | Self::Register(error)) = self;
        write!(formatter, "{}: {error}", self.step())
    }
}

impl error::Error for AddPeerError {
    fn source(&self) -> Option<&(dyn error::Error + 'static)> {
        let (Self::Nonblocking(error) | Self::Register(error)) = self;
        Some(error)
    }
}

use soma_tmux_ipc::frame::FrameHeader;

impl Peers {
    /// An empty table whose peer links wake the role through `ready`.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_transport::peers::Peers;
    ///
    /// let peers = Peers::new(std::sync::Arc::default());
    /// assert!(
    ///     peers
    ///         .peer_ids()
    ///         .is_empty()
    /// );
    /// assert!(
    ///     peers
    ///         .first_pending_peer()
    ///         .is_none()
    /// );
    /// ```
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
    /// IPC peers: unwritten frames, undecoded reads and the descriptors they
    /// carry. Each carries its own witness, so the family only declares.
    ///
    /// # Examples
    ///
    /// ```ignore
    /// // Exists only under --cfg soma_internal_resource_probe, which doctests do not set.
    /// use soma_runtime::census::resource_census::OwnerFamily;
    /// use soma_tmux_transport::peers::Peers;
    ///
    /// assert_eq!(Peers::CENSUS_FAMILY, OwnerFamily::new("peer"));
    /// ```
    #[cfg(soma_internal_resource_probe)]
    pub const CENSUS_FAMILY: soma_runtime::census::resource_census::OwnerFamily =
        soma_runtime::census::resource_census::OwnerFamily::new("peer");

    /// Report the IPC peers. What a peer holds -- encoded frames it has not
    /// written, the part of a read it has not decoded, a partial frame, the
    /// descriptors any of them carry -- each carries its own witness, so walking
    /// the peers here would count those twice. Peer sockets belong to the
    /// resource table.
    ///
    /// A driver whose role has not initialized its process owns no
    /// peer list, so it leaves this family unreported rather than claiming a zero. A role with an
    /// empty peer list does report it: zero peers is then a real count.
    ///
    /// # Examples
    ///
    /// ```ignore
    /// // Exists only under --cfg soma_internal_resource_probe, which doctests do not set.
    /// use soma_runtime::census::resource_census::ResourceCensus;
    /// use soma_tmux_transport::peers::Peers;
    ///
    /// let peers = Peers::new(std::sync::Arc::default());
    /// let mut census = ResourceCensus::new(&[Peers::CENSUS_FAMILY]);
    /// peers.census(&mut census);
    /// let snapshot = census.finish();
    /// assert_eq!(snapshot.reported, 1);
    /// assert_eq!(snapshot.faults, 0);
    /// ```
    #[cfg(soma_internal_resource_probe)]
    pub fn census(&self, census: &mut soma_runtime::census::resource_census::ResourceCensus) {
        census.cover(Self::CENSUS_FAMILY);
    }

    /// Resolves an active-list peer by its full resource epoch; removed or stale identities yield `None`.
    ///
    /// # Examples
    ///
    /// ```
    /// # use soma_tmux_transport::peers::Peers;
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread()?;
    /// # let _entered = runtime.enter();
    /// # let mut resources = soma_runtime::io_resources::io_resources::IoResources::default();
    /// # let mut peers = Peers::new(std::sync::Arc::default());
    /// # let (ours, _theirs) = std::os::unix::net::UnixStream::pair()?;
    /// # let sender = peers.add_peer_fd(ours.into(), &mut resources)?;
    /// let id = sender.id();
    /// assert!(
    ///     peers
    ///         .peer(id)
    ///         .is_some()
    /// );
    /// peers.remove_peer(id);
    /// assert!(
    ///     peers
    ///         .peer(id)
    ///         .is_none()
    /// );
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn peer(&self, id: PeerId) -> Option<&Peer> {
        self.peers
            .iter()
            .find(|peer| peer.source == id.0)
    }

    /// Resolves the peer currently occupying an active-list slot; removal swap-fills that slot.
    ///
    /// # Examples
    ///
    /// ```
    /// # use soma_tmux_transport::peers::Peers;
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread()?;
    /// # let _entered = runtime.enter();
    /// # let mut resources = soma_runtime::io_resources::io_resources::IoResources::default();
    /// # let mut peers = Peers::new(std::sync::Arc::default());
    /// # let (first_socket, _first_other) = std::os::unix::net::UnixStream::pair()?;
    /// # let (second_socket, _second_other) = std::os::unix::net::UnixStream::pair()?;
    /// # let first = peers.add_peer_fd(first_socket.into(), &mut resources)?;
    /// # let second = peers.add_peer_fd(second_socket.into(), &mut resources)?;
    /// assert_eq!(peers.peer_id_at(0), Some(first.id()));
    /// assert_eq!(peers.peer_id_at(1), Some(second.id()));
    /// assert_eq!(peers.peer_id_at(2), None);
    /// peers.remove_peer(first.id());
    /// assert_eq!(peers.peer_id_at(0), Some(second.id()));
    /// assert_eq!(peers.peer_id_at(1), None);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn peer_id_at(&self, index: usize) -> Option<PeerId> {
        self.peers
            .get(index)
            .map(|peer| PeerId(peer.source))
    }

    /// Snapshots stable identities for operations whose dispatches can remove other peers.
    ///
    /// # Examples
    ///
    /// ```
    /// # use soma_tmux_transport::peers::Peers;
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread()?;
    /// # let _entered = runtime.enter();
    /// # let mut resources = soma_runtime::io_resources::io_resources::IoResources::default();
    /// # let mut peers = Peers::new(std::sync::Arc::default());
    /// # let (ours, _theirs) = std::os::unix::net::UnixStream::pair()?;
    /// # let sender = peers.add_peer_fd(ours.into(), &mut resources)?;
    /// let snapshot = peers.peer_ids();
    /// peers.remove_peer(sender.id());
    /// assert_eq!(snapshot, vec![sender.id()]);
    /// assert!(
    ///     peers
    ///         .peer_ids()
    ///         .is_empty()
    /// );
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn peer_ids(&self) -> Vec<PeerId> {
        self.peers
            .iter()
            .map(|peer| PeerId(peer.source))
            .collect()
    }

    /// Finds the first peer with accepted output, preserving active-list order during shutdown.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message;
    /// # use soma_tmux_transport::peers::Peers;
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread()?;
    /// # let _entered = runtime.enter();
    /// # let mut resources = soma_runtime::io_resources::io_resources::IoResources::default();
    /// # let mut peers = Peers::new(std::sync::Arc::default());
    /// # let (first_socket, _first_other) = std::os::unix::net::UnixStream::pair()?;
    /// # let (second_socket, _second_other) = std::os::unix::net::UnixStream::pair()?;
    /// # let first = peers.add_peer_fd(first_socket.into(), &mut resources)?;
    /// # let second = peers.add_peer_fd(second_socket.into(), &mut resources)?;
    /// assert!(
    ///     peers
    ///         .first_pending_peer()
    ///         .is_none()
    /// );
    /// second
    ///     .send(&message::lifecycle::Version.encode(), None)
    ///     .unwrap();
    /// peers.drain_outbox();
    /// let pending = peers
    ///     .first_pending_peer()
    ///     .unwrap();
    /// assert_eq!(
    ///     pending.resource(),
    ///     peers
    ///         .peer(second.id())
    ///         .unwrap()
    ///         .resource()
    /// );
    ///
    /// first
    ///     .send(&message::lifecycle::Version.encode(), None)
    ///     .unwrap();
    /// peers.drain_outbox();
    /// let pending = peers
    ///     .first_pending_peer()
    ///     .unwrap();
    /// assert_eq!(
    ///     pending.resource(),
    ///     peers
    ///         .peer(first.id())
    ///         .unwrap()
    ///         .resource()
    /// );
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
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

    /// Reads once without dispatching frames; a removed peer has no pending read.
    /// EOF and I/O failure remain distinct from an incomplete or unavailable frame.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_transport::peer_link::PeerRead;
    /// use soma_tmux_transport::peers::Peers;
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread()?;
    /// # let _entered = runtime.enter();
    /// # let mut resources = soma_runtime::io_resources::io_resources::IoResources::default();
    /// # let mut peers = Peers::new(std::sync::Arc::default());
    /// # let (ours, _theirs) = std::os::unix::net::UnixStream::pair()?;
    /// # let sender = peers.add_peer_fd(ours.into(), &mut resources)?;
    /// // An idle socket is not EOF, and no frame is ready to dispatch.
    /// assert_eq!(peers.read_peer(sender.id())?, PeerRead::NotReady);
    /// assert!(
    ///     peers
    ///         .next_frame(sender.id())?
    ///         .is_none()
    /// );
    /// peers.remove_peer(sender.id());
    /// assert_eq!(peers.read_peer(sender.id())?, PeerRead::NotReady);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn read_peer(&mut self, id: PeerId) -> io::Result<PeerRead> {
        let Some(peer) = self.peer_mut(id) else {
            return Ok(PeerRead::NotReady);
        };
        peer.link
            .read()
    }

    /// Takes one owned frame while input is allowed, retaining partial frames in the link.
    /// A removed, bad or terminal peer yields no frame, not a terminal delivery.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::frame::FrameHeader;
    /// use soma_tmux_ipc::message;
    /// use soma_tmux_ipc::message_type::MessageType;
    /// use soma_tmux_transport::accepted_connection::AcceptedConnection;
    /// use soma_tmux_transport::peer_link::PeerRead;
    /// use soma_tmux_transport::peers::Peers;
    /// # use std::io::Write;
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread()?;
    /// # runtime.block_on(async {
    /// # let mut resources = soma_runtime::io_resources::io_resources::IoResources::default();
    /// # let mut peers = Peers::new(std::sync::Arc::default());
    /// # let (ours, mut theirs) = std::os::unix::net::UnixStream::pair()?;
    /// # ours.set_nonblocking(true)?;
    /// # let stream = tokio::net::UnixStream::from_std(ours)?;
    /// # let outgoing = message::lifecycle::Version.encode();
    /// # let header = FrameHeader::outgoing(outgoing.message_type(), 0);
    /// # theirs.write_all(&header.encode(outgoing.payload().len(), false))?;
    /// # theirs.write_all(outgoing.payload())?;
    /// # stream.readable().await?;
    /// # let sender = peers.add_peer(AcceptedConnection::new(stream), &mut resources);
    /// assert_eq!(peers.read_peer(sender.id())?, PeerRead::Received);
    /// let frame = peers
    ///     .next_frame(sender.id())?
    ///     .unwrap();
    /// assert_eq!(
    ///     frame
    ///         .header()
    ///         .message_type,
    ///     u32::from(MessageType::MSG_VERSION)
    /// );
    /// assert!(
    ///     frame
    ///         .payload()
    ///         .is_empty()
    /// );
    /// assert!(
    ///     peers
    ///         .next_frame(sender.id())?
    ///         .is_none()
    /// );
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// # })?;
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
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
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message;
    /// use soma_tmux_transport::accepted_connection::AcceptedConnection;
    /// use soma_tmux_transport::peers::{PeerWrite, Peers};
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread()?;
    /// # runtime.block_on(async {
    /// # let mut resources = soma_runtime::io_resources::io_resources::IoResources::default();
    /// # let mut peers = Peers::new(std::sync::Arc::default());
    /// # let (ours, _theirs) = std::os::unix::net::UnixStream::pair()?;
    /// # ours.set_nonblocking(true)?;
    /// # let stream = tokio::net::UnixStream::from_std(ours)?;
    /// # stream.writable().await?;
    /// # let sender = peers.add_peer(AcceptedConnection::new(stream), &mut resources);
    /// sender
    ///     .send(&message::lifecycle::Version.encode(), None)
    ///     .unwrap();
    /// peers.drain_outbox();
    /// assert!(matches!(peers.write_peer(sender.id())?, PeerWrite::Continue));
    /// assert!(
    ///     !peers
    ///         .peer(sender.id())
    ///         .unwrap()
    ///         .has_pending_output()
    /// );
    /// peers.kill_peer(sender.id());
    /// assert!(matches!(peers.write_peer(sender.id())?, PeerWrite::End));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// # })?;
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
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
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message;
    /// # use soma_tmux_transport::peers::Peers;
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread()?;
    /// # let _entered = runtime.enter();
    /// # let mut resources = soma_runtime::io_resources::io_resources::IoResources::default();
    /// # let mut peers = Peers::new(std::sync::Arc::default());
    /// # let (ours, _theirs) = std::os::unix::net::UnixStream::pair()?;
    /// # let sender = peers.add_peer_fd(ours.into(), &mut resources)?;
    /// assert!(peers.end_peer(sender.id()));
    /// assert!(
    ///     peers
    ///         .peer(sender.id())
    ///         .unwrap()
    ///         .is_terminal()
    /// );
    /// assert!(
    ///     sender
    ///         .send(&message::lifecycle::Version.encode(), None)
    ///         .is_err()
    /// );
    /// peers.remove_peer(sender.id());
    /// assert!(!peers.end_peer(sender.id()));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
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
    /// Descriptor must be a Unix stream; requires the role runtime. Port of `proc_add_peer()`'s descriptor entry,
    /// with no per-peer task spawned.
    ///
    /// # Errors
    /// Making the socket nonblocking or registering it with the reactor fails; upstream treats both as fatal, and
    /// the caller decides.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_transport::peers::Peers;
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread()?;
    /// # let _entered = runtime.enter();
    /// # let mut resources = soma_runtime::io_resources::io_resources::IoResources::default();
    /// # let mut peers = Peers::new(std::sync::Arc::default());
    /// let (ours, _theirs) = std::os::unix::net::UnixStream::pair()?;
    /// let sender = peers.add_peer_fd(ours.into(), &mut resources)?;
    /// assert!(
    ///     peers
    ///         .peer(sender.id())
    ///         .is_some()
    /// );
    /// assert_eq!(peers.peer_ids(), vec![sender.id()]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn add_peer_fd(
        &mut self,
        descriptor: OwnedFd,
        resources: &mut IoResources,
    ) -> Result<PeerSender, AddPeerError> {
        let std_stream = StdUnixStream::from(descriptor);
        std_stream
            .set_nonblocking(true)
            .map_err(AddPeerError::Nonblocking)?;
        let stream = UnixStream::from_std(std_stream).map_err(AddPeerError::Register)?;
        Ok(self.add_peer(AcceptedConnection::new(stream), resources))
    }

    /// Takes an admitted connection into the driver resource table and appends its synchronous peer.
    /// Port of `proc_add_peer()`: retains captured credentials and creates a framing link plus cloned
    /// send capability. The table keeps socket ownership while the peer holds its fused link, without a task or
    /// separate fd registration. Whom the peer's frames go to is the business of the owner that keeps the sender.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_transport::accepted_connection::AcceptedConnection;
    /// use soma_tmux_transport::peers::Peers;
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread()?;
    /// # let _entered = runtime.enter();
    /// # let mut resources = soma_runtime::io_resources::io_resources::IoResources::default();
    /// # let mut peers = Peers::new(std::sync::Arc::default());
    /// let (ours, _theirs) = std::os::unix::net::UnixStream::pair()?;
    /// ours.set_nonblocking(true)?;
    /// let stream = tokio::net::UnixStream::from_std(ours)?;
    /// let sender = peers.add_peer(AcceptedConnection::new(stream), &mut resources);
    /// assert_eq!(peers.peer_id_at(0), Some(sender.id()));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn add_peer(&mut self, connection: AcceptedConnection, resources: &mut IoResources) -> PeerSender {
        let (stream, credentials) = connection.into_parts();
        let (resource, source, link) = {
            // Only raw descriptors are classified at admission; a Tokio stream always registers, as an active root
            // that nothing else has borrowed yet.
            let resource = resources
                .try_register(UnregisteredResource::Stream(stream))
                .expect("a stream root is admitted without classification");
            let source = resources
                .source(resource)
                .expect("new peer root has no epoch");
            let stream = resources
                .try_borrow_stream(resource)
                .expect("a new active stream root lends its stream");
            (resource, source, PeerLink::new(source, stream, &self.ready))
        };
        let sender = PeerSender::new(
            PeerId(source),
            Arc::new(AtomicBool::new(true)),
            self.outbox_tx
                .clone(),
            process::id(),
        );
        let peer = Peer {
            credentials,
            bad: false,
            resource,
            source,
            link,
            terminal: false,
            sender: sender.clone(),
        };
        log::debug!("add peer {resource:#x}");
        self.peers
            .push(peer);
        sender
    }

    /// Removes a peer from service, revokes sends and requests a turn to retire its deferred allocation.
    /// Port of `proc_remove_peer()`; absent IDs are a no-op. Does not issue terminal dispatch or close
    /// the root inside a callback: peer Drop and socket retirement occur at the next safe point.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::io_resources::lifecycle::ResourceLifecycle;
    /// use soma_tmux_ipc::message;
    /// # use soma_tmux_transport::peers::Peers;
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread()?;
    /// # let _entered = runtime.enter();
    /// # let mut resources = soma_runtime::io_resources::io_resources::IoResources::default();
    /// # let mut peers = Peers::new(std::sync::Arc::default());
    /// # let (ours, _theirs) = std::os::unix::net::UnixStream::pair()?;
    /// # let sender = peers.add_peer_fd(ours.into(), &mut resources)?;
    /// let resource = peers
    ///     .peer(sender.id())
    ///     .unwrap()
    ///     .resource();
    /// peers.remove_peer(sender.id());
    /// assert!(
    ///     peers
    ///         .peer(sender.id())
    ///         .is_none()
    /// );
    /// assert!(
    ///     sender
    ///         .send(&message::lifecycle::Version.encode(), None)
    ///         .is_err()
    /// );
    /// assert!(matches!(resources.lifecycle(resource), Ok(ResourceLifecycle::Active)));
    /// peers.retire_peers(&mut resources);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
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
        let id = peer_id.resource();
        log::debug!("remove peer {id:#x}");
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
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message;
    /// # use soma_tmux_transport::peers::Peers;
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread()?;
    /// # let _entered = runtime.enter();
    /// # let mut resources = soma_runtime::io_resources::io_resources::IoResources::default();
    /// # let mut peers = Peers::new(std::sync::Arc::default());
    /// # let (ours, _theirs) = std::os::unix::net::UnixStream::pair()?;
    /// # let sender = peers.add_peer_fd(ours.into(), &mut resources)?;
    /// sender
    ///     .send(&message::lifecycle::Version.encode(), None)
    ///     .unwrap();
    /// peers.kill_peer(sender.id());
    /// assert!(
    ///     sender
    ///         .send(&message::lifecycle::Version.encode(), None)
    ///         .is_err()
    /// );
    /// peers.drain_outbox();
    /// let peer = peers
    ///     .peer(sender.id())
    ///     .unwrap();
    /// assert!(peer.is_bad());
    /// assert!(peer.has_pending_output());
    /// assert!(
    ///     peers
    ///         .next_frame(sender.id())?
    ///         .is_none()
    /// );
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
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
    ///
    /// # Examples
    ///
    /// ```
    /// use std::io::Read;
    /// use std::time::Duration;
    ///
    /// use soma_tmux_ipc::message;
    /// # use soma_tmux_transport::peers::Peers;
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread()?;
    /// # let _entered = runtime.enter();
    /// # let mut resources = soma_runtime::io_resources::io_resources::IoResources::default();
    /// # let mut peers = Peers::new(std::sync::Arc::default());
    /// # let (ours, mut theirs) = std::os::unix::net::UnixStream::pair()?;
    /// # let sender = peers.add_peer_fd(ours.into(), &mut resources)?;
    /// # theirs.set_read_timeout(Some(Duration::from_secs(2)))?;
    /// peers.shutdown_peer(sender.id())?;
    /// assert!(
    ///     peers
    ///         .peer(sender.id())
    ///         .unwrap()
    ///         .is_terminal()
    /// );
    /// assert!(
    ///     sender
    ///         .send(&message::lifecycle::Version.encode(), None)
    ///         .is_err()
    /// );
    /// assert_eq!(theirs.read(&mut [0])?, 0);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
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
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::message;
    /// # use soma_tmux_transport::peers::Peers;
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread()?;
    /// # let _entered = runtime.enter();
    /// # let mut resources = soma_runtime::io_resources::io_resources::IoResources::default();
    /// # let mut peers = Peers::new(std::sync::Arc::default());
    /// # let (ours, _theirs) = std::os::unix::net::UnixStream::pair()?;
    /// # let sender = peers.add_peer_fd(ours.into(), &mut resources)?;
    /// sender
    ///     .send(&message::lifecycle::Version.encode(), None)
    ///     .unwrap();
    /// assert!(
    ///     !peers
    ///         .peer(sender.id())
    ///         .unwrap()
    ///         .has_pending_output()
    /// );
    /// peers.drain_outbox();
    /// assert!(
    ///     peers
    ///         .peer(sender.id())
    ///         .unwrap()
    ///         .has_pending_output()
    /// );
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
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
    ///
    /// # Examples
    ///
    /// ```
    /// use std::io::Read;
    /// use std::time::Duration;
    ///
    /// use soma_runtime::io_resources::lifecycle::ResourceLifecycle;
    /// # use soma_tmux_transport::peers::Peers;
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread()?;
    /// # let _entered = runtime.enter();
    /// # let mut resources = soma_runtime::io_resources::io_resources::IoResources::default();
    /// # let mut peers = Peers::new(std::sync::Arc::default());
    /// # let (ours, mut theirs) = std::os::unix::net::UnixStream::pair()?;
    /// # let sender = peers.add_peer_fd(ours.into(), &mut resources)?;
    /// # theirs.set_read_timeout(Some(Duration::from_secs(2)))?;
    /// let resource = peers
    ///     .peer(sender.id())
    ///     .unwrap()
    ///     .resource();
    /// peers.remove_peer(sender.id());
    /// assert!(matches!(resources.lifecycle(resource), Ok(ResourceLifecycle::Active)));
    /// peers.retire_peers(&mut resources);
    /// assert!(matches!(resources.lifecycle(resource), Ok(ResourceLifecycle::Closed)));
    /// assert_eq!(theirs.read(&mut [0])?, 0);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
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
        let mut retired = mem::take(&mut self.retired_resources);
        retired.retain(|&resource| !matches!(resources.finish_quiesce(resource), Ok(QuiesceOutcome::Closed)));
        self.retired_resources = retired;
    }

    /// Accepts version messages or headers whose low peer-ID byte matches the fixed protocol version.
    /// Port of `peer_check_version()`: mismatch queues a version response before marking the peer bad,
    /// then returns false so the rejected frame is never dispatched. The response send may fail.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_tmux_ipc::frame::FrameHeader;
    /// use soma_tmux_ipc::message_type::{MessageType, PROTOCOL_VERSION};
    /// # use soma_tmux_transport::peers::Peers;
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread()?;
    /// # let _entered = runtime.enter();
    /// # let mut resources = soma_runtime::io_resources::io_resources::IoResources::default();
    /// # let mut peers = Peers::new(std::sync::Arc::default());
    /// # let (ours, _theirs) = std::os::unix::net::UnixStream::pair()?;
    /// # let sender = peers.add_peer_fd(ours.into(), &mut resources)?;
    /// let header = FrameHeader::outgoing(MessageType::MSG_READY, 0);
    /// assert!(peers.check_version(sender.id(), header));
    /// let mismatch = FrameHeader {
    ///     peer_id: PROTOCOL_VERSION ^ 1,
    ///     ..header
    /// };
    /// assert!(!peers.check_version(sender.id(), mismatch));
    /// let peer = peers
    ///     .peer(sender.id())
    ///     .unwrap();
    /// assert!(peer.is_bad());
    /// assert!(peer.has_pending_output());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn check_version(&mut self, id: PeerId, header: FrameHeader) -> bool {
        if header.version_accepted() {
            return true;
        }
        let version = header.version();
        log::debug!("peer {id:?} bad version {version}");
        self.drain_outbox();
        if let Some(peer) = self.peer(id) {
            let _ = peer
                .sender
                .send(&message::lifecycle::Version.encode(), None);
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
    use std::io::{ErrorKind, Read};
    use std::os::unix::net::UnixStream as StdUnixStream;
    use std::time::Duration;

    use soma_runtime::witness::descriptor::Descriptor;
    #[cfg(soma_internal_resource_probe)]
    use soma_runtime::witness::ledger::live_counts;
    use soma_tmux_ipc::frame;
    use soma_tmux_ipc::message_type::{MessageType, PROTOCOL_VERSION};

    use super::*;

    /// A received message as a dispatch gets it: the role owns both the frame
    /// and the descriptor that arrived with it.
    fn dispatched_message(descriptor: Descriptor<OwnedFd>) -> PeerMessage {
        PeerMessage::from_parts(
            FrameHeader {
                message_type: u32::from(MessageType::MSG_IDENTIFY_STDIN),
                encoded_len: frame::WIRE_HEADER_LEN as u32,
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

    fn bounded_peer_read(peer: &mut StdUnixStream) -> io::Result<usize> {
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

#[cfg(test)]
mod tests {
    use soma_tmux_ipc::message;
    use soma_tmux_ipc::message_type::MessageType;

    use super::*;

    mod peer_contracts {
        use std::io::Read;
        use std::time::Duration;

        use soma_test_harness::local_runtime::run_local;

        use super::*;

        /// Exercises only transport-owned steps; role orchestration is tested beside the driver.
        #[test]
        fn removal_revokes_sends_and_retirement_closes_the_root() {
            run_local(|| async {
                let mut process = Peers::new(Arc::default());
                let mut resources = IoResources::default();
                let (stream, mut other) = StdUnixStream::pair().unwrap();
                other
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                let sender = process
                    .add_peer_fd(stream.into(), &mut resources)
                    .unwrap();
                let resource = process
                    .peer(sender.id())
                    .unwrap()
                    .resource();
                process.remove_peer(sender.id());
                assert!(
                    process
                        .peer(sender.id())
                        .is_none()
                );
                assert!(matches!(resources.lifecycle(resource), Ok(ResourceLifecycle::Active)));
                assert!(
                    process
                        .next_frame(sender.id())
                        .unwrap()
                        .is_none()
                );
                assert!(
                    sender
                        .send(&message::identify::IdentifyDone.encode(), None)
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
            use std::net::Shutdown;

            use rustix::io;
            run_local(|| async {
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
                let sender = process.add_peer(AcceptedConnection::new(stream), &mut resources);
                other
                    .shutdown(Shutdown::Read)
                    .unwrap();
                sender
                    .send_payload(MessageType::MSG_IDENTIFY_DONE, b"write-error", None)
                    .unwrap();
                process.drain_outbox();
                let error = match process.write_peer(sender.id()) {
                    Err(error) => error,
                    Ok(_) => panic!("write to a half-closed socket succeeded"),
                };
                assert_eq!(error.raw_os_error(), Some(io::Errno::PIPE.raw_os_error()));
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
                        .send(&message::identify::IdentifyDone.encode(), None)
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
        use std::process;
        use std::time::Duration;

        use soma_test_harness::local_runtime::run_local;
        use soma_tmux_ipc::frame::{MAX_IMSGSIZE, WIRE_HEADER_LEN};
        use soma_tmux_ipc::message_type::PROTOCOL_VERSION;

        use super::*;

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
        fn sent(message_type: MessageType, payload: &[u8]) -> Vec<u8> {
            wire(u32::from(message_type), process::id(), payload)
        }

        /// Given an old-version header, when rejected, then the actual peer receives an empty version response.
        #[test]
        fn version_mismatch_sends_an_exact_empty_frame() {
            use std::process;
            run_case(|peers, _, sender, other| {
                // Given
                let header = FrameHeader {
                    message_type: 106,
                    encoded_len: 16,
                    peer_id: 7,
                    process_id: 0,
                };

                // When
                assert!(!peers.check_version(sender.id(), header));
                assert!(matches!(peers.write_peer(sender.id()), Ok(PeerWrite::End)));
                let mut received = [0; 16];
                other
                    .read_exact(&mut received)
                    .unwrap();

                // Then
                let expected = [12_u32, 16, 8, process::id()]
                    .map(u32::to_ne_bytes)
                    .concat();
                assert_eq!(received.as_slice(), expected, "version mismatch response frame");
            });
        }

        /// Given a live peer, when a frame is sent and versions are checked, then wire version eight uses its low byte.
        #[test]
        fn protocol_eight_is_sent_and_checked_in_the_low_byte() {
            run_case(|peers, _, sender, other| {
                // Given
                let header = FrameHeader {
                    message_type: u32::from(MessageType::MSG_IDENTIFY_DONE),
                    encoded_len: 0,
                    peer_id: 0x0108,
                    process_id: 0,
                };
                // When / Then
                assert!(peers.check_version(sender.id(), header), "high version bits were checked");
                assert!(
                    sender
                        .send(&message::identify::IdentifyDone.encode(), None)
                        .is_ok()
                );
                peers.drain_outbox();
                let peer = peers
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
                    peers.check_version(
                        sender.id(),
                        FrameHeader {
                            message_type: u32::from(MessageType::MSG_VERSION),
                            ..mismatch
                        },
                    ),
                    "mismatch responses must be accepted"
                );
                assert!(!peers.check_version(sender.id(), mismatch), "old version was accepted");
                assert!(
                    sender
                        .send(&message::identify::IdentifyDone.encode(), None)
                        .is_err(),
                    "bad peer stayed open"
                );
            });
        }

        /// Given a live peer, when killed, then a rejected send returns its descriptor unchanged.
        #[test]
        fn killed_peer_returns_the_descriptor() {
            run_case(|peers, _, peer, _| {
                let (descriptor, mut other) = StdUnixStream::pair().unwrap();
                let descriptor = OwnedFd::from(descriptor);
                let raw = descriptor.as_raw_fd();
                peers.kill_peer(peer.id());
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
            run_case(|_, _, peer, _| {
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
            run_case(|peers, _, first, other| {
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
                peers.drain_outbox();
                let peer = peers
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
                    sent(MessageType::MSG_EXIT, b"one"),
                    sent(MessageType::MSG_LOCK, b"two"),
                    sent(MessageType::MSG_EXIT, b"end"),
                ]
                .concat();
                let mut received = vec![0; expected.len()];
                other
                    .read_exact(&mut received)
                    .unwrap();
                assert_eq!(received, expected, "senders reordered the wire frames");
            });
        }

        /// Real socket inputs with transport-owned peers and resources, without production test hooks.
        fn run_case(check: impl FnOnce(&mut Peers, &mut IoResources, PeerSender, &mut StdUnixStream)) {
            run_local(|| async {
                let mut peers = Peers::new(Arc::default());
                let mut resources = IoResources::default();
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
                let peer = peers.add_peer(AcceptedConnection::new(stream), &mut resources);
                let id = peer.id();
                check(&mut peers, &mut resources, peer, &mut other);
                peers.remove_peer(id);
                peers.retire_peers(&mut resources);
            })
            .unwrap();
        }
    }
}
