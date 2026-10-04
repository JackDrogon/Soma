use super::*;

/// An internal send rejection; file completion supplies the protocol's errno instead of reporting it.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct FileSendFailed;

/// File operations over one role core, without holding a registry borrow across effects.
#[derive(Clone, Copy)]
pub(crate) struct ClientFiles<'a> {
    core: &'a CoreState,
}

impl<'a> ClientFiles<'a> {
    pub(crate) fn new(core: &'a CoreState) -> Self {
        Self {
            core,
        }
    }

    /// Snapshots the registered streams in one scope before callbacks can change them.
    pub(crate) fn keys(&self, scope: FileScope) -> Vec<ClientFileKey> {
        self.core
            .with_registry(|registry| {
                registry
                    .client_file_keys(scope)
                    .collect()
            })
    }

    /// Queues a terminal result for deferred delivery, preserving the first completion.
    pub(crate) fn fire_done(&self, key: ClientFileKey, result: io::Result<()>) -> bool {
        self.request_completion(key, result, FileTerminalCallback::Done)
    }

    /// Returns buffered bytes, or zero once the stream has been removed.
    pub(crate) fn pending_bytes(&self, key: ClientFileKey) -> usize {
        self.core
            .with_registry(|registry| {
                registry
                    .client_file(key)
                    .map_or(0, |file| {
                        file.state
                            .buffer
                            .len()
                    })
            })
    }

    /// Whether a scope still has bytes waiting for pollable output.
    pub(crate) fn write_left(&self, scope: FileScope) -> bool {
        self.core
            .with_registry(|registry| {
                registry
                    .client_file_keys(scope)
                    .any(|key| {
                        registry.client_file(key).is_some_and(|file| matches!(
                        &file.state.io, Some(ClientFileIo::PollableWrite { unwritten, .. }) if *unwritten != 0
                    ))
                    })
            })
    }

    /// Sends a peer message only after the file borrow has ended.
    pub(super) fn send(
        &self,
        key: ClientFileKey,
        message_type: MessageType,
        payload: &[u8],
    ) -> Result<(), FileSendFailed> {
        self.with_peer(key, |peer| {
            let Some(peer) = peer else {
                return Err(FileSendFailed);
            };
            peer.send(message_type, payload, None)
                .map_err(|_| FileSendFailed)
        })
    }

    /// Resolves a stream only within its role or client scope.
    pub(super) fn key_for_stream(&self, scope: FileScope, stream: FileStream) -> Option<ClientFileKey> {
        self.core
            .with_registry(|registry| registry.client_file_key(scope, stream.0))
    }

    /// Pumps pending chunks without holding the registry across I/O.
    pub(super) fn flush_pollable_write(&self, key: ClientFileKey) {
        let Some(error) = self.with_client_file_io(key, ClientFileIo::flush_pollable_write) else {
            return;
        };
        if let Err(error) = error {
            self.with_client_file(key, |file| file.record_error(error));
        }
    }

    /// Snapshots client flags before a file operation can call back or send messages.
    pub(super) fn client_flags(&self, client: Option<ClientKey>) -> Option<ClientFlags> {
        self.core
            .with_registry(|registry| {
                Some(
                    registry
                        .client(client?)?
                        .flags(),
                )
            })
    }

