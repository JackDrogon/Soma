use std::io::{self, IoSlice, IoSliceMut};
use std::mem::MaybeUninit;
use std::os::fd::AsFd;

use rustix::net::{
    RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, ReturnFlags, SendAncillaryBuffer,
    SendAncillaryMessage, SendFlags, Shutdown, recvmsg, sendmsg, shutdown,
};
use tokio::io::Interest;
use tokio::sync::{mpsc, watch};
use tokio::time::{Duration, sleep};

use crate::runtime::flow::{
    IoTaskExit, ResourceEpoch, ResourceFlowProducer, TaskResiduals, TerminalCause,
};
use crate::runtime::io::TransportTaskResource;

use super::codec::{EncodedPeerFrame, PeerMessageCodec, ReceivedDescriptors};
use super::owned::PeerMessage;

pub(crate) const PEER_OUTPUT_CAPACITY: usize = 32;
pub(crate) const PEER_INPUT_CAPACITY: usize = 64;
pub(crate) const PEER_LIFECYCLE_CAPACITY: usize = 64;
pub(crate) const ACCEPTED_CONNECTION_CAPACITY: usize = 1;
const RECV_BUFFER_LEN: usize = 65_535;

pub(crate) struct PeerInput {
    pub(crate) source: ResourceEpoch,
    pub(crate) message: PeerMessage,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PeerTerminalCause {
    Eof,
    Cancelled,
    Failed(io::ErrorKind, Option<i32>),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct PeerTerminal {
    pub(crate) source: ResourceEpoch,
    pub(crate) cause: PeerTerminalCause,
}

pub(crate) type PeerOutputSender = mpsc::Sender<PeerMessage>;
pub(crate) type PeerOutputReceiver = mpsc::Receiver<PeerMessage>;
pub(crate) type PeerInputSender = mpsc::Sender<PeerInput>;
pub(crate) type PeerInputReceiver = mpsc::Receiver<PeerInput>;
pub(crate) type PeerTerminalSender = mpsc::Sender<PeerTerminal>;
pub(crate) type PeerTerminalReceiver = mpsc::Receiver<PeerTerminal>;
pub(crate) struct AcceptedInput {
    pub(crate) source: ResourceEpoch,
    pub(crate) connection: crate::ipc::owned::AcceptedConnection,
}
pub(crate) type AcceptedInputSender = mpsc::Sender<AcceptedInput>;
pub(crate) type AcceptedInputReceiver = mpsc::Receiver<AcceptedInput>;

pub(crate) fn peer_output_channel() -> (PeerOutputSender, PeerOutputReceiver) {
    mpsc::channel(PEER_OUTPUT_CAPACITY)
}

pub(crate) fn peer_input_channel() -> (PeerInputSender, PeerInputReceiver) {
    mpsc::channel(PEER_INPUT_CAPACITY)
}

pub(crate) fn peer_terminal_channel() -> (PeerTerminalSender, PeerTerminalReceiver) {
    mpsc::channel(PEER_LIFECYCLE_CAPACITY)
}

pub(crate) fn accepted_input_channel() -> (AcceptedInputSender, AcceptedInputReceiver) {
    mpsc::channel(ACCEPTED_CONNECTION_CAPACITY)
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
    let cause = loop {
        if *cancel.borrow() {
            break TerminalCause::Cancelled;
        }
        let accept = tokio::select! {
            biased;
            changed = cancel.changed() => {
                let _ = changed;
                break TerminalCause::Cancelled;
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
                        break TerminalCause::Cancelled;
                    }
                    permit = accepted.clone().reserve_owned() => permit,
                };
                match permit {
                    Ok(permit) => {
                        permit.send(AcceptedInput { source, connection });
                    }
                    Err(_) => {
                        break TerminalCause::Failed(crate::runtime::flow::IoFailure::from_parts(
                            io::ErrorKind::BrokenPipe,
                            None,
                        ));
                    }
                }
            }
            Err(error) if matches!(error.raw_os_error(), Some(24) | Some(23)) => {
                tokio::select! {
                    biased;
                    changed = cancel.changed() => {
                        let _ = changed;
                        break TerminalCause::Cancelled;
                    }
                    _ = sleep(Duration::from_secs(1)) => {}
                }
            }
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock
                        | io::ErrorKind::Interrupted
                        | io::ErrorKind::ConnectionAborted
                ) => {}
            Err(error) => {
                panic!("server listener accept failed: {error}");
            }
        }
    };
    IoTaskExit::new(
        source,
        producer.read_fence(cause),
        producer.write_fence(TerminalCause::Drained),
        TaskResiduals::default(),
    )
}

