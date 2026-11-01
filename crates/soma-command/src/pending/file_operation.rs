use std::cell::RefCell;
use std::mem;

use bstr::BString;
use soma_client::client_borrow::ClientBorrow;
use soma_client::file::client_file::ClientFileEvent;
use soma_client::file::client_files::{ClientFiles, FileAdmission, FileCompletionEvent};
use soma_kernel::model_key::{ClientFileKey, ClientKey, ClientPin};
use soma_kernel::queue_item::QueueItemId;
use soma_slots::companion_slots::CompanionSlots;

use crate::command_borrow::CommandBorrow;
use crate::pending::pane_input::{PaneInputRequest, on_file_input};
use crate::pending::source_file::SourceFileState;

/// Captured file-read completion state; only the optional selection client is pinned separately.
pub struct LoadBufferCompletion {
    client: Option<ClientPin>,
    item: QueueItemId,
    name: Option<BString>,
}

impl LoadBufferCompletion {
    /// Captures the optional selection pin and destination for one pending read.
    pub fn new(client: Option<ClientPin>, item: QueueItemId, name: Option<BString>) -> Self {
        Self {
            client,
            item,
            name,
        }
    }

    /// Borrows the selection client without transferring its pin.
    pub fn client(&self) -> Option<&ClientPin> {
        self.client
            .as_ref()
    }

    /// Lets completion take the selection pin at its original release point.
    pub fn client_mut(&mut self) -> &mut Option<ClientPin> {
        &mut self.client
    }

    /// Returns the queue item waiting for this read.
    pub fn item(&self) -> QueueItemId {
        self.item
    }

    /// Borrows the requested buffer name without changing its default-name policy.
    pub fn name(&self) -> Option<&BString> {
        self.name
            .as_ref()
    }
}

/// Business state owned by the command that started a client file transfer.
pub enum FileOperation {
    /// `load-buffer` reading a file into a paste buffer.
    LoadBuffer {
        /// Where the read bytes go once the transfer completes.
        completion: LoadBufferCompletion,
    },
    /// `save-buffer` writing a paste buffer out through the client.
    SaveBuffer {
        /// The command item resumed when the write finishes.
        item: QueueItemId,
    },
    /// `source-file` reading one config file through the client.
    SourceFile {
        /// The nesting state, taken while its completion runs.
        pending: Option<SourceFileState>,
    },
    /// Client stdin streamed into a pane.
    PaneInput {
        /// The receiving pane, its waiting item and the pinned client.
        request: PaneInputRequest,
    },
}

impl FileOperation {
    /// Runs the owner's original callback body without borrowing operation storage. Pane input is owned here; the
    /// three command callbacks go to the executor (tmux `file.c`'s `cb`).
    fn dispatch(
        &mut self,
        command: CommandBorrow<'_>,
        client: Option<ClientKey>,
        event: ClientFileEvent<'_>,
    ) -> usize {
        match self {
            Self::PaneInput {
                request,
            } => on_file_input(command, request, client, event),
            Self::LoadBuffer {
                ..
            }
            | Self::SaveBuffer {
                ..
            }
            | Self::SourceFile {
                ..
            } => command
                .executor()
                .file_event(self, command, event),
        }
    }

    /// Releases cross-store ownership at the former callback destruction point.
    fn release(self, clients: ClientBorrow<'_>) {
        if let Self::PaneInput {
            request,
        } = self
        {
            request.release(clients);
        }
    }

    /// Registers immediately after admission, or delivers shutdown refusal inline before dropping the state.
    pub fn admit(
        mut self,
        command: CommandBorrow<'_>,
        client: Option<ClientKey>,
        admission: FileAdmission,
    ) -> Option<ClientFileKey> {
        match admission {
            FileAdmission::Refused {
                path,
                error,
            } => {
                self.dispatch(
                    command,
                    client,
                    ClientFileEvent::Done {
                        path: path.as_ref(),
                        result: Err(error),
                    },
                );
                self.release(command.clients());
                None
            }
            FileAdmission::Admitted {
                file,
                cancellable,
            } => {
                command
                    .file_operations()
                    .insert(file, self);
                cancellable.then_some(file)
            }
        }
    }
}

