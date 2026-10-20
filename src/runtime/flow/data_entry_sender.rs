use tokio::sync::mpsc;

use super::DataFact;

/// Cloneable producer handle for the role's bounded shared write-acknowledgement queue.
/// Its capacity bounds facts, not bytes; dropping this handle does not join a producer task.
#[derive(Clone)]
pub struct DataEntrySender {
    sender: mpsc::Sender<DataFact>,
}

impl DataEntrySender {
    /// Wraps the sending half of the role's shared write-progress queue.
    pub(crate) fn new(sender: mpsc::Sender<DataFact>) -> Self {
        Self {
            sender,
        }
    }

    /// Borrows the queue sender without reserving capacity or publishing a fact.
    pub(crate) fn sender(&self) -> &mpsc::Sender<DataFact> {
        &self.sender
    }

    /// Report the shared write acknowledgement entry's message slots.
    ///
    /// `queued` comes from the receiver because the sender cannot tell a
    /// message already in the queue from a permit a producer still holds; the
    /// difference is what makes an unreleased reservation visible.
    #[cfg(soma_internal_resource_probe)]
    pub fn census(&self, census: &mut crate::runtime::census::ResourceCensus, queued: usize) {
        census.add_message_slots(
            self.sender
                .max_capacity(),
            self.sender
                .capacity(),
            queued,
        );
    }
}
