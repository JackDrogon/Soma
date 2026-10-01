pub use crate::app::server_client::Client;
use crate::app::server_client::{ClientFlags, server_client_get_cwd, server_client_unref};
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::ptr;

use bstr::{BStr, BString};
use nix::errno::Errno;
use nix::fcntl::{OFlag, open};
use nix::sys::stat::Mode;
use nix::unistd::{dup, read as fd_read, write as fd_write};
use tokio::sync::watch;

use crate::app::core::CoreState;
use crate::app::driver::IoContext;
use crate::app::file_driver::{
    FileDriverEvent, FileOutputSender, FileTaskMode, FileTransport, file_output_channel,
};
use crate::app::log::LogBytes;
use crate::mux::model::{ClientFileKey, ClientKey, FileScope};
use crate::platform::bytes::c_string_bytes;
use crate::runtime::fd::{FdClass, classify};
use crate::runtime::flow::{ResourceEpoch, ResourceFlowProducer};
use crate::runtime::identity::ResourceId;
use crate::runtime::io::{IoTaskKind, ModelLink, QuiesceIntent, TaskMetadata, UnregisteredResource};

use crate::ipc::owned::PeerMessage;
use crate::process::proc::{MessageType, Peer, PeerId, Process};

use crate::app::tmux::find_home_for_core;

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

#[derive(Clone, Copy)]
enum FilePeerOwner {
    Client,
    Server,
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

fn decode_file_result(payload: &[u8]) -> Option<(FileStream, Option<Errno>)> {
    let [stream, error] = decode_exact_file_message(payload)?;
    Some((FileStream::from(stream), (error != 0).then(|| Errno::from_raw(error))))
}

fn encode_file_result(stream: FileStream, error: Option<Errno>) -> Vec<u8> {
    let error = error.map_or(0, |error| error as i32);
    encode_file_message([stream.0, error], &[], false)
}
/// One client/server file stream tracked by the role registry.
pub struct ClientFile {
    client: Option<ClientKey>,
    peer_owner: Option<FilePeerOwner>,
    peer: Option<PeerId>,
    stream: FileStream,
    path: BString,
    state: ClientFileState,
}

struct ClientFileState {
    buffer: Vec<u8>,
    io: Option<ClientFileIo>,
    callback: ClientFileCallback,
    completion: FileCompletionState,
    error: Option<Errno>,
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
    Queued(FileTerminal),
    Delivered(FileTerminal),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct FileTerminal {
    error: Option<Errno>,
    callback: FileTerminalCallback,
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
        cancel: watch::Sender<bool>,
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
    fn flush_pollable_write(&mut self) -> Option<Errno> {
        let ClientFileIo::PollableWrite {
            output,
            backlog,
            close_requested,
            ..
        } = self
        else {
            return None;
        };
        let sender = output.as_ref()?;
        let mut error = None;
        while let Some(chunk) = backlog.pop_front() {
            match sender.try_send(chunk) {
                Ok(()) => {}
                Err(tokio::sync::mpsc::error::TrySendError::Full(chunk)) => {
                    backlog.push_front(chunk);
                    return None;
                }
                Err(tokio::sync::mpsc::error::TrySendError::Closed(_)) => {
                    error = Some(Errno::EIO);
                    backlog.clear();
                    break;
                }
            }
        }
        if *close_requested {
            output.take();
        }
        error
    }

    fn write_immediate(&mut self, io: &mut IoContext<'_>) -> (Option<Errno>, bool) {
        let Self::ImmediateWrite {
            resource,
            pending,
            close_requested,
        } = self
        else {
            return (None, false);
        };
        let Some((bytes, cursor)) = pending.front_mut() else {
            return (None, *close_requested);
        };
        let error = match io
            .resources()
            .descriptor(*resource)
        {
            Err(_) => Some(Errno::EIO),
            Ok(descriptor) => match fd_write(descriptor, &bytes[*cursor..]) {
                Ok(0) => Some(Errno::EIO),
                Ok(written) => {
                    *cursor += written;
                    if *cursor == bytes.len() {
                        pending.pop_front();
                    }
                    None
                }
                Err(error) => Some(error),
            },
        };
        if error.is_some() {
            pending.clear();
        }
        (error, *close_requested && pending.is_empty())
    }
}

fn file_flush_pollable_write(core: &CoreState, key: ClientFileKey) {
    let Some(error) = ClientFiles::new(core).with_client_file_io(key, ClientFileIo::flush_pollable_write) else {
        return;
    };
    if let Some(error) = error {
        ClientFiles::new(core).with_client_file(key, |file| file.record_error(error));
    }
}

impl ClientFile {
    fn new(
        client: Option<ClientKey>,
        peer_owner: Option<FilePeerOwner>,
        peer: Option<PeerId>,
        stream: FileStream,
        callback: ClientFileCallback,
    ) -> Self {
        Self {
            client,
            peer_owner,
            peer,
            stream,
            path: BString::default(),
            state: ClientFileState::new(callback),
        }
    }

    fn record_error(&mut self, error: Errno) {
        if self
            .state
            .error
            .is_none()
        {
            self.state
                .error = Some(error);
        }
    }

    fn append_or_fatal(&mut self, bytes: &[u8]) {
        if file_append(
            &mut self
                .state
                .buffer,
            bytes,
        )
        .is_err()
        {
            crate::fatalx!("out of memory");
        }
    }
}

/// One observable step in a client file operation.
pub enum ClientFileEvent<'a> {
    Data {
        bytes: &'a [u8],
    },
    Done {
        path: &'a BStr,
        result: Result<&'a [u8], Errno>,
    },
    WriteProgress,
}

/// File callbacks may receive several data or write-progress events before completion.
pub type ClientFileCallback =
    Option<Box<dyn for<'a> FnMut(&CoreState, *mut Client, ClientFileEvent<'a>) -> usize>>;

