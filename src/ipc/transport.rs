use std::collections::VecDeque;
use std::io::{self, IoSlice, IoSliceMut};
use std::mem::MaybeUninit;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::sync::Arc;
use std::task::{Context, Poll, Waker, ready};

use rustix::net::{
    RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, ReturnFlags, SendAncillaryBuffer,
    SendAncillaryMessage, SendFlags, Shutdown, recvmsg, sendmsg, shutdown,
};
use tokio::io::Interest;
use tokio::net::UnixStream;
use tokio::sync::watch;
use tokio::time::{Duration, sleep};

use crate::app::endpoint::EndpointReadyQueue;
use crate::runtime::channel::{self, Queued};
use crate::runtime::flow::{IoTaskExit, ResourceEpoch, ResourceFlowProducer, TerminalCause};
use crate::runtime::io::{CoreStream, TransportTaskResource};
use crate::runtime::witness::{Descriptor, Payload};

use super::codec::{EncodeError, EncodedPeerFrame, PeerMessageCodec, ReceivedDescriptors};
use super::owned::PeerMessage;

pub(crate) const ACCEPTED_CONNECTION_CAPACITY: usize = 1;
/// The most queued frames one `sendmsg` gathers, and so the length of the
/// iovec it builds (upstream gathers up to `IOV_MAX`).
const PEER_WRITE_BATCH: usize = 32;
const RECV_BUFFER_LEN: usize = 65_535;
/// One maximum-size frame (`MAX_IMSGSIZE`): a client's usual identify burst
/// fits in one read.
const INITIAL_RECV_BUFFER_LEN: usize = 16 * 1024;

pub(crate) struct AcceptedInput {
    pub(crate) source: ResourceEpoch,
    pub(crate) connection: crate::ipc::owned::AcceptedConnection,
}

/// An accepted connection is a descriptor, and the descriptor carries its own
/// witness from the moment the listener took it.
impl Queued for AcceptedInput {
    #[cfg(soma_internal_resource_probe)]
    fn queued_payload(&self) -> (usize, usize) {
        (0, 0)
    }
}

pub(crate) type AcceptedInputSender = channel::Sender<AcceptedInput>;
pub(crate) type AcceptedInputReceiver = channel::Receiver<AcceptedInput>;

pub(crate) fn accepted_input_channel() -> (AcceptedInputSender, AcceptedInputReceiver) {
    channel::bounded(ACCEPTED_CONNECTION_CAPACITY)
}

pub(crate) async fn run_listener(
    source: ResourceEpoch,
    resource: TransportTaskResource,
    accepted: AcceptedInputSender,
    mut cancel: watch::Receiver<bool>,
    producer: ResourceFlowProducer,
) -> IoTaskExit {
    let listener = resource
        .listener()
        .expect("listener task lost listener lease");
    loop {
        if *cancel.borrow() {
            break;
        }
        let accept = tokio::select! {
            biased;
            changed = cancel.changed() => {
                let _ = changed;
                break;
            }
            accepted = listener.accept() => accepted,
        };
        match accept {
            Ok((stream, _)) => {
                let connection = crate::ipc::owned::AcceptedConnection::new(stream);
                let permit = tokio::select! {
                    biased;
                    changed = cancel.changed() => {
                        let _ = changed;
                        break;
                    }
                    permit = accepted.clone().reserve_owned() => permit,
                };
                match permit {
                    Ok(permit) => {
                        permit.send(AcceptedInput {
                            source,
                            connection,
                        });
                    }
                    Err(_) => {
                        break;
                    }
                }
            }
            Err(error) if matches!(error.raw_os_error(), Some(24) | Some(23)) => {
                tokio::select! {
                    biased;
                    changed = cancel.changed() => {
                        let _ = changed;
                        break;
                    }
                    _ = sleep(Duration::from_secs(1)) => {}
                }
            }
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted | io::ErrorKind::ConnectionAborted
                ) => {}
            Err(error) => {
                panic!("server listener accept failed: {error}");
            }
        }
    }
    IoTaskExit::new(source, producer.write_fence(TerminalCause::Drained))
}

/// What one read attempt on a peer socket found.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PeerRead {
    /// Nothing to read yet; the readiness waker is armed.
    NotReady,
    /// New bytes wait for `PeerLink::next_message`.
    Received,
    /// The other side closed its end.
    Eof,
}

/// The socket half of an IPC peer (upstream: the peer's `imsgbuf` and its
/// event), fused into the role core: no task owns it and nothing crosses a
/// channel. Its readiness waker carries only the peer's identity; waking it
/// queues that identity and wakes the role, which then services the peer --
/// one read decoded straight out of the receive buffer, one gathered write of
/// the frames `queue` encoded.
pub(crate) struct PeerLink {
    stream: CoreStream,
    waker: Waker,
    codec: PeerMessageCodec,
    /// Encoded frames, oldest first (upstream: the msgbuf write queue, which
    /// is unbounded too).
    outgoing: VecDeque<EncodedPeerFrame>,
    /// Every `recvmsg` lands here, as upstream reads into one `IBUF_READ_SIZE`
    /// buffer per msgbuf: a fresh zeroed 64 KiB per read was most of a
    /// short-lived peer's allocation and page-fault cost. It starts small and
    /// grows to `RECV_BUFFER_LEN` after a read fills it, because zeroing
    /// 64 KiB for every short-lived peer costs more than its traffic.
    recv_buffer: Box<[u8]>,
    grow_recv_buffer: bool,
    read_batch: Option<ReadBatch>,
}

/// One `recvmsg` result still being decoded: the first `len` bytes of the
/// receive buffer.
///
/// The witness reports the bytes the codec has not read yet over the whole
/// receive buffer, which a short read truncates but does not shrink.
struct ReadBatch {
    len: usize,
    consumed: usize,
    capacity: usize,
    descriptors: ReceivedDescriptors,
    witness: Payload,
}

impl ReadBatch {
    fn consume(&mut self, consumed: usize) {
        self.consumed += consumed;
        self.witness
            .reshape(self.len - self.consumed, self.capacity);
    }

    fn is_drained(&self) -> bool {
        self.consumed == self.len
    }
}

/// What one `recvmsg` returned, with the descriptors it carried already owned.
struct Received {
    bytes: usize,
    descriptors: Vec<Descriptor<OwnedFd>>,
    truncated: bool,
}

