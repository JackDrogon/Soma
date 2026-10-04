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
//! [`SinkRole::HookEvent`] entry rather than a second list.

mod dispatch;
mod hook_actions;
pub mod hooks;
pub mod monitor;
pub mod payload;

use crate::app::core::CoreState;
use bstr::BString;

use std::ops::Deref;
use std::sync::Arc;

pub(crate) use crate::events::payload::{Notification, NotificationData};
pub(crate) use dispatch::Events;

/// One synchronous notification together with the role root that owns its typed keys.
pub(crate) struct EventContext<'a> {
    core: &'a CoreState,
    notification: &'a Notification,
}

impl EventContext<'_> {
    pub(crate) fn core(&self) -> &CoreState {
        self.core
    }
}

impl Deref for EventContext<'_> {
    type Target = Notification;

    fn deref(&self) -> &Self::Target {
        self.notification
    }
}

/// An owned copy of the bytes before the first NUL.
fn events_own(value: &[u8]) -> BString {
    crate::platform::bytes::c_string_bytes(value).into()
}

/// Who a sink belongs to, which is what tells a subscription apart from the
/// registry's own record that a name is a hook event.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SinkRole {
    /// Registered by a caller, which holds the handle and removes it again.
    /// Hook monitors are ordinary too: each is one subscriber among others.
    Ordinary,
    /// The registry's own sink for a hook event, which is also what makes the
    /// name a hook event. There is at most one per name.
    HookEvent,
}

/// One registered sink: the event it waits for and what to call.
///
/// A caller reaches its sink through an [`EventSinkKey`]; the fields are the registry's business.
pub struct EventSink {
    name: BString,
    cb: Arc<dyn for<'a> Fn(&EventContext<'a>)>,
    role: SinkRole,
    /// Set by a removal that arrived while a fire was running. The sink is
    /// skipped from then on and dropped once the outermost fire returns.
    dead: bool,
    generation: u32,
}

/// Registry-local identity of a sink, independent of its allocation address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct EventSinkKey(u32);

impl EventSink {
    /// Whether a fire of `name` must call this sink. `generation` is the
    /// counter as it stood when that fire started, so a sink registered during
    /// the fire is not one of its sinks.
    fn wants(&self, name: &[u8], generation: u32) -> bool {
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
            && self.role == SinkRole::HookEvent
            && self
                .name
                .as_slice()
                == name
    }
}

/// Every sink the role has, and what one fire of an event is allowed to see.
#[derive(Default)]
pub(crate) struct EventRegistry {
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

impl EventRegistry {
    fn add_hook_event(&mut self, name: &[u8], callback: impl for<'a> Fn(&EventContext<'a>) + 'static) {
        let name = crate::platform::bytes::c_string_bytes(name);
        if !self.is_hook_event(name) {
            self.insert_sink(name, callback, SinkRole::HookEvent);
        }
    }

    fn is_hook_event(&self, name: &[u8]) -> bool {
        self.sinks
            .iter()
            .any(|sink| sink.is_hook_event(name))
    }

    fn insert_sink(
        &mut self,
        name: &[u8],
        cb: impl for<'a> Fn(&EventContext<'a>) + 'static,
        role: SinkRole,
    ) -> EventSinkKey {
        let name = events_own(name);
        let generation = self.generation + 1;
        let cb: Arc<dyn for<'a> Fn(&EventContext<'a>)> = Arc::new(cb);
        let sink = EventSink {
            name,
            cb,
            role,
            dead: false,
            generation,
        };
        self.generation = generation;
        self.sinks
            .push(sink);
        EventSinkKey(generation)
    }

    /// Takes an idle sink out, or marks it until the outer dispatch finishes.
    fn remove_sink(&mut self, key: EventSinkKey) -> Option<EventSink> {
        let index = self
            .sinks
            .iter()
            .position(|sink| sink.generation == key.0)?;
        if self.dispatch_depth != 0 {
            self.sinks[index].dead = true;
            return None;
        }
        Some(
            self.sinks
                .remove(index),
        )
    }

    fn take_dead_sink(&mut self) -> Option<EventSink> {
        let index = self
            .sinks
            .iter()
            .position(|sink| sink.dead)?;
        Some(
            self.sinks
                .remove(index),
        )
    }
}

