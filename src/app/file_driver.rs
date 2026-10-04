use std::io;

use rustix::io::{read, write};
use tokio::io::Interest;
use tokio::sync::watch;

use crate::runtime::channel::{self, Queued};
use crate::runtime::flow::{
    IoFailure, IoTaskExit, PendingWrite, ResourceEpoch, ResourceFlowProducer, TerminalCause, TransitBytes,
};
use crate::runtime::io::PollableTaskResource;

const FILE_EVENT_CAPACITY: usize = 64;
const FILE_OUTPUT_CAPACITY: usize = 32;
const FILE_READ_QUANTUM: usize = 16 * 1024;

pub(crate) enum FileDriverEvent {
    Data {
        source: ResourceEpoch,
        /// Owned by the event until the driver hands it to the client file,
        /// which then reports the same bytes from its own buffer.
        bytes: TransitBytes,
    },
    WriteProgress {
        source: ResourceEpoch,
        bytes: usize,
    },
    Done {
        source: ResourceEpoch,
        result: io::Result<()>,
    },
}

/// A file event's bytes are already witnessed by the transit buffer inside it,
/// so the channel adds nothing of its own.
impl Queued for FileDriverEvent {
    #[cfg(soma_internal_resource_probe)]
    fn queued_payload(&self) -> (usize, usize) {
        (0, 0)
    }
}

pub(crate) type FileEventSender = channel::Sender<FileDriverEvent>;
pub(crate) type FileEventReceiver = channel::Receiver<FileDriverEvent>;
pub(crate) type FileOutputSender = channel::Sender<Vec<u8>>;
pub(crate) type FileOutputReceiver = channel::Receiver<Vec<u8>>;

pub(crate) fn file_event_channel() -> (FileEventSender, FileEventReceiver) {
    channel::bounded(FILE_EVENT_CAPACITY)
}

pub(crate) fn file_output_channel() -> (FileOutputSender, FileOutputReceiver) {
    channel::bounded(FILE_OUTPUT_CAPACITY)
}

pub(crate) enum FileTaskMode {
    Read,
    Write(FileOutputReceiver),
}

pub(crate) struct FileTransport {
    source: ResourceEpoch,
    resource: PollableTaskResource,
    mode: Option<FileTaskMode>,
    events: FileEventSender,
    cancel: watch::Receiver<bool>,
    producer: ResourceFlowProducer,
}

impl FileTransport {
    pub(crate) fn new(
        source: ResourceEpoch,
        resource: PollableTaskResource,
        mode: FileTaskMode,
        events: FileEventSender,
        cancel: watch::Receiver<bool>,
        producer: ResourceFlowProducer,
    ) -> Self {
        Self {
            source,
            resource,
            mode: Some(mode),
            events,
            cancel,
            producer,
        }
    }

    pub(crate) async fn run(mut self) -> IoTaskExit {
        let terminal = match self
            .mode
            .take()
            .expect("file task has no mode")
        {
            FileTaskMode::Read => {
                self.read_all()
                    .await
            }
            FileTaskMode::Write(mut output) => {
                self.write_all(&mut output)
                    .await
            }
        };
        let result = match terminal {
            TerminalCause::Failed(failure) => match failure.raw_os_error() {
                Some(error) => Err(io::Error::from_raw_os_error(error)),
                None => Ok(()),
            },
            _ => Ok(()),
        };
        let _ = self
            .events
            .send(FileDriverEvent::Done {
                source: self.source,
                result,
            })
            .await;
        IoTaskExit::new(
            self.source,
            self.producer
                .write_fence(terminal),
        )
    }

    async fn read_all(&mut self) -> TerminalCause {
        loop {
            if *self
                .cancel
                .borrow()
            {
                return TerminalCause::Cancelled;
            }
            tokio::select! {
                biased;
                changed = self.cancel.changed() => {
                    let _ = changed;
                    return TerminalCause::Cancelled;
                }
                ready = self.resource.registration().ready(Interest::READABLE) => {
                    if let Err(error) = ready {
                        return failed(&error);
                    }
                }
            }
            let mut bytes = vec![0; FILE_READ_QUANTUM];
            match self
                .resource
                .registration()
                .try_io(Interest::READABLE, |lease| read(lease, &mut bytes).map_err(io::Error::from))
            {
                Ok(0) => return TerminalCause::Eof,
                Ok(length) => {
                    bytes.truncate(length);
                    if self
                        .events
                        .send(FileDriverEvent::Data {
                            source: self.source,
                            bytes: TransitBytes::hold(bytes),
                        })
                        .await
                        .is_err()
                    {
                        return TerminalCause::Failed(IoFailure::from_parts(io::ErrorKind::BrokenPipe, None));
                    }
                }
                Err(error) if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => {
                }
                Err(error) => return failed(&error),
            }
        }
    }

