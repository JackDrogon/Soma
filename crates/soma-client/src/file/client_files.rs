use std::ffi::OsStr;
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::{fs, mem};

use bstr::BString;
use rustix::fs::OFlags;
use rustix::io as rustix_io;
use soma_kernel::client_flags::ClientFlags;
use soma_kernel::model_key;
use soma_kernel::model_key::{ClientFileKey, ClientKey};
use soma_runtime::flow::write_protocol::ResourceEpoch;
use soma_text::c_string::c_string_bytes;
use soma_tmux_ipc::message;
use soma_tmux_ipc::outgoing::Outgoing;
use soma_tmux_transport::peer_sender::PeerSender;

use super::client_file::{ClientFile, FileCompletionState, FileContinuation, FileTerminalCallback};
use super::client_file_io::ClientFileIo;
use super::client_file_owners::ClientFileOwners;
use super::client_file_registry::FileScope;
use super::file_protocol::{STDERR_FD, STDIN_FD, STDOUT_FD, file_append, file_drain};
use super::file_stream::FileStream;
use crate::client_borrow::ClientBorrow;
use crate::client_view::server_client_get_cwd;

/// Persistent command-output stream selector, using fixed stdout/stderr wire
/// numbers rather than taking ownership of the corresponding descriptors.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(i32)]
pub enum FileOutput {
    /// Selects the client's standard-output stream, wire descriptor 1.
    Stdout = STDOUT_FD,
    /// Selects the client's standard-error stream, wire descriptor 2.
    Stderr = STDERR_FD,
}

/// Selects how a file write treats existing contents, independently of OS flags.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FileWriteMode {
    /// Keeps existing contents and writes new bytes at the end.
    Append,
    /// Discards existing contents before writing new bytes.
    Truncate,
}

/// An internal send rejection; file completion supplies the protocol's errno instead of reporting it.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct FileSendFailed;

/// File operations over one role core, without holding a registry borrow across effects.
#[derive(Clone, Copy)]
pub struct ClientFiles<'a> {
    borrow: ClientBorrow<'a>,
    owners: &'a ClientFileOwners,
}

/// Admission preserves synchronous shutdown refusal and the remote-read cancellation boundary.
pub enum FileAdmission {
    /// Shutdown rejected the request synchronously without registering a transfer.
    Refused {
        /// Path supplied with the rejected request.
        path: BString,
        /// Failure to deliver immediately to the requesting operation.
        error: io::Error,
    },
    /// A registered transfer now owns the request's lifetime.
    Admitted {
        /// Registry identity used for subsequent delivery and completion.
        file: ClientFileKey,
        /// Whether the caller may cancel this remote read while it is pending.
        cancellable: bool,
    },
}

/// Buffered input moved out of file storage for one synchronous business delivery.
pub struct FileData {
    /// Transfer whose buffer was taken for delivery and must be restored afterward.
    pub file: ClientFileKey,
    /// Client retained by the transfer, absent for local role-owned operations.
    pub client: Option<ClientKey>,
    /// Pending raw input moved out of storage until consumption is reported.
    pub bytes: Vec<u8>,
}

/// Terminal payload and delivery policy sampled before business code can re-enter.
pub struct FileCompletion {
    client: Option<ClientKey>,
    continuation: bool,
    event: Option<FileCompletionEvent>,
    // Suppressed payloads and failed reads' bytes still live through file release, as before.
    _retained: (BString, Vec<u8>, Option<io::Error>),
}

impl FileCompletion {
    /// Returns the client retained through terminal delivery.
    pub fn client(&self) -> Option<ClientKey> {
        self.client
    }

    /// Reports whether terminal delivery owns a business continuation.
    pub fn continuation(&self) -> bool {
        self.continuation
    }

    /// Borrows the event while its payload remains alive through file release.
    pub fn event_mut(&mut self) -> &mut Option<FileCompletionEvent> {
        &mut self.event
    }
}

/// Owned terminal event; silent and disallowed callbacks have no event.
pub enum FileCompletionEvent {
    /// Reports the terminal result with owned data that outlives registry removal.
    Done {
        /// Raw path retained for reporting the completed operation.
        path: BString,
        /// Completed bytes on success, or the first recorded I/O error.
        result: io::Result<Vec<u8>>,
    },
    /// Requests a write-completion check without a terminal payload.
    WriteProgress,
}

/// Applies `file_fire_done_cb()` eligibility: explicitly closed or local
/// streams still complete, but a dead client's otherwise open stream is silent.
fn file_callback_allowed(closed: bool, client_flags: Option<ClientFlags>) -> bool {
    closed || client_flags.is_none() || client_flags.is_some_and(|flags| !flags.intersects(ClientFlags::DEAD))
}

/// Performs `file_write()`'s local path write with create mode 0666, subject
/// to umask. Open errno is preserved; write failures are reported as EIO.
fn write_local_file(path: &[u8], mode: FileWriteMode, bytes: &[u8]) -> io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options
        .write(true)
        .create(true);
    match mode {
        FileWriteMode::Append => options.append(true),
        FileWriteMode::Truncate => options.truncate(true),
    };
    let mut file = options.open(OsStr::from_bytes(path))?;
    file.write_all(bytes)
        .map_err(|_| io::Error::from(rustix_io::Errno::IO))
}

