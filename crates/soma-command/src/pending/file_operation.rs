use std::cell::RefCell;
use std::mem;

use soma_client::file::client_file::ClientFileEvent;
use soma_client::file::client_files::{ClientFiles, FileAdmission, FileCompletionEvent};
use soma_id::model_key::{ClientFileKey, ClientKey};
use soma_slots::companion_slots::CompanionSlots;
use soma_turn::completion::{self, Completer, Completion};

use crate::command_borrow::CommandBorrow;
use crate::pending::file_wait::FileDone;
use crate::pending::pane_input::{PaneInputRequest, on_file_input};

/// Business state owned by the command that started a client file transfer.
pub enum FileOperation {
    /// Whole-file completion awaited by an async command rather than a callback owner.
    Awaited {
        /// Publishes the owned terminal payload without retaining the command's scope.
        sender: Option<Completer<FileDone>>,
    },
    /// Client stdin streamed into a pane.
    PaneInput {
        /// The receiving pane, its waiting item and the pinned client.
        request: PaneInputRequest,
    },
}

impl FileOperation {
    /// Admits a whole-file wait, including an immediately ready shutdown refusal.
    pub fn awaited(
        command: CommandBorrow<'_>,
        client: Option<ClientKey>,
        admission: FileAdmission,
    ) -> Completion<FileDone> {
        let (sender, wait) = completion::completion();
        Self::Awaited {
            sender: Some(sender),
        }
        .admit(command, client, admission);
        wait
    }

    /// Runs pane input's callback without borrowing operation storage; awaited files keep their whole payload.
    fn dispatch(
        &mut self,
        command: CommandBorrow<'_>,
        client: Option<ClientKey>,
        event: ClientFileEvent<'_>,
    ) -> usize {
        match self {
            // Whole-file waits leave every data chunk buffered until terminal delivery.
            Self::Awaited {
                ..
            } => 0,
            Self::PaneInput {
                request,
            } => on_file_input(command, request, client, event),
        }
    }