impl PeerLink {
    pub(crate) fn new(source: ResourceEpoch, stream: CoreStream, ready: &Arc<EndpointReadyQueue>) -> Self {
        let link = Self {
            stream,
            waker: ready.waker(source),
            codec: PeerMessageCodec::default(),
            // Room for a short-lived client's identify burst without several
            // regrowths.
            outgoing: VecDeque::with_capacity(8),
            recv_buffer: vec![0; INITIAL_RECV_BUFFER_LEN].into_boxed_slice(),
            grow_recv_buffer: false,
            read_batch: None,
        };
        // Only a service polls the socket, and polling is what arms its
        // readiness waker, so a new peer asks for one now.
        link.request_service();
        link
    }

    pub(crate) fn request_service(&self) {
        self.waker
            .wake_by_ref();
    }

    /// Encode `message` onto the write queue (upstream `imsg_compose`) and ask
    /// for the write.
    pub(crate) fn queue(&mut self, message: PeerMessage) -> Result<(), EncodeError> {
        self.outgoing
            .push_back(
                self.codec
                    .encode(message)?,
            );
        self.request_service();
        Ok(())
    }

    pub(crate) fn has_pending_output(&self) -> bool {
        !self
            .outgoing
            .is_empty()
    }

    /// At most one `recvmsg`, into the receive buffer (upstream
    /// `imsgbuf_read`). The caller takes every frame it completed through
    /// `next_message` before it reads again.
    ///
    /// A short read clears the read readiness and arms the waker; a read that
    /// filled the buffer leaves it set and queues the peer for the next turn.
    /// A read that carried descriptors never counts as short: the kernel ends
    /// a read after the message that brought them, however much is queued
    /// behind it.
    pub(crate) fn read(&mut self) -> io::Result<PeerRead> {
        // The previous batch is fully decoded, so nothing points into the
        // buffer being replaced.
        if self.grow_recv_buffer {
            self.recv_buffer = vec![0; RECV_BUFFER_LEN].into_boxed_slice();
            self.grow_recv_buffer = false;
        }
        let stream = self
            .stream
            .get();
        let buffer = &mut self.recv_buffer;
        let capacity = buffer.len();
        let mut context = Context::from_waker(&self.waker);
        let received = match poll_socket(
            stream,
            Interest::READABLE,
            &mut context,
            || recv(stream, buffer),
            |received| {
                received.bytes != 0
                    && received.bytes < capacity
                    && received
                        .descriptors
                        .is_empty()
                    && !received.truncated
            },
        ) {
            Poll::Pending => return Ok(PeerRead::NotReady),
            Poll::Ready(Err(error)) if error.kind() == io::ErrorKind::Interrupted => {
                self.request_service();
                return Ok(PeerRead::NotReady);
            }
            Poll::Ready(result) => result?,
        };
        if received.bytes == 0 {
            return Ok(PeerRead::Eof);
        }
        self.grow_recv_buffer = received.bytes == capacity && capacity < RECV_BUFFER_LEN;
        self.read_batch = Some(ReadBatch {
            witness: Payload::hold(received.bytes, capacity),
            len: received.bytes,
            consumed: 0,
            capacity,
            descriptors: ReceivedDescriptors::new(received.descriptors),
        });
        if stream
            .poll_read_ready(&mut context)
            .is_ready()
        {
            self.request_service();
        }
        Ok(PeerRead::Received)
    }

    /// The next complete frame of the current read (upstream `imsgbuf_get`),
    /// or `None` once the read is used up. A frame split across reads stays
    /// in the codec until the read that completes it.
    pub(crate) fn next_message(&mut self) -> io::Result<Option<PeerMessage>> {
        let Some(batch) = self
            .read_batch
            .as_mut()
        else {
            return Ok(None);
        };
        let mut message = None;
        while message.is_none() && !batch.is_drained() {
            let progress = self
                .codec
                .decode(&self.recv_buffer[batch.consumed..batch.len], &mut batch.descriptors)
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "malformed peer frame"))?;
            batch.consume(progress.consumed());
            message = progress.into_message();
        }
        if batch.is_drained() {
            self.read_batch = None;
        }
        Ok(message)
    }

    /// At most one `sendmsg` of the queued frames (upstream `imsgbuf_write`).
    ///
    /// A short write clears the write readiness and arms the waker. A full
    /// write that left frames queued -- the gather stops before a descriptor
    /// -- queues the peer for the next turn.
    pub(crate) fn write(&mut self) -> io::Result<()> {
        if self
            .outgoing
            .is_empty()
        {
            return Ok(());
        }
        let stream = self
            .stream
            .get();
        let mut context = Context::from_waker(&self.waker);
        let written = match poll_send(stream, &mut context, &self.outgoing) {
            Poll::Pending => return Ok(()),
            Poll::Ready(Err(error)) if error.kind() == io::ErrorKind::Interrupted => {
                self.request_service();
                return Ok(());
            }
            Poll::Ready(result) => result?,
        };
        retire_written(&mut self.outgoing, written)?;
        if !self
            .outgoing
            .is_empty()
            && stream
                .poll_write_ready(&mut context)
                .is_ready()
        {
            self.request_service();
        }
        Ok(())
    }

    /// Half-close the socket: the other side reads the end of the stream after
    /// the last frame already written.
    pub(crate) fn shutdown_write(&self) -> io::Result<()> {
        shutdown(
            self.stream
                .get()
                .as_fd(),
            Shutdown::Write,
        )
        .map_err(|error| retryable_socket_error(error.into()))
    }
}

/// Wait until `stream` is ready for `interest`, then make one `call`.
///
/// Tokio clears its cached readiness only when a call reports `WouldBlock`.
/// A transfer `short` calls short drained or filled the socket all the same,
/// so it clears the readiness too: the next call waits for a new edge instead
/// of spending a role turn to learn about EAGAIN. After a real `WouldBlock`
/// the readiness is polled again, which arms `context`'s waker unless a new
/// edge has already arrived.
fn poll_socket<T>(
    stream: &UnixStream,
    interest: Interest,
    context: &mut Context<'_>,
    mut call: impl FnMut() -> io::Result<T>,
    short: impl Fn(&T) -> bool,
) -> Poll<io::Result<T>> {
    loop {
        if interest.is_readable() {
            ready!(stream.poll_read_ready(context))?;
        } else {
            ready!(stream.poll_write_ready(context))?;
        }
        let mut drained = None;
        let attempt = stream.try_io(interest, || {
            let value = call()?;
            if !short(&value) {
                return Ok(value);
            }
            drained = Some(value);
            Err(io::ErrorKind::WouldBlock.into())
        });
        if let Some(value) = drained {
            return Poll::Ready(Ok(value));
        }
        match attempt {
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
            result => return Poll::Ready(result),
        }
    }
}

