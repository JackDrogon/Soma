//! What the monitor registries own, and the order they hand it back in.
//!
//! Upstream got these rules from three RB trees: one keyed on `strcmp` of a
//! subscription name, two keyed on a numeric `(id, idx)` pair. Nothing else in
//! `monitor.rs` re-establishes them, so the walks, the sweep and the teardown
//! all read them out of the registries directly.
//!
//! The registries are plain native values, so a case needs no server, no
//! options tree and no global fixture to share.

use std::ffi::CStr;

use crate::app::core::CoreState;

use super::*;

/// A subscription with just enough filled in to be ordered, found and replaced.
fn item(name: &CStr) -> Box<MonitorItem> {
    Box::new(MonitorItem {
        name: name.to_owned(),
        format: c"#{pane_dead}".to_owned(),
        r#type: monitor_type::MONITOR_SESSION,
        id: 0,
        flags: 0,
        last: None,
        panes: MonitorTargets::new(),
        windows: MonitorTargets::new(),
        fire_count: 0,
        fire_time: 0,
    })
}

/// The names the positional walk visits, which is what every check in
/// `monitor.rs` sees.
fn walked_names(items: &mut MonitorItems) -> Vec<Vec<u8>> {
    let mut names = Vec::new();
    let mut index = 0;
    while let Some(me) = items.nth(index) {
        names.push(unsafe { (*me).name.as_bytes().to_vec() });
        index += 1;
    }
    names
}

fn key(id: u_int, idx: u_int) -> MonitorTargetKey {
    MonitorTargetKey { id, idx }
}

#[derive(Debug, PartialEq, Eq)]
struct Report {
    name: Vec<u8>,
    value: Vec<u8>,
    last: Option<Vec<u8>>,
}

unsafe fn record_report(change: *mut monitor_change, data: *mut core::ffi::c_void) {
    let reports = &mut *data.cast::<Vec<Report>>();
    reports.push(Report {
        name: CStr::from_ptr((*change).name).to_bytes().to_vec(),
        value: CStr::from_ptr((*change).value).to_bytes().to_vec(),
        last: (!(*change).last.is_null())
            .then(|| CStr::from_ptr((*change).last).to_bytes().to_vec()),
    });
}

/// One registered monitor set and the role that owns it.
///
/// The runtime is declared last so it outlives the deadlines the set arms, and
/// every operation that can arm one runs inside it.
struct MonitorFixture {
    core: Box<CoreState>,
    reports: Box<Vec<Report>>,
    key: MonitorKey,
    destroyed: bool,
    runtime: tokio::runtime::Runtime,
}

impl MonitorFixture {
    fn new() -> Self {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .expect("monitor fixture runtime");
        let core = Box::new(CoreState::new());
        let mut reports = Box::new(Vec::new());
        let key = unsafe {
            monitor_create_session(
                core::ptr::null_mut(),
                core.handle(),
                Some(record_report),
                (&raw mut *reports).cast(),
            )
        };
        Self {
            core,
            reports,
            key,
            destroyed: false,
            runtime,
        }
    }

    fn handle(&self) -> crate::app::core::CoreHandle {
        self.core.handle()
    }

    /// The set the fixture's key names, which the cases reach into to read the
    /// state `monitor.rs` keeps privately.
    fn set(&self) -> *mut monitor_set {
        unsafe { monitor_resolve(self.handle(), self.key) }
            .expect("the fixture's monitor is still registered")
    }

    fn add(&mut self, name: &CStr, flags: core::ffi::c_int) -> *mut MonitorItem {
        let _entered = self.runtime.enter();
        unsafe {
            monitor_add(
                self.handle(),
                self.key,
                name.as_ptr(),
                monitor_type::MONITOR_SESSION,
                -1,
                c"#{session_name}".as_ptr(),
                flags,
            );
            (*self.set())
                .items
                .find(name)
                .expect("monitor_add registered the subscription")
        }
    }

