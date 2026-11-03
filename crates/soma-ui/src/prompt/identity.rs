use std::cell::{Cell, RefCell, RefMut};

use soma_id::queue_item::QueueItemId;

use crate::prompt::continuation::{PromptClient, PromptContinuation};
use crate::prompt::prompt_wait::PromptWait;

/// Shared lifetime facts and take-once ownership for one prompt, including while input runs.
pub struct PromptIdentity {
    alive: Cell<bool>,
    freed: Cell<bool>,
    continuation: RefCell<Option<PromptContinuation>>,
    waiting: RefCell<Option<PromptWait>>,
    client: PromptClient,
}

impl PromptIdentity {
    /// Creates the unique data owner shared by the record and its in-flight input.
    pub(super) fn new(
        continuation: PromptContinuation,
        waiting: Option<PromptWait>,
        client: PromptClient,
    ) -> Self {
        Self {
            alive: Cell::new(true),
            freed: Cell::new(false),
            continuation: RefCell::new(Some(continuation)),
            waiting: RefCell::new(waiting),
            client,
        }
    }

    /// Mutably borrows the continuation slot without changing the identity's lifetime facts.
    pub(crate) fn continuation_mut(&self) -> RefMut<'_, Option<PromptContinuation>> {
        self.continuation
            .borrow_mut()
    }

    /// Borrows the captured client route without transferring its shared pane metadata.
    pub fn client(&self) -> &PromptClient {
        &self.client
    }

    /// Reports whether the original prompt record has been destroyed.
    pub fn get(&self) -> bool {
        self.alive
            .get()
    }

    /// Reads the insertion anchor without taking the close signal or input data.
    pub fn waiting_item(&self) -> Option<QueueItemId> {
        self.waiting
            .borrow()
            .as_ref()
            .map(PromptWait::item)
    }

    /// Signals closure once, from either input policy or explicit prompt release.
    pub fn close_wait(&self) {
        let waiting = self
            .waiting
            .borrow_mut()
            .take();
        if let Some(waiting) = waiting {
            waiting.close();
        }
    }

    /// Marks explicit destruction before any queue continuation or resource release can reenter.
    pub(super) fn free(&self) {
        self.alive
            .set(false);
        self.freed
            .set(true);
    }

    /// Bare destruction drops only this identity's data, without cross-store release effects.
    pub(super) fn discard(&self) {
        self.alive
            .set(false);
        self.waiting
            .borrow_mut()
            .take();
        let continuation = self
            .continuation
            .borrow_mut()
            .take();
        drop(continuation);
    }

    /// Restores into the original identity, or hands explicit destruction back to the command caller.
    pub(super) fn finish(&self, continuation: PromptContinuation) -> Option<PromptContinuation> {
        if self
            .freed
            .get()
        {
            return Some(continuation);
        }
        if self
            .alive
            .get()
        {
            *self
                .continuation
                .borrow_mut() = Some(continuation);
        }
        None
    }
}

/// Test access to the take-once continuation slot shared with in-flight input.
#[cfg(test)]
pub mod test_hooks {
    use super::{PromptContinuation, PromptIdentity, RefMut};

    /// Mutably borrows the prompt identity's continuation slot.
    pub fn continuation_mut(identity: &PromptIdentity) -> RefMut<'_, Option<PromptContinuation>> {
        identity.continuation_mut()
    }
}
