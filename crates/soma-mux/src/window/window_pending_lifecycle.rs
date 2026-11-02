use std::collections::VecDeque;

use soma_id::model_key::{PaneKey, WindowKey};

use super::pane_close_slots::PaneCloseAction;
use crate::spawn::owned_respawn_request::OwnedRespawnRequest;

/// Owned pane action or later window respawn serialized behind a window's active lifecycle.
/// Pane keys do not pin storage; request payloads keep their own cleanup/completion obligations.
pub enum WindowQueuedAction {
    /// Defers one pane's lifecycle action until the active window respawn completes.
    Pane {
        /// Non-owning target key, rechecked when the action leaves the window FIFO.
        pane: PaneKey,
        /// Owned operation to forward to the pane or return for cancellation if it vanished.
        action: PaneCloseAction,
    },
    /// Defers a whole-window respawn that will capture its own closing slots.
    Respawn(OwnedRespawnRequest),
}

/// Outcome of advancing a window FIFO by one action; callers keep advancing only after
/// `Forwarded` or `Unqueued`. An unqueued action belonged to a pane that vanished, so
/// completing or cancelling its request is the caller's.
pub enum WindowLifecycleStep {
    /// A live pane accepted the action; the caller may advance the window FIFO again.
    Forwarded,
    /// The target pane vanished, leaving the caller responsible for resolving the owned action.
    Unqueued(PaneCloseAction),
    /// A queued window respawn became active; wait for its close phase before advancing again.
    RespawnStarted,
    /// The FIFO is exhausted and lifecycle state is cleared; the caller releases the window pin.
    Cleared,
}

/// Window-owned respawn request and FIFO of actions deferred behind it.
/// Root orchestration holds one temporary window pin for the lifetime of this state,
/// independently of session links; the request remains visible until its streams close.
pub struct WindowPendingLifecycle {
    window: WindowKey,
    respawn: Option<OwnedRespawnRequest>,
    queued: VecDeque<WindowQueuedAction>,
}

impl WindowPendingLifecycle {
    /// Records the owner/request; slot capture waits for earlier pane lifecycles.
    pub(super) fn new(window: WindowKey, respawn: Option<OwnedRespawnRequest>) -> Self {
        Self {
            window,
            respawn,
            queued: VecDeque::new(),
        }
    }

    /// Window identity retained by orchestration's separate lifecycle pin.
    pub(super) fn window(&self) -> WindowKey {
        self.window
    }

    /// Takes ownership of a later action at the FIFO tail without advancing the active lifecycle.
    pub(super) fn enqueue(&mut self, action: WindowQueuedAction) {
        self.queued
            .push_back(action);
    }

    /// Transfers the oldest deferred action, or `None` when drained; does not execute it.
    pub(super) fn next_action(&mut self) -> Option<WindowQueuedAction> {
        self.queued
            .pop_front()
    }

    /// A queued respawn starts a fresh close phase; its request stays owner-visible until closure.
    pub(super) fn begin_respawn(&mut self, request: OwnedRespawnRequest) {
        self.respawn = Some(request);
    }

    /// Whether the current lifecycle still owns a respawn request, excluding later queued requests.
    pub(super) fn has_respawn(&self) -> bool {
        self.respawn
            .is_some()
    }

    /// Transfers the current respawn request for execution after its window streams close.
    /// Requires an active request; command completion and pin cleanup transfer with the value.
    ///
    /// # Panics
    /// Panics if no current respawn request remains.
    pub(super) fn take_respawn(&mut self) -> OwnedRespawnRequest {
        self.respawn
            .take()
            .expect("completed window lifecycle lost its respawn request")
    }
}

/// Test hooks other crates' tests use as well; nothing here is widened for them.
#[cfg(test)]
pub mod test_hooks {
    use soma_id::model_key::WindowKey;

    use super::{WindowPendingLifecycle, WindowQueuedAction};
    use crate::spawn::owned_respawn_request::OwnedRespawnRequest;

    /// A window lifecycle owning `respawn`, with no captured slots and an empty FIFO.
    pub fn new(window: WindowKey, respawn: Option<OwnedRespawnRequest>) -> WindowPendingLifecycle {
        WindowPendingLifecycle::new(window, respawn)
    }

    /// Appends a later action at the FIFO tail without advancing the lifecycle.
    pub fn enqueue(pending: &mut WindowPendingLifecycle, action: WindowQueuedAction) {
        pending.enqueue(action);
    }

    /// Transfers the oldest deferred action without executing it.
    pub fn next_action(pending: &mut WindowPendingLifecycle) -> Option<WindowQueuedAction> {
        pending.next_action()
    }

    /// Whether the current lifecycle still owns a respawn request.
    pub fn has_respawn(pending: &WindowPendingLifecycle) -> bool {
        pending.has_respawn()
    }
}