    /// Releases the set early, the way a client's teardown does, so a case can
    /// go on to use the key it left behind.
    fn destroy(&mut self) {
        unsafe { monitor_destroy(self.handle(), self.key) };
        self.destroyed = true;
    }

    unsafe fn check(&mut self, item: *mut MonitorItem, value: &CStr) {
        monitor_check_value(
            self.set(),
            item,
            core::ptr::null_mut(),
            core::ptr::null_mut(),
            core::ptr::null_mut(),
            xstrdup(value.as_ptr()),
            &raw mut (*item).last,
        );
    }
}

impl Drop for MonitorFixture {
    fn drop(&mut self) {
        if !self.destroyed {
            unsafe { monitor_destroy(self.handle(), self.key) };
        }
    }
}

#[test]
fn subscriptions_are_walked_in_bytewise_name_order() {
    let mut items = MonitorItems::new();
    for name in [c"@b", c"@A", c"@a", c"@ab"] {
        unsafe { items.replace(item(name)) };
    }

    assert_eq!(
        walked_names(&mut items),
        [
            b"@A".to_vec(),
            b"@a".to_vec(),
            b"@ab".to_vec(),
            b"@b".to_vec(),
        ],
        "the walk order is `strcmp`'s, not a case-folded or insertion order",
    );
}

#[test]
fn a_repeated_name_replaces_the_subscription_it_had() {
    let mut items = MonitorItems::new();
    unsafe { items.replace(item(c"@one")) };
    let me = items
        .find(c"@one")
        .expect("the subscription was just added");
    unsafe { (*me).fire_count = 7 };

    unsafe { items.replace(item(c"@one")) };

    assert_eq!(
        walked_names(&mut items),
        [b"@one".to_vec()],
        "a replaced name must not leave a second subscription behind",
    );
    let me = items.find(c"@one").expect("the replacement is registered");
    assert_eq!(
        unsafe { (*me).fire_count },
        0,
        "the replacement starts its own firing history",
    );
}

#[test]
fn forgetting_a_name_leaves_the_others() {
    let mut items = MonitorItems::new();
    for name in [c"@one", c"@two"] {
        unsafe { items.replace(item(name)) };
    }

    items.forget(c"@one");
    assert!(items.find(c"@one").is_none());
    assert_eq!(walked_names(&mut items), [b"@two".to_vec()]);

    items.forget(c"@two");
    assert!(
        items.is_empty(),
        "an empty registry is what disarms the set's timer",
    );
}

#[test]
fn teardown_hands_over_every_subscription_at_once() {
    let mut items = MonitorItems::new();
    for name in [c"@one", c"@two"] {
        unsafe { items.replace(item(name)) };
    }

    let taken = items.take_all();

    assert_eq!(taken.len(), 2);
    assert!(items.is_empty());
    // The subscriptions are released here, before the set that held them.
    drop(taken);
}

#[test]
fn targets_are_kept_in_numeric_id_then_index_order() {
    let mut targets = MonitorTargets::new();
    for observed in [key(2, 1), key(1, 3), key(1, 2)] {
        let _ = unsafe { targets.observe(observed) };
    }

    assert_eq!(
        targets
            .entries
            .iter()
            .map(|target| (target.key.id, target.key.idx))
            .collect::<Vec<_>>(),
        [(1, 2), (1, 3), (2, 1)],
    );
}

#[test]
fn observing_a_known_target_keeps_what_it_remembered() {
    let mut targets = MonitorTargets::new();
    let first = unsafe { targets.observe(key(1, 0)) };
    unsafe { (*first).last = Some(c"on".to_owned()) };

    let again = unsafe { targets.observe(key(1, 0)) };

    assert_eq!(
        again, first,
        "a target keeps the address its value lives at"
    );
    assert_eq!(unsafe { (*again).last.as_deref() }, Some(c"on"));
    assert_eq!(targets.entries.len(), 1);
}

