use crate::app::server::server_proc;
pub use crate::app::server_client::Client;
use crate::app::server_client::{server_client_add_ref, server_client_get_cwd, server_client_unref};
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::os::fd::{AsFd, FromRawFd, OwnedFd};
use std::ptr;

use bstr::{BStr, BString};
use nix::errno::Errno;
use nix::fcntl::{OFlag, open};
use nix::sys::stat::Mode;
use nix::unistd::{dup, read as fd_read, write as fd_write};
use tokio::sync::watch;

use crate::app::core::CoreHandle;
use crate::app::driver::IoContext;
use crate::app::file_driver::{
    FileDriverEvent, FileOutputSender, FileTaskMode, FileTransport, file_output_channel,
};
use crate::app::log::LogBytes;
use crate::mux::model::{ClientFileKey, ClientKey, FileScope};
use crate::platform::bytes::{ByteWriter, c_string_bytes, try_build_bytes};
use crate::runtime::fd::{FdClass, classify};
use crate::runtime::flow::{ResourceEpoch, ResourceFlowProducer};
use crate::runtime::identity::ResourceId;
use crate::runtime::io::{IoTaskKind, ModelLink, QuiesceIntent, TaskMetadata, UnregisteredResource};

use crate::ipc::owned::PeerMessage;
use crate::process::proc::{MessageType, PeerId, Process};

use crate::app::tmux::find_home;

const STDIN_FD: i32 = 0;
const STDOUT_FD: i32 = 1;
const STDERR_FD: i32 = 2;
const WIRE_INT_SIZE: usize = size_of::<i32>();
const STREAM_MESSAGE_SIZE: usize = WIRE_INT_SIZE;
const MAX_FILE_PAYLOAD: usize = MAX_IMSGSIZE as usize - WIRE_HEADER_LEN;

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

fn decode_file_result(payload: &[u8]) -> Option<(i32, Option<Errno>)> {
    let [stream, error] = decode_exact_file_message(payload)?;
    Some((stream, (error != 0).then(|| Errno::from_raw(error))))
}

fn encode_file_result(stream: i32, error: Option<Errno>) -> Vec<u8> {
    let error = error.map_or(0, |error| error as i32);
    encode_file_message([stream, error], &[], false)
}
/// One client/server file stream tracked by the role registry.
pub struct ClientFile {
    core: CoreHandle,
    client: Option<ClientKey>,
    /// The role process outlives every file and owns the peer identified here.
    process: Option<ptr::NonNull<Process>>,
    peer: Option<PeerId>,
    pub stream: i32,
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

// Move backlog chunks into the task channel; drop the sender once close was
// requested and nothing is left, so the task sees end-of-output.
fn file_pollable_write_flush(file: &mut ClientFile) {
    let Some(ClientFileIo::PollableWrite {
        output,
        backlog,
        close_requested,
        ..
    }) = file
        .state
        .io
        .as_mut()
    else {
        return;
    };
    let Some(sender) = output.as_ref() else {
        return;
    };
    while let Some(chunk) = backlog.pop_front() {
        match sender.try_send(chunk) {
            Ok(()) => {}
            Err(tokio::sync::mpsc::error::TrySendError::Full(chunk)) => {
                backlog.push_front(chunk);
                return;
            }
            Err(tokio::sync::mpsc::error::TrySendError::Closed(_)) => {
                if file
                    .state
                    .error
                    .is_none()
                {
                    file.state
                        .error = Some(Errno::EIO);
                }
                backlog.clear();
                break;
            }
        }
    }
    if *close_requested {
        output.take();
    }
}

impl ClientFile {
    fn new(
        core: CoreHandle,
        client: Option<ClientKey>,
        process: *mut Process,
        peer: Option<PeerId>,
        stream: i32,
        callback: ClientFileCallback,
    ) -> Self {
        Self {
            core,
            client,
            process: ptr::NonNull::new(process),
            peer,
            stream,
            path: BString::default(),
            state: ClientFileState::new(callback),
        }
    }

