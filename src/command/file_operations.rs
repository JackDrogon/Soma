use std::cell::RefCell;

use crate::client::ClientBorrow;
use crate::client::file::{ClientFileEvent, ClientFiles, FileAdmission, FileCompletionEvent};
use crate::command::CommandBorrow;
use crate::command::buffer::load::{LoadBufferCompletion, on_file_load};
use crate::command::buffer::save::on_file_save;
use crate::command::flow::source_file::{SourceFileState, on_file_source};
use crate::command::pane::{PaneInputRequest, on_file_input};
use crate::command::queue::queues::CommandQueues;
use crate::kernel::CompanionSlots;
use crate::kernel::model_key::{ClientFileKey, ClientKey};
use crate::kernel::queue_item::QueueItemId;

/// Business state owned by the command that started a client file transfer.
pub(crate) enum FileOperation {
    LoadBuffer {
        completion: LoadBufferCompletion,
    },
    SaveBuffer {
        item: QueueItemId,
    },
    SourceFile {
        pending: Option<SourceFileState>,
    },
    PaneInput {
        request: PaneInputRequest,
    },
    /// Only test builds can construct an arbitrary synchronous observer.
    #[allow(dead_code, reason = "the probe payload is deliberately uninhabited outside tests")]
    Probe(probe::FileProbe),
}

impl FileOperation {
    /// Runs the command's original callback body without borrowing operation storage.
    fn dispatch(
        &mut self,
        command: CommandBorrow<'_>,
        client: Option<ClientKey>,
        event: ClientFileEvent<'_>,
    ) -> usize {
        let clients = command.clients();
        match self {
            Self::LoadBuffer {
                completion,
            } => on_file_load(command, completion, event),
            Self::SaveBuffer {
                item,
            } => on_file_save(CommandQueues::new(command).item(*item), clients.queue(), event),
            Self::SourceFile {
                pending,
            } => on_file_source(command, pending, event),
            Self::PaneInput {
                request,
            } => on_file_input(command, request, client, event),
            Self::Probe(probe) => probe::run(command, client, event, probe),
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
    pub(crate) fn admit(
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
                    Err(_) => Err(std::mem::replace(result, Ok(Vec::new())).unwrap_err()),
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

/// Keeps operation storage identical across builds without production callback registration.
#[cfg(not(any(test, feature = "test-support")))]
pub(crate) mod probe {
    use super::*;

    /// Uninhabited outside tests: production operations cannot carry arbitrary callbacks.
    pub(crate) enum FileProbe {}

    /// Eliminates the unreachable operation without adding a production callback path.
    pub(super) fn run(
        _: CommandBorrow<'_>,
        _: Option<ClientKey>,
        _: ClientFileEvent<'_>,
        probe: &mut FileProbe,
    ) -> usize {
        match *probe {}
    }
}

/// Synchronous observers for witnesses that must run inside the real delivery stack.
#[cfg(any(test, feature = "test-support"))]
pub(crate) mod probe {
    use super::*;

    /// A test observer called with each file event in place of a business continuation; returns bytes consumed.
    pub type FileProbe =
        Box<dyn for<'a, 'b> FnMut(CommandBorrow<'a>, Option<ClientKey>, ClientFileEvent<'b>) -> usize>;

    /// Runs the observer for one file event.
    pub(super) fn run(
        command: CommandBorrow<'_>,
        client: Option<ClientKey>,
        event: ClientFileEvent<'_>,
        probe: &mut FileProbe,
    ) -> usize {
        probe(command, client, event)
    }

    /// Registers a stack observer through the same operation admission as business continuations.
    pub fn register(
        command: CommandBorrow<'_>,
        file: ClientFileKey,
        callback: impl for<'a, 'b> FnMut(CommandBorrow<'a>, Option<ClientKey>, ClientFileEvent<'b>) -> usize
        + 'static,
    ) {
        FileOperation::Probe(Box::new(callback)).admit(
            command,
            None,
            FileAdmission::Admitted {
                file,
                cancellable: false,
            },
        );
    }
}

#[cfg(test)]
mod tests {
    mod ownership {
        use crate::client::file::ClientFiles;
        use crate::client::test_support as C;
        use crate::command::test_support::CommandFixture;
        use std::cell::Cell;
        use std::rc::Rc;

        #[test]
        fn a_removed_files_callback_capture_drops_without_a_registry_borrow() {
            struct Capture {
                core: std::rc::Weak<CommandFixture>,
                dropped: Rc<Cell<bool>>,
            }
            impl Drop for Capture {
                fn drop(&mut self) {
                    let core = self
                        .core
                        .upgrade()
                        .expect("test owner disappeared before its callback");
                    core.mux_borrow()
                        .with_registry(|_| {
                            self.dropped
                                .set(true)
                        });
                    core.client_borrow()
                        .files()
                        .with_registry(|_| ());
                }
            }

            let owner = crate::command::test_support::test_core();
            let current = Rc::new(Cell::new(None));
            let callback_key = current.clone();
            let dropped = Rc::new(Cell::new(false));
            let capture = Capture {
                core: std::rc::Rc::downgrade(&owner.shared_state()),
                dropped: dropped.clone(),
            };
            let key = C::client_files::create_without_peer(&ClientFiles::new(owner.client_borrow()), 3, true);
            crate::command::file_operations::probe::register(
                owner.command_borrow(),
                key,
                move |command, _, _| {
                    let _ = &capture;
                    let file = C::client_file_owners::with_registry_mut(
                        command
                            .clients()
                            .files(),
                        |registry| {
                            C::client_file_registry::remove_client_file(
                                registry,
                                callback_key
                                    .get()
                                    .unwrap(),
                            )
                        },
                    );
                    drop(file);
                    0
                },
            );
            current.set(Some(key));
            crate::command::file_operations::deliver_data(owner.command_borrow(), key);
            assert!(dropped.get());
        }
    }
}
