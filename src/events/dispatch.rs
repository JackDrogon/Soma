use crate::app::core::CoreState;
use crate::app::log::{LogBytes, log_get_level};
use std::sync::Arc;

use super::{EventContext, EventRegistry, EventSinkKey, Notification, SinkRole};

/// Synchronous event dispatch over one role root, without holding a borrow across callbacks.
#[derive(Clone, Copy)]
pub(crate) struct Events<'a> {
    core: &'a CoreState,
}

impl<'a> Events<'a> {
    /// Borrows the role root for event registration and dispatch.
    pub(crate) fn new(core: &'a CoreState) -> Self {
        Self {
            core,
        }
    }

    /// Whether the registry owns a hook sink for this exact event name.
    pub(crate) fn is_hook_event(&self, name: &[u8]) -> bool {
        let name = crate::platform::bytes::c_string_bytes(name);
        self.core
            .with_event_registry(|registry| registry.is_hook_event(name))
    }

    /// Registers one hook sink, leaving an already-known hook unchanged.
    pub(crate) fn add_hook_event(&self, name: &[u8], callback: impl for<'c> Fn(&EventContext<'c>) + 'static) {
        self.core
            .with_event_registry(|registry| registry.add_hook_event(name, callback));
    }

    /// Records a hook event whose sink inserts the configured hook commands.
    pub(crate) fn add_hook(&self, name: &[u8]) {
        self.add_hook_event(name, super::hooks::hooks_event_cb);
    }

    /// Registers all schema hook events, preserving their options-table order.
    pub(crate) fn build_hooks(&self) {
        use crate::config::options::{OPTIONS_TABLE, OptionFlags};

        self.core
            .with_event_registry(|registry| {
                for definition in OPTIONS_TABLE {
                    if definition
                        .flags
                        .contains(OptionFlags::HOOK)
                    {
                        registry.add_hook_event(
                            definition
                                .name
                                .as_bytes(),
                            super::hooks::hooks_event_cb,
                        );
                    }
                }
            });
    }

    /// Appends a subscriber in dispatch order and returns its registry identity.
    pub(crate) fn add_sink(
        &self,
        name: &[u8],
        callback: impl for<'c> Fn(&EventContext<'c>) + 'static,
    ) -> EventSinkKey {
        self.core
            .with_event_registry(|registry| registry.insert_sink(name, callback, SinkRole::Ordinary))
    }

    /// Removes a subscriber, deferring its drop until the outermost dispatch ends.
    pub(crate) fn remove_sink(&self, key: EventSinkKey) {
        let removed = self
            .core
            .with_event_registry(|registry| registry.remove_sink(key));
        // Captured values may re-enter the registry when the callback is dropped.
        drop(removed);
    }

    /// Publishes the payload synchronously to the sinks present when this fire starts.
    pub(crate) fn fire(&self, mut notification: Notification) {
        notification.prepare();
        let name = notification.name();
        let generation = self
            .core
            .with_event_registry(|registry| {
                registry.dispatch_depth += 1;
                registry.generation
            });
        if log_get_level() != 0 {
            let values = notification
                .data()
                .log_bytes(self.core);
            crate::log_debug!(
                "events_fire: {}: {}",
                LogBytes::new(name),
                LogBytes::new(crate::platform::bytes::c_string_bytes(&values)),
            );
        }

        let context = EventContext {
            core: self.core,
            notification: &notification,
        };
        let mut index = 0;
        loop {
            let call = self
                .core
                .with_event_registry(|registry| {
                    let sink = registry
                        .sinks
                        .get(index)?;
                    Some(if sink.wants(name, generation) {
                        Some(Arc::clone(&sink.cb))
                    } else {
                        None
                    })
                });
            let Some(call) = call else { break };
            index += 1;
            if let Some(callback) = call {
                // Only an owned callback crosses this boundary, never a registry borrow.
                callback(&context);
            }
        }

        let outermost = self
            .core
            .with_event_registry(|registry| {
                registry.dispatch_depth -= 1;
                registry.dispatch_depth == 0
            });
        if outermost {
            while let Some(removed) = self
                .core
                .with_event_registry(EventRegistry::take_dead_sink)
            {
                drop(removed);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::NotificationData;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    mod reentrancy {
        use super::*;

        /// Given two roots, when a byte-named event fires recursively, then only its owning sinks run.
        #[test]
        fn nested_byte_events_keep_their_explicit_root() {
            // Given
            let first = CoreState::new();
            let second = CoreState::new();
            let calls = Rc::new(Cell::new(0));
            let nested = Rc::new(Cell::new(false));
            Events::new(&first).add_sink(b"root-\xff", {
                let calls = Rc::clone(&calls);
                let nested = Rc::clone(&nested);
                move |context| {
                    calls.set(calls.get() + 1);
                    if !nested.replace(true) {
                        Events::new(context.core())
                            .fire(Notification::custom(b"root-\xff", NotificationData::new()));
                    }
                }
            });
            Events::new(&second).add_sink(b"root-\xff", |_| panic!("event crossed role roots"));

            // When
            Events::new(&first).fire(Notification::custom(b"root-\xff", NotificationData::new()));

            // Then
            assert_eq!(calls.get(), 2, "nested dispatch must use the same root");
            assert_eq!(first.with_event_registry(|registry| registry.dispatch_depth), 0);
        }

        /// Given a sink that removes itself and appends another, when two fires run,
        /// then dispatch keeps registration order and calls the late sink only on the second fire.
        #[test]
        fn self_removal_and_late_registration_keep_dispatch_order() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let events = Events::new(&core);
            let log = Rc::new(RefCell::new(Vec::new()));
            let own_key = Rc::new(Cell::new(None));
            let late_key = Rc::new(Cell::new(None));
            let driver = events.add_sink(b"keyed-event\0ignored", {
                let log = Rc::clone(&log);
                let own_key = Rc::clone(&own_key);
                let late_key = Rc::clone(&late_key);
                move |context| {
                    log.borrow_mut()
                        .push("driver");
                    let events = Events::new(context.core());
                    events.remove_sink(
                        own_key
                            .get()
                            .unwrap(),
                    );
                    let log = Rc::clone(&log);
                    late_key.set(Some(events.add_sink(b"keyed-event", move |_| {
                        log.borrow_mut()
                            .push("late")
                    })));
                }
            });
            own_key.set(Some(driver));
            let last = events.add_sink(b"keyed-event", {
                let log = Rc::clone(&log);
                move |_| {
                    log.borrow_mut()
                        .push("last")
                }
            });

            // When / Then
            events.fire(Notification::custom(b"keyed-event", NotificationData::new()));
            assert_eq!(*log.borrow(), ["driver", "last"]);
            events.fire(Notification::custom(b"keyed-event", NotificationData::new()));
            assert_eq!(*log.borrow(), ["driver", "last", "last", "late"]);
            events.remove_sink(driver);
            events.remove_sink(last);
            events.remove_sink(
                late_key
                    .get()
                    .unwrap(),
            );
            assert_eq!(
                core.with_event_registry(|registry| registry
                    .sinks
                    .len()),
                0
            );
        }
    }
}