    fn send(&mut self, message_type: MessageType, payload: &[u8]) -> Result<(), ()> {
        let (Some(mut process), Some(peer_id)) = (self.process, self.peer) else {
            return Err(());
        };
        // SAFETY: role shutdown closes every client file before dropping its process owner.
        let process = unsafe { process.as_mut() };
        let Some(peer) = process.peer_mut(peer_id) else {
            return Err(());
        };
        peer.send(message_type, payload, None)
            .map_err(|_| ())
    }
}

/// One observable step in a client file operation.
pub enum ClientFileEvent<'a> {
    Data {
        path: &'a BStr,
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
    Option<Box<dyn for<'a> FnMut(CoreHandle, *mut Client, ClientFileEvent<'a>) -> usize>>;

use crate::ipc::codec::{MAX_IMSGSIZE, WIRE_HEADER_LEN};
unsafe fn file_pointer<'a>(core: CoreHandle, key: ClientFileKey) -> Option<&'a mut ClientFile> {
    let file = core.with_registry(|registry| {
        registry
            .client_file_mut(key)
            .map(|file| ptr::from_mut(file))
    })?;
    // SAFETY: the registry keeps this file at a stable address until its key is
    // removed, and the registry borrow ended above.
    Some(&mut *file)
}

unsafe fn file_client_pointer(file: &ClientFile) -> *mut Client {
    let Some(key) = file.client else {
        return ptr::null_mut();
    };
    file.core
        .with_registry(|registry| {
            registry
                .client(key)
                .map_or(ptr::null_mut(), |client| ptr::from_ref(client).cast_mut())
        })
}

pub(crate) unsafe fn file_key(core: CoreHandle, scope: FileScope, stream: i32) -> Option<ClientFileKey> {
    core.with_registry(|registry| registry.client_file_key(scope, stream))
}

pub(crate) unsafe fn file_keys(core: CoreHandle, scope: FileScope) -> Vec<ClientFileKey> {
    core.with_registry(|registry| {
        registry
            .client_file_keys(scope)
            .collect()
    })
}

fn file_scope(client: Option<&Client>) -> FileScope {
    match client {
        Some(client)
            if !client
                .flags
                .intersects(crate::app::server_client::ClientFlags::ATTACHED) =>
        {
            FileScope::Client(
                client
                    .model_key
                    .expect("client missing model key"),
            )
        }
        None | Some(_) => FileScope::Role,
    }
}

unsafe fn file_get_path(c: *mut Client, file: &[u8]) -> BString {
    let file = c_string_bytes(file);
    let path = if file.starts_with(b"~/") {
        let home = match find_home() {
            Some(home) => home,
            None => BString::default(),
        };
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
    let cwd = server_client_get_cwd(c, ptr::null_mut());
    let mut full_path = cwd
        .as_slice()
        .to_vec();
    full_path.push(b'/');
    full_path.extend_from_slice(&path);
    BString::from(full_path)
}
pub unsafe fn file_create_with_peer(
    core: CoreHandle,
    process: *mut Process,
    peer: Option<PeerId>,
    stream: i32,
    callback: ClientFileCallback,
) -> ClientFileKey {
    assert!(!core.is_shutting_down(), "client file admitted during shutdown");
    let file = Box::new(ClientFile::new(core, None, process, peer, stream, callback));
    let key = core
        .with_registry(|registry| registry.try_insert_client_file(FileScope::Role, stream, file))
        .unwrap_or_else(|file| {
            drop(file);
            crate::fatalx!("failed to register client file")
        });
    key
}

pub unsafe fn file_create_with_client(
    core: CoreHandle,
    mut c: *mut Client,
    stream: i32,
    callback: ClientFileCallback,
) -> ClientFileKey {
    assert!(!core.is_shutting_down(), "client file admitted during shutdown");
    // SAFETY: a non-null client is live for this creation call.
    let scope = file_scope((!c.is_null()).then(|| &*c));
    if !c.is_null()
        && (*c)
            .flags
            .intersects(crate::app::server_client::ClientFlags::ATTACHED)
    {
        c = ptr::null_mut();
    }
    let peer = (!c.is_null())
        .then(|| (*c).peer_id())
        .flatten();
    let client_key = (!c.is_null()).then(|| {
        (*c).model_key
            .expect("client missing model key")
    });
    let file = Box::new(ClientFile::new(core, client_key, server_proc(), peer, stream, callback));
    let key = core
        .with_registry(|registry| registry.try_insert_client_file(scope, stream, file))
        .unwrap_or_else(|file| {
            drop(file);
            crate::fatalx!("failed to register client file")
        });
    if !c.is_null() {
        server_client_add_ref(&*c);
    }
    key
}

fn file_record_error(file: &mut ClientFile, error: Errno) {
    if file
        .state
        .error
        .is_none()
    {
        file.state
            .error = Some(error);
    }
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

fn file_append_or_fatal(file: &mut ClientFile, bytes: &[u8]) {
    if file_append(
        &mut file
            .state
            .buffer,
        bytes,
    )
    .is_err()
    {
        crate::fatalx!("out of memory");
    }
}

unsafe fn file_request_completion(
    core: CoreHandle,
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
    core.with_registry(|registry| {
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

pub unsafe fn file_fire_done(core: CoreHandle, key: ClientFileKey, result: Result<(), Errno>) -> bool {
    file_request_completion(core, key, result, FileTerminalCallback::Done)
}

fn file_callback_allowed(closed: bool, client_flags: Option<crate::app::server_client::ClientFlags>) -> bool {
    closed
        || client_flags.is_none()
        || client_flags.is_some_and(|flags| !flags.intersects(crate::app::server_client::ClientFlags::DEAD))
}

unsafe fn file_deliver_completion(core: CoreHandle, key: ClientFileKey) -> bool {
    let Some(terminal) = core.with_registry(|registry| {
        let terminal = match registry
            .client_file(key)?
            .state
            .completion
        {
            FileCompletionState::Queued(terminal) => terminal,
            FileCompletionState::Open | FileCompletionState::Delivered(_) => return None,
        };
        registry
            .client_file_mut(key)
            .unwrap()
            .state
            .completion = FileCompletionState::Delivered(terminal);
        Some(terminal)
    }) else {
        return false;
    };
    let file = file_pointer(core, key).expect("delivering client file disappeared");
    let client = file_client_pointer(&*file);
    let client_flags = (!client.is_null()).then(|| (*client).flags);
    if let Some(mut callback) = file
        .state
        .callback
        .take()
    {
        match terminal.callback {
            FileTerminalCallback::Done
                if file_callback_allowed(
                    file.state
                        .closed,
                    client_flags,
                ) =>
            {
                let path = file
                    .path
                    .clone();
                let bytes = std::mem::take(
                    &mut file
                        .state
                        .buffer,
                );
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
        .with_registry(|registry| registry.remove_client_file(key))
        .expect("delivered client file disappeared");
    if !client.is_null() {
        server_client_unref(client);
    }
    drop(file);
    true
}

unsafe fn file_fire_read(core: CoreHandle, key: ClientFileKey) {
    let Some(file) = file_pointer(core, key) else {
        return;
    };
    if let Some(mut callback) = file
        .state
        .callback
        .take()
    {
        let path = file
            .path
            .clone();
        let mut bytes = std::mem::take(
            &mut file
                .state
                .buffer,
        );
        let consumed = callback(
            core,
            file_client_pointer(&*file),
            ClientFileEvent::Data {
                path: path.as_ref(),
                bytes: &bytes,
            },
        );
        file_drain(&mut bytes, consumed);
        if let Some(file) = file_pointer(core, key) {
            file.state
                .buffer = bytes;
            file.state
                .callback = Some(callback);
        }
    }
}

pub(crate) unsafe fn file_pending_bytes(core: CoreHandle, key: ClientFileKey) -> usize {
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
/// Reports whether a client can accept ordinary printed output.
///
/// # Safety
///
/// `client_pointer` must be null or point to a live client.
pub unsafe fn file_can_print(client_pointer: *mut Client) -> bool {
    if client_pointer.is_null() {
        return false;
    }
    let client = &*client_pointer;
    !client
        .flags
        .intersects(
            crate::app::server_client::ClientFlags::ATTACHED
                | crate::app::server_client::ClientFlags::DEAD
                | crate::app::server_client::ClientFlags::CONTROL,
        )
}

/// Builds one message and writes it to the client's stdout file (stream 1).
///
/// `file_can_print` is checked before any formatting, matching the C path: a
/// client that cannot take output never allocates a message. The message is
/// assembled in full, then cut at its first NUL because `xvasprintf` produced a
/// C string. A failed allocation is fatal and never reaches the sink.
pub(crate) unsafe fn file_print_fmt(c: *mut Client, build: impl FnOnce(&mut ByteWriter)) {
    file_print_formatted(c, 1, STDOUT_FD, build);
}

/// Builds one message and writes it to the client's stderr file (stream 2).
///
/// Assembly, the first-NUL cut, and the fatal-on-failure policy match
/// [`file_print_fmt`].
pub(crate) unsafe fn file_error_fmt(c: *mut Client, build: impl FnOnce(&mut ByteWriter)) {
    file_print_formatted(c, 2, STDERR_FD, build);
}

unsafe fn file_print_formatted(c: *mut Client, stream: i32, fd: i32, build: impl FnOnce(&mut ByteWriter)) {
    if !file_can_print(c) {
        return;
    }
    match try_build_bytes(build) {
        Ok(message) => file_print_bytes(c, stream, fd, c_string_bytes(&message)),
        Err(_cause) => crate::fatal!(Errno::last(), "xvasprintf"),
    }
}

unsafe fn file_print_bytes(c: *mut Client, stream: i32, fd: i32, bytes: &[u8]) {
    // SAFETY: `file_can_print` already rejected null, and the caller keeps the client live.
    let client = &*c;
    let core = client
        .core_handle
        .expect("client missing core handle");
    if core.is_shutting_down() {
        return;
    }
    let scope = FileScope::Client(
        client
            .model_key
            .expect("client missing model key"),
    );
    if let Some(key) = file_key(core, scope, stream) {
        let cf = file_pointer(core, key).expect("indexed client file disappeared");
        file_append_or_fatal(cf, bytes);
        file_push(core, key);
        return;
    }

    let key = file_create_with_client(core, c, stream, None);
    let cf = file_pointer(core, key).expect("created client file disappeared");
    cf.path = BString::from("-");
    file_append_or_fatal(cf, bytes);
    let message = encode_file_message([stream, fd, OFlag::empty().bits()], &[], false);
    let _ = cf.send(MessageType::MSG_WRITE_OPEN, &message);
}
/// Writes raw bytes to stream 1 when the client can accept printed output.
///
/// # Safety
///
/// `client_pointer` must be null or live.
pub unsafe fn file_print_buffer(client_pointer: *mut Client, bytes: &[u8]) {
    if !file_can_print(client_pointer) {
        return;
    }
    file_print_bytes(client_pointer, 1, STDOUT_FD, bytes);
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

pub unsafe fn file_write(
    core: CoreHandle,
    client: *mut Client,
    path: &[u8],
    flags: OFlag,
    bytes: &[u8],
    mut callback: ClientFileCallback,
) {
    let path = c_string_bytes(path);
    if core.is_shutting_down() {
        if let Some(mut callback) = callback {
            let _ = callback(
                core,
                client,
                ClientFileEvent::Done {
                    path: BStr::new(path),
                    result: Err(Errno::EINTR),
                },
            );
        }
        return;
    }
    let stream = core
        .allocate_file_stream()
        .unwrap_or_else(|_| crate::fatalx!("file stream exhausted"));
    let key = file_create_with_client(core, client, stream, callback.take());
    let file = file_pointer(core, key).expect("created client file disappeared");
    let descriptor = if path == b"-" {
        file.path = BString::from("-");
        if client.is_null()
            || (*client)
                .flags
                .intersects(
                    crate::app::server_client::ClientFlags::ATTACHED
                        | crate::app::server_client::ClientFlags::CONTROL,
                )
        {
            file_record_error(file, Errno::EBADF);
        }
        STDOUT_FD
    } else {
        file.path = file_get_path(client, path);
        if client.is_null()
            || (*client)
                .flags
                .intersects(crate::app::server_client::ClientFlags::ATTACHED)
        {
            if let Err(error) = write_local_file(&file.path, flags, bytes) {
                file_record_error(file, error);
            }
            file_fire_done(core, key, Ok(()));
            return;
        }
        -1
    };
    if file
        .state
        .error
        .is_some()
    {
        file_fire_done(core, key, Ok(()));
        return;
    }
    if let Err(error) = file_append(
        &mut file
            .state
            .buffer,
        bytes,
    ) {
        file_record_error(file, error);
        file_fire_done(core, key, Ok(()));
        return;
    }
    let message = encode_file_message([stream, descriptor, flags.bits()], &file.path, true);
    if message.len() > MAX_FILE_PAYLOAD {
        file_record_error(file, Errno::E2BIG);
        file_fire_done(core, key, Ok(()));
        return;
    }
    if file
        .send(MessageType::MSG_WRITE_OPEN, &message)
        .is_err()
    {
        file_record_error(file, Errno::EINVAL);
        file_fire_done(core, key, Ok(()));
    }
}

pub unsafe fn file_read(
    core: CoreHandle,
    client: *mut Client,
    path: &[u8],
    mut callback: ClientFileCallback,
) -> Option<ClientFileKey> {
    let path = c_string_bytes(path);
    if core.is_shutting_down() {
        if let Some(mut callback) = callback {
            let _ = callback(
                core,
                client,
                ClientFileEvent::Done {
                    path: BStr::new(path),
                    result: Err(Errno::EINTR),
                },
            );
        }
        return None;
    }
    let stream = core
        .allocate_file_stream()
        .unwrap_or_else(|_| crate::fatalx!("file stream exhausted"));
    let key = file_create_with_client(core, client, stream, callback.take());
    let file = file_pointer(core, key).expect("created client file disappeared");
    let descriptor = if path == b"-" {
        file.path = BString::from("-");
        if client.is_null()
            || (*client)
                .flags
                .intersects(
                    crate::app::server_client::ClientFlags::ATTACHED
                        | crate::app::server_client::ClientFlags::CONTROL,
                )
        {
            file_record_error(file, Errno::EBADF);
        }
        STDIN_FD
    } else {
        file.path = file_get_path(client, path);
        if client.is_null()
            || (*client)
                .flags
                .intersects(crate::app::server_client::ClientFlags::ATTACHED)
        {
            match read_local_file(&file.path) {
                Ok(bytes) => {
                    file.state
                        .buffer = bytes
                }
                Err(error) => file_record_error(file, error),
            }
            file_fire_done(core, key, Ok(()));
            return None;
        }
        -1
    };
    if file
        .state
        .error
        .is_some()
    {
        file_fire_done(core, key, Ok(()));
        return None;
    }
    let message = encode_file_message([stream, descriptor], &file.path, true);
    if message.len() > MAX_FILE_PAYLOAD {
        file_record_error(file, Errno::E2BIG);
        file_fire_done(core, key, Ok(()));
        return None;
    }
    if file
        .send(MessageType::MSG_READ_OPEN, &message)
        .is_err()
    {
        file_record_error(file, Errno::EINVAL);
        file_fire_done(core, key, Ok(()));
        return None;
    }
    Some(key)
}
pub unsafe fn file_cancel(core: CoreHandle, key: ClientFileKey) {
    let Some(file) = file_pointer(core, key) else {
        return;
    };
    crate::log_debug!("read cancel file {}", file.stream);
    if file
        .state
        .closed
    {
        return;
    }
    file.state
        .closed = true;
    let message = encode_file_message([file.stream], &[], false);
    let _ = file.send(MessageType::MSG_READ_CANCEL, &message);
}
unsafe fn file_push(core: CoreHandle, key: ClientFileKey) {
    let Some(file) = file_pointer(core, key) else {
        return;
    };
    let stream = file.stream;
    let chunk_limit = MAX_FILE_PAYLOAD - STREAM_MESSAGE_SIZE;
    let mut sent = 0;
    while sent
        < file
            .state
            .buffer
            .len()
    {
        let end = (sent + chunk_limit).min(
            file.state
                .buffer
                .len(),
        );
        let message = encode_file_message(
            [stream],
            &file
                .state
                .buffer[sent..end],
            false,
        );
        if file
            .send(MessageType::MSG_WRITE, &message)
            .is_err()
        {
            break;
        }
        let length = end - sent;
        sent = end;
        crate::log_debug!(
            "file {stream} sent {length}, left {}",
            file.state
                .buffer
                .len()
                - sent
        );
    }
    file_drain(
        &mut file
            .state
            .buffer,
        sent,
    );
    if !file
        .state
        .buffer
        .is_empty()
    {
        file.state
            .push_pending = true;
    } else if stream > 2 {
        let message = encode_file_message([stream], &[], false);
        let _ = file.send(MessageType::MSG_WRITE_CLOSE, &message);
        let client_file = &*file;
        let client_pointer = file_client_pointer(client_file);
        let waiting_for_ack = if client_pointer.is_null() {
            false
        } else {
            let client = &*client_pointer;
            client
                .flags
                .intersects(crate::app::server_client::ClientFlags::WRITE_ACK)
        };
        if client_pointer.is_null() || !waiting_for_ack {
            file_fire_done(core, key, Ok(()));
        }
    }
}

unsafe fn file_retry_pending_pushes(core: CoreHandle) {
    let keys = core.with_registry(|registry| {
        registry
            .client_file_keys_all()
            .collect::<Vec<_>>()
    });
    for key in keys {
        let Some(cf) = file_pointer(core, key) else {
            continue;
        };
        if !cf
            .state
            .push_pending
        {
            continue;
        }
        cf.state
            .push_pending = false;
        let client_file = &*cf;
        let client_pointer = file_client_pointer(client_file);
        let client_is_alive = if client_pointer.is_null() {
            false
        } else {
            let client = &*client_pointer;
            !client
                .flags
                .intersects(crate::app::server_client::ClientFlags::DEAD)
        };
        if client_pointer.is_null() || client_is_alive {
            file_push(core, key);
        }
    }
}

pub unsafe fn file_write_left(core: CoreHandle, scope: FileScope) -> bool {
    for key in file_keys(core, scope) {
        let Some(file) = file_pointer(core, key) else {
            continue;
        };
        if matches!(
            &file.state.io,
            Some(ClientFileIo::PollableWrite { unwritten, .. }) if *unwritten != 0
        ) {
            return true;
        }
    }
    false
}
fn file_close_resource(io: &mut IoContext<'_>, cf: &mut ClientFile) {
    let Some(native) = cf
        .state
        .io
        .take()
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

unsafe fn file_shutdown_owner_without_io(core: CoreHandle, key: ClientFileKey) {
    let Some(cf) = file_pointer(core, key) else {
        return;
    };
    cf.state
        .closed = true;
    cf.state
        .shutdown_requested = true;
    file_request_completion(core, key, Err(Errno::EINTR), FileTerminalCallback::Done);
}

pub(crate) unsafe fn file_shutdown_begin(io: &mut IoContext<'_>) {
    let core = io.core_handle();
    let keys = core.with_registry(|registry| {
        registry
            .client_file_keys_all()
            .collect::<Vec<_>>()
    });
    for key in keys {
        let Some(cf) = file_pointer(core, key) else {
            continue;
        };
        cf.state
            .closed = true;
        cf.state
            .shutdown_requested = true;
        match cf
            .state
            .io
            .as_mut()
        {
            None => file_shutdown_owner_without_io(core, key),
            Some(ClientFileIo::ImmediateRead {
                ..
            }) => {
                file_close_resource(io, cf);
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
                file_pollable_write_flush(cf);
            }
        }
    }
}

unsafe fn file_shutdown_completion_ready(io: &mut IoContext<'_>, key: ClientFileKey) -> bool {
    let core = io.core_handle();
    let Some(cf) = file_pointer(core, key) else {
        return true;
    };
    if !cf
        .state
        .shutdown_requested
    {
        return true;
    }
    match cf
        .state
        .io
        .as_ref()
    {
        None => true,
        Some(ClientFileIo::ImmediateWrite {
            ..
        }) => false,
        Some(ClientFileIo::PollableRead {
            source,
            ..
        })
        | Some(ClientFileIo::PollableWrite {
            source,
            ..
        }) if io
            .resources()
            .has_task(*source) =>
        {
            false
        }
        Some(ClientFileIo::ImmediateRead {
            ..
        })
        | Some(ClientFileIo::PollableRead {
            ..
        })
        | Some(ClientFileIo::PollableWrite {
            ..
        }) => {
            file_close_resource(io, cf);
            true
        }
    }
}

unsafe fn file_write_finished(core: CoreHandle, io: &mut IoContext<'_>, key: ClientFileKey) {
    let Some(cf) = file_pointer(core, key) else {
        return;
    };
    file_close_resource(io, cf);
    let message = encode_file_result(
        cf.stream,
        cf.state
            .error,
    );
    let _ = cf.send(MessageType::MSG_WRITE_DONE, &message);
    let result = cf
        .state
        .error
        .map_or(Ok(()), Err);
    file_request_completion(core, key, result, FileTerminalCallback::Check);
}

impl IoContext<'_> {
    /// Report what client files still hold: the read/write buffer every file owns,
    /// and whatever its write path has accepted but not yet handed on.
    ///
    /// The two write paths hold their tails in different places. An immediate write
    /// keeps its chunks itself, with a cursor marking how much of the front one the
    /// descriptor already took. A pollable write hands chunks to a task over a
    /// bounded channel, so the only ones left here are those the channel could not
    /// take yet; the channel answers for what it queued and the task answers for
    /// what it is writing. `unwritten` spans all three stages at once, so reporting
    /// it as well would count one chunk several times over.
    ///
    /// Descriptors and tasks belong to the resource table.
    pub(crate) fn census_client_files(&mut self, census: &mut crate::runtime::census::ResourceCensus) {
        // SAFETY: the registry outlives the role; the census runs between turns.
        unsafe {
            self.model_handle()
                .with_registry(|registry| {
                    let keys: Vec<_> = registry
                        .client_file_keys_all()
                        .collect();
                    for key in keys {
                        let Some(file) = registry.client_file(key) else {
                            continue;
                        };
                        census.add_payload(
                            file.state
                                .buffer
                                .len(),
                            file.state
                                .buffer
                                .capacity(),
                        );
                        match file
                            .state
                            .io
                            .as_ref()
                        {
                            Some(ClientFileIo::ImmediateWrite {
                                pending,
                                ..
                            }) => {
                                for (bytes, cursor) in pending {
                                    let unwritten = census.checked_difference(
                                        bytes.len(),
                                        *cursor,
                                        "immediate write cursor passed the end of its chunk",
                                    );
                                    census.add_payload(unwritten, bytes.capacity());
                                }
                            }
                            Some(ClientFileIo::PollableWrite {
                                backlog,
                                ..
                            }) => {
                                census.add_payload(
                                    backlog
                                        .iter()
                                        .map(Vec::len)
                                        .sum(),
                                    backlog
                                        .iter()
                                        .map(Vec::capacity)
                                        .sum(),
                                );
                            }
                            Some(ClientFileIo::ImmediateRead {
                                ..
                            })
                            | Some(ClientFileIo::PollableRead {
                                ..
                            })
                            | None => {}
                        }
                    }
                });
        }
        census.cover(crate::runtime::census::OwnerFamily::File);
    }
}

fn file_immediate_write_turn(io: &mut IoContext<'_>, cf: &mut ClientFile) -> bool {
    // The queue borrow has to end before the error is recorded: both live on `cf`.
    let (write_error, finished) = {
        let Some(ClientFileIo::ImmediateWrite {
            resource,
            pending,
            close_requested,
        }) = cf
            .state
            .io
            .as_mut()
        else {
            return false;
        };
        let Some((bytes, cursor)) = pending.front_mut() else {
            return *close_requested;
        };
        let write_error = match io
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
        if write_error.is_some() {
            pending.clear();
        }
        (write_error, *close_requested && pending.is_empty())
    };
    if let Some(error) = write_error {
        file_record_error(cf, error);
    }
    finished
}

fn file_immediate_read_turn(io: &mut IoContext<'_>, cf: &mut ClientFile) -> bool {
    let Some(ClientFileIo::ImmediateRead {
        resource,
    }) = cf
        .state
        .io
        .as_ref()
    else {
        return false;
    };
    let Ok(descriptor) = io
        .resources()
        .descriptor(*resource)
    else {
        file_record_error(cf, Errno::EIO);
        return true;
    };
    let mut bytes = vec![0; 16 * 1024];
    match fd_read(descriptor, &mut bytes) {
        Ok(0) => true,
        Ok(length) => {
            file_send_read(cf, &bytes[..length]);
            false
        }
        Err(error) => {
            file_record_error(cf, error);
            true
        }
    }
}

unsafe fn file_read_finished(core: CoreHandle, io: &mut IoContext<'_>, key: ClientFileKey) {
    let Some(cf) = file_pointer(core, key) else {
        return;
    };
    let done = encode_file_result(
        cf.stream,
        cf.state
            .error,
    );
    let _ = cf.send(MessageType::MSG_READ_DONE, &done);
    file_close_resource(io, cf);
    let result = cf
        .state
        .error
        .map_or(Ok(()), Err);
    file_request_completion(core, key, result, FileTerminalCallback::Silent);
}

fn file_install_io(
    io: &mut IoContext<'_>,
    cf: &mut ClientFile,
    descriptor: OwnedFd,
    read_mode: bool,
) -> Result<(), Errno> {
    let class = classify(descriptor.as_fd()).map_err(|error| io_errno(&error))?;
    let resource = io
        .resources_mut()
        .try_register(UnregisteredResource::fd(descriptor), ModelLink::File(cf.stream))
        .map_err(|error| {
            drop(error.into_resource());
            Errno::EIO
        })?;
    if matches!(class, FdClass::Immediate(_)) {
        cf.state
            .io = Some(if read_mode {
            ClientFileIo::ImmediateRead {
                resource,
            }
        } else {
            ClientFileIo::ImmediateWrite {
                resource,
                pending: VecDeque::new(),
                close_requested: false,
            }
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
    let (mode, output) = if read_mode {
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
    cf.state
        .io = Some(if read_mode {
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

unsafe fn close_received_stream(descriptor: i32) {
    drop(OwnedFd::from_raw_fd(descriptor));
}

pub unsafe fn file_write_open(
    core: CoreHandle,
    io: &mut IoContext<'_>,
    process: *mut Process,
    peer: PeerId,
    message: &PeerMessage,
    allow_streams: bool,
    close_received: bool,
    callback: ClientFileCallback,
) {
    let Some(([stream, descriptor, flags], path)) = decode_file_message(message.payload()) else {
        crate::fatalx!("bad MSG_WRITE_OPEN size");
    };
    let flags = OFlag::from_bits_retain(flags);
    let path = file_message_path(path);
    crate::log_debug!("open write file {stream} {}", LogBytes::new(path));
    let error = if file_key(core, FileScope::Role, stream).is_some() {
        Some(Errno::EBADF)
    } else {
        let key = file_create_with_peer(core, process, Some(peer), stream, callback);
        let file = file_pointer(core, key).expect("created client file disappeared");
        if file
            .state
            .closed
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
                Ok(descriptor) => file_install_io(io, file, descriptor, false).err(),
                Err(error) => Some(error),
            }
        }
    };
    let reply = encode_file_result(stream, error);
    if let Some(peer) = (&mut *process).peer_mut(peer) {
        let _ = peer.send(MessageType::MSG_WRITE_READY, &reply, None);
    }
}
pub unsafe fn file_write_data(core: CoreHandle, io: &mut IoContext<'_>, message: &PeerMessage) {
    let Some(([stream], bytes)) = decode_file_message(message.payload()) else {
        crate::fatalx!("bad MSG_WRITE size");
    };
    let Some(key) = file_key(core, FileScope::Role, stream) else {
        crate::fatalx!("unknown stream number");
    };
    let file = file_pointer(core, key).expect("indexed client file disappeared");
    crate::log_debug!("write {} to file {}", bytes.len(), file.stream);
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
            let _ = file_immediate_write_turn(io, file);
        }
        Some(ClientFileIo::PollableWrite {
            output: Some(_),
            backlog,
            unwritten,
            ..
        }) => {
            backlog.push_back(bytes.to_vec());
            *unwritten += bytes.len();
            file_pollable_write_flush(file);
        }
        _ => {}
    }
}
pub unsafe fn file_write_close(core: CoreHandle, io: &mut IoContext<'_>, message: &PeerMessage) {
    let Some([stream]) = decode_exact_file_message(message.payload()) else {
        crate::fatalx!("bad MSG_WRITE_CLOSE size");
    };
    let Some(key) = file_key(core, FileScope::Role, stream) else {
        crate::fatalx!("unknown stream number");
    };
    let file = file_pointer(core, key).expect("indexed client file disappeared");
    crate::log_debug!("close file {}", file.stream);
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
            if file_immediate_write_turn(io, file) {
                file_write_finished(core, io, key);
            }
        }
        Some(ClientFileIo::ImmediateRead {
            ..
        })
        | None => file_write_finished(core, io, key),
        Some(ClientFileIo::PollableWrite {
            close_requested,
            ..
        }) => {
            *close_requested = true;
            file_pollable_write_flush(file);
        }
        Some(ClientFileIo::PollableRead {
            ..
        }) => {}
    }
}
fn file_send_read(file: &mut ClientFile, bytes: &[u8]) {
    // Each MSG_READ frame must fit in one imsg (upstream file_read_callback);
    // `Peer::send` refuses a larger payload, as upstream `imsg_compose` does.
    let chunk_limit = MAX_FILE_PAYLOAD - STREAM_MESSAGE_SIZE;
    for chunk in bytes.chunks(chunk_limit) {
        crate::log_debug!("read {} from file {}", chunk.len(), file.stream);
        let message = encode_file_message([file.stream], chunk, false);
        let _ = file.send(MessageType::MSG_READ, &message);
    }
}
pub unsafe fn file_read_open(
    core: CoreHandle,
    io: &mut IoContext<'_>,
    process: *mut Process,
    peer: PeerId,
    message: &PeerMessage,
    allow_streams: bool,
    close_received: bool,
    callback: ClientFileCallback,
) {
    let Some(([stream, descriptor], path)) = decode_file_message(message.payload()) else {
        crate::fatalx!("bad MSG_READ_OPEN size");
    };
    let path = file_message_path(path);
    crate::log_debug!("open read file {stream} {}", LogBytes::new(path));
    let mut key = None;
    let mut file = None;
    let mut error = if file_key(core, FileScope::Role, stream).is_some() {
        Some(Errno::EBADF)
    } else {
        let created = file_create_with_peer(core, process, Some(peer), stream, callback);
        key = Some(created);
        let created_file = file_pointer(core, created).expect("created client file disappeared");
        let closed = created_file
            .state
            .closed;
        file = Some(created_file);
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
            let installed = file
                .as_mut()
                .expect("created client file disappeared");
            match descriptor {
                Ok(descriptor) => file_install_io(io, installed, descriptor, true).err(),
                Err(error) => Some(error),
            }
        }
    };
    if let Some(open_file) = file.as_mut()
        && error.is_none()
    {
        if matches!(
            open_file
                .state
                .io,
            Some(ClientFileIo::ImmediateRead { .. })
        ) {
            if !file_immediate_read_turn(io, open_file) {
                return;
            }
            error = open_file
                .state
                .error;
            file_close_resource(io, open_file);
        } else {
            return;
        }
    }
    let reply = encode_file_result(stream, error);
    if let Some(peer) = (&mut *process).peer_mut(peer) {
        let _ = peer.send(MessageType::MSG_READ_DONE, &reply, None);
    }
    if let (Some(key), Some(open_file)) = (key, file.as_ref())
        && open_file
            .state
            .io
            .is_none()
    {
        let result = error.map_or(Ok(()), Err);
        file_request_completion(core, key, result, FileTerminalCallback::Silent);
    }
}
pub unsafe fn file_read_cancel(core: CoreHandle, io: &mut IoContext<'_>, message: &PeerMessage) {
    let Some([stream]) = decode_exact_file_message(message.payload()) else {
        crate::fatalx!("bad MSG_READ_CANCEL size");
    };
    let Some(key) = file_key(core, FileScope::Role, stream) else {
        crate::fatalx!("unknown stream number");
    };
    let file = file_pointer(core, key).expect("indexed client file disappeared");
    crate::log_debug!("cancel file {}", file.stream);
    if let Some(ClientFileIo::PollableRead {
        cancel,
        ..
    }) = file
        .state
        .io
        .as_ref()
    {
        let _ = cancel.send(true);
    } else {
        file_close_resource(io, file);
        let done = encode_file_result(file.stream, None);
        let _ = file.send(MessageType::MSG_READ_DONE, &done);
        file_request_completion(core, key, Ok(()), FileTerminalCallback::Silent);
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct InvalidFileMessage;

pub unsafe fn file_write_ready(
    core: CoreHandle,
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
        file_fire_done(core, key, Err(error));
    } else {
        file_push(core, key);
    }
    Ok(())
}
pub unsafe fn file_write_done(
    core: CoreHandle,
    scope: FileScope,
    message: &PeerMessage,
) -> Result<(), InvalidFileMessage> {
    let Some((stream, error)) = decode_file_result(message.payload()) else {
        return Err(InvalidFileMessage);
    };
    let Some(key) = file_key(core, scope, stream) else {
        return Ok(());
    };
    let cf = file_pointer(core, key).expect("indexed client file disappeared");
    let client_file = &*cf;
    let client_pointer = file_client_pointer(client_file);
    let waiting_for_ack = if client_pointer.is_null() {
        false
    } else {
        let client = &*client_pointer;
        client
            .flags
            .intersects(crate::app::server_client::ClientFlags::WRITE_ACK)
    };
    if client_pointer.is_null() || !waiting_for_ack {
        return Ok(());
    }
    crate::log_debug!("file {} write done", cf.stream);
    file_fire_done(core, key, error.map_or(Ok(()), Err));
    Ok(())
}
pub unsafe fn file_read_data(
    core: CoreHandle,
    scope: FileScope,
    message: &PeerMessage,
) -> Result<(), InvalidFileMessage> {
    let Some(([stream], bytes)) = decode_file_message(message.payload()) else {
        return Err(InvalidFileMessage);
    };
    let Some(key) = file_key(core, scope, stream) else {
        return Ok(());
    };
    let cf = file_pointer(core, key).expect("indexed client file disappeared");
    crate::log_debug!("file {} read {} bytes", cf.stream, bytes.len());
    if cf
        .state
        .error
        .is_none()
        && !cf
            .state
            .closed
    {
        if let Err(error) = file_append(
            &mut cf
                .state
                .buffer,
            bytes,
        ) {
            file_fire_done(core, key, Err(error));
        } else {
            file_fire_read(core, key);
        }
    }
    Ok(())
}
pub unsafe fn file_read_done(
    core: CoreHandle,
    scope: FileScope,
    message: &PeerMessage,
) -> Result<(), InvalidFileMessage> {
    let Some((stream, error)) = decode_file_result(message.payload()) else {
        return Err(InvalidFileMessage);
    };
    let Some(key) = file_key(core, scope, stream) else {
        return Ok(());
    };
    let cf = file_pointer(core, key).expect("indexed client file disappeared");
    crate::log_debug!("file {} read done", cf.stream);
    file_fire_done(core, key, error.map_or(Ok(()), Err));
    Ok(())
}

pub(crate) unsafe fn file_dispatch(driver: &mut crate::app::driver::RoleDriver, remaining: &mut usize) {
    let core = driver
        .io_context()
        .core_handle();
    while let Some(key) = driver.pop_file_done(remaining) {
        if !file_shutdown_completion_ready(&mut driver.io_context(), key) {
            core.try_enqueue_file_done(key)
                .unwrap_or_else(|_| crate::fatalx!("failed to defer client file shutdown"));
            continue;
        }
        file_deliver_completion(core, key);
    }

    driver.dispatch_file_turn(|_io, event| unsafe {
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
        let Some(cf) = file_pointer(core, key) else {
            return;
        };
        match event {
            FileDriverEvent::Data {
                bytes,
                ..
            } => file_send_read(cf, &bytes),
            FileDriverEvent::WriteProgress {
                bytes,
                ..
            } => {
                if let Some(ClientFileIo::PollableWrite {
                    unwritten,
                    ..
                }) = cf
                    .state
                    .io
                    .as_mut()
                {
                    *unwritten -= bytes;
                }
                file_pollable_write_flush(cf);
                if let Some(mut callback) = cf
                    .state
                    .callback
                    .take()
                {
                    let _ = callback(core, ptr::null_mut(), ClientFileEvent::WriteProgress);
                    if let Some(cf) = file_pointer(core, key) {
                        cf.state
                            .callback = Some(callback);
                    }
                }
            }
            FileDriverEvent::Done {
                error,
                ..
            } => {
                if let Some(error) = error {
                    file_record_error(cf, error);
                }
                cf.state
                    .transport_done_pending = true;
            }
        }
    });

    file_retry_pending_pushes(core);

    let keys = core.with_registry(|registry| {
        registry
            .client_file_keys_all()
            .collect::<Vec<_>>()
    });
    for key in keys {
        let Some(cf) = file_pointer(core, key) else {
            continue;
        };
        if matches!(
            cf.state
                .io,
            Some(ClientFileIo::ImmediateRead { .. })
        ) && file_immediate_read_turn(&mut driver.io_context(), cf)
        {
            file_read_finished(core, &mut driver.io_context(), key);
            continue;
        }
        if matches!(
            cf.state
                .io,
            Some(ClientFileIo::ImmediateWrite { .. })
        ) {
            if file_immediate_write_turn(&mut driver.io_context(), cf) {
                file_write_finished(core, &mut driver.io_context(), key);
                continue;
            }
            if cf
                .state
                .shutdown_requested
            {
                driver
                    .io_context()
                    .request_core_turn();
            }
        }
        if !cf
            .state
            .transport_done_pending
        {
            continue;
        }
        let source = match cf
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
        if source.is_some_and(|source| {
            driver
                .io_context()
                .resources()
                .has_task(source)
        }) {
            continue;
        }
        cf.state
            .transport_done_pending = false;
        let write_mode = matches!(
            cf.state
                .io,
            Some(ClientFileIo::PollableWrite { .. })
        );
        if write_mode {
            file_write_finished(core, &mut driver.io_context(), key);
        } else {
            let done = encode_file_result(
                cf.stream,
                cf.state
                    .error,
            );
            let _ = cf.send(MessageType::MSG_READ_DONE, &done);
            file_close_resource(&mut driver.io_context(), cf);
            let result = cf
                .state
                .error
                .map_or(Ok(()), Err);
            file_request_completion(core, key, result, FileTerminalCallback::Silent);
        }

        let Some(cf) = file_pointer(core, key) else {
            continue;
        };
        if cf
            .state
            .shutdown_requested
            && matches!(
                cf.state
                    .completion,
                FileCompletionState::Open
            )
            && !matches!(
                cf.state
                    .io,
                Some(ClientFileIo::ImmediateWrite { .. })
            )
        {
            file_close_resource(&mut driver.io_context(), cf);
            file_request_completion(core, key, Err(Errno::EINTR), FileTerminalCallback::Done);
        }
    }
}

unsafe fn file_find_source(core: CoreHandle, source: ResourceEpoch) -> Option<ClientFileKey> {
    let keys = core.with_registry(|registry| {
        registry
            .client_file_keys_all()
            .collect::<Vec<_>>()
    });
    for key in keys {
        let Some(cf) = file_pointer(core, key) else {
            continue;
        };
        let matches = match cf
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
        };
        if matches {
            return Some(key);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    mod wire {
        use super::super::*;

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
            let success = encode_file_result(9, None);
            assert_eq!(decode_file_result(&success), Some((9, None)));

            let failure = encode_file_result(9, Some(Errno::EIO));
            assert_eq!(decode_file_result(&failure), Some((9, Some(Errno::EIO))));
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

        unsafe fn record_completion(
            core: CoreHandle,
            _client: *mut Client,
            event: ClientFileEvent<'_>,
            fixture: &CallbackFixture,
        ) -> usize {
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
            file_cancel(core, current);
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
                .set(file_fire_done(core, current, Err(Errno::EIO)));
            if let Some(next) = fixture
                .next
                .get()
            {
                file_fire_done(core, next, Err(Errno::EIO));
            }
            0
        }

        unsafe fn create_file(core: CoreHandle, stream: i32, fixture: &CallbackFixture) -> ClientFileKey {
            let fixture = fixture as *const CallbackFixture;
            file_create_with_peer(
                core,
                ptr::null_mut(),
                None,
                stream,
                Some(Box::new(move |core, client, event| record_completion(core, client, event, &*fixture))),
            )
        }

        #[test]
        fn read_callback_keeps_its_capture_across_chunks() {
            let owner = Box::new(CoreState::new());
            let core = owner.handle();
            let calls = std::rc::Rc::new(Cell::new(0));
            let count = calls.clone();
            let key = unsafe {
                file_create_with_peer(
                    core,
                    ptr::null_mut(),
                    None,
                    3,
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
                )
            };
            for _ in 0..2 {
                unsafe { file_fire_read(core, key) };
            }
            assert_eq!(calls.get(), 2);
        }

        #[test]
        fn repeated_terminal_request_preserves_first_error_and_releases_once() {
            let mut owner = Box::new(CoreState::new());
            let core = owner.handle();
            let fixture = CallbackFixture::new();
            let key = unsafe { create_file(core, 3, &fixture) };
            fixture
                .current
                .set(Some(key));

            unsafe {
                assert!(file_fire_done(core, key, Err(Errno::ENOMEM)));
                assert!(!file_fire_done(core, key, Ok(())));
            }
            let mut remaining = owner.file_done_turn_cutoff(64);
            assert_eq!(remaining, 1);
            let queued = owner
                .pop_file_done(&mut remaining)
                .unwrap();
            assert!(unsafe { file_deliver_completion(core, queued) });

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
            assert!(unsafe {
                core.with_registry(|registry| {
                    registry
                        .client_file(key)
                        .is_none()
                })
            });
            assert!(!unsafe { file_deliver_completion(core, key) });
        }

        #[test]
        fn callback_reentry_inherits_core_and_waits_for_the_next_cutoff() {
            let mut owner = Box::new(CoreState::new());
            let core = owner.handle();
            let first_fixture = CallbackFixture::new();
            let second_fixture = CallbackFixture::new();
            let first = unsafe { create_file(core, 3, &first_fixture) };
            let second = unsafe { create_file(core, 4, &second_fixture) };
            first_fixture
                .current
                .set(Some(first));
            first_fixture
                .next
                .set(Some(second));
            second_fixture
                .current
                .set(Some(second));
            unsafe { file_fire_done(core, first, Ok(())) };

            let mut cutoff = owner.file_done_turn_cutoff(1);
            let queued = owner
                .pop_file_done(&mut cutoff)
                .unwrap();
            assert!(unsafe { file_deliver_completion(core, queued) });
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
            assert!(unsafe { file_deliver_completion(core, queued) });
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
            let first_core = first_owner.handle();
            let second_core = second_owner.handle();
            let first_fixture = CallbackFixture::new();
            let second_fixture = CallbackFixture::new();
            let first = unsafe { create_file(first_core, 3, &first_fixture) };
            let second = unsafe { create_file(second_core, 3, &second_fixture) };

            assert_eq!(unsafe { file_key(first_core, FileScope::Role, 3) }, Some(first));
            assert_eq!(unsafe { file_key(second_core, FileScope::Role, 3) }, Some(second));
            assert!(!ptr::eq(unsafe { file_pointer(first_core, first).unwrap() }, unsafe {
                file_pointer(second_core, second).unwrap()
            },));

            let client_scope = FileScope::Client(ClientKey::from_parts(1, 1).unwrap());
            let client_file = Box::new(ClientFile::new(first_core, None, ptr::null_mut(), None, 3, None));
            let client_key = unsafe {
                first_core.with_registry(|registry| {
                    registry
                        .try_insert_client_file(client_scope, 3, client_file)
                        .unwrap_or_else(|_| panic!("client-scoped insertion failed"))
                })
            };
            assert_eq!(unsafe { file_key(first_core, client_scope, 3) }, Some(client_key));
            assert_eq!(unsafe { file_key(first_core, FileScope::Role, 3) }, Some(first));
        }

        #[test]
        fn client_scoped_pending_push_is_retried_by_global_dispatch() {
            let owner = Box::new(CoreState::new());
            let core = owner.handle();
            let scope = FileScope::Client(ClientKey::from_parts(1, 1).unwrap());
            let file = Box::new(ClientFile::new(core, None, ptr::null_mut(), None, 1, None));
            let key = unsafe {
                core.with_registry(|registry| {
                    registry
                        .try_insert_client_file(scope, 1, file)
                        .unwrap_or_else(|_| panic!("client-scoped insertion failed"))
                })
            };
            unsafe {
                let cf = file_pointer(core, key).unwrap();
                file_append_or_fatal(cf, b"blocked");
                file_push(core, key);
                assert!(
                    cf.state
                        .push_pending
                );
                assert_eq!(
                    cf.state
                        .buffer
                        .len(),
                    7
                );

                // Make the retry observable without manufacturing a production peer:
                // a dispatched retry clears the marker when no bytes remain.
                file_drain(
                    &mut cf
                        .state
                        .buffer,
                    7,
                );
                file_retry_pending_pushes(core);
                assert!(
                    !cf.state
                        .push_pending
                );
            }
        }

        /// A pollable write hands its chunks to a task over a bounded channel, so what
        /// stays in the file's own backlog is exactly what the channel could not take
        /// yet -- and it is the file's to report. Nothing reported it before.
        ///
        /// `unwritten` is deliberately larger than the backlog here, because that is
        /// what it looks like in practice: it also spans the chunks the channel and
        /// the task are holding, each of which already answers for itself. Adding it
        /// on top would report those chunks a second time.
        #[test]
        fn a_pollable_write_backlog_is_reported_once_and_unwritten_adds_nothing() {
            let runtime =
                crate::runtime::build_current_thread().expect("failed to build the file census runtime");
            let local = tokio::task::LocalSet::new();
            runtime.block_on(local.run_until(async {
                let mut state = crate::app::driver::IoState::default();
                let core = state
                    .context()
                    .core_handle();
                let scope = FileScope::Role;
                let file = Box::new(ClientFile::new(core, None, ptr::null_mut(), None, 9, None));
                let key = unsafe {
                    core.with_registry(|registry| {
                        registry
                            .try_insert_client_file(scope, 9, file)
                            .unwrap_or_else(|_| panic!("role-scoped insertion failed"))
                    })
                };
                let cf = unsafe { file_pointer(core, key) }.expect("the inserted file disappeared");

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
                cf.state
                    .io = Some(ClientFileIo::PollableWrite {
                    resource,
                    source,
                    output: Some(output),
                    cancel,
                    backlog,
                    close_requested: false,
                    // Two more chunks are already with the channel and the task.
                    unwritten: 64 + 100,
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
            let mut owner = Box::new(CoreState::new());
            let core = owner.handle();
            let fixture = CallbackFixture::new();
            let key = unsafe { create_file(core, 3, &fixture) };
            fixture
                .current
                .set(Some(key));

            unsafe { file_shutdown_owner_without_io(core, key) };
            let mut remaining = owner.file_done_turn_cutoff(64);
            assert_eq!(owner.pop_file_done(&mut remaining), Some(key));
            assert!(unsafe { file_deliver_completion(core, key) });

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
                unsafe {
                    core.with_registry(|registry| {
                        registry
                            .client_file_keys_all()
                            .count()
                    })
                },
                0
            );
            assert!(!unsafe { file_deliver_completion(core, key) });
        }
    }

    mod print {
        use std::cell::Cell;
        use std::mem::MaybeUninit;

        use crate::app::core::CoreState;
        use crate::mux::model::{ClientFileKey, ClientKey, FileScope};
        use crate::runtime::slots::GenerationalKey;

        use super::super::*;

        fn printable_client(core: CoreHandle, model_key: ClientKey) -> Box<MaybeUninit<Client>> {
            let mut storage = Box::new(MaybeUninit::new(Client::empty()));
            unsafe {
                let c = storage.as_mut_ptr();
                (*c).flags = crate::app::server_client::ClientFlags::empty();
                (*c).core_handle = Some(core);
                (*c).model_key = Some(model_key);
                (*c).peer = None;
            }
            storage
        }

        unsafe fn insert_stream(core: CoreHandle, scope: FileScope, stream: i32) -> ClientFileKey {
            let file = Box::new(ClientFile::new(core, None, ptr::null_mut(), None, stream, None));
            core.with_registry(|registry| {
                registry
                    .try_insert_client_file(scope, stream, file)
                    .unwrap_or_else(|_| panic!("stream {stream} insertion failed"))
            })
        }

        unsafe fn queued_bytes(core: CoreHandle, key: ClientFileKey) -> Vec<u8> {
            file_pointer(core, key)
                .expect("queued client file disappeared")
                .state
                .buffer
                .clone()
        }

        /// `file_can_print` is checked before the builder runs, so a client that cannot
        /// take output never allocates a message.
        #[test]
        fn formatted_print_does_not_run_the_builder_when_the_client_cannot_print() {
            let ran = Cell::new(false);
            unsafe {
                file_print_fmt(ptr::null_mut(), |_| ran.set(true));
                file_error_fmt(ptr::null_mut(), |_| ran.set(true));
            }
            assert!(!ran.get());
        }

        #[test]
        fn attached_dead_or_control_clients_skip_formatting() {
            let owner = Box::new(CoreState::new());
            let core = owner.handle();
            let model_key = ClientKey::from_parts(1, 1).unwrap();
            let mut storage = printable_client(core, model_key);
            let c = storage.as_mut_ptr();
            let ran = Cell::new(false);

            unsafe {
                for flag in [
                    crate::app::server_client::ClientFlags::ATTACHED,
                    crate::app::server_client::ClientFlags::DEAD,
                    crate::app::server_client::ClientFlags::CONTROL,
                ] {
                    ran.set(false);
                    (*c).flags = flag;
                    file_print_fmt(c, |_| ran.set(true));
                    file_error_fmt(c, |_| ran.set(true));
                    assert!(
                        !ran.get(),
                        "flag {:#x} must skip formatting before any message is built",
                        flag.bits()
                    );
                }
            }
        }

        /// Formatted stdout lands on stream 1, formatted stderr on stream 2, and a
        /// newline is the exact byte `\n`. A null peer leaves the bytes queued, which
        /// is what lets the test observe them.
        #[test]
        fn formatted_print_and_error_use_stdout_and_stderr_streams() {
            let owner = Box::new(CoreState::new());
            let core = owner.handle();
            let model_key = ClientKey::from_parts(1, 1).unwrap();
            let scope = FileScope::Client(model_key);
            let stdout = unsafe { insert_stream(core, scope, 1) };
            let stderr = unsafe { insert_stream(core, scope, 2) };
            let mut storage = printable_client(core, model_key);
            let c = storage.as_mut_ptr();
            let text = b"hello\xff\0";

            unsafe {
                file_print_fmt(c, |message| {
                    message.bytes(c_string_bytes(text));
                    message.bytes(b"\n");
                });
                file_error_fmt(c, |message| {
                    message.bytes(c_string_bytes(text));
                    message.bytes(b"\n");
                });
            }

            assert_eq!(unsafe { queued_bytes(core, stdout) }, b"hello\xff\n");
            assert_eq!(unsafe { queued_bytes(core, stderr) }, b"hello\xff\n");
        }

        /// Formatted messages end at the first NUL, the way `xvasprintf` produced a C
        /// string. `file_print_buffer` keeps the raw length, including embedded NULs.
        #[test]
        fn formatted_messages_truncate_at_nul_while_print_buffer_keeps_it() {
            let owner = Box::new(CoreState::new());
            let core = owner.handle();
            let model_key = ClientKey::from_parts(1, 1).unwrap();
            let scope = FileScope::Client(model_key);
            let formatted = unsafe { insert_stream(core, scope, 1) };
            let mut storage = printable_client(core, model_key);
            let c = storage.as_mut_ptr();

            unsafe {
                file_print_fmt(c, |message| {
                    message.bytes(b"head");
                    message.narrow_char(0);
                    message.bytes(b"tail\n");
                });
            }
            assert_eq!(unsafe { queued_bytes(core, formatted) }, b"head");

            let raw = b"head\0tail";
            unsafe {
                file_drain(
                    &mut file_pointer(core, formatted)
                        .unwrap()
                        .state
                        .buffer,
                    4,
                );
                file_print_buffer(c, raw);
            }
            assert_eq!(unsafe { queued_bytes(core, formatted) }, raw);
        }

        /// Shutdown is checked after formatting, matching the C path: the builder still
        /// runs, but nothing is enqueued.
        #[test]
        fn shutdown_formats_then_drops_the_message() {
            let owner = Box::new(CoreState::new());
            let core = owner.handle();
            let model_key = ClientKey::from_parts(1, 1).unwrap();
            let scope = FileScope::Client(model_key);
            let stdout = unsafe { insert_stream(core, scope, 1) };
            let mut storage = printable_client(core, model_key);
            let c = storage.as_mut_ptr();
            let ran = Cell::new(false);

            unsafe {
                core.begin_shutdown();
                file_print_fmt(c, |message| {
                    ran.set(true);
                    message.bytes(b"hello\n");
                });
            }

            assert!(ran.get());
            assert!(unsafe { queued_bytes(core, stdout) }.is_empty());
        }
    }
}