    async fn write_all(&mut self, output: &mut FileOutputReceiver) -> TerminalCause {
        // The chunk leaves the owner's queue to get here, so while the task
        // holds it nothing else in the role counts these bytes.
        while let Some(bytes) = output
            .recv()
            .await
        {
            let mut pending = PendingWrite::hold(bytes);
            while !pending.is_drained() {
                if *self
                    .cancel
                    .borrow()
                {
                    return TerminalCause::Cancelled;
                }
                tokio::select! {
                    biased;
                    changed = self.cancel.changed() => {
                        let _ = changed;
                        return TerminalCause::Cancelled;
                    }
                    ready = self.resource.registration().ready(Interest::WRITABLE) => {
                        if let Err(error) = ready {
                            return failed(&error);
                        }
                    }
                }
                match self
                    .resource
                    .registration()
                    .try_io(Interest::WRITABLE, |lease| {
                        write(lease, pending.remaining()).map_err(io::Error::from)
                    }) {
                    Ok(0) => {
                        return TerminalCause::Failed(IoFailure::from_parts(io::ErrorKind::WriteZero, None));
                    }
                    Ok(written) => {
                        pending.advance(written);
                        if self
                            .producer
                            .report_write(written)
                            .await
                            .is_err()
                            || self
                                .events
                                .send(FileDriverEvent::WriteProgress {
                                    source: self.source,
                                    bytes: written,
                                })
                                .await
                                .is_err()
                        {
                            return TerminalCause::Failed(IoFailure::from_parts(
                                io::ErrorKind::BrokenPipe,
                                None,
                            ));
                        }
                    }
                    Err(error)
                        if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => {}
                    Err(error) => return failed(&error),
                }
            }
        }
        TerminalCause::Drained
    }
}