/// What one fire owes its sinks, now that a sink is an ordinary Rust callback.
#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use crate::app::core::CoreOwner;
    use crate::app::core::test_support::test_core;
    use std::ffi::CStr;
    const EVENT: &CStr = c"events-dispatch-test";

    fn events_sink_count(core: &CoreState, name: &CStr) -> usize {
        core.with_event_registry(|registry| {
            registry
                .sinks
                .iter()
                .filter(|sink| {
                    sink.name
                        .as_slice()
                        == name.to_bytes()
                })
                .count()
        })
    }

    fn events_generation(core: &CoreState) -> u32 {
        core.with_event_registry(|registry| registry.generation)
    }

    pub(crate) struct RegistryTurn {
        _core: CoreOwner,
    }

    /// Installs an empty role root for one event test.
    pub(crate) fn registry_turn() -> RegistryTurn {
        RegistryTurn {
            _core: test_core(),
        }
    }

    fn fire(core: &CoreState, name: &CStr) {
        Events::new(core).fire(Notification::custom(name.to_bytes(), NotificationData::new()));
    }

    /// A sink sharing the test's dispatch log, without lending stack storage to a callback.
    fn add_tagged(
        core: &CoreState,
        name: &CStr,
        tag: &'static str,
        log: &Rc<RefCell<Vec<&'static str>>>,
    ) -> EventSinkKey {
        let log = Rc::clone(log);
        Events::new(core).add_sink(name.to_bytes(), move |_| {
            log.borrow_mut()
                .push(tag)
        })
    }

    mod registry_growth {
        use super::*;

        /// Given many sinks, when storage grows and an old key is removed, then remaining callbacks stay ordered.
        #[test]
        fn sink_keys_survive_growth_and_removal() {
            // Given
            let core = test_core();
            let events = Events::new(&core);
            let next = Rc::new(Cell::new(0));
            let first = events.add_sink(b"growth-\xff\0ignored", |_| panic!("removed sink was called"));
            for index in 0..128 {
                let next = Rc::clone(&next);
                events.add_sink(b"growth-\xff", move |_| {
                    assert_eq!(next.get(), index, "registration order changed");
                    next.set(index + 1);
                });
            }

            // When
            events.remove_sink(first);
            events.fire(Notification::custom(b"growth-\xff", NotificationData::new()));

            // Then
            assert_eq!(next.get(), 128, "growth lost a registered callback");
        }
    }

    #[test]
    fn a_fire_calls_the_sinks_of_its_own_name_in_registration_order() {
        const OTHER: &CStr = c"events-order-test-other";
        let event: &CStr = c"events-order-test";

        let turn = registry_turn();
        let expected_core = turn
            ._core
            .handle();
        let log = Rc::new(RefCell::new(Vec::new()));
        let events = Events::new(&turn._core);

        // Registered out of alphabetical order so the result cannot be
        // read as a sorted one.
        let second_sink = add_tagged(&turn._core, event, "second", &log);
        let first_sink = add_tagged(&turn._core, event, "first", &log);
        let other_sink = add_tagged(&turn._core, OTHER, "elsewhere", &log);
        let root_sink = events.add_sink(event.to_bytes(), move |context| {
            assert_eq!(
                context
                    .core()
                    .handle(),
                expected_core
            );
        });

        fire(&turn._core, event);
        assert_eq!(*log.borrow(), ["second", "first"]);

        // An event nobody registered for reaches nobody, and neither does
        // one whose name only shares a prefix.
        log.borrow_mut()
            .clear();
        fire(&turn._core, c"events-order-test-unregistered");
        fire(&turn._core, c"events-order-tes");
        assert_eq!(*log.borrow(), [] as [&str; 0]);

        events.remove_sink(second_sink);
        events.remove_sink(first_sink);
        events.remove_sink(other_sink);
        events.remove_sink(root_sink);
    }

    /// A sink name is bytes up to its first NUL, not text, so it keeps whatever
    /// the caller registered: no name, or one that is not UTF-8.
    #[test]
    fn a_sink_is_matched_by_the_exact_bytes_of_its_name() {
        const EMPTY: &CStr = c"";
        const HIGH_BYTE: &[u8] = b"events-name-test-\xff\0";
        const OTHER_BYTE: &[u8] = b"events-name-test-\xfe\0";

        let _turn = registry_turn();
        let log = Rc::new(RefCell::new(Vec::new()));
        let high_byte = CStr::from_bytes_with_nul(HIGH_BYTE).expect("one trailing NUL");
        let other_byte = CStr::from_bytes_with_nul(OTHER_BYTE).expect("one trailing NUL");
        let high_sink = add_tagged(&_turn._core, high_byte, "high", &log);
        let empty_sink = add_tagged(&_turn._core, EMPTY, "empty", &log);

        fire(&_turn._core, high_byte);
        fire(&_turn._core, EMPTY);
        assert_eq!(*log.borrow(), ["high", "empty"]);

        // The same name with a different final byte is a different event.
        log.borrow_mut()
            .clear();
        fire(&_turn._core, other_byte);
        assert_eq!(*log.borrow(), [] as [&str; 0]);

        Events::new(&_turn._core).remove_sink(high_sink);
        Events::new(&_turn._core).remove_sink(empty_sink);
    }

    /// An event fired from inside a sink is a fire of its own: it takes its own
    /// snapshot, so it does call the sinks registered since the outer fire
    /// started.
    #[test]
    fn a_nested_fire_calls_the_sinks_registered_since_the_outer_one_started() {
        const OUTER: &CStr = c"events-nested-test-outer";
        const INNER: &CStr = c"events-nested-test-inner";

        let _turn = registry_turn();
        let log = Rc::new(RefCell::new(Vec::new()));
        let late = Rc::new(Cell::new(None));
        let early_sink = add_tagged(&_turn._core, INNER, "early", &log);
        let outer_sink = Events::new(&_turn._core).add_sink(OUTER.to_bytes(), {
            let log = Rc::clone(&log);
            let late = Rc::clone(&late);
            move |context| {
                log.borrow_mut()
                    .push("outer");
                late.set(Some(add_tagged(context.core(), INNER, "late", &log)));
                fire(context.core(), INNER);
            }
        });

        fire(&_turn._core, OUTER);
        assert_eq!(*log.borrow(), ["outer", "early", "late"]);

        let events = Events::new(&_turn._core);
        events.remove_sink(
            late.get()
                .expect("nested sink registered"),
        );
        events.remove_sink(early_sink);
        events.remove_sink(outer_sink);
    }

    /// What the sinks of one test event did. Every sink is registered with a
    /// pointer to the same record, so a whole fire can be checked at once.
    #[derive(Default)]
    struct Dispatch {
        /// The sink `driver_cb` removes from inside the fire it is called in,
        /// cleared once `checker_cb` has looked at it.
        victim: Option<EventSinkKey>,
        /// Whether the removed sink was still readable and marked dead later
        /// in the same fire, which is what defers the drop.
        victim_dead_mid_fire: bool,
        /// Whether the registry still owned the removed sink's `Box` at that
        /// point, which is what makes reading it sound.
        victim_held_mid_fire: bool,
        /// How many sinks the registry still held for the event at that point.
        /// A removal mid-fire must not have reclaimed one yet.
        sinks_mid_fire: usize,
        /// The sink `driver_cb` adds from inside a fire, which must not see
        /// the event already in flight.
        late: Option<EventSinkKey>,
        driver_calls: u32,
        victim_calls: u32,
        late_calls: u32,
    }

    #[test]
    fn a_fire_skips_sinks_removed_or_added_during_it_and_defers_the_removed_drop() {
        let _turn = registry_turn();
        let state = Rc::new(RefCell::new(Dispatch::default()));
        let events = Events::new(&_turn._core);
        let driver_owner = Rc::new(());
        let driver_released = Rc::downgrade(&driver_owner);
        let victim_owner = Rc::new(());
        let victim_released = Rc::downgrade(&victim_owner);

        // Sinks are called in the order they were added, so the driver
        // runs before the sink it removes and before the checker that
        // observes the removal.
        let driver = events.add_sink(EVENT.to_bytes(), {
            let state = Rc::clone(&state);
            move |context| {
                let _keep_owner = &driver_owner;
                let victim = {
                    let mut state = state.borrow_mut();
                    state.driver_calls += 1;
                    if state
                        .late
                        .is_some()
                    {
                        return;
                    }
                    state
                        .victim
                        .expect("victim registered")
                };
                let events = Events::new(context.core());
                events.remove_sink(victim);
                // Removing an already-dead sink is a no-op, not a second drop.
                events.remove_sink(victim);
                let late = events.add_sink(EVENT.to_bytes(), {
                    let state = Rc::clone(&state);
                    move |_| {
                        state
                            .borrow_mut()
                            .late_calls += 1
                    }
                });
                state
                    .borrow_mut()
                    .late = Some(late);
            }
        });
        let checker = events.add_sink(EVENT.to_bytes(), {
            let state = Rc::clone(&state);
            let victim_released = victim_released.clone();
            move |context| {
                let Some(victim) = state
                    .borrow_mut()
                    .victim
                    .take()
                else {
                    return;
                };
                let dead = context
                    .core()
                    .with_event_registry(|registry| {
                        registry
                            .sinks
                            .iter()
                            .find(|sink| sink.generation == victim.0)
                            .expect("deferred sink")
                            .dead
                    });
                let count = events_sink_count(context.core(), EVENT);
                let mut state = state.borrow_mut();
                state.victim_dead_mid_fire = dead;
                state.victim_held_mid_fire = victim_released
                    .upgrade()
                    .is_some();
                state.sinks_mid_fire = count;
            }
        });
        let victim = events.add_sink(EVENT.to_bytes(), {
            let state = Rc::clone(&state);
            move |_| {
                let _keep_owner = &victim_owner;
                state
                    .borrow_mut()
                    .victim_calls += 1
            }
        });
        state
            .borrow_mut()
            .victim = Some(victim);

        fire(&_turn._core, EVENT);

        assert_eq!(
            state
                .borrow()
                .driver_calls,
            1
        );
        assert_eq!(
            state
                .borrow()
                .victim_calls,
            0,
            "a removed sink was still called"
        );
        assert_eq!(
            state
                .borrow()
                .late_calls,
            0,
            "a sink added mid-fire saw that fire"
        );
        assert!(
            state
                .borrow()
                .victim_dead_mid_fire,
            "the removed sink was dropped before the fire finished",
        );
        assert!(
            state
                .borrow()
                .victim_held_mid_fire,
            "the registry dropped a sink the fire was still walking",
        );
        assert_eq!(
            state
                .borrow()
                .sinks_mid_fire,
            4,
            "a removal mid-fire reclaimed a sink the fire was still walking",
        );
        assert!(
            victim_released
                .upgrade()
                .is_none(),
            "the removed callback survived the fire"
        );
        assert_eq!(
            events_sink_count(&_turn._core, EVENT),
            3,
            "the sink removed mid-fire was not reclaimed when the fire ended",
        );

        fire(&_turn._core, EVENT);

        assert_eq!(
            state
                .borrow()
                .driver_calls,
            2
        );
        assert_eq!(
            state
                .borrow()
                .late_calls,
            1,
            "a sink added mid-fire missed the next"
        );
        assert_eq!(
            state
                .borrow()
                .victim_calls,
            0
        );

        let late = state
            .borrow()
            .late
            .expect("late sink registered");
        events.remove_sink(late);
        events.remove_sink(checker);
        events.remove_sink(driver);
        assert!(
            driver_released
                .upgrade()
                .is_none(),
            "a removed callback survived its handle"
        );
        assert_eq!(events_sink_count(&_turn._core, EVENT), 0, "a sink outlived the removal of its handle",);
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

        use super::super::tests::{fire, registry_turn};
        use super::super::*;
        use super::{events_generation, events_sink_count};

        use std::cell::Cell;
        use std::ffi::CStr;
        use std::rc::Rc;
        /// A hook name from the options table, so `hooks_build_events` is checked
        /// against a name it really registers.
        const TABLE_HOOK: &CStr = c"alert-bell";

        /// Membership, count and generation in the isolated registry.
        fn hook_state(core: &CoreState, name: &CStr) -> (bool, usize, u32) {
            (
                Events::new(core).is_hook_event(name.to_bytes()),
                events_sink_count(core, name),
                events_generation(core),
            )
        }

        /// A hook event already known is left exactly as it stands: tmux walked its
        /// list and returned, and nothing downstream may see a second sink, a moved
        /// generation or a different order.
        #[test]
        fn registering_a_hook_event_again_changes_nothing() {
            const NAME: &CStr = c"hooks-event-test-twice";

            let _registry = registry_turn();
            let events = Events::new(&_registry._core);
            events.add_hook(NAME.to_bytes());
            let after_first = hook_state(&_registry._core, NAME);
            assert!(after_first.0, "a registered hook is not an event");
            assert_eq!(after_first.1, 1, "one registration left more than one sink");

            events.add_hook(NAME.to_bytes());
            assert_eq!(
                hook_state(&_registry._core, NAME),
                after_first,
                "registering a known hook event allocated or renumbered something",
            );
            assert!(events.is_hook_event(NAME.to_bytes()));
        }

        /// A name nobody registered is not a hook event, and neither is one that only
        /// shares a prefix with one: the bytes up to the NUL have to match.
        #[test]
        fn a_name_is_a_hook_event_only_by_its_exact_bytes() {
            const NAME: &CStr = c"hooks-event-test-bytes";
            const PREFIX: &CStr = c"hooks-event-test-byte";
            const LONGER: &CStr = c"hooks-event-test-bytes-more";

            let _registry = registry_turn();
            let events = Events::new(&_registry._core);
            assert!(!events.is_hook_event(NAME.to_bytes()));
            events.add_hook(NAME.to_bytes());
            assert!(events.is_hook_event(NAME.to_bytes()));
            assert!(!events.is_hook_event(PREFIX.to_bytes()));
            assert!(!events.is_hook_event(LONGER.to_bytes()));
        }

        /// Somebody subscribing to a name says nothing about the name. The subscriber
        /// must not make it a hook event, must not stop it becoming one, and must keep
        /// the data it lent the registry when it goes away.
        #[test]
        fn an_ordinary_sink_neither_makes_nor_blocks_a_hook_event() {
            const NAME: &CStr = c"hooks-event-test-ordinary";

            let _registry = registry_turn();
            let calls = Rc::new(Cell::new(0));
            let events = Events::new(&_registry._core);
            let ordinary = events.add_sink(NAME.to_bytes(), {
                let calls = Rc::clone(&calls);
                move |_| calls.set(calls.get() + 1)
            });
            assert!(
                !events.is_hook_event(NAME.to_bytes()),
                "a subscriber to a name was read as the name being a hook",
            );

            // Fired before the name is a hook event, because the hook sink is the
            // real one and would go looking for the options of a running server.
            fire(&_registry._core, NAME);

            events.add_hook(NAME.to_bytes());
            assert!(events.is_hook_event(NAME.to_bytes()));
            assert_eq!(
                events_sink_count(&_registry._core, NAME),
                2,
                "the subscriber and the hook event did not both stay registered",
            );

            events.remove_sink(ordinary);
            assert!(events.is_hook_event(NAME.to_bytes()), "removing a subscriber unmade the hook event");
            // The registry only borrowed this, so it is still the test's to read.
            assert_eq!(calls.get(), 1, "the subscriber's own data did not survive");
        }

        /// Every hook sink is appended like any other, so one registered while its own
        /// event is firing is answerable for at once but is not part of the fire that
        /// registered it. The next fire calls it.
        #[test]
        fn a_hook_registered_during_its_own_fire_waits_for_the_next_one() {
            const NAME: &CStr = c"hooks-event-test-during-fire";

            /// A hook sink is the registry's own, so it is registered with no data of
            /// its own and has nowhere but here to report from.
            static HOOK_CALLS: ::core::sync::atomic::AtomicU32 = ::core::sync::atomic::AtomicU32::new(0);

            fn hook_cb(_notification: &Notification) {
                HOOK_CALLS.fetch_add(1, ::core::sync::atomic::Ordering::Relaxed);
            }

            fn hook_calls() -> u32 {
                HOOK_CALLS.load(::core::sync::atomic::Ordering::Relaxed)
            }

            let _registry = registry_turn();
            HOOK_CALLS.store(0, ::core::sync::atomic::Ordering::Relaxed);
            let registered = Rc::new(Cell::new(false));
            let known = Rc::new(Cell::new(false));
            let driver = Events::new(&_registry._core).add_sink(NAME.to_bytes(), {
                let registered = Rc::clone(&registered);
                let known = Rc::clone(&known);
                move |context| {
                    if registered.replace(true) {
                        return;
                    }
                    let events = Events::new(context.core());
                    events.add_hook_event(NAME.to_bytes(), |context| hook_cb(context));
                    known.set(events.is_hook_event(NAME.to_bytes()));
                }
            });

            fire(&_registry._core, NAME);
            assert!(known.get(), "a hook event was not answerable for until the fire ended",);
            assert_eq!(hook_calls(), 0, "a hook registered mid-fire was called by that fire",);

            fire(&_registry._core, NAME);
            assert_eq!(hook_calls(), 1, "a hook registered mid-fire missed the next fire",);

            Events::new(&_registry._core).remove_sink(driver);
        }

        /// A repeated startup registration must not add sinks a second time.
        #[test]
        fn building_the_table_hooks_again_adds_nothing() {
            let _registry = registry_turn();
            let events = Events::new(&_registry._core);
            events.build_hooks();
            let after_first = hook_state(&_registry._core, TABLE_HOOK);
            assert!(after_first.0, "a table hook is not a hook event");
            assert_eq!(after_first.1, 1, "a table hook was registered twice");

            events.build_hooks();
            assert_eq!(
                hook_state(&_registry._core, TABLE_HOOK),
                after_first,
                "rebuilding the table hooks registered them again",
            );
        }

        #[test]
        fn a_removed_box_outlives_its_registry_until_the_actual_owner_drops() {
            let registry = registry_turn();
            let held_owner = Rc::new(());
            let held_released = Rc::downgrade(&held_owner);
            let registry_owner = Rc::new(());
            let registry_released = Rc::downgrade(&registry_owner);
            let held = {
                Events::new(&registry._core).add_sink(b"held-hook", move |_| {
                    let _keep_owner = &held_owner;
                });
                Events::new(&registry._core).add_sink(b"owned-hook", move |_| {
                    let _keep_owner = &registry_owner;
                });
                registry
                    ._core
                    .with_event_registry(|registry| {
                        registry
                            .sinks
                            .remove(0)
                    })
            };
            assert!(
                held_released
                    .upgrade()
                    .is_some()
            );
            drop(registry);
            assert!(
                registry_released
                    .upgrade()
                    .is_none(),
                "registry teardown retained its callback"
            );
            assert!(
                held_released
                    .upgrade()
                    .is_some(),
                "removing a Box dropped its callback"
            );
            assert_eq!(
                held.name
                    .as_slice(),
                b"held-hook"
            );
            drop(held);
            assert!(
                held_released
                    .upgrade()
                    .is_none(),
                "the retained owner kept its callback"
            );
        }
    }
}
