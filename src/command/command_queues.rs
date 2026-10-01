use std::sync::Arc;

use crate::app::core::CoreState;
use crate::app::driver::IoContext;
use crate::app::log::LogBytes;
use crate::app::server_client::server_client_unref;
use crate::command::cmd::{CmdFlow, CmdResult};
use crate::mux::model::ClientKey;
use crate::platform::bytes::ByteWriter;

use super::cmd_queue::{
    DeferredCompletion, ItemLifecycle, QueueItemBatch, QueueItemHandle, QueueItemId, QueueOwner, RetainedClient,
    cmdq_error_fmt_for, cmdq_name, cmdq_next, retain_queue_client,
};

/// Queue orchestration over a role root, with storage borrows released before command effects.
#[derive(Clone, Copy)]
pub(crate) struct CommandQueues<'a> {
    core: &'a CoreState,
}

impl<'a> CommandQueues<'a> {
    /// Borrows the root without retaining a command-state or registry guard.
    pub(crate) fn new(core: &'a CoreState) -> Self {
        Self {
            core,
        }
    }

    /// Binds a queue item's identity to the root that owns it.
    pub(crate) fn item(&self, id: QueueItemId) -> QueueItemHandle<'a> {
        QueueItemHandle {
            core: self.core,
            id,
        }
    }

    /// Finds an item only while current in the global or a live client's queue.
    pub(crate) fn find_waiting(&self, id: QueueItemId) -> Option<QueueItemHandle<'a>> {
        let item = self.item(id);
        item.is_current()
            .then_some(item)
    }

    /// Reports an error without attributing it to an item or source command.
    pub(crate) fn report_queue_error(&self, build: impl FnOnce(&mut ByteWriter)) {
        cmdq_error_fmt_for(self.core, None, None, build)
    }

    /// Appends a batch to the named client's queue, or to the global queue for `None`.
    pub(crate) fn append(&self, client: Option<ClientKey>, batch: QueueItemBatch) -> QueueItemId {
        let (owner, queue_name) = self
            .core
            .with_registry(|registry| {
                let client = client.map(|key| {
                    registry
                        .client(key)
                        .expect("queued client is registered")
                });
                (QueueOwner::for_client(client), cmdq_name(client))
            });
        retain_queue_client(
            self.core,
            client,
            batch
                .0
                .len(),
        );
        let commands = self
            .core
            .command_state();
        let mut last = None;
        for mut owned in batch.0 {
            owned.client = client;
            owned.retained_client = client.map(|client| RetainedClient::from_retained(self.core, client));
            owned.queue_owner = Some(owner);
            let id = owned.id;
            let name = Arc::clone(&owned.name);
            commands.insert_item(owned);
            commands.with_queue(owner, |queue| {
                queue
                    .items
                    .push_back(id)
            });
            crate::log_debug!("cmdq_append {}: {}", LogBytes(&queue_name), LogBytes(name.as_slice()));
            last = Some(id);
        }
        last.expect("queue item batch is empty")
    }

    /// Inserts a batch after `after` without reversing its items; returns its last item.
    pub(crate) fn insert_after(&self, after: QueueItemId, batch: QueueItemBatch) -> QueueItemId {
        let commands = self
            .core
            .command_state();
        let (item_client, owner, mut after_name) = commands.with_item(after, |item| {
            (
                item.client,
                item.queue_owner
                    .expect("item is not queued"),
                Arc::clone(&item.name),
            )
        });
        let client = match owner {
            QueueOwner::Global => None,
            QueueOwner::Client(client) => Some(client),
        };
        retain_queue_client(
            self.core,
            client,
            batch
                .0
                .len(),
        );
        let queue_name = self
            .core
            .with_registry(|registry| cmdq_name(client.and_then(|key| registry.client(key))));
        let position = commands.with_queue(owner, |queue| queue.position(after));
        let mut last = after;
        for (offset, mut owned) in batch
            .0
            .into_iter()
            .enumerate()
        {
            owned.client = item_client;
            owned.retained_client = item_client.map(|client| RetainedClient::from_retained(self.core, client));
            owned.queue_owner = Some(owner);
            let id = owned.id;
            let name = Arc::clone(&owned.name);
            commands.insert_item(owned);
            let position = position + offset + 1;
            commands.with_queue(owner, |queue| {
                queue
                    .items
                    .insert(position, id)
            });
            crate::log_debug!(
                "cmdq_insert_after {}: {} after {}",
                LogBytes(&queue_name),
                LogBytes(name.as_slice()),
                LogBytes(after_name.as_slice()),
            );
            last = id;
            after_name = name;
        }
        last
    }

    /// Releases a waiting item; other lifecycle states remain unchanged.
    pub(crate) fn continue_item(&self, id: QueueItemId) {
        self.core
            .command_state()
            .with_item_mut(id, |item| {
                if item.lifecycle == ItemLifecycle::Waiting {
                    item.lifecycle = ItemLifecycle::Fired;
                }
            });
    }

    /// Retains a dispatched command's client until its deferred completion arrives.
    pub(crate) fn defer_completion(&self, id: QueueItemId) -> bool {
        let commands = self
            .core
            .command_state();
        let Some((owner, client)) = commands.with_item(id, |item| {
            if !item.can_defer() {
                return None;
            }
            Some((
                item.queue_owner
                    .expect("item is not queued"),
                item.client,
            ))
        }) else {
            return false;
        };
        if !commands.with_queue(owner, |queue| queue.current == Some(id)) {
            return false;
        }
        retain_queue_client(
            self.core,
            self.item(id)
                .client_key(),
            1,
        );
        commands.with_item_mut(id, |item| {
            item.deferred_completion = Some(DeferredCompletion {
                retained_client: client.map(|client| RetainedClient::from_retained(self.core, client)),
            })
        });
        true
    }

    /// Finishes deferred effects and drains the item's queue, including a lost client's retained queue.
    pub(crate) fn complete_pending(&self, item: QueueItemId, result: CmdResult, io: &mut IoContext<'_>) -> bool {
        if result == Ok(CmdFlow::Wait) {
            return false;
        }
        let commands = self
            .core
            .command_state();
        let Some((completion, queue_client)) = commands
            .with_item_mut(item, |queue_item| Some((queue_item.take_deferred_completion()?, queue_item.client)))
        else {
            return false;
        };
        // Keep the queue's client alive until draining ends, even when it has detached.
        retain_queue_client(self.core, queue_client, 1);
        self.item(item)
            .finish_command(result, completion.client(), false);
        if result.is_err() {
            drop(commands.remove_group(item));
        }
        drop(completion);
        self.continue_item(item);
        cmdq_next(queue_client, io);
        io.request_core_turn();
        if let Some(client) = queue_client {
            server_client_unref(io.core(), client);
        }
        true
    }

    /// The item a client's queue is running, or none while idle or waiting.
    pub(crate) fn running(&self, client: Option<ClientKey>) -> Option<QueueItemId> {
        let owner = match client {
            Some(client) => QueueOwner::Client(client),
            None => QueueOwner::Global,
        };
        let commands = self
            .core
            .command_state();
        let current = commands.with_queue(owner, |queue| queue.current)?;
        let lifecycle = commands.with_item(current, |item| item.lifecycle);
        (lifecycle != ItemLifecycle::Waiting).then_some(current)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod current_item {
        use super::*;

        /// Given an empty root queue, when queried, then neither an unknown item nor a running item is found.
        #[test]
        fn empty_queues_have_no_current_item() {
            // Given
            let core = crate::app::core::test_core();
            let queues = CommandQueues::new(&core);

            // When / Then
            assert!(
                queues
                    .find_waiting(QueueItemId::from_raw(1))
                    .is_none(),
                "unknown item was found"
            );
            assert_eq!(queues.running(None), None, "empty global queue has no running item");
        }
    }
}
