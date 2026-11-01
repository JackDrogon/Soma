//! Bounded write acknowledgements, terminal fences, and transport payload accounting.

/// The core-side ledger that checks write acknowledgements and exit fences.
pub mod core_flow_state;
/// The receiving end of the role's write-acknowledgement queue.
pub mod data_entry_receiver;
/// The producer handle of the role's write-acknowledgement queue.
pub mod data_entry_sender;
/// Bytes a transport task is writing out, with the cursor of what the descriptor has taken.
pub mod pending_write;
/// The task-local write publication cursor of one resource epoch.
pub mod resource_flow_producer;
/// Bytes on their way from a task to the owner that will keep them.
pub mod transit_bytes;
/// Submission identities and progress of a transport's output chunks.
pub mod transport_progress;
/// Write protocol values: resource epochs, write sequences and terminal fences.
pub mod write_protocol;

pub(crate) const DATA_ENTRY_MESSAGE_CAPACITY: usize = 64;