pub(crate) struct PeerTransport {
    source: ResourceEpoch,
    resource: TransportTaskResource,
    output: PeerOutputReceiver,
    input: PeerInputSender,
    terminal: PeerTerminalSender,
    cancel: watch::Receiver<bool>,
    writes_completed: watch::Sender<u64>,
    writes_completed_count: u64,
    shutdown_wr: watch::Sender<bool>,
    codec: PeerMessageCodec,
    producer: ResourceFlowProducer,
    current_write: Option<EncodedPeerFrame>,
    read_batch: Option<ReadBatch>,
    pending_input: Option<PeerMessage>,
    output_closed: bool,
    read_eof: bool,
    shutdown_wr_done: bool,
    terminal_notified: bool,
}

enum TransportWake {
    Cancelled,
    InputPermit(Result<mpsc::OwnedPermit<PeerInput>, mpsc::error::SendError<()>>),
    Output(Option<PeerMessage>),
    Read(io::Result<tokio::io::Ready>),
    Write(io::Result<tokio::io::Ready>),
}

struct ReadBatch {
    bytes: Vec<u8>,
    consumed: usize,
    descriptors: ReceivedDescriptors,
}

impl PeerTransport {
    pub(crate) fn new(
        source: ResourceEpoch,
        resource: TransportTaskResource,
        output: PeerOutputReceiver,
        input: PeerInputSender,
        terminal: PeerTerminalSender,
        cancel: watch::Receiver<bool>,
        writes_completed: watch::Sender<u64>,
        shutdown_wr: watch::Sender<bool>,
        producer: ResourceFlowProducer,
    ) -> Self {
        Self {
            source,
            resource,
            output,
            input,
            terminal,
            cancel,
            writes_completed,
            writes_completed_count: 0,
            shutdown_wr,
            codec: PeerMessageCodec::default(),
            producer,
            current_write: None,
            read_batch: None,
            pending_input: None,
            output_closed: false,
            read_eof: false,
            shutdown_wr_done: false,
            terminal_notified: false,
        }
    }

    pub(crate) async fn run(mut self) -> IoTaskExit {
        let cause = loop {
            if *self.cancel.borrow() {
                break PeerTerminalCause::Cancelled;
            }
            if let Err(error) = self.advance_local_state() {
                break terminal_from_error(&error);
            }
            if self.read_eof && self.shutdown_wr_done {
                break PeerTerminalCause::Eof;
            }

            let wants_read =
                !self.read_eof && self.pending_input.is_none() && self.read_batch.is_none();
            let wants_write = self.current_write.is_some();
            let stream = self
                .resource
                .stream()
                .expect("peer transport lost stream lease");

            let input = self.input.clone();
            let wake = tokio::select! {
                biased;
                changed = self.cancel.changed() => {
                    let _ = changed;
                    TransportWake::Cancelled
                }
                permit = input.reserve_owned(), if self.pending_input.is_some() => {
                    TransportWake::InputPermit(permit)
                }
                message = self.output.recv(), if self.current_write.is_none() && !self.output_closed => {
                    TransportWake::Output(message)
                }
                ready = stream.ready(Interest::READABLE), if wants_read => {
                    TransportWake::Read(ready)
                }
                ready = stream.ready(Interest::WRITABLE), if wants_write => {
                    TransportWake::Write(ready)
                }
            };
            match wake {
                TransportWake::Cancelled => break PeerTerminalCause::Cancelled,
                TransportWake::InputPermit(permit) => match permit {
                    Ok(permit) => {
                        let message = self
                            .pending_input
                            .take()
                            .expect("reserved input without pending frame");
                        permit.send(PeerInput {
                            source: self.source,
                            message,
                        });
                    }
                    Err(_) => break PeerTerminalCause::Failed(io::ErrorKind::BrokenPipe, None),
                },
                TransportWake::Output(message) => match message {
                    Some(message) => match self.codec.encode(message) {
                        Ok(frame) => self.current_write = Some(frame),
                        Err(_) => {
                            break PeerTerminalCause::Failed(io::ErrorKind::InvalidData, None);
                        }
                    },
                    None => self.output_closed = true,
                },
                TransportWake::Read(ready) => match ready.and_then(|_| self.recv_once()) {
                    Ok(()) => {}
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                    Err(error) => break terminal_from_error(&error),
                },
                TransportWake::Write(ready) => match ready.and_then(|_| self.send_once()) {
                    Ok(()) => {}
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                    Err(error) => break terminal_from_error(&error),
                },
            }
        };

        if !self.terminal_notified {
            let _ = self
                .terminal
                .send(PeerTerminal {
                    source: self.source,
                    cause,
                })
                .await;
        }
        let terminal_cause = match cause {
            PeerTerminalCause::Eof => TerminalCause::Eof,
            PeerTerminalCause::Cancelled => TerminalCause::Cancelled,
            PeerTerminalCause::Failed(kind, raw_os_error) => TerminalCause::Failed(
                crate::runtime::flow::IoFailure::from_parts(kind, raw_os_error),
            ),
        };
        IoTaskExit::new(
            self.source,
            self.producer.read_fence(terminal_cause),
            self.producer.write_fence(terminal_cause),
            TaskResiduals::default(),
        )
    }

