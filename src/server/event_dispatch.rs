//! Synchronous execution of event recipients in their registration order (tmux `events.c`).

use super::ServerBorrow;
use crate::events::{Notification, SinkKind};
use crate::platform::log::{LogBytes, log_get_level};

/// Publishes one notification at its origin; each sink finishes before the next is selected.
pub fn fire(server: ServerBorrow<'_>, mut notification: Notification) {
    // Step 1: prepare and log the payload before sampling the dispatch generation.
    notification.prepare();
    let name = notification.name();
    if log_get_level() != 0 {
        let values = notification
            .data()
            .log_bytes(
                server
                    .control()
                    .events(),
            );
        crate::log_debug!(
            "events_fire: {}: {}",
            LogBytes::new(name),
            LogBytes::new(crate::text::c_string_bytes(&values)),
        );
    }

    // Step 2: execute one owned recipient at a time, never holding the registry borrow.
    let events = crate::events::Events::new(
        server
            .ui()
            .events()
            .dispatch(),
    );
    let mut dispatch = events.begin();
    while let Some(kind) = events.next(&mut dispatch, name) {
        match kind {
            SinkKind::Control => crate::control::control_notification(server.control(), &notification),
            SinkKind::HookEvent => {
                if let Some(invocation) = crate::events::hooks::hooks_event(
                    server
                        .control()
                        .events(),
                    &notification,
                ) {
                    super::hook_invocations::execute(server, invocation);
                }
            }
            SinkKind::HookMonitor(key) => {
                if let Some(invocation) = crate::events::hooks::hooks_monitor_hook(
                    server
                        .control()
                        .events(),
                    &notification,
                    key,
                ) {
                    super::hook_invocations::execute(server, invocation);
                }
            }
            SinkKind::WaitFor(item) => super::wait_events::handle(server, &notification, item),
            SinkKind::Probe(probe) => probe_sink::run(server, &notification, &probe),
        }
    }

    // Step 3: release outermost deferred sinks before the notification leaves this call.
    events.finish();
}

/// Test builds run a probe sink's observer with this dispatch's server inputs.
#[cfg(any(test, feature = "test-support"))]
mod probe_sink {
    pub(super) use crate::server::test_support::probe::run;
}

/// Outside test builds `Probe` is uninhabited, or nothing could have built the observer: only server's test support can
/// (`test_support::probe::sink`).
#[cfg(not(any(test, feature = "test-support")))]
mod probe_sink {
    use crate::events::Notification;
    use crate::events::probe::Probe;
    use crate::server::ServerBorrow;

    /// Never reached: there is no probe sink to run.
    pub(super) fn run(_: ServerBorrow<'_>, _: &Notification, _: &Probe) {}
}

#[cfg(test)]
pub(crate) mod tests {
    use crate::events::test_support as E;
    use crate::events::{Events, Notification, NotificationData};
    use crate::kernel::model_key::EventSinkKey;
    use crate::server::test_support::{self as S, probe};
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    const EVENT: &str = "events-dispatch-test";

    pub(crate) struct RegistryTurn {
        _core: S::ServerFixture,
    }

    impl RegistryTurn {
        /// Borrows the fixture kept alive for this event test.
        pub(crate) fn _core(&self) -> &S::ServerFixture {
            &self._core
        }
    }

    /// Installs an empty server fixture for one event test.
    pub(crate) fn registry_turn() -> RegistryTurn {
        RegistryTurn {
            _core: S::ServerFixture::new(),
        }
    }

    /// Given a sink that removes itself and appends another, when two fires run,
    /// then dispatch keeps registration order and calls the late sink only on the second fire.
    #[test]
    fn self_removal_and_late_registration_keep_dispatch_order() {
        // Given
        let fixture = S::ServerFixture::new();
        let events = Events::new(
            fixture
                .borrow()
                .events()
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
            fixture.borrow(),
            Notification::custom(b"keyed-event", NotificationData::new()),
        );
        assert_eq!(*log.borrow(), ["driver", "last"]);
        crate::server::event_dispatch::fire(
            fixture.borrow(),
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
            fixture
                .borrow()
                .events()
                .dispatch()
                .with_registry_mut(|registry| E::event_registry::sink_count(registry)),
            0
        );
    }

    fn events_sink_count(
        dispatch: &crate::events::event_dispatch_state::EventDispatchState,
        name: &str,
    ) -> usize {
        E::event_registry::named_sink_count(
            &dispatch
                .registry()
                .borrow_mut(),
            name.as_bytes(),
        )
    }

    fn fire(server: crate::server::ServerBorrow<'_>, name: &[u8]) {
        crate::server::event_dispatch::fire(server, Notification::custom(name, NotificationData::new()));
    }

    /// A sink sharing the test's dispatch log, without lending stack storage to a callback.
    fn add_tagged(
        events: crate::events::Events<'_>,
        name: &[u8],
        tag: &'static str,
        log: &Rc<RefCell<Vec<&'static str>>>,
    ) -> EventSinkKey {
        let log = Rc::clone(log);
        events.add_sink(
            name,
            probe::sink(move |_| {
                log.borrow_mut()
                    .push(tag)
            }),
        )
    }

    mod registry_growth {
        use super::{Cell, Events, Notification, NotificationData, Rc, S, probe};

        /// Given many sinks, when storage grows and an old key is removed, then remaining callbacks stay ordered.
        #[test]
        fn sink_keys_survive_growth_and_removal() {
            // Given
            let fixture = S::ServerFixture::new();
            let events = Events::new(
                fixture
                    .borrow()
                    .events()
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
                fixture.borrow(),
                Notification::custom(b"growth-\xff", NotificationData::new()),
            );

            // Then
            assert_eq!(next.get(), 128, "growth lost a registered callback");
        }
    }

