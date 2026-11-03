use std::os::fd::OwnedFd;
use std::rc::Rc;
use std::{error, fmt, io, process};

use rustix::io::Errno;
use soma_resource::handle::{Handle, Ref};
use soma_resource::io::{DescriptorClass, Io};
use soma_resource::kind::Socket;
use soma_resource::port::Port;
#[cfg(soma_internal_resource_probe)]
use soma_resource_probe::census::resource_census::{OwnerFamily, ResourceCensus};
use soma_tmux_ipc::frame::FrameHeader;
use soma_tmux_ipc::message;
use soma_turn::scheduler::{Phase, Spawner};
use soma_turn::scope::Scope;

use super::peer_sender::PeerSender;
use crate::accepted_connection::{AcceptedConnection, PeerCredentials};
use crate::imsg_codec::ImsgCodec;
use crate::peer_message::PeerMessage;
use crate::peer_session::{PeerEvent, PeerGate, PeerSession, ReadyPeers};
use crate::peer_stage::PeerStage;

/// Process-local identity for a peer owned by [`Peers`]: its socket's generation-checked name in the role's
/// resource table, not an OS PID, descriptor number or public client ID.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PeerId(Ref<Socket>);

/// The role's peer table, upstream `struct tmuxproc`'s peer list: active peers, peers removed during dispatch, and the
/// reports their sessions left for the role's peer phase.
///
/// Each peer's socket lives in the role's resource table; an I/O loop and a session task in the peer phase do its reads and
/// writes, and the session leaves a [`PeerEvent`] for the role. The table does not know whom a peer's frames go to: the owner that keeps the peer's
/// [`PeerSender`] decides, and the role dispatches every frame synchronously.
pub struct Peers {
    io: Rc<Io>,
    spawner: Spawner,
    phase: Phase,
    peers: Vec<Peer>,
    /// Removed during dispatch; dropped, closing their sockets, at the next safe point.
    removed_peers: Vec<Peer>,
    ready: Rc<ReadyPeers>,
}

/// Role-owned IPC connection state, mirroring upstream `struct tmuxpeer`.
///
/// Bad peers stop reading but drain already queued frames before their owner hears that they ended.
pub struct Peer {
    /// Dropped first: the peer's tasks hold its socket's port, not the socket.
    tasks: Scope,
    id: PeerId,
    socket: Handle<Socket>,
    codec: ImsgCodec,
    credentials: PeerCredentials,
    bad: bool,
    /// No more I/O or dispatches after ending or shutdown.
    terminal: bool,
    gate: Rc<PeerGate>,
    stage: Rc<PeerStage>,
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

    /// Whether accepted frames still await a socket write, staged or queued.
    pub fn has_pending_output(&self) -> bool {
        !self
            .stage
            .is_empty()
            || self
                .port()
                .is_some_and(|socket| socket.pending_write() != 0)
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

    fn port(&self) -> Option<Port<Socket>> {
        self.socket
            .port()
    }

    /// Revokes sends and stops the peer's tasks; nothing more is read or written.
    fn stop(&mut self) {
        self.terminal = true;
        self.sender
            .close();
        self.tasks
            .close();
    }
}

impl Drop for Peer {
    /// Owners keep cloned senders past the peer; once it is gone they must fail instead of staging frames nobody sends.
    fn drop(&mut self) {
        self.sender
            .close();
    }
}

/// A raw socket could not become a peer; upstream treats both failures as fatal.
#[derive(Debug)]
pub enum AddPeerError {
    /// Making the socket nonblocking failed.
    Nonblocking(io::Error),
    /// Registering the socket with the Tokio reactor failed.
    Register(io::Error),
}

impl AddPeerError {
    /// Recovers the step and original OS error returned by [`AcceptedConnection::inherited`].
    ///
    /// # Panics
    /// Panics if `error` did not come from that constructor.
    pub fn from_inherited(error: io::Error) -> Self {
        let cause = error
            .into_inner()
            .expect("inherited connection errors retain their failed step");
        let cause = cause
            .downcast::<Self>()
            .expect("inherited connection errors contain AddPeerError");

        *cause
    }

