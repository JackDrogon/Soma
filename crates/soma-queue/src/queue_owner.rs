use soma_kernel::model_key::ClientKey;

/// Identifies a command queue without borrowing its storage.
/// Global work and each client's work have distinct queues under one role root.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum QueueOwner {
    /// Role-wide work not stored in an individual client's queue.
    Global,
    /// Work ordered within the queue belonging to this client identity.
    Client(ClientKey),
}