    #[test]
    fn a_fire_calls_the_sinks_of_its_own_name_in_registration_order() {
        const OTHER: &str = "events-order-test-other";
        let event: &str = "events-order-test";

        let turn = registry_turn();
        let expected_core = turn
            ._core()
            .borrow()
            .clients()
            .root();
        let log = Rc::new(RefCell::new(Vec::new()));
        let events = Events::new(
            turn._core()
                .borrow()
                .events()
                .dispatch(),
        );

        // Registered out of alphabetical order so the result cannot be
        // read as a sorted one.
        let second_sink = add_tagged(events, event.as_bytes(), "second", &log);
        let first_sink = add_tagged(events, event.as_bytes(), "first", &log);
        let other_sink = add_tagged(events, OTHER.as_bytes(), "elsewhere", &log);
        let root_sink = events.add_sink(
            event.as_bytes(),
            probe::sink(move |context| {
                let clients = context
                    .server()
                    .clients();
                assert_eq!(clients.root(), expected_core);
            }),
        );

        fire(
            turn._core()
                .borrow(),
            event.as_bytes(),
        );
        assert_eq!(*log.borrow(), ["second", "first"]);

        // An event nobody registered for reaches nobody, and neither does
        // one whose name only shares a prefix.
        log.borrow_mut()
            .clear();
        fire(
            turn._core()
                .borrow(),
            b"events-order-test-unregistered",
        );
        fire(
            turn._core()
                .borrow(),
            b"events-order-tes",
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
        const EMPTY: &str = "";
        const HIGH_BYTE: &[u8] = b"events-name-test-\xff";
        const OTHER_BYTE: &[u8] = b"events-name-test-\xfe";

        let _turn = registry_turn();
        let events = Events::new(
            _turn
                ._core()
                .borrow()
                .events()
                .dispatch(),
        );
        let log = Rc::new(RefCell::new(Vec::new()));
        let high_sink = add_tagged(events, HIGH_BYTE, "high", &log);
        let empty_sink = add_tagged(events, EMPTY.as_bytes(), "empty", &log);

        fire(
            _turn
                ._core()
                .borrow(),
            HIGH_BYTE,
        );
        fire(
            _turn
                ._core()
                .borrow(),
            EMPTY.as_bytes(),
        );
        assert_eq!(*log.borrow(), ["high", "empty"]);

        // The same name with a different final byte is a different event.
        log.borrow_mut()
            .clear();
        fire(
            _turn
                ._core()
                .borrow(),
            OTHER_BYTE,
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
        const OUTER: &str = "events-nested-test-outer";
        const INNER: &str = "events-nested-test-inner";

        let _turn = registry_turn();
        let events = Events::new(
            _turn
                ._core()
                .borrow()
                .events()
                .dispatch(),
        );
        let log = Rc::new(RefCell::new(Vec::new()));
        let late = Rc::new(Cell::new(None));
        let early_sink = add_tagged(events, INNER.as_bytes(), "early", &log);
        let outer_sink = events.add_sink(
            OUTER.as_bytes(),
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
                        INNER.as_bytes(),
                        "late",
                        &log,
                    )));
                    fire(server, INNER.as_bytes());
                }
            }),
        );

        fire(
            _turn
                ._core()
                .borrow(),
            OUTER.as_bytes(),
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
        let fixture = S::ServerFixture::new();
        let events = Events::new(
            fixture
                .borrow()
                .events()
                .dispatch(),
        );
        let calls = Rc::new(RefCell::new(Vec::new()));
        let nested = Rc::new(Cell::new(false));
        let victim_key = Rc::new(Cell::new(None));
        let owner = Rc::new(());
        let retained = Rc::downgrade(&owner);
        events.add_sink(
            EVENT.as_bytes(),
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
                        assert_eq!(E::event_registry::dispatch_depth(&registry.borrow_mut()), 2);
                        return;
                    }
                    calls
                        .borrow_mut()
                        .push("outer");
                    add_tagged(events, EVENT.as_bytes(), "late", &calls);
                    fire(server, EVENT.as_bytes());
                    assert_eq!(E::event_registry::dispatch_depth(&registry.borrow_mut()), 1);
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
                        assert!(E::event_registry::is_dead(&registry, victim).unwrap());
                    }
                    calls
                        .borrow_mut()
                        .push("outer resumed");
                }
            }),
        );
        victim_key.set(Some(events.add_sink(
            EVENT.as_bytes(),
            probe::sink(move |_| {
                let _keep_owner = &owner;
                panic!("dead sink was called");
            }),
        )));
        events.add_sink(
            EVENT.as_bytes(),
            probe::sink({
                let calls = Rc::clone(&calls);
                move |context| {
                    let server = context.server();
                    let registry = server
                        .events()
                        .dispatch()
                        .registry();
                    let depth = E::event_registry::dispatch_depth(&registry.borrow_mut());
                    calls
                        .borrow_mut()
                        .push(if depth == 2 { "inner tail" } else { "outer tail" });
                }
            }),
        );

        fire(fixture.borrow(), EVENT.as_bytes());

        assert_eq!(*calls.borrow(), ["outer", "inner", "inner tail", "late", "outer resumed", "outer tail"]);
        assert!(
            retained
                .upgrade()
                .is_none(),
            "outermost return retained the dead callback"
        );
        assert_eq!(
            events_sink_count(
                fixture
                    .borrow()
                    .events()
                    .dispatch(),
                EVENT
            ),
            3
        );
        assert_eq!(
            fixture
                .borrow()
                .events()
                .dispatch()
                .with_registry_mut(|registry| E::event_registry::dispatch_depth(registry)),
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
                .borrow()
                .events()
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
            EVENT.as_bytes(),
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
                        EVENT.as_bytes(),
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
            EVENT.as_bytes(),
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
                    let dead = E::event_registry::is_dead(&records.borrow_mut(), victim).expect("deferred sink");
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
            EVENT.as_bytes(),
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
                .borrow(),
            EVENT.as_bytes(),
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
                    .borrow()
                    .events()
                    .dispatch(),
                EVENT
            ),
            3,
            "the sink removed mid-fire was not reclaimed when the fire ended",
        );

        fire(
            _turn
                ._core()
                .borrow(),
            EVENT.as_bytes(),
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
                    .borrow()
                    .events()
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

        use super::{Events, events_sink_count, fire, probe, registry_turn};
        use std::cell::Cell;
        use std::rc::Rc;

        /// Somebody subscribing to a name says nothing about the name. The subscriber
        /// must not make it a hook event, must not stop it becoming one, and must keep
        /// the data it lent the registry when it goes away.
        #[test]
        fn an_ordinary_sink_neither_makes_nor_blocks_a_hook_event() {
            const NAME: &str = "hooks-event-test-ordinary";

            let _registry = registry_turn();
            let calls = Rc::new(Cell::new(0));
            let events = Events::new(
                _registry
                    ._core()
                    .borrow()
                    .events()
                    .dispatch(),
            );
            let ordinary = events.add_sink(
                NAME.as_bytes(),
                probe::sink({
                    let calls = Rc::clone(&calls);
                    move |_| calls.set(calls.get() + 1)
                }),
            );
            assert!(
                !events.is_hook_event(NAME.as_bytes()),
                "a subscriber to a name was read as the name being a hook",
            );

            // Fired before the name is a hook event, because the hook sink is the
            // real one and would go looking for the options of a running server.
            fire(
                _registry
                    ._core()
                    .borrow(),
                NAME.as_bytes(),
            );

            events.add_hook(NAME.as_bytes());
            assert!(events.is_hook_event(NAME.as_bytes()));
            assert_eq!(
                events_sink_count(
                    _registry
                        ._core()
                        .borrow()
                        .events()
                        .dispatch(),
                    NAME
                ),
                2,
                "the subscriber and the hook event did not both stay registered",
            );

            events.remove_sink(ordinary);
            assert!(events.is_hook_event(NAME.as_bytes()), "removing a subscriber unmade the hook event");
            // The registry only borrowed this, so it is still the test's to read.
            assert_eq!(calls.get(), 1, "the subscriber's own data did not survive");
        }
    }

    mod reentrancy {
        use super::{Cell, Events, Notification, NotificationData, Rc, S, probe};
        use crate::server::test_support::assert_idle_dispatch;

        /// Given two roots, when a byte-named event fires recursively, then only its owning sinks run.
        #[test]
        fn nested_byte_events_keep_their_explicit_root() {
            // Given
            let first = S::ServerFixture::new();
            let second = S::ServerFixture::new();
            let calls = Rc::new(Cell::new(0));
            let nested = Rc::new(Cell::new(false));
            Events::new(
                first
                    .borrow()
                    .events()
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
                    .borrow()
                    .events()
                    .dispatch(),
            )
            .add_sink(b"root-\xff", probe::sink(|_| panic!("event crossed role roots")));

            // When
            crate::server::event_dispatch::fire(
                first.borrow(),
                Notification::custom(b"root-\xff", NotificationData::new()),
            );

            // Then
            assert_eq!(calls.get(), 2, "nested dispatch must use the same root");
            assert_idle_dispatch(Events::new(
                first
                    .borrow()
                    .events()
                    .dispatch(),
            ));
        }
    }

    /// Production payloads are built and fired at once, and `fire` drops them before returning.
    /// These pin what that gives every reader: the named objects outlive dispatch on their own,
    /// and dispatch leaves no reference count different from before.
    mod dispatch_witnesses {
        use crate::events::{Events, Notification, NotificationData};
        use crate::kernel::client_flags::ClientFlags;
        use crate::kernel::model_key::{ClientKey, PaneKey, SessionKey, WinLinkKey, WindowKey};
        use crate::kernel::target::ResolvedTarget;
        use crate::mux::test_support::model_registry;
        use crate::server::ServerBorrow;
        use crate::server::test_support::{self as S, probe};
        use std::cell::Cell;
        use std::rc::Rc;

        /// A session holding two linked three-pane windows and an attached client.
        struct Model {
            session: SessionKey,
            links: [WinLinkKey; 2],
            windows: [WindowKey; 2],
            panes: Vec<PaneKey>,
            client: ClientKey,
        }

        fn model(fixture: &S::ServerFixture) -> Model {
            let server = fixture.borrow();
            crate::config::test_support::install_non_command_defaults(
                server
                    .mux()
                    .globals(),
            );
            let session = crate::server::session_lifecycle::create_session(
                server,
                crate::mux::test_support::session_init(),
            );
            let links =
                [S::link_window(server, session, 0, b"first"), S::link_window(server, session, 1, b"second")];
            let windows = links.map(|link| {
                server
                    .mux()
                    .with_registry(|registry| {
                        registry
                            .winlink(link)
                            .and_then(|link| link.window_key())
                            .unwrap()
                    })
            });
            let panes = server
                .mux()
                .with_registry(|registry| {
                    windows
                        .iter()
                        .flat_map(|&window| {
                            registry
                                .window(window)
                                .unwrap()
                                .panes()
                                .to_vec()
                        })
                        .collect()
                });
            let client = fixture
                .ui()
                .client_with(b"client", ClientFlags::empty(), Some(session));
            Model {
                session,
                links,
                windows,
                panes,
                client,
            }
        }

        /// Session pins, window `(links, pins)`, pane pins and client pins.
        type Counts = (Option<usize>, Vec<(usize, usize)>, Vec<usize>, usize);

        /// Every reference count a payload over this model could touch.
        fn counts(server: ServerBorrow<'_>, model: &Model) -> Counts {
            server
                .mux()
                .with_registry(|registry| {
                    let windows = model
                        .windows
                        .iter()
                        .map(|&window| {
                            let usage = registry
                                .window_usage(window)
                                .unwrap();
                            (usage.links, usage.pins)
                        })
                        .collect();
                    let panes = model
                        .panes
                        .iter()
                        .map(|&pane| model_registry::pane_pins(registry, pane).unwrap())
                        .collect();
                    let client = server
                        .clients()
                        .with_clients(|clients| clients.client_pins(model.client))
                        .unwrap();
                    (model_registry::session_pins(registry, model.session), windows, panes, client)
                })
        }

        type Build = fn(ServerBorrow<'_>, &Model) -> Box<NotificationData>;

        /// The payload shapes production builds: client, session, window, pane and winlink events.
        /// Each is built only when fired, as production does.
        const PRODUCTION_PAYLOADS: [Build; 5] = [
            |server, model| {
                let target =
                    crate::client::ClientView::new(server.clients(), model.client).notification_target();
                NotificationData::for_client(server.events(), model.client, target)
            },
            |server, model| NotificationData::for_session(server.mux(), model.session),
            |server, model| NotificationData::for_window(server.mux(), model.windows[1]),
            |server, model| NotificationData::for_pane_key(server.mux(), model.panes[4]),
            |server, model| NotificationData::for_winlink_key(server.mux(), model.links[0]),
        ];

        /// Asserts that every object the payload names, by item or by target, is registered and readable.
        fn assert_named_objects_registered(server: crate::server::ServerBorrow<'_>, data: &NotificationData) {
            let clients = server.clients();
            let mux = server.mux();
            if let Some(client) = data.client_key(b"client") {
                assert!(clients.with_clients(|clients| {
                    clients
                        .client(client)
                        .is_some()
                }));
            }
            let mut target = ResolvedTarget::ZEROED;
            assert!(crate::events::test_support::notification_data::get_target(data, mux, &mut target));
            mux.with_registry(|registry| {
                let session = data
                    .session_key(b"session")
                    .or(target.session);
                if let Some(session) = session {
                    assert!(
                        registry
                            .session(session)
                            .is_some()
                    );
                }
                for window in [data.window_key(b"window"), target.window]
                    .into_iter()
                    .flatten()
                {
                    let storage = registry
                        .window_storage(window)
                        .unwrap();
                    assert!(!storage.destroyed());
                }
                for pane in [data.pane_key(b"pane"), target.pane]
                    .into_iter()
                    .flatten()
                {
                    assert!(
                        registry
                            .pane(pane)
                            .is_some()
                    );
                }
            });
            // Every reader of object values resolves through the registry without panicking.
            let _ = data.log_bytes(
                server
                    .control()
                    .events(),
            );
            for field in data.public_fields() {
                let _ = field.render(
                    server
                        .control()
                        .events(),
                );
            }
        }

        /// C fires sinks before `event_payload_free`, and no sink destroys a model object (events.c:104-113).
        #[test]
        fn dispatch_sees_every_named_object_registered() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = S::ServerFixture::new();
            let model = model(&fixture);
            let seen = Rc::new(Cell::new(0));
            let observed = Rc::clone(&seen);
            Events::new(
                fixture
                    .borrow()
                    .events()
                    .dispatch(),
            )
            .add_sink(
                b"witness",
                probe::sink(move |context| {
                    assert_named_objects_registered(context.server(), context.data());
                    observed.set(observed.get() + 1);
                }),
            );

            for build in PRODUCTION_PAYLOADS {
                crate::server::event_dispatch::fire(
                    fixture.borrow(),
                    Notification::custom(b"witness", build(fixture.borrow(), &model)),
                );
            }

            assert_eq!(seen.get(), 5);
        }

        /// A fired payload is never the last owner: every count returns to its pre-fire value.
        #[test]
        fn fire_returns_every_reference_count_to_its_pre_fire_value() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = S::ServerFixture::new();
            let model = model(&fixture);
            Events::new(
                fixture
                    .borrow()
                    .events()
                    .dispatch(),
            )
            .add_sink(b"witness", probe::sink(|_| {}));
            let before = counts(fixture.borrow(), &model);

            for build in PRODUCTION_PAYLOADS {
                crate::server::event_dispatch::fire(
                    fixture.borrow(),
                    Notification::custom(b"witness", build(fixture.borrow(), &model)),
                );
                assert_eq!(counts(fixture.borrow(), &model), before);
            }
        }
    }

    mod cleanup {
        use crate::config::option_monitor::OptionMonitor;
        use crate::config::options::OptionScope;
        use crate::deadline::{DeadlineKind, DeadlineOwner};
        use crate::events::hooks::{HookMonitor, HookMonitorSpec, Hooks, release_hook_monitor};
        use crate::events::monitor::{MonitorNotifyFlags, MonitorTargetKind};
        use crate::events::{Events, Notification, NotificationData};
        use crate::kernel::model_key::{HookMonitorKey, MonitorKey};
        use crate::kernel::target::ResolvedTarget;
        use crate::runtime::build_current_thread;
        use crate::server::test_support::{self as S, probe};
        use std::rc::Rc;

        /// A global hook monitor with a live subscription and event sink.
        fn add_monitor(events: crate::events::EventsBorrow<'_>) -> HookMonitorKey {
            Hooks::new(events).add_monitor(
                HookMonitorSpec {
                    name: b"@cleanup",
                    kind: MonitorTargetKind::MONITOR_SESSION,
                    id: -1,
                    format: b"value",
                    flags: MonitorNotifyFlags::empty(),
                },
                ResolvedTarget::ZEROED,
                None,
                OptionScope::SESSION,
                true,
            );
            let globals = events
                .mux()
                .globals();
            let options = globals
                .global_session_options()
                .borrow();
            let entry = options
                .get_only(b"@cleanup")
                .unwrap();
            entry
                .monitor()
                .unwrap()
                .key()
        }

        fn set_key(events: crate::events::EventsBorrow<'_>, registration: HookMonitorKey) -> MonitorKey {
            HookMonitor::new(events.hook_monitors(), &OptionMonitor::new(registration))
                .unwrap()
                .key()
                .unwrap()
        }

        fn assert_released(
            events: crate::events::EventsBorrow<'_>,
            registration: HookMonitorKey,
            key: MonitorKey,
        ) {
            assert!(HookMonitor::new(events.hook_monitors(), &OptionMonitor::new(registration)).is_none());
            let records = crate::events::test_support::event_monitor_state::registry(
                events
                    .monitors()
                    .monitors(),
            );
            assert!({
                let mut sets = records.borrow_mut();
                sets.get_mut(key)
                    .is_none()
            });
            let deadlines = events
                .mux()
                .deadlines()
                .records();
            assert!(
                !deadlines
                    .borrow()
                    .is_armed(DeadlineOwner::Monitor(key), DeadlineKind::MonitorSubscriptions)
            );
        }

        #[test]
        fn dispatch_can_reentrantly_replace_and_remove_its_monitor() {
            let runtime = build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = S::ServerFixture::new();
            let events = fixture
                .borrow()
                .events();
            let first = add_monitor(events);
            let first_key = set_key(events, first);
            let observer = Events::new(events.dispatch()).add_sink(
                b"@reenter",
                probe::sink(|context| {
                    let server = context.server();
                    let events = server
                        .control()
                        .events();
                    let monitor_globals = events
                        .mux()
                        .globals();
                    let replacement = add_monitor(events);
                    let key = set_key(events, replacement);
                    let monitor = monitor_globals
                        .global_session_options()
                        .borrow_mut()
                        .get_only_mut(b"@cleanup")
                        .unwrap()
                        .take_monitor()
                        .unwrap();
                    release_hook_monitor(events, monitor);
                    assert_released(events, replacement, key);
                }),
            );

            crate::server::event_dispatch::fire(
                fixture.borrow(),
                Notification::custom(b"@reenter", NotificationData::new()),
            );

            assert_released(events, first, first_key);
            assert!({
                let globals = fixture
                    .borrow()
                    .mux()
                    .globals();
                let options = globals
                    .global_session_options()
                    .borrow();
                let entry = options
                    .get_only(b"@cleanup")
                    .unwrap();
                entry
                    .monitor()
                    .is_none()
            });
            Events::new(events.dispatch()).remove_sink(observer);
        }

        /// C hooks.c:361,428 matches the original monitor identity, not a same-name replacement during dispatch.
        #[test]
        fn in_flight_old_marker_cannot_fire_the_replacement_monitor() {
            let runtime = build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = S::ServerFixture::new();
            crate::config::test_support::install_non_command_defaults(
                fixture
                    .borrow()
                    .mux()
                    .globals(),
            );
            let events = fixture
                .borrow()
                .events();
            let replacement = Rc::new(std::cell::RefCell::new(None));
            let driver = Events::new(events.dispatch()).add_sink(
                b"@cleanup",
                probe::sink({
                    let replacement = Rc::clone(&replacement);
                    move |context| {
                        if replacement
                            .borrow()
                            .is_none()
                        {
                            let server = context.server();
                            let next = add_monitor(
                                server
                                    .control()
                                    .events(),
                            );
                            *replacement.borrow_mut() = Some(next);
                        }
                    }
                }),
            );
            let first = add_monitor(events);
            let first_key = set_key(events, first);
            let mut payload = NotificationData::new();
            crate::events::test_support::notification_data::set_hook_monitor(&mut payload, first);

            crate::server::event_dispatch::fire(fixture.borrow(), Notification::custom(b"@cleanup", payload));

            let second = replacement
                .borrow_mut()
                .take()
                .unwrap();
            Events::new(events.dispatch()).remove_sink(driver);
            assert_released(events, first, first_key);
            assert_ne!(first, second, "a reused slot must carry a new generation");
            let fires = || {
                let globals = fixture
                    .borrow()
                    .mux()
                    .globals();
                let options = globals
                    .global_session_options()
                    .borrow();
                options
                    .get_only(b"@cleanup")
                    .unwrap()
                    .fire_count()
            };
            assert_eq!(fires(), 0);

            let mut stale = NotificationData::new();
            crate::events::test_support::notification_data::set_hook_monitor(&mut stale, first);
            crate::server::event_dispatch::fire(fixture.borrow(), Notification::custom(b"@cleanup", stale));
            assert_eq!(fires(), 0, "old metadata matched a new same-name registration");

            let mut current = NotificationData::new();
            crate::events::test_support::notification_data::set_hook_monitor(&mut current, second);
            crate::server::event_dispatch::fire(fixture.borrow(), Notification::custom(b"@cleanup", current));
            assert_eq!(fires(), 1, "the replacement did not accept its own marker");
            crate::queue::test_support::discard_global_queue(
                fixture
                    .borrow()
                    .clients()
                    .queue(),
            );
        }
    }

    mod notifications {
        use crate::control::test_support as C;
        use crate::control::{ControlClients, ControlGuard};
        use crate::events::Events;
        use crate::events::payload::{Notification, NotificationData};
        use crate::format::{FormatFlags, FormatTag, FormatTree};
        use crate::kernel::client_flags::ClientFlags;
        use crate::kernel::geometry::Size;
        use crate::kernel::model_key::{ClientKey, PaneKey, SessionKey, WindowKey};
        use crate::mux::test_support::{model_registry, register_session, win_link, win_links_mut, window};
        use crate::server::ServerBorrow;
        use crate::server::test_support::{self as S, control::replies};

        /// A client whose notifications stay observable in its ordinary reply queue.
        fn client(fixture: &S::ServerFixture, flags: ClientFlags, session: Option<SessionKey>) -> ClientKey {
            let key = fixture
                .ui()
                .client_with(b"client-\xff", flags, session);
            C::install_queued(
                fixture
                    .borrow()
                    .control(),
                key,
            );
            key
        }

        /// A linked one-pane window built with production registry membership operations.
        fn linked_pane(server: ServerBorrow<'_>, session: SessionKey) -> (WindowKey, PaneKey) {
            crate::config::test_support::install_non_command_defaults(
                server
                    .mux()
                    .globals(),
            );
            let pane = crate::ui::test_support::pane(
                server.ui(),
                Size {
                    width: 10,
                    height: 5,
                },
            );
            let window = server
                .mux()
                .with_registry_mut(|registry| {
                    let window = registry
                        .pane(pane)
                        .unwrap()
                        .window_key()
                        .unwrap();
                    let link = win_links_mut::new(registry)
                        .add_winlink(session, 0)
                        .unwrap();
                    win_link::link_window(
                        registry
                            .winlink_mut(link)
                            .unwrap(),
                        window,
                    );
                    window::add_winlink_key(
                        registry
                            .window_mut(window)
                            .unwrap(),
                        link,
                    );
                    model_registry::retain_window_link(registry, window).unwrap();
                    registry
                        .session_mut(session)
                        .unwrap()
                        .set_current_key(Some(link));
                    window
                });
            (window, pane)
        }

        mod fan_out {
            use super::{
                ClientFlags, ControlClients, ControlGuard, Notification, NotificationData, S, client, replies,
            };

            /// Given eligible, exiting, ordinary and detached clients, when events arrive, then only eligible sinks receive raw bytes in order.
            #[test]
            fn only_active_control_clients_receive_notifications_in_order() {
                // Given
                let fixture = S::ServerFixture::new();
                ControlClients::new(
                    fixture
                        .borrow()
                        .control(),
                )
                .build_events();
                let eligible = client(&fixture, ClientFlags::CONTROL, None);
                let ordinary = client(&fixture, ClientFlags::empty(), None);
                let exiting = client(&fixture, ClientFlags::CONTROL | ClientFlags::EXIT, None);
                let detached = client(&fixture, ClientFlags::CONTROL, None);
                fixture
                    .borrow()
                    .clients()
                    .with_clients_mut(|clients| assert!(clients.detach_client(detached)));

                // When
                let mut changed = NotificationData::new();
                changed.set(b"paste_buffer", b"buffer-\xff");
                crate::server::event_dispatch::fire(fixture.borrow(), Notification::PasteBufferChanged(changed));
                let mut deleted = NotificationData::new();
                deleted.set(b"paste_buffer", b"buffer-\xfe");
                crate::server::event_dispatch::fire(fixture.borrow(), Notification::PasteBufferDeleted(deleted));
                crate::server::event_dispatch::fire(
                    fixture.borrow(),
                    Notification::SessionCreated(NotificationData::new()),
                );
                crate::server::event_dispatch::fire(
                    fixture.borrow(),
                    Notification::SessionClosed(NotificationData::new()),
                );

                // Then
                assert_eq!(
                    replies(fixture.borrow(), eligible),
                    [
                        b"%paste-buffer-changed buffer-\xff".to_vec(),
                        b"%paste-buffer-deleted buffer-\xfe".to_vec(),
                        b"%sessions-changed".to_vec(),
                        b"%sessions-changed".to_vec(),
                    ]
                );
                for key in [ordinary, exiting, detached] {
                    assert!(
                        replies(fixture.borrow(), key).is_empty(),
                        "ineligible client {key:?} received a notification"
                    );
                }
            }

            /// Given a command guard, when routed notifications arrive, then the end precedes their original event order.
            #[test]
            fn routed_notifications_wait_for_the_guard_to_close() {
                // Given
                let fixture = S::ServerFixture::new();
                ControlClients::new(
                    fixture
                        .borrow()
                        .control(),
                )
                .build_events();
                let key = client(&fixture, ClientFlags::CONTROL, None);
                let control = ControlClients::new(
                    fixture
                        .borrow()
                        .control(),
                )
                .context(key);
                control.write_guard(ControlGuard::Begin, 10, 2, true);

                // When
                crate::server::event_dispatch::fire(
                    fixture.borrow(),
                    Notification::SessionCreated(NotificationData::new()),
                );
                let mut data = NotificationData::new();
                data.set(b"paste_buffer", b"raw-\xff");
                crate::server::event_dispatch::fire(fixture.borrow(), Notification::PasteBufferDeleted(data));
                control.write_guard(ControlGuard::End, 10, 2, true);

                // Then
                assert_eq!(
                    replies(fixture.borrow(), key),
                    [
                        b"%begin 10 2 1".to_vec(),
                        b"%end 10 2 1".to_vec(),
                        b"%sessions-changed".to_vec(),
                        b"%paste-buffer-deleted raw-\xff".to_vec(),
                    ]
                );
            }

            /// Given incomplete payloads, when every routed event is published, then no partial notification is emitted.
            #[test]
            fn incomplete_payloads_emit_nothing() {
                // Given
                let fixture = S::ServerFixture::new();
                ControlClients::new(
                    fixture
                        .borrow()
                        .control(),
                )
                .build_events();
                let key = client(&fixture, ClientFlags::CONTROL, None);

                // When
                for event in [
                    Notification::PaneModeChanged(NotificationData::new()),
                    Notification::WindowLayoutChanged(NotificationData::new()),
                    Notification::WindowPaneChanged(NotificationData::new()),
                    Notification::WindowLinked(NotificationData::new()),
                    Notification::WindowUnlinked(NotificationData::new()),
                    Notification::WindowRenamed(NotificationData::new()),
                    Notification::ClientSessionChanged(NotificationData::new()),
                    Notification::ClientDetached(NotificationData::new()),
                    Notification::SessionRenamed(NotificationData::new()),
                    Notification::SessionWindowChanged(NotificationData::new()),
                    Notification::PasteBufferChanged(NotificationData::new()),
                    Notification::PasteBufferDeleted(NotificationData::new()),
                    Notification::custom(b"not-a-control-event", NotificationData::new()),
                ] {
                    crate::server::event_dispatch::fire(fixture.borrow(), event);
                }

                // Then
                assert!(replies(fixture.borrow(), key).is_empty());
            }
        }

        mod object_notifications {
            use super::{
                ClientFlags, ControlClients, Events, FormatFlags, FormatTag, FormatTree, Notification,
                NotificationData, S, client, linked_pane, register_session, replies,
            };
            use crate::mux::test_support::{layout_tree, window};
            use crate::server::test_support::probe;

            /// C control-notify.c:130 selects live recipients and session membership at the control sink.
            #[test]
            fn preceding_sink_changes_recipient_eligibility_and_window_scope() {
                let fixture = S::ServerFixture::new();
                let session = register_session(
                    fixture
                        .borrow()
                        .mux(),
                    43,
                    b"session",
                    3,
                );
                let other = register_session(
                    fixture
                        .borrow()
                        .mux(),
                    44,
                    b"other",
                    3,
                );
                let (window, _) = linked_pane(fixture.borrow(), session);
                let moved = client(&fixture, ClientFlags::CONTROL, Some(session));
                let enabled = client(&fixture, ClientFlags::empty(), Some(session));
                let exiting = client(&fixture, ClientFlags::CONTROL, Some(session));
                let detached = client(&fixture, ClientFlags::CONTROL, Some(session));
                Events::new(
                    fixture
                        .borrow()
                        .events()
                        .dispatch(),
                )
                .add_sink(
                    b"window-unlinked",
                    probe::sink(move |context| {
                        let clients = context
                            .server()
                            .clients();
                        clients.with_registry_and_clients_mut(|models, clients| {
                            clients
                                .client_mut(moved)
                                .unwrap()
                                .set_session(models.session(other));
                            clients
                                .client_mut(enabled)
                                .unwrap()
                                .apply_flags(ClientFlags::CONTROL, ClientFlags::empty());
                            clients
                                .client_mut(exiting)
                                .unwrap()
                                .apply_flags(ClientFlags::EXIT, ClientFlags::empty());
                            assert!(clients.detach_client(detached));
                        });
                    }),
                );
                ControlClients::new(
                    fixture
                        .borrow()
                        .control(),
                )
                .build_events();
                let mut data = NotificationData::new();
                data.set_window_key(
                    fixture
                        .borrow()
                        .mux(),
                    b"window",
                    window,
                );

                crate::server::event_dispatch::fire(fixture.borrow(), Notification::WindowUnlinked(data));

                assert_eq!(replies(fixture.borrow(), moved), [b"%unlinked-window-close @0".to_vec()]);
                assert_eq!(replies(fixture.borrow(), enabled), [b"%window-close @0".to_vec()]);
                assert!(replies(fixture.borrow(), exiting).is_empty());
                assert!(replies(fixture.borrow(), detached).is_empty());
            }

            /// C control-notify.c:206 reads the changed client's live session and each observer's attachment.
            #[test]
            fn preceding_sink_changes_the_session_and_attached_observers() {
                let fixture = S::ServerFixture::new();
                let session = register_session(
                    fixture
                        .borrow()
                        .mux(),
                    43,
                    b"session",
                    3,
                );
                let other = register_session(
                    fixture
                        .borrow()
                        .mux(),
                    44,
                    b"other",
                    3,
                );
                let changed = client(&fixture, ClientFlags::CONTROL, Some(session));
                let leaving = client(&fixture, ClientFlags::CONTROL, Some(session));
                let joining = client(&fixture, ClientFlags::CONTROL, None);
                Events::new(
                    fixture
                        .borrow()
                        .events()
                        .dispatch(),
                )
                .add_sink(
                    b"client-session-changed",
                    probe::sink(move |context| {
                        let clients = context
                            .server()
                            .clients();
                        clients.with_registry_and_clients_mut(|models, clients| {
                            clients
                                .client_mut(changed)
                                .unwrap()
                                .set_session(models.session(other));
                            clients
                                .client_mut(leaving)
                                .unwrap()
                                .set_session(None);
                            clients
                                .client_mut(joining)
                                .unwrap()
                                .set_session(models.session(session));
                        });
                    }),
                );
                ControlClients::new(
                    fixture
                        .borrow()
                        .control(),
                )
                .build_events();
                let mut data = NotificationData::new();
                data.set_client_key(
                    fixture
                        .borrow()
                        .clients()
                        .clients(),
                    b"client",
                    changed,
                );

                crate::server::event_dispatch::fire(fixture.borrow(), Notification::ClientSessionChanged(data));

                assert_eq!(replies(fixture.borrow(), changed), [b"%session-changed $44 other".to_vec()]);
                assert_eq!(
                    replies(fixture.borrow(), joining),
                    [b"%client-session-changed client-\xff $44 other".to_vec()]
                );
                assert!(replies(fixture.borrow(), leaving).is_empty());
            }

            /// C control-notify.c:66 expands the live layout after earlier sinks, not the payload's old geometry.
            #[test]
            fn preceding_sink_layout_change_is_visible_to_control_expansion() {
                let fixture = S::ServerFixture::new();
                let session = register_session(
                    fixture
                        .borrow()
                        .mux(),
                    43,
                    b"session",
                    3,
                );
                let (window, pane) = linked_pane(fixture.borrow(), session);
                fixture
                    .borrow()
                    .mux()
                    .with_registry_mut(|registry| {
                        let window = registry
                            .window_mut(window)
                            .unwrap();
                        let root = layout_tree::create(window.layout_mut(), None);
                        window
                            .layout_mut()
                            .set_size(root, 10, 5, 0, 0);
                        layout_tree::make_leaf(window.layout_mut(), root, pane);
                        window::set_layout_root(window, Some(root));
                    });
                let observer = client(&fixture, ClientFlags::CONTROL, Some(session));
                Events::new(
                    fixture
                        .borrow()
                        .events()
                        .dispatch(),
                )
                .add_sink(
                    b"window-layout-changed",
                    probe::sink(move |context| {
                        let mux = context
                            .server()
                            .mux();
                        mux.with_registry_mut(|registry| {
                            let window = registry
                                .window_mut(window)
                                .unwrap();
                            let root = window
                                .layout_root()
                                .unwrap();
                            window
                                .layout_mut()
                                .set_size(root, 20, 7, 0, 0);
                        });
                    }),
                );
                ControlClients::new(
                    fixture
                        .borrow()
                        .control(),
                )
                .build_events();
                let mut data = NotificationData::new();
                data.set_window_key(
                    fixture
                        .borrow()
                        .mux(),
                    b"window",
                    window,
                );

                crate::server::event_dispatch::fire(fixture.borrow(), Notification::WindowLayoutChanged(data));

                let lines = replies(fixture.borrow(), observer);
                assert_eq!(lines.len(), 1);
                let fields: Vec<_> = lines[0]
                    .split(|byte| *byte == b' ')
                    .collect();
                assert_eq!(fields.len(), 5);
                assert_eq!(fields[0], b"%layout-change");
                assert_eq!(fields[1], b"@0");
                for layout in &fields[2..4] {
                    assert!(layout.ends_with(b",20x7,0,0,0"), "stale layout: {layout:?}");
                }
            }

            /// Given a ready linked layout, when its event arrives, then only clients linked to that window receive its expanded bytes.
            #[test]
            fn layout_expansion_is_sent_only_to_linked_clients() {
                // Given
                let fixture = S::ServerFixture::new();
                let session = register_session(
                    fixture
                        .borrow()
                        .mux(),
                    43,
                    b"session",
                    3,
                );
                let other = register_session(
                    fixture
                        .borrow()
                        .mux(),
                    44,
                    b"other",
                    3,
                );
                let (window, pane) = linked_pane(fixture.borrow(), session);
                let mux = fixture
                    .borrow()
                    .mux();
                mux.with_registry_mut(|registry| {
                    let window = registry
                        .window_mut(window)
                        .unwrap();
                    let root = layout_tree::create(window.layout_mut(), None);
                    window
                        .layout_mut()
                        .set_size(root, 10, 5, 0, 0);
                    layout_tree::make_leaf(window.layout_mut(), root, pane);
                    window::set_layout_root(window, Some(root));
                });
                ControlClients::new(
                    fixture
                        .borrow()
                        .control(),
                )
                .build_events();
                let linked = client(&fixture, ClientFlags::CONTROL, Some(session));
                let unlinked = client(&fixture, ClientFlags::CONTROL, Some(other));
                let unattached = client(&fixture, ClientFlags::CONTROL, None);
                let winlink = mux.with_registry(|registry| {
                    registry
                        .session(session)
                        .unwrap()
                        .current_key()
                });
                let mut tree = FormatTree::new_no_jobs(
                    fixture
                        .borrow()
                        .formats(),
                    Some(linked),
                    None,
                    FormatTag::None,
                    FormatFlags::empty(),
                );
                tree.defaults_by_key(Some(linked), Some(session), winlink, None);
                let expected = tree.expand(
                    b"%layout-change #{window_id} #{window_layout} #{window_visible_layout} #{window_raw_flags}",
                );

                // When
                let mut data = NotificationData::new();
                data.set_window_key(mux, b"window", window);
                crate::server::event_dispatch::fire(fixture.borrow(), Notification::WindowLayoutChanged(data));

                // Then
                assert_eq!(replies(fixture.borrow(), linked), [expected.to_vec()]);
                assert!(replies(fixture.borrow(), unlinked).is_empty());
                assert!(replies(fixture.borrow(), unattached).is_empty());
            }

            /// Given linked, unlinked and unattached clients, when window events arrive, then each sees its own scope and IDs.
            #[test]
            fn window_scope_is_selected_per_attached_client() {
                // Given
                let fixture = S::ServerFixture::new();
                let session = register_session(
                    fixture
                        .borrow()
                        .mux(),
                    43,
                    b"session-\xff",
                    3,
                );
                let other = register_session(
                    fixture
                        .borrow()
                        .mux(),
                    44,
                    b"other",
                    3,
                );
                let (window, pane) = linked_pane(fixture.borrow(), session);
                ControlClients::new(
                    fixture
                        .borrow()
                        .control(),
                )
                .build_events();
                let linked = client(&fixture, ClientFlags::CONTROL, Some(session));
                let unlinked = client(&fixture, ClientFlags::CONTROL, Some(other));
                let unattached = client(&fixture, ClientFlags::CONTROL, None);

                // When
                let mux = fixture
                    .borrow()
                    .mux();
                let mut data = NotificationData::new();
                data.set_pane_key(mux, b"pane", pane);
                crate::server::event_dispatch::fire(fixture.borrow(), Notification::PaneModeChanged(data));
                let mut data = NotificationData::new();
                data.set_pane_key(mux, b"pane", pane);
                data.set_window_key(mux, b"window", window);
                crate::server::event_dispatch::fire(fixture.borrow(), Notification::WindowPaneChanged(data));
                for event in
                    [Notification::WindowLinked, Notification::WindowUnlinked, Notification::WindowRenamed]
                {
                    let mut data = NotificationData::new();
                    data.set_window_key(mux, b"window", window);
                    data.set(b"new_name", b"window-\xfe");
                    crate::server::event_dispatch::fire(fixture.borrow(), event(data));
                }
                let mut data = NotificationData::new();
                data.set_session_key(mux, b"session", session);
                data.set_window_key(mux, b"window", window);
                crate::server::event_dispatch::fire(fixture.borrow(), Notification::SessionWindowChanged(data));

                // Then
                let common = [b"%pane-mode-changed %0".to_vec(), b"%window-pane-changed @0 %0".to_vec()];
                assert_eq!(
                    replies(fixture.borrow(), linked),
                    [
                        common[0].clone(),
                        common[1].clone(),
                        b"%window-add @0".to_vec(),
                        b"%window-close @0".to_vec(),
                        b"%window-renamed @0 window-\xfe".to_vec(),
                        b"%session-window-changed $43 @0".to_vec()
                    ]
                );
                assert_eq!(
                    replies(fixture.borrow(), unlinked),
                    [
                        common[0].clone(),
                        common[1].clone(),
                        b"%unlinked-window-add @0".to_vec(),
                        b"%unlinked-window-close @0".to_vec(),
                        b"%unlinked-window-renamed @0 window-\xfe".to_vec(),
                        b"%session-window-changed $43 @0".to_vec()
                    ]
                );
                assert_eq!(
                    replies(fixture.borrow(), unattached),
                    [common[0].clone(), common[1].clone(), b"%session-window-changed $43 @0".to_vec()]
                );
            }

            /// Given the changed client and an attached observer, when session events arrive, then their distinct names and IDs stay byte-exact.
            #[test]
            fn session_changes_distinguish_the_changed_client_from_observers() {
                // Given
                let fixture = S::ServerFixture::new();
                let session = register_session(
                    fixture
                        .borrow()
                        .mux(),
                    43,
                    b"session-\xff",
                    3,
                );
                ControlClients::new(
                    fixture
                        .borrow()
                        .control(),
                )
                .build_events();
                let changed = client(&fixture, ClientFlags::CONTROL, Some(session));
                let observer = client(&fixture, ClientFlags::CONTROL, Some(session));
                let unattached = client(&fixture, ClientFlags::CONTROL, None);

                // When
                let mut data = NotificationData::new();
                data.set_client_key(
                    fixture
                        .borrow()
                        .clients()
                        .clients(),
                    b"client",
                    changed,
                );
                crate::server::event_dispatch::fire(fixture.borrow(), Notification::ClientSessionChanged(data));
                let mut data = NotificationData::new();
                data.set_session_key(
                    fixture
                        .borrow()
                        .mux(),
                    b"session",
                    session,
                );
                data.set(b"new_name", b"new-\xfe");
                crate::server::event_dispatch::fire(fixture.borrow(), Notification::SessionRenamed(data));
                let mut data = NotificationData::new();
                data.set_client_key(
                    fixture
                        .borrow()
                        .clients()
                        .clients(),
                    b"client",
                    changed,
                );
                crate::server::event_dispatch::fire(fixture.borrow(), Notification::ClientDetached(data));

                // Then
                let tail = [b"%session-renamed $43 new-\xfe".to_vec(), b"%client-detached client-\xff".to_vec()];
                assert_eq!(
                    replies(fixture.borrow(), changed),
                    [b"%session-changed $43 session-\xff".to_vec(), tail[0].clone(), tail[1].clone()]
                );
                assert_eq!(
                    replies(fixture.borrow(), observer),
                    [
                        b"%client-session-changed client-\xff $43 session-\xff".to_vec(),
                        tail[0].clone(),
                        tail[1].clone()
                    ]
                );
                assert_eq!(replies(fixture.borrow(), unattached), tail);
            }

            /// Given a linked window without a layout root, when its layout event arrives, then it remains silent.
            #[test]
            fn layout_notifications_require_a_layout_root() {
                // Given
                let fixture = S::ServerFixture::new();
                let session = register_session(
                    fixture
                        .borrow()
                        .mux(),
                    43,
                    b"session",
                    3,
                );
                let (window, _) = linked_pane(fixture.borrow(), session);
                ControlClients::new(
                    fixture
                        .borrow()
                        .control(),
                )
                .build_events();
                let key = client(&fixture, ClientFlags::CONTROL, Some(session));

                // When
                let mut data = NotificationData::new();
                data.set_window_key(
                    fixture
                        .borrow()
                        .mux(),
                    b"window",
                    window,
                );
                crate::server::event_dispatch::fire(fixture.borrow(), Notification::WindowLayoutChanged(data));

                // Then
                assert!(replies(fixture.borrow(), key).is_empty());
            }
        }
    }
}
