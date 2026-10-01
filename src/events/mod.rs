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
//! Boxed sinks keep stable handles. Hook-event membership is the registry's own
//! [`SinkRole::HookEvent`] entry rather than a second list.

mod events;
mod hook_actions;
pub mod hooks;
pub mod monitor;
pub mod payload;

use crate::app::core::CoreState;
use bstr::BString;

use std::ops::Deref;
use std::sync::Arc;

pub(crate) use crate::events::payload::{Notification, NotificationData};
pub(crate) use events::Events;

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

/// Refusing one of this domain's own allocations keeps `xcalloc`'s contract:
/// the errno, the byte count and the exit status C reported.
fn events_out_of_memory(bytes: usize) -> ! {
    crate::fatal!(nix::errno::Errno::ENOMEM, "xcalloc: allocating {bytes} bytes")
}

/// An owned copy of C-string bytes under `xstrdup`'s failure policy.
fn events_own(value: &[u8]) -> BString {
    let value = crate::platform::bytes::c_string_bytes(value);
    let mut owned = Vec::new();
    owned
        .try_reserve_exact(value.len())
        .unwrap_or_else(|_| crate::fatal!(nix::errno::Errno::ENOMEM, "xstrdup"));
    owned.extend_from_slice(value);
    owned.into()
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
    /// Told when this sink is dropped, so a test can see the registry release
    /// a sink rather than infer it from what the registry still lists.
    #[cfg(test)]
    drop_witness: Option<&'static DropWitness>,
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

/// A flag a test arms on one real sink to see that sink dropped.
#[cfg(test)]
pub(crate) struct DropWitness(::core::sync::atomic::AtomicBool);

#[cfg(test)]
impl DropWitness {
    pub(crate) const fn new() -> Self {
        Self(::core::sync::atomic::AtomicBool::new(false))
    }

    pub(crate) fn dropped(&self) -> bool {
        self.0
            .load(::core::sync::atomic::Ordering::Relaxed)
    }

    pub(crate) fn reset(&self) {
        self.0
            .store(false, ::core::sync::atomic::Ordering::Relaxed);
    }
}

#[cfg(test)]
impl Drop for EventSink {
    fn drop(&mut self) {
        if let Some(witness) = self.drop_witness {
            witness
                .0
                .store(true, ::core::sync::atomic::Ordering::Relaxed);
        }
    }
}

/// Every sink the role has, and what one fire of an event is allowed to see.
#[derive(Default)]
pub(crate) struct EventRegistry {
    /// Sinks in the order they were registered, which is the order a fire
    /// calls them in.
    sinks: Vec<Box<EventSink>>,
    /// Stamped onto each new sink, so a fire can tell which sinks already
    /// existed when it started. It wraps, as the counter it replaces did.
    generation: u32,
    /// How many fires are on the stack. A sink may only be dropped at zero,
    /// because an outer fire may still hold the address of one an inner fire
    /// removed.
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
        // Finish fallible allocations before publishing the new generation.
        let name = events_own(name);
        self.sinks
            .try_reserve(1)
            .unwrap_or_else(|_| events_out_of_memory(size_of::<Box<EventSink>>()));
        let generation = self.generation + 1;
        let callback_size = size_of_val(&cb);
        let cb: Arc<dyn for<'a> Fn(&EventContext<'a>)> =
            Arc::try_new(cb).unwrap_or_else(|_| events_out_of_memory(callback_size));
        let sink = Box::try_new(EventSink {
            name,
            cb,
            role,
            dead: false,
            generation,
            #[cfg(test)]
            drop_witness: None,
        })
        .unwrap_or_else(|_| events_out_of_memory(size_of::<EventSink>()));
        self.generation = generation;
        self.sinks
            .push(sink);
        EventSinkKey(generation)
    }

    /// Takes an idle sink out, or marks it until the outer dispatch finishes.
    fn remove_sink(&mut self, key: EventSinkKey) -> Option<Box<EventSink>> {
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

    fn take_dead_sink(&mut self) -> Option<Box<EventSink>> {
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

/// How many sinks the registry still holds for `name`, dead ones included.
///
/// Whether a sink was dropped is otherwise invisible from outside, so this is
/// what lets a test tell a removal that reclaimed a sink from one that only
/// stopped calling it.
#[cfg(test)]
fn events_sink_count(core: &CoreState, name: &std::ffi::CStr) -> usize {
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

/// The registration counter, which a test reads to tell a registration that
/// allocated a sink from one that decided there was nothing to do.
#[cfg(test)]
fn events_generation(core: &CoreState) -> u32 {
    core.with_event_registry(|registry| registry.generation)
}

/// Arms `witness` on a registered sink, so a test can see the registry drop
/// that very sink.
#[cfg(test)]
fn events_watch_sink_drop(core: &CoreState, key: EventSinkKey, witness: &'static DropWitness) {
    witness.reset();
    core.with_event_registry(|registry| {
        let sink = registry
            .sinks
            .iter_mut()
            .find(|sink| sink.generation == key.0)
            .expect("registered sink");
        sink.drop_witness = Some(witness);
    });
}
/// What one fire owes its sinks, now that a sink is an ordinary Rust callback.
#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use crate::app::core::{CoreOwner, test_core};
    use std::ffi::CStr;
    const EVENT: &CStr = c"events-dispatch-test";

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

    /// Armed on the sinks below so the test sees the registry drop those very
    /// sinks, rather than reading a drop out of how many it still lists.
    static VICTIM_DROPPED: DropWitness = DropWitness::new();
    static DRIVER_DROPPED: DropWitness = DropWitness::new();

    #[test]
    fn a_fire_skips_sinks_removed_or_added_during_it_and_defers_the_removed_drop() {
        let _turn = registry_turn();
        let state = Rc::new(RefCell::new(Dispatch::default()));
        let events = Events::new(&_turn._core);

        // Sinks are called in the order they were added, so the driver
        // runs before the sink it removes and before the checker that
        // observes the removal.
        let driver = events.add_sink(EVENT.to_bytes(), {
            let state = Rc::clone(&state);
            move |context| {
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
                state.victim_held_mid_fire = !VICTIM_DROPPED.dropped();
                state.sinks_mid_fire = count;
            }
        });
        let victim = events.add_sink(EVENT.to_bytes(), {
            let state = Rc::clone(&state);
            move |_| {
                state
                    .borrow_mut()
                    .victim_calls += 1
            }
        });
        state
            .borrow_mut()
            .victim = Some(victim);
        events_watch_sink_drop(&_turn._core, driver, &DRIVER_DROPPED);
        events_watch_sink_drop(&_turn._core, victim, &VICTIM_DROPPED);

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
        assert!(VICTIM_DROPPED.dropped(), "the sink removed mid-fire was not dropped when the fire ended",);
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
        assert!(DRIVER_DROPPED.dropped(), "a sink removed outside a fire outlived the removal of its handle",);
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
            static HELD: DropWitness = DropWitness::new();
            static OWNED: DropWitness = DropWitness::new();
            let registry = registry_turn();
            HELD.reset();
            OWNED.reset();
            let held = {
                Events::new(&registry._core).add_hook(b"held-hook");
                Events::new(&registry._core).add_hook(b"owned-hook");
                registry
                    ._core
                    .with_event_registry(|registry| {
                        registry.sinks[0].drop_witness = Some(&HELD);
                        registry.sinks[1].drop_witness = Some(&OWNED);
                        registry
                            .sinks
                            .remove(0)
                    })
            };
            assert!(!HELD.dropped());
            drop(registry);
            assert!(OWNED.dropped(), "registry teardown must drop its own sink");
            assert!(!HELD.dropped(), "removing a Box is not dropping its owner");
            assert_eq!(
                held.name
                    .as_slice(),
                b"held-hook"
            );
            drop(held);
            assert!(HELD.dropped(), "the retained owner must eventually release the sink");
        }
    }

    mod sink_allocation {
        //! Exit behaviour of a sink's own allocations when one is refused.
        //!
        //! A sink used to be `xcalloc`ed with an `xstrdup`ed name, each of which ended
        //! the process under its own diagnostic rather than leaving a half-registered
        //! sink behind. The native registry keeps that policy, and it now has three
        //! allocations to keep it for: the name, the room the registry makes for one
        //! more sink, and the sink itself.
        //!
        //! That is a process-level fact, so every case re-runs this test binary as a
        //! child under the shared allocation interposer, which refuses exactly the one
        //! reservation under test.

        use std::ffi::{CStr, CString};
        use std::mem::size_of;
        use std::path::Path;
        use std::process::Output;

        use crate::app::log::{log_add_level, log_open};
        use crate::platform::alloc_failure_harness::{
            arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root, run_child,
        };

        use super::super::*;

        /// Length of the name a refused copy is asked to take. It is odd and unusual so
        /// no unrelated allocation in the child matches it.
        const NAME_SIZE: usize = 4093;

        /// The name of the cases that do not test the name copy. It has to be short
        /// enough that its own allocation cannot be confused with theirs.
        const SHORT_NAME: &CStr = c"sink-alloc";

        const CHILD_ENV: &str = "SOMA_EVENTS_SINK_ALLOC_FAILURE_CHILD";
        const LOG_PREFIX: &str = "tmux-events-sink-allocation-";
        const PROCEEDED: &str = "proceeded";

        #[derive(Clone, Copy, PartialEq, Eq)]
        enum Site {
            /// The registry's own copy of the sink name, the old `xstrdup`.
            Name,
            /// The room the registry makes for one more sink, which the intrusive list
            /// it replaces did not need.
            Room,
            /// The sink itself, the old `xcalloc(1, sizeof(struct events_sink))`.
            Sink,
        }

        const SITES: [Site; 3] = [Site::Name, Site::Room, Site::Sink];

        /// Which way into the registry the case takes. Both reach the same three
        /// allocations, so a hook event has the same failure policy the sink it is made
        /// of always had, and the dead node tmux would have allocated for it is gone
        /// rather than replaced.
        #[derive(Clone, Copy, PartialEq, Eq)]
        enum Entry {
            /// A caller registering its own sink.
            AddSink,
            /// The registry recording a name as a hook event, through
            /// [`hooks_add_event`].
            AddHookEvent,
        }

        const ENTRIES: [Entry; 2] = [Entry::AddSink, Entry::AddHookEvent];

        impl Entry {
            fn case(self) -> &'static str {
                match self {
                    Self::AddSink => "sink",
                    Self::AddHookEvent => "hook",
                }
            }
        }

        impl Site {
            fn case(self) -> &'static str {
                match self {
                    Self::Name => "name",
                    Self::Room => "room",
                    Self::Sink => "sink",
                }
            }

            fn child_test(self, entry: Entry) -> &'static str {
                match (entry, self) {
                    (Entry::AddSink, Self::Name) => "events::tests::sink_allocation::name_child",
                    (Entry::AddSink, Self::Room) => "events::tests::sink_allocation::room_child",
                    (Entry::AddSink, Self::Sink) => "events::tests::sink_allocation::sink_child",
                    (Entry::AddHookEvent, Self::Name) => "events::tests::sink_allocation::hook_name_child",
                    (Entry::AddHookEvent, Self::Room) => "events::tests::sink_allocation::hook_room_child",
                    (Entry::AddHookEvent, Self::Sink) => "events::tests::sink_allocation::hook_sink_child",
                }
            }

            /// Byte count the interposer refuses, which is the real reservation rather
            /// than the size the diagnostic quotes.
            fn fail_size(self) -> usize {
                match self {
                    Self::Name => NAME_SIZE,
                    Self::Room => room_reserve_malloc_size(),
                    Self::Sink => size_of::<EventSink>(),
                }
            }

            /// Text the refused reservation is fatal under, kept from the allocator C
            /// used at that step.
            fn expected_fatal(self) -> String {
                match self {
                    Self::Name => "fatal: Cannot allocate memory: xstrdup".to_owned(),
                    Self::Room => format!(
                        "fatal: Cannot allocate memory: xcalloc: allocating {} bytes",
                        size_of::<Box<EventSink>>()
                    ),
                    Self::Sink => format!(
                        "fatal: Cannot allocate memory: xcalloc: allocating {} bytes",
                        size_of::<EventSink>()
                    ),
                }
            }
        }

        /// Bytes the allocator sees when an empty registry makes room for its first
        /// sink. A vector reserves a whole capacity, not the one element the diagnostic
        /// reports.
        fn room_reserve_malloc_size() -> usize {
            let mut probe = Vec::<Box<EventSink>>::new();
            probe
                .try_reserve(1)
                .expect("probe reserve for an empty registry");
            probe
                .capacity()
                .checked_mul(size_of::<Box<EventSink>>())
                .expect("sink reserve size overflow")
        }

        #[test]
        fn sink_name_allocation_failure_exits_like_fatal() {
            prove_fatal(Site::Name, Entry::AddSink);
        }

        #[test]
        fn sink_room_allocation_failure_exits_like_fatal() {
            prove_fatal(Site::Room, Entry::AddSink);
        }

        #[test]
        fn sink_allocation_failure_exits_like_fatal() {
            prove_fatal(Site::Sink, Entry::AddSink);
        }

        #[test]
        fn hook_event_name_allocation_failure_exits_like_fatal() {
            prove_fatal(Site::Name, Entry::AddHookEvent);
        }

        #[test]
        fn hook_event_room_allocation_failure_exits_like_fatal() {
            prove_fatal(Site::Room, Entry::AddHookEvent);
        }

        #[test]
        fn hook_event_sink_allocation_failure_exits_like_fatal() {
            prove_fatal(Site::Sink, Entry::AddHookEvent);
        }

        /// Negative control: the same children registering the same sinks with only the
        /// interposer removed. Each path then finishes and records it, so the fatal
        /// exits above are attributable to the injected failure rather than to the
        /// registry or the child harness.
        #[test]
        fn sink_allocation_paths_proceed_without_the_injected_failure() {
            for (entry, site) in ENTRIES
                .into_iter()
                .flat_map(|entry| {
                    SITES
                        .into_iter()
                        .map(move |site| (entry, site))
                })
            {
                let run_root = new_run_root(&format!("events-{}-control-{}", entry.case(), site.case()));

                let output = spawn(&run_root, site, entry, None);
                let log = child_log(&run_root, LOG_PREFIX);

                assert_eq!(
                    output
                        .status
                        .code(),
                    Some(0),
                    "{} control child did not finish normally: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                    site.case(),
                    output.status,
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr),
                );
                assert!(
                    !log.contains("fatal:"),
                    "{} control child reported a fatal without an injected failure:\n{log}",
                    site.case(),
                );
                assert!(
                    run_root
                        .join(PROCEEDED)
                        .is_file(),
                    "{} control child never reached the end of the production path",
                    site.case(),
                );

                std::fs::remove_dir_all(&run_root).expect("failed to clean the sink control directory");
            }
        }

        fn prove_fatal(site: Site, entry: Entry) {
            let run_root = new_run_root(&format!("events-{}-{}", entry.case(), site.case()));
            let preload = compile_interposer(&run_root);

            let output = spawn(&run_root, site, entry, Some(&preload));
            let log = child_log(&run_root, LOG_PREFIX);

            assert_eq!(
                output
                    .status
                    .code(),
                Some(1),
                "{} refused allocation did not exit like fatal: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                site.case(),
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                !stderr.contains("memory allocation of"),
                "{} aborted in the allocator instead of exiting like fatal:\n{stderr}",
                site.case(),
            );
            assert_timestamped_fatal(&log, &site.expected_fatal());
            assert!(
                !run_root
                    .join(PROCEEDED)
                    .exists(),
                "{} recorded progress after a refused allocation",
                site.case(),
            );

            std::fs::remove_dir_all(&run_root).expect("failed to clean the sink failure directory");
        }

        fn spawn(run_root: &Path, site: Site, entry: Entry, preload: Option<&Path>) -> Output {
            run_child(run_root, CHILD_ENV, site.child_test(entry), site.fail_size(), preload)
        }

        fn idle_cb(_notification: &Notification) {}

        /// Registers one sink in the child with the interposer already armed, so the
        /// only reservation that can be refused is the case's own.
        fn run_site(site: Site, entry: Entry) {
            if std::env::var_os(CHILD_ENV).is_none() {
                return;
            }
            let _registry = super::registry_turn();
            log_add_level();
            log_open(b"events-sink-allocation");

            // The long name is built before arming, with spare capacity, so neither its
            // own buffer nor its length can be confused with the copy under test.
            let mut name = Vec::with_capacity(2 * NAME_SIZE);
            name.resize(NAME_SIZE, b'n');
            let name = CString::new(name).expect("the long name has no NUL");
            let name = match site {
                Site::Name => name.as_c_str(),
                Site::Room | Site::Sink => SHORT_NAME,
            };

            arm_interposer();
            match entry {
                Entry::AddSink => {
                    let sink =
                        Events::new(&_registry._core).add_sink(name.to_bytes(), |context| idle_cb(context));
                    std::fs::write(PROCEEDED, b"1").expect("failed to record sink allocation progress");
                    Events::new(&_registry._core).remove_sink(sink);
                }
                Entry::AddHookEvent => {
                    // A hook event is the registry's own, so there is no handle to
                    // give back and nothing else was allocated to account for.
                    Events::new(&_registry._core).add_hook(name.to_bytes());
                    std::fs::write(PROCEEDED, b"1").expect("failed to record hook event allocation progress");
                }
            }
        }

        #[test]
        fn name_child() {
            run_site(Site::Name, Entry::AddSink);
        }

        #[test]
        fn room_child() {
            run_site(Site::Room, Entry::AddSink);
        }

        #[test]
        fn sink_child() {
            run_site(Site::Sink, Entry::AddSink);
        }

        #[test]
        fn hook_name_child() {
            run_site(Site::Name, Entry::AddHookEvent);
        }

        #[test]
        fn hook_room_child() {
            run_site(Site::Room, Entry::AddHookEvent);
        }

        #[test]
        fn hook_sink_child() {
            run_site(Site::Sink, Entry::AddHookEvent);
        }
    }
}
