//! Event subscribers and the snapshot one typed notification is allowed to see.
//!
//! [`EventRegistry`] preserves tmux's callback timing:
//!
//! - a fire calls sinks in the order they were registered;
//! - a sink added during a fire is not called by that fire, which is what the
//!   generation stamp decides;
//! - a sink removed during a fire is skipped from then on but stays readable,
//!   and is dropped once the outermost fire returns.
//!
//! Sink identity is independent of its storage address. Hook-event membership is the registry's own
//! [`SinkKind::HookEvent`] entry rather than a second list.

use bstr::BString;
use soma_kernel::model_key::{EventSinkKey, HookMonitorKey};
use soma_kernel::queue_item::QueueItemId;
use soma_text::c_string::c_string_bytes;

/// Every sink the role has, and what one fire of an event is allowed to see.
/// Replaces tmux's event-sink list and dispatch counters; removed callbacks remain owned until outermost return.
#[derive(Default)]
pub struct EventRegistry {
    /// Sinks in the order they were registered, which is the order a fire
    /// calls them in.
    sinks: Vec<EventSink>,
    /// Stamped onto each new sink, so a fire can tell which sinks already
    /// existed when it started. It wraps, as the counter it replaces did.
    generation: u32,
    /// How many fires are on the stack. A sink may only be dropped at zero,
    /// preserving deferred destruction even when an inner fire removes it.
    dispatch_depth: u32,
}

/// One registered sink: the event it waits for and what to call.
///
/// A caller reaches its sink through an [`EventSinkKey`]; the fields are the registry's business.
/// Mirrors tmux's `struct events_sink`; the registry owns it and shares the callback across reentrant calls.
pub(super) struct EventSink {
    name: BString,
    kind: SinkKind,
    /// Set by a removal that arrived while a fire was running. The sink is
    /// skipped from then on and dropped once the outermost fire returns.
    dead: bool,
    generation: u32,
}

/// The closed set of synchronous event recipients, executed one at a time by the server.
#[derive(Clone)]
pub enum SinkKind {
    /// Forwards matching notifications to subscribed control-mode clients.
    Control,
    /// The registry's own sink for a hook event, which is also what makes the
    /// name a hook event. There is at most one per name.
    HookEvent,
    /// Runs the monitored hook identified by its registration key if it still exists.
    HookMonitor(HookMonitorKey),
    /// Evaluates an event waiter's filter and resumes its queue item when the event matches.
    WaitFor(QueueItemId),
}

/// One dispatch's generation cutoff and next registration position; owns no registry borrow.
pub struct EventDispatch {
    generation: u32,
    index: usize,
}

impl EventRegistry {
    /// Borrows registered sinks in dispatch order, including deferred removals.
    #[cfg(test)]
    pub(super) fn sinks(&self) -> &Vec<EventSink> {
        &self.sinks
    }

    /// Registers the registry-owned hook sink only if its exact NUL-bounded name is not already a hook event.
    /// Does not execute the sink; ordinary subscriptions with the same name do not suppress insertion.
    pub(super) fn add_hook_event(&mut self, name: &[u8]) {
        let name = c_string_bytes(name);
        if !self.is_hook_event(name) {
            self.insert_sink(name, SinkKind::HookEvent);
        }
    }

    /// Checks live hook-event membership without treating ordinary subscribers as hook declarations.
    pub(super) fn is_hook_event(&self, name: &[u8]) -> bool {
        self.sinks
            .iter()
            .any(|sink| sink.is_hook_event(name))
    }

    /// Port of `events_add_sink()`: owns the NUL-bounded name and recipient and appends in registration order.
    /// Advances the generation so an in-flight fire excludes the new sink; returns its removal identity.
    pub(super) fn insert_sink(&mut self, name: &[u8], kind: SinkKind) -> EventSinkKey {
        let name = c_string_bytes(name).into();
        let generation = self.generation + 1;
        let sink = EventSink {
            name,
            kind,
            dead: false,
            generation,
        };
        self.generation = generation;
        self.sinks
            .push(sink);
        EventSinkKey::new(generation)
    }

    /// Takes an idle sink out, or marks it until the outer dispatch finishes.
    /// Port of `events_remove_sink()`; returns `None` for an unknown key or a deferred removal.
    /// The caller must drop a returned callback only after ending the registry borrow.
    pub(super) fn remove_sink(&mut self, key: EventSinkKey) -> Option<EventSink> {
        let index = self
            .sinks
            .iter()
            .position(|sink| sink.generation == key.generation())?;
        if self.dispatch_depth != 0 {
            self.sinks[index].dead = true;
            return None;
        }
        Some(
            self.sinks
                .remove(index),
        )
    }