#[test]
fn a_sweep_drops_the_targets_the_scan_did_not_reach() {
    let mut targets = MonitorTargets::new();
    unsafe {
        for observed in [key(1, 0), key(2, 0), key(3, 0)] {
            let _ = targets.observe(observed);
        }
        (*targets.observe(key(1, 0))).generation = 4;
        (*targets.observe(key(3, 0))).generation = 4;
    }

    targets.sweep(4);

    assert_eq!(
        targets
            .entries
            .iter()
            .map(|target| target.key.id)
            .collect::<Vec<_>>(),
        [1, 3],
        "only the targets the current scan refreshed survive it",
    );
}

#[test]
fn value_checks_suppress_the_unrequested_initial_and_unchanged_values() {
    let mut fixture = MonitorFixture::new();
    let item = fixture.add(c"quiet", 0);

    unsafe {
        fixture.check(item, c"before");
        fixture.check(item, c"before");
        fixture.check(item, c"after");
    }

    assert_eq!(
        fixture.reports.as_slice(),
        [Report {
            name: b"quiet".to_vec(),
            value: b"after".to_vec(),
            last: Some(b"before".to_vec()),
        }],
        "the callback must read both current and previous bytes before either is released",
    );
    assert_eq!(
        unsafe { monitor_get_fire_count(fixture.handle(), fixture.key, c"quiet".as_ptr()) },
        1,
    );
}

#[test]
fn initial_and_true_flags_filter_reports_but_keep_the_latest_value() {
    let mut fixture = MonitorFixture::new();
    let item = fixture.add(c"truth", MONITOR_NOTIFY_INITIAL | MONITOR_NOTIFY_TRUE);

    unsafe {
        fixture.check(item, c"0");
        fixture.check(item, c"1");
        fixture.check(item, c"1");
        fixture.check(item, c"0");
        fixture.check(item, c"1");
    }

    assert_eq!(
        fixture.reports.as_slice(),
        [
            Report {
                name: b"truth".to_vec(),
                value: b"1".to_vec(),
                last: Some(b"0".to_vec()),
            },
            Report {
                name: b"truth".to_vec(),
                value: b"1".to_vec(),
                last: Some(b"0".to_vec()),
            },
        ],
        "false values are remembered even when MONITOR_NOTIFY_TRUE suppresses their reports",
    );

    let initial = fixture.add(c"initial", MONITOR_NOTIFY_INITIAL);
    unsafe { fixture.check(initial, c"first") };
    assert_eq!(
        fixture.reports.last(),
        Some(&Report {
            name: b"initial".to_vec(),
            value: b"first".to_vec(),
            last: None,
        }),
        "MONITOR_NOTIFY_INITIAL reports the first observed value with no previous bytes",
    );
}

#[test]
fn monitor_add_replacement_and_remove_reset_then_drop_subscription_state() {
    let mut fixture = MonitorFixture::new();
    let original = fixture.add(c"replace", MONITOR_NOTIFY_INITIAL);
    unsafe {
        fixture.check(original, c"old");
        let target = (*original).panes.observe(key(9, 2));
        (*target).last = Some(c"target-old".to_owned());
    }

    let replacement = fixture.add(c"replace", 0);

    assert_eq!(unsafe { (*replacement).fire_count }, 0);
    assert!(unsafe { (*replacement).last.is_none() });
    assert!(unsafe { (*replacement).panes.entries.is_empty() });
    assert_eq!(
        walked_names(unsafe { &mut *(&raw mut (*fixture.set()).items) }),
        [b"replace".to_vec()],
        "replacement keeps one registry entry and none of the dropped item's state",
    );

    unsafe { monitor_remove(fixture.handle(), fixture.key, c"replace".as_ptr()) };
    assert!(unsafe { (*fixture.set()).items.is_empty() });
    assert_eq!(
        unsafe { monitor_get_fire_count(fixture.handle(), fixture.key, c"replace".as_ptr()) },
        0,
        "a removed subscription is no longer queryable",
    );
}

