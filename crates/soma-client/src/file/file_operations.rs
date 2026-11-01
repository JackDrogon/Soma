use std::collections::VecDeque;
use std::ffi::OsStr;
use std::fs::OpenOptions;
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;

use nix::unistd;
use rustix::fs::OFlags;
use rustix::io as rustix_io;
use rustix::io::{read as fd_read, read, write};
use soma_kernel::client_flags::ClientFlags;
use soma_kernel::model_key::ClientFileKey;
use soma_platform::log::log_bytes::LogBytes;
use soma_runtime::channel;
use soma_runtime::fd::FdClass;
use soma_runtime::flow::core_flow_state::IoTaskExit;
use soma_runtime::flow::pending_write::PendingWrite;
use soma_runtime::flow::resource_flow_producer::ResourceFlowProducer;
use soma_runtime::flow::transit_bytes::TransitBytes;
use soma_runtime::flow::write_protocol::{IoFailure, ResourceEpoch, TerminalCause};
use soma_runtime::identity::ResourceId;
use soma_runtime::io_context::IoContext;
use soma_runtime::io_resources::io_resources::{
    IoResources, IoTaskKind, PollableTaskResource, TaskMetadata, TrackTaskError, UnregisteredResource,
};
use soma_runtime::io_resources::lifecycle::{QuiesceIntent, ResourceLifecycle};
use soma_tmux_ipc::message;
use soma_tmux_transport::peer_message::PeerMessage;
use soma_tmux_transport::peer_sender::PeerSender;
use tokio::io::Interest;
use tokio::sync::watch;

use super::client_file::{FileCompletionState, FileTerminalCallback};
use super::client_file_io::ClientFileIo;
use super::client_file_owners::ClientFileOwners;
use super::client_file_registry::FileScope;
use super::client_files::ClientFiles;
use super::file_protocol::{STDERR_FD, STDIN_FD, STDOUT_FD, file_append};
use super::file_stream::FileStream;
use super::file_transport::{FileDriverEvent, FileEventSender, FileOutputSender};
use crate::client_borrow::ClientBorrow;

const FILE_OUTPUT_CAPACITY: usize = 32;
const FILE_READ_QUANTUM: usize = 16 * 1024;

/// Direction of local descriptor service for a peer file operation, fixed at
/// open time and used to select both descriptor permissions and transport mode.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum FileDirection {
    Read,
    Write,
}

/// Task-owned write-chunk consumer; chunks remain FIFO across partial writes.
pub(crate) type FileOutputReceiver = channel::receiver::Receiver<Vec<u8>>;

/// One transport's fixed direction; write mode takes ownership of its chunk
/// receiver, while read mode produces bytes on the event queue.
pub(crate) enum FileTaskMode {
    Read,
    Write(FileOutputReceiver),
}

/// A pollable file task owning a descriptor lease, cancellation receiver and
/// bounded channels, never client/model storage. Its resource epoch rejects
/// stale events after reuse; the role owns resource retirement after joining.
pub struct FileTransport {
    source: ResourceEpoch,
    resource: PollableTaskResource,
    mode: Option<FileTaskMode>,
    events: FileEventSender,
    cancel: watch::Receiver<bool>,
    producer: ResourceFlowProducer,
}

impl FileTransport {
    /// Takes the pollable lease and channels for one resource epoch without
    /// starting I/O; `source` and the flow producer must identify that lease.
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

    /// Services the selected direction, sends one Done after preceding data
    /// or progress events, then returns the terminal write fence for joining.
    /// Done carries errno-backed failures; cancellation/EOF/drain and failures
    /// without an OS errno map to `Ok(())` there but retain their terminal cause.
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

    /// Reads readiness-driven chunks until EOF, cancellation or a terminal
    /// error. WouldBlock/Interrupted retry; bounded event delivery applies
    /// backpressure and a dropped consumer becomes BrokenPipe.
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

    /// Drains FIFO chunks with partial-write cursors, publishing flow progress
    /// before each role progress event. Channel closure ends with Drained only
    /// after all chunks finish; readiness cancellation, zero writes or delivery
    /// failures terminate the task while it still owns any unwritten tail.
    async fn write_all(&mut self, output: &mut FileOutputReceiver) -> TerminalCause {
        // Step 1: receive chunks in FIFO order; never fetch another before its predecessor drains.
        // The chunk leaves the owner's queue to get here, so while the task
        // holds it nothing else in the role counts these bytes.
        while let Some(bytes) = output
            .recv()
            .await
        {
            let mut pending = PendingWrite::hold(bytes);
            if let Err(terminal) = self
                .write_chunk(&mut pending)
                .await
            {
                return terminal;
            }
        }
        TerminalCause::Drained
    }

    /// Drains one task-owned chunk; progress publication precedes its role event after each partial write.
    /// # Errors
    /// Returns the terminal cause for cancellation, readiness/write failure or closed progress routes.
    async fn write_chunk(&mut self, pending: &mut PendingWrite) -> Result<(), TerminalCause> {
        // Step 2: retain the cursor across readiness retries and cancellation checks.
        while !pending.is_drained() {
            if *self
                .cancel
                .borrow()
            {
                return Err(TerminalCause::Cancelled);
            }
            tokio::select! {
                biased;
                changed = self.cancel.changed() => {
                    let _ = changed;
                    return Err(TerminalCause::Cancelled);
                }
                ready = self.resource.registration().ready(Interest::WRITABLE) => {
                    if let Err(error) = ready {
                        return Err(failed(&error));
                    }
                }
            }
            match self
                .resource
                .registration()
                .try_io(Interest::WRITABLE, |lease| write(lease, pending.remaining()).map_err(io::Error::from))
            {
                Ok(0) => {
                    return Err(TerminalCause::Failed(IoFailure::from_parts(io::ErrorKind::WriteZero, None)));
                }
                Ok(written) => {
                    // Step 3: charge written bytes before notifying the role, preserving short-circuit order.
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
                        return Err(TerminalCause::Failed(IoFailure::from_parts(
                            io::ErrorKind::BrokenPipe,
                            None,
                        )));
                    }
                }
                Err(error) if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => {
                }
                Err(error) => return Err(failed(&error)),
            }
        }
        Ok(())
    }
}

fn failed(error: &io::Error) -> TerminalCause {
    TerminalCause::Failed(IoFailure::from_error(error))
}

/// Connects a prepared file transport to role-owned task supervision at pollable admission.
pub fn spawn_file_task(
    io: &mut IoContext<'_>,
    metadata: TaskMetadata,
    transport: FileTransport,
) -> Result<(), TrackTaskError> {
    let (resources, _, tasks) = io.task_parts();
    IoContext::try_spawn_io_task(resources, tasks, metadata, transport.run()).map(|_| ())
}

/// Open messages select a path with -1; other wire values name inherited standard streams.
enum FileOpenTarget {
    Path,
    StandardStream(i32),
}

impl From<i32> for FileOpenTarget {
    /// Maps wire -1 to a pathname and every other integer to a standard-stream
    /// request, whose allowed descriptor/direction is checked when opened.
    fn from(descriptor: i32) -> Self {
        match descriptor {
            -1 => Self::Path,
            descriptor => Self::StandardStream(descriptor),
        }
    }
}