    fn advance_local_state(&mut self) -> io::Result<()> {
        if self.pending_input.is_none() {
            self.decode_batch()?;
        }
        if self.pending_input.is_none()
            && self.current_write.is_none()
            && let Some(message) = self.output.try_recv().ok()
        {
            self.current_write =
                Some(self.codec.encode(message).map_err(|_| {
                    io::Error::new(io::ErrorKind::InvalidData, "invalid peer frame")
                })?);
        }
        if self.output.is_closed() && self.output.is_empty() && self.current_write.is_none() {
            self.output_closed = true;
        }
        if self.output_closed && self.current_write.is_none() && !self.shutdown_wr_done {
            let stream = self
                .resource
                .stream()
                .expect("peer transport lost stream lease");
            shutdown(stream.as_fd(), Shutdown::Write).map_err(errno_to_io)?;
            self.shutdown_wr_done = true;
            self.shutdown_wr.send_replace(true);
        }
        Ok(())
    }

    fn decode_batch(&mut self) -> io::Result<()> {
        let Some(batch) = self.read_batch.as_mut() else {
            return Ok(());
        };
        while batch.consumed < batch.bytes.len() && self.pending_input.is_none() {
            let progress = self
                .codec
                .decode(&batch.bytes[batch.consumed..], &mut batch.descriptors)
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "malformed peer frame"))?;
            let consumed = progress.consumed();
            batch.consumed += consumed;
            if let Some(message) = progress.into_message() {
                match self.input.try_send(PeerInput {
                    source: self.source,
                    message,
                }) {
                    Ok(()) => {}
                    Err(mpsc::error::TrySendError::Full(input)) => {
                        self.pending_input = Some(input.message);
                    }
                    Err(mpsc::error::TrySendError::Closed(_)) => {
                        return Err(io::Error::new(
                            io::ErrorKind::BrokenPipe,
                            "peer input route closed",
                        ));
                    }
                }
            }
            if consumed == 0 {
                break;
            }
        }
        if batch.consumed == batch.bytes.len() {
            self.read_batch = None;
        }
        Ok(())
    }

    fn recv_once(&mut self) -> io::Result<()> {
        let stream = self
            .resource
            .stream()
            .expect("peer transport lost stream lease");
        let mut bytes = vec![0; RECV_BUFFER_LEN];
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
        let mut ancillary = RecvAncillaryBuffer::new(&mut space);
        let received = stream.try_io(Interest::READABLE, || {
            let mut iov = [IoSliceMut::new(&mut bytes)];
            recvmsg(stream.as_fd(), &mut iov, &mut ancillary, RecvFlags::empty())
                .map_err(errno_to_io)
        })?;
        if received.bytes == 0 {
            self.read_eof = true;
            if self
                .terminal
                .try_send(PeerTerminal {
                    source: self.source,
                    cause: PeerTerminalCause::Eof,
                })
                .is_ok()
            {
                self.terminal_notified = true;
            }
            return Ok(());
        }
        bytes.truncate(received.bytes);
        let truncated = received.flags.contains(ReturnFlags::CTRUNC);
        let mut descriptors = Vec::new();
        for message in ancillary.drain() {
            if let RecvAncillaryMessage::ScmRights(rights) = message {
                descriptors.extend(rights);
            }
        }
        self.read_batch = Some(ReadBatch {
            bytes,
            consumed: 0,
            descriptors: ReceivedDescriptors::new(descriptors, truncated),
        });
        self.decode_batch()
    }

    fn send_once(&mut self) -> io::Result<()> {
        let stream = self
            .resource
            .stream()
            .expect("peer transport lost stream lease");
        let frame = self
            .current_write
            .as_mut()
            .expect("writable branch without a frame");
        let written = stream.try_io(Interest::WRITABLE, || {
            let iov = [IoSlice::new(frame.remaining_bytes())];
            let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
            let mut ancillary = SendAncillaryBuffer::new(&mut space);
            if let Some(descriptor) = frame.descriptor_for_next_write() {
                let descriptors = [descriptor];
                if !ancillary.push(SendAncillaryMessage::ScmRights(&descriptors)) {
                    return Err(io::Error::other(
                        "SCM_RIGHTS control buffer rejected descriptor",
                    ));
                }
                return sendmsg(stream.as_fd(), &iov, &mut ancillary, SendFlags::empty())
                    .map_err(errno_to_io);
            }
            sendmsg(stream.as_fd(), &iov, &mut ancillary, SendFlags::empty()).map_err(errno_to_io)
        })?;
        if written == 0 {
            return Err(io::Error::new(
                io::ErrorKind::WriteZero,
                "peer sendmsg made no progress",
            ));
        }
        frame
            .advance(written)
            .map_err(|_| io::Error::other("peer sendmsg exceeded frame"))?;
        let _ = self.producer.try_report_write(written);
        if frame.is_complete() {
            self.current_write = None;
            self.writes_completed_count = self.writes_completed_count.wrapping_add(1);
            self.writes_completed
                .send_replace(self.writes_completed_count);
        }
        Ok(())
    }
}