    /// Moves terminal ownership into an async wait; callback owners retain their original borrowed delivery.
    fn dispatch_completion(
        &mut self,
        command: CommandBorrow<'_>,
        client: Option<ClientKey>,
        event: &mut FileCompletionEvent,
    ) {
        match event {
            FileCompletionEvent::Done {
                path,
                result,
            } => {
                if let Self::Awaited {
                    sender,
                } = self
                {
                    let sender = sender
                        .take()
                        .expect("terminal file delivery takes its completer once");
                    let result = match result {
                        Ok(bytes) => Ok(mem::take(bytes)),
                        Err(_) => Err(mem::replace(result, Ok(Vec::new())).expect_err("matched Err")),
                    };
                    sender.complete(FileDone {
                        path: mem::take(path),
                        result,
                    });
                    return;
                }
                // Callback payloads remain alive through file release; only their error is consumed.
                let result = match result {
                    Ok(bytes) => Ok(bytes.as_slice()),
                    Err(_) => Err(mem::replace(result, Ok(Vec::new())).expect_err("matched Err")),
                };
                self.dispatch(
                    command,
                    client,
                    ClientFileEvent::Done {
                        path: path.as_ref(),
                        result,
                    },
                );
            }
            FileCompletionEvent::WriteProgress => {
                self.dispatch(command, None, ClientFileEvent::WriteProgress);
            }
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
                self.dispatch_completion(
                    command,
                    client,
                    &mut FileCompletionEvent::Done {
                        path,
                        result: Err(error),
                    },
                );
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
        drop(
            command
                .file_operations()
                .take(key),
        );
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
        if let Some(event) = completion.event_mut() {
            operation.dispatch_completion(command, client, event);
        }
        drop(operation);
    }
    // Step 3: remove the file, release its client pin, then drop the file record.
    files.finish_completion(key);
    true
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::io;
    use std::pin::Pin;
    use std::task::{Context, Poll, Waker};

    use super::*;
    use crate::test_fixtures;

    #[test]
    fn awaited_read_keeps_data_until_done_and_survives_file_removal() {
        let core = test_fixtures::test_core();
        let command = core.command_borrow();
        let files = ClientFiles::new(command.clients());
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
        let admission = files.read(None, path.as_bytes(), /* continuation */ true);
        let FileAdmission::Admitted {
            file,
            ..
        } = &admission
        else {
            panic!("a local read must be admitted");
        };
        let file = *file;
        let mut wait = FileOperation::awaited(command, None, admission);
        let mut context = Context::from_waker(Waker::noop());
        assert!(
            Pin::new(&mut wait)
                .poll(&mut context)
                .is_pending()
        );
        deliver_data(command, file);
        assert_eq!(files.pending_bytes(file), include_bytes!("../../Cargo.toml").len());
        assert!(
            Pin::new(&mut wait)
                .poll(&mut context)
                .is_pending()
        );

        assert!(deliver_completion(command, file));
        assert!(!deliver_completion(command, file), "terminal delivery must run once");
        let Poll::Ready(Some(done)) = Pin::new(&mut wait).poll(&mut context) else {
            panic!("delivered read must be ready after file release");
        };
        assert_eq!(done.path, path);
        assert_eq!(
            done.result
                .unwrap(),
            include_bytes!("../../Cargo.toml")
        );
    }

    #[test]
    fn awaited_read_delivers_io_failure() {
        let core = test_fixtures::test_core();
        let command = core.command_borrow();
        let files = ClientFiles::new(command.clients());
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/no-such-awaited-file");
        let admission = files.read(None, path.as_bytes(), /* continuation */ true);
        let FileAdmission::Admitted {
            file,
            ..
        } = &admission
        else {
            panic!("a failed local read still delivers asynchronously");
        };
        let file = *file;
        let mut wait = FileOperation::awaited(command, None, admission);
        assert!(deliver_completion(command, file));
        let Poll::Ready(Some(done)) = Pin::new(&mut wait).poll(&mut Context::from_waker(Waker::noop())) else {
            panic!("delivered failure must be ready");
        };
        assert_eq!(done.path, path);
        assert_eq!(
            done.result
                .unwrap_err()
                .kind(),
            io::ErrorKind::NotFound
        );
    }

    #[test]
    fn refused_admission_returns_an_immediately_ready_wait() {
        let core = test_fixtures::test_core();
        core.begin_shutdown();
        let command = core.command_borrow();
        let admission =
            ClientFiles::new(command.clients()).read(None, b"refused-\xff", /* continuation */ true);
        assert!(matches!(&admission, FileAdmission::Refused { .. }));
        let mut wait = FileOperation::awaited(command, None, admission);
        let Poll::Ready(Some(done)) = Pin::new(&mut wait).poll(&mut Context::from_waker(Waker::noop())) else {
            panic!("shutdown refusal must deliver inline");
        };
        assert_eq!(done.path, b"refused-\xff".as_slice());
        assert_eq!(
            done.result
                .unwrap_err()
                .kind(),
            io::ErrorKind::Interrupted
        );
    }

    #[test]
    fn abandoned_waiter_allows_terminal_delivery_and_file_release() {
        let core = test_fixtures::test_core();
        let command = core.command_borrow();
        let files = ClientFiles::new(command.clients());
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
        let admission = files.read(None, path.as_bytes(), /* continuation */ true);
        let FileAdmission::Admitted {
            file,
            ..
        } = &admission
        else {
            panic!("a local read must be admitted");
        };
        let file = *file;
        drop(FileOperation::awaited(command, None, admission));
        assert!(deliver_completion(command, file));
        assert!(!deliver_completion(command, file));
    }

    #[test]
    fn write_progress_does_not_complete_a_whole_file_wait() {
        let core = test_fixtures::test_core();
        let (sender, mut wait) = completion::completion();
        let mut operation = FileOperation::Awaited {
            sender: Some(sender),
        };
        operation.dispatch_completion(core.command_borrow(), None, &mut FileCompletionEvent::WriteProgress);
        assert!(
            Pin::new(&mut wait)
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_pending()
        );
    }
}
