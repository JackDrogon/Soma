use crate::events::event_dispatch_state::EventDispatchState;
use crate::kernel::model_key::EventSinkKey;

use super::{EventDispatch, EventRegistry, SinkKind};

/// Records a hook in the owning registry; an existing hook keeps its sink and registration order.
pub fn register_hook(registry: &mut EventRegistry, name: &[u8]) {
    registry.add_hook_event(name);
}

/// Event registration and synchronous dispatch cursors over one dispatch store.
#[derive(Clone, Copy)]
pub struct Events<'a> {
    dispatch: &'a EventDispatchState,
}

impl<'a> Events<'a> {
    /// Borrows event registration and dispatch state without retaining the composition root.
    pub fn new(dispatch: &'a EventDispatchState) -> Self {
        Self {
            dispatch,
        }
    }

    /// Whether the registry owns a hook sink for this exact event name.
    pub fn is_hook_event(&self, name: &[u8]) -> bool {
        let name = crate::text::c_string_bytes(name);
        let registry = self
            .dispatch
            .registry();
        registry
            .borrow_mut()
            .is_hook_event(name)
    }

    /// Records a hook event whose sink inserts the configured hook commands.
    pub fn add_hook(&self, name: &[u8]) {
        register_hook(
            &mut self
                .dispatch
                .registry()
                .borrow_mut(),
            name,
        );
    }

    /// Registers all schema hook events, preserving their options-table order.
    pub fn build_hooks(&self) {
        use crate::config::options::{OPTIONS_TABLE, OptionFlags};

        {
            let mut registry = self
                .dispatch
                .registry()
                .borrow_mut();
            for definition in OPTIONS_TABLE {
                if definition
                    .flags
                    .contains(OptionFlags::HOOK)
                {
                    register_hook(
                        &mut registry,
                        definition
                            .name
                            .as_bytes(),
                    );
                }
            }
        }
    }

    /// Appends a typed recipient in registration order and returns its removal identity.
    pub fn add_sink(&self, name: &[u8], kind: SinkKind) -> EventSinkKey {
        let registry = self
            .dispatch
            .registry();
        registry
            .borrow_mut()
            .insert_sink(name, kind)
    }

    /// Removes a subscriber, deferring its drop until the outermost dispatch ends.
    pub fn remove_sink(&self, key: EventSinkKey) {
        let registry = self
            .dispatch
            .registry();
        let removed = registry
            .borrow_mut()
            .remove_sink(key);
        // Captured values may re-enter the registry when the callback is dropped.
        drop(removed);
    }

    /// Samples a generation cutoff and enters a synchronous dispatch.
    pub fn begin(&self) -> EventDispatch {
        let registry = self
            .dispatch
            .registry();
        registry
            .borrow_mut()
            .begin_dispatch()
    }

    /// Returns the next recipient without carrying a registry borrow into its execution.
    pub fn next(&self, dispatch: &mut EventDispatch, name: &[u8]) -> Option<SinkKind> {
        let registry = self
            .dispatch
            .registry();
        registry
            .borrow_mut()
            .next_sink(dispatch, name)
    }

    /// Completes dispatch and drops outermost deferred removals after releasing the registry borrow.
    pub fn finish(&self) {
        let registry = self
            .dispatch
            .registry();
        let removed = registry
            .borrow_mut()
            .finish_dispatch();
        drop(removed);
    }
}

/// Keeps the recipient enum identical across builds without allowing production callback registration.
#[cfg(not(any(test, feature = "test-support")))]
pub mod probe {
    /// Uninhabited outside test builds: production sinks cannot carry arbitrary callbacks.
    #[derive(Clone)]
    pub enum Probe {}
}

/// Synchronous observation seam for tests that pin dispatch timing and registry reentry.
#[cfg(any(test, feature = "test-support"))]
pub mod probe {
    use std::any::Any;
    use std::sync::Arc;

    /// A type-erased observer. Events only stores it; the dispatcher that owns the observer's inputs recovers the
    /// concrete callback (`server::test_support::probe`), so events does not name the server context above it.
    #[derive(Clone)]
    pub struct Probe(Arc<dyn Any>);

    impl Probe {
        /// Erases an observer for registration as a sink.
        pub fn new<T: Any>(observer: T) -> Self {
            Self(Arc::new(observer))
        }

        /// The observer, if it has type `T`.
        pub fn get<T: Any>(&self) -> Option<&T> {
            (*self.0).downcast_ref()
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::Events;
    use crate::events::probe::Probe;
    use crate::events::test_support::EventsFixture;

    fn live_sink_count(events: Events<'_>, name: &[u8]) -> usize {
        let mut dispatch = events.begin();
        let mut count = 0;
        while events
            .next(&mut dispatch, name)
            .is_some()
        {
            count += 1;
        }
        events.finish();
        count
    }

    /// C server.c:218 and events.c:66,94 dispatch control, builtin hooks, then later dynamic sinks.
    #[test]
    fn startup_sinks_dispatch_control_before_builtin_hooks_before_dynamic_sinks() {
        use crate::events::SinkKind;

        let fixture = EventsFixture::new();
        let events = Events::new(
            fixture
                .borrow()
                .dispatch(),
        );
        let name = b"session-created";
        events.add_sink(b"session-created", SinkKind::Control);
        events.build_hooks();
        assert_eq!(live_sink_count(events, name), 2);
        events.add_sink(name, SinkKind::Probe(Probe::new(())));

        let mut calls = Vec::new();
        let mut dispatch = events.begin();
        while let Some(kind) = events.next(&mut dispatch, name) {
            calls.push(match kind {
                SinkKind::Control => "control",
                SinkKind::HookEvent => "builtin hook",
                SinkKind::Probe(_) => "dynamic",
                SinkKind::WaitFor(_) => panic!("unexpected event waiter at startup"),
                SinkKind::HookMonitor(_) => panic!("unexpected monitored hook at startup"),
            });
        }
        events.finish();

        assert_eq!(calls, ["control", "builtin hook", "dynamic"]);
    }
}