fn failed(error: &io::Error) -> TerminalCause {
    TerminalCause::Failed(IoFailure::from_error(error))
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixStream as StdUnixStream;
    use std::time::Duration;

    use tokio::sync::watch;

    use super::*;
    use crate::runtime::flow::data_entry;
    use crate::runtime::identity::JobId;
    use crate::runtime::io::{IoResources, ModelLink, UnregisteredResource};
    #[cfg(soma_internal_resource_probe)]
    use crate::runtime::witness::live_counts;

    fn pollable_fixture() -> (IoResources, ResourceEpoch, PollableTaskResource, StdUnixStream) {
        let (endpoint, peer) = StdUnixStream::pair().expect("failed to create file task socketpair");
        endpoint
            .set_nonblocking(true)
            .expect("failed to make file task endpoint nonblocking");
        let mut resources = IoResources::default();
        let resource = resources
            .try_register(
                UnregisteredResource::fd(OwnedFd::from(endpoint)),
                ModelLink::Job(JobId::new(1).unwrap()),
            )
            .expect("failed to register file task endpoint");
        let source = resources
            .source(resource)
            .unwrap();
        let lease = resources
            .try_lease_pollable(resource)
            .unwrap();
        (resources, source, lease, peer)
    }

    #[test]
    fn pollable_read_publishes_data_before_eof() {
        crate::app::driver::run_role(|| async {
            let (_resources, source, lease, mut peer) = pollable_fixture();
            let (events, mut received) = file_event_channel();
            let (_cancel, cancel) = watch::channel(false);
            let (data, _data_receiver) = data_entry();
            let task = tokio::task::spawn_local(
                FileTransport::new(
                    source,
                    lease,
                    FileTaskMode::Read,
                    events,
                    cancel,
                    ResourceFlowProducer::new(source, data),
                )
                .run(),
            );
            peer.write_all(b"file-read")
                .unwrap();
            peer.shutdown(std::net::Shutdown::Write)
                .unwrap();

            let mut bytes = Vec::new();
            loop {
                match tokio::time::timeout(Duration::from_secs(2), received.recv())
                    .await
                    .expect("file read event timed out")
                    .expect("file read event channel closed")
                {
                    FileDriverEvent::Data {
                        bytes: chunk,
                        ..
                    } => bytes.extend_from_slice(&chunk),
                    FileDriverEvent::Done {
                        result,
                        ..
                    } => {
                        assert!(result.is_ok(), "file read failed: {result:?}");
                        break;
                    }
                    FileDriverEvent::WriteProgress {
                        ..
                    } => panic!("read task wrote data"),
                }
            }
            assert_eq!(bytes, b"file-read");
            tokio::time::timeout(Duration::from_secs(2), task)
                .await
                .expect("file read task did not join")
                .expect("file read task panicked");
        })
        .expect("failed to create file read runtime");
    }

    /// Run the task until the payload it holds is both nonzero and no longer
    /// changing, so an assertion sees a writer parked on backpressure rather
    /// than one caught mid-syscall.
    #[cfg(soma_internal_resource_probe)]
    async fn settle_held_payload(baseline: usize) -> usize {
        let mut previous = usize::MAX;
        for _ in 0..256 {
            let held = live_counts().payload_bytes - baseline;
            if held != 0 && held == previous {
                return held;
            }
            previous = held;
            for _ in 0..8 {
                tokio::task::yield_now().await;
            }
        }
        panic!("the file write task never parked holding a chunk");
    }

    /// A chunk the write task has taken off its queue belongs to no table the
    /// role can walk: the owner handed it over and the task is a future. It has
    /// to stay counted while the descriptor refuses it, and stop counting only
    /// when the task itself is gone.
    #[cfg(soma_internal_resource_probe)]
    #[test]
    fn a_blocked_write_chunk_stays_counted_until_the_task_is_cancelled() {
        crate::app::driver::run_role(|| async {
            let (_resources, source, lease, _peer) = pollable_fixture();
            let (events, _received) = file_event_channel();
            let (output, output_receiver) = file_output_channel();
            let (cancel_guard, cancel) = watch::channel(false);
            let (data, _data_receiver) = data_entry();

            // Far more than any socket will take while nothing drains the peer.
            let chunk = vec![b'f'; 4 * 1024 * 1024];
            let length = chunk.len();
            assert_eq!(chunk.capacity(), length);
            output
                .send(chunk)
                .await
                .expect("failed to queue the chunk");

            let baseline = live_counts();
            let task = tokio::task::spawn_local(
                FileTransport::new(
                    source,
                    lease,
                    FileTaskMode::Write(output_receiver),
                    events,
                    cancel,
                    ResourceFlowProducer::new(source, data),
                )
                .run(),
            );
            let unwritten =
                tokio::time::timeout(Duration::from_secs(5), settle_held_payload(baseline.payload_bytes))
                    .await
                    .expect("the file write task did not park");
            assert!(
                (1..length).contains(&unwritten),
                "the task must hold the tail the descriptor refused: {unwritten}"
            );
            assert_eq!(
                live_counts().payload_storage - baseline.payload_storage,
                length,
                "a partial write returns none of the allocation"
            );

            cancel_guard.send_replace(true);
            tokio::time::timeout(Duration::from_secs(5), task)
                .await
                .expect("the file write task did not join")
                .expect("the file write task panicked");
            assert_eq!(live_counts().payload_bytes, baseline.payload_bytes);
            assert_eq!(live_counts().payload_storage, baseline.payload_storage);
            assert_eq!(live_counts().imbalances, baseline.imbalances);
        })
        .expect("failed to create the file write runtime");
    }

    #[test]
    fn pollable_write_drains_before_done() {
        crate::app::driver::run_role(|| async {
            let (_resources, source, lease, mut peer) = pollable_fixture();
            let (events, mut received) = file_event_channel();
            let (output, output_receiver) = file_output_channel();
            let (_cancel, cancel) = watch::channel(false);
            let (data, _data_receiver) = data_entry();
            let task = tokio::task::spawn_local(
                FileTransport::new(
                    source,
                    lease,
                    FileTaskMode::Write(output_receiver),
                    events,
                    cancel,
                    ResourceFlowProducer::new(source, data),
                )
                .run(),
            );
            output
                .send(b"file-write".to_vec())
                .await
                .unwrap();
            drop(output);

            loop {
                match tokio::time::timeout(Duration::from_secs(2), received.recv())
                    .await
                    .expect("file write event timed out")
                    .expect("file write event channel closed")
                {
                    FileDriverEvent::Done {
                        result,
                        ..
                    } => {
                        assert!(result.is_ok(), "file write failed: {result:?}");
                        break;
                    }
                    FileDriverEvent::WriteProgress {
                        ..
                    } => {}
                    FileDriverEvent::Data {
                        ..
                    } => panic!("write task read data"),
                }
            }
            tokio::time::timeout(Duration::from_secs(2), task)
                .await
                .expect("file write task did not join")
                .expect("file write task panicked");
            peer.set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let mut bytes = [0; 32];
            let length = peer
                .read(&mut bytes)
                .unwrap();
            assert_eq!(&bytes[..length], b"file-write");
        })
        .expect("failed to create file write runtime");
    }
}
