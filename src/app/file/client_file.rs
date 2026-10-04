use crate::app::server_client::{ClientFlags, ClientView, server_client_get_cwd};
use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::os::fd::{AsFd, OwnedFd};

use bstr::{BStr, BString};
use rustix::fs::{Mode, OFlags, open};
use rustix::io::{dup, read as fd_read, write as fd_write};
use tokio::sync::watch;

use crate::app::core::CoreState;
use crate::app::driver::IoContext;
use crate::app::file_driver::{
    FileDriverEvent, FileOutputSender, FileTaskMode, FileTransport, file_output_channel,
};
use crate::app::log::LogBytes;
use crate::error::ClientError;
use crate::mux::model::{ClientFileKey, ClientKey, FileScope};
use crate::platform::bytes::c_string_bytes;
use crate::runtime::fd::{FdClass, classify};
use crate::runtime::flow::{ResourceEpoch, ResourceFlowProducer};
use crate::runtime::identity::ResourceId;
use crate::runtime::io::{IoTaskKind, ModelLink, QuiesceIntent, TaskMetadata, UnregisteredResource};

use crate::ipc::owned::PeerMessage;
use crate::process::proc::{MessageType, PeerSender};

const STDIN_FD: i32 = 0;
const STDOUT_FD: i32 = 1;
const STDERR_FD: i32 = 2;
const WIRE_INT_SIZE: usize = size_of::<i32>();
const STREAM_MESSAGE_SIZE: usize = WIRE_INT_SIZE;
const MAX_FILE_PAYLOAD: usize = MAX_IMSGSIZE as usize - WIRE_HEADER_LEN;

/// A peer's stream identity, distinct from the descriptor carried by an open message.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct FileStream(i32);

impl From<i32> for FileStream {
    fn from(stream: i32) -> Self {
        Self(stream)
    }
}

impl std::fmt::Display for FileStream {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0
            .fmt(formatter)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(i32)]
pub(crate) enum FileOutput {
    Stdout = STDOUT_FD,
    Stderr = STDERR_FD,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum FileDirection {
    Read,
    Write,
}

fn decode_file_message<const N: usize>(payload: &[u8]) -> Option<([i32; N], &[u8])> {
    let header_size = N * WIRE_INT_SIZE;
    if payload.len() < header_size {
        return None;
    }
    let fields = std::array::from_fn(|index| {
        let offset = index * WIRE_INT_SIZE;
        let value = payload[offset..offset + WIRE_INT_SIZE]
            .try_into()
            .expect("file message field has the checked width");
        i32::from_ne_bytes(value)
    });
    Some((fields, &payload[header_size..]))
}

fn decode_exact_file_message<const N: usize>(payload: &[u8]) -> Option<[i32; N]> {
    let (fields, data) = decode_file_message(payload)?;
    data.is_empty()
        .then_some(fields)
}

fn encode_file_message<const N: usize>(fields: [i32; N], data: &[u8], terminate: bool) -> Vec<u8> {
    let mut payload = Vec::with_capacity(N * WIRE_INT_SIZE + data.len() + usize::from(terminate));
    for field in fields {
        payload.extend_from_slice(&field.to_ne_bytes());
    }
    payload.extend_from_slice(data);
    if terminate {
        payload.push(0);
    }
    payload
}

fn decode_file_result(payload: &[u8]) -> Option<(FileStream, io::Result<()>)> {
    let [stream, error] = decode_exact_file_message(payload)?;
    let result = if error == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(error))
    };
    Some((FileStream::from(stream), result))
}

impl FileStream {
    fn encode_result(self, error: Option<&io::Error>) -> Vec<u8> {
        let error = error.map_or(0, |error| {
            error
                .raw_os_error()
                .unwrap_or(rustix::io::Errno::IO.raw_os_error())
        });
        encode_file_message([self.0, error], &[], false)
    }
}
/// One client/server file stream tracked by the role registry.
pub struct ClientFile {
    client: Option<ClientKey>,
    peer: Option<PeerSender>,
    stream: FileStream,
    path: BString,
    state: ClientFileState,
}

struct ClientFileState {
    buffer: Vec<u8>,
    io: Option<ClientFileIo>,
    callback: ClientFileCallback,
    completion: FileCompletionState,
    error: Option<io::Error>,
    closed: bool,
    transport_done_pending: bool,
    push_pending: bool,
    shutdown_requested: bool,
}