use crate::ipc::codec::{MAX_IMSGSIZE, WIRE_HEADER_LEN};

#[path = "client_files.rs"]
mod client_files;
pub(crate) use client_files::ClientFiles;

fn file_send(core: &CoreState, key: ClientFileKey, message_type: MessageType, payload: &[u8]) -> Result<(), ()> {
    ClientFiles::new(core).with_peer(key, |peer| {
        let Some(peer) = peer else {
            return Err(());
        };
        peer.send(message_type, payload, None)
            .map_err(|_| ())
    })
}

fn file_client_pointer(core: &CoreState, client: Option<ClientKey>) -> *mut Client {
    let Some(key) = client else {
        return ptr::null_mut();
    };
    // Only the legacy callback/unref boundary needs a pointer. Field access uses keys.
    core.with_registry_mut(|registry| {
        registry
            .client_mut(key)
            .map_or(ptr::null_mut(), ptr::from_mut)
    })
}

fn file_client_flags(core: &CoreState, client: Option<ClientKey>) -> Option<ClientFlags> {
    core.with_registry(|registry| {
        Some(
            registry
                .client(client?)?
                .flags,
        )
    })
}

fn file_key(core: &CoreState, scope: FileScope, stream: FileStream) -> Option<ClientFileKey> {
    core.with_registry(|registry| registry.client_file_key(scope, stream.0))
}

pub(crate) fn file_keys(core: &CoreState, scope: FileScope) -> Vec<ClientFileKey> {
    core.with_registry(|registry| {
        registry
            .client_file_keys(scope)
            .collect()
    })
}

fn file_get_path(core: &CoreState, client: Option<ClientKey>, file: &[u8]) -> BString {
    let file = c_string_bytes(file);
    let path = if file.starts_with(b"~/") {
        let home = find_home_for_core(core).unwrap_or_default();
        let mut path = home
            .as_slice()
            .to_vec();
        path.extend_from_slice(&file[1..]);
        BString::from(path)
    } else {
        BString::from(file)
    };
    if path.starts_with(b"/") {
        return path;
    }
    let cwd = server_client_get_cwd(core, client, None);
    let mut full_path = cwd
        .as_slice()
        .to_vec();
    full_path.push(b'/');
    full_path.extend_from_slice(&path);
    BString::from(full_path)
}
fn file_create_with_peer(
    core: &CoreState,
    peer_owner: Option<FilePeerOwner>,
    peer: Option<PeerId>,
    stream: FileStream,
    callback: ClientFileCallback,
) -> ClientFileKey {
    assert!(!core.is_shutting_down(), "client file admitted during shutdown");
    let file = Box::new(ClientFile::new(None, peer_owner, peer, stream, callback));
    core.with_registry_mut(|registry| registry.try_insert_client_file(FileScope::Role, stream.0, file))
        .unwrap_or_else(|file| {
            drop(file);
            crate::fatalx!("failed to register client file")
        })
}

fn file_create_with_client(
    core: &CoreState,
    client: Option<ClientKey>,
    stream: FileStream,
    callback: ClientFileCallback,
) -> ClientFileKey {
    assert!(!core.is_shutting_down(), "client file admitted during shutdown");
    let (client, peer) = core.with_registry(|registry| {
        let Some(key) = client else { return (None, None) };
        let client = registry
            .client(key)
            .expect("file client disappeared");
        if client
            .flags
            .contains(ClientFlags::ATTACHED)
        {
            return (None, None);
        }
        (Some(key), client.peer_id())
    });
    let scope = client.map_or(FileScope::Role, FileScope::Client);
    let peer_owner = core
        .server_state()
        .has_process()
        .then_some(FilePeerOwner::Server);
    let file = Box::new(ClientFile::new(client, peer_owner, peer, stream, callback));
    let key = core
        .with_registry_mut(|registry| registry.try_insert_client_file(scope, stream.0, file))
        .unwrap_or_else(|file| {
            drop(file);
            crate::fatalx!("failed to register client file")
        });
    if let Some(client) = client {
        core.with_registry_mut(|registry| registry.pin_client(client))
            .unwrap_or_else(|_| crate::fatalx!("failed to pin client"));
    }
    key
}

fn file_append(buffer: &mut Vec<u8>, bytes: &[u8]) -> Result<(), Errno> {
    let required = if bytes.is_empty() && buffer.capacity() == 0 {
        1
    } else {
        bytes.len()
    };
    buffer
        .try_reserve(required)
        .map_err(|_| Errno::ENOMEM)?;
    buffer.extend_from_slice(bytes);
    Ok(())
}

fn file_drain(buffer: &mut Vec<u8>, length: usize) {
    if length >= buffer.len() {
        *buffer = Vec::new();
    } else if length != 0 {
        buffer.drain(..length);
    }
}

fn file_request_completion(
    core: &CoreState,
    key: ClientFileKey,
    result: Result<(), Errno>,
    callback: FileTerminalCallback,
) -> bool {
    let Some(current_error) = core.with_registry(|registry| {
        let file = registry.client_file(key)?;
        matches!(
            file.state
                .completion,
            FileCompletionState::Open
        )
        .then_some(
            file.state
                .error,
        )
    }) else {
        return false;
    };
    if core
        .try_enqueue_file_done(key)
        .is_err()
    {
        crate::fatalx!("failed to queue client file completion");
    }
    let terminal = FileTerminal {
        error: current_error.or_else(|| result.err()),
        callback,
    };
    core.with_registry_mut(|registry| {
        let file = registry
            .client_file_mut(key)
            .expect("queued client file disappeared");
        debug_assert!(matches!(
            file.state
                .completion,
            FileCompletionState::Open
        ));
        file.state
            .error = terminal.error;
        file.state
            .completion = FileCompletionState::Queued(terminal);
    });
    true
}

pub fn file_fire_done(core: &CoreState, key: ClientFileKey, result: Result<(), Errno>) -> bool {
    file_request_completion(core, key, result, FileTerminalCallback::Done)
}

