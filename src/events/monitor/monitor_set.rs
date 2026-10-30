use super::MonitorTargetKind;
use super::monitor_item::MonitorItem;
use crate::deadline::DeadlineState;
use crate::events::event_monitor_state::EventMonitorState;
use crate::kernel::model_key::{ClientKey, HookMonitorKey, MonitorKey, SessionKey};
use crate::mux::session::Sessions;
use crate::runtime::DeadlineDispatchOrder;
use std::mem;

/// The closed set of consumers that receive monitor changes at each report point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MonitorRecipient {
    Control,
    HookMonitor(HookMonitorKey),
}

/// One client's or session's subscriptions, and the timer that checks them.
/// Mirrors `struct monitor_set` from tmux's `monitor.c`.
///
/// Outside this module a set is named by its [`MonitorKey`]; what it owns and
/// where it lives are this module's business. The role's `EventMonitorState` stores it inline,
/// and [`MonitorRef::remove`](super::MonitorRef::remove) releases the owner outside a registry borrow.
pub struct MonitorSet {
    client: Option<ClientKey>,
    session: Option<SessionKey>,
    recipient: MonitorRecipient,
    items: MonitorItems,
    deadline_order: DeadlineDispatchOrder,
    generation: u32,
}

/// The subscriptions one monitor set owns, in the bytewise name order of `monitor_item_cmp()`.
#[derive(Default)]
pub(super) struct MonitorItems {
    entries: Vec<MonitorItem>,
}

impl MonitorSet {
    /// Returns the client whose current session supplies the expansion target.
    pub(crate) fn client(&self) -> Option<ClientKey> {
        self.client
    }

    /// Returns the session retained until this monitor set is removed.
    pub(crate) fn session(&self) -> Option<SessionKey> {
        self.session
    }

    /// Returns the consumer selected when this monitor set was registered.
    pub(crate) fn recipient(&self) -> MonitorRecipient {
        self.recipient
    }

    /// Borrows the subscriptions in bytewise name order.
    pub(super) fn items(&self) -> &MonitorItems {
        &self.items
    }

    /// Mutably borrows the subscriptions for updates and removal.
    pub(super) fn items_mut(&mut self) -> &mut MonitorItems {
        &mut self.items
    }

    /// Returns the stable rank used when arming this monitor's deadline.
    pub(crate) fn deadline_order(&self) -> DeadlineDispatchOrder {
        self.deadline_order
    }

    /// Port of `monitor_create_session()`: pins the optional session before registering its subscriptions.
    /// A missing target follows the first public session at scan time; removal releases the retained session.
    pub(crate) fn for_session(
        sessions: Sessions<'_>,
        monitors: &EventMonitorState,
        deadlines: &DeadlineState,
        session: Option<SessionKey>,
        hook: HookMonitorKey,
    ) -> MonitorKey {
        if let Some(session) = session {
            sessions.pin(session, b"monitor_create_session");
        }
        Self::register(monitors, deadlines, None, session, MonitorRecipient::HookMonitor(hook))
    }

    /// Port of `monitor_create()`: transfers an empty set and its recipient into registry ownership.
    /// Assigns a stable deadline rank but does not arm a timer or retain a session itself.
    fn register(
        monitors: &EventMonitorState,
        deadlines: &DeadlineState,
        client: Option<ClientKey>,
        session: Option<SessionKey>,
        recipient: MonitorRecipient,
    ) -> MonitorKey {
        let deadline_order = deadlines.new_deadline_order();
        let owner = MonitorSet {
            client,
            session,
            recipient,
            items: MonitorItems::default(),
            deadline_order,
            generation: 0,
        };
        monitors
            .registry()
            .borrow_mut()
            .insert(owner)
    }

    /// Advances the all-target scan generation as in `monitor_check_all_panes()`/`monitor_check_all_windows()`.
    /// A set may scan more than u32 times; zero remains the unseen marker.
    pub(super) fn next_generation(&mut self) -> u32 {
        self.generation = self
            .generation
            .wrapping_add(1);
        if self.generation == 0 {
            self.generation = 1;
        }
        self.generation
    }
}