impl ClientFileState {
    fn new(callback: ClientFileCallback) -> Self {
        Self {
            buffer: Vec::new(),
            io: None,
            callback,
            completion: FileCompletionState::Open,
            error: None,
            closed: false,
            transport_done_pending: false,
            push_pending: false,
            shutdown_requested: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum FileCompletionState {
    Open,
    Queued(FileTerminalCallback),
    Delivered {
        failed: bool,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum FileTerminalCallback {
    Done,
    Check,
    Silent,
}

enum ClientFileIo {
    ImmediateRead {
        resource: ResourceId,
    },
    ImmediateWrite {
        resource: ResourceId,
        pending: VecDeque<(Vec<u8>, usize)>,
        close_requested: bool,
    },
    PollableRead {
        resource: ResourceId,
        source: ResourceEpoch,
        cancel: watch::Sender<bool>,
    },
    PollableWrite {
        resource: ResourceId,
        source: ResourceEpoch,
        output: Option<FileOutputSender>,
        // Retain the sender so its receiver does not observe cancellation before output drains.
        _cancel_guard: watch::Sender<bool>,
        // Chunks the bounded task channel could not take yet; flushed on every
        // write progress. `None` output means close was requested.
        backlog: VecDeque<Vec<u8>>,
        close_requested: bool,
        // Bytes accepted but not yet written to the fd; the upstream
        // equivalent is EVBUFFER_LENGTH(cf->event->output).
        unwritten: usize,
    },
}

impl ClientFileIo {
    // Drop the sender only after the backlog drains, so close cannot overtake data.
    fn flush_pollable_write(&mut self) -> io::Result<()> {
        let ClientFileIo::PollableWrite {
            output,
            backlog,
            close_requested,
            ..
        } = self
        else {
            return Ok(());
        };
        let Some(sender) = output.as_ref() else { return Ok(()) };
        let mut result = Ok(());
        while let Some(chunk) = backlog.pop_front() {
            match sender.try_send(chunk) {
                Ok(()) => {}
                Err(tokio::sync::mpsc::error::TrySendError::Full(chunk)) => {
                    backlog.push_front(chunk);
                    return Ok(());
                }
                Err(tokio::sync::mpsc::error::TrySendError::Closed(_)) => {
                    result = Err(io::Error::from(rustix::io::Errno::IO));
                    backlog.clear();
                    break;
                }
            }
        }
        if *close_requested {
            output.take();
        }
        result
    }

    fn write_immediate(&mut self, io: &mut IoContext<'_>) -> (io::Result<()>, bool) {
        let Self::ImmediateWrite {
            resource,
            pending,
            close_requested,
        } = self
        else {
            return (Ok(()), false);
        };
        let Some((bytes, cursor)) = pending.front_mut() else {
            return (Ok(()), *close_requested);
        };
        let result = match io
            .resources()
            .descriptor(*resource)
        {
            Err(_) => Err(io::Error::from(rustix::io::Errno::IO)),
            Ok(descriptor) => match fd_write(descriptor, &bytes[*cursor..]) {
                Ok(0) => Err(io::Error::from(rustix::io::Errno::IO)),
                Ok(written) => {
                    *cursor += written;
                    if *cursor == bytes.len() {
                        pending.pop_front();
                    }
                    Ok(())
                }
                Err(error) => Err(error.into()),
            },
        };
        if result.is_err() {
            pending.clear();
        }
        (result, *close_requested && pending.is_empty())
    }
}

impl ClientFile {
    fn new(
        client: Option<ClientKey>,
        peer: Option<PeerSender>,
        stream: FileStream,
        callback: ClientFileCallback,
    ) -> Self {
        Self {
            client,
            peer,
            stream,
            path: BString::default(),
            state: ClientFileState::new(callback),
        }
    }

    fn record_error(&mut self, error: io::Error) {
        if self
            .state
            .error
            .is_none()
        {
            self.state
                .error = Some(error);
        }
    }

    fn append_bytes(&mut self, bytes: &[u8]) {
        file_append(
            &mut self
                .state
                .buffer,
            bytes,
        );
    }
}

/// One observable step in a client file operation.
pub enum ClientFileEvent<'a> {
    Data {
        bytes: &'a [u8],
    },
    Done {
        path: &'a BStr,
        result: io::Result<&'a [u8]>,
    },
    WriteProgress,
}

/// File callbacks may receive several data or write-progress events before completion.
pub(crate) type ClientFileCallback =
    Option<Box<dyn for<'a> FnMut(&CoreState, Option<ClientKey>, ClientFileEvent<'a>) -> usize>>;

use crate::ipc::codec::{MAX_IMSGSIZE, WIRE_HEADER_LEN};

#[path = "client_files.rs"]
mod client_files;
pub(crate) use client_files::ClientFiles;

fn file_append(buffer: &mut Vec<u8>, bytes: &[u8]) {
    let required = if bytes.is_empty() && buffer.capacity() == 0 {
        1
    } else {
        bytes.len()
    };
    buffer.reserve(required);
    buffer.extend_from_slice(bytes);
}

fn file_drain(buffer: &mut Vec<u8>, length: usize) {
    if length >= buffer.len() {
        *buffer = Vec::new();
    } else if length != 0 {
        buffer.drain(..length);
    }
}

fn file_callback_allowed(closed: bool, client_flags: Option<crate::app::server_client::ClientFlags>) -> bool {
    closed
        || client_flags.is_none()
        || client_flags.is_some_and(|flags| !flags.intersects(crate::app::server_client::ClientFlags::DEAD))
}

fn write_local_file(path: &[u8], flags: OFlags, bytes: &[u8]) -> io::Result<()> {
    let descriptor = open(path, flags | OFlags::WRONLY | OFlags::CREATE, Mode::from_bits_retain(0o666))?;
    let mut file = std::fs::File::from(descriptor);
    file.write_all(bytes)
        .map_err(|_| io::Error::from(rustix::io::Errno::IO))
}

fn read_local_file(path: &[u8]) -> io::Result<Vec<u8>> {
    let descriptor = open(path, OFlags::RDONLY, Mode::empty())?;
    let mut file = std::fs::File::from(descriptor);
    let mut bytes = Vec::new();
    let mut chunk = [0; 8192];
    loop {
        let length = file.read(&mut chunk)?;
        file_append(&mut bytes, &chunk[..length]);
        if length != chunk.len() {
            return Ok(bytes);
        }
    }
}

fn file_close_resource(io: &mut IoContext<'_>, key: ClientFileKey) {
    let Some(native) = ClientFiles::new(io.core())
        .with_client_file(key, |file| {
            file.state
                .io
                .take()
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
    if matches!(
        io.resources()
            .lifecycle(resource),
        Ok(crate::runtime::io::ResourceLifecycle::Active)
    ) {
        let _ = io
            .resources_mut()
            .begin_quiesce(resource, QuiesceIntent::Close);
    }
    let _ = io
        .resources_mut()
        .finish_quiesce(resource);
}

pub(crate) fn file_shutdown_begin(io: &mut IoContext<'_>) {
    let core = io.core();
    let keys = core.with_registry(|registry| {
        registry
            .client_file_keys_all()
            .collect::<Vec<_>>()
    });
    for key in keys {
        let Some(mut native) = ClientFiles::new(core).with_client_file(key, |file| {
            file.state
                .closed = true;
            file.state
                .shutdown_requested = true;
            file.state
                .io
                .take()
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
                ClientFiles::new(core).with_client_file(key, |file| {
                    file.state
                        .io = native.take()
                });
                file_close_resource(io, key);
                ClientFiles::new(core).request_completion(
                    key,
                    Err(io::Error::from(rustix::io::Errno::INTR)),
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
                    .unwrap()
                    .flush_pollable_write();
                if let Err(error) = error {
                    ClientFiles::new(core).with_client_file(key, |file| file.record_error(error));
                }
            }
        }
        ClientFiles::new(core).with_client_file(key, |file| {
            file.state
                .io = native
        });
    }
}

fn file_shutdown_completion_ready(io: &mut IoContext<'_>, key: ClientFileKey) -> bool {
    let core = io.core();
    let Some((shutdown, immediate_write, source)) = ClientFiles::new(core).with_client_file(key, |file| {
        let source = match &file
            .state
            .io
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
            file.state
                .shutdown_requested,
            matches!(
                file.state
                    .io,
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
    if immediate_write
        || source.is_some_and(|source| {
            io.resources()
                .has_task(source)
        })
    {
        return false;
    }
    file_close_resource(io, key);
    true
}

fn file_write_finished(io: &mut IoContext<'_>, key: ClientFileKey) {
    let core = io.core();
    let Some(message) = ClientFiles::new(core).with_client_file(key, |file| {
        file.stream
            .encode_result(
                file.state
                    .error
                    .as_ref(),
            )
    }) else {
        return;
    };
    file_close_resource(io, key);
    let _ = ClientFiles::new(core).send(key, MessageType::MSG_WRITE_DONE, &message);
    ClientFiles::new(core).request_completion(key, Ok(()), FileTerminalCallback::Check);
}

fn file_immediate_write_turn(io: &mut IoContext<'_>, key: ClientFileKey) -> bool {
    let core = io.core();
    let Some((error, finished)) =
        ClientFiles::new(core).with_client_file_io(key, |native| native.write_immediate(io))
    else {
        return false;
    };
    if let Err(error) = error {
        ClientFiles::new(core).with_client_file(key, |file| file.record_error(error));
    }
    finished
}

fn file_immediate_read_turn(io: &mut IoContext<'_>, key: ClientFileKey) -> bool {
    let core = io.core();
    let Some((resource, stream)) = ClientFiles::new(core)
        .with_client_file(key, |file| {
            match file
                .state
                .io
            {
                Some(ClientFileIo::ImmediateRead {
                    resource,
                }) => Some((resource, file.stream)),
                _ => None,
            }
        })
        .flatten()
    else {
        return false;
    };
    let Ok(descriptor) = io
        .resources()
        .descriptor(resource)
    else {
        ClientFiles::new(core)
            .with_client_file(key, |file| file.record_error(io::Error::from(rustix::io::Errno::IO)));
        return true;
    };
    let mut bytes = vec![0; 16 * 1024];
    match fd_read(descriptor, &mut bytes) {
        Ok(0) => true,
        Ok(length) => {
            ClientFiles::new(core).with_peer(key, |peer| stream.send_read(peer, &bytes[..length]));
            false
        }
        Err(error) => {
            ClientFiles::new(core).with_client_file(key, |file| file.record_error(error.into()));
            true
        }
    }
}

fn file_read_finished(io: &mut IoContext<'_>, key: ClientFileKey) {
    let core = io.core();
    let Some(done) = ClientFiles::new(core).with_client_file(key, |file| {
        file.stream
            .encode_result(
                file.state
                    .error
                    .as_ref(),
            )
    }) else {
        return;
    };
    let _ = ClientFiles::new(core).send(key, MessageType::MSG_READ_DONE, &done);
    file_close_resource(io, key);
    ClientFiles::new(core).request_completion(key, Ok(()), FileTerminalCallback::Silent);
}

fn file_install_io(
    io: &mut IoContext<'_>,
    key: ClientFileKey,
    descriptor: OwnedFd,
    direction: FileDirection,
) -> io::Result<()> {
    let core = io.core();
    let stream = ClientFiles::new(core)
        .with_client_file(key, |file| file.stream)
        .expect("created client file disappeared");
    let class = classify(descriptor.as_fd())?;
    let resource = io
        .resources_mut()
        .try_register(UnregisteredResource::fd(descriptor), ModelLink::File(stream.0))
        .map_err(|error| {
            drop(error.into_resource());
            io::Error::from(rustix::io::Errno::IO)
        })?;
    if matches!(class, FdClass::Immediate(_)) {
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
        ClientFiles::new(core).with_client_file(key, |file| {
            file.state
                .io = Some(native)
        });
        return Ok(());
    }

    let source = io
        .resources()
        .source(resource)
        .map_err(|_| io::Error::from(rustix::io::Errno::IO))?;
    let lease = io
        .resources()
        .try_lease_pollable(resource)
        .map_err(|_| io::Error::from(rustix::io::Errno::IO))?;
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
        io.file_events(),
        cancel_receiver,
        ResourceFlowProducer::new(source, io.data_entry()),
    );
    io.try_spawn_io_task(TaskMetadata::new(source, IoTaskKind::Pollable), task.run())
        .map_err(|_| io::Error::from(rustix::io::Errno::IO))?;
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
    ClientFiles::new(core).with_client_file(key, |file| {
        file.state
            .io = Some(native)
    });
    Ok(())
}

fn file_message_path(path: &[u8]) -> &[u8] {
    if path.is_empty() { b"-" } else { c_string_bytes(path) }
}

/// Open messages select a path with -1; other wire values name inherited standard streams.
enum FileOpenTarget {
    Path,
    StandardStream(i32),
}

impl From<i32> for FileOpenTarget {
    fn from(descriptor: i32) -> Self {
        match descriptor {
            -1 => Self::Path,
            descriptor => Self::StandardStream(descriptor),
        }
    }
}

impl FileOpenTarget {
    fn open(
        self,
        path: &[u8],
        flags: OFlags,
        direction: FileDirection,
        allow_streams: bool,
        close_received: bool,
    ) -> io::Result<OwnedFd> {
        let Self::StandardStream(descriptor) = self else {
            let (flags, mode) = match direction {
                FileDirection::Read => (OFlags::RDONLY, Mode::empty()),
                FileDirection::Write => (flags | OFlags::WRONLY | OFlags::CREATE, Mode::from_bits_retain(0o644)),
            };
            return Ok(open(path, flags | OFlags::NONBLOCK, mode)?);
        };
        if !allow_streams {
            return Err(io::Error::from(rustix::io::Errno::BADF));
        }
        let duplicate = match (direction, descriptor) {
            (FileDirection::Read, STDIN_FD) => dup(std::io::stdin()),
            (FileDirection::Write, STDOUT_FD) => dup(std::io::stdout()),
            (FileDirection::Write, STDERR_FD) => dup(std::io::stderr()),
            _ => return Err(io::Error::from(rustix::io::Errno::BADF)),
        }?;
        if close_received {
            // Ownership of the inherited stream transfers only after duplication succeeds.
            let _ = nix::unistd::close(descriptor);
        }
        Ok(duplicate)
    }
}

pub(crate) fn file_write_open(
    io: &mut IoContext<'_>,
    peer: &PeerSender,
    message: &PeerMessage,
    allow_streams: bool,
    close_received: bool,
    callback: ClientFileCallback,
) {
    let Some(([stream, descriptor, flags], path)) = decode_file_message(message.payload()) else {
        crate::fatalx!("bad MSG_WRITE_OPEN size");
    };
    let stream = FileStream(stream);
    let target = FileOpenTarget::from(descriptor);
    let flags = OFlags::from_bits_retain(flags as u32);
    let path = file_message_path(path);
    let core = io.core();
    crate::log_debug!("open write file {stream} {}", LogBytes::new(path));
    let error = if ClientFiles::new(core)
        .key_for_stream(FileScope::Role, stream)
        .is_some()
    {
        Some(io::Error::from(rustix::io::Errno::BADF))
    } else {
        let key = ClientFiles::new(core).create_with_peer(Some(peer.clone()), stream, callback);
        if ClientFiles::new(core)
            .with_client_file(key, |file| {
                file.state
                    .closed
            })
            .expect("created client file disappeared")
        {
            Some(io::Error::from(rustix::io::Errno::BADF))
        } else {
            let descriptor = target.open(path, flags, FileDirection::Write, allow_streams, close_received);
            match descriptor {
                Ok(descriptor) => file_install_io(io, key, descriptor, FileDirection::Write).err(),
                Err(error) => Some(error),
            }
        }
    };
    let reply = stream.encode_result(error.as_ref());
    let _ = peer.send(MessageType::MSG_WRITE_READY, &reply, None);
}
pub fn file_write_data(io: &mut IoContext<'_>, message: &PeerMessage) {
    let core = io.core();
    let Some(([stream], bytes)) = decode_file_message(message.payload()) else {
        crate::fatalx!("bad MSG_WRITE size");
    };
    let stream = FileStream(stream);
    let Some(key) = ClientFiles::new(core).key_for_stream(FileScope::Role, stream) else {
        crate::fatalx!("unknown stream number");
    };
    crate::log_debug!("write {} to file {stream}", bytes.len());
    let immediate = ClientFiles::new(core)
        .with_client_file(key, |file| {
            match file
                .state
                .io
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
        let _ = file_immediate_write_turn(io, key);
    } else {
        ClientFiles::new(core).flush_pollable_write(key);
    }
}
pub fn file_write_close(io: &mut IoContext<'_>, message: &PeerMessage) {
    let core = io.core();
    let Some([stream]) = decode_exact_file_message(message.payload()) else {
        crate::fatalx!("bad MSG_WRITE_CLOSE size");
    };
    let stream = FileStream(stream);
    let Some(key) = ClientFiles::new(core).key_for_stream(FileScope::Role, stream) else {
        crate::fatalx!("unknown stream number");
    };
    crate::log_debug!("close file {stream}");
    let finish = ClientFiles::new(core)
        .with_client_file(key, |file| {
            file.state
                .closed = true;
            match file
                .state
                .io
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
    if finish || file_immediate_write_turn(io, key) {
        file_write_finished(io, key);
    } else {
        ClientFiles::new(core).flush_pollable_write(key);
    }
}
impl FileStream {
    fn send_read(self, peer: Option<&PeerSender>, bytes: &[u8]) {
        // Each MSG_READ must fit in one imsg, including its stream identity.
        for chunk in bytes.chunks(MAX_FILE_PAYLOAD - STREAM_MESSAGE_SIZE) {
            crate::log_debug!("read {} from file {self}", chunk.len());
            let message = encode_file_message([self.0], chunk, false);
            if let Some(peer) = peer {
                let _ = peer.send(MessageType::MSG_READ, &message, None);
            }
        }
    }
}
pub(crate) fn file_read_open(
    io: &mut IoContext<'_>,
    peer: &PeerSender,
    message: &PeerMessage,
    allow_streams: bool,
    close_received: bool,
    callback: ClientFileCallback,
) {
    let Some(([stream, descriptor], path)) = decode_file_message(message.payload()) else {
        crate::fatalx!("bad MSG_READ_OPEN size");
    };
    let stream = FileStream(stream);
    let target = FileOpenTarget::from(descriptor);
    let path = file_message_path(path);
    let core = io.core();
    crate::log_debug!("open read file {stream} {}", LogBytes::new(path));
    let mut key = None;
    let error = if ClientFiles::new(core)
        .key_for_stream(FileScope::Role, stream)
        .is_some()
    {
        Some(io::Error::from(rustix::io::Errno::BADF))
    } else {
        let created = ClientFiles::new(core).create_with_peer(Some(peer.clone()), stream, callback);
        key = Some(created);
        let closed = ClientFiles::new(core)
            .with_client_file(created, |file| {
                file.state
                    .closed
            })
            .expect("created client file disappeared");
        if closed {
            Some(io::Error::from(rustix::io::Errno::BADF))
        } else {
            let descriptor =
                target.open(path, OFlags::empty(), FileDirection::Read, allow_streams, close_received);
            match descriptor {
                Ok(descriptor) => file_install_io(io, created, descriptor, FileDirection::Read).err(),
                Err(error) => Some(error),
            }
        }
    };
    if let Some(key) = key
        && error.is_none()
    {
        if ClientFiles::new(core)
            .with_client_file(key, |file| {
                matches!(
                    file.state
                        .io,
                    Some(ClientFileIo::ImmediateRead { .. })
                )
            })
            .unwrap()
        {
            if !file_immediate_read_turn(io, key) {
                return;
            }
            let reply = ClientFiles::new(core)
                .with_client_file(key, |file| {
                    stream.encode_result(
                        file.state
                            .error
                            .as_ref(),
                    )
                })
                .unwrap();
            file_close_resource(io, key);
            let _ = peer.send(MessageType::MSG_READ_DONE, &reply, None);
            ClientFiles::new(core).request_completion(key, Ok(()), FileTerminalCallback::Silent);
            return;
        } else {
            return;
        }
    }
    let reply = stream.encode_result(error.as_ref());
    let _ = peer.send(MessageType::MSG_READ_DONE, &reply, None);
    if let Some(key) = key
        && ClientFiles::new(core)
            .with_client_file(key, |file| {
                file.state
                    .io
                    .is_none()
            })
            .unwrap()
    {
        let result = error.map_or(Ok(()), Err);
        ClientFiles::new(core).request_completion(key, result, FileTerminalCallback::Silent);
    }
}
pub fn file_read_cancel(io: &mut IoContext<'_>, message: &PeerMessage) {
    let core = io.core();
    let Some([stream]) = decode_exact_file_message(message.payload()) else {
        crate::fatalx!("bad MSG_READ_CANCEL size");
    };
    let stream = FileStream(stream);
    let Some(key) = ClientFiles::new(core).key_for_stream(FileScope::Role, stream) else {
        crate::fatalx!("unknown stream number");
    };
    crate::log_debug!("cancel file {stream}");
    let cancel = ClientFiles::new(core)
        .with_client_file(key, |file| {
            match &file
                .state
                .io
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
        file_close_resource(io, key);
        let done = stream.encode_result(None);
        let _ = ClientFiles::new(core).send(key, MessageType::MSG_READ_DONE, &done);
        ClientFiles::new(core).request_completion(key, Ok(()), FileTerminalCallback::Silent);
    }
}
pub(crate) fn file_write_ready(
    core: &CoreState,
    scope: FileScope,
    message: &PeerMessage,
) -> crate::error::Result<()> {
    let Some((stream, result)) = decode_file_result(message.payload()) else {
        return Err(ClientError::FileMessageInvalid.into());
    };
    let Some(key) = ClientFiles::new(core).key_for_stream(scope, stream) else {
        return Ok(());
    };
    if let Err(error) = result {
        ClientFiles::new(core).request_completion(key, Err(error), FileTerminalCallback::Done);
    } else {
        ClientFiles::new(core).push(key);
    }
    Ok(())
}
pub(crate) fn file_write_done(
    core: &CoreState,
    scope: FileScope,
    message: &PeerMessage,
) -> crate::error::Result<()> {
    let Some((stream, result)) = decode_file_result(message.payload()) else {
        return Err(ClientError::FileMessageInvalid.into());
    };
    let Some(key) = ClientFiles::new(core).key_for_stream(scope, stream) else {
        return Ok(());
    };
    let client = ClientFiles::new(core)
        .with_client_file(key, |file| file.client)
        .expect("indexed client file disappeared");
    if !ClientFiles::new(core)
        .client_flags(client)
        .is_some_and(|flags| flags.intersects(ClientFlags::WRITE_ACK))
    {
        return Ok(());
    }
    crate::log_debug!("file {stream} write done");
    ClientFiles::new(core).request_completion(key, result, FileTerminalCallback::Done);
    Ok(())
}
pub(crate) fn file_read_data(
    core: &CoreState,
    scope: FileScope,
    message: &PeerMessage,
) -> crate::error::Result<()> {
    let Some(([stream], bytes)) = decode_file_message(message.payload()) else {
        return Err(ClientError::FileMessageInvalid.into());
    };
    let stream = FileStream(stream);
    let Some(key) = ClientFiles::new(core).key_for_stream(scope, stream) else {
        return Ok(());
    };
    crate::log_debug!("file {stream} read {} bytes", bytes.len());
    let appended = ClientFiles::new(core)
        .with_client_file(key, |file| {
            if file
                .state
                .error
                .is_some()
                || matches!(
                    file.state
                        .completion,
                    FileCompletionState::Delivered {
                        failed: true
                    }
                )
                || file
                    .state
                    .closed
            {
                return false;
            }
            file_append(
                &mut file
                    .state
                    .buffer,
                bytes,
            );
            true
        })
        .expect("indexed client file disappeared");
    if appended {
        ClientFiles::new(core).fire_read(key);
    }
    Ok(())
}
pub(crate) fn file_read_done(
    core: &CoreState,
    scope: FileScope,
    message: &PeerMessage,
) -> crate::error::Result<()> {
    let Some((stream, result)) = decode_file_result(message.payload()) else {
        return Err(ClientError::FileMessageInvalid.into());
    };
    let Some(key) = ClientFiles::new(core).key_for_stream(scope, stream) else {
        return Ok(());
    };
    crate::log_debug!("file {stream} read done");
    ClientFiles::new(core).request_completion(key, result, FileTerminalCallback::Done);
    Ok(())
}

pub(crate) fn file_dispatch(driver: &mut crate::app::driver::RoleDriver, remaining: &mut usize) {
    while let Some(key) = driver.pop_file_done(remaining) {
        let mut io = driver.io_context();
        let core = io.core();
        if !file_shutdown_completion_ready(&mut io, key) {
            core.enqueue_file_done(key);
            continue;
        }
        ClientFiles::new(core).deliver_completion(key);
    }

    driver.dispatch_file_turn(|io, event| {
        let core = io.core();
        let source = match &event {
            FileDriverEvent::Data {
                source,
                ..
            }
            | FileDriverEvent::WriteProgress {
                source,
                ..
            }
            | FileDriverEvent::Done {
                source,
                ..
            } => *source,
        };
        let Some(key) = ClientFiles::new(core).key_for_source(source) else {
            return;
        };
        match event {
            FileDriverEvent::Data {
                bytes,
                ..
            } => {
                let files = ClientFiles::new(core);
                let Some(stream) = files.with_client_file(key, |file| file.stream) else {
                    return;
                };
                files.with_peer(key, |peer| stream.send_read(peer, &bytes));
            }
            FileDriverEvent::WriteProgress {
                bytes,
                ..
            } => {
                let callback = ClientFiles::new(core)
                    .with_client_file(key, |file| {
                        if let Some(ClientFileIo::PollableWrite {
                            unwritten,
                            ..
                        }) = &mut file
                            .state
                            .io
                        {
                            *unwritten -= bytes;
                        }
                        file.state
                            .callback
                            .take()
                    })
                    .flatten();
                ClientFiles::new(core).flush_pollable_write(key);
                if let Some(mut callback) = callback {
                    let _ = callback(core, None, ClientFileEvent::WriteProgress);
                    ClientFiles::new(core).with_client_file(key, |file| {
                        file.state
                            .callback = Some(callback)
                    });
                }
            }
            FileDriverEvent::Done {
                result,
                ..
            } => {
                ClientFiles::new(core).with_client_file(key, |file| {
                    if let Err(error) = result {
                        file.record_error(error);
                    }
                    file.state
                        .transport_done_pending = true;
                });
            }
        }
    });

    ClientFiles::new(
        driver
            .io_context()
            .core(),
    )
    .retry_pending_pushes();

    let keys = driver
        .io_context()
        .core()
        .with_registry(|registry| {
            registry
                .client_file_keys_all()
                .collect::<Vec<_>>()
        });
    for key in keys {
        let mut io = driver.io_context();
        let core = io.core();
        let Some((immediate_read, immediate_write, shutdown)) =
            ClientFiles::new(core).with_client_file(key, |file| {
                (
                    matches!(
                        file.state
                            .io,
                        Some(ClientFileIo::ImmediateRead { .. })
                    ),
                    matches!(
                        file.state
                            .io,
                        Some(ClientFileIo::ImmediateWrite { .. })
                    ),
                    file.state
                        .shutdown_requested,
                )
            })
        else {
            continue;
        };
        if immediate_read && file_immediate_read_turn(&mut io, key) {
            file_read_finished(&mut io, key);
            continue;
        }
        if immediate_write {
            if file_immediate_write_turn(&mut io, key) {
                file_write_finished(&mut io, key);
                continue;
            }
            if shutdown {
                io.request_core_turn();
            }
        }
        let Some((source, write_mode)) = ClientFiles::new(core)
            .with_client_file(key, |file| {
                if !file
                    .state
                    .transport_done_pending
                {
                    return None;
                }
                let source = match file
                    .state
                    .io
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
                        file.state
                            .io,
                        Some(ClientFileIo::PollableWrite { .. })
                    ),
                ))
            })
            .flatten()
        else {
            continue;
        };
        if source.is_some_and(|source| {
            io.resources()
                .has_task(source)
        }) {
            continue;
        }
        ClientFiles::new(core).with_client_file(key, |file| {
            file.state
                .transport_done_pending = false
        });
        if write_mode {
            file_write_finished(&mut io, key);
        } else {
            file_read_finished(&mut io, key);
        }

        let shutdown = ClientFiles::new(core)
            .with_client_file(key, |file| {
                file.state
                    .shutdown_requested
                    && matches!(
                        file.state
                            .completion,
                        FileCompletionState::Open
                    )
                    && !matches!(
                        file.state
                            .io,
                        Some(ClientFileIo::ImmediateWrite { .. })
                    )
            })
            .unwrap_or(false);
        if shutdown {
            file_close_resource(&mut io, key);
            ClientFiles::new(core).request_completion(
                key,
                Err(io::Error::from(rustix::io::Errno::INTR)),
                FileTerminalCallback::Done,
            );
        }
    }
}

#[cfg(test)]
mod tests {

    mod messages {
        use super::super::*;
        use crate::error::{Code, Message};
        use crate::ipc::owned::PeerMessageHeader;

        /// Given truncated file frames, when dispatched, then all four entry points reject them.
        #[test]
        fn malformed_payloads_rejected() {
            let core = crate::app::core::test_support::test_core();
            for length in 0..WIRE_INT_SIZE * 2 {
                let message = PeerMessage::new(
                    PeerMessageHeader {
                        message_type: 0,
                        encoded_len: 0,
                        peer_id: 8,
                        process_id: 0,
                    },
                    &vec![0; length],
                    None,
                );
                for result in [
                    file_write_ready(&core, FileScope::Role, &message),
                    file_write_done(&core, FileScope::Role, &message),
                    file_read_done(&core, FileScope::Role, &message),
                ] {
                    let error = result.unwrap_err();
                    assert!(matches!(error.code(), Code::Client(ClientError::FileMessageInvalid)));
                    assert_eq!(error.message(), b"invalid client file message");
                }
                if length < WIRE_INT_SIZE {
                    let error = file_read_data(&core, FileScope::Role, &message).unwrap_err();
                    assert!(matches!(error.code(), Code::Client(ClientError::FileMessageInvalid)));
                    assert_eq!(error.message(), b"invalid client file message");
                }
            }
        }
    }

    mod open_targets {
        use super::super::*;
        use crate::app::driver::{RoleDriver, run_role};
        use crate::ipc::owned::PeerMessageHeader;

        /// A file payload delivered by the peer dispatcher; open functions inspect only its payload.
        fn message(payload: &[u8]) -> PeerMessage {
            PeerMessage::new(
                PeerMessageHeader {
                    message_type: 0,
                    encoded_len: 0,
                    peer_id: 8,
                    process_id: 0,
                },
                payload,
                None,
            )
        }

        /// Given wire target -1, when a path is opened and written, then it creates a file even with streams disabled.
        #[test]
        fn path_target_creates_and_writes_raw_bytes() {
            // Given
            let root = crate::app::test_support::new_run_root("file-open-target");
            let path = root.join("payload");
            run_role(|| async {
                let mut driver = RoleDriver::start(crate::app::core::test_support::test_core()).unwrap();
                let peer = crate::process::proc::test_support::closed_sender(&mut driver.io_context());
                let payload = encode_file_message(
                    [7, -1, OFlags::TRUNC.bits() as i32],
                    path.as_os_str()
                        .as_encoded_bytes(),
                    true,
                );
                let open_message = message(&payload);
                // When
                file_write_open(&mut driver.io_context(), &peer, &open_message, false, false, None);
                let payload = encode_file_message([7], b"raw\0\xff", false);
                file_write_data(&mut driver.io_context(), &message(&payload));
                // Then
                assert_eq!(std::fs::read(&path).unwrap(), b"raw\0\xff", "path target changed output bytes");
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
            std::fs::remove_dir_all(root).unwrap();
        }

        /// Given wrong-direction or unknown wire descriptors, when opened, then no descriptor is installed.
        #[test]
        fn wrong_direction_and_unknown_streams_are_rejected() {
            run_role(|| async {
                // Given
                let mut driver = RoleDriver::start(crate::app::core::test_support::test_core()).unwrap();
                let peer = crate::process::proc::test_support::closed_sender(&mut driver.io_context());
                let mut stream = 10;
                for write in [false, true] {
                    for descriptor in [if write { STDIN_FD } else { STDOUT_FD }, -2, 99] {
                        let payload = if write {
                            encode_file_message([stream, descriptor, 0], b"", true)
                        } else {
                            encode_file_message([stream, descriptor], b"", true)
                        };
                        let message = message(&payload);
                        // When
                        if write {
                            file_write_open(&mut driver.io_context(), &peer, &message, true, false, None);
                        } else {
                            file_read_open(&mut driver.io_context(), &peer, &message, true, false, None);
                        }
                        // Then
                        let io = driver.io_context();
                        let files = ClientFiles::new(io.core());
                        let key = files
                            .key_for_stream(FileScope::Role, FileStream(stream))
                            .unwrap();
                        assert!(
                            files
                                .with_client_file(key, |file| file
                                    .state
                                    .io
                                    .is_none())
                                .unwrap(),
                            "installed target {descriptor} for write={write}"
                        );
                        stream += 1;
                    }
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }

    mod requests {
        use super::super::*;
        use std::cell::Cell;
        use std::rc::Rc;

        /// Given attached, control and ordinary clients without peers, when standard streams start, then scope and errors stay distinct.
        #[test]
        fn client_flags_preserve_file_scope_and_standard_stream_errors() {
            // Given
            for flags in [ClientFlags::ATTACHED, ClientFlags::CONTROL, ClientFlags::empty()] {
                let core = crate::app::core::test_support::test_core();
                let key = crate::app::server_client::test_support::register_test_client_with_flags(
                    &core,
                    b"file-client",
                    flags,
                );
                let role_scoped = flags.contains(ClientFlags::ATTACHED);
                let scope = if role_scoped {
                    FileScope::Role
                } else {
                    FileScope::Client(key)
                };
                let expected = if flags.intersects(ClientFlags::ATTACHED | ClientFlags::CONTROL) {
                    rustix::io::Errno::BADF.raw_os_error()
                } else {
                    rustix::io::Errno::INVAL.raw_os_error()
                };
                let calls = Rc::new(Cell::new(0));
                for write in [false, true] {
                    let count = calls.clone();
                    let callback: ClientFileCallback = Some(Box::new(move |core, client, event| {
                        let ClientFileEvent::Done {
                            path,
                            result,
                        } = event
                        else {
                            panic!("unexpected file event")
                        };
                        assert_eq!(path, BStr::new(b"-"), "standard stream path changed");
                        assert_eq!(
                            result
                                .unwrap_err()
                                .raw_os_error(),
                            Some(expected),
                            "client flags {flags:?} changed the error"
                        );
                        assert_eq!(client.is_none(), role_scoped, "client flags {flags:?} changed ownership");
                        core.with_registry(|_| count.set(count.get() + 1));
                        0
                    }));

                    // When
                    if write {
                        ClientFiles::new(&core).write(Some(key), b"-\0tail", OFlags::TRUNC, b"bytes", callback);
                    } else {
                        assert_eq!(ClientFiles::new(&core).read(Some(key), b"-\0tail", callback), None);
                    }

                    // Then
                    let keys = ClientFiles::new(&core).keys(scope);
                    assert_eq!(keys.len(), 1, "flags {flags:?} changed file scope");
                    assert_eq!(
                        core.with_registry(|registry| registry.client_pins(key)),
                        Some(if role_scoped { 1 } else { 2 })
                    );
                    assert!(ClientFiles::new(&core).deliver_completion(keys[0]), "completion was not pending");
                    assert_eq!(
                        core.with_registry(|registry| registry.client_pins(key)),
                        Some(1),
                        "file retained its client after completion"
                    );
                }
                assert_eq!(calls.get(), 2, "flags {flags:?} did not complete both requests once");
            }
        }

        /// Given no client, when stdin or stdout is requested, then EBADF is delivered after admission.
        #[test]
        fn standard_streams_without_a_client_complete_with_bad_descriptor() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let calls = Rc::new(Cell::new(0));
            for write in [false, true] {
                let count = calls.clone();
                let callback: ClientFileCallback = Some(Box::new(move |core, client, event| {
                    let ClientFileEvent::Done {
                        path,
                        result,
                    } = event
                    else {
                        panic!("standard stream received a nonterminal event");
                    };
                    assert!(client.is_none(), "role-scoped file acquired a client");
                    assert_eq!(path, BStr::new(b"-"), "standard stream path changed");
                    assert_eq!(
                        result
                            .unwrap_err()
                            .raw_os_error(),
                        Some(rustix::io::Errno::BADF.raw_os_error()),
                        "standard stream error changed"
                    );
                    core.with_registry(|_| count.set(count.get() + 1));
                    0
                }));

                // When
                if write {
                    ClientFiles::new(&core).write(None, b"-", OFlags::TRUNC, b"raw\0\xff", callback);
                } else {
                    assert_eq!(ClientFiles::new(&core).read(None, b"-", callback), None);
                }

                // Then
                assert_eq!(calls.get(), usize::from(write), "completion ran synchronously");
                let keys = ClientFiles::new(&core).keys(FileScope::Role);
                assert_eq!(keys.len(), 1, "request was not admitted exactly once");
                assert!(ClientFiles::new(&core).deliver_completion(keys[0]), "completion was not pending");
            }
            assert_eq!(calls.get(), 2, "read/write completion was not delivered once");
        }

        /// Given shutdown, when a file is requested, then EINTR is synchronous and its raw path stops at NUL.
        #[test]
        fn shutdown_rejects_reads_and_writes_before_allocating_a_stream() {
            // Given
            let core = crate::app::core::test_support::test_core();
            core.begin_shutdown();
            let calls = Rc::new(Cell::new(0));
            for write in [false, true] {
                let count = calls.clone();
                let callback: ClientFileCallback = Some(Box::new(move |core, _, event| {
                    let ClientFileEvent::Done {
                        path,
                        result,
                    } = event
                    else {
                        panic!("shutdown received a nonterminal event");
                    };
                    assert_eq!(path, BStr::new(b"path-\xff"), "raw path changed");
                    assert_eq!(
                        result
                            .unwrap_err()
                            .kind(),
                        io::ErrorKind::Interrupted,
                        "shutdown error changed"
                    );
                    core.with_registry(|_| count.set(count.get() + 1));
                    0
                }));

                // When
                if write {
                    ClientFiles::new(&core).write(None, b"path-\xff\0tail", OFlags::TRUNC, b"bytes", callback);
                } else {
                    assert_eq!(ClientFiles::new(&core).read(None, b"path-\xff\0tail", callback), None);
                }

                // Then
                assert_eq!(calls.get(), usize::from(write) + 1, "shutdown completion was deferred");
                assert!(
                    ClientFiles::new(&core)
                        .keys(FileScope::Role)
                        .is_empty(),
                    "shutdown admitted a stream"
                );
            }
        }
    }

    mod peer_lookup {
        use super::super::*;

        /// Given a file without a process or peer, when sent, then absence reaches the caller as an error.
        #[test]
        fn missing_peer_rejected() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let key = core.with_registry_mut(|registry| {
                registry
                    .try_insert_client_file(
                        FileScope::Role,
                        3,
                        Box::new(ClientFile::new(None, None, FileStream(3), None)),
                    )
                    .unwrap_or_else(|_| panic!("test file registry is full"))
            });

            // When / Then
            assert_eq!(
                ClientFiles::new(&core).send(key, MessageType::MSG_READ, &[]),
                Err(client_files::FileSendFailed)
            );
        }
    }

    mod wire {
        use super::super::*;

        /// Given protocol failures, when sent, then the peer receives the original errno integer.
        #[test]
        fn protocol_failures_keep_their_errno_numbers() {
            // Given / When / Then
            for error in [
                rustix::io::Errno::INTR,
                rustix::io::Errno::BADF,
                rustix::io::Errno::TOOBIG,
                rustix::io::Errno::INVAL,
                rustix::io::Errno::IO,
            ] {
                let error = io::Error::from(error);
                let number = error
                    .raw_os_error()
                    .unwrap();
                let payload = FileStream(23).encode_result(Some(&error));
                assert_eq!(&payload[4..], &number.to_ne_bytes(), "wire error {error:?}");
                let (stream, result) = decode_file_result(&payload).unwrap();
                assert_eq!(stream, FileStream(23));
                assert_eq!(
                    result
                        .unwrap_err()
                        .raw_os_error(),
                    Some(number)
                );
            }
        }

        /// Given stream IDs at the signed integer boundaries, when results are encoded, then native bytes round-trip.
        #[test]
        fn result_frames_preserve_the_entire_stream_id() {
            // Given / When / Then
            for stream in [i32::MIN, -1, 0, 1, i32::MAX] {
                for number in [0i32, rustix::io::Errno::IO.raw_os_error()] {
                    let error = (number != 0).then(|| io::Error::from_raw_os_error(number));
                    let payload = FileStream(stream).encode_result(error.as_ref());
                    let mut expected = stream
                        .to_ne_bytes()
                        .to_vec();
                    expected.extend_from_slice(&number.to_ne_bytes());
                    assert_eq!(payload, expected);
                    let (decoded_stream, result) = decode_file_result(&payload).unwrap();
                    assert_eq!(decoded_stream, FileStream(stream));
                    assert_eq!(
                        result
                            .err()
                            .and_then(|error| error.raw_os_error()),
                        error.and_then(|error| error.raw_os_error())
                    );
                }
            }
        }

        /// Given truncated or extended result frames, when decoded, then only two complete native integers pass.
        #[test]
        fn result_frames_reject_both_truncation_and_trailing_bytes() {
            // Given
            let frame = FileStream(7).encode_result(None);
            // When / Then
            for length in 0..frame.len() {
                assert!(decode_file_result(&frame[..length]).is_none(), "accepted length {length}");
            }
            let mut extended = frame;
            extended.push(0xff);
            assert!(decode_file_result(&extended).is_none(), "accepted a trailing byte");
        }

        #[test]
        fn open_message_keeps_native_integer_layout_and_raw_path_bytes() {
            let payload = encode_file_message([7, -1, OFlags::APPEND.bits() as i32], b"path\xff", true);
            let mut expected = Vec::new();
            expected.extend_from_slice(&7i32.to_ne_bytes());
            expected.extend_from_slice(&(-1i32).to_ne_bytes());
            expected.extend_from_slice(
                &OFlags::APPEND
                    .bits()
                    .to_ne_bytes(),
            );
            expected.extend_from_slice(b"path\xff\0");
            assert_eq!(payload, expected);

            let ([stream, descriptor, flags], path) = decode_file_message(&payload).unwrap();
            assert_eq!((stream, descriptor, flags), (7, -1, OFlags::APPEND.bits() as i32));
            assert_eq!(path, b"path\xff\0");
        }

        #[test]
        fn result_message_keeps_zero_as_success_and_errno_as_failure() {
            let success = FileStream(9).encode_result(None);
            let (stream, result) = decode_file_result(&success).unwrap();
            assert_eq!(stream, FileStream(9));
            assert!(result.is_ok());

            let error = io::Error::from(rustix::io::Errno::IO);
            let failure = FileStream(9).encode_result(Some(&error));
            let (stream, result) = decode_file_result(&failure).unwrap();
            assert_eq!(stream, FileStream(9));
            assert_eq!(
                result
                    .unwrap_err()
                    .raw_os_error(),
                error.raw_os_error()
            );
            assert!(decode_file_result(&failure[..failure.len() - 1]).is_none());
        }
    }

    mod local {
        use super::super::*;

        /// Given a failing output device, when locally written, then the historical EIO fallback survives.
        #[test]
        fn failed_local_writes_report_input_output_error() {
            // Given / When
            let result = write_local_file(b"/dev/full", OFlags::empty(), b"payload");
            // Then
            assert_eq!(
                result
                    .unwrap_err()
                    .raw_os_error(),
                Some(rustix::io::Errno::IO.raw_os_error())
            );
        }

        #[test]
        fn write_then_append_round_trips_raw_bytes() {
            let path_buf = std::env::current_dir()
                .unwrap()
                .join(format!("_ref/tmp/file-local-{}", std::process::id()));
            let _ = std::fs::remove_file(&path_buf);
            let path = path_buf
                .as_os_str()
                .as_encoded_bytes();

            write_local_file(path, OFlags::TRUNC, b"first\0\xff").unwrap();
            write_local_file(path, OFlags::APPEND, b"-second").unwrap();
            assert_eq!(read_local_file(path).unwrap(), b"first\0\xff-second");

            std::fs::remove_file(path_buf).unwrap();
        }
    }

    mod ownership {
        use std::cell::Cell;
        use std::rc::Rc;

        use crate::app::core::CoreState;
        use crate::mux::model::{ClientKey, FileScope};
        use crate::runtime::slots::GenerationalKey;

        use super::super::*;

        /// Given two role streams, when one completes, then an earlier key snapshot remains independent.
        #[test]
        fn completion_does_not_mutate_an_existing_scope_snapshot() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let files = ClientFiles::new(&core);
            let first = files.create_with_peer(None, FileStream(3), None);
            let second = files.create_with_peer(None, FileStream(4), None);
            let snapshot = files.keys(FileScope::Role);
            assert_eq!(snapshot, vec![first, second], "stream snapshot changed order");

            // When
            assert!(files.fire_done(first, Ok(())), "first completion was rejected");
            assert!(files.deliver_completion(first), "first completion was not delivered");

            // Then
            assert_eq!(snapshot, vec![first, second], "completion mutated the snapshot");
            assert_eq!(files.keys(FileScope::Role), vec![second], "completed stream remains registered");
            assert!(files.fire_done(second, Ok(())), "second completion was rejected");
            assert!(files.deliver_completion(second), "second completion was not delivered");
        }

        /// Given raw buffered data, when a callback consumes a prefix and re-enters, then the remainder stays queryable.
        #[test]
        fn partial_reads_preserve_remaining_bytes_and_scoped_keys() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let calls = Rc::new(Cell::new(0));
            let count = Rc::clone(&calls);
            let key = ClientFiles::new(&core).create_with_peer(
                None,
                FileStream(3),
                Some(Box::new(move |core, client, event| {
                    let ClientFileEvent::Data {
                        bytes,
                    } = event
                    else {
                        return 0;
                    };
                    assert!(client.is_none(), "role stream acquired a client");
                    assert_eq!(bytes, b"raw\0\xff", "callback bytes changed");
                    core.with_registry(|_| count.set(count.get() + 1));
                    2
                })),
            );
            ClientFiles::new(&core).with_client_file(key, |file| file.append_bytes(b"raw\0\xff"));
            assert_eq!(ClientFiles::new(&core).pending_bytes(key), 5);
            assert_eq!(ClientFiles::new(&core).keys(FileScope::Role), vec![key]);
            assert!(!ClientFiles::new(&core).write_left(FileScope::Role), "buffer alone is not pollable output");

            // When
            ClientFiles::new(&core).fire_read(key);

            // Then
            assert_eq!(calls.get(), 1, "read callback did not run once");
            assert_eq!(ClientFiles::new(&core).pending_bytes(key), 3);
            assert!(
                ClientFiles::new(&core)
                    .with_client_file(key, |file| file
                        .state
                        .buffer
                        == b"w\0\xff")
                    .unwrap()
            );
            assert!(ClientFiles::new(&core).fire_done(key, Ok(())));
            assert!(ClientFiles::new(&core).deliver_completion(key));
            assert_eq!(ClientFiles::new(&core).pending_bytes(key), 0, "stale file retained bytes");
            assert!(
                ClientFiles::new(&core)
                    .keys(FileScope::Role)
                    .is_empty(),
                "completed file retained its scope entry"
            );
        }

        /// Given a failed completion, when its callback re-enters with data, then the failed stream ignores it.
        #[test]
        fn failed_completion_keeps_reentrant_data_rejected() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let calls = Rc::new(Cell::new(0));
            let count = calls.clone();
            let key = ClientFiles::new(&core).create_with_peer(
                None,
                FileStream(23),
                Some(Box::new(move |core, _, event| {
                    assert!(matches!(
                        event,
                        ClientFileEvent::Done {
                            result: Err(_),
                            ..
                        }
                    ));
                    // When
                    let message = PeerMessage::new(
                        crate::ipc::owned::PeerMessageHeader {
                            message_type: 0,
                            encoded_len: 0,
                            peer_id: 0,
                            process_id: 0,
                        },
                        &encode_file_message([23], b"late data", false),
                        None,
                    );
                    file_read_data(core, FileScope::Role, &message).unwrap();
                    // Then
                    let key = ClientFiles::new(core)
                        .key_for_stream(FileScope::Role, FileStream(23))
                        .unwrap();
                    assert_eq!(
                        ClientFiles::new(core).pending_bytes(key),
                        0,
                        "failed stream accepted callback data"
                    );
                    count.set(count.get() + 1);
                    0
                })),
            );
            ClientFiles::new(&core).fire_done(key, Err(io::Error::from(rustix::io::Errno::IO)));
            assert!(ClientFiles::new(&core).deliver_completion(key));
            assert_eq!(calls.get(), 1);
        }

        struct CallbackFixture {
            calls: Cell<usize>,
            error: Cell<Option<i32>>,
            current: Cell<Option<ClientFileKey>>,
            next: Cell<Option<ClientFileKey>>,
            cancel_reached_owner: Cell<bool>,
            same_reentry_accepted: Cell<bool>,
        }

        impl CallbackFixture {
            fn new() -> Self {
                Self {
                    calls: Cell::new(0),
                    error: Cell::new(None),
                    current: Cell::new(None),
                    next: Cell::new(None),
                    cancel_reached_owner: Cell::new(false),
                    same_reentry_accepted: Cell::new(false),
                }
            }
        }

        fn record_completion(core: &CoreState, event: ClientFileEvent<'_>, fixture: &CallbackFixture) -> usize {
            let ClientFileEvent::Done {
                result,
                ..
            } = event
            else {
                panic!("completion callback received a nonterminal event");
            };
            fixture
                .calls
                .set(
                    fixture
                        .calls
                        .get()
                        + 1,
                );
            fixture
                .error
                .set(
                    result
                        .err()
                        .and_then(|error| error.raw_os_error()),
                );
            let current = fixture
                .current
                .get()
                .unwrap();
            ClientFiles::new(core).cancel(current);
            fixture
                .cancel_reached_owner
                .set(core.with_registry(|registry| {
                    registry
                        .client_file(current)
                        .is_some_and(|file| {
                            file.state
                                .closed
                        })
                }));
            fixture
                .same_reentry_accepted
                .set(ClientFiles::new(core).request_completion(
                    current,
                    Err(io::Error::from(rustix::io::Errno::IO)),
                    FileTerminalCallback::Done,
                ));
            if let Some(next) = fixture
                .next
                .get()
            {
                ClientFiles::new(core).request_completion(
                    next,
                    Err(io::Error::from(rustix::io::Errno::IO)),
                    FileTerminalCallback::Done,
                );
            }
            0
        }

        fn create_file(core: &CoreState, stream: i32, fixture: Rc<CallbackFixture>) -> ClientFileKey {
            ClientFiles::new(core).create_with_peer(
                None,
                FileStream(stream),
                Some(Box::new(move |core, _, event| record_completion(core, event, &fixture))),
            )
        }

        #[test]
        fn read_callback_keeps_its_capture_across_chunks() {
            let owner = Box::new(CoreState::new());
            let calls = std::rc::Rc::new(Cell::new(0));
            let count = calls.clone();
            let key = ClientFiles::new(&owner).create_with_peer(
                None,
                FileStream(3),
                Some(Box::new(move |_, _, event| {
                    let ClientFileEvent::Data {
                        bytes,
                        ..
                    } = event
                    else {
                        return 0;
                    };
                    count.set(count.get() + 1);
                    bytes.len()
                })),
            );
            for _ in 0..2 {
                ClientFiles::new(&owner).fire_read(key);
            }
            assert_eq!(calls.get(), 2);
        }

        #[test]
        fn read_callback_can_reenter_and_cancel_before_done_releases_the_file() {
            let owner = Box::new(CoreState::new());
            let current = std::rc::Rc::new(Cell::new(None));
            let done = std::rc::Rc::new(Cell::new(false));
            let callback_key = current.clone();
            let callback_done = done.clone();
            let key = ClientFiles::new(&owner).create_with_peer(
                None,
                FileStream(3),
                Some(Box::new(move |core, _, event| {
                    let key = callback_key
                        .get()
                        .unwrap();
                    assert!(core.with_registry(|registry| {
                        registry
                            .client_file(key)
                            .is_some()
                    }));
                    match event {
                        ClientFileEvent::Data {
                            bytes,
                            ..
                        } => {
                            assert_eq!(bytes, b"abc");
                            ClientFiles::new(core).cancel(key);
                            ClientFiles::new(core).request_completion(key, Ok(()), FileTerminalCallback::Done);
                            1
                        }
                        ClientFileEvent::Done {
                            result,
                            ..
                        } => {
                            assert_eq!(result.unwrap(), b"bc");
                            assert!(
                                ClientFiles::new(core)
                                    .with_client_file(key, |file| file
                                        .state
                                        .closed)
                                    .unwrap()
                            );
                            callback_done.set(true);
                            0
                        }
                        ClientFileEvent::WriteProgress => panic!("read callback received write progress"),
                    }
                })),
            );
            current.set(Some(key));
            ClientFiles::new(&owner).with_client_file(key, |file| file.append_bytes(b"abc"));
            ClientFiles::new(&owner).fire_read(key);
            assert!(ClientFiles::new(&owner).deliver_completion(key));
            assert!(done.get());
            assert!(
                ClientFiles::new(&owner)
                    .with_client_file(key, |_| ())
                    .is_none()
            );
        }

        #[test]
        fn a_removed_files_callback_capture_drops_without_a_registry_borrow() {
            struct Capture {
                core: std::sync::Weak<CoreState>,
                dropped: Rc<Cell<bool>>,
            }
            impl Drop for Capture {
                fn drop(&mut self) {
                    let core = self
                        .core
                        .upgrade()
                        .expect("test owner disappeared before its callback");
                    core.with_registry(|_| {
                        self.dropped
                            .set(true)
                    });
                }
            }

            let owner = crate::app::core::test_support::test_core();
            let current = Rc::new(Cell::new(None));
            let callback_key = current.clone();
            let dropped = Rc::new(Cell::new(false));
            let capture = Capture {
                core: owner.cleanup_token(),
                dropped: dropped.clone(),
            };
            let key = ClientFiles::new(&owner).create_with_peer(
                None,
                FileStream(3),
                Some(Box::new(move |core, _, _| {
                    let _ = &capture;
                    let file = core.with_registry_mut(|registry| {
                        registry.remove_client_file(
                            callback_key
                                .get()
                                .unwrap(),
                        )
                    });
                    drop(file);
                    0
                })),
            );
            current.set(Some(key));
            ClientFiles::new(&owner).fire_read(key);
            assert!(dropped.get());
        }

        #[test]
        fn repeated_terminal_request_preserves_first_error_and_releases_once() {
            let owner = Box::new(CoreState::new());
            let fixture = Rc::new(CallbackFixture::new());
            let key = create_file(&owner, 3, fixture.clone());
            fixture
                .current
                .set(Some(key));

            assert!(ClientFiles::new(&owner).fire_done(key, Err(io::Error::from(rustix::io::Errno::NOMEM))));
            assert!(!ClientFiles::new(&owner).fire_done(key, Ok(())));
            let mut remaining = owner.file_done_turn_cutoff(64);
            assert_eq!(remaining, 1);
            let queued = owner
                .pop_file_done(&mut remaining)
                .unwrap();
            assert!(ClientFiles::new(&owner).deliver_completion(queued));

            assert_eq!(
                fixture
                    .calls
                    .get(),
                1
            );
            assert_eq!(
                fixture
                    .error
                    .get(),
                Some(rustix::io::Errno::NOMEM.raw_os_error())
            );
            assert!(
                fixture
                    .cancel_reached_owner
                    .get()
            );
            assert!(
                !fixture
                    .same_reentry_accepted
                    .get()
            );
            assert!({
                owner.with_registry(|registry| {
                    registry
                        .client_file(key)
                        .is_none()
                })
            });
            assert!(!ClientFiles::new(&owner).deliver_completion(key));
        }

        #[test]
        fn callback_reentry_inherits_core_and_waits_for_the_next_cutoff() {
            let owner = Box::new(CoreState::new());
            let first_fixture = Rc::new(CallbackFixture::new());
            let second_fixture = Rc::new(CallbackFixture::new());
            let first = create_file(&owner, 3, first_fixture.clone());
            let second = create_file(&owner, 4, second_fixture.clone());
            first_fixture
                .current
                .set(Some(first));
            first_fixture
                .next
                .set(Some(second));
            second_fixture
                .current
                .set(Some(second));
            ClientFiles::new(&owner).fire_done(first, Ok(()));

            let mut cutoff = owner.file_done_turn_cutoff(1);
            let queued = owner
                .pop_file_done(&mut cutoff)
                .unwrap();
            assert!(ClientFiles::new(&owner).deliver_completion(queued));
            assert_eq!(owner.pop_file_done(&mut cutoff), None);
            assert_eq!(
                first_fixture
                    .calls
                    .get(),
                1
            );
            assert_eq!(
                second_fixture
                    .calls
                    .get(),
                0
            );

            let mut next_cutoff = owner.file_done_turn_cutoff(64);
            let queued = owner
                .pop_file_done(&mut next_cutoff)
                .unwrap();
            assert!(ClientFiles::new(&owner).deliver_completion(queued));
            assert_eq!(
                second_fixture
                    .calls
                    .get(),
                1
            );
            assert_eq!(
                second_fixture
                    .error
                    .get(),
                Some(rustix::io::Errno::IO.raw_os_error())
            );
        }

        #[test]
        fn scoped_indexes_allow_equal_streams_without_cross_core_ownership() {
            let first_owner = Box::new(CoreState::new());
            let second_owner = Box::new(CoreState::new());
            let first_fixture = Rc::new(CallbackFixture::new());
            let second_fixture = Rc::new(CallbackFixture::new());
            let first = create_file(&first_owner, 3, first_fixture.clone());
            let second = create_file(&second_owner, 3, second_fixture.clone());

            assert_eq!(
                ClientFiles::new(&first_owner).key_for_stream(FileScope::Role, FileStream(3)),
                Some(first)
            );
            assert_eq!(
                ClientFiles::new(&second_owner).key_for_stream(FileScope::Role, FileStream(3)),
                Some(second)
            );
            ClientFiles::new(&first_owner).with_client_file(first, |file| file.path = BString::from("first"));
            assert!(
                ClientFiles::new(&second_owner)
                    .with_client_file(second, |file| file
                        .path
                        .is_empty())
                    .unwrap()
            );

            let client_scope = FileScope::Client(ClientKey::from_parts(1, 1).unwrap());
            let client_file = Box::new(ClientFile::new(None, None, FileStream(3), None));
            let client_key = {
                first_owner.with_registry_mut(|registry| {
                    registry
                        .try_insert_client_file(client_scope, 3, client_file)
                        .unwrap_or_else(|_| panic!("client-scoped insertion failed"))
                })
            };
            assert_eq!(
                ClientFiles::new(&first_owner).key_for_stream(client_scope, FileStream(3)),
                Some(client_key)
            );
            assert_eq!(
                ClientFiles::new(&first_owner).key_for_stream(FileScope::Role, FileStream(3)),
                Some(first)
            );
        }

        #[test]
        fn client_scoped_pending_push_is_retried_by_global_dispatch() {
            let owner = Box::new(CoreState::new());
            let scope = FileScope::Client(ClientKey::from_parts(1, 1).unwrap());
            let file = Box::new(ClientFile::new(None, None, FileStream(1), None));
            let key = {
                owner.with_registry_mut(|registry| {
                    registry
                        .try_insert_client_file(scope, 1, file)
                        .unwrap_or_else(|_| panic!("client-scoped insertion failed"))
                })
            };
            ClientFiles::new(&owner).with_client_file(key, |file| file.append_bytes(b"blocked"));
            ClientFiles::new(&owner).push(key);
            ClientFiles::new(&owner).with_client_file(key, |file| {
                assert!(
                    file.state
                        .push_pending
                );
                assert_eq!(
                    file.state
                        .buffer
                        .len(),
                    7
                );
                // A dispatched retry clears the marker when no bytes remain.
                file_drain(
                    &mut file
                        .state
                        .buffer,
                    7,
                );
            });
            ClientFiles::new(&owner).retry_pending_pushes();
            assert!(
                ClientFiles::new(&owner)
                    .with_client_file(key, |file| !file
                        .state
                        .push_pending)
                    .unwrap()
            );
        }

        /// A pollable write hands its chunks to a task over a bounded channel, so what
        /// stays in the file's own backlog is exactly what the channel could not take
        /// yet -- and it is the file's to report. Nothing reported it before.
        ///
        /// `unwritten` is deliberately larger than the backlog here, because that is
        /// what it looks like in practice: it also spans the chunks the channel and
        /// the task are holding, each of which already answers for itself. Adding it
        /// on top would report those chunks a second time.
        #[cfg(soma_internal_resource_probe)]
        #[test]
        fn a_pollable_write_backlog_is_reported_once_and_unwritten_adds_nothing() {
            let runtime =
                crate::runtime::build_current_thread().expect("failed to build the file census runtime");
            let local = tokio::task::LocalSet::new();
            runtime.block_on(local.run_until(async {
                let mut state = crate::app::driver::test_support::io_state();
                let scope = FileScope::Role;
                let file = Box::new(ClientFile::new(None, None, FileStream(9), None));
                let key = {
                    state
                        .context()
                        .core()
                        .with_registry_mut(|registry| {
                            registry
                                .try_insert_client_file(scope, 9, file)
                                .unwrap_or_else(|_| panic!("role-scoped insertion failed"))
                        })
                };
                let start = crate::runtime::census::collect(&mut state.context()).payload_bytes;

                let (endpoint, _peer) =
                    std::os::unix::net::UnixStream::pair().expect("failed to create a socket pair");
                endpoint
                    .set_nonblocking(true)
                    .expect("failed to make the file census endpoint nonblocking");
                let mut io = state.context();
                let resource = io
                    .resources_mut()
                    .try_register(UnregisteredResource::fd(OwnedFd::from(endpoint)), ModelLink::File(9))
                    .expect("failed to register the file census endpoint");
                let source = io
                    .resources()
                    .source(resource)
                    .expect("the registered endpoint lost its epoch");
                let (output, _output_receiver) = file_output_channel();
                let (cancel, _cancel_receiver) = watch::channel(false);
                let mut backlog = VecDeque::new();
                backlog.push_back(vec![b'w'; 48]);
                backlog.push_back(vec![b'w'; 16]);
                ClientFiles::new(io.core()).with_client_file(key, |file| {
                    file.state
                        .io = Some(ClientFileIo::PollableWrite {
                        resource,
                        source,
                        output: Some(output),
                        _cancel_guard: cancel,
                        backlog,
                        close_requested: false,
                        // Two more chunks are already with the channel and the task.
                        unwritten: 64 + 100,
                    })
                });

                let reported = crate::runtime::census::collect(&mut state.context());
                assert_eq!(
                    reported.payload_bytes - start,
                    64,
                    "only the chunks the file still holds are its own to report"
                );
            }));
        }

        #[test]
        fn canceled_or_live_operations_keep_the_upstream_dead_client_predicate() {
            assert!(file_callback_allowed(false, None));
            assert!(file_callback_allowed(false, Some(crate::app::server_client::ClientFlags::empty()),));
            assert!(!file_callback_allowed(false, Some(crate::app::server_client::ClientFlags::DEAD),));
            assert!(file_callback_allowed(true, Some(crate::app::server_client::ClientFlags::DEAD),));
        }

        #[test]
        fn shutdown_delivers_pending_completion_once_and_empties_owner_registry() {
            let owner = Box::new(CoreState::new());
            let fixture = Rc::new(CallbackFixture::new());
            let key = create_file(&owner, 3, fixture.clone());
            fixture
                .current
                .set(Some(key));

            ClientFiles::new(&owner).shutdown_without_io(key);
            let mut remaining = owner.file_done_turn_cutoff(64);
            assert_eq!(owner.pop_file_done(&mut remaining), Some(key));
            assert!(ClientFiles::new(&owner).deliver_completion(key));

            assert_eq!(
                fixture
                    .calls
                    .get(),
                1
            );
            assert_eq!(
                fixture
                    .error
                    .get(),
                Some(rustix::io::Errno::INTR.raw_os_error())
            );
            assert_eq!(
                {
                    owner.with_registry(|registry| {
                        registry
                            .client_file_keys_all()
                            .count()
                    })
                },
                0
            );
            assert!(!ClientFiles::new(&owner).deliver_completion(key));
        }
    }
}
