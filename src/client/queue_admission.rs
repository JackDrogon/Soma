use crate::client::Client;
use crate::client::client_state::ClientState;
use crate::kernel::log_key::LogKey;
use crate::kernel::model_key::{ClientKey, ClientPin};
use crate::kernel::queue_item::QueueItemId;
use crate::platform::log::LogBytes;
use crate::queue::{QueueItem, QueueItemBatch, QueueOwner, QueueStore};

/// Admits queue work with one client pin per item, without borrowing the application root.
pub struct QueueAdmission<'a> {
    clients: &'a ClientState,
    store: &'a QueueStore,
}

impl<'a> QueueAdmission<'a> {
    /// Combines the client pin issuer and queue storage without retaining either borrow guard.
    pub fn new(clients: &'a ClientState, store: &'a QueueStore) -> Self {
        Self {
            clients,
            store,
        }
    }

    /// Checks the live queue selection, rejecting client-owned items after their client leaves the active list.
    /// Item storage is released before client liveness is sampled, then queue selection is rechecked.
    pub fn is_current(&self, id: QueueItemId) -> bool {
        self.store
            .is_current(id, |client| {
                self.clients
                    .assert_registry_unborrowed();
                let clients = self
                    .clients
                    .registry()
                    .borrow();
                clients
                    .active_client(client)
                    .is_some()
            })
    }

    /// Appends a batch to the named client's queue, or to the global queue for `None`.
    /// Port of `cmdq_append()`; each admitted item owns its own client pin.
    pub fn append(&self, client: Option<ClientKey>, batch: QueueItemBatch) -> QueueItemId {
        self.clients
            .assert_registry_unborrowed();
        let (owner, queue_name) = {
            let clients = self
                .clients
                .registry()
                .borrow();
            let client = client.map(|key| {
                clients
                    .client(key)
                    .expect("queued client is registered")
            });
            let owner = match client {
                Some(client) => QueueOwner::Client(
                    client
                        .key()
                        .expect("queued client has no model key"),
                ),
                None => QueueOwner::Global,
            };
            (owner, cmdq_name(client))
        };
        let mut last = None;
        for mut owned in batch.into_inner() {
            let pin = self.retain_client(client);
            let (id, name) = owned.attach_queue(pin, client, owner);
            self.store
                .insert_item(owned);
            self.store
                .with_queue(owner, |queue| queue.append(id));
            crate::log_debug!("cmdq_append {}: {}", LogBytes::new(&queue_name), LogBytes::new(name.as_slice()));
            last = Some(id);
        }
        last.expect("queue item batch is empty")
    }

    /// Inserts in batch order using the anchor item's invoking client, not its queue owner.
    /// Port of `cmdq_insert_after()`; returns the last inserted item for subsequent insertions.
    pub fn insert_after(&self, after: QueueItemId, batch: QueueItemBatch) -> QueueItemId {
        let (client, owner, mut after_name) = self
            .store
            .with_item(after, QueueItem::insertion_anchor);
        self.clients
            .assert_registry_unborrowed();
        let queue_name = {
            let clients = self
                .clients
                .registry()
                .borrow();
            cmdq_name(client.and_then(|key| clients.client(key)))
        };
        let position = self
            .store
            .with_queue(owner, |queue| queue.position(after));
        let mut last = after;
        for (offset, mut owned) in batch
            .into_inner()
            .into_iter()
            .enumerate()
        {
            let pin = self.retain_client(client);
            let (id, name) = owned.attach_queue(pin, client, owner);
            self.store
                .insert_item(owned);
            self.store
                .with_queue(owner, |queue| queue.insert(position + offset + 1, id));
            crate::log_debug!(
                "cmdq_insert_after {}: {} after {}",
                LogBytes::new(&queue_name),
                LogBytes::new(name.as_slice()),
                LogBytes::new(after_name.as_slice()),
            );
            last = id;
            after_name = name;
        }
        last
    }

    /// Acquires each admission pin before publishing its item to queue storage.
    fn retain_client(&self, client: Option<ClientKey>) -> Option<ClientPin> {
        let client = client?;
        let mut clients = self
            .clients
            .registry()
            .borrow_mut();
        Some(
            clients
                .retain(client)
                .unwrap_or_else(|_| crate::fatalx!("failed to pin client")),
        )
    }
}

/// Names the client queue for logging, preserving `cmdq_name()`'s 256-byte fatal boundary.
pub fn cmdq_name(client: Option<&Client>) -> Vec<u8> {
    let Some(client) = client else {
        return b"<global>".to_vec();
    };
    let mut name = b"<".to_vec();
    match client.assigned_name() {
        Some(assigned) => name.extend_from_slice(assigned.as_ref()),
        None => name.extend_from_slice(format!("{}", LogKey::new(client.key())).as_bytes()),
    }
    name.push(b'>');
    if name.len() >= 256 {
        crate::fatalx!("xsnprintf: overflow");
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::driver::{RoleDriver, run_role};
    use crate::client::test_support::register_test_client;
    use crate::command::queue::cmdq_next;
    use crate::command::test_support::empty_command;

    #[test]
    fn insertion_pins_the_anchor_client_without_replacing_its_original_queue_pin() {
        run_role(|| async {
            let owner = crate::app::core::test_support::test_core();
            let core = owner.shared_state();
            let clients = core.client_borrow();
            let queue_client = register_test_client(&core, b"queue");
            let invoking_client = register_test_client(&core, b"invoking");
            let admission = clients.admission();
            let anchor = admission.append(Some(queue_client), empty_command(&core));
            let tail = admission.append(Some(queue_client), empty_command(&core));
            let store = clients.queue();
            store.with_item_mut(anchor, |item| item.set_client(Some(invoking_client)));
            let mut batch = empty_command(&core);
            let first = batch
                .items()
                .front()
                .unwrap()
                .id();
            batch
                .items_mut()
                .extend(empty_command(&core).into_inner());
            let last = admission.insert_after(anchor, batch);
            store.with_queue(QueueOwner::Client(queue_client), |queue| {
                assert_eq!(queue.items(), &[anchor, first, last, tail]);
            });
            for id in [first, last] {
                store.with_item(id, |item| {
                    assert_eq!(item.client(), Some(invoking_client));
                    assert_eq!(item.queue_owner(), Some(QueueOwner::Client(queue_client)));
                });
            }
            assert_eq!(clients.with_clients(|clients| clients.client_pins(queue_client)), Some(3));
            assert_eq!(clients.with_clients(|clients| clients.client_pins(invoking_client)), Some(3));
            let mut driver = RoleDriver::start(owner).unwrap();
            assert_eq!(cmdq_next(core.command_borrow(), Some(queue_client), &mut driver.io_context()), 4);
            assert_eq!(clients.with_clients(|clients| clients.client_pins(queue_client)), Some(1));
            assert_eq!(clients.with_clients(|clients| clients.client_pins(invoking_client)), Some(1));
            driver
                .shutdown()
                .await
                .unwrap();
        })
        .unwrap();
    }
}