impl MonitorItems {
    /// Borrows the ordered subscription entries without changing their history.
    pub(crate) fn entries(&self) -> &Vec<MonitorItem> {
        &self.entries
    }

    fn slot(&self, name: &[u8]) -> std::result::Result<usize, usize> {
        self.entries
            .binary_search_by(|item| item.name()[..].cmp(name))
    }

    /// Borrows a named subscription, or `None` when absent; does not change ordering or history.
    pub(super) fn find(&mut self, name: &[u8]) -> Option<&mut MonitorItem> {
        let slot = self
            .slot(name)
            .ok()?;
        Some(&mut self.entries[slot])
    }

    /// Inserts in name order or drops and replaces the previous subscription and all its history.
    /// Corresponds to the replacement portion of `monitor_add()`.
    pub(super) fn replace(&mut self, item: MonitorItem) {
        match self.slot(item.name()) {
            Ok(slot) => self.entries[slot] = item,
            Err(slot) => {
                self.entries
                    .insert(slot, item);
            }
        }
    }

    /// Drops a named subscription and its history if present, preserving the order of the others.
    /// Corresponds to `monitor_free_item()` during `monitor_remove()`.
    pub(super) fn forget(&mut self, name: &[u8]) {
        if let Ok(slot) = self.slot(name) {
            self.entries
                .remove(slot);
        }
    }

    /// Whether this set has no subscriptions and therefore needs no scan timer.
    pub(super) fn is_empty(&self) -> bool {
        self.entries
            .is_empty()
    }

    /// Checks whether the timer needs a scan for this scope without snapshotting subscriptions.
    pub(super) fn has_type(&self, kind: MonitorTargetKind) -> bool {
        self.entries
            .iter()
            .any(|item| item.r#type() == kind)
    }

    /// Transfers every subscription in bytewise name order for destruction outside the set borrow.
    pub(super) fn take_all(&mut self) -> Vec<MonitorItem> {
        mem::take(&mut self.entries)
    }
}

/// Port of `monitor_create_client()`: registers subscriptions whose expansion target follows this client.
/// Reports go to control without retaining the client; only adding a subscription arms its timer.
pub fn monitor_create_client(
    monitors: &EventMonitorState,
    deadlines: &DeadlineState,
    client: ClientKey,
) -> MonitorKey {
    MonitorSet::register(monitors, deadlines, Some(client), None, MonitorRecipient::Control)
}

#[cfg(any(test, feature = "test-support"))]
pub(super) mod test_hooks {
    use super::{
        DeadlineState, EventMonitorState, HookMonitorKey, MonitorKey, MonitorSet, SessionKey, Sessions,
    };
    use crate::events::monitor::monitor_targets::test_hooks::keys;

    /// `MonitorSet::for_session`.
    pub fn for_session(
        sessions: Sessions<'_>,
        monitors: &EventMonitorState,
        deadlines: &DeadlineState,
        session: Option<SessionKey>,
        hook: HookMonitorKey,
    ) -> MonitorKey {
        MonitorSet::for_session(sessions, monitors, deadlines, session, hook)
    }

    /// The window history of the subscription `name`, as `(window id, link index)` in storage order; `None` without
    /// that subscription.
    pub fn window_history(set: &mut MonitorSet, name: &[u8]) -> Option<Vec<(u32, u32)>> {
        let item = set
            .items_mut()
            .find(name)?;
        Some(keys(item.windows_mut()))
    }
}

#[cfg(test)]
mod tests {
    use super::{DeadlineState, EventMonitorState, MonitorRecipient, MonitorSet, monitor_create_client};
    use crate::deadline::{DeadlineKind, DeadlineOwner};
    use crate::kernel::model_key::ClientKey;
    use crate::runtime::DeadlineDispatchOrder;