    /// Starts a synchronous dispatch with its own generation cutoff, including nested dispatches.
    pub(super) fn begin_dispatch(&mut self) -> EventDispatch {
        self.dispatch_depth += 1;
        EventDispatch {
            generation: self.generation,
            index: 0,
        }
    }

    /// Clones the next live matching recipient; execution must finish before requesting the next one.
    pub(super) fn next_sink(&self, dispatch: &mut EventDispatch, name: &[u8]) -> Option<SinkKind> {
        while let Some(sink) = self
            .sinks
            .get(dispatch.index)
        {
            dispatch.index += 1;
            if sink.wants(name, dispatch.generation) {
                return Some(
                    sink.kind
                        .clone(),
                );
            }
        }
        None
    }

    /// Ends one dispatch, transferring dead sinks only at outermost return for drop outside the borrow.
    pub(super) fn finish_dispatch(&mut self) -> Vec<EventSink> {
        self.dispatch_depth -= 1;
        if self.dispatch_depth != 0 {
            return Vec::new();
        }
        self.sinks
            .extract_if(.., |sink| sink.dead)
            .collect()
    }
}

impl EventSink {
    /// Whether a fire of `name` must call this sink. `generation` is the
    /// counter as it stood when that fire started, so a sink registered during
    /// the fire is not one of its sinks.
    pub(super) fn wants(&self, name: &[u8], generation: u32) -> bool {
        !self.dead
            && self.generation <= generation
            && self
                .name
                .as_slice()
                == name
    }

    /// Whether this sink is what makes `name` a hook event. A sink somebody
    /// else registered for the same name says nothing about the name.
    fn is_hook_event(&self, name: &[u8]) -> bool {
        !self.dead
            && matches!(self.kind, SinkKind::HookEvent)
            && self
                .name
                .as_slice()
                == name
    }
}

/// What one fire owes its sinks, now that a sink is an ordinary Rust callback.
#[cfg(test)]
mod tests {
    use super::EventRegistry;
    use crate::event_dispatch_state;
    use crate::event_registry::SinkKind;
    use crate::events::Events;
    use crate::events_borrow::EventsBorrow;
    use crate::test_fixtures::{self, EventsFixture};

    /// Nested dispatch owns a fresh cutoff, but only the outer return releases removed storage.
    #[test]
    fn nested_same_name_fire_retains_dead_sinks_until_the_outermost_return() {
        let mut registry = EventRegistry::default();
        let name = b"events-dispatch-test";
        registry.insert_sink(name, SinkKind::HookEvent);
        let victim = registry.insert_sink(name, SinkKind::Control);
        registry.insert_sink(name, SinkKind::HookMonitor(test_fixtures::hook_key()));
        let mut calls = Vec::new();
        let mut outer = registry.begin_dispatch();
        assert!(matches!(registry.next_sink(&mut outer, name), Some(SinkKind::HookEvent)));
        calls.push("outer");
        registry.insert_sink(name, SinkKind::HookEvent);

        let mut inner = registry.begin_dispatch();
        assert!(matches!(registry.next_sink(&mut inner, name), Some(SinkKind::HookEvent)));
        calls.push("inner");
        assert!(
            registry
                .remove_sink(victim)
                .is_none()
        );
        assert!(
            registry
                .remove_sink(victim)
                .is_none()
        );
        assert_eq!(registry.dispatch_depth, 2);
        assert!(matches!(registry.next_sink(&mut inner, name), Some(SinkKind::HookMonitor(_))));
        calls.push("inner tail");
        assert!(matches!(registry.next_sink(&mut inner, name), Some(SinkKind::HookEvent)));
        calls.push("late");
        assert!(
            registry
                .next_sink(&mut inner, name)
                .is_none()
        );
        assert!(
            registry
                .finish_dispatch()
                .is_empty(),
            "inner return reclaimed an outer sink"
        );
        assert_eq!(registry.dispatch_depth, 1);
        assert!(
            registry
                .sinks
                .iter()
                .any(|sink| sink.generation == victim.generation() && sink.dead)
        );
        calls.push("outer resumed");
        assert!(matches!(registry.next_sink(&mut outer, name), Some(SinkKind::HookMonitor(_))));
        calls.push("outer tail");
        assert!(
            registry
                .next_sink(&mut outer, name)
                .is_none()
        );
        assert_eq!(calls, ["outer", "inner", "inner tail", "late", "outer resumed", "outer tail"]);

        let removed = registry.finish_dispatch();
        assert_eq!(removed.len(), 1);
        assert_eq!(removed[0].generation, victim.generation());
        assert!(
            registry
                .sinks
                .iter()
                .all(|sink| sink.generation != victim.generation())
        );
        assert_eq!(
            registry
                .sinks
                .len(),
            3
        );
        assert_eq!(registry.dispatch_depth, 0);
    }

