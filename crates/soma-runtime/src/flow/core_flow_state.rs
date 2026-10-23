use super::{DataFact, ResourceEpoch, WriteSequence, WriteTerminalFence};
use crate::identity::PhysicalOffset;

/// Invalid acknowledgement or exit ordering detected by the core-side flow ledger.
/// These errors classify stale identity, sequence/offset disagreement, and incompatible exit fences.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FlowProtocolError {
    /// The acknowledgement names a different resource identity or I/O epoch from this flow.
    StaleFact,
    /// The acknowledgement is not the next publication expected by the consumed-write cursor.
    UnexpectedWriteSequence {
        /// Next acknowledgement number required before the consumed cursor can advance.
        expected: WriteSequence,
        /// Acknowledgement number carried by the rejected fact.
        actual: WriteSequence,
    },
    /// Accepting another acknowledgement would overflow this epoch's sequence rather than wrap it.
    WriteSequenceExhausted,
    /// A fact did not advance the byte offset, or an exit fence fell behind already consumed bytes.
    PhysicalOffsetRegressed,
    /// A terminal fence was already recorded for this resource epoch.
    DuplicateExit,
    /// The exit's write fence names a different resource incarnation from the exit itself.
    MismatchedExitFence,
}

/// Whether a join output belongs to this flow's epoch; stale output does not install a terminal fence.
pub(crate) enum ExitObservation {
    Stale,
    Current,
}

/// Owned successful join output identifying an epoch and its final write-publication fence.
/// It contains no lease or fd; observing it settles join bookkeeping but may leave data pending.
pub struct IoTaskExit {
    source: ResourceEpoch,
    write_fence: WriteTerminalFence,
}

impl IoTaskExit {
    /// Package a task's source and final fence; observation validates that their identities agree.
    pub fn new(source: ResourceEpoch, write_fence: WriteTerminalFence) -> Self {
        Self {
            source,
            write_fence,
        }
    }

    /// The incarnation that produced this join result; does not assert its terminal fence was consumed.
    pub(crate) const fn source(&self) -> ResourceEpoch {
        self.source
    }
}

/// Driver-side consumed write cursor and optional observed exit fence for one epoch.
/// The fence may arrive before queued facts; completion waits for both sequence and physical offset.
pub(crate) struct CoreFlowState {
    source: ResourceEpoch,
    next_write: WriteSequence,
    physical_offset: PhysicalOffset,
    terminal: Option<TerminalState>,
}

/// Observed task termination retained until its published write progress has been consumed.
struct TerminalState {
    write_fence: WriteTerminalFence,
}

impl CoreFlowState {
    /// Start a fresh epoch with no consumed acknowledgements and no observed terminal fence.
    pub(crate) const fn new(source: ResourceEpoch) -> Self {
        Self {
            source,
            next_write: WriteSequence::ZERO,
            physical_offset: PhysicalOffset::ZERO,
            terminal: None,
        }
    }

    /// Consume the next acknowledgement and return whether an observed exit fence is now satisfied.
    /// Reject stale sources, unexpected sequences, non-increasing offsets, and sequence overflow
    /// before changing the consumed cursor.
    pub(crate) fn consume(&mut self, fact: DataFact) -> std::result::Result<bool, FlowProtocolError> {
        if fact.source() != self.source {
            return Err(FlowProtocolError::StaleFact);
        }
        if fact.sequence() != self.next_write {
            return Err(FlowProtocolError::UnexpectedWriteSequence {
                expected: self.next_write,
                actual: fact.sequence(),
            });
        }
        if fact.physical_offset() <= self.physical_offset {
            return Err(FlowProtocolError::PhysicalOffsetRegressed);
        }
        self.next_write = self
            .next_write
            .checked_next()
            .ok_or(FlowProtocolError::WriteSequenceExhausted)?;
        self.physical_offset = fact.physical_offset();
        Ok(self.terminal_ready())
    }

    /// Retain a current epoch's exit fence without advancing the consumed data cursor.
    /// Stale output is ignored; mismatched source, duplicate exit, or a final offset behind
    /// consumed progress is a protocol error. A current exit is not necessarily complete yet.
    pub(crate) fn observe_exit(
        &mut self,
        exit: IoTaskExit,
    ) -> std::result::Result<ExitObservation, FlowProtocolError> {
        if exit.source != self.source {
            return Ok(ExitObservation::Stale);
        }
        if exit
            .write_fence
            .source()
            != self.source
        {
            return Err(FlowProtocolError::MismatchedExitFence);
        }
        if self
            .terminal
            .is_some()
        {
            return Err(FlowProtocolError::DuplicateExit);
        }
        if exit
            .write_fence
            .physical_offset()
            < self.physical_offset
        {
            return Err(FlowProtocolError::PhysicalOffsetRegressed);
        }

        self.terminal = Some(TerminalState {
            write_fence: exit.write_fence,
        });
        Ok(ExitObservation::Current)
    }

    /// Check that an exit was observed and both consumed cursors exactly match its final fence.
    /// Join observation alone cannot make this true while acknowledgements remain queued.
    pub(crate) fn terminal_ready(&self) -> bool {
        let Some(terminal) = &self.terminal else {
            return false;
        };
        self.next_write
            == terminal
                .write_fence
                .next_sequence()
            && self.physical_offset
                == terminal
                    .write_fence
                    .physical_offset()
    }

    /// Identify an observed exit whose data fence still blocks resource retirement.
    pub(crate) fn terminal_pending(&self) -> bool {
        self.terminal
            .is_some()
            && !self.terminal_ready()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CoreFlowState, DataFact, ExitObservation, FlowProtocolError, IoTaskExit, PhysicalOffset, WriteSequence,
    };
    use crate::flow::{ResourceFlowProducer, TerminalCause, TryDataEntry, data_entry};
    use crate::test_support::source;

    #[test]
    fn stale_join_does_not_set_the_current_terminal_fence() {
        let stale_source = source(1, 1);
        let current_source = source(1, 2);
        let (entry, _receiver) = data_entry();
        let producer = ResourceFlowProducer::new(stale_source, entry);

        let exit = IoTaskExit::new(stale_source, producer.write_fence(TerminalCause::Cancelled));
        let mut core = CoreFlowState::new(current_source);
        assert!(matches!(
            core.observe_exit(exit)
                .expect("stale exit caused protocol error"),
            ExitObservation::Stale
        ));
        assert!(!core.terminal_ready());
    }

    #[tokio::test(flavor = "current_thread")]
    async fn out_of_order_and_regressing_facts_are_explicit_protocol_errors() {
        let endpoint = source(1, 1);
        let (entry, mut receiver) = data_entry();
        let mut producer = ResourceFlowProducer::new(endpoint, entry);
        producer
            .report_write(1)
            .await
            .expect("publish skipped write");
        assert!(matches!(receiver.try_recv_entry(), TryDataEntry::Ready(_)));
        producer
            .report_write(3)
            .await
            .expect("publish out-of-order write");
        let mut core = CoreFlowState::new(endpoint);
        let TryDataEntry::Ready(fact) = receiver.try_recv_entry() else {
            panic!("out-of-order write disappeared");
        };
        assert_eq!(
            core.consume(fact),
            Err(FlowProtocolError::UnexpectedWriteSequence {
                expected: WriteSequence::ZERO,
                actual: WriteSequence::ZERO
                    .checked_next()
                    .unwrap()
            })
        );
        let regressing = DataFact::new(endpoint, WriteSequence::ZERO, PhysicalOffset::ZERO);
        assert_eq!(core.consume(regressing), Err(FlowProtocolError::PhysicalOffsetRegressed));
    }
}
