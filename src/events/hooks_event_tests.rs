//! What it means for a name to be a hook event, now that the registry is the
//! only place that knows.
//!
//! tmux answered `hooks_is_event` from a list of its own and registered a sink
//! beside it. There is one record now, so these check that the answers did not
//! change: registering the same hook again is a no-op down to the allocation,
//! an ordinary subscriber to the same name is not an answer about the name, and
//! a hook registered while its own event is firing waits for the next fire the
//! way any other late sink does.

use super::tests::registry_turn;
use super::*;

use crate::events::hooks::{hooks_add_event, hooks_build_events, hooks_is_event};
use crate::events::payload::event_payload_create;

struct IsolatedRegistry {
    previous: Option<EventRegistry>,
    _turn: std::sync::MutexGuard<'static, ()>,
}

impl IsolatedRegistry {
    fn new() -> Self {
        let turn = registry_turn();
        let previous = unsafe {
            assert_eq!(events_registry().dispatch_depth, 0);
            std::mem::replace(
                events_registry(),
                EventRegistry {
                    sinks: Vec::new(),
                    generation: 0,
                    dispatch_depth: 0,
                },
            )
        };
        Self {
            previous: Some(previous),
            _turn: turn,
        }
    }
}

impl Drop for IsolatedRegistry {
    fn drop(&mut self) {
        // Restore other tests' registrations before dropping only this test's
        // sinks. The lock stays held through both operations, including unwind.
        let previous = self
            .previous
            .take()
            .expect("registry fixture owns its predecessor");
        let owned = unsafe { std::mem::replace(events_registry(), previous) };
        drop(owned);
    }
}

/// A hook name from the options table, so `hooks_build_events` is checked
/// against a name it really registers.
const TABLE_HOOK: &CStr = c"alert-bell";

/// Membership, count and generation in the isolated registry.
unsafe fn hook_state(name: &CStr) -> (bool, usize, u_int) {
    (
        events_is_hook_event(name.as_ptr()),
        events_sink_count(name),
        events_generation(),
    )
}

/// A hook event already known is left exactly as it stands: tmux walked its
/// list and returned, and nothing downstream may see a second sink, a moved
/// generation or a different order.
#[test]
fn registering_a_hook_event_again_changes_nothing() {
    const NAME: &CStr = c"hooks-event-test-twice";

    let _registry = IsolatedRegistry::new();
    unsafe {
        hooks_add_event(NAME.as_ptr());
        let after_first = hook_state(NAME);
        assert_eq!(after_first.0, true, "a registered hook is not an event");
        assert_eq!(after_first.1, 1, "one registration left more than one sink");

        hooks_add_event(NAME.as_ptr());
        assert_eq!(
            hook_state(NAME),
            after_first,
            "registering a known hook event allocated or renumbered something",
        );
        assert_eq!(hooks_is_event(NAME.as_ptr()), 1);
    }
}

/// A name nobody registered is not a hook event, and neither is one that only
/// shares a prefix with one: the bytes up to the NUL have to match.
#[test]
fn a_name_is_a_hook_event_only_by_its_exact_bytes() {
    const NAME: &CStr = c"hooks-event-test-bytes";
    const PREFIX: &CStr = c"hooks-event-test-byte";
    const LONGER: &CStr = c"hooks-event-test-bytes-more";

    let _registry = IsolatedRegistry::new();
    unsafe {
        assert_eq!(hooks_is_event(NAME.as_ptr()), 0);

        hooks_add_event(NAME.as_ptr());

        assert_eq!(hooks_is_event(NAME.as_ptr()), 1);
        assert_eq!(hooks_is_event(PREFIX.as_ptr()), 0);
        assert_eq!(hooks_is_event(LONGER.as_ptr()), 0);
    }
}

unsafe fn borrowed_cb(_name: *const c_char, _ep: *mut event_payload, data: *mut c_void) {
    *data.cast::<u32>() += 1;
}