    /// The failed step as the fatal message names it.
    pub fn step(&self) -> &'static str {
        match self {
            Self::Nonblocking(_) => "set peer nonblocking",
            Self::Register(_) => "register peer stream",
        }
    }

    /// The OS error behind the failed step.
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

impl Peers {
    /// An empty table whose sockets live in `io` and whose tasks `spawner` runs in `phase`.
    pub fn new(io: Rc<Io>, spawner: Spawner, phase: Phase) -> Self {
        Self {
            io,
            spawner,
            phase,
            peers: Vec::new(),
            removed_peers: Vec::new(),
            ready: Rc::default(),
        }
    }

    /// IPC peers. Their sockets' buffered bytes are counted with the resource table that holds them, and received
    /// descriptors carry their own witnesses, so the family only declares.
    #[cfg(soma_internal_resource_probe)]
    pub const CENSUS_FAMILY: OwnerFamily = OwnerFamily::new("peer");

    /// Report the IPC peers; see [`Self::CENSUS_FAMILY`].
    ///
    /// A driver whose role has not initialized its process owns no peer list, so it leaves this family unreported
    /// rather than claiming a zero.
    #[cfg(soma_internal_resource_probe)]
    pub fn census(&self, census: &mut ResourceCensus) {
        census.cover(Self::CENSUS_FAMILY);
    }

    /// Resolves an active-list peer; removed or stale identities yield `None`.
    pub fn peer(&self, id: PeerId) -> Option<&Peer> {
        self.peers
            .iter()
            .find(|peer| peer.id == id)
    }

    fn peer_mut(&mut self, id: PeerId) -> Option<&mut Peer> {
        self.peers
            .iter_mut()
            .find(|peer| peer.id == id)
    }

    /// Resolves the peer currently occupying an active-list slot; removal swap-fills that slot.
    pub fn peer_id_at(&self, index: usize) -> Option<PeerId> {
        self.peers
            .get(index)
            .map(|peer| peer.id)
    }

    /// Snapshots stable identities for operations whose dispatches can remove other peers.
    pub fn peer_ids(&self) -> Vec<PeerId> {
        self.peers
            .iter()
            .map(|peer| peer.id)
            .collect()
    }

    /// Finds the first peer with accepted output, preserving active-list order during shutdown.
    pub fn first_pending_peer(&self) -> Option<&Peer> {
        self.peers
            .iter()
            .find(|peer| peer.has_pending_output())
    }

    /// How many session reports wait for the peer phase.
    pub fn ready_len(&self) -> usize {
        self.ready
            .len()
    }

    /// Takes the oldest session report; reports for peers removed since may follow and are the caller's to skip.
    pub fn pop_ready(&mut self) -> Option<(PeerId, PeerEvent)> {
        self.ready
            .pop()
    }

    /// Takes the next frame the last read completed (upstream `imsgbuf_get()`), with the descriptor it claims.
    ///
    /// A removed, bad or terminal peer yields no frame.
    ///
    /// # Errors
    ///
    /// A malformed frame is `InvalidData`; upstream ends the peer.
    pub fn next_frame(&mut self, id: PeerId) -> io::Result<Option<PeerMessage>> {
        let Some(peer) = self.peer_mut(id) else {
            return Ok(None);
        };
        if peer.terminal || peer.bad {
            return Ok(None);
        }
        let Some(socket) = peer.port() else {
            return Ok(None);
        };
        socket.next_frame(&mut peer.codec)
    }

    /// The role dispatched every frame of the last read; the peer's session reads again.
    pub fn dispatched(&mut self, id: PeerId) {
        let Some(peer) = self.peer(id) else {
            return;
        };
        if let Some(socket) = peer.port() {
            socket.release_consumed_input();
        }
        peer.gate
            .dispatched();
    }

    /// Marks a surviving peer terminal and revokes sends before its owner is notified.
    /// Returns whether there is a peer to notify.
    pub fn end_peer(&mut self, id: PeerId) -> bool {
        let Some(peer) = self.peer_mut(id) else {
            return false;
        };
        peer.stop();
        true
    }