    #[test]
    fn target_sweep_forgets_values_across_the_nonzero_generation_boundary() {
        use crate::events::monitor::monitor_item::MonitorObservation;
        use crate::events::monitor::test_support::key;
        use crate::events::monitor::{MonitorNotifyFlags, MonitorRef, MonitorTargetKind};
        use crate::events::test_support::EventsFixture;
        use crate::kernel::model_key::HookMonitorKey;
        use crate::mux::session::Sessions;
        use bstr::BString;

        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = EventsFixture::new();
        let monitor_key = MonitorSet::for_session(
            Sessions::new(
                fixture
                    .borrow()
                    .mux(),
            ),
            fixture
                .borrow()
                .monitors()
                .monitors(),
            fixture
                .borrow()
                .mux()
                .deadlines(),
            None,
            HookMonitorKey::from_parts(1, 1).unwrap(),
        );
        let monitor = MonitorRef::new(
            fixture
                .borrow()
                .monitors(),
            monitor_key,
        );
        monitor.subscribe(
            b"targets",
            MonitorTargetKind::MONITOR_ALL_PANES,
            -1,
            b"#{session_name}",
            MonitorNotifyFlags::INITIAL,
        );
        let records = fixture
            .borrow()
            .monitors()
            .monitors()
            .registry();
        let mut registry = records.borrow_mut();
        let set = registry
            .get_mut(monitor_key)
            .expect("the monitor exists");
        set.generation = u32::MAX;
        let generation = set.next_generation();
        assert_eq!(generation, 1, "zero is reserved for an unseen target");

        let item = set
            .items_mut()
            .find(b"targets")
            .unwrap();
        item.panes_mut()
            .observe(key(1, 0))
            .generation = generation;
        let (value, last) = item
            .check_value(
                b"targets",
                MonitorObservation::Pane(key(1, 0), Some(generation)),
                BString::from(b"remembered".as_slice()),
                fixture
                    .borrow()
                    .turn_clock()
                    .now(),
            )
            .expect("initial target reports");
        assert_eq!(value.as_slice(), b"remembered");
        assert_eq!(last, None);
        let targets = item.panes_mut();
        targets
            .observe(key(2, 0))
            .generation = u32::MAX;
        targets.sweep(generation);
        assert_eq!(
            targets
                .entries()
                .len(),
            1
        );
        assert_eq!(
            targets.entries()[0]
                .last
                .as_ref()
                .map(|last| last.as_slice()),
            Some(b"remembered".as_slice())
        );
        let next = set.next_generation();
        let targets = set
            .items_mut()
            .find(b"targets")
            .unwrap()
            .panes_mut();
        targets.sweep(next);
        assert!(
            targets
                .entries()
                .is_empty()
        );
        let observed_again = targets.observe(key(1, 0));
        assert!(
            observed_again
                .last
                .is_none(),
            "a target reappearing after sweep must not inherit the dropped value"
        );
        drop(registry);
        monitor.remove();
    }

    #[test]
    fn client_creation_uses_independent_states_and_keeps_stable_unarmed_ranks() {
        let monitors = EventMonitorState::new();
        let deadlines = DeadlineState::new();
        let client = ClientKey::from_parts(1, 1).unwrap();
        assert_eq!(deadlines.new_deadline_order(), DeadlineDispatchOrder::new(1).unwrap());

        let first = monitor_create_client(&monitors, &deadlines, client);
        let second = monitor_create_client(&monitors, &deadlines, client);
        assert_eq!(deadlines.new_deadline_order(), DeadlineDispatchOrder::new(4).unwrap());

        let mut registry = monitors
            .registry()
            .borrow_mut();
        for (key, rank) in [(first, 2), (second, 3)] {
            let set: &mut MonitorSet = registry
                .get_mut(key)
                .unwrap();
            assert_eq!(set.client, Some(client));
            assert_eq!(set.session, None);
            assert_eq!(set.recipient, MonitorRecipient::Control);
            assert!(
                set.items
                    .is_empty()
            );
            assert_eq!(set.generation, 0);
            assert_eq!(set.deadline_order, DeadlineDispatchOrder::new(rank).unwrap());
            assert!(
                !deadlines
                    .records()
                    .borrow()
                    .is_armed(DeadlineOwner::Monitor(key), DeadlineKind::MonitorSubscriptions,)
            );
        }
    }