/// Somebody subscribing to a name says nothing about the name. The subscriber
/// must not make it a hook event, must not stop it becoming one, and must keep
/// the data it lent the registry when it goes away.
#[test]
fn an_ordinary_sink_neither_makes_nor_blocks_a_hook_event() {
    const NAME: &CStr = c"hooks-event-test-ordinary";

    let _registry = IsolatedRegistry::new();
    unsafe {
        let mut calls: u32 = 0;
        let ordinary = events_add_sink(
            NAME.as_ptr(),
            Some(borrowed_cb),
            (&raw mut calls).cast::<c_void>(),
        );
        assert_eq!(
            hooks_is_event(NAME.as_ptr()),
            0,
            "a subscriber to a name was read as the name being a hook",
        );

        // Fired before the name is a hook event, because the hook sink is the
        // real one and would go looking for the options of a running server.
        events_fire(NAME.as_ptr(), event_payload_create());

        hooks_add_event(NAME.as_ptr());
        assert_eq!(hooks_is_event(NAME.as_ptr()), 1);
        assert_eq!(
            events_sink_count(NAME),
            2,
            "the subscriber and the hook event did not both stay registered",
        );

        events_remove_sink(ordinary);
        assert_eq!(
            hooks_is_event(NAME.as_ptr()),
            1,
            "removing a subscriber unmade the hook event",
        );
        // The registry only borrowed this, so it is still the test's to read.
        assert_eq!(calls, 1, "the subscriber's own data did not survive");
    }
}

/// Every hook sink is appended like any other, so one registered while its own
/// event is firing is answerable for at once but is not part of the fire that
/// registered it. The next fire calls it.
#[test]
fn a_hook_registered_during_its_own_fire_waits_for_the_next_one() {
    const NAME: &CStr = c"hooks-event-test-during-fire";

    struct Late {
        registered: bool,
        known_when_registered: bool,
    }

    /// A hook sink is the registry's own, so it is registered with no data of
    /// its own and has nowhere but here to report from.
    static HOOK_CALLS: ::core::sync::atomic::AtomicU32 = ::core::sync::atomic::AtomicU32::new(0);

    unsafe fn hook_cb(_name: *const c_char, _ep: *mut event_payload, _data: *mut c_void) {
        HOOK_CALLS.fetch_add(1, ::core::sync::atomic::Ordering::Relaxed);
    }

    fn hook_calls() -> u32 {
        HOOK_CALLS.load(::core::sync::atomic::Ordering::Relaxed)
    }

    unsafe fn driver_cb(name: *const c_char, _ep: *mut event_payload, data: *mut c_void) {
        let state = &mut *data.cast::<Late>();
        if state.registered {
            return;
        }
        state.registered = true;
        events_add_hook_event(name, Some(hook_cb));
        state.known_when_registered = events_is_hook_event(name);
    }

    let _registry = IsolatedRegistry::new();
    HOOK_CALLS.store(0, ::core::sync::atomic::Ordering::Relaxed);
    unsafe {
        let mut state = Late {
            registered: false,
            known_when_registered: false,
        };
        let data = (&raw mut state).cast::<c_void>();
        let driver = events_add_sink(NAME.as_ptr(), Some(driver_cb), data);

        events_fire(NAME.as_ptr(), event_payload_create());
        assert!(
            state.known_when_registered,
            "a hook event was not answerable for until the fire ended",
        );
        assert_eq!(
            hook_calls(),
            0,
            "a hook registered mid-fire was called by that fire",
        );

        events_fire(NAME.as_ptr(), event_payload_create());
        assert_eq!(
            hook_calls(),
            1,
            "a hook registered mid-fire missed the next fire",
        );

        events_remove_sink(driver);
    }
}

/// A repeated startup registration must not add sinks a second time.
#[test]
fn building_the_table_hooks_again_adds_nothing() {
    let _registry = IsolatedRegistry::new();
    unsafe {
        hooks_build_events();
        let after_first = hook_state(TABLE_HOOK);
        assert_eq!(after_first.0, true, "a table hook is not a hook event");
        assert_eq!(after_first.1, 1, "a table hook was registered twice");

        hooks_build_events();
        assert_eq!(
            hook_state(TABLE_HOOK),
            after_first,
            "rebuilding the table hooks registered them again",
        );
    }
}

#[test]
fn a_removed_box_outlives_its_registry_until_the_actual_owner_drops() {
    static HELD: DropWitness = DropWitness::new();
    static OWNED: DropWitness = DropWitness::new();
    let registry = IsolatedRegistry::new();
    HELD.reset();
    OWNED.reset();
    let held = unsafe {
        hooks_add_event(c"held-hook".as_ptr());
        hooks_add_event(c"owned-hook".as_ptr());
        let sinks = &mut events_registry().sinks;
        sinks[0].drop_witness = Some(&HELD);
        sinks[1].drop_witness = Some(&OWNED);
        sinks.remove(0)
    };
    assert!(!HELD.dropped());
    drop(registry);
    assert!(OWNED.dropped(), "registry teardown must drop its own sink");
    assert!(!HELD.dropped(), "removing a Box is not dropping its owner");
    assert_eq!(held.name.as_c_str(), c"held-hook");
    drop(held);
    assert!(
        HELD.dropped(),
        "the retained owner must eventually release the sink"
    );
}
