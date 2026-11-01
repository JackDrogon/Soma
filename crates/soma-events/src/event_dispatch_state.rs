use std::cell::RefCell;

use crate::event_registry::EventRegistry;

/// Role-owned event sinks and dispatch counters, borrowed independently of monitor sets.
pub struct EventDispatchState {
    registry: RefCell<EventRegistry>,
}

impl EventDispatchState {
    /// Creates an empty role-local sink registry outside any active event dispatch.
    pub fn new() -> Self {
        Self {
            registry: RefCell::new(EventRegistry::default()),
        }
    }

    /// Lends the dispatch cell; callbacks and captured payload destruction must follow borrow release.
    pub fn registry(&self) -> &RefCell<EventRegistry> {
        &self.registry
    }

    /// Runs one short exclusive registry operation; it must finish before an event callback or sink drop runs.
    pub fn with_registry_mut<R>(&self, use_registry: impl FnOnce(&mut EventRegistry) -> R) -> R {
        use_registry(
            &mut self
                .registry
                .borrow_mut(),
        )
    }
}

impl Default for EventDispatchState {
    fn default() -> Self {
        Self::new()
    }
}
