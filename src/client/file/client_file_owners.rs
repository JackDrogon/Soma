use std::cell::{Cell, RefCell};

use super::client_file_io::ClientFileIo;
use crate::client::file::{ClientFile, ClientFileRegistry};
use crate::kernel::model_key::ClientFileKey;
use crate::runtime::pending_work::PendingWork;
use crate::runtime::turn_queue::TurnQueue;
use crate::tmux_transport::PeerSender;

/// Exhaustion of the role-local file protocol's positive stream-number range.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum FileStreamAllocationError {
    Exhausted,
}

/// Terminal file completions awaiting driver delivery by registry key.
type FileDoneQueue = TurnQueue<ClientFileKey>;

/// Role-owned file transfers, stream identities and deferred completion keys.
pub struct ClientFileOwners {
    registry: RefCell<ClientFileRegistry>,
    // Keys hold no callback or resource owner; storage destruction still precedes queued keys.
    file_done: RefCell<FileDoneQueue>,
    next_file_stream: Cell<Option<i32>>,
}

impl ClientFileOwners {
    /// Creates empty file/completion stores; stream allocation starts at 3 after standard streams.
    pub fn new() -> Self {
        Self {
            registry: RefCell::new(ClientFileRegistry::default()),
            file_done: RefCell::new(FileDoneQueue::default()),
            next_file_stream: Cell::new(Some(3)),
        }
    }

    /// Rejects even nested reads before a shared file operation.
    pub(crate) fn assert_registry_unborrowed(&self) {
        debug_assert!(
            self.registry
                .try_borrow_mut()
                .is_ok(),
            "nested client file registry access"
        );
    }

    /// Runs one short shared file operation; debug builds reject nested access to this store.
    /// The closure must finish before file I/O, callbacks or owner destruction.
    pub fn with_registry<R>(&self, operation: impl FnOnce(&ClientFileRegistry) -> R) -> R {
        self.assert_registry_unborrowed();
        let registry = self
            .registry
            .borrow();
        operation(&registry)
    }

    /// Runs one short exclusive file operation before I/O, callbacks or removed-owner destruction.
    pub(super) fn with_registry_mut<R>(&self, operation: impl FnOnce(&mut ClientFileRegistry) -> R) -> R {
        let mut registry = self
            .registry
            .borrow_mut();
        operation(&mut registry)
    }

    /// The file borrow cannot escape; callbacks and I/O run after this operation.
    pub(super) fn with_client_file<R>(
        &self,
        key: ClientFileKey,
        operation: impl FnOnce(&mut ClientFile) -> R,
    ) -> Option<R> {
        // On a stale key, captured callbacks must also be dropped outside the borrow.
        let mut operation = Some(operation);
        let result = self.with_registry_mut(|registry| {
            let file = registry.client_file_mut(key)?;
            Some(operation
                .take()
                .unwrap()(file))
        });
        drop(operation);
        result
    }

    /// Takes native I/O state out of storage before servicing it, then restores
    /// it after possible re-entry. Returns `None` for stale keys or missing I/O;
    /// callbacks may wake work but no registry borrow survives the operation.
    pub(super) fn with_client_file_io<R>(
        &self,
        key: ClientFileKey,
        operation: impl FnOnce(&mut ClientFileIo) -> R,
    ) -> Option<R> {
        let mut native = self.with_client_file(key, |file| {
            file.state_mut()
                .take_io()
        })??;
        let result = operation(&mut native);
        self.with_client_file(key, |file| {
            file.state_mut()
                .set_io(Some(native))
        });
        Some(result)
    }

    /// Sends only after releasing the file registry borrow.
    pub(super) fn with_peer<R>(&self, key: ClientFileKey, send: impl FnOnce(Option<&PeerSender>) -> R) -> R {
        let peer = self
            .with_client_file(key, |file| {
                file.peer()
                    .clone()
            })
            .flatten();
        send(peer.as_ref())
    }

    /// Lends the original typed-key FIFO independently of file storage access.
    pub fn file_done(&self) -> &RefCell<FileDoneQueue> {
        &self.file_done
    }

    /// Queues one terminal completion before waking the role; callers enqueue each completion once.
    pub fn enqueue_done(&self, file: ClientFileKey, pending: &PendingWork) {
        self.file_done
            .borrow_mut()
            .push(file);
        pending.wake();
    }

    /// Allocates the next role-local file stream in the legacy `[3, i32::MAX]` range.
    /// Returns `Exhausted` once the last stream number has been issued; numbers are not recycled.
    pub(crate) fn allocate_file_stream(&self) -> std::result::Result<i32, FileStreamAllocationError> {
        let stream = self
            .next_file_stream
            .get()
            .ok_or(FileStreamAllocationError::Exhausted)?;
        self.next_file_stream
            .set(stream.checked_add(1));
        Ok(stream)
    }
}

