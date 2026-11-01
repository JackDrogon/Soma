use soma_runtime::io_resources::lifecycle::QuiesceIntent;

/// Terminal transport lifecycle mirrored alongside the role's resource table.
/// Quiescing waits for active-task retirement, then restoration, before suspend/close can complete.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TtyNativeLifecycle {
    /// No terminal resource has been registered with the role yet.
    #[default]
    Unregistered,
    /// A registered terminal is waiting for its first transport startup.
    Idle,
    /// The admitted transport task owns the active terminal I/O lease.
    Active,
    /// Transport retirement and restoration must finish before the requested stop completes.
    Quiescing {
        /// Whether the pending barrier retains the resource for resume or closes it.
        intent: QuiesceIntent,
        /// Whether restoration was admitted or skipped because no active modes needed restoring.
        restore_started: bool,
    },
    /// Terminal restoration completed and the retained resource is available for resume.
    Suspended,
    /// The close barrier completed and the terminal resource is retired.
    Closed,
}