/// Continuations keyed by file identity, taken out before any reentrant command effects.
#[derive(Default)]
pub struct FileOperations {
    operations: RefCell<CompanionSlots<ClientFileKey, FileOperation>>,
}

impl FileOperations {
    /// Publishes the operation before the role can deliver the admitted file's events.
    fn insert(&self, key: ClientFileKey, operation: FileOperation) {
        self.restore(key, operation);
    }

    /// Removes ownership without keeping a store borrow across dispatch or destruction.
    fn take(&self, key: ClientFileKey) -> FileOperation {
        self.operations
            .borrow_mut()
            .take(key)
            .expect("idle file continuation has no command operation")
    }

    /// Restores ownership before the client makes its continuation available again.
    fn restore(&self, key: ClientFileKey, operation: FileOperation) {
        self.operations
            .borrow_mut()
            .register(key, operation)
            .expect("file operation already registered");
    }
}

/// Delivers buffered data in the current peer frame, then restores the unconsumed suffix.
pub fn deliver_data(command: CommandBorrow<'_>, key: ClientFileKey) {
    // Step 1: mark the continuation in flight and move its bytes out of client storage.
    let clients = command.clients();
    let files = ClientFiles::new(clients);
    let Some(data) = files.begin_read(key) else { return };
    // Step 2: execute with neither store borrowed, so the operation can start another file.
    let mut operation = command
        .file_operations()
        .take(data.file);
    let consumed = operation.dispatch(
        command,
        data.client,
        ClientFileEvent::Data {
            bytes: &data.bytes,
        },
    );
    // Step 3: restore the business owner before reopening the client's continuation slot.
    command
        .file_operations()
        .restore(key, operation);
    if !files.finish_read(key, data.bytes, consumed) {
        command
            .file_operations()
            .take(key)
            .release(clients);
    }
}

/// Delivers or suppresses one terminal event, dropping business state before file and client release.
pub fn deliver_completion(command: CommandBorrow<'_>, key: ClientFileKey) -> bool {
    // Step 1: commit Delivered and sample eligibility before invoking any business code.
    let clients = command.clients();
    let files = ClientFiles::new(clients);
    let Some(mut completion) = files.begin_completion(key) else {
        return false;
    };
    // Step 2: take and release at the former callback's scope, including silent completions.
    if completion.continuation() {
        let mut operation = command
            .file_operations()
            .take(key);
        let client = completion.client();
        match completion.event_mut() {
            Some(FileCompletionEvent::Done {
                path,
                result,
            }) => {
                // Only the error moves into the callback; retain path/bytes through file release.
                let result = match result {
                    Ok(bytes) => Ok(bytes.as_slice()),
                    Err(_) => Err(mem::replace(result, Ok(Vec::new())).expect_err("matched Err")),
                };
                operation.dispatch(
                    command,
                    client,
                    ClientFileEvent::Done {
                        path: path.as_ref(),
                        result,
                    },
                );
            }
            Some(FileCompletionEvent::WriteProgress) => {
                operation.dispatch(command, None, ClientFileEvent::WriteProgress);
            }
            None => {}
        }
        operation.release(clients);
    }
    // Step 3: remove the file, release its client pin, then drop the file record.
    files.finish_completion(key);
    true
}

/// Accounts for one transport write and runs its continuation at the original driver event point.
pub fn deliver_write_progress(command: CommandBorrow<'_>, key: ClientFileKey, bytes: usize) {
    // Step 1: take the client slot and flush pending output before business dispatch.
    let clients = command.clients();
    let files = ClientFiles::new(clients);
    if !files.begin_write_progress(key, bytes) {
        return;
    }
    // Step 2: run outside both stores, then restore before the slot becomes available.
    let mut operation = command
        .file_operations()
        .take(key);
    operation.dispatch(command, None, ClientFileEvent::WriteProgress);
    command
        .file_operations()
        .restore(key, operation);
    if !files.finish_write_progress(key) {
        command
            .file_operations()
            .take(key)
            .release(clients);
    }
}