impl FileOpenTarget {
    /// Opens a raw path nonblocking, or duplicates allowed stdin/stdout/stderr
    /// for the matching direction. Invalid/disallowed streams return BADF.
    /// `close_received` closes the inherited descriptor only after duplication;
    /// the returned descriptor is independently owned by the file resource.
    fn open(
        self,
        path: &[u8],
        flags: OFlags,
        direction: FileDirection,
        allow_streams: bool,
        close_received: bool,
    ) -> io::Result<OwnedFd> {
        let Self::StandardStream(descriptor) = self else {
            let mut options = OpenOptions::new();
            let flags = match direction {
                FileDirection::Read => {
                    options.read(true);
                    OFlags::NONBLOCK
                }
                FileDirection::Write => {
                    options
                        .write(true)
                        .create(true)
                        .mode(0o644);
                    flags | OFlags::NONBLOCK
                }
            };
            // Keep raw wire flags, including APPEND | TRUNC, which std's builder rejects together.
            // std has no constants for these flags or O_NONBLOCK.
            options.custom_flags(flags.bits() as i32);
            return Ok(options
                .open(OsStr::from_bytes(path))?
                .into());
        };
        if !allow_streams {
            return Err(io::Error::from(rustix_io::Errno::BADF));
        }
        let duplicate = match (direction, descriptor) {
            (FileDirection::Read, STDIN_FD) => io::stdin()
                .as_fd()
                .try_clone_to_owned(),
            (FileDirection::Write, STDOUT_FD) => io::stdout()
                .as_fd()
                .try_clone_to_owned(),
            (FileDirection::Write, STDERR_FD) => io::stderr()
                .as_fd()
                .try_clone_to_owned(),
            _ => return Err(io::Error::from(rustix_io::Errno::BADF)),
        }?;
        if close_received {
            // Ownership of the inherited stream transfers only after duplication succeeds.
            let _ = unistd::close(descriptor);
        }
        Ok(duplicate)
    }
}

/// Creates the bounded FIFO transferring owned write chunks from one stream to its transport task.
pub(super) fn file_output_channel() -> (FileOutputSender, FileOutputReceiver) {
    channel::sender::bounded(FILE_OUTPUT_CAPACITY)
}

/// Takes a stream's native state and retires its resource through quiescence.
/// Missing stream/I/O is a no-op; callers must first join pollable tasks so
/// resource close cannot precede their terminal fences.
fn file_close_resource(files: &ClientFileOwners, resources: &mut IoResources, key: ClientFileKey) {
    let Some(native) = files
        .with_client_file(key, |file| {
            file.state_mut()
                .take_io()
        })
        .flatten()
    else {
        return;
    };
    let resource = match native {
        ClientFileIo::ImmediateRead {
            resource,
        }
        | ClientFileIo::ImmediateWrite {
            resource,
            ..
        }
        | ClientFileIo::PollableRead {
            resource,
            ..
        }
        | ClientFileIo::PollableWrite {
            resource,
            ..
        } => resource,
    };
    if matches!(resources.lifecycle(resource), Ok(ResourceLifecycle::Active)) {
        let _ = resources.begin_quiesce(resource, QuiesceIntent::Close);
    }
    let _ = resources.finish_quiesce(resource);
}

/// Marks every stream closed during role shutdown. Reads cancel or complete
/// with INTR; writes request drain before closing, and streams without I/O
/// queue terminal completion. Native service is restored after effects.
pub fn file_shutdown_begin(core: ClientBorrow<'_>, io: &mut IoContext<'_>) {
    let files = core.files();
    let keys = files.with_registry(|registry| {
        registry
            .client_file_keys_all()
            .collect::<Vec<_>>()
    });
    for key in keys {
        let Some(mut native) = files.with_client_file(key, |file| {
            file.state_mut()
                .set_closed(true);
            file.state_mut()
                .set_shutdown_requested(true);
            file.state_mut()
                .take_io()
        }) else {
            continue;
        };
        match native.as_mut() {
            None => {
                ClientFiles::new(core).shutdown_without_io(key);
            }
            Some(ClientFileIo::ImmediateRead {
                ..
            }) => {
                files.with_client_file(key, |file| {
                    file.state_mut()
                        .set_io(native.take())
                });
                file_close_resource(files, io.resources_mut(), key);
                ClientFiles::new(core).request_completion(
                    key,
                    Err(io::Error::from(rustix_io::Errno::INTR)),
                    FileTerminalCallback::Done,
                );
            }
            Some(ClientFileIo::ImmediateWrite {
                close_requested,
                ..
            }) => {
                *close_requested = true;
                io.request_core_turn();
            }
            Some(ClientFileIo::PollableRead {
                cancel,
                ..
            }) => {
                cancel.send_replace(true);
            }
            Some(ClientFileIo::PollableWrite {
                close_requested,
                ..
            }) => {
                *close_requested = true;
                let error = native
                    .as_mut()
                    .expect("pollable write holds its native file")
                    .flush_pollable_write();
                if let Err(error) = error {
                    files.with_client_file(key, |file| file.record_error(error));
                }
            }
        }
        files.with_client_file(key, |file| {
            file.state_mut()
                .set_io(native)
        });
    }
}

/// Holds shutdown completion until immediate writes drain and pollable tasks
/// retire, then closes native resources. Missing/non-shutdown streams are ready.
pub fn file_shutdown_completion_ready(
    files: &ClientFileOwners,
    resources: &mut IoResources,
    key: ClientFileKey,
) -> bool {
    let Some((shutdown, immediate_write, source)) = files.with_client_file(key, |file| {
        let source = match file
            .state()
            .io()
        {
            Some(ClientFileIo::PollableRead {
                source,
                ..
            })
            | Some(ClientFileIo::PollableWrite {
                source,
                ..
            }) => Some(*source),
            _ => None,
        };
        (
            file.state()
                .shutdown_requested(),
            matches!(
                file.state()
                    .io(),
                Some(ClientFileIo::ImmediateWrite { .. })
            ),
            source,
        )
    }) else {
        return true;
    };
    if !shutdown {
        return true;
    }
    if immediate_write || source.is_some_and(|source| resources.has_task(source)) {
        return false;
    }
    file_close_resource(files, resources, key);
    true
}

/// Port of `file_write_finished()`: closes native service, sends MSG_WRITE_DONE
/// with the first errno, then queues a write-check completion. Missing streams
/// are ignored; peer send rejection does not replace the file result.
fn file_write_finished(core: ClientBorrow<'_>, io: &mut IoContext<'_>, key: ClientFileKey) {
    let files = core.files();
    let Some((stream, error)) = files.with_client_file(key, |file| {
        (
            file.stream(),
            FileStream::error_number(
                file.state()
                    .error(),
            ),
        )
    }) else {
        return;
    };
    let message = message::file::WriteDone {
        stream: stream.into_inner(),
        error,
    }
    .encode();
    file_close_resource(files, io.resources_mut(), key);
    let _ = ClientFiles::new(core).send(key, &message);
    ClientFiles::new(core).request_completion(key, Ok(()), FileTerminalCallback::Check);
}

/// Services immediate output outside the registry and records its first error.
/// Returns true only when a requested close drained, false for missing I/O.
fn file_immediate_write_turn(files: &ClientFileOwners, resources: &mut IoResources, key: ClientFileKey) -> bool {
    let Some((error, finished)) = files.with_client_file_io(key, |native| native.write_immediate(resources))
    else {
        return false;
    };
    if let Err(error) = error {
        files.with_client_file(key, |file| file.record_error(error));
    }
    finished
}

/// Reads one immediate descriptor chunk and sends MSG_READ frames to the peer.
/// Returns true on EOF or recorded failure, false after data or for absent/wrong
/// I/O. Descriptor lookup failures become EIO; completion is left to the caller.
fn file_immediate_read_turn(files: &ClientFileOwners, resources: &IoResources, key: ClientFileKey) -> bool {
    let Some((resource, stream)) = files
        .with_client_file(key, |file| {
            match file
                .state()
                .io()
            {
                Some(ClientFileIo::ImmediateRead {
                    resource,
                }) => Some((*resource, file.stream())),
                _ => None,
            }
        })
        .flatten()
    else {
        return false;
    };
    let Ok(descriptor) = resources.descriptor(resource) else {
        files.with_client_file(key, |file| file.record_error(io::Error::from(rustix_io::Errno::IO)));
        return true;
    };
    let mut bytes = vec![0; 16 * 1024];
    match fd_read(descriptor, &mut bytes) {
        Ok(0) => true,
        Ok(length) => {
            files.with_peer(key, |peer| stream.send_read(peer, &bytes[..length]));
            false
        }
        Err(error) => {
            files.with_client_file(key, |file| file.record_error(error.into()));
            true
        }
    }
}

