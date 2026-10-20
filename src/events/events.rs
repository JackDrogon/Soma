use crate::events::event_dispatch_state::EventDispatchState;
use crate::kernel::model_key::EventSinkKey;

use super::{EventDispatch, EventRegistry, Notification, SinkKind};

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
        let name = crate::platform::bytes::c_string_bytes(name);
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
#[cfg(not(test))]
pub mod probe {
    use super::Notification;

    /// Uninhabited outside tests: production sinks cannot carry arbitrary callbacks.
    #[derive(Clone)]
    pub enum Probe {}

    /// Eliminates the unreachable recipient without adding a production callback path.
    /// Generic over the dispatcher's inputs so the production build does not name the server context above events.
    pub fn run<Server>(_: Server, _: &Notification, probe: Probe) {
        match probe {}
    }
}

/// Synchronous observation seam for tests that pin dispatch timing and registry reentry.
#[cfg(test)]
pub mod probe {
    use super::{Notification, SinkKind};
    use crate::server::ServerBorrow;
    use std::ops::Deref;
    use std::sync::Arc;

    /// One synchronous notification together with its role's live server inputs.
    /// Borrows both for one sink invocation; callbacks may re-enter dispatch because no registry borrow is held.
    pub(crate) struct EventContext<'a> {
        server: ServerBorrow<'a>,
        notification: &'a Notification,
    }

    impl<'a> EventContext<'a> {
        /// Borrows one notification and its server inputs for the duration of a callback.
        pub(crate) fn new(server: ServerBorrow<'a>, notification: &'a Notification) -> Self {
            Self {
                server,
                notification,
            }
        }

        /// Copies this invocation's borrowed inputs without retaining an owner or borrowing a store.
        pub(crate) fn server(&self) -> ServerBorrow<'a> {
            self.server
        }
    }

    impl Deref for EventContext<'_> {
        type Target = Notification;

        fn deref(&self) -> &Self::Target {
            self.notification
        }
    }

    pub(crate) type Probe = Arc<dyn for<'a> Fn(&EventContext<'a>)>;

    pub fn run(server: ServerBorrow<'_>, notification: &Notification, probe: Probe) {
        probe(&EventContext::new(server, notification));
    }

    /// Wraps a synchronous test observer as a typed event recipient.
    pub(crate) fn sink(callback: impl for<'c> Fn(&EventContext<'c>) + 'static) -> SinkKind {
        SinkKind::Probe(Arc::new(callback))
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::{Events, Notification};
    use crate::app::core::CoreState;
    use crate::control::ControlClients;
    use crate::events::{NotificationData, probe};
    use std::cell::Cell;
    use std::rc::Rc;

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

    pub(in crate::events) fn assert_idle_dispatch(events: Events<'_>) {
        let owner = Rc::new(());
        let released = Rc::downgrade(&owner);
        let sink = events.add_sink(
            b"idle-dispatch-probe",
            probe::sink(move |_| {
                let _keep_owner = &owner;
            }),
        );
        events.remove_sink(sink);
        assert!(
            released
                .upgrade()
                .is_none(),
            "an active dispatch deferred sink destruction"
        );
    }

    /// C server.c:218 and events.c:66,94 dispatch control, builtin hooks, then later dynamic sinks.
    #[test]
    fn startup_sinks_dispatch_control_before_builtin_hooks_before_dynamic_sinks() {
        use crate::events::SinkKind;

        let core = crate::app::core::test_support::test_core();
        let events = Events::new(
            core.events_borrow()
                .dispatch(),
        );
        let name = b"session-created";
        ControlClients::new(core.control_borrow()).build_events();
        events.build_hooks();
        assert_eq!(live_sink_count(events, name), 2);
        events.add_sink(name, probe::sink(|_| {}));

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

    mod reentrancy {
        use super::{Cell, CoreState, Events, Notification, NotificationData, Rc, assert_idle_dispatch, probe};

        /// Given two roots, when a byte-named event fires recursively, then only its owning sinks run.
        #[test]
        fn nested_byte_events_keep_their_explicit_root() {
            // Given
            let first = CoreState::new();
            let second = CoreState::new();
            let calls = Rc::new(Cell::new(0));
            let nested = Rc::new(Cell::new(false));
            Events::new(
                first
                    .events_borrow()
                    .dispatch(),
            )
            .add_sink(
                b"root-\xff",
                probe::sink({
                    let calls = Rc::clone(&calls);
                    let nested = Rc::clone(&nested);
                    move |context| {
                        calls.set(calls.get() + 1);
                        if !nested.replace(true) {
                            crate::server::event_dispatch::fire(
                                context.server(),
                                Notification::custom(b"root-\xff", NotificationData::new()),
                            );
                        }
                    }
                }),
            );
            Events::new(
                second
                    .events_borrow()
                    .dispatch(),
            )
            .add_sink(b"root-\xff", probe::sink(|_| panic!("event crossed role roots")));

            // When
            crate::server::event_dispatch::fire(
                first.server_borrow(),
                Notification::custom(b"root-\xff", NotificationData::new()),
            );

            // Then
            assert_eq!(calls.get(), 2, "nested dispatch must use the same root");
            assert_idle_dispatch(Events::new(
                first
                    .events_borrow()
                    .dispatch(),
            ));
        }
    }
}