    /// Takes ownership of a startup or connected socket and adds it as a peer.
    ///
    /// # Errors
    ///
    /// Making the socket nonblocking or registering it with the reactor fails; upstream treats both as fatal, and
    /// the caller decides.
    pub fn add_peer_fd(&mut self, descriptor: OwnedFd) -> Result<PeerSender, AddPeerError> {
        let connection = AcceptedConnection::inherited(descriptor).map_err(AddPeerError::from_inherited)?;

        self.add_peer(connection)
    }

    /// Takes an admitted connection into the role's resource table and starts its I/O loop and session (upstream
    /// `proc_add_peer()`). Whom the peer's frames go to is the business of the owner that keeps the sender.
    ///
    /// # Errors
    ///
    /// Registering the nonblocking socket with the reactor fails; upstream cannot fail here, so the caller treats
    /// it as fatal.
    pub fn add_peer(&mut self, connection: AcceptedConnection) -> Result<PeerSender, AddPeerError> {
        let (stream, credentials) = connection.into_parts();
        let fd = stream.release_ownership();
        let socket = self
            .io
            .open_descriptor::<Socket>(fd.into(), DescriptorClass::Socket)
            .map_err(AddPeerError::Register)?;

        let id = PeerId(socket.reference());
        let port = self
            .io
            .port(id.0);
        let gate = Rc::new(PeerGate::default());
        let stage = Rc::new(PeerStage::default());
        let sender = PeerSender::new(id, Rc::clone(&stage), process::id());
        let mut tasks = Scope::default();

        self.spawner
            .spawn_io_loop(
                &mut tasks,
                "peer-io",
                self.phase,
                port.clone()
                    .io_loop(),
            );

        let session = PeerSession {
            id,
            socket: port,
            gate: Rc::clone(&gate),
            ready: Rc::clone(&self.ready),
        };
        self.spawner
            .spawn(&mut tasks, "peer-session", self.phase, session.run());
        log::debug!("add peer {id:?}");

        self.peers
            .push(Peer {
                tasks,
                id,
                socket,
                codec: ImsgCodec,
                credentials,
                bad: false,
                terminal: false,
                gate,
                stage,
                sender: sender.clone(),
            });

        Ok(sender)
    }

    /// Removes a peer from service and revokes sends (upstream `proc_remove_peer()`); absent IDs are a no-op.
    ///
    /// Dispatch may still be running on the peer's behalf, so its socket closes at the next safe point
    /// ([`Self::retire_peers`]) rather than here.
    pub fn remove_peer(&mut self, peer_id: PeerId) {
        let Some(index) = self
            .peers
            .iter()
            .position(|candidate| candidate.id == peer_id)
        else {
            return;
        };
        let mut removed = self
            .peers
            .swap_remove(index);
        log::debug!("remove peer {peer_id:?}");
        removed.stop();
        self.removed_peers
            .push(removed);
    }

    /// Marks a peer bad and revokes new sends (upstream `proc_kill_peer()`); absent IDs are a no-op.
    ///
    /// The peer reads nothing more; its session reports [`PeerEvent::Ended`] once the frames already accepted are
    /// written.
    pub fn kill_peer(&mut self, peer_id: PeerId) {
        let Some(peer) = self.peer_mut(peer_id) else {
            return;
        };
        peer.bad = true;
        peer.sender
            .close();
        peer.gate
            .kill();
    }

    /// Half-closes a surviving peer and stops it even if the system call fails.
    /// Missing or terminal peers do nothing; the caller decides how to notify the owner on failure.
    ///
    /// # Errors
    ///
    /// Returns the `shutdown` error.
    pub fn shutdown_peer(&mut self, id: PeerId) -> io::Result<()> {
        let Some(peer) = self.peer_mut(id) else { return Ok(()) };
        if peer.terminal {
            return Ok(());
        }
        let half_closed = peer
            .port()
            .and_then(|socket| socket.shutdown_write())
            .unwrap_or_else(|| Err(Errno::NOTCONN.into()));

        peer.stop();

        half_closed
    }