fn file_callback_allowed(closed: bool, client_flags: Option<crate::app::server_client::ClientFlags>) -> bool {
    closed
        || client_flags.is_none()
        || client_flags.is_some_and(|flags| !flags.intersects(crate::app::server_client::ClientFlags::DEAD))
}

fn file_deliver_completion(core: &CoreState, key: ClientFileKey) -> bool {
    let Some((terminal, client_key, closed, callback, path, bytes)) = ClientFiles::new(core)
        .with_client_file(key, |file| {
            let terminal = match file
                .state
                .completion
            {
                FileCompletionState::Queued(terminal) => terminal,
                FileCompletionState::Open | FileCompletionState::Delivered(_) => return None,
            };
            file.state
                .completion = FileCompletionState::Delivered(terminal);
            Some((
                terminal,
                file.client,
                file.state
                    .closed,
                file.state
                    .callback
                    .take(),
                file.path
                    .clone(),
                std::mem::take(
                    &mut file
                        .state
                        .buffer,
                ),
            ))
        })
        .flatten()
    else {
        return false;
    };
    let client_flags = file_client_flags(core, client_key);
    let client = file_client_pointer(core, client_key);
    if let Some(mut callback) = callback {
        match terminal.callback {
            FileTerminalCallback::Done if file_callback_allowed(closed, client_flags) => {
                let result = match terminal.error {
                    Some(error) => Err(error),
                    None => Ok(bytes.as_slice()),
                };
                let _ = callback(
                    core,
                    client,
                    ClientFileEvent::Done {
                        path: path.as_ref(),
                        result,
                    },
                );
            }
            FileTerminalCallback::Check => {
                let _ = callback(core, ptr::null_mut(), ClientFileEvent::WriteProgress);
            }
            FileTerminalCallback::Done | FileTerminalCallback::Silent => {}
        }
    }
    let file = core
        .with_registry_mut(|registry| registry.remove_client_file(key))
        .expect("delivered client file disappeared");
    if let Some(client_key) = client_key {
        server_client_unref(core, client_key);
    }
    drop(file);
    true
}

fn file_fire_read(core: &CoreState, key: ClientFileKey) {
    let Some((mut callback, client, mut bytes)) = ClientFiles::new(core)
        .with_client_file(key, |file| {
            let callback = file
                .state
                .callback
                .take()?;
            Some((
                callback,
                file.client,
                std::mem::take(
                    &mut file
                        .state
                        .buffer,
                ),
            ))
        })
        .flatten()
    else {
        return;
    };
    let consumed = callback(
        core,
        file_client_pointer(core, client),
        ClientFileEvent::Data {
            bytes: &bytes,
        },
    );
    file_drain(&mut bytes, consumed);
    ClientFiles::new(core).with_client_file(key, |file| {
        file.state
            .buffer = bytes;
        file.state
            .callback = Some(callback);
    });
}

pub(crate) fn file_pending_bytes(core: &CoreState, key: ClientFileKey) -> usize {
    core.with_registry(|registry| {
        registry
            .client_file(key)
            .map_or(0, |file| {
                file.state
                    .buffer
                    .len()
            })
    })
}
fn io_errno(error: &std::io::Error) -> Errno {
    match error.raw_os_error() {
        Some(raw) => Errno::from_raw(raw),
        None => Errno::EIO,
    }
}

fn write_local_file(path: &[u8], flags: OFlag, bytes: &[u8]) -> Result<(), Errno> {
    let descriptor = open(path, flags | OFlag::O_WRONLY | OFlag::O_CREAT, Mode::from_bits_retain(0o666))?;
    let mut file = std::fs::File::from(descriptor);
    file.write_all(bytes)
        .map_err(|_| Errno::EIO)
}

fn read_local_file(path: &[u8]) -> Result<Vec<u8>, Errno> {
    let descriptor = open(path, OFlag::O_RDONLY, Mode::empty())?;
    let mut file = std::fs::File::from(descriptor);
    let mut bytes = Vec::new();
    let mut chunk = [0; 8192];
    loop {
        let length = file
            .read(&mut chunk)
            .map_err(|error| io_errno(&error))?;
        file_append(&mut bytes, &chunk[..length])?;
        if length != chunk.len() {
            return Ok(bytes);
        }
    }
}

pub fn file_cancel(core: &CoreState, key: ClientFileKey) {
    ClientFiles::new(core).cancel_client_file(key);
}

fn file_push(core: &CoreState, key: ClientFileKey) {
    let Some((stream, client, mut bytes)) = ClientFiles::new(core).with_client_file(key, |file| {
        (
            file.stream,
            file.client,
            std::mem::take(
                &mut file
                    .state
                    .buffer,
            ),
        )
    }) else {
        return;
    };
    let chunk_limit = MAX_FILE_PAYLOAD - STREAM_MESSAGE_SIZE;
    let sent = ClientFiles::new(core).with_peer(key, |peer| {
        let Some(peer) = peer else {
            return 0;
        };
        let mut sent = 0;
        while sent < bytes.len() {
            let end = (sent + chunk_limit).min(bytes.len());
            let message = encode_file_message([stream.0], &bytes[sent..end], false);
            if peer
                .send(MessageType::MSG_WRITE, &message, None)
                .is_err()
            {
                break;
            }
            let length = end - sent;
            sent = end;
            crate::log_debug!("file {stream} sent {length}, left {}", bytes.len() - sent);
        }
        sent
    });
    file_drain(&mut bytes, sent);
    let pending = !bytes.is_empty();
    ClientFiles::new(core).with_client_file(key, |file| {
        file.state
            .buffer = bytes;
        if pending {
            file.state
                .push_pending = true;
        }
    });
    if !pending && stream.0 > STDERR_FD {
        let message = encode_file_message([stream.0], &[], false);
        let _ = file_send(core, key, MessageType::MSG_WRITE_CLOSE, &message);
        if !file_client_flags(core, client).is_some_and(|flags| flags.intersects(ClientFlags::WRITE_ACK)) {
            file_request_completion(core, key, Ok(()), FileTerminalCallback::Done);
        }
    }
}