    /// Real sink values remain in the registry during a fire and transfer out only when it finishes.
    #[test]
    fn a_fire_skips_sinks_removed_or_added_during_it_and_defers_the_removed_drop() {
        let mut registry = EventRegistry::default();
        let name = b"events-dispatch-test";
        let driver = registry.insert_sink(name, SinkKind::HookEvent);
        let checker = registry.insert_sink(name, SinkKind::HookMonitor(test_fixtures::hook_key()));
        let victim = registry.insert_sink(name, SinkKind::Control);
        let mut dispatch = registry.begin_dispatch();
        assert!(matches!(registry.next_sink(&mut dispatch, name), Some(SinkKind::HookEvent)));
        assert!(
            registry
                .remove_sink(victim)
                .is_none()
        );
        assert!(
            registry
                .remove_sink(victim)
                .is_none()
        );
        let late = registry.insert_sink(name, SinkKind::Control);
        assert!(matches!(registry.next_sink(&mut dispatch, name), Some(SinkKind::HookMonitor(_))));
        assert!(
            registry
                .next_sink(&mut dispatch, name)
                .is_none(),
            "removed or newly added sink was called"
        );
        let retained = registry
            .sinks
            .iter()
            .find(|sink| sink.generation == victim.generation())
            .unwrap();
        assert!(retained.dead, "the removed sink must stay marked during dispatch");
        assert_eq!(
            retained
                .name
                .as_slice(),
            name,
            "removed sink storage must remain readable"
        );
        assert_eq!(
            registry
                .sinks
                .len(),
            4
        );
        let removed = registry.finish_dispatch();
        assert_eq!(removed.len(), 1);
        assert_eq!(removed[0].generation, victim.generation());
        assert_eq!(
            registry
                .sinks
                .len(),
            3
        );

        let mut dispatch = registry.begin_dispatch();
        assert!(matches!(registry.next_sink(&mut dispatch, name), Some(SinkKind::HookEvent)));
        assert!(matches!(registry.next_sink(&mut dispatch, name), Some(SinkKind::HookMonitor(_))));
        assert!(matches!(registry.next_sink(&mut dispatch, name), Some(SinkKind::Control)));
        assert!(
            registry
                .next_sink(&mut dispatch, name)
                .is_none()
        );
        assert!(
            registry
                .finish_dispatch()
                .is_empty()
        );
        for key in [late, checker, driver] {
            let removed = registry
                .remove_sink(key)
                .expect("idle removal returns owned storage");
            assert_eq!(removed.generation, key.generation());
        }
        assert!(
            registry
                .sinks
                .is_empty()
        );
    }

    #[test]
    fn concrete_hook_registration_preserves_byte_names_and_existing_sinks() {
        use crate::events;
        let mut registry = EventRegistry::default();
        events::register_hook(&mut registry, b"@hook-\xff\0ignored");
        let generation = registry.generation;
        assert!(registry.is_hook_event(b"@hook-\xff"));
        assert_eq!(
            registry
                .sinks
                .len(),
            1
        );

        events::register_hook(&mut registry, b"@hook-\xff");
        assert_eq!(registry.generation, generation);
        assert_eq!(
            registry
                .sinks
                .len(),
            1,
            "re-registration must keep the original sink"
        );
    }

    fn events_sink_count(dispatch: &event_dispatch_state::EventDispatchState, name: &str) -> usize {
        let registry = dispatch
            .registry()
            .borrow_mut();
        registry
            .sinks
            .iter()
            .filter(|sink| {
                sink.name
                    .as_slice()
                    == name.as_bytes()
            })
            .count()
    }

    fn events_generation(events: EventsBorrow<'_>) -> u32 {
        events
            .dispatch()
            .with_registry_mut(|registry| registry.generation)
    }

    mod hooks_event {
        //! What it means for a name to be a hook event, now that the registry is the
        //! only place that knows.
        //!
        //! tmux answered `hooks_is_event` from a list of its own and registered a sink
        //! beside it. There is one record now, so these check that the answers did not
        //! change: registering the same hook again is a no-op down to the allocation,
        //! an ordinary subscriber to the same name is not an answer about the name, and
        //! a hook registered while its own event is firing waits for the next fire the
        //! way any other late sink does.

        use super::{Events, EventsBorrow, EventsFixture, SinkKind, events_generation, events_sink_count};
        /// A hook name from the options table, so `hooks_build_events` is checked
        /// against a name it really registers.
        const TABLE_HOOK: &str = "alert-bell";

        /// Membership, count and generation in the isolated registry.
        fn hook_state(events: EventsBorrow<'_>, name: &str) -> (bool, usize, u32) {
            (
                Events::new(events.dispatch()).is_hook_event(name.as_bytes()),
                events_sink_count(events.dispatch(), name),
                events_generation(events),
            )
        }