fn recv(stream: &UnixStream, buffer: &mut [u8]) -> io::Result<Received> {
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
    let mut ancillary = RecvAncillaryBuffer::new(&mut space);
    let received = recvmsg(stream.as_fd(), &mut [IoSliceMut::new(buffer)], &mut ancillary, RecvFlags::empty())
        .map_err(|error| retryable_socket_error(error.into()))?;
    // The kernel created these descriptors for this role during the
    // `recvmsg` above, so this is where they are acquired. Wrapping each
    // one before it is bound to a frame is what makes the census count it
    // for its whole life here, including the surplus ones the frame will
    // close and the one a malformed frame will never claim.
    let mut descriptors = Vec::new();
    for message in ancillary.drain() {
        if let RecvAncillaryMessage::ScmRights(rights) = message {
            descriptors.extend(rights.map(Descriptor::owned));
        }
    }
    Ok(Received {
        bytes: received.bytes,
        descriptors,
        truncated: received
            .flags
            .contains(ReturnFlags::CTRUNC),
    })
}

/// Wait for write readiness, then make one gathered `sendmsg`.
fn poll_send(
    stream: &UnixStream,
    context: &mut Context<'_>,
    frames: &VecDeque<EncodedPeerFrame>,
) -> Poll<io::Result<usize>> {
    let gathered = gather_len(frames);
    let mut iov = [IoSlice::new(&[]); PEER_WRITE_BATCH];
    for (slot, frame) in iov
        .iter_mut()
        .zip(
            frames
                .iter()
                .take(gathered),
        )
    {
        *slot = IoSlice::new(frame.remaining_bytes());
    }
    let iov = &iov[..gathered];
    let bytes: usize = iov
        .iter()
        .map(|slice| slice.len())
        .sum();
    let descriptor = frames
        .front()
        .and_then(|frame| frame.descriptor_for_next_write());
    poll_socket(
        stream,
        Interest::WRITABLE,
        context,
        || send(stream, iov, descriptor),
        |&written| written < bytes,
    )
}

