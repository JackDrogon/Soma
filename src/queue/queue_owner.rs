use crate::kernel::model_key::ClientKey;

/// Identifies a command queue without borrowing its storage.
/// Global work and each client's work have distinct queues under one role root.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum QueueOwner {
    Global,
    Client(ClientKey),
}