/// Test hook other contexts' tests use; the exclusive registry borrow is not widened for it.
#[cfg(any(test, feature = "test-support"))]
pub(crate) mod test_hooks {
    use super::ClientFileOwners;
    use crate::client::file::client_file_io::ClientFileIo;
    use crate::client::file::file_operations::file_output_channel;
    use crate::client::file::file_stream::FileStream;
    use crate::client::file::{ClientFile, ClientFileRegistry, FileScope};
    use crate::kernel::model_key::ClientFileKey;
    use crate::runtime::flow::ResourceEpoch;
    use crate::runtime::identity::ResourceId;
    use std::collections::VecDeque;
    use std::fmt::Debug;
    use tokio::sync::watch;

    /// `ClientFileOwners::with_registry_mut`: one short exclusive registry borrow.
    pub fn with_registry_mut<R>(
        owners: &ClientFileOwners,
        operation: impl FnOnce(&mut ClientFileRegistry) -> R,
    ) -> R {
        owners.with_registry_mut(operation)
    }

    /// `ClientFileOwners::allocate_file_stream`; the module-private error type stays unnamed.
    pub fn allocate_file_stream(owners: &ClientFileOwners) -> std::result::Result<i32, impl Debug + PartialEq> {
        owners.allocate_file_stream()
    }

    /// Inserts a file with no client, no peer and no continuation at `stream` in `scope`.
    pub fn insert_file(owners: &ClientFileOwners, scope: FileScope, stream: i32) -> ClientFileKey {
        let file = ClientFile::new(None, None, FileStream::new(stream), false);
        owners.with_registry_mut(|registry| {
            registry
                .try_insert_client_file(scope, stream, file)
                .unwrap_or_else(|_| panic!("fixture file insertion failed"))
        })
    }

    /// Installs pollable-write I/O on `key`: live output and cancel channels, `backlog` still waiting for the task
    /// channel, `unwritten` bytes accepted but not yet written, close not requested. The returned value keeps both
    /// channels' receivers open while it is held.
    pub fn install_pollable_write(
        owners: &ClientFileOwners,
        key: ClientFileKey,
        resource: ResourceId,
        source: ResourceEpoch,
        backlog: VecDeque<Vec<u8>>,
        unwritten: usize,
    ) -> impl Sized {
        let (output, output_receiver) = file_output_channel();
        let (cancel, cancel_receiver) = watch::channel(false);
        owners.with_client_file(key, |file| {
            file.state_mut()
                .set_io(Some(ClientFileIo::PollableWrite {
                    resource,
                    source,
                    output: Some(output),
                    _cancel_guard: cancel,
                    backlog,
                    close_requested: false,
                    unwritten,
                }))
        });
        (output_receiver, cancel_receiver)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::file::file_stream::FileStream;
    use crate::client::file::{ClientFileEvent, FileScope};
    use crate::client::test_support::ClientFixture;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    #[test]
    fn stream_allocation_uses_the_last_positive_c_int_then_exhausts() {
        let files = ClientFileOwners::new();
        files
            .next_file_stream
            .set(Some(i32::MAX));

        assert_eq!(files.allocate_file_stream(), Ok(i32::MAX));
        assert_eq!(files.allocate_file_stream(), Err(FileStreamAllocationError::Exhausted));
    }

    /// Callback storage accepts a non-root host without requiring it to implement Default.
    #[test]
    fn callback_slot_accepts_a_host_without_default() {
        struct Host {
            consumed: usize,
        }

        let host = Host {
            consumed: 2,
        };
        let files = ClientFileOwners::new();
        let file = ClientFile::new(None, None, FileStream::new(3), true);
        let callback =
            |host: &Host, client: Option<crate::kernel::model_key::ClientKey>, event: ClientFileEvent<'_>| {
                assert!(client.is_none());
                let ClientFileEvent::Data {
                    bytes,
                } = event
                else {
                    panic!("unexpected file event");
                };
                assert_eq!(bytes, b"raw\0\xff");
                host.consumed
            };
        let key = files.with_registry_mut(|registry| {
            registry
                .try_insert_client_file(FileScope::Role, 3, file)
                .unwrap_or_else(|_| panic!("failed to register callback file"))
        });
        let available = files
            .with_client_file(key, |file| {
                file.state_mut()
                    .continuation_mut()
                    .begin()
            })
            .unwrap();
        assert!(available);
        assert_eq!(
            callback(
                &host,
                None,
                ClientFileEvent::Data {
                    bytes: b"raw\0\xff"
                }
            ),
            2
        );
    }

    /// Shared owner access preserves the root entry's rejection of nested shared borrows.
    #[cfg(debug_assertions)]
    #[test]
    fn shared_registry_access_rejects_nested_shared_access() {
        let files = ClientFileOwners::new();
        let panic = catch_unwind(AssertUnwindSafe(|| files.with_registry(|_| files.with_registry(|_| ()))));
        assert!(panic.is_err());
    }

    /// The owner and the existing root entry still borrow the exact same cell.
    #[cfg(debug_assertions)]
    #[test]
    fn owner_access_rejects_a_registry_borrow_held_by_the_root() {
        let fixture = ClientFixture::new();
        let files = fixture
            .borrow()
            .files();
        let panic = catch_unwind(AssertUnwindSafe(|| {
            fixture
                .borrow()
                .files()
                .with_registry(|_| files.with_registry(|_| ()))
        }));
        assert!(panic.is_err());
    }
}