fn send(stream: &UnixStream, iov: &[IoSlice<'_>], descriptor: Option<BorrowedFd<'_>>) -> io::Result<usize> {
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
    let descriptors = descriptor.map(|descriptor| [descriptor]);
    let mut ancillary = SendAncillaryBuffer::new(&mut space);
    if let Some(descriptors) = &descriptors
        && !ancillary.push(SendAncillaryMessage::ScmRights(descriptors))
    {
        return Err(io::Error::other("SCM_RIGHTS control buffer rejected descriptor"));
    }
    let written = sendmsg(stream.as_fd(), iov, &mut ancillary, SendFlags::empty())
        .map_err(|error| retryable_socket_error(error.into()))?;
    if written == 0 {
        return Err(io::Error::new(io::ErrorKind::WriteZero, "peer sendmsg made no progress"));
    }
    Ok(written)
}

/// How many queued frames one `sendmsg` carries, as upstream `msgbuf_write`
/// chooses: every frame up to the next one holding a descriptor. A descriptor
/// therefore only ever travels with the head of a write, which is the frame
/// whose first byte it must accompany.
fn gather_len(frames: &VecDeque<EncodedPeerFrame>) -> usize {
    let mut len = 0;
    for frame in frames
        .iter()
        .take(PEER_WRITE_BATCH)
    {
        if len != 0
            && frame
                .descriptor_for_next_write()
                .is_some()
        {
            break;
        }
        len += 1;
    }
    len
}

/// Account `written` bytes of a gathered write against the frames in queue
/// order, dropping each frame the write finished.
fn retire_written(frames: &mut VecDeque<EncodedPeerFrame>, mut written: usize) -> io::Result<()> {
    while written != 0 {
        let frame = frames
            .front_mut()
            .ok_or_else(|| io::Error::other("peer sendmsg exceeded gathered frames"))?;
        let step = written.min(
            frame
                .remaining_bytes()
                .len(),
        );
        frame
            .advance(step)
            .map_err(|_| io::Error::other("peer sendmsg exceeded frame"))?;
        written -= step;
        if frame.is_complete() {
            frames.pop_front();
        }
    }
    Ok(())
}

fn retryable_socket_error(error: io::Error) -> io::Error {
    if error.raw_os_error() == Some(rustix::io::Errno::NOBUFS.raw_os_error()) {
        io::Error::from(io::ErrorKind::WouldBlock)
    } else {
        error
    }
}

#[cfg(test)]
mod tests {
    use std::future::{Future, poll_fn};
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream as StdUnixStream;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tokio::sync::mpsc::error::TrySendError;
    use tokio::task::LocalSet;
    use tokio::time::timeout;

    use super::*;
    use crate::ipc::codec::{IMSG_FD_MARK, WIRE_HEADER_LEN};
    use crate::ipc::owned::PeerMessageHeader;
    use crate::runtime::build_current_thread;
    use crate::runtime::flow::data_entry;
    use crate::runtime::io::{IoResources, ModelLink, UnregisteredResource};
    #[cfg(soma_internal_resource_probe)]
    use crate::runtime::witness::live_counts;

    static LISTENER_TEST_ID: AtomicUsize = AtomicUsize::new(0);
    const RESET_CHILD_ENV: &str = "SOMA_WP8_PEER_RESET_CHILD";
    const RESET_CHILD_TEST: &str = "ipc::transport::tests::real_socketpair_tail_precedes_reset_child";

    mod socket_errors {
        use super::*;

        /// Given a socket boundary error, when converted, then only ENOBUFS loses its raw code to request a retry.
        #[test]
        fn buffer_exhaustion_retries_and_other_errors_keep_their_codes() {
            // Given
            let cases = [
                (rustix::io::Errno::NOBUFS, io::ErrorKind::WouldBlock, None),
                (
                    rustix::io::Errno::AGAIN,
                    io::ErrorKind::WouldBlock,
                    Some(rustix::io::Errno::AGAIN.raw_os_error()),
                ),
                (
                    rustix::io::Errno::INTR,
                    io::ErrorKind::Interrupted,
                    Some(rustix::io::Errno::INTR.raw_os_error()),
                ),
                (
                    rustix::io::Errno::CONNRESET,
                    io::ErrorKind::ConnectionReset,
                    Some(rustix::io::Errno::CONNRESET.raw_os_error()),
                ),
            ];
            for (boundary_error, kind, raw) in cases {
                // When
                let error = retryable_socket_error(boundary_error.into());
                // Then
                assert_eq!(error.kind(), kind, "{boundary_error}");
                assert_eq!(error.raw_os_error(), raw, "{boundary_error}");
            }
        }
    }

    fn frame(message_type: u32, payload: &[u8], descriptor: Option<Descriptor<OwnedFd>>) -> PeerMessage {
        PeerMessage::new(
            PeerMessageHeader {
                message_type,
                encoded_len: 0,
                peer_id: 8,
                process_id: 1,
            },
            payload,
            descriptor,
        )
    }

    fn wire(message_type: u32, payload: &[u8], has_fd: bool) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&message_type.to_ne_bytes());
        let mut length = (WIRE_HEADER_LEN + payload.len()) as u32;
        if has_fd {
            length |= IMSG_FD_MARK;
        }
        bytes.extend_from_slice(&length.to_ne_bytes());
        bytes.extend_from_slice(&8_u32.to_ne_bytes());
        bytes.extend_from_slice(&1_u32.to_ne_bytes());
        bytes.extend_from_slice(payload);
        bytes
    }

    fn encoded(message_type: u32, payload: &[u8], with_fd: bool) -> EncodedPeerFrame {
        let descriptor = with_fd.then(|| {
            let (fd, _peer) = StdUnixStream::pair().expect("failed to create descriptor");
            Descriptor::owned(OwnedFd::from(fd))
        });
        PeerMessageCodec::default()
            .encode(frame(message_type, payload, descriptor))
            .expect("test frame encoding failed")
    }

    /// Run `test` on a current-thread runtime and local set, as a role runs.
    fn run_local<F: Future<Output = ()>>(test: impl FnOnce() -> F) {
        let runtime = build_current_thread().expect("failed to build runtime");
        runtime.block_on(LocalSet::new().run_until(test()));
    }

    /// A fused peer over one end of a socket pair, with the ready queue its
    /// waker reports to. Fields drop in order, so the link lets go of the
    /// root before the table holding it goes.
    struct Fused {
        link: PeerLink,
        source: ResourceEpoch,
        ready: Arc<EndpointReadyQueue>,
        _resources: IoResources,
    }

    fn fuse(stream: StdUnixStream) -> Fused {
        stream
            .set_nonblocking(true)
            .expect("failed to make the fused stream nonblocking");
        let stream = UnixStream::from_std(stream).expect("failed to register the fused stream");
        let mut resources = IoResources::default();
        let resource = resources
            .try_register(UnregisteredResource::stream(stream), ModelLink::Role)
            .expect("failed to register the peer root");
        let source = resources
            .source(resource)
            .unwrap();
        let ready = Arc::default();
        let stream = resources
            .try_borrow_stream(resource)
            .expect("failed to borrow the peer root");
        Fused {
            link: PeerLink::new(source, stream, &ready),
            source,
            ready,
            _resources: resources,
        }
    }

    impl Fused {
        /// Wait until the link's waker queues it, then take it off the queue.
        async fn serviced(&self) {
            timeout(
                Duration::from_secs(2),
                poll_fn(|context| {
                    self.ready
                        .poll_ready(context)
                }),
            )
            .await
            .expect("the peer was never queued for service");
            assert_eq!(
                self.ready
                    .pop(),
                Some(self.source)
            );
        }

        /// Whether the link stays off the queue for a while.
        async fn stays_idle(&self) -> bool {
            timeout(
                Duration::from_millis(50),
                poll_fn(|context| {
                    self.ready
                        .poll_ready(context)
                }),
            )
            .await
            .is_err()
        }

        /// Read until new bytes arrive. A read that finds nothing arms the
        /// waker, so each retry waits for the link to be queued.
        async fn read_some(&mut self) {
            loop {
                match self
                    .link
                    .read()
                    .expect("peer read failed")
                {
                    PeerRead::Received => return,
                    PeerRead::NotReady => {
                        self.serviced()
                            .await
                    }
                    PeerRead::Eof => panic!("unexpected EOF"),
                }
            }
        }

        /// Every frame the last read completed.
        fn decoded(&mut self) -> Vec<PeerMessage> {
            let mut messages = Vec::new();
            while let Some(message) = self
                .link
                .next_message()
                .expect("malformed peer frame")
            {
                messages.push(message);
            }
            messages
        }

        async fn receive(&mut self, count: usize) -> Vec<PeerMessage> {
            let mut messages = Vec::new();
            while messages.len() < count {
                self.read_some()
                    .await;
                messages.extend(self.decoded());
            }
            messages
        }

        fn pending_bytes(&self) -> usize {
            self.link
                .outgoing
                .iter()
                .map(|frame| {
                    frame
                        .remaining_bytes()
                        .len()
                })
                .sum()
        }

        /// Write until the socket takes something, waiting as `read_some`.
        async fn write_some(&mut self) {
            let before = self.pending_bytes();
            loop {
                self.link
                    .write()
                    .expect("peer write failed");
                if self.pending_bytes() != before {
                    return;
                }
                self.serviced()
                    .await;
            }
        }

        async fn flush(&mut self) {
            while self
                .link
                .has_pending_output()
            {
                self.write_some()
                    .await;
            }
        }
    }

    fn message_types(messages: &[PeerMessage]) -> Vec<u32> {
        messages
            .iter()
            .map(|message| {
                message
                    .header()
                    .message_type
            })
            .collect()
    }

    /// One `recvmsg` on the plain end: the bytes and any descriptors, or
    /// `None` when nothing is waiting.
    fn plain_recv(peer: &StdUnixStream) -> Option<(Vec<u8>, Vec<OwnedFd>)> {
        let mut bytes = [0_u8; 1024];
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
        let mut control = RecvAncillaryBuffer::new(&mut space);
        match recvmsg(peer.as_fd(), &mut [IoSliceMut::new(&mut bytes)], &mut control, RecvFlags::DONTWAIT)
            .map_err(io::Error::from)
        {
            Ok(result) => {
                let mut descriptors = Vec::new();
                for message in control.drain() {
                    if let RecvAncillaryMessage::ScmRights(rights) = message {
                        descriptors.extend(rights);
                    }
                }
                Some((bytes[..result.bytes].to_vec(), descriptors))
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => None,
            Err(error) => panic!("recvmsg failed: {error}"),
        }
    }

    fn plain_send(peer: &StdUnixStream, bytes: &[u8], descriptors: &[BorrowedFd<'_>]) {
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(3))];
        let mut control = SendAncillaryBuffer::new(&mut space);
        if !descriptors.is_empty() {
            assert!(control.push(SendAncillaryMessage::ScmRights(descriptors)));
        }
        let sent = sendmsg(peer.as_fd(), &[IoSlice::new(bytes)], &mut control, SendFlags::empty())
            .expect("plain sendmsg failed");
        assert_eq!(sent, bytes.len());
    }

    #[test]
    fn a_write_gathers_queued_frames_up_to_the_next_descriptor() {
        let mut frames: VecDeque<_> =
            [encoded(1, b"a", false), encoded(2, b"b", false), encoded(3, b"c", true), encoded(4, b"d", false)]
                .into();
        assert_eq!(gather_len(&frames), 2, "a descriptor must start its own write");

        frames.drain(..2);
        assert_eq!(gather_len(&frames), 2, "a descriptor frame leads and carries followers");

        let many: VecDeque<_> = (0..PEER_WRITE_BATCH as u32 + 5)
            .map(|index| encoded(index, b"x", false))
            .collect();
        assert_eq!(gather_len(&many), PEER_WRITE_BATCH);
    }

    #[test]
    fn a_partial_gathered_write_retires_only_the_frames_it_finished() {
        let mut frames: VecDeque<_> =
            [encoded(1, b"aaaa", false), encoded(2, b"bbbb", false), encoded(3, b"cccc", false)].into();
        let frame_len = frames[0]
            .remaining_bytes()
            .len();

        // The whole first frame and part of the second.
        retire_written(&mut frames, frame_len + 3).unwrap();
        assert_eq!(frames.len(), 2);
        assert_eq!(
            frames[0]
                .remaining_bytes()
                .len(),
            frame_len - 3
        );

        // The rest of the second and all of the third.
        retire_written(&mut frames, 2 * frame_len - 3).unwrap();
        assert!(frames.is_empty());

        assert!(retire_written(&mut frames, 1).is_err(), "bytes beyond the queue are a bug");
    }

    #[test]
    fn real_socketpair_gathered_writes_keep_bytes_order_and_descriptors() {
        run_local(|| async {
            let (stream, peer) = StdUnixStream::pair().expect("failed to create socketpair");
            // A small send buffer forces writes to stop inside frames.
            rustix::net::sockopt::set_socket_send_buffer_size(&stream, 4096).unwrap();
            let mut fused = fuse(stream);

            // Queue every frame before the first write, so writes gather them.
            let payload = vec![b'p'; 1500];
            let mut expected = Vec::new();
            let mut passed_peers = Vec::new();
            const FRAMES: u32 = 24;
            for index in 0..FRAMES {
                let with_fd = index % 7 == 3;
                let descriptor = with_fd.then(|| {
                    let (fd, peer) = StdUnixStream::pair().unwrap();
                    passed_peers.push(peer);
                    Descriptor::owned(OwnedFd::from(fd))
                });
                fused
                    .link
                    .queue(frame(100 + index, &payload, descriptor))
                    .expect("frame encoding failed");
                expected.extend_from_slice(&wire(100 + index, &payload, with_fd));
            }

            // Read everything back, recording the byte range of each read that
            // carried a descriptor, and write whenever the peer is queued.
            let mut received = Vec::new();
            let mut descriptor_reads = Vec::new();
            timeout(Duration::from_secs(5), async {
                while received.len() < expected.len() {
                    if fused
                        .ready
                        .pop()
                        .is_some()
                    {
                        fused
                            .link
                            .write()
                            .expect("peer write failed");
                    }
                    let Some((bytes, descriptors)) = plain_recv(&peer) else {
                        tokio::task::yield_now().await;
                        continue;
                    };
                    let range = received.len()..received.len() + bytes.len();
                    descriptor_reads.extend(
                        descriptors
                            .iter()
                            .map(|_| range.clone()),
                    );
                    received.extend_from_slice(&bytes);
                }
            })
            .await
            .expect("the peer did not write every frame");
            assert_eq!(received, expected, "gathered writes changed the byte stream");
            assert!(
                !fused
                    .link
                    .has_pending_output()
            );

            // Each descriptor arrives, in order, with the first byte of its own frame.
            let frame_len = wire(0, &payload, false).len();
            let descriptor_starts: Vec<_> = (0..FRAMES as usize)
                .filter(|index| index % 7 == 3)
                .map(|index| index * frame_len)
                .collect();
            assert_eq!(descriptor_reads.len(), descriptor_starts.len());
            for (read, start) in descriptor_reads
                .iter()
                .zip(&descriptor_starts)
            {
                assert!(read.contains(start), "descriptor {read:?} missed its frame at {start}");
            }
        });
    }

    /// Frames reach the dispatcher whole however the reads split them: a
    /// header split in two, a body split from its header, and a frame that
    /// shares a read with the tail of another.
    #[test]
    fn frames_split_across_reads_arrive_whole_and_in_order() {
        run_local(|| async {
            let (stream, mut peer) = StdUnixStream::pair().expect("failed to create socketpair");
            let mut fused = fuse(stream);
            let first = wire(21, b"split across reads", false);
            let second = wire(22, b"whole", false);

            peer.write_all(&first[..WIRE_HEADER_LEN - 3])
                .unwrap();
            fused
                .read_some()
                .await;
            assert!(
                fused
                    .decoded()
                    .is_empty()
            );
            peer.write_all(&first[WIRE_HEADER_LEN - 3..WIRE_HEADER_LEN + 4])
                .unwrap();
            fused
                .read_some()
                .await;
            assert!(
                fused
                    .decoded()
                    .is_empty()
            );
            peer.write_all(&[&first[WIRE_HEADER_LEN + 4..], &second[..]].concat())
                .unwrap();

            let messages = fused
                .receive(2)
                .await;
            assert_eq!(message_types(&messages), [21, 22]);
            assert_eq!(messages[0].payload(), b"split across reads");
            assert_eq!(messages[1].payload(), b"whole");
        });
    }

    /// Bytes the other side wrote before it closed are decoded before the
    /// read that reports the close.
    #[test]
    fn eof_follows_the_data_written_before_it() {
        run_local(|| async {
            let (stream, mut peer) = StdUnixStream::pair().expect("failed to create socketpair");
            let mut fused = fuse(stream);
            peer.write_all(&[wire(31, b"tail", false), wire(32, b"", false)].concat())
                .unwrap();
            drop(peer);

            assert_eq!(
                message_types(
                    &fused
                        .receive(2)
                        .await
                ),
                [31, 32]
            );
            loop {
                fused
                    .serviced()
                    .await;
                match fused
                    .link
                    .read()
                    .expect("peer read failed")
                {
                    PeerRead::Eof => break,
                    PeerRead::NotReady => {}
                    PeerRead::Received => panic!("bytes after the close"),
                }
            }
        });
    }

    /// A half-close after the queue drained ends the stream after the last
    /// frame, and the other direction keeps working.
    #[test]
    fn shutdown_write_after_a_flush_ends_the_stream_after_the_last_frame() {
        run_local(|| async {
            let (stream, mut peer) = StdUnixStream::pair().expect("failed to create socketpair");
            let mut fused = fuse(stream);
            let mut expected = Vec::new();
            for message_type in 41..44 {
                fused
                    .link
                    .queue(frame(message_type, b"last", None))
                    .expect("frame encoding failed");
                expected.extend_from_slice(&wire(message_type, b"last", false));
            }
            fused
                .flush()
                .await;
            fused
                .link
                .shutdown_write()
                .expect("half-close failed");

            peer.set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut received = Vec::new();
            peer.read_to_end(&mut received)
                .expect("the half-closed stream never ended");
            assert_eq!(received, expected);

            peer.write_all(&wire(44, b"reply", false))
                .unwrap();
            assert_eq!(
                message_types(
                    &fused
                        .receive(1)
                        .await
                ),
                [44]
            );
        });
    }

    /// Frames before a malformed one still arrive; the malformed one is an
    /// `InvalidData` failure, which ends the peer.
    #[test]
    fn a_malformed_frame_is_invalid_data_after_the_frames_before_it() {
        run_local(|| async {
            let (stream, mut peer) = StdUnixStream::pair().expect("failed to create socketpair");
            let mut fused = fuse(stream);
            let mut malformed = wire(52, b"", false);
            // A frame length shorter than its own header.
            malformed[4..8].copy_from_slice(&1_u32.to_ne_bytes());
            peer.write_all(&[wire(51, b"ok", false), malformed].concat())
                .unwrap();

            fused
                .read_some()
                .await;
            let first = fused
                .link
                .next_message()
                .expect("the frame before the malformed one was rejected")
                .expect("the frame before the malformed one was lost");
            assert_eq!(
                first
                    .header()
                    .message_type,
                51
            );
            let error = fused
                .link
                .next_message()
                .expect_err("a malformed frame was accepted");
            assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        });
    }

    /// A short write means the socket is full for now. The peer must wait for
    /// its reader to make room rather than queue itself again and spend a
    /// role turn to learn about EAGAIN -- a slow client otherwise costs two
    /// turns for every chunk it drains.
    #[test]
    fn a_short_write_waits_for_the_reader() {
        run_local(|| async {
            let (stream, mut peer) = StdUnixStream::pair().expect("failed to create socketpair");
            rustix::net::sockopt::set_socket_send_buffer_size(&stream, 4096).unwrap();
            let mut fused = fuse(stream);
            let payload = vec![b's'; 8 * 1024];
            for message_type in 61..65 {
                fused
                    .link
                    .queue(frame(message_type, &payload, None))
                    .expect("frame encoding failed");
            }
            let total = fused.pending_bytes();

            // Take the service a new peer asks for, so only a re-queue after
            // the write can show up below.
            fused
                .serviced()
                .await;
            fused
                .write_some()
                .await;
            let written = total - fused.pending_bytes();
            assert!(written < total, "the socket took everything, so the write was not short");
            assert!(
                fused
                    .stays_idle()
                    .await,
                "a short write queued the peer again instead of waiting"
            );

            // Draining the reader makes room, which is a new edge.
            let mut drained = vec![0; written];
            peer.read_exact(&mut drained)
                .unwrap();
            fused
                .serviced()
                .await;
            fused
                .link
                .write()
                .expect("peer write failed");
            assert!(fused.pending_bytes() < total - written);
        });
    }

    #[test]
    fn real_socketpair_tail_precedes_reset_runs_in_bwrap() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let executable = std::env::current_exe().expect("missing unit-test executable");
        let status = Command::new("/usr/bin/timeout")
            .args([
                "--signal=TERM",
                "--kill-after=1s",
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
                RESET_CHILD_ENV,
                "1",
                "--chdir",
            ])
            .arg(root)
            .arg(executable)
            .args(["--exact", RESET_CHILD_TEST, "--nocapture", "--test-threads=1"])
            .status()
            .expect("failed to launch isolated peer reset child");
        assert!(status.success(), "isolated peer reset child failed: {status}");
    }

    #[test]
    fn real_socketpair_tail_precedes_reset_child() {
        if std::env::var_os(RESET_CHILD_ENV).is_none() {
            return;
        }

        run_local(|| async {
            let (mut stream, mut peer) = StdUnixStream::pair().expect("failed to create socketpair");
            let payload = b"tail\0before\xffreset";
            let incoming = wire(21, payload, false);

            // The peer leaves reverse-direction data unread, so its close must be
            // observed as the kernel's real ECONNRESET after the queued frame.
            stream
                .write_all(b"peer-unread")
                .unwrap();
            peer.write_all(&incoming)
                .unwrap();
            drop(peer);
            let mut fused = fuse(stream);

            let mut messages = fused
                .receive(1)
                .await;
            assert_eq!(
                messages[0].header(),
                PeerMessageHeader {
                    message_type: 21,
                    encoded_len: incoming.len() as u32,
                    peer_id: 8,
                    process_id: 1,
                }
            );
            assert_eq!(messages[0].payload(), payload);
            assert!(
                messages[0]
                    .take_descriptor()
                    .is_none()
            );

            let error = loop {
                fused
                    .serviced()
                    .await;
                match fused
                    .link
                    .read()
                {
                    Ok(PeerRead::NotReady) => {}
                    Ok(other) => panic!("the reset was read as {other:?}"),
                    Err(error) => break error,
                }
            };
            assert_eq!(error.kind(), io::ErrorKind::ConnectionReset);
            assert_eq!(error.raw_os_error(), Some(rustix::io::Errno::CONNRESET.raw_os_error()));
        });
    }

    /// Whether a passed descriptor still has an open copy somewhere.
    #[cfg(soma_internal_resource_probe)]
    fn passed_descriptor_is_open(peer: &mut StdUnixStream) -> bool {
        peer.set_nonblocking(true)
            .expect("failed to make the passed descriptor peer nonblocking");
        let mut byte = [0_u8; 1];
        matches!(peer.read(&mut byte), Err(error) if error.kind() == io::ErrorKind::WouldBlock)
    }

    /// Cross-check a count the ledger claims to have released: only closing the
    /// last copy of a descriptor makes the peer of its socket pair read zero
    /// bytes. The wait is bounded rather than instantaneous because a test
    /// child forked on another thread can briefly inherit a copy, which delays
    /// the EOF without making the close any less real.
    #[cfg(soma_internal_resource_probe)]
    fn assert_passed_descriptor_closed(peer: &mut StdUnixStream) {
        peer.set_nonblocking(false)
            .expect("failed to make the passed descriptor peer blocking");
        peer.set_read_timeout(Some(Duration::from_secs(5)))
            .expect("failed to bound the passed descriptor close observation");
        let mut byte = [0_u8; 1];
        assert_eq!(
            peer.read(&mut byte)
                .expect("passed descriptor peer read failed"),
            0,
            "the ledger released a descriptor that is still open"
        );
    }

    #[cfg(soma_internal_resource_probe)]
    #[test]
    fn real_socketpair_counts_a_passed_descriptor_until_its_last_copy_closes() {
        run_local(|| async {
            let (stream, peer) = StdUnixStream::pair().expect("failed to create socketpair");
            let mut fused = fuse(stream);

            // Outbound: the role owns the queued descriptor until the write
            // that hands the kernel a copy of it.
            let outbound_baseline = live_counts().descriptors;
            let (passed, mut passed_peer) = StdUnixStream::pair().unwrap();
            fused
                .link
                .queue(frame(11, b"out", Some(Descriptor::owned(OwnedFd::from(passed)))))
                .expect("the descriptor frame was rejected");
            assert_eq!(live_counts().descriptors - outbound_baseline, 1);

            fused
                .flush()
                .await;
            let (outbound, mut received_fds) = plain_recv(&peer).expect("the descriptor frame was not written");
            assert_eq!(outbound, wire(11, b"out", true));
            assert_eq!(
                live_counts().descriptors - outbound_baseline,
                0,
                "a completed write must close the sender's own copy"
            );

            // Reaching zero closed one copy, not the descriptor: the copy the
            // kernel made outlived the owner that was counted.
            let received = StdUnixStream::from(
                received_fds
                    .pop()
                    .expect("missing passed fd"),
            );
            assert!(
                passed_descriptor_is_open(&mut passed_peer),
                "the passed descriptor was closed instead of handed over"
            );
            drop(received);
            assert_passed_descriptor_closed(&mut passed_peer);

            // Inbound: acquired by `recvmsg`, counted while the role holds it,
            // released only when the decoded message is dropped.
            let inbound_baseline = live_counts().descriptors;
            let (inbound_fd, mut inbound_peer) = StdUnixStream::pair().unwrap();
            plain_send(&peer, &wire(12, b"in", true), &[inbound_fd.as_fd()]);
            // The sender is done with it, so once the link has received the
            // frame the role holds the only copy left.
            drop(inbound_fd);

            let mut inbound = fused
                .receive(1)
                .await
                .pop()
                .unwrap();
            assert_eq!(inbound.payload(), b"in");
            let inbound_descriptor = inbound.take_descriptor();
            assert!(inbound_descriptor.is_some());
            assert_eq!(live_counts().descriptors - inbound_baseline, 1);
            assert!(passed_descriptor_is_open(&mut inbound_peer), "the role holds the only remaining copy");

            drop(inbound);
            drop(inbound_descriptor);
            assert_eq!(live_counts().descriptors - inbound_baseline, 0);
            assert_passed_descriptor_closed(&mut inbound_peer);
        });
    }

    /// Linux ends a read after the message that carried descriptors, so a
    /// short read with descriptors does not mean the socket is drained. Two
    /// descriptor frames sent back to back -- a client's `IDENTIFY_STDIN` and
    /// `IDENTIFY_STDOUT` -- must both arrive without a new edge.
    #[test]
    fn a_read_that_carried_descriptors_keeps_reading_what_follows() {
        run_local(|| async {
            let (stream, peer) = StdUnixStream::pair().expect("failed to create socketpair");
            let mut fused = fuse(stream);
            let (first, _first_peer) = StdUnixStream::pair().unwrap();
            let (second, _second_peer) = StdUnixStream::pair().unwrap();
            plain_send(&peer, &wire(14, b"stdin", true), &[first.as_fd()]);
            plain_send(&peer, &wire(15, b"stdout", true), &[second.as_fd()]);

            let messages = fused
                .receive(2)
                .await;
            assert_eq!(message_types(&messages), [14, 15]);
            assert!(
                messages
                    .into_iter()
                    .all(|mut message| message
                        .take_descriptor()
                        .is_some())
            );
        });
    }

    /// A frame binds one descriptor. Any others that arrived with it -- a
    /// surplus one the kernel delivered, and one it truncated for want of
    /// control space -- must be closed, not left open or uncounted.
    #[cfg(soma_internal_resource_probe)]
    #[test]
    fn surplus_and_truncated_descriptors_are_closed() {
        run_local(|| async {
            let (stream, peer) = StdUnixStream::pair().expect("failed to create socketpair");
            let mut fused = fuse(stream);
            let baseline = live_counts().descriptors;
            let pairs: Vec<_> = (0..3)
                .map(|_| StdUnixStream::pair().expect("failed to create descriptor"))
                .collect();
            let passed: Vec<_> = pairs
                .iter()
                .map(|(fd, _)| fd.as_fd())
                .collect();
            plain_send(&peer, &wire(13, b"fds", true), &passed);
            // The sender is done with its copies.
            let mut others: Vec<_> = pairs
                .into_iter()
                .map(|(_, other)| other)
                .collect();

            let mut message = fused
                .receive(1)
                .await
                .pop()
                .unwrap();
            let kept = message
                .take_descriptor()
                .expect("the frame bound no descriptor");
            assert_eq!(live_counts().descriptors - baseline, 1, "only the bound descriptor may still be held");
            assert_passed_descriptor_closed(&mut others[1]);
            assert_passed_descriptor_closed(&mut others[2]);
            assert!(passed_descriptor_is_open(&mut others[0]));

            drop(kept);
            assert_passed_descriptor_closed(&mut others[0]);
        });
    }

    /// Bytes and storage counted on this thread beyond `baseline`.
    #[cfg(soma_internal_resource_probe)]
    fn counted_payload(baseline: (usize, usize)) -> (usize, usize) {
        let counts = live_counts();
        (counts.payload_bytes - baseline.0, counts.payload_storage - baseline.1)
    }

    #[cfg(soma_internal_resource_probe)]
    fn payload_baseline() -> (usize, usize) {
        let counts = live_counts();
        (counts.payload_bytes, counts.payload_storage)
    }

    /// A peer that stops dispatching mid-read -- killed, or removed by its own
    /// dispatch -- keeps the rest of the read undecoded, and frames it has not
    /// written stay queued. Both stay counted until the peer is dropped.
    #[cfg(soma_internal_resource_probe)]
    #[test]
    fn an_undecoded_read_and_unwritten_frames_stay_counted_until_the_peer_drops() {
        run_local(|| async {
            let (stream, mut peer) = StdUnixStream::pair().expect("failed to create socketpair");
            let mut fused = fuse(stream);
            let payload = b"undecoded";
            const FRAMES: usize = 3;
            peer.write_all(&wire(71, payload, false).repeat(FRAMES))
                .unwrap();

            let baseline = payload_baseline();
            fused
                .read_some()
                .await;
            let first = fused
                .link
                .next_message()
                .unwrap();
            assert!(first.is_some());
            let frame_len = WIRE_HEADER_LEN + payload.len();
            // A read this small never grows the receive buffer.
            let undecoded = (frame_len * (FRAMES - 1), INITIAL_RECV_BUFFER_LEN);
            assert_eq!(counted_payload(baseline), undecoded);

            fused
                .link
                .queue(frame(72, b"queued", None))
                .expect("frame encoding failed");
            let (bytes, storage) = counted_payload(baseline);
            assert_eq!(bytes, undecoded.0 + WIRE_HEADER_LEN + b"queued".len());
            assert!(storage >= undecoded.1 + WIRE_HEADER_LEN + b"queued".len());

            drop(fused);
            assert_eq!(
                counted_payload(baseline),
                (0, 0),
                "a dropped peer must release everything it was holding"
            );
        });
    }

    /// A short-lived peer's small reads never pay for the full upstream read
    /// size; a read that fills the buffer grows it before the next read, and
    /// the frames still arrive whole and in order.
    #[test]
    fn a_full_read_grows_the_receive_buffer_for_the_next_read() {
        run_local(|| async {
            let (stream, mut peer) = StdUnixStream::pair().expect("failed to create socketpair");
            let mut fused = fuse(stream);
            let mut received = Vec::new();

            peer.write_all(&wire(1, b"small", false))
                .unwrap();
            received.extend(message_types(
                &fused
                    .receive(1)
                    .await,
            ));
            assert_eq!(
                fused
                    .link
                    .recv_buffer
                    .len(),
                INITIAL_RECV_BUFFER_LEN
            );

            let payload = vec![b'b'; 1000];
            let frames = 2..40;
            let burst: Vec<u8> = frames
                .clone()
                .flat_map(|message_type| wire(message_type, &payload, false))
                .collect();
            assert!(burst.len() > INITIAL_RECV_BUFFER_LEN);
            peer.write_all(&burst)
                .unwrap();
            fused
                .read_some()
                .await;
            received.extend(message_types(&fused.decoded()));
            assert_eq!(
                fused
                    .link
                    .recv_buffer
                    .len(),
                INITIAL_RECV_BUFFER_LEN,
                "the read that filled the buffer must still land in it"
            );
            fused
                .read_some()
                .await;
            received.extend(message_types(&fused.decoded()));
            assert_eq!(
                fused
                    .link
                    .recv_buffer
                    .len(),
                RECV_BUFFER_LEN
            );

            let expected: Vec<u32> = std::iter::once(1)
                .chain(frames)
                .collect();
            assert_eq!(received, expected, "frames were lost or reordered");
        });
    }

    #[test]
    fn listener_handoff_holds_one_pending_connection_and_cancels() {
        let runtime = build_current_thread().expect("failed to build runtime");
        let local = LocalSet::new();
        runtime.block_on(local.run_until(async {
            let id = LISTENER_TEST_ID.fetch_add(1, Ordering::Relaxed);
            let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("_ref/tmp")
                .join(format!("wp4-listener-{}-{id}.sock", std::process::id()));
            let _ = std::fs::remove_file(&path);
            let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
            listener
                .set_nonblocking(true)
                .unwrap();
            let listener = tokio::net::UnixListener::from_std(listener).unwrap();
            let mut resources = IoResources::default();
            let resource = resources
                .try_register(UnregisteredResource::listener(listener), ModelLink::Role)
                .unwrap();
            let source = resources
                .source(resource)
                .unwrap();
            let lease = resources
                .try_lease_transport(resource)
                .unwrap();
            let (accepted, mut accepted_receiver) = accepted_input_channel();
            let handoff = accepted.clone();
            let (cancel, cancel_receiver) = watch::channel(false);
            let (data, _data_receiver) = data_entry();
            let task = tokio::task::spawn_local(run_listener(
                source,
                lease,
                accepted,
                cancel_receiver,
                ResourceFlowProducer::new(source, data),
            ));

            let first = StdUnixStream::connect(&path).unwrap();
            let second = StdUnixStream::connect(&path).unwrap();
            timeout(Duration::from_secs(2), async {
                while handoff
                    .try_reserve()
                    .is_ok()
                {
                    tokio::task::yield_now().await;
                }
            })
            .await
            .expect("listener did not fill its single handoff slot");
            tokio::task::yield_now().await;
            assert!(matches!(handoff.try_reserve(), Err(TrySendError::Full(()))));

            let first_accepted = accepted_receiver
                .recv()
                .await
                .unwrap();
            assert_eq!(first_accepted.source, source);
            let second_accepted = timeout(Duration::from_secs(2), accepted_receiver.recv())
                .await
                .expect("pending accepted connection did not advance")
                .unwrap();
            assert_eq!(second_accepted.source, source);
            drop((first, second, first_accepted, second_accepted));

            cancel.send_replace(true);
            timeout(Duration::from_secs(2), task)
                .await
                .expect("listener cancellation timed out")
                .expect("listener task panicked");
            std::fs::remove_file(path).unwrap();
        }));
    }
}