/// Finishes `file_read_error_callback()` service: sends MSG_READ_DONE with the
/// first errno before retiring native I/O, then queues silent stream release.
fn file_read_finished(core: ClientBorrow<'_>, io: &mut IoContext<'_>, key: ClientFileKey) {
    let files = core.files();
    let Some((stream, error)) = files.with_client_file(key, |file| {
        (
            file.stream(),
            FileStream::error_number(
                file.state()
                    .error(),
            ),
        )
    }) else {
        return;
    };
    let done = message::file::ReadDone {
        stream: stream.into_inner(),
        error,
    }
    .encode();
    let _ = ClientFiles::new(core).send(key, &done);
    file_close_resource(files, io.resources_mut(), key);
    ClientFiles::new(core).request_completion(key, Ok(()), FileTerminalCallback::Silent);
}

/// Classifies and registers an owned descriptor for a newly admitted stream.
/// Immediate resources run in role turns; pollable resources lease to a spawned
/// task with an epoch and bounded channels. Classification errno is preserved;
/// registration/lease/spawn failures map to EIO for the open reply.
/// # Errors
/// Preserves descriptor classification errors and maps native registration/admission failures to EIO.
/// # Panics
/// `key` must still name the newly admitted stream.
fn file_install_io(
    core: ClientBorrow<'_>,
    io: &mut IoContext<'_>,
    events: &FileEventSender,
    key: ClientFileKey,
    descriptor: OwnedFd,
    direction: FileDirection,
    spawn: impl FnOnce(&mut IoContext<'_>, TaskMetadata, FileTransport) -> Result<(), TrackTaskError>,
) -> io::Result<()> {
    // Step 1: classify and register the owned descriptor before selecting its service mode.
    let files = core.files();
    let class = FdClass::of(descriptor.as_fd())?;
    let resource = io
        .resources_mut()
        .try_register(UnregisteredResource::fd(descriptor))
        .map_err(|error| {
            drop(error.into_resource());
            io::Error::from(rustix_io::Errno::IO)
        })?;
    if matches!(class, FdClass::Immediate(_)) {
        // Step 2: immediate descriptors stay on the role thread without a task lease.
        let native = if direction == FileDirection::Read {
            ClientFileIo::ImmediateRead {
                resource,
            }
        } else {
            ClientFileIo::ImmediateWrite {
                resource,
                pending: VecDeque::new(),
                close_requested: false,
            }
        };
        files.with_client_file(key, |file| {
            file.state_mut()
                .set_io(Some(native))
        });
        return Ok(());
    }

    // Step 3: publish pollable state only after the task has been admitted to supervision.
    file_install_pollable_io(core, io, events, key, resource, direction, spawn)
}

/// Leases and spawns a registered pollable stream before storing its cancellation/output routes.
/// # Errors
/// Maps epoch lookup, lease and spawn rejection to EIO, preserving the original admission boundary.
fn file_install_pollable_io(
    core: ClientBorrow<'_>,
    io: &mut IoContext<'_>,
    events: &FileEventSender,
    key: ClientFileKey,
    resource: ResourceId,
    direction: FileDirection,
    spawn: impl FnOnce(&mut IoContext<'_>, TaskMetadata, FileTransport) -> Result<(), TrackTaskError>,
) -> io::Result<()> {
    let files = core.files();
    let source = io
        .resources()
        .source(resource)
        .map_err(|_| io::Error::from(rustix_io::Errno::IO))?;
    let lease = io
        .resources()
        .try_lease_pollable(resource)
        .map_err(|_| io::Error::from(rustix_io::Errno::IO))?;
    let (cancel, cancel_receiver) = watch::channel(false);
    let (mode, output) = if direction == FileDirection::Read {
        (FileTaskMode::Read, None)
    } else {
        let (sender, receiver) = file_output_channel();
        (FileTaskMode::Write(receiver), Some(sender))
    };
    let task = FileTransport::new(
        source,
        lease,
        mode,
        events.clone(),
        cancel_receiver,
        ResourceFlowProducer::new(source, io.data_entry()),
    );
    spawn(io, TaskMetadata::new(source, IoTaskKind::Pollable), task)
        .map_err(|_| io::Error::from(rustix_io::Errno::IO))?;
    let native = if direction == FileDirection::Read {
        ClientFileIo::PollableRead {
            resource,
            source,
            cancel,
        }
    } else {
        ClientFileIo::PollableWrite {
            resource,
            source,
            output,
            _cancel_guard: cancel,
            backlog: VecDeque::new(),
            close_requested: false,
            unwritten: 0,
        }
    };
    files.with_client_file(key, |file| {
        file.state_mut()
            .set_io(Some(native))
    });
    Ok(())
}

/// Port of `file_write_open()`: admits a role-scoped write stream, opens and
/// installs its descriptor, then replies MSG_WRITE_READY with errno. Duplicate
/// streams yield BADF; malformed headers are fatal private-protocol violations.
#[expect(
    clippy::too_many_arguments,
    reason = "Keep the root separate from I/O and the existing file-open contract."
)]
pub fn file_write_open(
    core: ClientBorrow<'_>,
    io: &mut IoContext<'_>,
    events: &FileEventSender,
    peer: &PeerSender,
    message: &PeerMessage,
    allow_streams: bool,
    close_received: bool,
    continuation: bool,
    spawn: impl FnOnce(&mut IoContext<'_>, TaskMetadata, FileTransport) -> Result<(), TrackTaskError>,
) {
    let Ok(open) = message::file::WriteOpen::decode(message.payload()) else {
        soma_platform::fatalx!("bad MSG_WRITE_OPEN size");
    };
    let stream = FileStream::new(open.stream);
    let target = FileOpenTarget::from(open.fd);
    let flags = OFlags::from_bits_retain(open.flags as u32);
    let path = open.path();
    let files = core.files();
    soma_platform::log_debug!("open write file {stream} {}", LogBytes::new(path));
    let error = if ClientFiles::new(core)
        .key_for_stream(FileScope::Role, stream)
        .is_some()
    {
        Some(io::Error::from(rustix_io::Errno::BADF))
    } else {
        let key = ClientFiles::new(core).create_with_peer(Some(peer.clone()), stream, continuation);
        if files
            .with_client_file(key, |file| {
                file.state()
                    .closed()
            })
            .expect("created client file disappeared")
        {
            Some(io::Error::from(rustix_io::Errno::BADF))
        } else {
            let descriptor = target.open(path, flags, FileDirection::Write, allow_streams, close_received);
            match descriptor {
                Ok(descriptor) => {
                    file_install_io(core, io, events, key, descriptor, FileDirection::Write, spawn).err()
                }
                Err(error) => Some(error),
            }
        }
    };
    let reply = message::file::WriteReady {
        stream: stream.into_inner(),
        error: FileStream::error_number(error.as_ref()),
    }
    .encode();
    let _ = peer.send(&reply, None);
}
/// Port of `file_write_data()`: appends MSG_WRITE bytes to the role stream's
/// immediate queue or pollable backlog, then services output. Invalid headers
/// and unknown streams are fatal; I/O errors are retained for completion.
pub fn file_write_data(core: ClientBorrow<'_>, io: &mut IoContext<'_>, message: &PeerMessage) {
    let files = core.files();
    let Ok(data) = message::file::WriteData::decode(message.payload()) else {
        soma_platform::fatalx!("bad MSG_WRITE size");
    };
    let stream = FileStream::new(data.stream);
    let bytes = data.data;
    let Some(key) = ClientFiles::new(core).key_for_stream(FileScope::Role, stream) else {
        soma_platform::fatalx!("unknown stream number");
    };
    soma_platform::log_debug!("write {} to file {stream}", bytes.len());
    let immediate = files
        .with_client_file(key, |file| {
            match file
                .state_mut()
                .io_mut()
                .as_mut()
            {
                Some(ClientFileIo::ImmediateWrite {
                    pending,
                    ..
                }) => {
                    pending.push_back((bytes.to_vec(), 0));
                    true
                }
                Some(ClientFileIo::PollableWrite {
                    output: Some(_),
                    backlog,
                    unwritten,
                    ..
                }) => {
                    backlog.push_back(bytes.to_vec());
                    *unwritten += bytes.len();
                    false
                }
                _ => false,
            }
        })
        .expect("indexed client file disappeared");
    if immediate {
        let _ = file_immediate_write_turn(files, io.resources_mut(), key);
    } else {
        ClientFiles::new(core).flush_pollable_write(key);
    }
}
/// Port of `file_write_close()`: marks the role stream closed and drains all
/// accepted output before MSG_WRITE_DONE. Invalid payloads or unknown stream
/// IDs are fatal; pollable completion waits for task retirement.
pub fn file_write_close(core: ClientBorrow<'_>, io: &mut IoContext<'_>, message: &PeerMessage) {
    let files = core.files();
    let Ok(close) = message::file::WriteClose::decode(message.payload()) else {
        soma_platform::fatalx!("bad MSG_WRITE_CLOSE size");
    };
    let stream = FileStream::new(close.stream);
    let Some(key) = ClientFiles::new(core).key_for_stream(FileScope::Role, stream) else {
        soma_platform::fatalx!("unknown stream number");
    };
    soma_platform::log_debug!("close file {stream}");
    let finish = files
        .with_client_file(key, |file| {
            file.state_mut()
                .set_closed(true);
            match file
                .state_mut()
                .io_mut()
                .as_mut()
            {
                Some(ClientFileIo::ImmediateWrite {
                    close_requested,
                    ..
                }) => {
                    *close_requested = true;
                    false
                }
                Some(ClientFileIo::ImmediateRead {
                    ..
                })
                | None => true,
                Some(ClientFileIo::PollableWrite {
                    close_requested,
                    ..
                }) => {
                    *close_requested = true;
                    false
                }
                Some(ClientFileIo::PollableRead {
                    ..
                }) => false,
            }
        })
        .expect("indexed client file disappeared");
    if finish || file_immediate_write_turn(files, io.resources_mut(), key) {
        file_write_finished(core, io, key);
    } else {
        ClientFiles::new(core).flush_pollable_write(key);
    }
}
/// Port of `file_read_open()`: admits a role-scoped reader and starts immediate
/// or pollable service. Open failures reply MSG_READ_DONE with errno; successful
/// readers send MSG_READ data before Done. Duplicate streams yield BADF, and
/// malformed headers are fatal private-protocol violations.
/// # Panics
/// A successfully admitted stream must remain registered until its immediate-read mode is inspected.
#[expect(
    clippy::too_many_arguments,
    reason = "Keep the root separate from I/O and the existing file-open contract."
)]
pub fn file_read_open(
    core: ClientBorrow<'_>,
    io: &mut IoContext<'_>,
    events: &FileEventSender,
    peer: &PeerSender,
    message: &PeerMessage,
    allow_streams: bool,
    close_received: bool,
    continuation: bool,
    spawn: impl FnOnce(&mut IoContext<'_>, TaskMetadata, FileTransport) -> Result<(), TrackTaskError>,
) {
    // Step 1: decode and admit the role stream before opening its descriptor.
    let Ok(open) = message::file::ReadOpen::decode(message.payload()) else {
        soma_platform::fatalx!("bad MSG_READ_OPEN size");
    };
    let stream = FileStream::new(open.stream);
    let target = FileOpenTarget::from(open.fd);
    let path = open.path();
    let files = core.files();
    soma_platform::log_debug!("open read file {stream} {}", LogBytes::new(path));
    let mut key = None;
    let error = if ClientFiles::new(core)
        .key_for_stream(FileScope::Role, stream)
        .is_some()
    {
        Some(io::Error::from(rustix_io::Errno::BADF))
    } else {
        let created = ClientFiles::new(core).create_with_peer(Some(peer.clone()), stream, continuation);
        key = Some(created);
        let closed = files
            .with_client_file(created, |file| {
                file.state()
                    .closed()
            })
            .expect("created client file disappeared");
        if closed {
            Some(io::Error::from(rustix_io::Errno::BADF))
        } else {
            let descriptor =
                target.open(path, OFlags::empty(), FileDirection::Read, allow_streams, close_received);
            match descriptor {
                Ok(descriptor) => {
                    file_install_io(core, io, events, created, descriptor, FileDirection::Read, spawn).err()
                }
                Err(error) => Some(error),
            }
        }
    };
    if let Some(key) = key
        && error.is_none()
    {
        // Step 2: immediate reads may finish now; pollable reads complete only via their task.
        if files
            .with_client_file(key, |file| {
                matches!(
                    file.state()
                        .io(),
                    Some(ClientFileIo::ImmediateRead { .. })
                )
            })
            .expect("opened stream is registered")
        {
            file_start_immediate_read(core, io, key, stream, peer);
        }
        return;
    }
    // Step 3: send the failed-open result before scheduling release of any created stream.
    file_read_open_failed(core, key, stream, error, peer);
}

/// Replies `MSG_READ_DONE` for a read open that did not start, then releases the stream it created, if any
/// and if no I/O was installed for it.
/// # Panics
/// A created stream must remain registered until its release is requested.
fn file_read_open_failed(
    core: ClientBorrow<'_>,
    key: Option<ClientFileKey>,
    stream: FileStream,
    error: Option<io::Error>,
    peer: &PeerSender,
) {
    let reply = message::file::ReadDone {
        stream: stream.into_inner(),
        error: FileStream::error_number(error.as_ref()),
    }
    .encode();
    let _ = peer.send(&reply, None);
    if let Some(key) = key
        && core
            .files()
            .with_client_file(key, |file| {
                file.state()
                    .io()
                    .is_none()
            })
            .expect("created stream is registered until its release")
    {
        let result = error.map_or(Ok(()), Err);
        ClientFiles::new(core).request_completion(key, result, FileTerminalCallback::Silent);
    }
}

/// Runs the first immediate read, closing its resource before the open-path Done reply and deferred release.
/// # Panics
/// The successfully admitted stream must remain registered during this callback-free phase.
fn file_start_immediate_read(
    core: ClientBorrow<'_>,
    io: &mut IoContext<'_>,
    key: ClientFileKey,
    stream: FileStream,
    peer: &PeerSender,
) {
    let files = core.files();
    if !file_immediate_read_turn(files, io.resources(), key) {
        return;
    }
    let (stream, error) = files
        .with_client_file(key, |file| {
            (
                stream,
                FileStream::error_number(
                    file.state()
                        .error(),
                ),
            )
        })
        .expect("admitted stream is registered");
    let reply = message::file::ReadDone {
        stream: stream.into_inner(),
        error,
    }
    .encode();
    file_close_resource(files, io.resources_mut(), key);
    let _ = peer.send(&reply, None);
    ClientFiles::new(core).request_completion(key, Ok(()), FileTerminalCallback::Silent);
}
/// Port of `file_read_cancel()`: signals a pollable reader, or immediately
/// closes other native service and sends successful MSG_READ_DONE. Invalid
/// payloads and unknown role stream IDs are fatal; release remains deferred.
pub fn file_read_cancel(core: ClientBorrow<'_>, io: &mut IoContext<'_>, message: &PeerMessage) {
    let files = core.files();
    let Ok(cancel) = message::file::ReadCancel::decode(message.payload()) else {
        soma_platform::fatalx!("bad MSG_READ_CANCEL size");
    };
    let stream = FileStream::new(cancel.stream);
    let Some(key) = ClientFiles::new(core).key_for_stream(FileScope::Role, stream) else {
        soma_platform::fatalx!("unknown stream number");
    };
    soma_platform::log_debug!("cancel file {stream}");
    let cancel = files
        .with_client_file(key, |file| {
            match file
                .state()
                .io()
            {
                Some(ClientFileIo::PollableRead {
                    cancel,
                    ..
                }) => Some(cancel.clone()),
                _ => None,
            }
        })
        .expect("indexed client file disappeared");
    if let Some(cancel) = cancel {
        let _ = cancel.send(true);
    } else {
        file_close_resource(files, io.resources_mut(), key);
        let done = message::file::ReadDone {
            stream: stream.into_inner(),
            error: FileStream::error_number(None),
        }
        .encode();
        let _ = ClientFiles::new(core).send(key, &done);
        ClientFiles::new(core).request_completion(key, Ok(()), FileTerminalCallback::Silent);
    }
}
/// Port of `file_write_ready()`: starts pushing the matching scoped stream on
/// success, or queues its terminal errno. A stale/unknown stream is ignored.
pub fn file_write_ready(core: ClientBorrow<'_>, scope: FileScope, stream: i32, result: io::Result<()>) {
    let Some(key) = ClientFiles::new(core).key_for_stream(scope, FileStream::new(stream)) else {
        return;
    };
    if let Err(error) = result {
        ClientFiles::new(core).request_completion(key, Err(error), FileTerminalCallback::Done);
    } else {
        ClientFiles::new(core).push(key);
    }
}
/// Port of `file_write_done()`: queues the peer's result only for WRITE_ACK
/// clients. Missing streams and clients without acknowledgements are ignored.
pub fn file_write_done(core: ClientBorrow<'_>, scope: FileScope, stream: i32, result: io::Result<()>) {
    let stream = FileStream::new(stream);
    let Some(key) = ClientFiles::new(core).key_for_stream(scope, stream) else {
        return;
    };
    let client = core
        .files()
        .with_client_file(key, |file| file.client())
        .expect("indexed client file disappeared");
    if !ClientFiles::new(core)
        .client_flags(client)
        .is_some_and(|flags| flags.intersects(ClientFlags::WRITE_ACK))
    {
        return;
    }
    soma_platform::log_debug!("file {stream} write done");
    ClientFiles::new(core).request_completion(key, result, FileTerminalCallback::Done);
}
/// Port of `file_read_data()`: appends MSG_READ bytes and returns the scoped
/// stream key for synchronous delivery. Closed/failed/stale streams ignore late bytes.
pub fn file_read_data(
    core: ClientBorrow<'_>,
    scope: FileScope,
    stream: i32,
    bytes: &[u8],
) -> Option<ClientFileKey> {
    let stream = FileStream::new(stream);
    let key = ClientFiles::new(core).key_for_stream(scope, stream)?;
    soma_platform::log_debug!("file {stream} read {} bytes", bytes.len());
    let appended = core
        .files()
        .with_client_file(key, |file| {
            if file
                .state()
                .error()
                .is_some()
                || matches!(
                    file.state()
                        .completion(),
                    FileCompletionState::Delivered {
                        failed: true
                    }
                )
                || file
                    .state()
                    .closed()
            {
                return false;
            }
            file_append(
                file.state_mut()
                    .buffer_mut(),
                bytes,
            );
            true
        })
        .expect("indexed client file disappeared");
    appended.then_some(key)
}
/// Port of `file_read_done()`: queues at-most-once terminal delivery with the
/// peer's errno. Missing scoped streams are ignored.
pub fn file_read_done(core: ClientBorrow<'_>, scope: FileScope, stream: i32, result: io::Result<()>) {
    let stream = FileStream::new(stream);
    let Some(key) = ClientFiles::new(core).key_for_stream(scope, stream) else {
        return;
    };
    soma_platform::log_debug!("file {stream} read done");
    ClientFiles::new(core).request_completion(key, result, FileTerminalCallback::Done);
}

/// Retries queued peer chunks once in the role's file phase, outside file storage borrows.
pub fn file_retry_pending_pushes(core: ClientBorrow<'_>) {
    ClientFiles::new(core).retry_pending_pushes();
}

/// Services one stream's immediate I/O and retired-task completion outside
/// file borrows; shutdown writes request another turn while still draining.
pub fn file_service_io(core: ClientBorrow<'_>, io: &mut IoContext<'_>, key: ClientFileKey) {
    // Step 1: service immediate descriptors before considering a transport's terminal fence.
    let files = core.files();
    let Some((immediate_read, immediate_write, shutdown)) = files.with_client_file(key, |file| {
        (
            matches!(
                file.state()
                    .io(),
                Some(ClientFileIo::ImmediateRead { .. })
            ),
            matches!(
                file.state()
                    .io(),
                Some(ClientFileIo::ImmediateWrite { .. })
            ),
            file.state()
                .shutdown_requested(),
        )
    }) else {
        return;
    };
    if immediate_read && file_immediate_read_turn(files, io.resources(), key) {
        file_read_finished(core, io, key);
        return;
    }
    if immediate_write {
        if file_immediate_write_turn(files, io.resources_mut(), key) {
            file_write_finished(core, io, key);
            return;
        }
        if shutdown {
            io.request_core_turn();
        }
    }
    // Step 2: task retirement must precede native closure and terminal delivery.
    file_service_retired_transport(core, io, key);
}

/// Finishes a task's pending terminal event only after its join obligation has retired.
/// Applies shutdown fallback after normal completion, preserving resource/reply/completion order.
fn file_service_retired_transport(core: ClientBorrow<'_>, io: &mut IoContext<'_>, key: ClientFileKey) {
    let files = core.files();
    let Some((source, write_mode)) = files
        .with_client_file(key, |file| {
            if !file
                .state()
                .transport_done_pending()
            {
                return None;
            }
            let source = match file
                .state()
                .io()
                .as_ref()
            {
                Some(ClientFileIo::PollableRead {
                    source,
                    ..
                })
                | Some(ClientFileIo::PollableWrite {
                    source,
                    ..
                }) => Some(*source),
                _ => None,
            };
            Some((
                source,
                matches!(
                    file.state()
                        .io(),
                    Some(ClientFileIo::PollableWrite { .. })
                ),
            ))
        })
        .flatten()
    else {
        return;
    };
    if source.is_some_and(|source| {
        io.resources()
            .has_task(source)
    }) {
        return;
    }
    files.with_client_file(key, |file| {
        file.state_mut()
            .set_transport_done_pending(false)
    });
    if write_mode {
        file_write_finished(core, io, key);
    } else {
        file_read_finished(core, io, key);
    }

    let shutdown = files
        .with_client_file(key, |file| {
            file.state()
                .shutdown_requested()
                && matches!(
                    file.state()
                        .completion(),
                    FileCompletionState::Open
                )
                && !matches!(
                    file.state()
                        .io(),
                    Some(ClientFileIo::ImmediateWrite { .. })
                )
        })
        .unwrap_or(false);
    if shutdown {
        file_close_resource(files, io.resources_mut(), key);
        ClientFiles::new(core).request_completion(
            key,
            Err(io::Error::from(rustix_io::Errno::INTR)),
            FileTerminalCallback::Done,
        );
    }
}

#[cfg(test)]
mod tests {
    mod immediate_io {
        use super::super::*;
        use crate::file::client_file::ClientFile;

        fn register_file(files: &ClientFileOwners, stream: i32, native: ClientFileIo) -> ClientFileKey {
            let mut file = ClientFile::new(None, None, FileStream::new(stream), false);
            file.state_mut()
                .set_io(Some(native));
            files.with_registry_mut(|registry| {
                registry
                    .try_insert_client_file(FileScope::Role, stream, file)
                    .unwrap_or_else(|_| panic!("failed to register immediate file"))
            })
        }

        /// Immediate service and shutdown retirement need only the original file owner and resource table.
        #[test]
        fn writes_drain_before_close_and_reads_reach_eof_without_a_root() {
            use std::fs::{self, File};

            use soma_test_harness::child_run;
            let root = child_run::new_run_root("file-immediate-owner");
            let path = root.join("payload");
            let files = ClientFileOwners::new();
            let mut resources = IoResources::default();
            let mut options = OpenOptions::new();
            options
                .write(true)
                .create(true)
                .truncate(true);
            let descriptor = options
                .mode(0o600)
                .open(&path)
                .unwrap();
            let resource = resources
                .try_register(UnregisteredResource::fd(descriptor.into()))
                .unwrap();
            let write_key = register_file(
                &files,
                7,
                ClientFileIo::ImmediateWrite {
                    resource,
                    pending: VecDeque::from([(b"raw\0\xff".to_vec(), 0)]),
                    close_requested: true,
                },
            );
            files.with_client_file(write_key, |file| {
                file.state_mut()
                    .set_shutdown_requested(true)
            });

            assert!(!file_shutdown_completion_ready(&files, &mut resources, write_key));
            assert!(file_immediate_write_turn(&files, &mut resources, write_key));
            assert!(
                resources
                    .descriptor(resource)
                    .is_ok(),
                "service closed the resource before completion"
            );
            file_close_resource(&files, &mut resources, write_key);
            assert!(
                resources
                    .descriptor(resource)
                    .is_err()
            );
            assert!(file_shutdown_completion_ready(&files, &mut resources, write_key));
            assert_eq!(fs::read(&path).unwrap(), b"raw\0\xff");

            let descriptor = File::open(&path).unwrap();
            let resource = resources
                .try_register(UnregisteredResource::fd(descriptor.into()))
                .unwrap();
            let read_key = register_file(
                &files,
                8,
                ClientFileIo::ImmediateRead {
                    resource,
                },
            );
            assert!(!file_immediate_read_turn(&files, &resources, read_key));
            assert!(file_immediate_read_turn(&files, &resources, read_key));
            files.with_client_file(read_key, |file| {
                file.state_mut()
                    .set_shutdown_requested(true)
            });
            assert!(file_shutdown_completion_ready(&files, &mut resources, read_key));
            assert!(
                resources
                    .descriptor(resource)
                    .is_err()
            );
            assert!(!file_immediate_read_turn(&files, &resources, read_key));
            assert!(!file_immediate_write_turn(&files, &mut resources, write_key));
            fs::remove_dir_all(root).unwrap();
        }
    }

    mod file_transport {
        use std::io::{Read, Write};
        use std::os::fd::OwnedFd;
        use std::os::unix::net::UnixStream as StdUnixStream;
        use std::time::Duration;

        use soma_runtime::flow::data_entry_receiver::data_entry;
        use soma_runtime::io_resources::io_resources::{IoResources, UnregisteredResource};
        #[cfg(soma_internal_resource_probe)]
        use soma_runtime::witness::ledger::live_counts;
        use tokio::sync::watch;

        use super::super::{
            FileDriverEvent, FileTaskMode, FileTransport, PollableTaskResource, ResourceEpoch,
            ResourceFlowProducer,
        };
        use crate::file::file_operations::file_output_channel;
        use crate::file::file_transport::file_event_channel;

        fn pollable_fixture() -> (IoResources, ResourceEpoch, PollableTaskResource, StdUnixStream) {
            let (endpoint, peer) = StdUnixStream::pair().expect("failed to create file task socketpair");
            endpoint
                .set_nonblocking(true)
                .expect("failed to make file task endpoint nonblocking");
            let mut resources = IoResources::default();
            let resource = resources
                .try_register(UnregisteredResource::fd(OwnedFd::from(endpoint)))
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
            use std::net::Shutdown;

            use soma_test_harness::local_runtime;
            use tokio::{task, time};
            local_runtime::run_local(|| async {
                let (_resources, source, lease, mut peer) = pollable_fixture();
                let (events, mut received) = file_event_channel();
                let (_cancel, cancel) = watch::channel(false);
                let (data, _data_receiver) = data_entry();
                let task = task::spawn_local(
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
                peer.shutdown(Shutdown::Write)
                    .unwrap();

                let mut bytes = Vec::new();
                loop {
                    match time::timeout(Duration::from_secs(2), received.recv())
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
                time::timeout(Duration::from_secs(2), task)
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
            use soma_test_harness::local_runtime;

            local_runtime::run_local(|| async {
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
            use soma_test_harness::local_runtime;
            use tokio::{task, time};
            local_runtime::run_local(|| async {
                let (_resources, source, lease, mut peer) = pollable_fixture();
                let (events, mut received) = file_event_channel();
                let (output, output_receiver) = file_output_channel();
                let (_cancel, cancel) = watch::channel(false);
                let (data, _data_receiver) = data_entry();
                let task = task::spawn_local(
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
                    match time::timeout(Duration::from_secs(2), received.recv())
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
                time::timeout(Duration::from_secs(2), task)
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

    mod errors {
        use bstr::BString;
        use rustix::io::Errno;
        use soma_kernel::error::{ClientError, Error, Message};

        /// Given file failures and raw paths, when formatted, then libc wording and path bytes survive.
        #[test]
        fn raw_paths_preserved() {
            // Given
            let cases: &[(Errno, &[u8])] = &[
                (Errno::NOENT, b"No such file or directory"),
                (Errno::ACCESS, b"Permission denied"),
                (Errno::INTR, b"Interrupted system call"),
                (Errno::NOTDIR, b"Not a directory"),
                (Errno::ISDIR, b"Is a directory"),
                (Errno::IO, b"Input/output error"),
                (Errno::LOOP, b"Too many levels of symbolic links"),
            ];
            for &(error, reason) in cases {
                // When
                let failure = Error::from(ClientError::FileIo {
                    path: BString::from(b"/path-\xff"),
                    source: error.into(),
                });
                let actual = failure.message();
                // Then
                let mut expected = reason.to_vec();
                expected.extend_from_slice(b": /path-\xff");
                assert_eq!(actual.as_slice(), expected, "error {error:?}");
            }
        }
    }

    mod open_targets {
        use std::io::Read;
        use std::os::unix::net::UnixStream;
        use std::time::Duration;

        use soma_test_harness::local_runtime::run_local;
        use soma_tmux_ipc::frame::{FrameHeader, WIRE_HEADER_LEN};
        use soma_tmux_ipc::message_type::MessageType;
        use tokio::time;

        use super::super::*;
        use crate::client::Client;
        use crate::client_view::ClientView;
        use crate::file::file_protocol::{STDIN_FD, STDOUT_FD};
        use crate::test_fixtures::{ClientFixture, ClientIoFixture, closed_sender, received_message};

        /// Path opens keep raw names, nonblocking I/O, create modes and all wire flag combinations.
        #[test]
        fn path_open_preserves_flags_modes_and_raw_bytes() {
            use std::env;
            use std::fs::{self, File};
            use std::io::Write;
            use std::os::unix::fs::PermissionsExt;

            use rustix::fs::{self as rustix_fs, Mode};
            use rustix::process;
            use soma_test_harness::child_run;
            use soma_test_harness::child_test::ChildTest;

            const CHILD: &str = "SOMA_FILE_OPEN_FLAGS_CHILD";
            if env::var_os(CHILD).is_none() {
                ChildTest::new(
                    "file::file_operations::tests::open_targets::path_open_preserves_flags_modes_and_raw_bytes",
                )
                .env(CHILD, "1")
                .run();
                return;
            }
            process::umask(Mode::empty());
            let root = child_run::new_run_root("file-open-flags");
            let path = root.join(OsStr::from_bytes(b"payload-\xff"));
            let raw_path = path
                .as_os_str()
                .as_bytes();
            for (flags, expected) in [
                (OFlags::empty(), b"newsting".as_slice()),
                (OFlags::APPEND, b"existingnew"),
                (OFlags::TRUNC, b"new"),
                (OFlags::APPEND | OFlags::TRUNC, b"new"),
            ] {
                fs::write(&path, b"existing").unwrap();
                let descriptor = FileOpenTarget::Path
                    .open(raw_path, flags, FileDirection::Write, false, false)
                    .unwrap();
                let actual = rustix_fs::fcntl_getfl(&descriptor).unwrap();
                assert!(actual.contains(OFlags::NONBLOCK | OFlags::WRONLY));
                assert_eq!(actual.contains(OFlags::APPEND), flags.contains(OFlags::APPEND));
                assert!(
                    rustix_io::fcntl_getfd(&descriptor)
                        .unwrap()
                        .contains(rustix_io::FdFlags::CLOEXEC)
                );
                File::from(descriptor)
                    .write_all(b"new")
                    .unwrap();
                assert_eq!(fs::read(&path).unwrap(), expected);
                fs::remove_file(&path).unwrap();
            }
            let descriptor = FileOpenTarget::Path
                .open(raw_path, OFlags::TRUNC, FileDirection::Write, false, false)
                .unwrap();
            let file = File::from(descriptor);
            let permissions = file
                .metadata()
                .unwrap()
                .permissions();
            assert_eq!(permissions.mode() & 0o777, 0o644);
            drop(file);
            let descriptor = FileOpenTarget::Path
                .open(raw_path, OFlags::empty(), FileDirection::Read, false, false)
                .unwrap();
            assert!(
                rustix_fs::fcntl_getfl(&descriptor)
                    .unwrap()
                    .contains(OFlags::NONBLOCK)
            );
            assert!(
                rustix_io::fcntl_getfd(&descriptor)
                    .unwrap()
                    .contains(rustix_io::FdFlags::CLOEXEC)
            );
            drop(descriptor);
            fs::remove_file(&path).unwrap();
            let error = FileOpenTarget::Path
                .open(raw_path, OFlags::empty(), FileDirection::Read, false, false)
                .unwrap_err();
            assert_eq!(error.raw_os_error(), Some(rustix_io::Errno::NOENT.raw_os_error()));
            fs::remove_dir_all(root).unwrap();
        }

        /// Standard streams are cloned above fd 2 with CLOEXEC without closing the inherited stream.
        #[test]
        fn standard_stream_clones_are_independently_owned() {
            use std::os::fd::AsRawFd;

            for (direction, descriptor) in [
                (FileDirection::Read, STDIN_FD),
                (FileDirection::Write, STDOUT_FD),
                (FileDirection::Write, STDERR_FD),
            ] {
                let duplicate = FileOpenTarget::StandardStream(descriptor)
                    .open(b"-", OFlags::empty(), direction, true, false)
                    .unwrap();
                assert!(duplicate.as_raw_fd() >= 3);
                assert!(
                    rustix_io::fcntl_getfd(&duplicate)
                        .unwrap()
                        .contains(rustix_io::FdFlags::CLOEXEC)
                );
                drop(duplicate);
            }
            assert!(rustix_io::fcntl_getfd(io::stdin()).is_ok());
            assert!(rustix_io::fcntl_getfd(io::stdout()).is_ok());
            assert!(rustix_io::fcntl_getfd(io::stderr()).is_ok());
        }

        /// A file payload delivered by the peer dispatcher; open functions inspect only its payload.
        fn message(payload: &[u8]) -> PeerMessage {
            received_message(
                FrameHeader {
                    message_type: 0,
                    encoded_len: 0,
                    peer_id: 8,
                    process_id: 0,
                },
                payload,
                None,
            )
        }

        /// Uses the existing client connection fixture to observe replies on a real peer.
        fn connect_file_peer(
            clients: ClientBorrow<'_>,
            transport: &mut ClientIoFixture,
        ) -> (PeerSender, UnixStream) {
            let (socket, peer) = UnixStream::pair().unwrap();
            peer.set_nonblocking(true)
                .unwrap();
            let client = transport.connect(clients, socket.into());
            let sender = ClientView::new(clients, client)
                .read(Client::peer_sender)
                .unwrap();
            (sender, peer)
        }

        /// Reads the complete payload independently of the message codecs.
        fn read_file_frame(peer: &mut UnixStream) -> (u32, Vec<u8>) {
            let mut header = [0; WIRE_HEADER_LEN];
            peer.read_exact(&mut header)
                .unwrap();
            let kind = u32::from_ne_bytes(
                header[..4]
                    .try_into()
                    .unwrap(),
            );
            let length = u32::from_ne_bytes(
                header[4..8]
                    .try_into()
                    .unwrap(),
            ) as usize;
            assert!(length >= header.len());
            let mut payload = vec![0; length - header.len()];
            peer.read_exact(&mut payload)
                .unwrap();
            (kind, payload)
        }

        /// Frames are queued synchronously; completion delivery is outside these wire assertions.
        async fn flush_file_replies(transport: &mut ClientIoFixture, sender: &PeerSender) {
            time::timeout(Duration::from_secs(2), transport.flush_outbound(sender.id()))
                .await
                .unwrap()
                .unwrap();
        }

        /// Successful and rejected write opens send the requested stream and their exact errno.
        #[test]
        fn write_ready_frames_preserve_stream_and_open_result() {
            use tokio::time;
            run_local(|| async {
                // Given
                let mut fixture = ClientFixture::new();
                let (clients, transport) = fixture.split();
                let (sender, mut peer) = connect_file_peer(clients, transport);
                let cases: &[(i32, i32, &[u8], i32)] = &[(23, -1, b"/dev/null\0", 0), (24, 99, b"-\0", 9)];
                for &(stream, descriptor, path, error) in cases {
                    let mut payload =
                        [stream.to_ne_bytes(), descriptor.to_ne_bytes(), 0_i32.to_ne_bytes()].concat();
                    payload.extend_from_slice(path);
                    let open_message = message(&payload);

                    // When
                    let mut io = transport.io_context();
                    let events = io.file_events();
                    file_write_open(
                        clients,
                        io.io(),
                        events,
                        &sender,
                        &open_message,
                        true,
                        false,
                        false,
                        spawn_file_task,
                    );
                    time::timeout(Duration::from_secs(2), transport.flush_outbound(sender.id()))
                        .await
                        .unwrap()
                        .unwrap();

                    // Then
                    let expected = [stream.to_ne_bytes(), error.to_ne_bytes()].concat();
                    assert_eq!(read_file_frame(&mut peer), (u32::from(MessageType::MSG_WRITE_READY), expected));
                }
            })
            .unwrap();
        }

        /// Write completion sends success or the first recorded error, not a later failure.
        #[test]
        fn write_done_frames_preserve_the_first_error() {
            use rustix::io as rustix_io;
            run_local(|| async {
                // Given
                let mut fixture = ClientFixture::new();
                let (clients, transport) = fixture.split();
                let (sender, mut peer) = connect_file_peer(clients, transport);
                let files = ClientFiles::new(clients);
                for (stream, error) in [(23_i32, 0_i32), (24, 28)] {
                    let key = files.create_with_peer(Some(sender.clone()), FileStream::new(stream), false);
                    if error != 0 {
                        clients
                            .files()
                            .with_client_file(key, |file| {
                                file.record_error(io::Error::from_raw_os_error(error));
                                file.record_error(io::Error::from(rustix_io::Errno::IO));
                            });
                    }

                    // When
                    file_write_close(
                        clients,
                        transport
                            .io_context()
                            .io(),
                        &message(&stream.to_ne_bytes()),
                    );
                    flush_file_replies(transport, &sender).await;

                    // Then
                    let expected = [stream.to_ne_bytes(), error.to_ne_bytes()].concat();
                    assert_eq!(read_file_frame(&mut peer), (u32::from(MessageType::MSG_WRITE_DONE), expected));
                }
            })
            .unwrap();
        }

        /// A retired read sends success or its retained first error through the normal service path.
        #[test]
        fn read_finished_frames_preserve_the_first_error() {
            use rustix::io as rustix_io;
            run_local(|| async {
                // Given
                let mut fixture = ClientFixture::new();
                let (clients, transport) = fixture.split();
                let (sender, mut peer) = connect_file_peer(clients, transport);
                let files = ClientFiles::new(clients);
                for (stream, error) in [(23_i32, 0_i32), (24, 9)] {
                    let key = files.create_with_peer(Some(sender.clone()), FileStream::new(stream), false);
                    if error != 0 {
                        clients
                            .files()
                            .with_client_file(key, |file| {
                                file.record_error(io::Error::from_raw_os_error(error));
                            });
                    }
                    let result = if error == 0 {
                        Ok(())
                    } else {
                        Err(io::Error::from(rustix_io::Errno::IO))
                    };
                    files.transport_done(key, result);

                    // When
                    file_service_io(
                        clients,
                        transport
                            .io_context()
                            .io(),
                        key,
                    );
                    flush_file_replies(transport, &sender).await;

                    // Then
                    let expected = [stream.to_ne_bytes(), error.to_ne_bytes()].concat();
                    assert_eq!(read_file_frame(&mut peer), (u32::from(MessageType::MSG_READ_DONE), expected));
                }
            })
            .unwrap();
        }

        /// A rejected read descriptor replies with EBADF and the original stream.
        #[test]
        fn failed_read_open_frame_preserves_errno() {
            run_local(|| async {
                // Given
                let mut fixture = ClientFixture::new();
                let (clients, transport) = fixture.split();
                let (sender, mut peer) = connect_file_peer(clients, transport);
                let mut payload = [23_i32.to_ne_bytes(), 99_i32.to_ne_bytes()].concat();
                payload.extend_from_slice(b"-\0");
                let open_message = message(&payload);

                // When
                let mut io = transport.io_context();
                let events = io.file_events();
                file_read_open(
                    clients,
                    io.io(),
                    events,
                    &sender,
                    &open_message,
                    true,
                    false,
                    false,
                    spawn_file_task,
                );
                flush_file_replies(transport, &sender).await;

                // Then
                let expected = [23_i32.to_ne_bytes(), 9_i32.to_ne_bytes()].concat();
                assert_eq!(read_file_frame(&mut peer), (u32::from(MessageType::MSG_READ_DONE), expected));
            })
            .unwrap();
        }

        /// An immediate reader reaching EOF during open replies with zero errno and no data frame.
        #[test]
        fn immediate_read_open_frame_reports_eof() {
            run_local(|| async {
                // Given
                let mut fixture = ClientFixture::new();
                let (clients, transport) = fixture.split();
                let (sender, mut peer) = connect_file_peer(clients, transport);
                let mut payload = [23_i32.to_ne_bytes(), (-1_i32).to_ne_bytes()].concat();
                payload.extend_from_slice(b"/dev/null\0");
                let open_message = message(&payload);

                // When
                let mut io = transport.io_context();
                let events = io.file_events();
                file_read_open(
                    clients,
                    io.io(),
                    events,
                    &sender,
                    &open_message,
                    false,
                    false,
                    false,
                    spawn_file_task,
                );
                flush_file_replies(transport, &sender).await;

                // Then
                let expected = [23_i32.to_ne_bytes(), 0_i32.to_ne_bytes()].concat();
                assert_eq!(read_file_frame(&mut peer), (u32::from(MessageType::MSG_READ_DONE), expected));
            })
            .unwrap();
        }

        /// Cancel without a pollable task replies with successful ReadDone, not the stored error.
        #[test]
        fn canceled_read_without_task_frame_reports_success() {
            use rustix::io as rustix_io;
            run_local(|| async {
                // Given
                let mut fixture = ClientFixture::new();
                let (clients, transport) = fixture.split();
                let (sender, mut peer) = connect_file_peer(clients, transport);
                let files = ClientFiles::new(clients);
                let key = files.create_with_peer(Some(sender.clone()), FileStream::new(23), false);
                clients
                    .files()
                    .with_client_file(key, |file| {
                        file.record_error(io::Error::from(rustix_io::Errno::IO));
                    });

                // When
                file_read_cancel(
                    clients,
                    transport
                        .io_context()
                        .io(),
                    &message(&23_i32.to_ne_bytes()),
                );
                flush_file_replies(transport, &sender).await;

                // Then
                let expected = [23_i32.to_ne_bytes(), 0_i32.to_ne_bytes()].concat();
                assert_eq!(read_file_frame(&mut peer), (u32::from(MessageType::MSG_READ_DONE), expected));
            })
            .unwrap();
        }

        /// Given wire target -1, when a path is opened and written, then it creates a file even with streams disabled.
        #[test]
        fn path_target_creates_and_writes_raw_bytes() {
            use std::fs;

            use soma_test_harness::child_run;
            // Given
            let root = child_run::new_run_root("file-open-target");
            let path = root.join("payload");
            run_local(|| async {
                let mut fixture = ClientFixture::new();
                let (clients, transport) = fixture.split();
                let (mut io, peers) = transport.io_context_and_peers();
                let peer = closed_sender(
                    peers,
                    io.io()
                        .resources_mut(),
                );
                let payload = message::file::WriteOpen {
                    stream: 7,
                    fd: -1,
                    flags: OFlags::TRUNC.bits() as i32,
                    path: Some(
                        path.as_os_str()
                            .as_encoded_bytes(),
                    ),
                }
                .encode()
                .payload()
                .to_vec();
                let open_message = message(&payload);
                // When
                let mut io = transport.io_context();
                let events = io.file_events();
                file_write_open(
                    clients,
                    io.io(),
                    events,
                    &peer,
                    &open_message,
                    false,
                    false,
                    false,
                    spawn_file_task,
                );
                let payload = message::file::WriteData {
                    stream: 7,
                    data: b"raw\0\xff",
                }
                .encode()
                .payload()
                .to_vec();
                file_write_data(
                    clients,
                    transport
                        .io_context()
                        .io(),
                    &message(&payload),
                );
                // Then
                assert_eq!(fs::read(&path).unwrap(), b"raw\0\xff", "path target changed output bytes");
            })
            .unwrap();
            fs::remove_dir_all(root).unwrap();
        }

        /// Given wrong-direction or unknown wire descriptors, when opened, then no descriptor is installed.
        #[test]
        fn wrong_direction_and_unknown_streams_are_rejected() {
            run_local(|| async {
                // Given
                let mut fixture = ClientFixture::new();
                let (clients, transport) = fixture.split();
                let (mut io, peers) = transport.io_context_and_peers();
                let peer = closed_sender(
                    peers,
                    io.io()
                        .resources_mut(),
                );
                let mut stream = 10;
                for write in [false, true] {
                    for descriptor in [if write { STDIN_FD } else { STDOUT_FD }, -2, 99] {
                        let payload = if write {
                            message::file::WriteOpen {
                                stream,
                                fd: descriptor,
                                flags: 0,
                                path: Some(b""),
                            }
                            .encode()
                            .payload()
                            .to_vec()
                        } else {
                            message::file::ReadOpen {
                                stream,
                                fd: descriptor,
                                path: Some(b""),
                            }
                            .encode()
                            .payload()
                            .to_vec()
                        };
                        let message = message(&payload);
                        // When
                        let mut io = transport.io_context();
                        let events = io.file_events();
                        if write {
                            file_write_open(
                                clients,
                                io.io(),
                                events,
                                &peer,
                                &message,
                                true,
                                false,
                                false,
                                spawn_file_task,
                            );
                        } else {
                            file_read_open(
                                clients,
                                io.io(),
                                events,
                                &peer,
                                &message,
                                true,
                                false,
                                false,
                                spawn_file_task,
                            );
                        }
                        // Then
                        let files = ClientFiles::new(clients);
                        let key = files
                            .key_for_stream(FileScope::Role, FileStream::new(stream))
                            .unwrap();
                        assert!(
                            clients
                                .files()
                                .with_client_file(key, |file| file
                                    .state()
                                    .io()
                                    .is_none())
                                .unwrap(),
                            "installed target {descriptor} for write={write}"
                        );
                        stream += 1;
                    }
                }
            })
            .unwrap();
        }
    }
}