/// Reads `file_read()`'s local path in 8192-byte chunks, stopping at the first
/// short read. Returns owned bytes, preserving open/read errors and the empty
/// buffer allocation convention; the descriptor closes on return.
fn read_local_file(path: &[u8]) -> io::Result<Vec<u8>> {
    let mut file = fs::File::open(OsStr::from_bytes(path))?;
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

impl<'a> ClientFiles<'a> {
    /// Binds file orchestration to the borrowed role core; it neither holds a
    /// registry borrow nor retains a client or stream.
    pub fn new(borrow: ClientBorrow<'a>) -> Self {
        Self {
            borrow,
            owners: borrow.files(),
        }
    }

    /// Snapshots the registered streams in one scope before callbacks can change them.
    pub fn keys(&self, scope: FileScope) -> Vec<ClientFileKey> {
        self.owners
            .with_registry(|registry| {
                registry
                    .client_file_keys(scope)
                    .collect()
            })
    }

    /// Queues a terminal result for deferred delivery, preserving the first completion.
    pub fn fire_done(&self, key: ClientFileKey, result: io::Result<()>) -> bool {
        self.request_completion(key, result, FileTerminalCallback::Done)
    }

    /// Returns buffered bytes, or zero once the stream has been removed.
    pub fn pending_bytes(&self, key: ClientFileKey) -> usize {
        self.owners
            .with_registry(|registry| {
                registry
                    .client_file(key)
                    .map_or(0, |file| {
                        file.state()
                            .buffer()
                            .len()
                    })
            })
    }

    /// Whether a scope still has bytes waiting for pollable output.
    pub fn write_left(&self, scope: FileScope) -> bool {
        self.owners
            .with_registry(|registry| {
                registry
                    .client_file_keys(scope)
                    .any(|key| {
                        registry.client_file(key).is_some_and(|file| matches!(
                        file.state().io(), Some(ClientFileIo::PollableWrite { unwritten, .. }) if *unwritten != 0
                    ))
                    })
            })
    }

    /// Whether every stream in a scope is an open write with all accepted bytes written, so ending the
    /// process loses no output and abandons no transfer.
    pub fn only_idle_writes(&self, scope: FileScope) -> bool {
        self.owners
            .with_registry(|registry| {
                registry
                    .client_file_keys(scope)
                    .all(|key| {
                        let Some(file) = registry.client_file(key) else {
                            return false;
                        };
                        let state = file.state();
                        let idle_io = match state.io() {
                            Some(ClientFileIo::PollableWrite {
                                unwritten,
                                close_requested,
                                ..
                            }) => *unwritten == 0 && !close_requested,
                            Some(ClientFileIo::ImmediateWrite {
                                pending,
                                close_requested,
                                ..
                            }) => pending.is_empty() && !close_requested,
                            _ => false,
                        };
                        // Closing, failed or finishing streams still owe the server a completion.
                        let open = !state.closed()
                            && matches!(state.completion(), FileCompletionState::Open)
                            && state
                                .error()
                                .is_none()
                            && !state.transport_done_pending();
                        idle_io
                            && open
                            && state
                                .buffer()
                                .is_empty()
                    })
            })
    }

    /// Sends a peer message only after the file borrow has ended.
    pub(super) fn send(&self, key: ClientFileKey, message: &Outgoing) -> Result<(), FileSendFailed> {
        self.owners
            .with_peer(key, |peer| {
                let Some(peer) = peer else {
                    return Err(FileSendFailed);
                };
                peer.send(message, None)
                    .map_err(|_| FileSendFailed)
            })
    }

    /// Resolves a stream only within its role or client scope.
    pub(super) fn key_for_stream(&self, scope: FileScope, stream: FileStream) -> Option<ClientFileKey> {
        self.owners
            .with_registry(|registry| registry.client_file_key(scope, stream.into_inner()))
    }

    /// Pumps pending chunks without holding the registry across I/O.
    pub(super) fn flush_pollable_write(&self, key: ClientFileKey) {
        let Some(error) = self
            .owners
            .with_client_file_io(key, ClientFileIo::flush_pollable_write)
        else {
            return;
        };
        if let Err(error) = error {
            self.owners
                .with_client_file(key, |file| file.record_error(error));
        }
    }

    /// Snapshots client flags before a file operation can call back or send messages.
    pub(super) fn client_flags(&self, client: Option<ClientKey>) -> Option<ClientFlags> {
        self.borrow
            .with_clients(|clients| {
                Some(
                    clients
                        .client(client?)?
                        .flags(),
                )
            })
    }

    /// Resolves raw C-string paths using `file_get_path()` rules: expand only
    /// `~/`, keep absolute paths, otherwise prefix the client's resolved cwd.
    /// Missing home expands to empty bytes; no filesystem canonicalization runs.
    fn resolve_path(&self, client: Option<ClientKey>, file: &[u8]) -> BString {
        let file = c_string_bytes(file);
        let path = if file.starts_with(b"~/") {
            let home = self
                .borrow
                .home()
                .get()
                .unwrap_or_default();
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
        let cwd = server_client_get_cwd(self.borrow, client, None);
        let mut full_path = cwd
            .as_slice()
            .to_vec();
        full_path.push(b'/');
        full_path.extend_from_slice(&path);
        BString::from(full_path)
    }

    /// Registers a role-owned stream received from a peer.
    pub(super) fn create_with_peer(
        &self,
        peer: Option<PeerSender>,
        stream: FileStream,
        continuation: bool,
    ) -> ClientFileKey {
        assert!(
            !self
                .borrow
                .mux()
                .pending_work()
                .is_shutting_down(),
            "client file admitted during shutdown"
        );
        let file = ClientFile::new(None, peer, stream, continuation);
        self.owners
            .with_registry_mut(|registry| {
                registry.try_insert_client_file(FileScope::Role, stream.into_inner(), file)
            })
            .unwrap_or_else(|file| {
                drop(file);
                soma_platform::fatalx!("failed to register client file")
            })
    }

    /// Ports `file_create_with_client()`: attached/no-client operations belong
    /// to the role, remote operations to the client's scope and retain its pin.
    /// Admission requires an open role and unique stream; publication precedes
    /// pinning and no callbacks run while storage is borrowed.
    pub(super) fn create_with_client(
        &self,
        client: Option<ClientKey>,
        stream: FileStream,
        continuation: bool,
    ) -> ClientFileKey {
        assert!(
            !self
                .borrow
                .mux()
                .pending_work()
                .is_shutting_down(),
            "client file admitted during shutdown"
        );
        let (client, peer) = self
            .borrow
            .with_clients(|clients| {
                let Some(key) = client else { return (None, None) };
                let client = clients
                    .client(key)
                    .expect("file client disappeared");
                if client
                    .flags()
                    .contains(ClientFlags::ATTACHED)
                {
                    return (None, None);
                }
                (Some(key), client.peer_sender())
            });
        let scope = client.map_or(FileScope::Role, FileScope::Client);
        let file = ClientFile::new(client, peer, stream, continuation);
        let key = self
            .owners
            .with_registry_mut(|registry| registry.try_insert_client_file(scope, stream.into_inner(), file))
            .unwrap_or_else(|file| {
                drop(file);
                soma_platform::fatalx!("failed to register client file")
            });
        if let Some(client) = client {
            self.borrow
                .with_clients_mut(|clients| clients.pin_client(client))
                .unwrap_or_else(|_| soma_platform::fatalx!("failed to pin client"));
        }
        key
    }

    /// Commits one terminal result before any callback can re-enter the file registry.
    pub(super) fn request_completion(
        &self,
        key: ClientFileKey,
        result: io::Result<()>,
        callback: FileTerminalCallback,
    ) -> bool {
        let queued = self
            .owners
            .with_client_file(key, |file| {
                if !matches!(
                    file.state()
                        .completion(),
                    FileCompletionState::Open
                ) {
                    return false;
                }
                if let Err(error) = result {
                    file.record_error(error);
                }
                file.state_mut()
                    .set_completion(FileCompletionState::Queued(callback));
                true
            });
        if queued != Some(true) {
            return false;
        }
        self.owners
            .enqueue_done(
                key,
                self.borrow
                    .mux()
                    .pending_work(),
            );
        true
    }

    /// Marks terminal delivery before moving its payload out and sampling callback eligibility.
    pub fn begin_completion(&self, key: ClientFileKey) -> Option<FileCompletion> {
        let (terminal, error, client_key, closed, continuation, path, bytes) = self
            .owners
            .with_client_file(key, |file| {
                let terminal = match file
                    .state()
                    .completion()
                {
                    FileCompletionState::Queued(terminal) => terminal,
                    FileCompletionState::Open
                    | FileCompletionState::Delivered {
                        ..
                    } => return None,
                };
                // Keep the failure gate visible to re-entry after the owned error moves to the callback.
                let failed = file
                    .state()
                    .error()
                    .is_some();
                file.state_mut()
                    .set_completion(FileCompletionState::Delivered {
                        failed,
                    });
                Some((
                    terminal,
                    file.state_mut()
                        .take_error(),
                    file.client(),
                    file.state()
                        .closed(),
                    file.state_mut()
                        .continuation_mut()
                        .begin(),
                    file.path()
                        .clone(),
                    file.state_mut()
                        .take_buffer(),
                ))
            })
            .flatten()?;
        let client_flags = self.client_flags(client_key);
        let mut retained = (path, bytes, error);
        let event = if continuation {
            match terminal {
                FileTerminalCallback::Done if file_callback_allowed(closed, client_flags) => {
                    let result = match retained
                        .2
                        .take()
                    {
                        Some(error) => Err(error),
                        None => Ok(mem::take(&mut retained.1)),
                    };
                    let path = mem::take(&mut retained.0);
                    Some(FileCompletionEvent::Done {
                        path,
                        result,
                    })
                }
                FileTerminalCallback::Check => Some(FileCompletionEvent::WriteProgress),
                FileTerminalCallback::Done | FileTerminalCallback::Silent => None,
            }
        } else {
            None
        };
        Some(FileCompletion {
            client: client_key,
            continuation,
            event,
            _retained: retained,
        })
    }

    /// Removes file storage before releasing its client pin and dropping the removed record.
    pub fn finish_completion(&self, key: ClientFileKey) {
        let file = self
            .owners
            .with_registry_mut(|registry| registry.remove_client_file(key))
            .expect("delivered client file disappeared");
        if let Some(client_key) = file.client() {
            self.borrow
                .pins()
                .release(model_key::ClientPin::new(client_key));
        }
        drop(file);
    }

    /// Takes one available continuation and its bytes without holding storage across delivery.
    pub fn begin_read(&self, key: ClientFileKey) -> Option<FileData> {
        let (client, bytes) = self
            .owners
            .with_client_file(key, |file| {
                if !file
                    .state_mut()
                    .continuation_mut()
                    .begin()
                {
                    return None;
                }
                Some((
                    file.client(),
                    file.state_mut()
                        .take_buffer(),
                ))
            })
            .flatten()?;
        Some(FileData {
            file: key,
            client,
            bytes,
        })
    }

    /// Restores the unconsumed buffer and continuation after synchronous business delivery.
    pub fn finish_read(&self, key: ClientFileKey, mut bytes: Vec<u8>, consumed: usize) -> bool {
        file_drain(&mut bytes, consumed);
        self.owners
            .with_client_file(key, |file| {
                file.state_mut()
                    .set_buffer(bytes);
                file.state_mut()
                    .set_continuation(FileContinuation::Idle);
            })
            .is_some()
    }

    /// Accounts for written bytes, takes the continuation, then flushes outside the file borrow.
    pub fn begin_write_progress(&self, key: ClientFileKey, bytes: usize) -> bool {
        let available = self
            .owners
            .with_client_file(key, |file| {
                if let Some(ClientFileIo::PollableWrite {
                    unwritten,
                    ..
                }) = file
                    .state_mut()
                    .io_mut()
                {
                    *unwritten -= bytes;
                }
                file.state_mut()
                    .continuation_mut()
                    .begin()
            })
            == Some(true);
        self.flush_pollable_write(key);
        available
    }

    /// Restores write-progress availability only after business delivery has finished.
    pub fn finish_write_progress(&self, key: ClientFileKey) -> bool {
        self.owners
            .with_client_file(key, |file| {
                file.state_mut()
                    .set_continuation(FileContinuation::Idle)
            })
            .is_some()
    }

    /// Pushes buffered writes in protocol-sized chunks and retains any unsent remainder.
    pub(super) fn push(&self, key: ClientFileKey) {
        let Some((stream, client, mut bytes)) = self
            .owners
            .with_client_file(key, |file| {
                (
                    file.stream(),
                    file.client(),
                    file.state_mut()
                        .take_buffer(),
                )
            })
        else {
            return;
        };
        let chunk_limit = message::file::MAX_DATA_LEN;
        let sent = self
            .owners
            .with_peer(key, |peer| {
                let Some(peer) = peer else {
                    return 0;
                };
                let mut sent = 0;
                while sent < bytes.len() {
                    let end = (sent + chunk_limit).min(bytes.len());
                    let message = message::file::WriteData {
                        stream: stream.into_inner(),
                        data: &bytes[sent..end],
                    }
                    .encode();
                    if peer
                        .send(&message, None)
                        .is_err()
                    {
                        break;
                    }
                    let length = end - sent;
                    sent = end;
                    soma_platform::log_debug!("file {stream} sent {length}, left {}", bytes.len() - sent);
                }
                sent
            });
        file_drain(&mut bytes, sent);
        let pending = !bytes.is_empty();
        self.owners
            .with_client_file(key, |file| {
                file.state_mut()
                    .set_buffer(bytes);
                if pending {
                    file.state_mut()
                        .set_push_pending(true);
                }
            });
        if !pending && stream.into_inner() > STDERR_FD {
            let message = message::file::WriteClose {
                stream: stream.into_inner(),
            }
            .encode();
            let _ = self.send(key, &message);
            if !self
                .client_flags(client)
                .is_some_and(|flags| flags.intersects(ClientFlags::WRITE_ACK))
            {
                self.request_completion(key, Ok(()), FileTerminalCallback::Done);
            }
        }
    }

    /// Runs the pending peer-write phase of a driver turn without retaining a file borrow.
    pub(super) fn retry_pending_pushes(&self) {
        let keys = self
            .owners
            .with_registry(|registry| {
                registry
                    .client_file_keys_all()
                    .collect::<Vec<_>>()
            });
        for key in keys {
            let Some(client) = self
                .owners
                .with_client_file(key, |file| {
                    if !file
                        .state()
                        .push_pending()
                    {
                        return None;
                    }
                    file.state_mut()
                        .set_push_pending(false);
                    Some(file.client())
                })
                .flatten()
            else {
                continue;
            };
            if self
                .client_flags(client)
                .is_none_or(|flags| !flags.intersects(ClientFlags::DEAD))
            {
                self.push(key);
            }
        }
    }

    /// Finishes shutdown admission for a stream with no I/O resource to retire.
    pub(super) fn shutdown_without_io(&self, key: ClientFileKey) {
        if self
            .owners
            .with_client_file(key, |file| {
                file.state_mut()
                    .set_closed(true);
                file.state_mut()
                    .set_shutdown_requested(true);
            })
            .is_none()
        {
            return;
        }
        self.request_completion(key, Err(io::Error::from(rustix_io::Errno::INTR)), FileTerminalCallback::Done);
    }

    /// Resolves driver events by epoch so a reused stream cannot receive stale transport events.
    pub fn key_for_source(&self, source: ResourceEpoch) -> Option<ClientFileKey> {
        self.owners
            .with_registry(|registry| {
                registry
                    .client_file_keys_all()
                    .find(|key| {
                        let file = registry
                            .client_file(*key)
                            .expect("iterated client file disappeared");
                        match file
                            .state()
                            .io()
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

    /// Forwards a transport chunk to its peer after releasing the file borrow.
    pub fn forward_read(&self, key: ClientFileKey, bytes: &[u8]) {
        let Some(stream) = self
            .owners
            .with_client_file(key, |file| file.stream())
        else {
            return;
        };
        self.owners
            .with_peer(key, |peer| stream.send_read(peer, bytes));
    }

    /// Records transport completion; resource retirement still precedes terminal delivery.
    pub fn transport_done(&self, key: ClientFileKey, result: io::Result<()>) {
        self.owners
            .with_client_file(key, |file| {
                if let Err(error) = result {
                    file.record_error(error);
                }
                file.state_mut()
                    .set_transport_done_pending(true);
            });
    }

    /// Starts a write using client identity, with no client borrow held across completion or transport.
    /// Port of `file_write()`. Attached/no-client paths use local I/O; others
    /// send MSG_WRITE_OPEN. `-` selects remote stdout only for non-control,
    /// unattached clients. Completion reports open/write, BADF, TOOBIG or send
    /// errors; shutdown reports INTR immediately, other results are deferred.
    /// `mode` applies equally to local writes and remote file-open requests.
    pub fn write(
        &self,
        client: Option<ClientKey>,
        path: &[u8],
        mode: FileWriteMode,
        bytes: &[u8],
        continuation: bool,
    ) -> FileAdmission {
        let path = c_string_bytes(path);
        if self
            .borrow
            .mux()
            .pending_work()
            .is_shutting_down()
        {
            return FileAdmission::Refused {
                path: path.into(),
                error: rustix_io::Errno::INTR.into(),
            };
        }
        let stream = FileStream::new(
            self.owners
                .allocate_file_stream()
                .unwrap_or_else(|_| soma_platform::fatalx!("file stream exhausted")),
        );
        let key = self.create_with_client(client, stream, continuation);
        let admitted = FileAdmission::Admitted {
            file: key,
            cancellable: false,
        };
        let path = if path == b"-" {
            BString::from("-")
        } else {
            self.resolve_path(client, path)
        };
        let client_flags = self.client_flags(client);
        let local = client_flags.is_none_or(|flags| flags.intersects(ClientFlags::ATTACHED));
        self.owners
            .with_client_file(key, |file| file.set_path(path.clone()));
        if path != b"-" && local {
            self.request_completion(key, write_local_file(&path, mode, bytes), FileTerminalCallback::Done);
            return admitted;
        }
        if path == b"-"
            && client_flags.is_none_or(|flags| flags.intersects(ClientFlags::ATTACHED | ClientFlags::CONTROL))
        {
            self.request_completion(
                key,
                Err(io::Error::from(rustix_io::Errno::BADF)),
                FileTerminalCallback::Done,
            );
            return admitted;
        }
        self.owners
            .with_client_file(key, |file| file.append_bytes(bytes))
            .expect("created client file disappeared");
        let descriptor = if path == b"-" { STDOUT_FD } else { -1 };
        // The private wire protocol carries OS flags; callers only choose the write behavior.
        let flags = match mode {
            FileWriteMode::Append => OFlags::APPEND,
            FileWriteMode::Truncate => OFlags::TRUNC,
        };
        let message = message::file::WriteOpen {
            stream: stream.into_inner(),
            fd: descriptor,
            flags: flags.bits() as i32,
            path: Some(&path),
        }
        .encode();
        let result = if !message.fits() {
            Err(io::Error::from(rustix_io::Errno::TOOBIG))
        } else {
            self.send(key, &message)
                .map_err(|_| io::Error::from(rustix_io::Errno::INVAL))
        };
        if let Err(error) = result {
            self.request_completion(key, Err(error), FileTerminalCallback::Done);
        }
        admitted
    }

    /// Starts a read using client identity; local completion remains deferred and peer streams retain their client.
    /// Port of `file_read()`. `-` selects remote stdin only for a non-control,
    /// unattached client. The cancellation flag is set only after remote open is
    /// accepted; local completion and admission errors are not cancellable. Shutdown
    /// returns INTR for immediate delivery by the caller without admitting a stream.
    pub fn read(&self, client: Option<ClientKey>, path: &[u8], continuation: bool) -> FileAdmission {
        let path = c_string_bytes(path);
        if self
            .borrow
            .mux()
            .pending_work()
            .is_shutting_down()
        {
            return FileAdmission::Refused {
                path: path.into(),
                error: rustix_io::Errno::INTR.into(),
            };
        }
        let stream = FileStream::new(
            self.owners
                .allocate_file_stream()
                .unwrap_or_else(|_| soma_platform::fatalx!("file stream exhausted")),
        );
        let key = self.create_with_client(client, stream, continuation);
        let admitted = FileAdmission::Admitted {
            file: key,
            cancellable: false,
        };
        let path = if path == b"-" {
            BString::from("-")
        } else {
            self.resolve_path(client, path)
        };
        let client_flags = self.client_flags(client);
        let local = client_flags.is_none_or(|flags| flags.intersects(ClientFlags::ATTACHED));
        self.owners
            .with_client_file(key, |file| file.set_path(path.clone()));
        if path != b"-" && local {
            let result = match read_local_file(&path) {
                Ok(bytes) => {
                    self.owners
                        .with_client_file(key, |file| {
                            file.state_mut()
                                .set_buffer(bytes)
                        });
                    Ok(())
                }
                Err(error) => Err(error),
            };
            self.request_completion(key, result, FileTerminalCallback::Done);
            return admitted;
        }
        if path == b"-"
            && client_flags.is_none_or(|flags| flags.intersects(ClientFlags::ATTACHED | ClientFlags::CONTROL))
        {
            self.request_completion(
                key,
                Err(io::Error::from(rustix_io::Errno::BADF)),
                FileTerminalCallback::Done,
            );
            return admitted;
        }
        let descriptor = if path == b"-" { STDIN_FD } else { -1 };
        let message = message::file::ReadOpen {
            stream: stream.into_inner(),
            fd: descriptor,
            path: Some(&path),
        }
        .encode();
        let result = if !message.fits() {
            Err(io::Error::from(rustix_io::Errno::TOOBIG))
        } else {
            self.send(key, &message)
                .map_err(|_| io::Error::from(rustix_io::Errno::INVAL))
        };
        if let Err(error) = result {
            self.request_completion(key, Err(error), FileTerminalCallback::Done);
            return admitted;
        }
        FileAdmission::Admitted {
            file: key,
            cancellable: true,
        }
    }

    /// Closes a read stream before sending cancellation, allowing callback re-entry.
    pub fn cancel(&self, key: ClientFileKey) {
        let Some(stream) = self
            .owners
            .with_client_file(key, |file| {
                if file
                    .state()
                    .closed()
                {
                    return None;
                }
                file.state_mut()
                    .set_closed(true);
                Some(file.stream())
            })
            .flatten()
        else {
            return;
        };
        soma_platform::log_debug!("read cancel file {stream}");
        let message = message::file::ReadCancel {
            stream: stream.into_inner(),
        }
        .encode();
        let _ = self.send(key, &message);
    }

    /// Appends raw stdout/stderr bytes to a persistent client-scoped stream,
    /// reusing an open stream or sending MSG_WRITE_OPEN before the first push.
    /// The caller must select a printable unattached client; shutdown is a no-op.
    /// Ports the stream setup shared by `file_print_buffer()` and `file_error()`.
    pub fn print_file_bytes(&self, client_key: ClientKey, output: FileOutput, bytes: &[u8]) {
        let fd = output as i32;
        let stream = FileStream::new(fd);
        if self
            .borrow
            .mux()
            .pending_work()
            .is_shutting_down()
        {
            return;
        }
        let scope = FileScope::Client(client_key);
        if let Some(key) = self.key_for_stream(scope, stream) {
            self.owners
                .with_client_file(key, |file| file.append_bytes(bytes))
                .expect("indexed client file disappeared");
            self.push(key);
            return;
        }
        let key = self.create_with_client(Some(client_key), stream, false);
        self.owners
            .with_client_file(key, |file| {
                file.set_path(BString::from("-"));
                file.append_bytes(bytes);
            })
            .expect("created client file disappeared");
        let message = message::file::WriteOpen {
            stream: stream.into_inner(),
            fd,
            flags: 0,
            path: None,
        }
        .encode();
        let _ = self.send(key, &message);
    }

    /// Client files: buffered bytes and immediate pending writes.
    #[cfg(soma_internal_resource_probe)]
    pub const CENSUS_FAMILY: soma_runtime::census::resource_census::OwnerFamily =
        soma_runtime::census::resource_census::OwnerFamily::new("file");

    /// Counts only bytes still owned by files, not chunks already handed to channels or tasks.
    /// `unwritten` spans all those stages and would count the same chunk more than once.
    /// Descriptors and tasks belong to the resource table.
    #[cfg(soma_internal_resource_probe)]
    pub fn census_client_files(&self, census: &mut soma_runtime::census::resource_census::ResourceCensus) {
        // Step 1: count file-owned buffers without counting chunks transferred to tasks or channels.
        self.owners
            .with_registry(|registry| {
                let keys: Vec<_> = registry
                    .client_file_keys_all()
                    .collect();
                for key in keys {
                    let Some(file) = registry.client_file(key) else {
                        continue;
                    };
                    Self::census_file(file, census);
                }
            });
        // Step 2: mark coverage only after every registered file has been visited.
        census.cover(Self::CENSUS_FAMILY);
    }

    /// Counts one file's retained input and immediate/backlog output, excluding in-transit chunks.
    /// The caller holds the file registry's read borrow; this probe never invokes callbacks.
    #[cfg(soma_internal_resource_probe)]
    fn census_file(file: &ClientFile, census: &mut soma_runtime::census::resource_census::ResourceCensus) {
        census.add_payload(
            file.state()
                .buffer()
                .len(),
            file.state()
                .buffer()
                .capacity(),
        );
        match file
            .state()
            .io()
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::ClientFixture;

    mod wire {
        use std::io::{ErrorKind, Read};
        use std::os::unix::net::UnixStream;
        use std::time::Duration;

        use soma_test_harness::local_runtime::run_local;
        use soma_tmux_ipc::frame::WIRE_HEADER_LEN;
        use soma_tmux_ipc::message;
        use soma_tmux_ipc::message_type::MessageType;

        use super::{ClientFiles, ClientFixture, FileAdmission, FileStream};
        use crate::client::Client;
        use crate::client_view::ClientView;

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

        /// Buffered output splits at the wire limit and closes only after both data frames.
        #[test]
        fn push_frames_split_at_the_data_limit_before_close() {
            use tokio::time;
            run_local(|| async {
                // Given
                let mut fixture = ClientFixture::new();
                let (clients, transport) = fixture.split();
                let (socket, mut peer) = UnixStream::pair().unwrap();
                peer.set_nonblocking(true)
                    .unwrap();
                let client = transport.connect(clients, socket.into());
                let sender = ClientView::new(clients, client)
                    .read(Client::peer_sender)
                    .unwrap();
                let files = ClientFiles::new(clients);
                let key = files.create_with_client(Some(client), FileStream::new(23), false);
                assert_eq!(message::file::MAX_DATA_LEN, 16_364);
                let mut bytes = vec![0xff; 16_365];
                bytes[0] = 0;
                bytes[16_364] = 0x7f;
                clients
                    .files()
                    .with_client_file(key, |file| file.append_bytes(&bytes));

                // When
                files.push(key);
                time::timeout(Duration::from_secs(2), transport.flush_outbound(sender.id()))
                    .await
                    .unwrap()
                    .unwrap();

                // Then
                let mut first = 23_i32
                    .to_ne_bytes()
                    .to_vec();
                first.extend_from_slice(&bytes[..16_364]);
                let last = [
                    23_i32
                        .to_ne_bytes()
                        .as_slice(),
                    &[0x7f],
                ]
                .concat();
                assert_eq!(read_file_frame(&mut peer), (u32::from(MessageType::MSG_WRITE), first));
                assert_eq!(read_file_frame(&mut peer), (u32::from(MessageType::MSG_WRITE), last));
                assert_eq!(
                    read_file_frame(&mut peer),
                    (
                        u32::from(MessageType::MSG_WRITE_CLOSE),
                        23_i32
                            .to_ne_bytes()
                            .to_vec()
                    )
                );
                assert_eq!(
                    peer.read(&mut [0])
                        .unwrap_err()
                        .kind(),
                    ErrorKind::WouldBlock
                );
                assert_eq!(files.pending_bytes(key), 0);
            })
            .unwrap();
        }

        /// Remote read requests retain their descriptor/path bytes and cancellation retains their stream.
        #[test]
        fn read_open_and_cancel_frames_preserve_the_request() {
            use tokio::time;
            run_local(|| async {
                // Given
                let mut fixture = ClientFixture::new();
                let (clients, transport) = fixture.split();
                let (socket, mut peer) = UnixStream::pair().unwrap();
                peer.set_nonblocking(true)
                    .unwrap();
                let client = transport.connect(clients, socket.into());
                let sender = ClientView::new(clients, client)
                    .read(Client::peer_sender)
                    .unwrap();
                let files = ClientFiles::new(clients);
                let cases: &[(i32, i32, &[u8], &[u8])] =
                    &[(3, 0, b"-\0tail", b"-\0"), (4, -1, b"/raw-\xff\0tail", b"/raw-\xff\0")];
                for &(stream, descriptor, path, wire_path) in cases {
                    // When
                    let FileAdmission::Admitted {
                        file,
                        cancellable,
                    } = files.read(Some(client), path, false)
                    else {
                        panic!("remote read was refused");
                    };
                    assert!(cancellable);
                    files.cancel(file);
                    files.cancel(file);
                    time::timeout(Duration::from_secs(2), transport.flush_outbound(sender.id()))
                        .await
                        .unwrap()
                        .unwrap();

                    // Then
                    let mut expected = [stream.to_ne_bytes(), descriptor.to_ne_bytes()].concat();
                    expected.extend_from_slice(wire_path);
                    assert_eq!(read_file_frame(&mut peer), (u32::from(MessageType::MSG_READ_OPEN), expected));
                    assert_eq!(
                        read_file_frame(&mut peer),
                        (
                            u32::from(MessageType::MSG_READ_CANCEL),
                            stream
                                .to_ne_bytes()
                                .to_vec()
                        )
                    );
                    assert_eq!(
                        peer.read(&mut [0])
                            .unwrap_err()
                            .kind(),
                        ErrorKind::WouldBlock
                    );
                }
            })
            .unwrap();
        }
    }

    mod requests {
        use std::cell::Cell;

        use bstr::BStr;

        use super::{
            ClientFiles, ClientFixture, ClientFlags, FileAdmission, FileCompletionEvent, FileScope,
            FileWriteMode, io,
        };

        /// Given attached, control and ordinary clients without peers, when standard streams start, then scope and errors stay distinct.
        #[test]
        fn client_flags_preserve_file_scope_and_standard_stream_errors() {
            use rustix::io as rustix_io;
            // Given
            for flags in [ClientFlags::ATTACHED, ClientFlags::CONTROL, ClientFlags::empty()] {
                let fixture = ClientFixture::new();
                let clients = fixture.borrow();
                let key = fixture.client_with(b"file-client", flags, None);
                let role_scoped = flags.contains(ClientFlags::ATTACHED);
                let scope = if role_scoped {
                    FileScope::Role
                } else {
                    FileScope::Client(key)
                };
                let expected = if flags.intersects(ClientFlags::ATTACHED | ClientFlags::CONTROL) {
                    rustix_io::Errno::BADF.raw_os_error()
                } else {
                    rustix_io::Errno::INVAL.raw_os_error()
                };
                let calls = Cell::new(0);
                for write in [false, true] {
                    let files = ClientFiles::new(clients);

                    // When
                    let admission = if write {
                        files.write(Some(key), b"-\0tail", FileWriteMode::Truncate, b"bytes", true)
                    } else {
                        files.read(Some(key), b"-\0tail", true)
                    };
                    let FileAdmission::Admitted {
                        cancellable,
                        ..
                    } = admission
                    else {
                        panic!("standard stream was refused")
                    };
                    assert!(!cancellable);

                    // Then
                    let keys = files.keys(scope);
                    assert_eq!(keys.len(), 1, "flags {flags:?} changed file scope");
                    assert_eq!(
                        clients.with_clients(|clients| clients.client_pins(key)),
                        Some(if role_scoped { 1 } else { 2 })
                    );
                    let completion = files
                        .begin_completion(keys[0])
                        .expect("completion was not pending");
                    let FileCompletionEvent::Done {
                        path,
                        result,
                    } = completion
                        .event
                        .unwrap()
                    else {
                        panic!("unexpected file event")
                    };
                    assert_eq!(path.as_slice(), BStr::new(b"-"), "standard stream path changed");
                    assert_eq!(
                        result
                            .unwrap_err()
                            .raw_os_error(),
                        Some(expected),
                        "client flags {flags:?} changed the error"
                    );
                    assert_eq!(
                        completion
                            .client
                            .is_none(),
                        role_scoped,
                        "client flags {flags:?} changed ownership"
                    );
                    fixture
                        .mux()
                        .with_registry(|_| calls.set(calls.get() + 1));
                    clients
                        .files()
                        .with_registry(|_| ());
                    files.finish_completion(keys[0]);
                    assert_eq!(
                        clients.with_clients(|clients| clients.client_pins(key)),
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
            use rustix::io as rustix_io;
            // Given
            let fixture = ClientFixture::new();
            let calls = Cell::new(0);
            for write in [false, true] {
                let files = ClientFiles::new(fixture.borrow());

                // When
                let admission = if write {
                    files.write(None, b"-", FileWriteMode::Truncate, b"raw\0\xff", true)
                } else {
                    files.read(None, b"-", true)
                };
                let FileAdmission::Admitted {
                    cancellable,
                    ..
                } = admission
                else {
                    panic!("standard stream was refused")
                };
                assert!(!cancellable);

                // Then
                assert_eq!(calls.get(), usize::from(write), "completion ran synchronously");
                let keys = files.keys(FileScope::Role);
                assert_eq!(keys.len(), 1, "request was not admitted exactly once");
                let completion = files
                    .begin_completion(keys[0])
                    .expect("completion was not pending");
                let FileCompletionEvent::Done {
                    path,
                    result,
                } = completion
                    .event
                    .unwrap()
                else {
                    panic!("standard stream received a nonterminal event");
                };
                assert!(
                    completion
                        .client
                        .is_none(),
                    "role-scoped file acquired a client"
                );
                assert_eq!(path.as_slice(), BStr::new(b"-"), "standard stream path changed");
                assert_eq!(
                    result
                        .unwrap_err()
                        .raw_os_error(),
                    Some(rustix_io::Errno::BADF.raw_os_error()),
                    "standard stream error changed"
                );
                fixture
                    .mux()
                    .with_registry(|_| calls.set(calls.get() + 1));
                fixture
                    .borrow()
                    .files()
                    .with_registry(|_| ());
                files.finish_completion(keys[0]);
            }
            assert_eq!(calls.get(), 2, "read/write completion was not delivered once");
        }

        /// Given shutdown, when a file is requested, then EINTR is synchronous and its raw path stops at NUL.
        #[test]
        fn shutdown_rejects_reads_and_writes_before_allocating_a_stream() {
            // Given
            let fixture = ClientFixture::new();
            fixture
                .mux()
                .pending_work()
                .begin_shutdown();
            let clients = fixture.borrow();
            let calls = Cell::new(0);
            for write in [false, true] {
                let files = ClientFiles::new(clients);

                // When
                let admission = if write {
                    files.write(None, b"path-\xff\0tail", FileWriteMode::Truncate, b"bytes", true)
                } else {
                    files.read(None, b"path-\xff\0tail", true)
                };
                let FileAdmission::Refused {
                    path,
                    error,
                } = admission
                else {
                    panic!("shutdown received a nonterminal event");
                };
                assert_eq!(path.as_slice(), BStr::new(b"path-\xff"), "raw path changed");
                assert_eq!(error.kind(), io::ErrorKind::Interrupted, "shutdown error changed");
                fixture
                    .mux()
                    .with_registry(|_| calls.set(calls.get() + 1));
                clients
                    .files()
                    .with_registry(|_| ());

                // Then
                assert_eq!(calls.get(), usize::from(write) + 1, "shutdown completion was deferred");
                assert!(
                    ClientFiles::new(clients)
                        .keys(FileScope::Role)
                        .is_empty(),
                    "shutdown admitted a stream"
                );
            }
        }
    }

    mod peer_lookup {
        use soma_tmux_ipc::message;

        use super::{ClientFile, ClientFiles, ClientFixture, FileScope, FileSendFailed, FileStream};

        /// Given a file without a process or peer, when sent, then absence reaches the caller as an error.
        #[test]
        fn missing_peer_rejected() {
            // Given
            let fixture = ClientFixture::new();
            let key = fixture
                .borrow()
                .files()
                .with_registry_mut(|registry| {
                    registry
                        .try_insert_client_file(
                            FileScope::Role,
                            3,
                            ClientFile::new(None, None, FileStream::new(3), false),
                        )
                        .unwrap_or_else(|_| panic!("test file registry is full"))
                });

            // When / Then
            assert_eq!(
                ClientFiles::new(fixture.borrow()).send(
                    key,
                    &message::file::ReadCancel {
                        stream: 3
                    }
                    .encode()
                ),
                Err(FileSendFailed)
            );
        }
    }

    mod ownership {
        use std::cell::Cell;
        use std::rc::Rc;

        use bstr::BString;
        use rustix::io as rustix_io;

        use super::{
            ClientFileKey, ClientFiles, ClientFlags, FileCompletionEvent, FileStream, FileTerminalCallback,
            file_callback_allowed, io,
        };
        use crate::client_borrow::ClientBorrow;
        use crate::file::client_file::ClientFile;
        use crate::file::client_file_registry::FileScope;
        use crate::file::file_operations::file_read_data;
        use crate::file::file_protocol::file_drain;
        use crate::test_fixtures::ClientFixture;

        /// C file.c:156–179 leaves Data ungated, preserves consumed remainders, and allows closed DEAD streams' Done.
        #[test]
        fn real_client_callbacks_preserve_remainders_cancel_reentry_and_the_dead_gate() {
            use rustix::io as rustix_io;

            use crate::client;
            for (dead, cancel, expected_done) in [(false, false, 1), (true, false, 0), (true, true, 1)] {
                let fixture = ClientFixture::new();
                let clients = fixture.borrow();
                let client = fixture.client(b"file-callback");
                let data_calls = Cell::new(0);
                let done_calls = Cell::new(0);
                let files = ClientFiles::new(clients);
                let key = files.create_with_client(Some(client), FileStream::new(3), true);
                clients
                    .files()
                    .with_client_file(key, |file| file.append_bytes(b"raw\0\xff"));
                if dead {
                    crate::client_view::ClientView::new(clients, client).update(client::Client::mark_dead);
                }

                let data = files
                    .begin_read(key)
                    .unwrap();
                assert_eq!(data.client, Some(client));
                assert_eq!(files.keys(FileScope::Client(client)), [key]);
                assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(2));
                assert_eq!(data.bytes, b"raw\0\xff");
                data_calls.set(data_calls.get() + 1);
                assert!(
                    files
                        .begin_read(key)
                        .is_none(),
                    "nested data must stay in flight"
                );
                if cancel {
                    files.cancel(key);
                    files.cancel(key);
                }
                assert!(files.finish_read(key, data.bytes, 2));

                assert_eq!(data_calls.get(), 1);
                assert_eq!(files.pending_bytes(key), 3);
                assert_eq!(
                    clients
                        .files()
                        .with_client_file(key, |file| {
                            assert_eq!(
                                file.state()
                                    .buffer(),
                                b"w\0\xff"
                            );
                            file.state()
                                .closed()
                        }),
                    Some(cancel)
                );
                assert!(files.fire_done(key, Ok(())));
                assert!(!files.fire_done(key, Err(io::Error::from(rustix_io::Errno::IO))));
                let completion = files
                    .begin_completion(key)
                    .unwrap();
                if let Some(event) = completion.event {
                    assert_eq!(completion.client, Some(client));
                    assert_eq!(files.keys(FileScope::Client(client)), [key]);
                    assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(2));
                    let FileCompletionEvent::Done {
                        result,
                        ..
                    } = event
                    else {
                        panic!("read received write progress")
                    };
                    assert_eq!(result.unwrap(), b"w\0\xff");
                    done_calls.set(done_calls.get() + 1);
                    assert!(!files.fire_done(key, Ok(())));
                    assert!(
                        files
                            .begin_completion(key)
                            .is_none()
                    );
                }
                files.finish_completion(key);
                assert!(
                    files
                        .begin_completion(key)
                        .is_none()
                );
                assert_eq!(done_calls.get(), expected_done);
                assert!(
                    files
                        .keys(FileScope::Client(client))
                        .is_empty()
                );
                assert_eq!(clients.with_clients(|clients| clients.client_pins(client)), Some(1));
            }
        }

        /// Given two role streams, when one completes, then an earlier key snapshot remains independent.
        #[test]
        fn completion_does_not_mutate_an_existing_scope_snapshot() {
            // Given
            let fixture = ClientFixture::new();
            let files = ClientFiles::new(fixture.borrow());
            let first = files.create_with_peer(None, FileStream::new(3), false);
            let second = files.create_with_peer(None, FileStream::new(4), false);
            let snapshot = files.keys(FileScope::Role);
            assert_eq!(snapshot, vec![first, second], "stream snapshot changed order");

            // When
            assert!(files.fire_done(first, Ok(())), "first completion was rejected");
            assert!(
                files
                    .begin_completion(first)
                    .is_some(),
                "first completion was not delivered"
            );
            files.finish_completion(first);

            // Then
            assert_eq!(snapshot, vec![first, second], "completion mutated the snapshot");
            assert_eq!(files.keys(FileScope::Role), vec![second], "completed stream remains registered");
            assert!(files.fire_done(second, Ok(())), "second completion was rejected");
            assert!(
                files
                    .begin_completion(second)
                    .is_some(),
                "second completion was not delivered"
            );
            files.finish_completion(second);
        }

        /// Given raw buffered data, when a callback consumes a prefix and re-enters, then the remainder stays queryable.
        #[test]
        fn partial_reads_preserve_remaining_bytes_and_scoped_keys() {
            // Given
            let fixture = ClientFixture::new();
            let clients = fixture.borrow();
            let calls = Cell::new(0);
            let files = ClientFiles::new(clients);
            let key = files.create_with_peer(None, FileStream::new(3), true);
            clients
                .files()
                .with_client_file(key, |file| file.append_bytes(b"raw\0\xff"));
            assert_eq!(files.pending_bytes(key), 5);
            assert_eq!(files.keys(FileScope::Role), vec![key]);
            assert!(!files.write_left(FileScope::Role), "buffer alone is not pollable output");

            // When
            let data = files
                .begin_read(key)
                .unwrap();
            assert!(
                data.client
                    .is_none(),
                "role stream acquired a client"
            );
            assert_eq!(data.bytes, b"raw\0\xff", "callback bytes changed");
            fixture
                .mux()
                .with_registry(|_| calls.set(calls.get() + 1));
            clients
                .files()
                .with_registry(|_| ());
            assert!(files.finish_read(key, data.bytes, 2));

            // Then
            assert_eq!(calls.get(), 1, "read callback did not run once");
            assert_eq!(files.pending_bytes(key), 3);
            assert!(
                clients
                    .files()
                    .with_client_file(key, |file| file
                        .state()
                        .buffer()
                        == b"w\0\xff")
                    .unwrap()
            );
            assert!(files.fire_done(key, Ok(())));
            assert!(
                files
                    .begin_completion(key)
                    .is_some()
            );
            files.finish_completion(key);
            assert_eq!(files.pending_bytes(key), 0, "stale file retained bytes");
            assert!(
                files
                    .keys(FileScope::Role)
                    .is_empty(),
                "completed file retained its scope entry"
            );
        }

        /// Given a failed completion, when its callback re-enters with data, then the failed stream ignores it.
        #[test]
        fn failed_completion_keeps_reentrant_data_rejected() {
            use rustix::io as rustix_io;
            // Given
            let fixture = ClientFixture::new();
            let calls = Cell::new(0);
            let files = ClientFiles::new(fixture.borrow());
            let key = files.create_with_peer(None, FileStream::new(23), true);
            files.fire_done(key, Err(io::Error::from(rustix_io::Errno::IO)));
            let completion = files
                .begin_completion(key)
                .unwrap();
            assert!(matches!(
                completion.event,
                Some(FileCompletionEvent::Done {
                    result: Err(_),
                    ..
                })
            ));
            // When
            assert!(file_read_data(fixture.borrow(), FileScope::Role, 23, b"late data").is_none());
            // Then
            let key = files
                .key_for_stream(FileScope::Role, FileStream::new(23))
                .unwrap();
            assert_eq!(files.pending_bytes(key), 0, "failed stream accepted callback data");
            calls.set(calls.get() + 1);
            files.finish_completion(key);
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

        fn record_completion(clients: ClientBorrow<'_>, key: ClientFileKey, fixture: &CallbackFixture) {
            let files = ClientFiles::new(clients);
            let completion = files
                .begin_completion(key)
                .expect("completion was not pending");
            let FileCompletionEvent::Done {
                result,
                ..
            } = completion
                .event
                .unwrap()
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
            files.cancel(current);
            clients
                .mux()
                .with_registry(|_| ());
            fixture
                .cancel_reached_owner
                .set(
                    clients
                        .files()
                        .with_registry(|registry| {
                            registry
                                .client_file(current)
                                .is_some_and(|file| {
                                    file.state()
                                        .closed()
                                })
                        }),
                );
            fixture
                .same_reentry_accepted
                .set(files.request_completion(
                    current,
                    Err(io::Error::from(rustix_io::Errno::IO)),
                    FileTerminalCallback::Done,
                ));
            if let Some(next) = fixture
                .next
                .get()
            {
                files.request_completion(
                    next,
                    Err(io::Error::from(rustix_io::Errno::IO)),
                    FileTerminalCallback::Done,
                );
            }
            files.finish_completion(key);
        }

        #[test]
        fn read_callback_keeps_its_capture_across_chunks() {
            let fixture = ClientFixture::new();
            let calls = Cell::new(0);
            let files = ClientFiles::new(fixture.borrow());
            let key = files.create_with_peer(None, FileStream::new(3), true);
            for _ in 0..2 {
                let data = files
                    .begin_read(key)
                    .unwrap();
                calls.set(calls.get() + 1);
                let consumed = data
                    .bytes
                    .len();
                assert!(files.finish_read(key, data.bytes, consumed));
            }
            assert_eq!(calls.get(), 2);
        }

        #[test]
        fn read_callback_can_reenter_and_cancel_before_done_releases_the_file() {
            let fixture = ClientFixture::new();
            let clients = fixture.borrow();
            let done = Cell::new(false);
            let files = ClientFiles::new(clients);
            let key = files.create_with_peer(None, FileStream::new(3), true);
            clients
                .files()
                .with_client_file(key, |file| file.append_bytes(b"abc"));
            let data = files
                .begin_read(key)
                .unwrap();
            fixture
                .mux()
                .with_registry(|_| ());
            assert!(
                clients
                    .files()
                    .with_registry(|registry| {
                        registry
                            .client_file(key)
                            .is_some()
                    })
            );
            assert_eq!(data.bytes, b"abc");
            files.cancel(key);
            files.request_completion(key, Ok(()), FileTerminalCallback::Done);
            assert!(
                files
                    .begin_read(key)
                    .is_none()
            );
            assert!(files.finish_read(key, data.bytes, 1));
            let completion = files
                .begin_completion(key)
                .unwrap();
            fixture
                .mux()
                .with_registry(|_| ());
            assert!(
                clients
                    .files()
                    .with_registry(|registry| {
                        registry
                            .client_file(key)
                            .is_some()
                    })
            );
            let FileCompletionEvent::Done {
                result,
                ..
            } = completion
                .event
                .unwrap()
            else {
                panic!("read callback received write progress")
            };
            assert_eq!(result.unwrap(), b"bc");
            assert!(
                clients
                    .files()
                    .with_client_file(key, |file| file
                        .state()
                        .closed())
                    .unwrap()
            );
            done.set(true);
            files.finish_completion(key);
            assert!(done.get());
            assert!(
                clients
                    .files()
                    .with_client_file(key, |_| ())
                    .is_none()
            );
        }

        #[test]
        fn repeated_terminal_request_preserves_first_error_and_releases_once() {
            use rustix::io as rustix_io;
            let owner = ClientFixture::new();
            let clients = owner.borrow();
            let owners = clients.files();
            let file_done = owners.file_done();
            let fixture = Rc::new(CallbackFixture::new());
            let files = ClientFiles::new(clients);
            let key = files.create_with_peer(None, FileStream::new(3), true);
            fixture
                .current
                .set(Some(key));

            assert!(files.fire_done(key, Err(io::Error::from(rustix_io::Errno::NOMEM))));
            assert!(!files.fire_done(key, Ok(())));
            let mut remaining = file_done
                .borrow()
                .turn_cutoff(64);
            assert_eq!(remaining, 1);
            let queued = file_done
                .borrow_mut()
                .pop_before_cutoff(&mut remaining)
                .unwrap();
            record_completion(clients, queued, &fixture);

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
                Some(rustix_io::Errno::NOMEM.raw_os_error())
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
                owners.with_registry(|registry| {
                    registry
                        .client_file(key)
                        .is_none()
                })
            });
            assert!(
                files
                    .begin_completion(key)
                    .is_none()
            );
        }

        #[test]
        fn callback_reentry_inherits_core_and_waits_for_the_next_cutoff() {
            use rustix::io as rustix_io;
            let owner = ClientFixture::new();
            let clients = owner.borrow();
            let owners = clients.files();
            let file_done = owners.file_done();
            let first_fixture = Rc::new(CallbackFixture::new());
            let second_fixture = Rc::new(CallbackFixture::new());
            let files = ClientFiles::new(clients);
            let first = files.create_with_peer(None, FileStream::new(3), true);
            let second = files.create_with_peer(None, FileStream::new(4), true);
            first_fixture
                .current
                .set(Some(first));
            first_fixture
                .next
                .set(Some(second));
            second_fixture
                .current
                .set(Some(second));
            files.fire_done(first, Ok(()));

            let mut cutoff = file_done
                .borrow()
                .turn_cutoff(1);
            let queued = file_done
                .borrow_mut()
                .pop_before_cutoff(&mut cutoff)
                .unwrap();
            record_completion(clients, queued, &first_fixture);
            assert_eq!(
                file_done
                    .borrow_mut()
                    .pop_before_cutoff(&mut cutoff),
                None
            );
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

            let mut next_cutoff = file_done
                .borrow()
                .turn_cutoff(64);
            let queued = file_done
                .borrow_mut()
                .pop_before_cutoff(&mut next_cutoff)
                .unwrap();
            record_completion(clients, queued, &second_fixture);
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
                Some(rustix_io::Errno::IO.raw_os_error())
            );
        }

        #[test]
        fn scoped_indexes_allow_equal_streams_without_cross_core_ownership() {
            let first_fixture = ClientFixture::new();
            let second_fixture = ClientFixture::new();
            let first_clients = first_fixture.borrow();
            let second_clients = second_fixture.borrow();
            let first = ClientFiles::new(first_clients).create_with_peer(None, FileStream::new(3), true);
            let second = ClientFiles::new(second_clients).create_with_peer(None, FileStream::new(3), true);

            assert_eq!(
                ClientFiles::new(first_clients).key_for_stream(FileScope::Role, FileStream::new(3)),
                Some(first)
            );
            assert_eq!(
                ClientFiles::new(second_clients).key_for_stream(FileScope::Role, FileStream::new(3)),
                Some(second)
            );
            first_clients
                .files()
                .with_client_file(first, |file| file.set_path(BString::from("first")));
            assert!(
                second_clients
                    .files()
                    .with_client_file(second, |file| file
                        .path()
                        .is_empty())
                    .unwrap()
            );

            let client_scope = FileScope::Client(first_fixture.client(b"scoped"));
            let client_file = ClientFile::new(None, None, FileStream::new(3), false);
            let client_key = {
                first_clients
                    .files()
                    .with_registry_mut(|registry| {
                        registry
                            .try_insert_client_file(client_scope, 3, client_file)
                            .unwrap_or_else(|_| panic!("client-scoped insertion failed"))
                    })
            };
            assert_eq!(
                ClientFiles::new(first_clients).key_for_stream(client_scope, FileStream::new(3)),
                Some(client_key)
            );
            assert_eq!(
                ClientFiles::new(first_clients).key_for_stream(FileScope::Role, FileStream::new(3)),
                Some(first)
            );
        }

        #[test]
        fn client_scoped_pending_push_is_retried_by_global_dispatch() {
            let fixture = ClientFixture::new();
            let clients = fixture.borrow();
            let scope = FileScope::Client(fixture.client(b"scoped"));
            let file = ClientFile::new(None, None, FileStream::new(1), false);
            let key = {
                clients
                    .files()
                    .with_registry_mut(|registry| {
                        registry
                            .try_insert_client_file(scope, 1, file)
                            .unwrap_or_else(|_| panic!("client-scoped insertion failed"))
                    })
            };
            clients
                .files()
                .with_client_file(key, |file| file.append_bytes(b"blocked"));
            ClientFiles::new(clients).push(key);
            clients
                .files()
                .with_client_file(key, |file| {
                    assert!(
                        file.state()
                            .push_pending()
                    );
                    assert_eq!(
                        file.state()
                            .buffer()
                            .len(),
                        7
                    );
                    // A dispatched retry clears the marker when no bytes remain.
                    file_drain(
                        file.state_mut()
                            .buffer_mut(),
                        7,
                    );
                });
            ClientFiles::new(clients).retry_pending_pushes();
            assert!(
                clients
                    .files()
                    .with_client_file(key, |file| !file
                        .state()
                        .push_pending())
                    .unwrap()
            );
        }

        #[test]
        fn canceled_or_live_operations_keep_the_upstream_dead_client_predicate() {
            assert!(file_callback_allowed(false, None));
            assert!(file_callback_allowed(false, Some(ClientFlags::empty()),));
            assert!(!file_callback_allowed(false, Some(ClientFlags::DEAD),));
            assert!(file_callback_allowed(true, Some(ClientFlags::DEAD),));
        }

        #[test]
        fn shutdown_delivers_pending_completion_once_and_empties_owner_registry() {
            use rustix::io as rustix_io;
            let owner = ClientFixture::new();
            let clients = owner.borrow();
            let owners = clients.files();
            let file_done = owners.file_done();
            let fixture = Rc::new(CallbackFixture::new());
            let files = ClientFiles::new(clients);
            let key = files.create_with_peer(None, FileStream::new(3), true);
            fixture
                .current
                .set(Some(key));

            files.shutdown_without_io(key);
            let mut remaining = file_done
                .borrow()
                .turn_cutoff(64);
            assert_eq!(
                file_done
                    .borrow_mut()
                    .pop_before_cutoff(&mut remaining),
                Some(key)
            );
            record_completion(clients, key, &fixture);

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
                Some(rustix_io::Errno::INTR.raw_os_error())
            );
            assert_eq!(
                {
                    owners.with_registry(|registry| {
                        registry
                            .client_file_keys_all()
                            .count()
                    })
                },
                0
            );
            assert!(
                files
                    .begin_completion(key)
                    .is_none()
            );
        }
    }

    mod local {
        use super::{FileWriteMode, read_local_file, write_local_file};

        /// Given a failing output device, when locally written, then the historical EIO fallback survives.
        #[test]
        fn failed_local_writes_report_input_output_error() {
            use rustix::io as rustix_io;
            // Given / When
            let result = write_local_file(b"/dev/full", FileWriteMode::Append, b"payload");
            // Then
            assert_eq!(
                result
                    .unwrap_err()
                    .raw_os_error(),
                Some(rustix_io::Errno::IO.raw_os_error())
            );
        }

        #[test]
        fn write_then_append_round_trips_raw_bytes() {
            use std::{fs, process};

            use soma_test_harness::child_test;
            let path_buf = child_test::repo_root().join(format!("_ref/tmp/file-local-{}", process::id()));
            let _ = fs::remove_file(&path_buf);
            let path = path_buf
                .as_os_str()
                .as_encoded_bytes();

            write_local_file(path, FileWriteMode::Truncate, b"first\0\xff").unwrap();
            write_local_file(path, FileWriteMode::Append, b"-second").unwrap();
            assert_eq!(read_local_file(path).unwrap(), b"first\0\xff-second");

            write_local_file(path, FileWriteMode::Truncate, b"short").unwrap();
            assert_eq!(read_local_file(path).unwrap(), b"short");

            fs::remove_file(path_buf).unwrap();
        }

        /// Local creation retains fopen's 0666 mode and propagates raw open errno.
        #[test]
        fn local_creation_mode_and_open_errors_are_preserved() {
            use std::os::unix::fs::PermissionsExt;
            use std::{env, fs};

            use rustix::fs::Mode;
            use rustix::io::Errno;
            use rustix::process;
            use soma_test_harness::child_run;
            use soma_test_harness::child_test::ChildTest;

            const CHILD: &str = "SOMA_LOCAL_FILE_MODE_CHILD";
            if env::var_os(CHILD).is_none() {
                ChildTest::new(
                    "file::client_files::tests::local::local_creation_mode_and_open_errors_are_preserved",
                )
                .env(CHILD, "1")
                .run();
                return;
            }
            process::umask(Mode::empty());
            let root = child_run::new_run_root("file-local-mode");
            let path = root.join("payload");
            let raw_path = path
                .as_os_str()
                .as_encoded_bytes();
            write_local_file(raw_path, FileWriteMode::Truncate, b"bytes").unwrap();
            let permissions = fs::metadata(&path)
                .unwrap()
                .permissions();
            assert_eq!(permissions.mode() & 0o777, 0o666);
            fs::remove_file(&path).unwrap();
            let error = read_local_file(raw_path).unwrap_err();
            assert_eq!(error.raw_os_error(), Some(Errno::NOENT.raw_os_error()));
            fs::remove_dir_all(root).unwrap();
            let error = write_local_file(raw_path, FileWriteMode::Truncate, b"bytes").unwrap_err();
            assert_eq!(error.raw_os_error(), Some(Errno::NOENT.raw_os_error()));
        }
    }

    mod borrowing {
        use std::cell::Cell;

        use super::*;

        /// A captured operation whose destructor re-enters the registry.
        struct ReenterOnDrop<'a> {
            fixture: &'a ClientFixture,
            dropped: &'a Cell<bool>,
        }

        impl Drop for ReenterOnDrop<'_> {
            fn drop(&mut self) {
                self.fixture
                    .mux()
                    .with_registry(|_| {
                        self.dropped
                            .set(true)
                    });
                self.fixture
                    .borrow()
                    .files()
                    .with_registry(|_| ());
            }
        }

        /// Given a stale file key, when its operation is discarded, then captured state drops after the borrow.
        #[test]
        fn stale_key_drops_the_operation_outside_the_registry() {
            // Given
            let fixture = ClientFixture::new();
            use soma_slots::slot_map::SlotMap;
            let mut files = SlotMap::<ClientFileKey, ()>::new();
            let key = files.insert(());
            files
                .remove(key)
                .unwrap();
            let dropped = Cell::new(false);
            let capture = ReenterOnDrop {
                fixture: &fixture,
                dropped: &dropped,
            };
            // When
            let result = fixture
                .borrow()
                .files()
                .with_client_file(key, move |_| drop(capture));
            // Then
            assert_eq!(result, None, "stale key unexpectedly resolved");
            assert!(dropped.get(), "captured operation did not drop");
        }

        /// Given an admitted file without native I/O, when serviced, then no operation runs and ownership stays.
        #[test]
        fn missing_io_does_not_run_the_operation_or_remove_the_file() {
            // Given
            let fixture = ClientFixture::new();
            let key = ClientFiles::new(fixture.borrow()).create_with_peer(None, FileStream::new(3), false);
            let ran = Cell::new(false);
            // When
            let files = fixture
                .borrow()
                .files();
            let result = files.with_client_file_io(key, |_| ran.set(true));
            // Then
            assert_eq!(result, None, "file without native I/O was serviced");
            assert!(!ran.get(), "operation ran without native I/O");
            assert_eq!(files.with_client_file(key, |_| ()), Some(()), "file owner was removed");
        }
    }
}
