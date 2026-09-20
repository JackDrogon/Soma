use std::io;

use nix::errno::Errno;
use nix::unistd::{read, write};
use tokio::io::Interest;
use tokio::sync::{mpsc, watch};

use crate::runtime::flow::{
    IoFailure, IoTaskExit, ResourceEpoch, ResourceFlowProducer, TaskResiduals, TerminalCause,
};
use crate::runtime::io::PollableTaskResource;

const FILE_EVENT_CAPACITY: usize = 64;
const FILE_OUTPUT_CAPACITY: usize = 32;
const FILE_READ_QUANTUM: usize = 16 * 1024;

pub(crate) enum FileDriverEvent {
    Data {
        source: ResourceEpoch,
        bytes: Vec<u8>,
    },
    WriteProgress {
        source: ResourceEpoch,
        bytes: usize,
    },
    Done {
        source: ResourceEpoch,
        error: Option<i32>,
    },
}

pub(crate) type FileEventSender = mpsc::Sender<FileDriverEvent>;
pub(crate) type FileEventReceiver = mpsc::Receiver<FileDriverEvent>;
pub(crate) type FileOutputSender = mpsc::Sender<Vec<u8>>;
pub(crate) type FileOutputReceiver = mpsc::Receiver<Vec<u8>>;

pub(crate) fn file_event_channel() -> (FileEventSender, FileEventReceiver) {
    mpsc::channel(FILE_EVENT_CAPACITY)
}

pub(crate) fn file_output_channel() -> (FileOutputSender, FileOutputReceiver) {
    mpsc::channel(FILE_OUTPUT_CAPACITY)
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
        let terminal = match self.mode.take().expect("file task has no mode") {
            FileTaskMode::Read => self.read_all().await,
            FileTaskMode::Write(mut output) => self.write_all(&mut output).await,
        };
        let error = match terminal {
            TerminalCause::Failed(failure) => failure.raw_os_error(),
            _ => None,
        };
        let _ = self
            .events
            .send(FileDriverEvent::Done {
                source: self.source,
                error,
            })
            .await;
        IoTaskExit::new(
            self.source,
            self.producer.read_fence(terminal),
            self.producer.write_fence(terminal),
            TaskResiduals::default(),
        )
    }

    async fn read_all(&mut self) -> TerminalCause {
        loop {
            if *self.cancel.borrow() {
                return TerminalCause::Cancelled;
            }
            tokio::select! {
                biased;
                changed = self.cancel.changed() => {
                    let _ = changed;
                    return TerminalCause::Cancelled;
                }
                ready = self.resource.registration.ready(Interest::READABLE) => {
                    if let Err(error) = ready {
                        return failed(&error);
                    }
                }
            }
            let mut bytes = vec![0; FILE_READ_QUANTUM];
            match self
                .resource
                .registration
                .try_io(Interest::READABLE, |lease| {
                    read(lease, &mut bytes).map_err(errno_to_io)
                }) {
                Ok(0) => return TerminalCause::Eof,
                Ok(length) => {
                    bytes.truncate(length);
                    if self
                        .events
                        .send(FileDriverEvent::Data {
                            source: self.source,
                            bytes,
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
                    if matches!(
                        error.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                    ) => {}
                Err(error) => return failed(&error),
            }
        }
    }

    async fn write_all(&mut self, output: &mut FileOutputReceiver) -> TerminalCause {
        while let Some(bytes) = output.recv().await {
            let mut cursor = 0;
            while cursor < bytes.len() {
                if *self.cancel.borrow() {
                    return TerminalCause::Cancelled;
                }
                tokio::select! {
                    biased;
                    changed = self.cancel.changed() => {
                        let _ = changed;
                        return TerminalCause::Cancelled;
                    }
                    ready = self.resource.registration.ready(Interest::WRITABLE) => {
                        if let Err(error) = ready {
                            return failed(&error);
                        }
                    }
                }
                match self
                    .resource
                    .registration
                    .try_io(Interest::WRITABLE, |lease| {
                        write(lease, &bytes[cursor..]).map_err(errno_to_io)
                    }) {
                    Ok(0) => {
                        return TerminalCause::Failed(IoFailure::from_parts(
                            io::ErrorKind::WriteZero,
                            None,
                        ));
                    }
                    Ok(written) => {
                        cursor += written;
                        if self.producer.report_write(written).await.is_err()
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
                        if matches!(
                            error.kind(),
                            io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                        ) => {}
                    Err(error) => return failed(&error),
                }
            }
        }
        TerminalCause::Drained
    }
}

fn errno_to_io(error: Errno) -> io::Error {
    io::Error::from_raw_os_error(error as i32)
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

    fn pollable_fixture() -> (
        IoResources,
        ResourceEpoch,
        PollableTaskResource,
        StdUnixStream,
    ) {
        let (endpoint, peer) =
            StdUnixStream::pair().expect("failed to create file task socketpair");
        endpoint
            .set_nonblocking(true)
            .expect("failed to make file task endpoint nonblocking");
        let mut resources = IoResources::default();
        let resource = resources
            .try_register(
                UnregisteredResource::Fd(OwnedFd::from(endpoint)),
                ModelLink::Job(JobId::new(1).unwrap()),
            )
            .expect("failed to register file task endpoint");
        let source = resources.source(resource).unwrap();
        let lease = resources.try_lease_pollable(resource).unwrap();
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
            peer.write_all(b"file-read").unwrap();
            peer.shutdown(std::net::Shutdown::Write).unwrap();

            let mut bytes = Vec::new();
            loop {
                match tokio::time::timeout(Duration::from_secs(2), received.recv())
                    .await
                    .expect("file read event timed out")
                    .expect("file read event channel closed")
                {
                    FileDriverEvent::Data { bytes: chunk, .. } => bytes.extend(chunk),
                    FileDriverEvent::Done { error, .. } => {
                        assert_eq!(error, None);
                        break;
                    }
                    FileDriverEvent::WriteProgress { .. } => panic!("read task wrote data"),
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
            output.send(b"file-write".to_vec()).await.unwrap();
            drop(output);

            loop {
                match tokio::time::timeout(Duration::from_secs(2), received.recv())
                    .await
                    .expect("file write event timed out")
                    .expect("file write event channel closed")
                {
                    FileDriverEvent::Done { error, .. } => {
                        assert_eq!(error, None);
                        break;
                    }
                    FileDriverEvent::WriteProgress { .. } => {}
                    FileDriverEvent::Data { .. } => panic!("write task read data"),
                }
            }
            tokio::time::timeout(Duration::from_secs(2), task)
                .await
                .expect("file write task did not join")
                .expect("file write task panicked");
            peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let mut bytes = [0; 32];
            let length = peer.read(&mut bytes).unwrap();
            assert_eq!(&bytes[..length], b"file-write");
        })
        .expect("failed to create file write runtime");
    }
}
