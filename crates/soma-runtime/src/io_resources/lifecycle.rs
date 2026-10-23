/// Resource admission and retirement state, not a statement that all OS resources are gone.
/// Quiescing retains its intent while joins, data fences, and outstanding borrowers are checked;
/// suspended resources keep their root and faulted ones require explicit cleanup.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResourceLifecycle {
    /// Normal task and lease admission is open for the resource's current I/O epoch.
    Active,
    /// Normal admission has stopped while the attached suspend or close intent waits on retirement barriers.
    Quiescing(QuiesceIntent),
    /// The root is retained without active admission and can resume under a fresh I/O epoch.
    Suspended,
    /// The table has retired the resource identity and no longer owns its root.
    Closed,
    /// An invariant or task failure stopped normal use; the retained root requires explicit cleanup.
    Faulted(ResourceFault),
}

/// Requested outcome after task/data barriers and borrowed roots have been released.
/// Suspend retains the descriptor for a new epoch; close removes and drops the root.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum QuiesceIntent {
    /// Retain the descriptor after retirement barriers clear, allowing a later resume with a new epoch.
    Suspend,
    /// Remove the table entry and drop its descriptor root after retirement barriers clear.
    Close,
}

/// Completed retirement intent: either a retained suspended root or a removed, dropped root.
pub enum QuiesceOutcome {
    /// Retirement barriers cleared and the root remains owned in the suspended state.
    Suspended,
    /// Retirement barriers cleared and the uniquely owned descriptor root was removed and dropped.
    Closed,
}

/// Terminal resource fault recorded for explicit cleanup rather than transparent task restart.
/// Recording a fault does not itself close the descriptor or settle tracked joins.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResourceFault {
    /// A root was still borrowed when retirement expected unique ownership after its task/data barriers.
    OutstandingLease,
    /// A supervised task failed to join successfully; the attached classification identifies why.
    TaskFailed(TaskFailure),
    /// Task identity, write acknowledgement ordering, or terminal fence validation failed.
    ProtocolViolation,
}

/// Driver classification of a failed Tokio join, separate from a task's returned I/O cause.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TaskFailure {
    /// Tokio reported cancellation before the task returned its normal exit value.
    Cancelled,
    /// Tokio reported that the task unwound with a panic instead of returning an exit value.
    Panicked,
    /// The join failed without being classified as cancellation or panic.
    JoinError,
}
