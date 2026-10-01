use super::*;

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

    /// Starts a write using client identity, with no client borrow held across completion or transport.
    pub(crate) fn write(
        &self,
        client: Option<ClientKey>,
        path: &[u8],
        flags: OFlag,
        bytes: &[u8],
        mut callback: ClientFileCallback,
    ) {
        let core = self.core;
        let path = c_string_bytes(path);
        if core.is_shutting_down() {
            if let Some(mut callback) = callback {
                let _ = callback(
                    core,
                    file_client_pointer(core, client),
                    ClientFileEvent::Done {
                        path: BStr::new(path),
                        result: Err(Errno::EINTR),
                    },
                );
            }
            return;
        }
        let stream = FileStream(
            core.allocate_file_stream()
                .unwrap_or_else(|_| crate::fatalx!("file stream exhausted")),
        );
        let key = file_create_with_client(core, client, stream, callback.take());
        let path = if path == b"-" {
            BString::from("-")
        } else {
            file_get_path(core, client, path)
        };
        let client_flags = file_client_flags(core, client);
        let local = client_flags.is_none_or(|flags| flags.intersects(ClientFlags::ATTACHED));
        self.with_client_file(key, |file| file.path = path.clone());
        if path != b"-" && local {
            file_request_completion(
                core,
                key,
                write_local_file(&path, flags, bytes),
                FileTerminalCallback::Done,
            );
            return;
        }
        if path == b"-"
            && client_flags.is_none_or(|flags| flags.intersects(ClientFlags::ATTACHED | ClientFlags::CONTROL))
        {
            file_request_completion(core, key, Err(Errno::EBADF), FileTerminalCallback::Done);
            return;
        }
        let appended = self
            .with_client_file(key, |file| {
                file_append(
                    &mut file
                        .state
                        .buffer,
                    bytes,
                )
            })
            .expect("created client file disappeared");
        if let Err(error) = appended {
            file_request_completion(core, key, Err(error), FileTerminalCallback::Done);
            return;
        }
        let descriptor = if path == b"-" { STDOUT_FD } else { -1 };
        let message = encode_file_message([stream.0, descriptor, flags.bits()], &path, true);
        let result = if message.len() > MAX_FILE_PAYLOAD {
            Err(Errno::E2BIG)
        } else {
            file_send(core, key, MessageType::MSG_WRITE_OPEN, &message).map_err(|_| Errno::EINVAL)
        };
        if let Err(error) = result {
            file_request_completion(core, key, Err(error), FileTerminalCallback::Done);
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
                    file_client_pointer(core, client),
                    ClientFileEvent::Done {
                        path: BStr::new(path),
                        result: Err(Errno::EINTR),
                    },
                );
            }
            return None;
        }
        let stream = FileStream(
            core.allocate_file_stream()
                .unwrap_or_else(|_| crate::fatalx!("file stream exhausted")),
        );
        let key = file_create_with_client(core, client, stream, callback.take());
        let path = if path == b"-" {
            BString::from("-")
        } else {
            file_get_path(core, client, path)
        };
        let client_flags = file_client_flags(core, client);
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
            file_request_completion(core, key, result, FileTerminalCallback::Done);
            return None;
        }
        if path == b"-"
            && client_flags.is_none_or(|flags| flags.intersects(ClientFlags::ATTACHED | ClientFlags::CONTROL))
        {
            file_request_completion(core, key, Err(Errno::EBADF), FileTerminalCallback::Done);
            return None;
        }
        let descriptor = if path == b"-" { STDIN_FD } else { -1 };
        let message = encode_file_message([stream.0, descriptor], &path, true);
        let result = if message.len() > MAX_FILE_PAYLOAD {
            Err(Errno::E2BIG)
        } else {
            file_send(core, key, MessageType::MSG_READ_OPEN, &message).map_err(|_| Errno::EINVAL)
        };
        if let Err(error) = result {
            file_request_completion(core, key, Err(error), FileTerminalCallback::Done);
            return None;
        }
        Some(key)
    }

    /// Borrows the owning role's peer only after releasing the file registry borrow.
    pub(super) fn with_peer<R>(&self, key: ClientFileKey, send: impl FnOnce(Option<&mut Peer>) -> R) -> R {
        let Some((Some(owner), Some(peer))) = self.with_client_file(key, |file| (file.peer_owner, file.peer))
        else {
            return send(None);
        };
        match owner {
            FilePeerOwner::Client => self
                .core
                .with_client_role(|role| role.with_process(|process| send(process.peer_mut(peer)))),
            FilePeerOwner::Server => self
                .core
                .server_state()
                .with_process(|process| send(process.peer_mut(peer))),
        }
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

    pub(super) fn cancel_client_file(&self, key: ClientFileKey) {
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
        let _ = file_send(self.core, key, MessageType::MSG_READ_CANCEL, &message);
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
        if let Some(key) = file_key(self.core, scope, stream) {
            self.with_client_file(key, |file| file.append_or_fatal(bytes))
                .expect("indexed client file disappeared");
            file_push(self.core, key);
            return;
        }
        let key = file_create_with_client(self.core, Some(client_key), stream, None);
        self.with_client_file(key, |file| {
            file.path = BString::from("-");
            file.append_or_fatal(bytes);
        })
        .expect("created client file disappeared");
        let message = encode_file_message([stream.0, fd, OFlag::empty().bits()], &[], false);
        let _ = file_send(self.core, key, MessageType::MSG_WRITE_OPEN, &message);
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
            let key = file_create_with_peer(&core, None, None, FileStream(3), None);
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
