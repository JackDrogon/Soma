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

use super::probe;
use crate::kernel::model_key::{EventSinkKey, HookMonitorKey};
use crate::kernel::queue_item::QueueItemId;
use crate::platform::bytes::c_string_bytes;
use bstr::BString;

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
    Control,
    /// The registry's own sink for a hook event, which is also what makes the
    /// name a hook event. There is at most one per name.
    HookEvent,
    HookMonitor(HookMonitorKey),
    WaitFor(QueueItemId),
    /// Only test builds can construct an arbitrary synchronous observer.
    #[allow(dead_code, reason = "the probe payload is deliberately uninhabited outside tests")]
    Probe(probe::Probe),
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
    use crate::app::core::CoreState;
    use crate::events::monitor::test_support::registry_turn;
    use crate::events::{Events, Notification, NotificationData, probe};
    use crate::kernel::model_key::EventSinkKey;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use crate::app::core::test_support::test_core;
    use std::ffi::CStr;
    const EVENT: &CStr = c"events-dispatch-test";

    #[test]
    fn concrete_hook_registration_preserves_byte_names_and_existing_sinks() {
        let mut registry = super::EventRegistry::default();
        crate::events::events::register_hook(&mut registry, b"@hook-\xff\0ignored");
        let generation = registry.generation;
        assert!(registry.is_hook_event(b"@hook-\xff"));
        assert_eq!(
            registry
                .sinks
                .len(),
            1
        );

        crate::events::events::register_hook(&mut registry, b"@hook-\xff");
        assert_eq!(registry.generation, generation);
        assert_eq!(
            registry
                .sinks
                .len(),
            1,
            "re-registration must keep the original sink"
        );
    }

    /// Given a sink that removes itself and appends another, when two fires run,
    /// then dispatch keeps registration order and calls the late sink only on the second fire.
    #[test]
    fn self_removal_and_late_registration_keep_dispatch_order() {
        // Given
        let core = test_core();
        let events = Events::new(
            core.events_borrow()
                .dispatch(),
        );
        let log = Rc::new(RefCell::new(Vec::new()));
        let own_key = Rc::new(Cell::new(None));
        let late_key = Rc::new(Cell::new(None));
        let driver = events.add_sink(
            b"keyed-event\0ignored",
            probe::sink({
                let log = Rc::clone(&log);
                let own_key = Rc::clone(&own_key);
                let late_key = Rc::clone(&late_key);
                move |context| {
                    log.borrow_mut()
                        .push("driver");
                    let server = context.server();
                    let events = Events::new(
                        server
                            .events()
                            .dispatch(),
                    );
                    events.remove_sink(
                        own_key
                            .get()
                            .unwrap(),
                    );
                    let log = Rc::clone(&log);
                    late_key.set(Some(events.add_sink(
                        b"keyed-event",
                        probe::sink(move |_| {
                            log.borrow_mut()
                                .push("late")
                        }),
                    )));
                }
            }),
        );
        own_key.set(Some(driver));
        let last = events.add_sink(
            b"keyed-event",
            probe::sink({
                let log = Rc::clone(&log);
                move |_| {
                    log.borrow_mut()
                        .push("last")
                }
            }),
        );

        // When / Then
        crate::server::event_dispatch::fire(
            core.server_borrow(),
            Notification::custom(b"keyed-event", NotificationData::new()),
        );
        assert_eq!(*log.borrow(), ["driver", "last"]);
        crate::server::event_dispatch::fire(
            core.server_borrow(),
            Notification::custom(b"keyed-event", NotificationData::new()),
        );
        assert_eq!(*log.borrow(), ["driver", "last", "last", "late"]);
        events.remove_sink(driver);
        events.remove_sink(last);
        events.remove_sink(
            late_key
                .get()
                .unwrap(),
        );
        assert_eq!(
            core.events_borrow()
                .dispatch()
                .with_registry_mut(|registry| registry
                    .sinks
                    .len()),
            0
        );
    }

    fn events_sink_count(
        dispatch: &crate::events::event_dispatch_state::EventDispatchState,
        name: &CStr,
    ) -> usize {
        let registry = dispatch
            .registry()
            .borrow_mut();
        registry
            .sinks
            .iter()
            .filter(|sink| {
                sink.name
                    .as_slice()
                    == name.to_bytes()
            })
            .count()
    }

    fn events_generation(core: &CoreState) -> u32 {
        core.events_borrow()
            .dispatch()
            .with_registry_mut(|registry| registry.generation)
    }

    fn fire(server: crate::server::ServerBorrow<'_>, name: &CStr) {
        crate::server::event_dispatch::fire(
            server,
            Notification::custom(name.to_bytes(), NotificationData::new()),
        );
    }

    /// A sink sharing the test's dispatch log, without lending stack storage to a callback.
    fn add_tagged(
        events: crate::events::Events<'_>,
        name: &CStr,
        tag: &'static str,
        log: &Rc<RefCell<Vec<&'static str>>>,
    ) -> EventSinkKey {
        let log = Rc::clone(log);
        events.add_sink(
            name.to_bytes(),
            probe::sink(move |_| {
                log.borrow_mut()
                    .push(tag)
            }),
        )
    }

    mod registry_growth {
        use super::{Cell, Events, Notification, NotificationData, Rc, probe, test_core};

        /// Given many sinks, when storage grows and an old key is removed, then remaining callbacks stay ordered.
        #[test]
        fn sink_keys_survive_growth_and_removal() {
            // Given
            let core = test_core();
            let events = Events::new(
                core.events_borrow()
                    .dispatch(),
            );
            let next = Rc::new(Cell::new(0));
            let first =
                events.add_sink(b"growth-\xff\0ignored", probe::sink(|_| panic!("removed sink was called")));
            for index in 0..128 {
                let next = Rc::clone(&next);
                events.add_sink(
                    b"growth-\xff",
                    probe::sink(move |_| {
                        assert_eq!(next.get(), index, "registration order changed");
                        next.set(index + 1);
                    }),
                );
            }

            // When
            events.remove_sink(first);
            crate::server::event_dispatch::fire(
                core.server_borrow(),
                Notification::custom(b"growth-\xff", NotificationData::new()),
            );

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
            ._core()
            .handle();
        let log = Rc::new(RefCell::new(Vec::new()));
        let events = Events::new(
            turn._core()
                .events_borrow()
                .dispatch(),
        );

        // Registered out of alphabetical order so the result cannot be
        // read as a sorted one.
        let second_sink = add_tagged(events, event, "second", &log);
        let first_sink = add_tagged(events, event, "first", &log);
        let other_sink = add_tagged(events, OTHER, "elsewhere", &log);
        let root_sink = events.add_sink(
            event.to_bytes(),
            probe::sink(move |context| {
                let clients = context
                    .server()
                    .clients();
                assert_eq!(clients.root(), expected_core);
            }),
        );

        fire(
            turn._core()
                .server_borrow(),
            event,
        );
        assert_eq!(*log.borrow(), ["second", "first"]);

        // An event nobody registered for reaches nobody, and neither does
        // one whose name only shares a prefix.
        log.borrow_mut()
            .clear();
        fire(
            turn._core()
                .server_borrow(),
            c"events-order-test-unregistered",
        );
        fire(
            turn._core()
                .server_borrow(),
            c"events-order-tes",
        );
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
        let events = Events::new(
            _turn
                ._core()
                .events_borrow()
                .dispatch(),
        );
        let log = Rc::new(RefCell::new(Vec::new()));
        let high_byte = CStr::from_bytes_with_nul(HIGH_BYTE).expect("one trailing NUL");
        let other_byte = CStr::from_bytes_with_nul(OTHER_BYTE).expect("one trailing NUL");
        let high_sink = add_tagged(events, high_byte, "high", &log);
        let empty_sink = add_tagged(events, EMPTY, "empty", &log);

        fire(
            _turn
                ._core()
                .server_borrow(),
            high_byte,
        );
        fire(
            _turn
                ._core()
                .server_borrow(),
            EMPTY,
        );
        assert_eq!(*log.borrow(), ["high", "empty"]);

        // The same name with a different final byte is a different event.
        log.borrow_mut()
            .clear();
        fire(
            _turn
                ._core()
                .server_borrow(),
            other_byte,
        );
        assert_eq!(*log.borrow(), [] as [&str; 0]);

        events.remove_sink(high_sink);
        events.remove_sink(empty_sink);
    }

    /// An event fired from inside a sink is a fire of its own: it takes its own
    /// snapshot, so it does call the sinks registered since the outer fire
    /// started.
    #[test]
    fn a_nested_fire_calls_the_sinks_registered_since_the_outer_one_started() {
        const OUTER: &CStr = c"events-nested-test-outer";
        const INNER: &CStr = c"events-nested-test-inner";

        let _turn = registry_turn();
        let events = Events::new(
            _turn
                ._core()
                .events_borrow()
                .dispatch(),
        );
        let log = Rc::new(RefCell::new(Vec::new()));
        let late = Rc::new(Cell::new(None));
        let early_sink = add_tagged(events, INNER, "early", &log);
        let outer_sink = events.add_sink(
            OUTER.to_bytes(),
            probe::sink({
                let log = Rc::clone(&log);
                let late = Rc::clone(&late);
                move |context| {
                    log.borrow_mut()
                        .push("outer");
                    let server = context.server();
                    late.set(Some(add_tagged(
                        crate::events::Events::new(
                            server
                                .events()
                                .dispatch(),
                        ),
                        INNER,
                        "late",
                        &log,
                    )));
                    fire(server, INNER);
                }
            }),
        );

        fire(
            _turn
                ._core()
                .server_borrow(),
            OUTER,
        );
        assert_eq!(*log.borrow(), ["outer", "early", "late"]);

        events.remove_sink(
            late.get()
                .expect("nested sink registered"),
        );
        events.remove_sink(early_sink);
        events.remove_sink(outer_sink);
    }

    /// C events.c:82,94 gives nested fires a fresh generation but frees dead sinks only at outermost return.
    #[test]
    fn nested_same_name_fire_retains_dead_sinks_until_the_outermost_return() {
        let core = test_core();
        let events = Events::new(
            core.events_borrow()
                .dispatch(),
        );
        let calls = Rc::new(RefCell::new(Vec::new()));
        let nested = Rc::new(Cell::new(false));
        let victim_key = Rc::new(Cell::new(None));
        let owner = Rc::new(());
        let retained = Rc::downgrade(&owner);
        events.add_sink(
            EVENT.to_bytes(),
            probe::sink({
                let calls = Rc::clone(&calls);
                let nested = Rc::clone(&nested);
                let victim_key = Rc::clone(&victim_key);
                let retained = retained.clone();
                move |context| {
                    let server = context.server();
                    let events = crate::events::Events::new(
                        server
                            .events()
                            .dispatch(),
                    );
                    let registry = server
                        .events()
                        .dispatch()
                        .registry();
                    if nested.replace(true) {
                        calls
                            .borrow_mut()
                            .push("inner");
                        let victim = victim_key
                            .get()
                            .unwrap();
                        events.remove_sink(victim);
                        events.remove_sink(victim);
                        assert_eq!(
                            registry
                                .borrow_mut()
                                .dispatch_depth,
                            2
                        );
                        return;
                    }
                    calls
                        .borrow_mut()
                        .push("outer");
                    add_tagged(events, EVENT, "late", &calls);
                    fire(server, EVENT);
                    assert_eq!(
                        registry
                            .borrow_mut()
                            .dispatch_depth,
                        1
                    );
                    assert!(
                        retained
                            .upgrade()
                            .is_some(),
                        "inner return reclaimed an outer sink"
                    );
                    {
                        let registry = registry.borrow_mut();
                        let victim = victim_key
                            .get()
                            .unwrap();
                        let sink = registry
                            .sinks
                            .iter()
                            .find(|sink| sink.generation == victim.generation())
                            .unwrap();
                        assert!(sink.dead);
                    }
                    calls
                        .borrow_mut()
                        .push("outer resumed");
                }
            }),
        );
        victim_key.set(Some(events.add_sink(
            EVENT.to_bytes(),
            probe::sink(move |_| {
                let _keep_owner = &owner;
                panic!("dead sink was called");
            }),
        )));
        events.add_sink(
            EVENT.to_bytes(),
            probe::sink({
                let calls = Rc::clone(&calls);
                move |context| {
                    let server = context.server();
                    let registry = server
                        .events()
                        .dispatch()
                        .registry();
                    let depth = registry
                        .borrow_mut()
                        .dispatch_depth;
                    calls
                        .borrow_mut()
                        .push(if depth == 2 { "inner tail" } else { "outer tail" });
                }
            }),
        );

        fire(core.server_borrow(), EVENT);

        assert_eq!(*calls.borrow(), ["outer", "inner", "inner tail", "late", "outer resumed", "outer tail"]);
        assert!(
            retained
                .upgrade()
                .is_none(),
            "outermost return retained the dead callback"
        );
        assert_eq!(
            events_sink_count(
                core.events_borrow()
                    .dispatch(),
                EVENT
            ),
            3
        );
        assert_eq!(
            core.events_borrow()
                .dispatch()
                .with_registry_mut(|registry| registry.dispatch_depth),
            0
        );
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
        let events = Events::new(
            _turn
                ._core()
                .events_borrow()
                .dispatch(),
        );
        let driver_owner = Rc::new(());
        let driver_released = Rc::downgrade(&driver_owner);
        let victim_owner = Rc::new(());
        let victim_released = Rc::downgrade(&victim_owner);

        // Sinks are called in the order they were added, so the driver
        // runs before the sink it removes and before the checker that
        // observes the removal.
        let driver = events.add_sink(
            EVENT.to_bytes(),
            probe::sink({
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
                    let server = context.server();
                    let events = crate::events::Events::new(
                        server
                            .events()
                            .dispatch(),
                    );
                    events.remove_sink(victim);
                    // Removing an already-dead sink is a no-op, not a second drop.
                    events.remove_sink(victim);
                    let late = events.add_sink(
                        EVENT.to_bytes(),
                        probe::sink({
                            let state = Rc::clone(&state);
                            move |_| {
                                state
                                    .borrow_mut()
                                    .late_calls += 1
                            }
                        }),
                    );
                    state
                        .borrow_mut()
                        .late = Some(late);
                }
            }),
        );
        let checker = events.add_sink(
            EVENT.to_bytes(),
            probe::sink({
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
                    let server = context.server();
                    let records = server
                        .events()
                        .dispatch()
                        .registry();
                    let dead = {
                        let registry = records.borrow_mut();
                        registry
                            .sinks
                            .iter()
                            .find(|sink| sink.generation == victim.generation())
                            .expect("deferred sink")
                            .dead
                    };
                    let count = events_sink_count(
                        server
                            .events()
                            .dispatch(),
                        EVENT,
                    );
                    let mut state = state.borrow_mut();
                    state.victim_dead_mid_fire = dead;
                    state.victim_held_mid_fire = victim_released
                        .upgrade()
                        .is_some();
                    state.sinks_mid_fire = count;
                }
            }),
        );
        let victim = events.add_sink(
            EVENT.to_bytes(),
            probe::sink({
                let state = Rc::clone(&state);
                move |_| {
                    let _keep_owner = &victim_owner;
                    state
                        .borrow_mut()
                        .victim_calls += 1
                }
            }),
        );
        state
            .borrow_mut()
            .victim = Some(victim);

        fire(
            _turn
                ._core()
                .server_borrow(),
            EVENT,
        );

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
            events_sink_count(
                _turn
                    ._core()
                    .events_borrow()
                    .dispatch(),
                EVENT
            ),
            3,
            "the sink removed mid-fire was not reclaimed when the fire ended",
        );

        fire(
            _turn
                ._core()
                .server_borrow(),
            EVENT,
        );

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
        assert_eq!(
            events_sink_count(
                _turn
                    ._core()
                    .events_borrow()
                    .dispatch(),
                EVENT
            ),
            0,
            "a sink outlived the removal of its handle",
        );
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

        use super::{CoreState, Events, events_generation, events_sink_count, fire, probe, registry_turn};

        use std::cell::Cell;
        use std::ffi::CStr;
        use std::rc::Rc;
        /// A hook name from the options table, so `hooks_build_events` is checked
        /// against a name it really registers.
        const TABLE_HOOK: &CStr = c"alert-bell";

        /// Membership, count and generation in the isolated registry.
        fn hook_state(core: &CoreState, name: &CStr) -> (bool, usize, u32) {
            (
                Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .is_hook_event(name.to_bytes()),
                events_sink_count(
                    core.events_borrow()
                        .dispatch(),
                    name,
                ),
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
            let events = Events::new(
                _registry
                    ._core()
                    .events_borrow()
                    .dispatch(),
            );
            events.add_hook(NAME.to_bytes());
            let after_first = hook_state(_registry._core(), NAME);
            assert!(after_first.0, "a registered hook is not an event");
            assert_eq!(after_first.1, 1, "one registration left more than one sink");

            events.add_hook(NAME.to_bytes());
            assert_eq!(
                hook_state(_registry._core(), NAME),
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
            let events = Events::new(
                _registry
                    ._core()
                    .events_borrow()
                    .dispatch(),
            );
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
            let events = Events::new(
                _registry
                    ._core()
                    .events_borrow()
                    .dispatch(),
            );
            let ordinary = events.add_sink(
                NAME.to_bytes(),
                probe::sink({
                    let calls = Rc::clone(&calls);
                    move |_| calls.set(calls.get() + 1)
                }),
            );
            assert!(
                !events.is_hook_event(NAME.to_bytes()),
                "a subscriber to a name was read as the name being a hook",
            );

            // Fired before the name is a hook event, because the hook sink is the
            // real one and would go looking for the options of a running server.
            fire(
                _registry
                    ._core()
                    .server_borrow(),
                NAME,
            );

            events.add_hook(NAME.to_bytes());
            assert!(events.is_hook_event(NAME.to_bytes()));
            assert_eq!(
                events_sink_count(
                    _registry
                        ._core()
                        .events_borrow()
                        .dispatch(),
                    NAME
                ),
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
            let mut registry = super::super::EventRegistry::default();
            let mut dispatch = registry.begin_dispatch();
            registry.add_hook_event(NAME.to_bytes());
            assert!(
                registry.is_hook_event(NAME.to_bytes()),
                "a hook event was not answerable for until the fire ended"
            );
            let hook_calls = usize::from(
                registry
                    .next_sink(&mut dispatch, NAME.to_bytes())
                    .is_some(),
            );
            assert_eq!(hook_calls, 0, "a hook registered mid-fire was called by that fire");
            drop(registry.finish_dispatch());

            let mut dispatch = registry.begin_dispatch();
            let hook_calls = usize::from(matches!(
                registry.next_sink(&mut dispatch, NAME.to_bytes()),
                Some(super::super::SinkKind::HookEvent)
            ));
            assert_eq!(hook_calls, 1, "a hook registered mid-fire missed the next fire");
            assert!(
                registry
                    .next_sink(&mut dispatch, NAME.to_bytes())
                    .is_none()
            );
            drop(registry.finish_dispatch());
        }

        /// A repeated startup registration must not add sinks a second time.
        #[test]
        fn building_the_table_hooks_again_adds_nothing() {
            let _registry = registry_turn();
            let events = Events::new(
                _registry
                    ._core()
                    .events_borrow()
                    .dispatch(),
            );
            events.build_hooks();
            let after_first = hook_state(_registry._core(), TABLE_HOOK);
            assert!(after_first.0, "a table hook is not a hook event");
            assert_eq!(after_first.1, 1, "a table hook was registered twice");

            events.build_hooks();
            assert_eq!(
                hook_state(_registry._core(), TABLE_HOOK),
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
                let input = registry
                    ._core()
                    .events_borrow();
                Events::new(input.dispatch()).add_sink(
                    b"held-hook",
                    probe::sink(move |_| {
                        let _keep_owner = &held_owner;
                    }),
                );
                Events::new(input.dispatch()).add_sink(
                    b"owned-hook",
                    probe::sink(move |_| {
                        let _keep_owner = &registry_owner;
                    }),
                );
                input
                    .dispatch()
                    .with_registry_mut(|registry| {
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