        /// A hook event already known is left exactly as it stands: tmux walked its
        /// list and returned, and nothing downstream may see a second sink, a moved
        /// generation or a different order.
        #[test]
        fn registering_a_hook_event_again_changes_nothing() {
            const NAME: &str = "hooks-event-test-twice";

            let fixture = EventsFixture::new();
            let events = Events::new(
                fixture
                    .borrow()
                    .dispatch(),
            );
            events.add_hook(NAME.as_bytes());
            let after_first = hook_state(fixture.borrow(), NAME);
            assert!(after_first.0, "a registered hook is not an event");
            assert_eq!(after_first.1, 1, "one registration left more than one sink");

            events.add_hook(NAME.as_bytes());
            assert_eq!(
                hook_state(fixture.borrow(), NAME),
                after_first,
                "registering a known hook event allocated or renumbered something",
            );
            assert!(events.is_hook_event(NAME.as_bytes()));
        }

        /// A name nobody registered is not a hook event, and neither is one that only
        /// shares a prefix with one: the bytes up to the NUL have to match.
        #[test]
        fn a_name_is_a_hook_event_only_by_its_exact_bytes() {
            const NAME: &str = "hooks-event-test-bytes";
            const PREFIX: &str = "hooks-event-test-byte";
            const LONGER: &str = "hooks-event-test-bytes-more";

            let fixture = EventsFixture::new();
            let events = Events::new(
                fixture
                    .borrow()
                    .dispatch(),
            );
            assert!(!events.is_hook_event(NAME.as_bytes()));
            events.add_hook(NAME.as_bytes());
            assert!(events.is_hook_event(NAME.as_bytes()));
            assert!(!events.is_hook_event(PREFIX.as_bytes()));
            assert!(!events.is_hook_event(LONGER.as_bytes()));
        }

        /// Every hook sink is appended like any other, so one registered while its own
        /// event is firing is answerable for at once but is not part of the fire that
        /// registered it. The next fire calls it.
        #[test]
        fn a_hook_registered_during_its_own_fire_waits_for_the_next_one() {
            const NAME: &str = "hooks-event-test-during-fire";
            let mut registry = super::super::EventRegistry::default();
            let mut dispatch = registry.begin_dispatch();
            registry.add_hook_event(NAME.as_bytes());
            assert!(
                registry.is_hook_event(NAME.as_bytes()),
                "a hook event was not answerable for until the fire ended"
            );
            let hook_calls = usize::from(
                registry
                    .next_sink(&mut dispatch, NAME.as_bytes())
                    .is_some(),
            );
            assert_eq!(hook_calls, 0, "a hook registered mid-fire was called by that fire");
            drop(registry.finish_dispatch());

            let mut dispatch = registry.begin_dispatch();
            let hook_calls = usize::from(matches!(
                registry.next_sink(&mut dispatch, NAME.as_bytes()),
                Some(SinkKind::HookEvent)
            ));
            assert_eq!(hook_calls, 1, "a hook registered mid-fire missed the next fire");
            assert!(
                registry
                    .next_sink(&mut dispatch, NAME.as_bytes())
                    .is_none()
            );
            drop(registry.finish_dispatch());
        }

        /// A repeated startup registration must not add sinks a second time.
        #[test]
        fn building_the_table_hooks_again_adds_nothing() {
            let fixture = EventsFixture::new();
            let events = Events::new(
                fixture
                    .borrow()
                    .dispatch(),
            );
            events.build_hooks();
            let after_first = hook_state(fixture.borrow(), TABLE_HOOK);
            assert!(after_first.0, "a table hook is not a hook event");
            assert_eq!(after_first.1, 1, "a table hook was registered twice");

            events.build_hooks();
            assert_eq!(
                hook_state(fixture.borrow(), TABLE_HOOK),
                after_first,
                "rebuilding the table hooks registered them again",
            );
        }

        /// A sink taken out of the registry is an owned value: it keeps its name and recipient after the registry
        /// that held it is gone.
        #[test]
        fn a_removed_sink_outlives_its_registry() {
            use std::num::NonZeroU64;

            use soma_kernel::queue_item::QueueItemId;

            let waiter = QueueItemId::from_raw(NonZeroU64::MIN);
            let fixture = EventsFixture::new();
            let held = {
                let input = fixture.borrow();
                Events::new(input.dispatch()).add_sink(b"held-hook", SinkKind::WaitFor(waiter));
                Events::new(input.dispatch()).add_sink(b"owned-hook", SinkKind::Control);
                input
                    .dispatch()
                    .with_registry_mut(|registry| {
                        registry
                            .sinks
                            .remove(0)
                    })
            };
            drop(fixture);
            assert_eq!(
                held.name
                    .as_slice(),
                b"held-hook"
            );
            assert!(matches!(held.kind, SinkKind::WaitFor(item) if item == waiter));
        }
    }
}