fn errno_to_io(error: rustix::io::Errno) -> io::Error {
    let raw = error.raw_os_error();
    if error == rustix::io::Errno::NOBUFS {
        io::Error::from(io::ErrorKind::WouldBlock)
    } else {
        io::Error::from_raw_os_error(raw)
    }
}

fn terminal_from_error(error: &io::Error) -> PeerTerminalCause {
    PeerTerminalCause::Failed(error.kind(), error.raw_os_error())
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixStream as StdUnixStream;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tokio::net::UnixStream;
    use tokio::task::LocalSet;
    use tokio::time::{Duration, timeout};

    use super::*;
    use crate::ipc::codec::WIRE_HEADER_LEN;
    use crate::ipc::imsg::IMSG_FD_MARK;
    use crate::ipc::owned::{PeerMessage, PeerMessageHeader};
    use crate::runtime::build_current_thread;
    use crate::runtime::flow::data_entry;
    use crate::runtime::io::{IoResources, ModelLink, UnregisteredResource};

    static LISTENER_TEST_ID: AtomicUsize = AtomicUsize::new(0);

    fn frame(message_type: u32, payload: &[u8], descriptor: Option<OwnedFd>) -> PeerMessage {
        PeerMessage::try_copy(
            PeerMessageHeader {
                message_type,
                encoded_len: 0,
                peer_id: 8,
                process_id: 1,
            },
            payload,
            descriptor,
        )
        .expect("test frame allocation failed")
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

    #[test]
    fn real_socketpair_scm_rights_and_full_input_keep_duplex_progress() {
        let runtime = build_current_thread().expect("failed to build runtime");
        let local = LocalSet::new();
        runtime.block_on(local.run_until(async {
            let (stream, peer) = StdUnixStream::pair().expect("failed to create socketpair");
            stream.set_nonblocking(true).unwrap();
            peer.set_nonblocking(true).unwrap();
            let stream = UnixStream::from_std(stream).unwrap();
            let mut resources = IoResources::default();
            let resource = resources
                .try_register(UnregisteredResource::Stream(stream), ModelLink::Role)
                .unwrap();
            let source = resources.source(resource).unwrap();
            let lease = resources.try_lease_transport(resource).unwrap();
            let (output, output_receiver) = peer_output_channel();
            let (input, mut input_receiver) = peer_input_channel();
            let (terminal, _terminal_receiver) = peer_terminal_channel();
            let (cancel, cancel_receiver) = watch::channel(false);
            let (writes, _writes_receiver) = watch::channel(0);
            let (shutdown, _shutdown_receiver) = watch::channel(false);
            let (data, _data_receiver) = data_entry();
            let task = tokio::task::spawn_local(
                PeerTransport::new(
                    source,
                    lease,
                    output_receiver,
                    input,
                    terminal,
                    cancel_receiver,
                    writes,
                    shutdown,
                    ResourceFlowProducer::new(source, data),
                )
                .run(),
            );

            let (passed, mut passed_peer) = StdUnixStream::pair().unwrap();
            output
                .send(frame(11, b"out", Some(OwnedFd::from(passed))))
                .await
                .unwrap();
            let mut outbound = Vec::new();
            let mut received_fd = None;
            timeout(Duration::from_secs(2), async {
                while outbound.len() < WIRE_HEADER_LEN + 3 {
                    let mut bytes = [0_u8; 64];
                    let mut control_space =
                        [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
                    let mut control = RecvAncillaryBuffer::new(&mut control_space);
                    let result = recvmsg(
                        peer.as_fd(),
                        &mut [IoSliceMut::new(&mut bytes)],
                        &mut control,
                        RecvFlags::empty(),
                    );
                    match result {
                        Ok(result) => {
                            outbound.extend_from_slice(&bytes[..result.bytes]);
                            for message in control.drain() {
                                if let RecvAncillaryMessage::ScmRights(mut rights) = message {
                                    received_fd = rights.next();
                                }
                            }
                        }
                        Err(error) if error == rustix::io::Errno::AGAIN => {
                            tokio::task::yield_now().await;
                        }
                        Err(error) => panic!("recvmsg failed: {error}"),
                    }
                }
            })
            .await
            .expect("transport did not write frame");
            assert_eq!(&outbound[WIRE_HEADER_LEN..], b"out");
            let mut received_stream = StdUnixStream::from(received_fd.expect("missing passed fd"));
            received_stream.set_nonblocking(false).unwrap();
            passed_peer.write_all(b"fd").unwrap();
            let mut fd_bytes = [0; 2];
            received_stream.read_exact(&mut fd_bytes).unwrap();
            assert_eq!(&fd_bytes, b"fd");

            let (incoming_fd, _incoming_peer) = StdUnixStream::pair().unwrap();
            let incoming = wire(12, b"in", true);
            let borrowed = [incoming_fd.as_fd()];
            let mut control_space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
            let mut control = SendAncillaryBuffer::new(&mut control_space);
            assert!(control.push(SendAncillaryMessage::ScmRights(&borrowed)));
            sendmsg(
                peer.as_fd(),
                &[IoSlice::new(&incoming)],
                &mut control,
                SendFlags::empty(),
            )
            .unwrap();
            let incoming = timeout(Duration::from_secs(2), input_receiver.recv())
                .await
                .expect("transport did not decode frame")
                .expect("input route closed");
            assert_eq!(incoming.message.payload(), b"in");
            assert!(incoming.message.descriptor().is_some());

            let empty = wire(13, &[], false);
            let burst = empty.repeat(PEER_INPUT_CAPACITY + 1);
            sendmsg(
                peer.as_fd(),
                &[IoSlice::new(&burst)],
                &mut SendAncillaryBuffer::default(),
                SendFlags::empty(),
            )
            .unwrap();
            timeout(Duration::from_secs(2), async {
                while input_receiver.len() != PEER_INPUT_CAPACITY {
                    tokio::task::yield_now().await;
                }
            })
            .await
            .expect("input queue did not fill");
            output.send(frame(14, b"reverse", None)).await.unwrap();
            timeout(Duration::from_secs(2), async {
                let mut bytes = [0_u8; 64];
                loop {
                    let mut control = RecvAncillaryBuffer::default();
                    match recvmsg(
                        peer.as_fd(),
                        &mut [IoSliceMut::new(&mut bytes)],
                        &mut control,
                        RecvFlags::empty(),
                    ) {
                        Ok(result) if result.bytes != 0 => {
                            assert_eq!(&bytes[WIRE_HEADER_LEN..result.bytes], b"reverse");
                            break;
                        }
                        Err(error) if error == rustix::io::Errno::AGAIN => {
                            tokio::task::yield_now().await;
                        }
                        result => panic!("unexpected reverse receive: {result:?}"),
                    }
                }
            })
            .await
            .expect("full input queue starved reverse write");

            cancel.send_replace(true);
            timeout(Duration::from_secs(2), task)
                .await
                .expect("transport cancellation timed out")
                .expect("transport task panicked");
        }));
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
            listener.set_nonblocking(true).unwrap();
            let listener = tokio::net::UnixListener::from_std(listener).unwrap();
            let mut resources = IoResources::default();
            let resource = resources
                .try_register(UnregisteredResource::Listener(listener), ModelLink::Role)
                .unwrap();
            let source = resources.source(resource).unwrap();
            let lease = resources.try_lease_transport(resource).unwrap();
            let (accepted, mut accepted_receiver) = accepted_input_channel();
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
                while accepted_receiver.len() != 1 {
                    tokio::task::yield_now().await;
                }
            })
            .await
            .expect("listener did not fill its single handoff slot");
            tokio::task::yield_now().await;
            assert_eq!(accepted_receiver.len(), 1);

            let first_accepted = accepted_receiver.recv().await.unwrap();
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