    mod monitor_items {
        mod monitor_registry {
            //! What the monitor registries own, and the order they hand it back in.
            //!
            //! Upstream got these rules from three btrees: one keyed on `strcmp` of a
            //! subscription name, two keyed on a numeric `(id, idx)` pair. Nothing else in
            //! the monitor module re-establishes them, so walks, sweep and teardown
            //! all read them out of the registries directly.
            //!
            //! The registries are plain native values, so a case needs no server, no
            //! options tree and no global fixture to share.

            use super::super::super::{MonitorItem, MonitorItems, MonitorTargetKind};
            use crate::events::monitor::MonitorNotifyFlags;
            use crate::events::monitor::test_support::walked_names;
            use crate::text::c_string_bytes;

            /// A subscription with just enough filled in to be ordered, found and replaced.
            fn item(name: &str) -> MonitorItem {
                MonitorItem::new(
                    c_string_bytes(name.as_bytes()).into(),
                    b"#{pane_dead}"
                        .as_slice()
                        .into(),
                    MonitorTargetKind::MONITOR_SESSION,
                    0,
                    MonitorNotifyFlags::empty(),
                )
            }

            #[test]
            fn subscriptions_are_walked_in_bytewise_name_order() {
                let mut items = MonitorItems::default();
                for name in ["@b", "@A", "@a", "@ab"] {
                    items.replace(item(name));
                }

                assert_eq!(
                    walked_names(&mut items),
                    [b"@A".to_vec(), b"@a".to_vec(), b"@ab".to_vec(), b"@b".to_vec(),],
                    "the walk order is `strcmp`'s, not a case-folded or insertion order",
                );
            }

            #[test]
            fn a_repeated_name_replaces_the_subscription_it_had() {
                let mut items = MonitorItems::default();
                items.replace(item("@one"));
                let me = items
                    .find(b"@one")
                    .expect("the subscription was just added");
                for value in 0..8 {
                    let _ = me.check_value(
                        b"@one",
                        crate::events::monitor::monitor_item::MonitorObservation::Session,
                        value
                            .to_string()
                            .into(),
                        0,
                    );
                }
                assert_eq!(me.fire_count(), 7);

                items.replace(item("@one"));

                assert_eq!(
                    walked_names(&mut items),
                    [b"@one".to_vec()],
                    "a replaced name must not leave a second subscription behind",
                );
                let me = items
                    .find(b"@one")
                    .expect("the replacement is registered");
                assert_eq!(me.fire_count(), 0, "the replacement starts its own firing history",);
            }

            #[test]
            fn forgetting_a_name_leaves_the_others() {
                let mut items = MonitorItems::default();
                for name in ["@one", "@two"] {
                    items.replace(item(name));
                }

                items.forget(b"@one");
                assert!(
                    items
                        .find(b"@one")
                        .is_none()
                );
                assert_eq!(walked_names(&mut items), [b"@two".to_vec()]);

                items.forget(b"@two");
                assert!(items.is_empty(), "an empty registry is what disarms the set's timer",);
            }

            #[test]
            fn teardown_hands_over_every_subscription_at_once() {
                let mut items = MonitorItems::default();
                for name in ["@one", "@two"] {
                    items.replace(item(name));
                }

                let taken = items.take_all();

                assert_eq!(taken.len(), 2);
                assert!(items.is_empty());
                // The subscriptions are released here, before the set that held them.
                drop(taken);
            }
        }
    }
}
