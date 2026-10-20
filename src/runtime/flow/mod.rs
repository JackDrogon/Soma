//! Bounded write acknowledgements, terminal fences, and transport payload accounting.

mod core_flow_state;
mod data_entry_receiver;
mod data_entry_sender;
mod pending_write;
mod resource_flow_producer;
mod transit_bytes;
mod transport_progress;
mod write_protocol;

pub(crate) use core_flow_state::{CoreFlowState, ExitObservation};
pub use core_flow_state::{FlowProtocolError, IoTaskExit};
pub use data_entry_receiver::{DataEntryReceiver, TryDataEntry, data_entry};
pub use data_entry_sender::DataEntrySender;
pub use pending_write::PendingWrite;
pub use resource_flow_producer::ResourceFlowProducer;
pub use transit_bytes::TransitBytes;
pub use transport_progress::TtyDiscard;
pub use transport_progress::{TransportProgress, TtyChunkSequence};
pub use write_protocol::WriteSequence;
pub use write_protocol::WriteTerminalFence;
pub use write_protocol::{DataFact, IoFailure, ResourceEpoch, TerminalCause};

pub(crate) const DATA_ENTRY_MESSAGE_CAPACITY: usize = 64;
