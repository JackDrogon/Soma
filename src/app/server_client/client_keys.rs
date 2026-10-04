use super::*;
use crate::mux::model::PaneKey;
use jiff::{SignedDuration, Timestamp};

/// The active table and the last repeatable binding; snapshots survive callbacks.
#[derive(Default)]
pub(super) struct ClientKeys {
    table: Option<KeyTableRef>,
    // Zero like C's xcalloc'd client, not KEYC_NONE.
    last_key: Key,
}

impl ClientKeys {
    pub(super) fn handle_dead_key(core: &CoreState, pane_key: PaneKey, key: Key) -> bool {
        if key.is_mouse() || key.is_paste() {
            return false;
        }
        let exited = core.with_registry(|registry| {
            registry
                .pane(pane_key)
                .is_some_and(|pane| {
                    pane.flags()
                        .contains(PaneFlags::EXITED)
                })
        });
        if !exited {
            return false;
        }
        let remain_on_exit = option_number(core, OptionOwner::Pane(pane_key), b"remain-on-exit");
        if remain_on_exit != 3 && remain_on_exit != 4 {
            return false;
        }
        core.with_registry_mut(|registry| {
            registry
                .pane_mut(pane_key)
                .expect("registered pane disappeared")
                .options_mut()
                .set_number(b"remain-on-exit", 0);
        });
        crate::app::server_actions::ServerActions::new(core).destroy_pane(pane_key, false);
        true
    }

    pub(super) fn table_ref(&self) -> Option<KeyTableRef> {
        self.table
            .clone()
    }

    pub(super) fn set_table(&mut self, table: KeyTableRef) {
        self.table = Some(table);
    }

    pub(super) fn clear_table(&mut self) {
        self.table = None;
    }

    pub(super) fn last_key(&self) -> Key {
        self.last_key
    }

    pub(super) fn record_binding(&mut self, key: Key) {
        self.last_key = key;
    }

    pub(super) fn activate_table(core: &CoreState, name: &[u8]) -> KeyTableRef {
        let key_table = KeyTableRef::lookup(core, name, true).expect("created key table should exist");
        key_table
            .table()
            .set_activity_time(Timestamp::now());
        key_table
    }

    pub(super) fn activity_diff(&self, activity_time: Timestamp) -> u64 {
        let key_table = self
            .table_ref()
            .expect("active client has a key table");
        let key_table_activity = key_table
            .table()
            .activity_time();
        let elapsed =
            SignedDuration::from_micros(activity_time.as_microsecond() - key_table_activity.as_microsecond());
        // C floors negative deltas to milliseconds, then wraps them into the unsigned timeout value.
        elapsed
            .as_micros()
            .div_euclid(1_000) as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod activity_interval {
        use super::*;

        /// Given table activity near a second boundary, when measured, then milliseconds floor and wrap like C.
        #[test]
        fn milliseconds_keep_cross_second_and_negative_deltas() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let table = KeyTableRef::lookup(&core, b"interval", true).unwrap();
            table
                .table()
                .set_activity_time(Timestamp::new(123, 999_500_000).unwrap());
            let mut keys = ClientKeys::default();
            keys.set_table(table);
            let cases = [(124, 499, 0), (124, 500, 1), (123, 999_499, u64::MAX)];
            for (seconds, microseconds, expected) in cases {
                // When / Then
                let time = Timestamp::new(seconds, microseconds * 1_000).unwrap();
                assert_eq!(keys.activity_diff(time), expected, "{seconds}.{microseconds:06}");
            }
        }
    }

    mod selection {
        use super::*;

        /// Given a registered unattached client, when a named table is reset, then root is selected
        /// and the previous non-UTF-8 table snapshot stays live.
        #[test]
        fn resetting_by_key_preserves_the_previous_snapshot() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let key = core.with_registry_mut(|registry| registry.insert_client(Box::new(Client::empty())));
            ClientView::new(&core, key).set_key_table(Some(b"custom-\xff"));
            let previous = core.with_registry(|registry| {
                registry
                    .client(key)
                    .unwrap()
                    .key_table_ref()
                    .unwrap()
            });

            // When
            ClientView::new(&core, key).set_key_table(None);

            // Then
            core.with_registry(|registry| {
                let client = registry
                    .client(key)
                    .unwrap();
                let current = client
                    .key_table_ref()
                    .unwrap();
                assert_eq!(
                    current
                        .table()
                        .name(),
                    b"root",
                    "reset did not select root"
                );
            });
            assert_eq!(ClientView::new(&core, key).default_key_table(), b"root", "default table changed");
            assert_eq!(
                previous
                    .table()
                    .name(),
                b"custom-\xff",
                "retained table changed"
            );
            let client = core.with_registry_mut(|registry| {
                assert!(registry.detach_client(key));
                assert_eq!(registry.unpin_client(key), Ok(0));
                registry
                    .remove_client(key)
                    .unwrap()
            });
            drop(client);
        }
    }
}
