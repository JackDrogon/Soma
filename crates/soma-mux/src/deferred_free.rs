use soma_id::model_key::{ClientKey, PaneKey, SessionKey, WinLinkKey};

/// A registry owner queued for reclamation after the current dispatch returns.
/// Keys identify existing allocations without owning them; the driver resolves them at a turn boundary.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeferredFree {
    /// Reclaim a client owner at the driver boundary after its final pin is released.
    Client(ClientKey),
    /// Reclaim a removed pane's model and associated state at the driver boundary.
    Pane(PaneKey),
    /// Reclaim a destroyed session's storage and option-monitor leases at the driver boundary.
    Session(SessionKey),
    /// Remove a detached session-to-window link from the registry at the driver boundary.
    WinLink(WinLinkKey),
}

/// Where the role queues owners for reclamation; the role drains the queue at its next safe point.
pub trait DeferredFreeQueue {
    /// Commits the entry, then wakes the role so a waiting driver reaches its safe point.
    fn defer_free(&self, deferred: DeferredFree);
}
