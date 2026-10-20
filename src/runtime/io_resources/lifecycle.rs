/// Resource admission and retirement state, not a statement that all OS resources are gone.
/// Quiescing retains its intent while joins, data fences, and outstanding borrowers are checked;
/// suspended resources keep their root and faulted ones require explicit cleanup.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResourceLifecycle {
    Active,
    Quiescing(QuiesceIntent),
    Suspended,
    Closed,
    Faulted(ResourceFault),
}

/// Requested outcome after task/data barriers and borrowed roots have been released.
/// Suspend retains the descriptor for a new epoch; close removes and drops the root.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum QuiesceIntent {
    Suspend,
    Close,
}

/// Completed retirement intent: either a retained suspended root or a removed, dropped root.
pub enum QuiesceOutcome {
    Suspended,
    Closed,
}

/// Terminal resource fault recorded for explicit cleanup rather than transparent task restart.
/// Recording a fault does not itself close the descriptor or settle tracked joins.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResourceFault {
    OutstandingLease,
    TaskFailed(TaskFailure),
    ProtocolViolation,
}

/// Driver classification of a failed Tokio join, separate from a task's returned I/O cause.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TaskFailure {
    Cancelled,
    Panicked,
    JoinError,
}