#[test]
fn target_sweep_forgets_values_across_the_nonzero_generation_boundary() {
    let mut fixture = MonitorFixture::new();
    let item = fixture.add(c"targets", MONITOR_NOTIFY_INITIAL);
    unsafe {
        (*item).r#type = monitor_type::MONITOR_ALL_PANES;
        (*fixture.set()).generation = u_int::MAX;
        let generation = monitor_next_generation(fixture.set());
        assert_eq!(generation, 1, "zero is reserved for an unseen target");

        let current = (*item).panes.observe(key(1, 0));
        (*current).generation = generation;
        monitor_check_value(
            fixture.set(),
            item,
            core::ptr::null_mut(),
            core::ptr::null_mut(),
            core::ptr::null_mut(),
            xstrdup(c"remembered".as_ptr()),
            &raw mut (*current).last,
        );
        let stale = (*item).panes.observe(key(2, 0));
        (*stale).generation = u_int::MAX;

        (*item).panes.sweep(generation);
        assert_eq!((*item).panes.entries.len(), 1);
        assert_eq!(
            (&(*item).panes.entries)[0].last.as_deref(),
            Some(c"remembered"),
        );

        let next = monitor_next_generation(fixture.set());
        (*item).panes.sweep(next);
        assert!((*item).panes.entries.is_empty());
        let observed_again = (*item).panes.observe(key(1, 0));
        assert!(
            (*observed_again).last.is_none(),
            "a target reappearing after sweep must not inherit the dropped value",
        );
    }
}

/// The deadline a set arms while it has subscriptions.
fn subscriptions_armed(fixture: &MonitorFixture) -> bool {
    unsafe {
        fixture.handle().is_armed(
            DeadlineOwner::Monitor(fixture.key),
            DeadlineKind::MonitorSubscriptions,
        )
    }
}

#[test]
fn a_subscribed_set_arms_its_timer_and_an_emptied_one_gives_it_back() {
    let mut fixture = MonitorFixture::new();
    assert!(!subscriptions_armed(&fixture), "an empty set arms nothing");

    fixture.add(c"armed", 0);
    assert!(subscriptions_armed(&fixture));

    unsafe { monitor_remove(fixture.handle(), fixture.key, c"armed".as_ptr()) };
    assert!(
        !subscriptions_armed(&fixture),
        "the last subscription leaving is what disarms the timer",
    );
}

#[test]
fn destroying_a_set_releases_its_registry_entry_and_its_deadline() {
    let mut fixture = MonitorFixture::new();
    fixture.add(c"doomed", 0);
    assert!(subscriptions_armed(&fixture));

    fixture.destroy();

    assert!(
        unsafe { monitor_resolve(fixture.handle(), fixture.key) }.is_none(),
        "the registry entry goes with the set",
    );
    assert!(
        !subscriptions_armed(&fixture),
        "a destroyed set must leave no deadline behind to fire at it",
    );
}

#[test]
fn a_key_outliving_its_set_is_inert_rather_than_fatal() {
    let mut fixture = MonitorFixture::new();
    fixture.add(c"stale", MONITOR_NOTIFY_INITIAL);
    fixture.destroy();

    // Owners tear their monitor down while their own teardown is still
    // running, so the key they hold outlives the set it named.
    unsafe {
        monitor_add(
            fixture.handle(),
            fixture.key,
            c"stale".as_ptr(),
            monitor_type::MONITOR_SESSION,
            -1,
            c"#{session_name}".as_ptr(),
            0,
        );
        monitor_remove(fixture.handle(), fixture.key, c"stale".as_ptr());
        monitor_destroy(fixture.handle(), fixture.key);

        assert_eq!(
            monitor_get_fire_count(fixture.handle(), fixture.key, c"stale".as_ptr()),
            0,
        );
        assert_eq!(
            monitor_get_fire_time(fixture.handle(), fixture.key, c"stale".as_ptr()),
            0,
        );
    }
    assert!(
        unsafe { monitor_resolve(fixture.handle(), fixture.key) }.is_none(),
        "nothing re-registered the set behind the stale key",
    );
}

mod monitor_allocation_tests {
    include!("monitor_allocation_tests.rs");
}