fn file_retry_pending_pushes(core: &CoreState) {
    let keys = core.with_registry(|registry| {
        registry
            .client_file_keys_all()
            .collect::<Vec<_>>()
    });
    for key in keys {
        let Some(client) = ClientFiles::new(core)
            .with_client_file(key, |file| {
                if !file
                    .state
                    .push_pending
                {
                    return None;
                }
                file.state
                    .push_pending = false;
                Some(file.client)
            })
            .flatten()
        else {
            continue;
        };
        if file_client_flags(core, client).is_none_or(|flags| !flags.intersects(ClientFlags::DEAD)) {
            file_push(core, key);
        }
    }
}

pub fn file_write_left(core: &CoreState, scope: FileScope) -> bool {
    core.with_registry(|registry| {
        registry
            .client_file_keys(scope)
            .any(|key| {
                registry.client_file(key).is_some_and(|file| matches!(
                &file.state.io, Some(ClientFileIo::PollableWrite { unwritten, .. }) if *unwritten != 0
            ))
            })
    })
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

fn file_shutdown_owner_without_io(core: &CoreState, key: ClientFileKey) {
    if ClientFiles::new(core)
        .with_client_file(key, |file| {
            file.state
                .closed = true;
            file.state
                .shutdown_requested = true;
        })
        .is_none()
    {
        return;
    }
    file_request_completion(core, key, Err(Errno::EINTR), FileTerminalCallback::Done);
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
                file_shutdown_owner_without_io(core, key);
            }
            Some(ClientFileIo::ImmediateRead {
                ..
            }) => {
                ClientFiles::new(core).with_client_file(key, |file| {
                    file.state
                        .io = native.take()
                });
                file_close_resource(io, key);
                file_request_completion(core, key, Err(Errno::EINTR), FileTerminalCallback::Done);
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
                if let Some(error) = error {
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
    let Some((stream, error)) = ClientFiles::new(core).with_client_file(key, |file| {
        (
            file.stream,
            file.state
                .error,
        )
    }) else {
        return;
    };
    file_close_resource(io, key);
    let message = encode_file_result(stream, error);
    let _ = file_send(core, key, MessageType::MSG_WRITE_DONE, &message);
    let result = error.map_or(Ok(()), Err);
    file_request_completion(core, key, result, FileTerminalCallback::Check);
}

fn file_immediate_write_turn(io: &mut IoContext<'_>, key: ClientFileKey) -> bool {
    let core = io.core();
    let Some((error, finished)) =
        ClientFiles::new(core).with_client_file_io(key, |native| native.write_immediate(io))
    else {
        return false;
    };
    if let Some(error) = error {
        ClientFiles::new(core).with_client_file(key, |file| file.record_error(error));
    }
    finished
}

fn file_immediate_read_turn(io: &mut IoContext<'_>, key: ClientFileKey, peer: Option<&mut Peer>) -> bool {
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
        ClientFiles::new(core).with_client_file(key, |file| file.record_error(Errno::EIO));
        return true;
    };
    let mut bytes = vec![0; 16 * 1024];
    match fd_read(descriptor, &mut bytes) {
        Ok(0) => true,
        Ok(length) => {
            if let Some(peer) = peer {
                stream.send_read(Some(peer), &bytes[..length]);
            } else {
                ClientFiles::new(core).with_peer(key, |peer| stream.send_read(peer, &bytes[..length]));
            }
            false
        }
        Err(error) => {
            ClientFiles::new(core).with_client_file(key, |file| file.record_error(error));
            true
        }
    }
}

fn file_read_finished(io: &mut IoContext<'_>, key: ClientFileKey) {
    let core = io.core();
    let Some((stream, error)) = ClientFiles::new(core).with_client_file(key, |file| {
        (
            file.stream,
            file.state
                .error,
        )
    }) else {
        return;
    };
    let done = encode_file_result(stream, error);
    let _ = file_send(core, key, MessageType::MSG_READ_DONE, &done);
    file_close_resource(io, key);
    let result = error.map_or(Ok(()), Err);
    file_request_completion(core, key, result, FileTerminalCallback::Silent);
}

fn file_install_io(
    io: &mut IoContext<'_>,
    key: ClientFileKey,
    descriptor: OwnedFd,
    direction: FileDirection,
) -> Result<(), Errno> {
    let core = io.core();
    let stream = ClientFiles::new(core)
        .with_client_file(key, |file| file.stream)
        .expect("created client file disappeared");
    let class = classify(descriptor.as_fd()).map_err(|error| io_errno(&error))?;
    let resource = io
        .resources_mut()
        .try_register(UnregisteredResource::fd(descriptor), ModelLink::File(stream.0))
        .map_err(|error| {
            drop(error.into_resource());
            Errno::EIO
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
        .map_err(|_| Errno::EIO)?;
    let lease = io
        .resources()
        .try_lease_pollable(resource)
        .map_err(|_| Errno::EIO)?;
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
        .map_err(|_| Errno::EIO)?;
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
            cancel,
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

fn duplicate_standard_stream(descriptor: i32) -> Result<OwnedFd, Errno> {
    match descriptor {
        STDIN_FD => dup(std::io::stdin()),
        STDOUT_FD => dup(std::io::stdout()),
        STDERR_FD => dup(std::io::stderr()),
        _ => Err(Errno::EBADF),
    }
}

fn close_received_stream(descriptor: i32) {
    // The role transfers its inherited standard stream to this close after duplicating it.
    let _ = nix::unistd::close(descriptor);
}

pub fn file_write_open(
    io: &mut IoContext<'_>,
    process: &mut Process,
    peer: PeerId,
    message: &PeerMessage,
    allow_streams: bool,
    close_received: bool,
    callback: ClientFileCallback,
) {
    let Some(([stream, descriptor, flags], path)) = decode_file_message(message.payload()) else {
        crate::fatalx!("bad MSG_WRITE_OPEN size");
    };
    let stream = FileStream(stream);
    let flags = OFlag::from_bits_retain(flags);
    let path = file_message_path(path);
    let core = io.core();
    crate::log_debug!("open write file {stream} {}", LogBytes::new(path));
    let error = if file_key(core, FileScope::Role, stream).is_some() {
        Some(Errno::EBADF)
    } else {
        let key = file_create_with_peer(core, Some(FilePeerOwner::Client), Some(peer), stream, callback);
        if ClientFiles::new(core)
            .with_client_file(key, |file| {
                file.state
                    .closed
            })
            .expect("created client file disappeared")
        {
            Some(Errno::EBADF)
        } else {
            let descriptor = if descriptor == -1 {
                open(
                    path,
                    flags | OFlag::O_NONBLOCK | OFlag::O_WRONLY | OFlag::O_CREAT,
                    Mode::from_bits_retain(0o644),
                )
            } else if allow_streams && matches!(descriptor, STDOUT_FD | STDERR_FD) {
                let duplicate = duplicate_standard_stream(descriptor);
                if duplicate.is_ok() && close_received {
                    close_received_stream(descriptor);
                }
                duplicate
            } else {
                Err(Errno::EBADF)
            };
            match descriptor {
                Ok(descriptor) => file_install_io(io, key, descriptor, FileDirection::Write).err(),
                Err(error) => Some(error),
            }
        }
    };
    let reply = encode_file_result(stream, error);
    if let Some(peer) = process.peer_mut(peer) {
        let _ = peer.send(MessageType::MSG_WRITE_READY, &reply, None);
    }
}
pub fn file_write_data(io: &mut IoContext<'_>, message: &PeerMessage) {
    let core = io.core();
    let Some(([stream], bytes)) = decode_file_message(message.payload()) else {
        crate::fatalx!("bad MSG_WRITE size");
    };
    let stream = FileStream(stream);
    let Some(key) = file_key(core, FileScope::Role, stream) else {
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
        file_flush_pollable_write(core, key);
    }
}
pub fn file_write_close(io: &mut IoContext<'_>, message: &PeerMessage) {
    let core = io.core();
    let Some([stream]) = decode_exact_file_message(message.payload()) else {
        crate::fatalx!("bad MSG_WRITE_CLOSE size");
    };
    let stream = FileStream(stream);
    let Some(key) = file_key(core, FileScope::Role, stream) else {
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
        file_flush_pollable_write(core, key);
    }
}
fn file_send_read(core: &CoreState, key: ClientFileKey, bytes: &[u8]) {
    let Some(stream) = ClientFiles::new(core).with_client_file(key, |file| file.stream) else {
        return;
    };
    ClientFiles::new(core).with_peer(key, |peer| stream.send_read(peer, bytes));
}

impl FileStream {
    fn send_read(self, mut peer: Option<&mut Peer>, bytes: &[u8]) {
        // Each MSG_READ must fit in one imsg, including its stream identity.
        for chunk in bytes.chunks(MAX_FILE_PAYLOAD - STREAM_MESSAGE_SIZE) {
            crate::log_debug!("read {} from file {self}", chunk.len());
            let message = encode_file_message([self.0], chunk, false);
            if let Some(peer) = peer.as_deref_mut() {
                let _ = peer.send(MessageType::MSG_READ, &message, None);
            }
        }
    }
}
pub fn file_read_open(
    io: &mut IoContext<'_>,
    process: &mut Process,
    peer: PeerId,
    message: &PeerMessage,
    allow_streams: bool,
    close_received: bool,
    callback: ClientFileCallback,
) {
    let Some(([stream, descriptor], path)) = decode_file_message(message.payload()) else {
        crate::fatalx!("bad MSG_READ_OPEN size");
    };
    let stream = FileStream(stream);
    let path = file_message_path(path);
    let core = io.core();
    crate::log_debug!("open read file {stream} {}", LogBytes::new(path));
    let mut key = None;
    let mut error = if file_key(core, FileScope::Role, stream).is_some() {
        Some(Errno::EBADF)
    } else {
        let created = file_create_with_peer(core, Some(FilePeerOwner::Client), Some(peer), stream, callback);
        key = Some(created);
        let closed = ClientFiles::new(core)
            .with_client_file(created, |file| {
                file.state
                    .closed
            })
            .expect("created client file disappeared");
        if closed {
            Some(Errno::EBADF)
        } else {
            let descriptor = if descriptor == -1 {
                open(path, OFlag::O_NONBLOCK | OFlag::O_RDONLY, Mode::empty())
            } else if allow_streams && descriptor == STDIN_FD {
                let duplicate = duplicate_standard_stream(descriptor);
                if duplicate.is_ok() && close_received {
                    close_received_stream(descriptor);
                }
                duplicate
            } else {
                Err(Errno::EBADF)
            };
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
            // The opening call already borrows the role process; reuse that peer rather than re-borrowing it.
            if !file_immediate_read_turn(io, key, process.peer_mut(peer)) {
                return;
            }
            error = ClientFiles::new(core)
                .with_client_file(key, |file| {
                    file.state
                        .error
                })
                .unwrap();
            file_close_resource(io, key);
        } else {
            return;
        }
    }
    let reply = encode_file_result(stream, error);
    if let Some(peer) = process.peer_mut(peer) {
        let _ = peer.send(MessageType::MSG_READ_DONE, &reply, None);
    }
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
        file_request_completion(core, key, result, FileTerminalCallback::Silent);
    }
}
pub fn file_read_cancel(io: &mut IoContext<'_>, message: &PeerMessage) {
    let core = io.core();
    let Some([stream]) = decode_exact_file_message(message.payload()) else {
        crate::fatalx!("bad MSG_READ_CANCEL size");
    };
    let stream = FileStream(stream);
    let Some(key) = file_key(core, FileScope::Role, stream) else {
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
        let done = encode_file_result(stream, None);
        let _ = file_send(core, key, MessageType::MSG_READ_DONE, &done);
        file_request_completion(core, key, Ok(()), FileTerminalCallback::Silent);
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct InvalidFileMessage;

impl std::fmt::Display for InvalidFileMessage {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("invalid client file message")
    }
}

impl std::error::Error for InvalidFileMessage {}

pub fn file_write_ready(
    core: &CoreState,
    scope: FileScope,
    message: &PeerMessage,
) -> Result<(), InvalidFileMessage> {
    let Some((stream, error)) = decode_file_result(message.payload()) else {
        return Err(InvalidFileMessage);
    };
    let Some(key) = file_key(core, scope, stream) else {
        return Ok(());
    };
    if let Some(error) = error {
        file_request_completion(core, key, Err(error), FileTerminalCallback::Done);
    } else {
        file_push(core, key);
    }
    Ok(())
}
pub fn file_write_done(
    core: &CoreState,
    scope: FileScope,
    message: &PeerMessage,
) -> Result<(), InvalidFileMessage> {
    let Some((stream, error)) = decode_file_result(message.payload()) else {
        return Err(InvalidFileMessage);
    };
    let Some(key) = file_key(core, scope, stream) else {
        return Ok(());
    };
    let client = ClientFiles::new(core)
        .with_client_file(key, |file| file.client)
        .expect("indexed client file disappeared");
    if !file_client_flags(core, client).is_some_and(|flags| flags.intersects(ClientFlags::WRITE_ACK)) {
        return Ok(());
    }
    crate::log_debug!("file {stream} write done");
    file_request_completion(core, key, error.map_or(Ok(()), Err), FileTerminalCallback::Done);
    Ok(())
}
pub fn file_read_data(
    core: &CoreState,
    scope: FileScope,
    message: &PeerMessage,
) -> Result<(), InvalidFileMessage> {
    let Some(([stream], bytes)) = decode_file_message(message.payload()) else {
        return Err(InvalidFileMessage);
    };
    let stream = FileStream(stream);
    let Some(key) = file_key(core, scope, stream) else {
        return Ok(());
    };
    crate::log_debug!("file {stream} read {} bytes", bytes.len());
    let appended = ClientFiles::new(core)
        .with_client_file(key, |file| {
            if file
                .state
                .error
                .is_some()
                || file
                    .state
                    .closed
            {
                return None;
            }
            Some(file_append(
                &mut file
                    .state
                    .buffer,
                bytes,
            ))
        })
        .expect("indexed client file disappeared");
    if let Some(result) = appended {
        if let Err(error) = result {
            file_request_completion(core, key, Err(error), FileTerminalCallback::Done);
        } else {
            file_fire_read(core, key);
        }
    }
    Ok(())
}
pub fn file_read_done(
    core: &CoreState,
    scope: FileScope,
    message: &PeerMessage,
) -> Result<(), InvalidFileMessage> {
    let Some((stream, error)) = decode_file_result(message.payload()) else {
        return Err(InvalidFileMessage);
    };
    let Some(key) = file_key(core, scope, stream) else {
        return Ok(());
    };
    crate::log_debug!("file {stream} read done");
    file_request_completion(core, key, error.map_or(Ok(()), Err), FileTerminalCallback::Done);
    Ok(())
}

pub(crate) fn file_dispatch(driver: &mut crate::app::driver::RoleDriver, remaining: &mut usize) {
    while let Some(key) = driver.pop_file_done(remaining) {
        let mut io = driver.io_context();
        let core = io.core();
        if !file_shutdown_completion_ready(&mut io, key) {
            core.try_enqueue_file_done(key)
                .unwrap_or_else(|_| crate::fatalx!("failed to defer client file shutdown"));
            continue;
        }
        file_deliver_completion(core, key);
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
        let Some(key) = file_find_source(core, source) else {
            return;
        };
        match event {
            FileDriverEvent::Data {
                bytes,
                ..
            } => file_send_read(core, key, &bytes),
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
                file_flush_pollable_write(core, key);
                if let Some(mut callback) = callback {
                    let _ = callback(core, ptr::null_mut(), ClientFileEvent::WriteProgress);
                    ClientFiles::new(core).with_client_file(key, |file| {
                        file.state
                            .callback = Some(callback)
                    });
                }
            }
            FileDriverEvent::Done {
                error,
                ..
            } => {
                ClientFiles::new(core).with_client_file(key, |file| {
                    if let Some(error) = error {
                        file.record_error(error);
                    }
                    file.state
                        .transport_done_pending = true;
                });
            }
        }
    });

    file_retry_pending_pushes(
        driver
            .io_context()
            .core(),
    );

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
        if immediate_read && file_immediate_read_turn(&mut io, key, None) {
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
            file_request_completion(core, key, Err(Errno::EINTR), FileTerminalCallback::Done);
        }
    }
}

fn file_find_source(core: &CoreState, source: ResourceEpoch) -> Option<ClientFileKey> {
    core.with_registry(|registry| {
        registry
            .client_file_keys_all()
            .find(|key| {
                let file = registry
                    .client_file(*key)
                    .expect("iterated client file disappeared");
                match file
                    .state
                    .io
                    .as_ref()
                {
                    Some(ClientFileIo::PollableRead {
                        source: candidate,
                        ..
                    })
                    | Some(ClientFileIo::PollableWrite {
                        source: candidate,
                        ..
                    }) => *candidate == source,
                    _ => false,
                }
            })
    })
}

#[cfg(test)]
mod tests {

    mod requests {
        use super::super::*;
        use std::cell::Cell;
        use std::rc::Rc;

        /// Given attached, control and ordinary clients without peers, when standard streams start, then scope and errors stay distinct.
        #[test]
        fn client_flags_preserve_file_scope_and_standard_stream_errors() {
            // Given
            for flags in [ClientFlags::ATTACHED, ClientFlags::CONTROL, ClientFlags::empty()] {
                let core = crate::app::core::test_core();
                let key = crate::control::test_support::queued_client(&core);
                core.with_registry_mut(|registry| {
                    registry
                        .client_mut(key)
                        .unwrap()
                        .flags = flags
                });
                let role_scoped = flags.contains(ClientFlags::ATTACHED);
                let scope = if role_scoped {
                    FileScope::Role
                } else {
                    FileScope::Client(key)
                };
                let expected = if flags.intersects(ClientFlags::ATTACHED | ClientFlags::CONTROL) {
                    Errno::EBADF
                } else {
                    Errno::EINVAL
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
                        assert_eq!(result, Err(expected), "client flags {flags:?} changed the error");
                        assert_eq!(client.is_null(), role_scoped, "client flags {flags:?} changed ownership");
                        core.with_registry(|_| count.set(count.get() + 1));
                        0
                    }));

                    // When
                    if write {
                        ClientFiles::new(&core).write(Some(key), b"-\0tail", OFlag::O_TRUNC, b"bytes", callback);
                    } else {
                        assert_eq!(ClientFiles::new(&core).read(Some(key), b"-\0tail", callback), None);
                    }

                    // Then
                    let keys = file_keys(&core, scope);
                    assert_eq!(keys.len(), 1, "flags {flags:?} changed file scope");
                    assert_eq!(
                        core.with_registry(|registry| registry.client_pins(key)),
                        Some(if role_scoped { 1 } else { 2 })
                    );
                    assert!(file_deliver_completion(&core, keys[0]), "completion was not pending");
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
            let core = crate::app::core::test_core();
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
                    assert!(client.is_null(), "role-scoped file acquired a client");
                    assert_eq!(path, BStr::new(b"-"), "standard stream path changed");
                    assert_eq!(result, Err(Errno::EBADF), "standard stream error changed");
                    core.with_registry(|_| count.set(count.get() + 1));
                    0
                }));

                // When
                if write {
                    ClientFiles::new(&core).write(None, b"-", OFlag::O_TRUNC, b"raw\0\xff", callback);
                } else {
                    assert_eq!(ClientFiles::new(&core).read(None, b"-", callback), None);
                }

                // Then
                assert_eq!(calls.get(), usize::from(write), "completion ran synchronously");
                let keys = file_keys(&core, FileScope::Role);
                assert_eq!(keys.len(), 1, "request was not admitted exactly once");
                assert!(file_deliver_completion(&core, keys[0]), "completion was not pending");
            }
            assert_eq!(calls.get(), 2, "read/write completion was not delivered once");
        }

        /// Given shutdown, when a file is requested, then EINTR is synchronous and its raw path stops at NUL.
        #[test]
        fn shutdown_rejects_reads_and_writes_before_allocating_a_stream() {
            // Given
            let core = crate::app::core::test_core();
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
                    assert_eq!(result, Err(Errno::EINTR), "shutdown error changed");
                    core.with_registry(|_| count.set(count.get() + 1));
                    0
                }));

                // When
                if write {
                    ClientFiles::new(&core).write(None, b"path-\xff\0tail", OFlag::O_TRUNC, b"bytes", callback);
                } else {
                    assert_eq!(ClientFiles::new(&core).read(None, b"path-\xff\0tail", callback), None);
                }

                // Then
                assert_eq!(calls.get(), usize::from(write) + 1, "shutdown completion was deferred");
                assert!(file_keys(&core, FileScope::Role).is_empty(), "shutdown admitted a stream");
            }
        }
    }

    mod peer_lookup {
        use super::super::*;

        /// Given a file without a process or peer, when sent, then absence reaches the caller as an error.
        #[test]
        fn missing_peer_is_reported_without_a_process_borrow() {
            // Given
            let core = crate::app::core::test_core();
            let key = core.with_registry_mut(|registry| {
                registry
                    .try_insert_client_file(
                        FileScope::Role,
                        3,
                        Box::new(ClientFile::new(None, None, None, FileStream(3), None)),
                    )
                    .unwrap_or_else(|_| panic!("test file registry is full"))
            });

            // When / Then
            assert_eq!(file_send(&core, key, MessageType::MSG_READ, &[]), Err(()));
        }
    }

    mod wire {
        use super::super::*;

        /// Given truncated or extended result frames, when decoded, then only two complete native integers pass.
        #[test]
        fn result_frames_reject_both_truncation_and_trailing_bytes() {
            // Given
            let frame = encode_file_result(FileStream(7), None);
            // When / Then
            for length in 0..frame.len() {
                assert_eq!(decode_file_result(&frame[..length]), None, "accepted length {length}");
            }
            let mut extended = frame;
            extended.push(0xff);
            assert_eq!(decode_file_result(&extended), None, "accepted a trailing byte");
        }

        #[test]
        fn open_message_keeps_native_integer_layout_and_raw_path_bytes() {
            let payload = encode_file_message([7, -1, OFlag::O_APPEND.bits()], b"path\xff", true);
            let mut expected = Vec::new();
            expected.extend_from_slice(&7i32.to_ne_bytes());
            expected.extend_from_slice(&(-1i32).to_ne_bytes());
            expected.extend_from_slice(
                &OFlag::O_APPEND
                    .bits()
                    .to_ne_bytes(),
            );
            expected.extend_from_slice(b"path\xff\0");
            assert_eq!(payload, expected);

            let ([stream, descriptor, flags], path) = decode_file_message(&payload).unwrap();
            assert_eq!((stream, descriptor, flags), (7, -1, OFlag::O_APPEND.bits()));
            assert_eq!(path, b"path\xff\0");
        }

        #[test]
        fn result_message_keeps_zero_as_success_and_errno_as_failure() {
            let success = encode_file_result(FileStream(9), None);
            assert_eq!(decode_file_result(&success), Some((FileStream(9), None)));

            let failure = encode_file_result(FileStream(9), Some(Errno::EIO));
            assert_eq!(decode_file_result(&failure), Some((FileStream(9), Some(Errno::EIO))));
            assert_eq!(decode_file_result(&failure[..failure.len() - 1]), None);
        }
    }

    mod local {
        use super::super::*;

        #[test]
        fn write_then_append_round_trips_raw_bytes() {
            let path_buf = std::env::current_dir()
                .unwrap()
                .join(format!("_ref/tmp/file-local-{}", std::process::id()));
            let _ = std::fs::remove_file(&path_buf);
            let path = path_buf
                .as_os_str()
                .as_encoded_bytes();

            write_local_file(path, OFlag::O_TRUNC, b"first\0\xff").unwrap();
            write_local_file(path, OFlag::O_APPEND, b"-second").unwrap();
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

        struct CallbackFixture {
            calls: Cell<usize>,
            error: Cell<Option<Errno>>,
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
                .set(result.err());
            let current = fixture
                .current
                .get()
                .unwrap();
            ClientFiles::new(core).cancel_client_file(current);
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
                .set(file_request_completion(core, current, Err(Errno::EIO), FileTerminalCallback::Done));
            if let Some(next) = fixture
                .next
                .get()
            {
                file_request_completion(core, next, Err(Errno::EIO), FileTerminalCallback::Done);
            }
            0
        }

        fn create_file(core: &CoreState, stream: i32, fixture: Rc<CallbackFixture>) -> ClientFileKey {
            file_create_with_peer(
                core,
                None,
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
            let key = file_create_with_peer(
                &owner,
                None,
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
                file_fire_read(&owner, key);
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
            let key = file_create_with_peer(
                &owner,
                None,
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
                            ClientFiles::new(core).cancel_client_file(key);
                            file_request_completion(core, key, Ok(()), FileTerminalCallback::Done);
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
            ClientFiles::new(&owner).with_client_file(key, |file| file.append_or_fatal(b"abc"));
            file_fire_read(&owner, key);
            assert!(file_deliver_completion(&owner, key));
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

            let owner = crate::app::core::test_core();
            let current = Rc::new(Cell::new(None));
            let callback_key = current.clone();
            let dropped = Rc::new(Cell::new(false));
            let capture = Capture {
                core: owner.cleanup_token(),
                dropped: dropped.clone(),
            };
            let key = file_create_with_peer(
                &owner,
                None,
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
            file_fire_read(&owner, key);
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

            assert!(file_fire_done(&owner, key, Err(Errno::ENOMEM)));
            assert!(!file_fire_done(&owner, key, Ok(())));
            let mut remaining = owner.file_done_turn_cutoff(64);
            assert_eq!(remaining, 1);
            let queued = owner
                .pop_file_done(&mut remaining)
                .unwrap();
            assert!(file_deliver_completion(&owner, queued));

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
                Some(Errno::ENOMEM)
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
            assert!(!file_deliver_completion(&owner, key));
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
            file_fire_done(&owner, first, Ok(()));

            let mut cutoff = owner.file_done_turn_cutoff(1);
            let queued = owner
                .pop_file_done(&mut cutoff)
                .unwrap();
            assert!(file_deliver_completion(&owner, queued));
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
            assert!(file_deliver_completion(&owner, queued));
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
                Some(Errno::EIO)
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

            assert_eq!(file_key(&first_owner, FileScope::Role, FileStream(3)), Some(first));
            assert_eq!(file_key(&second_owner, FileScope::Role, FileStream(3)), Some(second));
            ClientFiles::new(&first_owner).with_client_file(first, |file| file.path = BString::from("first"));
            assert!(
                ClientFiles::new(&second_owner)
                    .with_client_file(second, |file| file
                        .path
                        .is_empty())
                    .unwrap()
            );

            let client_scope = FileScope::Client(ClientKey::from_parts(1, 1).unwrap());
            let client_file = Box::new(ClientFile::new(None, None, None, FileStream(3), None));
            let client_key = {
                first_owner.with_registry_mut(|registry| {
                    registry
                        .try_insert_client_file(client_scope, 3, client_file)
                        .unwrap_or_else(|_| panic!("client-scoped insertion failed"))
                })
            };
            assert_eq!(file_key(&first_owner, client_scope, FileStream(3)), Some(client_key));
            assert_eq!(file_key(&first_owner, FileScope::Role, FileStream(3)), Some(first));
        }

        #[test]
        fn client_scoped_pending_push_is_retried_by_global_dispatch() {
            let owner = Box::new(CoreState::new());
            let scope = FileScope::Client(ClientKey::from_parts(1, 1).unwrap());
            let file = Box::new(ClientFile::new(None, None, None, FileStream(1), None));
            let key = {
                owner.with_registry_mut(|registry| {
                    registry
                        .try_insert_client_file(scope, 1, file)
                        .unwrap_or_else(|_| panic!("client-scoped insertion failed"))
                })
            };
            ClientFiles::new(&owner).with_client_file(key, |file| file.append_or_fatal(b"blocked"));
            file_push(&owner, key);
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
            file_retry_pending_pushes(&owner);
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
                let mut state = crate::app::driver::IoState::default();
                let scope = FileScope::Role;
                let file = Box::new(ClientFile::new(None, None, None, FileStream(9), None));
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
                        cancel,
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

            file_shutdown_owner_without_io(&owner, key);
            let mut remaining = owner.file_done_turn_cutoff(64);
            assert_eq!(owner.pop_file_done(&mut remaining), Some(key));
            assert!(file_deliver_completion(&owner, key));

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
                Some(Errno::EINTR)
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
            assert!(!file_deliver_completion(&owner, key));
        }
    }
}