    /// Moves every peer's staged frames onto its socket's write queue: the turn edge at which upstream's `EV_WRITE`
    /// would next fire. Bad peers still drain what they accepted; terminal peers write nothing more.
    pub fn drain_outbox(&mut self) {
        for peer in &self.peers {
            if peer.terminal
                || peer
                    .stage
                    .is_empty()
            {
                continue;
            }
            if let Some(socket) = peer.port() {
                peer.stage
                    .flush(&socket);
            }
        }
    }

    /// Drops peers removed since the last safe point, closing their sockets.
    pub fn retire_peers(&mut self) {
        self.removed_peers
            .clear();
    }

    /// Accepts version messages or headers whose low peer-ID byte matches the fixed protocol version.
    /// Port of `peer_check_version()`: a mismatch queues a version reply, marks the peer bad and returns false so the
    /// rejected frame is never dispatched.
    pub fn check_version(&mut self, id: PeerId, header: FrameHeader) -> bool {
        if header.version_accepted() {
            return true;
        }
        let version = header.version();
        log::debug!("peer {id:?} bad version {version}");
        if let Some(peer) = self.peer(id) {
            let _ = peer
                .sender
                .send(&message::lifecycle::Version.encode(), None);
        }
        self.kill_peer(id);
        false
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream as StdUnixStream;
    use std::rc::Rc;
    use std::time::Duration;
    use std::{future, io, process};

    use soma_resource::io::Io;
    use soma_runtime::fd::ReactorOpener;
    use soma_runtime::runtime_startup::build_current_thread;
    use soma_tmux_ipc::frame::FrameHeader;
    use soma_tmux_ipc::message;
    use soma_tmux_ipc::message_type::{MessageType, PROTOCOL_VERSION};
    use soma_turn::scheduler::{Phase, Scheduler};
    use tokio::time;

    use super::{PeerEvent, PeerId, Peers};
    use crate::peer_message::PeerMessage;

    const PHASE: Phase = Phase::new(0);

    /// One role's peer table with the scheduler that runs its peer phase.
    struct Role {
        scheduler: Scheduler,
        peers: Peers,
    }

    impl Role {
        fn new() -> Self {
            let scheduler = Scheduler::new(1);
            let peers = Peers::new(Rc::new(Io::new(&ReactorOpener)), scheduler.spawner(), PHASE);
            Self {
                scheduler,
                peers,
            }
        }

        /// One turn: publish staged frames, wait for any task to be runnable, run the peer phase.
        async fn turn(&mut self) {
            self.peers
                .drain_outbox();
            future::poll_fn(|cx| {
                self.scheduler
                    .poll_runnable(cx)
            })
            .await;
            self.scheduler
                .begin_turn();
            self.scheduler
                .drain(PHASE, 64);
        }

        /// Runs turns until a session reports, then hands the report over.
        async fn next_event(&mut self) -> (PeerId, PeerEvent) {
            loop {
                if let Some(event) = self
                    .peers
                    .pop_ready()
                {
                    return event;
                }
                self.turn()
                    .await;
            }
        }

        /// Every frame of the next readable report, dispatched in order.
        async fn next_frames(&mut self, id: PeerId) -> Vec<PeerMessage> {
            assert_eq!(
                self.next_event()
                    .await,
                (id, PeerEvent::Readable)
            );
            let mut frames = Vec::new();
            while let Some(frame) = self
                .peers
                .next_frame(id)
                .unwrap()
            {
                frames.push(frame);
            }
            self.peers
                .dispatched(id);
            frames
        }
    }

    fn run(test: impl AsyncFnOnce()) {
        let runtime = build_current_thread().unwrap();
        runtime.block_on(async {
            time::timeout(Duration::from_secs(5), test())
                .await
                .expect("peer test timed out");
        });
    }

    fn wire(message_type: MessageType, payload: &[u8], has_fd: bool) -> Vec<u8> {
        let mut bytes = FrameHeader::outgoing(message_type, 7)
            .encode(payload.len(), has_fd)
            .to_vec();
        bytes.extend_from_slice(payload);
        bytes
    }

    #[test]
    fn frames_and_a_passed_descriptor_cross_between_two_peers_in_order() {
        run(async || {
            let mut role = Role::new();
            let (ours, theirs) = StdUnixStream::pair().unwrap();
            let sender = role
                .peers
                .add_peer_fd(ours.into())
                .unwrap();
            let receiver = role
                .peers
                .add_peer_fd(theirs.into())
                .unwrap();
            let (passed, mut passed_other) = StdUnixStream::pair().unwrap();
            sender
                .send(&message::identify::IdentifyDone.encode(), None)
                .unwrap();
            sender
                .send(&message::identify::IdentifyStdin.encode(), Some(passed.into()))
                .unwrap();
            assert!(
                role.peers
                    .peer(sender.id())
                    .unwrap()
                    .has_pending_output()
            );

            let mut frames = role
                .next_frames(receiver.id())
                .await;
            let types: Vec<u32> = frames
                .iter()
                .map(|frame| {
                    frame
                        .header()
                        .message_type
                })
                .collect();
            assert_eq!(
                types,
                [u32::from(MessageType::MSG_IDENTIFY_DONE), u32::from(MessageType::MSG_IDENTIFY_STDIN)]
            );
            assert!(
                frames[0]
                    .take_descriptor()
                    .is_none()
            );
            let mut kept = StdUnixStream::from(
                frames[1]
                    .take_descriptor()
                    .expect("the marked frame claims the passed descriptor")
                    .release_ownership(),
            );
            kept.write_all(b"k")
                .unwrap();
            let mut byte = [0];
            passed_other
                .read_exact(&mut byte)
                .unwrap();
            assert!(
                !role
                    .peers
                    .peer(sender.id())
                    .unwrap()
                    .has_pending_output()
            );
        });
    }

    #[test]
    fn a_version_mismatch_replies_with_an_empty_version_frame_and_ends_after_it_is_written() {
        run(async || {
            let mut role = Role::new();
            let (ours, mut theirs) = StdUnixStream::pair().unwrap();
            let peer = role
                .peers
                .add_peer_fd(ours.into())
                .unwrap();
            theirs
                .write_all(&wire(MessageType::MSG_READY, b"", false))
                .unwrap();
            let frame = role
                .next_frames(peer.id())
                .await
                .remove(0);
            let mismatch = FrameHeader {
                peer_id: PROTOCOL_VERSION ^ 1,
                ..frame.header()
            };
            assert!(
                role.peers
                    .check_version(peer.id(), frame.header())
            );
            assert!(
                !role
                    .peers
                    .check_version(peer.id(), mismatch)
            );
            assert!(
                role.peers
                    .peer(peer.id())
                    .unwrap()
                    .is_bad()
            );
            assert!(
                peer.send(&message::identify::IdentifyDone.encode(), None)
                    .is_err(),
                "a bad peer takes no new frames"
            );

            assert_eq!(
                role.next_event()
                    .await,
                (peer.id(), PeerEvent::Ended)
            );
            let header = FrameHeader::outgoing(MessageType::MSG_VERSION, process::id());
            let mut reply = vec![0; 16];
            theirs
                .read_exact(&mut reply)
                .unwrap();
            assert_eq!(reply, header.encode(0, false));
        });
    }

    #[test]
    fn eof_ends_the_peer_after_the_frames_before_it() {
        run(async || {
            let mut role = Role::new();
            let (ours, mut theirs) = StdUnixStream::pair().unwrap();
            let peer = role
                .peers
                .add_peer_fd(ours.into())
                .unwrap();
            theirs
                .write_all(&wire(MessageType::MSG_READY, b"last", false))
                .unwrap();
            drop(theirs);
            let frames = role
                .next_frames(peer.id())
                .await;
            assert_eq!(frames[0].payload(), b"last");
            assert_eq!(
                role.next_event()
                    .await,
                (peer.id(), PeerEvent::Ended)
            );
        });
    }

    #[test]
    fn a_malformed_frame_is_invalid_data_after_the_frames_before_it() {
        run(async || {
            let mut role = Role::new();
            let (ours, mut theirs) = StdUnixStream::pair().unwrap();
            let peer = role
                .peers
                .add_peer_fd(ours.into())
                .unwrap();
            let mut bytes = wire(MessageType::MSG_READY, b"ok", false);
            bytes.extend_from_slice(&[0xff; 16]);
            theirs
                .write_all(&bytes)
                .unwrap();
            assert_eq!(
                role.next_event()
                    .await,
                (peer.id(), PeerEvent::Readable)
            );
            assert!(
                role.peers
                    .next_frame(peer.id())
                    .unwrap()
                    .is_some()
            );
            let error = role
                .peers
                .next_frame(peer.id())
                .unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        });
    }

    #[test]
    fn removal_revokes_sends_and_retirement_closes_the_socket() {
        run(async || {
            let mut role = Role::new();
            let (ours, mut theirs) = StdUnixStream::pair().unwrap();
            let peer = role
                .peers
                .add_peer_fd(ours.into())
                .unwrap();
            role.peers
                .remove_peer(peer.id());
            assert!(
                role.peers
                    .peer(peer.id())
                    .is_none()
            );
            assert!(
                peer.send(&message::identify::IdentifyDone.encode(), None)
                    .is_err()
            );
            theirs
                .set_nonblocking(true)
                .unwrap();
            assert!(
                theirs
                    .read(&mut [0])
                    .is_err(),
                "the socket stays open until the safe point"
            );
            role.peers
                .retire_peers();
            theirs
                .set_nonblocking(false)
                .unwrap();
            assert_eq!(
                theirs
                    .read(&mut [0])
                    .unwrap(),
                0
            );
        });
    }

    #[test]
    fn dropping_the_table_revokes_every_sender() {
        run(async || {
            let mut role = Role::new();
            let (ours, _theirs) = StdUnixStream::pair().unwrap();
            let peer = role
                .peers
                .add_peer_fd(ours.into())
                .unwrap();
            drop(role);
            assert!(
                peer.send(&message::identify::IdentifyDone.encode(), None)
                    .is_err()
            );
        });
    }

    #[test]
    fn shutdown_half_closes_and_stops_the_peer() {
        run(async || {
            let mut role = Role::new();
            let (ours, mut theirs) = StdUnixStream::pair().unwrap();
            let peer = role
                .peers
                .add_peer_fd(ours.into())
                .unwrap();
            role.peers
                .shutdown_peer(peer.id())
                .unwrap();
            assert!(
                role.peers
                    .peer(peer.id())
                    .unwrap()
                    .is_terminal()
            );
            assert_eq!(
                theirs
                    .read(&mut [0])
                    .unwrap(),
                0
            );
            assert!(
                peer.send(&message::identify::IdentifyDone.encode(), None)
                    .is_err()
            );
        });
    }

    #[test]
    fn a_rejected_send_hands_the_descriptor_back() {
        run(async || {
            let mut role = Role::new();
            let (ours, _theirs) = StdUnixStream::pair().unwrap();
            let peer = role
                .peers
                .add_peer_fd(ours.into())
                .unwrap();
            role.peers
                .kill_peer(peer.id());
            let (passed, _other) = StdUnixStream::pair().unwrap();
            let returned = peer
                .send(&message::identify::IdentifyStdin.encode(), Some(passed.into()))
                .unwrap_err();
            assert!(returned.is_some());
            assert_eq!(
                role.next_event()
                    .await,
                (peer.id(), PeerEvent::Ended),
                "a killed peer with nothing queued ends at once"
            );
        });
    }

    #[test]
    fn inherited_registration_failure_keeps_the_step_and_original_error() {
        use std::fs::File;

        run(async || {
            let mut role = Role::new();
            let descriptor = File::open("/dev/null").unwrap();

            let error = match role
                .peers
                .add_peer_fd(descriptor.into())
            {
                Ok(_) => panic!("epoll must reject /dev/null"),
                Err(error) => error,
            };

            assert_eq!(error.step(), "register peer stream");
            assert_eq!(
                error
                    .into_io_error()
                    .raw_os_error(),
                Some(1)
            );
        });
    }
}