    fn resolve_path(&self, client: Option<ClientKey>, file: &[u8]) -> BString {
        let file = c_string_bytes(file);
        let path = if file.starts_with(b"~/") {
            let home = self
                .core
                .home()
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
        let cwd = server_client_get_cwd(self.core, client, None);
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
        callback: ClientFileCallback,
    ) -> ClientFileKey {
        assert!(
            !self
                .core
                .is_shutting_down(),
            "client file admitted during shutdown"
        );
        let file = Box::new(ClientFile::new(None, peer, stream, callback));
        self.core
            .with_registry_mut(|registry| registry.try_insert_client_file(FileScope::Role, stream.0, file))
            .unwrap_or_else(|file| {
                drop(file);
                crate::fatalx!("failed to register client file")
            })
    }

    // Admission chooses the stream scope and pins only clients retained by remote operations.
    fn create_with_client(
        &self,
        client: Option<ClientKey>,
        stream: FileStream,
        callback: ClientFileCallback,
    ) -> ClientFileKey {
        assert!(
            !self
                .core
                .is_shutting_down(),
            "client file admitted during shutdown"
        );
        let (client, peer) = self
            .core
            .with_registry(|registry| {
                let Some(key) = client else { return (None, None) };
                let client = registry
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
        let file = Box::new(ClientFile::new(client, peer, stream, callback));
        let key = self
            .core
            .with_registry_mut(|registry| registry.try_insert_client_file(scope, stream.0, file))
            .unwrap_or_else(|file| {
                drop(file);
                crate::fatalx!("failed to register client file")
            });
        if let Some(client) = client {
            self.core
                .with_registry_mut(|registry| registry.pin_client(client))
                .unwrap_or_else(|_| crate::fatalx!("failed to pin client"));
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
        let queued = self.with_client_file(key, |file| {
            if !matches!(
                file.state
                    .completion,
                FileCompletionState::Open
            ) {
                return false;
            }
            if let Err(error) = result {
                file.record_error(error);
            }
            file.state
                .completion = FileCompletionState::Queued(callback);
            true
        });
        if queued != Some(true) {
            return false;
        }
        self.core
            .enqueue_file_done(key);
        true
    }

    /// Delivers the terminal callback outside the borrow, then releases the file and its client pin.
    pub(super) fn deliver_completion(&self, key: ClientFileKey) -> bool {
        let Some((terminal, error, client_key, closed, callback, path, bytes)) = self
            .with_client_file(key, |file| {
                let terminal = match file
                    .state
                    .completion
                {
                    FileCompletionState::Queued(terminal) => terminal,
                    FileCompletionState::Open
                    | FileCompletionState::Delivered {
                        ..
                    } => return None,
                };
                // Keep the failure gate visible to re-entry after the owned error moves to the callback.
                file.state
                    .completion = FileCompletionState::Delivered {
                    failed: file
                        .state
                        .error
                        .is_some(),
                };
                Some((
                    terminal,
                    file.state
                        .error
                        .take(),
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
        let client_flags = self.client_flags(client_key);
        if let Some(mut callback) = callback {
            match terminal {
                FileTerminalCallback::Done if file_callback_allowed(closed, client_flags) => {
                    let result = match error {
                        Some(error) => Err(error),
                        None => Ok(bytes.as_slice()),
                    };
                    let _ = callback(
                        self.core,
                        client_key,
                        ClientFileEvent::Done {
                            path: path.as_ref(),
                            result,
                        },
                    );
                }
                FileTerminalCallback::Check => {
                    let _ = callback(self.core, None, ClientFileEvent::WriteProgress);
                }
                FileTerminalCallback::Done | FileTerminalCallback::Silent => {}
            }
        }
        let file = self
            .core
            .with_registry_mut(|registry| registry.remove_client_file(key))
            .expect("delivered client file disappeared");
        if let Some(client_key) = client_key {
            ClientView::new(self.core, client_key).release();
        }
        drop(file);
        true
    }

    /// Delivers a data chunk and restores the unconsumed bytes after callback re-entry.
    pub(super) fn fire_read(&self, key: ClientFileKey) {
        let Some((mut callback, client, mut bytes)) = self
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
            self.core,
            client,
            ClientFileEvent::Data {
                bytes: &bytes,
            },
        );
        file_drain(&mut bytes, consumed);
        self.with_client_file(key, |file| {
            file.state
                .buffer = bytes;
            file.state
                .callback = Some(callback);
        });
    }

    /// Pushes buffered writes in protocol-sized chunks and retains any unsent remainder.
    pub(super) fn push(&self, key: ClientFileKey) {
        let Some((stream, client, mut bytes)) = self.with_client_file(key, |file| {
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
        let sent = self.with_peer(key, |peer| {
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
        self.with_client_file(key, |file| {
            file.state
                .buffer = bytes;
            if pending {
                file.state
                    .push_pending = true;
            }
        });
        if !pending && stream.0 > STDERR_FD {
            let message = encode_file_message([stream.0], &[], false);
            let _ = self.send(key, MessageType::MSG_WRITE_CLOSE, &message);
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
            .core
            .with_registry(|registry| {
                registry
                    .client_file_keys_all()
                    .collect::<Vec<_>>()
            });
        for key in keys {
            let Some(client) = self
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
        self.request_completion(key, Err(io::Error::from(rustix::io::Errno::INTR)), FileTerminalCallback::Done);
    }

    /// Resolves driver events by epoch so a reused stream cannot receive stale transport events.
    pub(super) fn key_for_source(&self, source: ResourceEpoch) -> Option<ClientFileKey> {
        self.core
            .with_registry(|registry| {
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

    /// Starts a write using client identity, with no client borrow held across completion or transport.
    pub(crate) fn write(
        &self,
        client: Option<ClientKey>,
        path: &[u8],
        flags: OFlags,
        bytes: &[u8],
        mut callback: ClientFileCallback,
    ) {
        let core = self.core;
        let path = c_string_bytes(path);
        if core.is_shutting_down() {
            if let Some(mut callback) = callback {
                let _ = callback(
                    core,
                    client,
                    ClientFileEvent::Done {
                        path: BStr::new(path),
                        result: Err(io::Error::from(rustix::io::Errno::INTR)),
                    },
                );
            }
            return;
        }
        let stream = FileStream(
            core.allocate_file_stream()
                .unwrap_or_else(|_| crate::fatalx!("file stream exhausted")),
        );
        let key = self.create_with_client(client, stream, callback.take());
        let path = if path == b"-" {
            BString::from("-")
        } else {
            self.resolve_path(client, path)
        };
        let client_flags = self.client_flags(client);
        let local = client_flags.is_none_or(|flags| flags.intersects(ClientFlags::ATTACHED));
        self.with_client_file(key, |file| file.path = path.clone());
        if path != b"-" && local {
            self.request_completion(key, write_local_file(&path, flags, bytes), FileTerminalCallback::Done);
            return;
        }
        if path == b"-"
            && client_flags.is_none_or(|flags| flags.intersects(ClientFlags::ATTACHED | ClientFlags::CONTROL))
        {
            self.request_completion(
                key,
                Err(io::Error::from(rustix::io::Errno::BADF)),
                FileTerminalCallback::Done,
            );
            return;
        }
        self.with_client_file(key, |file| file.append_bytes(bytes))
            .expect("created client file disappeared");
        let descriptor = if path == b"-" { STDOUT_FD } else { -1 };
        let message = encode_file_message([stream.0, descriptor, flags.bits() as i32], &path, true);
        let result = if message.len() > MAX_FILE_PAYLOAD {
            Err(io::Error::from(rustix::io::Errno::TOOBIG))
        } else {
            self.send(key, MessageType::MSG_WRITE_OPEN, &message)
                .map_err(|_| io::Error::from(rustix::io::Errno::INVAL))
        };
        if let Err(error) = result {
            self.request_completion(key, Err(error), FileTerminalCallback::Done);
        }
    }

    /// Starts a read using client identity; local completion remains deferred and peer streams retain their client.
    pub(crate) fn read(
        &self,
        client: Option<ClientKey>,
        path: &[u8],
        mut callback: ClientFileCallback,
    ) -> Option<ClientFileKey> {
        let core = self.core;
        let path = c_string_bytes(path);
        if core.is_shutting_down() {
            if let Some(mut callback) = callback {
                let _ = callback(
                    core,
                    client,
                    ClientFileEvent::Done {
                        path: BStr::new(path),
                        result: Err(io::Error::from(rustix::io::Errno::INTR)),
                    },
                );
            }
            return None;
        }
        let stream = FileStream(
            core.allocate_file_stream()
                .unwrap_or_else(|_| crate::fatalx!("file stream exhausted")),
        );
        let key = self.create_with_client(client, stream, callback.take());
        let path = if path == b"-" {
            BString::from("-")
        } else {
            self.resolve_path(client, path)
        };
        let client_flags = self.client_flags(client);
        let local = client_flags.is_none_or(|flags| flags.intersects(ClientFlags::ATTACHED));
        self.with_client_file(key, |file| file.path = path.clone());
        if path != b"-" && local {
            let result = match read_local_file(&path) {
                Ok(bytes) => {
                    self.with_client_file(key, |file| {
                        file.state
                            .buffer = bytes
                    });
                    Ok(())
                }
                Err(error) => Err(error),
            };
            self.request_completion(key, result, FileTerminalCallback::Done);
            return None;
        }
        if path == b"-"
            && client_flags.is_none_or(|flags| flags.intersects(ClientFlags::ATTACHED | ClientFlags::CONTROL))
        {
            self.request_completion(
                key,
                Err(io::Error::from(rustix::io::Errno::BADF)),
                FileTerminalCallback::Done,
            );
            return None;
        }
        let descriptor = if path == b"-" { STDIN_FD } else { -1 };
        let message = encode_file_message([stream.0, descriptor], &path, true);
        let result = if message.len() > MAX_FILE_PAYLOAD {
            Err(io::Error::from(rustix::io::Errno::TOOBIG))
        } else {
            self.send(key, MessageType::MSG_READ_OPEN, &message)
                .map_err(|_| io::Error::from(rustix::io::Errno::INVAL))
        };
        if let Err(error) = result {
            self.request_completion(key, Err(error), FileTerminalCallback::Done);
            return None;
        }
        Some(key)
    }

    /// Sends only after releasing the file registry borrow.
    pub(super) fn with_peer<R>(&self, key: ClientFileKey, send: impl FnOnce(Option<&PeerSender>) -> R) -> R {
        let peer = self
            .with_client_file(key, |file| {
                file.peer
                    .clone()
            })
            .flatten();
        send(peer.as_ref())
    }

    /// The file borrow cannot escape; callbacks and I/O run after this operation.
    pub(super) fn with_client_file<R>(
        &self,
        key: ClientFileKey,
        operation: impl FnOnce(&mut ClientFile) -> R,
    ) -> Option<R> {
        // On a stale key, captured callbacks must also be dropped outside the borrow.
        let mut operation = Some(operation);
        let result = self
            .core
            .with_registry_mut(|registry| {
                let file = registry.client_file_mut(key)?;
                Some(operation
                    .take()
                    .unwrap()(file))
            });
        drop(operation);
        result
    }

    // I/O may wake other work. Its owned state leaves the store before servicing it.
    pub(super) fn with_client_file_io<R>(
        &self,
        key: ClientFileKey,
        operation: impl FnOnce(&mut ClientFileIo) -> R,
    ) -> Option<R> {
        let mut native = self.with_client_file(key, |file| {
            file.state
                .io
                .take()
        })??;
        let result = operation(&mut native);
        self.with_client_file(key, |file| {
            file.state
                .io = Some(native)
        });
        Some(result)
    }

    /// Closes a read stream before sending cancellation, allowing callback re-entry.
    pub(crate) fn cancel(&self, key: ClientFileKey) {
        let Some(stream) = self
            .with_client_file(key, |file| {
                if file
                    .state
                    .closed
                {
                    return None;
                }
                file.state
                    .closed = true;
                Some(file.stream)
            })
            .flatten()
        else {
            return;
        };
        crate::log_debug!("read cancel file {stream}");
        let message = encode_file_message([stream.0], &[], false);
        let _ = self.send(key, MessageType::MSG_READ_CANCEL, &message);
    }

    pub(crate) fn print_file_bytes(&self, client_key: ClientKey, output: FileOutput, bytes: &[u8]) {
        let fd = output as i32;
        let stream = FileStream(fd);
        if self
            .core
            .is_shutting_down()
        {
            return;
        }
        let scope = FileScope::Client(client_key);
        if let Some(key) = self.key_for_stream(scope, stream) {
            self.with_client_file(key, |file| file.append_bytes(bytes))
                .expect("indexed client file disappeared");
            self.push(key);
            return;
        }
        let key = self.create_with_client(Some(client_key), stream, None);
        self.with_client_file(key, |file| {
            file.path = BString::from("-");
            file.append_bytes(bytes);
        })
        .expect("created client file disappeared");
        let message = encode_file_message([stream.0, fd, OFlags::empty().bits() as i32], &[], false);
        let _ = self.send(key, MessageType::MSG_WRITE_OPEN, &message);
    }

    /// Counts only bytes still owned by files, not chunks already handed to channels or tasks.
    /// `unwritten` spans all those stages and would count the same chunk more than once.
    /// Descriptors and tasks belong to the resource table.
    #[cfg(soma_internal_resource_probe)]
    pub(crate) fn census_client_files(&self, census: &mut crate::runtime::census::ResourceCensus) {
        self.core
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
        census.cover(crate::runtime::census::OwnerFamily::File);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod borrowing {
        use super::*;
        use crate::runtime::slots::GenerationalKey;
        use std::cell::Cell;

        /// A captured operation whose destructor re-enters the registry.
        struct ReenterOnDrop<'a> {
            core: &'a CoreState,
            dropped: &'a Cell<bool>,
        }

        impl Drop for ReenterOnDrop<'_> {
            fn drop(&mut self) {
                self.core
                    .with_registry(|_| {
                        self.dropped
                            .set(true)
                    });
            }
        }

        /// Given a stale file key, when its operation is discarded, then captured state drops after the borrow.
        #[test]
        fn stale_key_drops_the_operation_outside_the_registry() {
            // Given
            let core = CoreState::new();
            let key = ClientFileKey::from_parts(1, 1).expect("fixture key is valid");
            let dropped = Cell::new(false);
            let capture = ReenterOnDrop {
                core: &core,
                dropped: &dropped,
            };
            // When
            let result = ClientFiles::new(&core).with_client_file(key, move |_| drop(capture));
            // Then
            assert_eq!(result, None, "stale key unexpectedly resolved");
            assert!(dropped.get(), "captured operation did not drop");
        }

        /// Given an admitted file without native I/O, when serviced, then no operation runs and ownership stays.
        #[test]
        fn missing_io_does_not_run_the_operation_or_remove_the_file() {
            // Given
            let core = CoreState::new();
            let key = ClientFiles::new(&core).create_with_peer(None, FileStream(3), None);
            let ran = Cell::new(false);
            // When
            let files = ClientFiles::new(&core);
            let result = files.with_client_file_io(key, |_| ran.set(true));
            // Then
            assert_eq!(result, None, "file without native I/O was serviced");
            assert!(!ran.get(), "operation ran without native I/O");
            assert_eq!(files.with_client_file(key, |_| ()), Some(()), "file owner was removed");
        }
    }
}
