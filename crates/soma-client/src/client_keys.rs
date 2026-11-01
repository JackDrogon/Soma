use jiff::{SignedDuration, Timestamp};
use soma_config::key_bindings::key_bindings::KeyBindings;
use soma_config::key_bindings::key_table_ref::KeyTableRef;
use soma_kernel::key::key::Key;

/// The active table and the last repeatable binding; snapshots survive callbacks.
#[derive(Default)]
pub struct ClientKeys {
    table: Option<KeyTableRef>,
    // Zero like C's xcalloc'd client, not KEYC_NONE.
    last_key: Key,
}

impl ClientKeys {
    /// Borrows the selected lease without creating another owner.
    pub(super) fn table_ref(&self) -> Option<&KeyTableRef> {
        self.table
            .as_ref()
    }

    /// Installs the new owner and transfers the old lease to the caller for release.
    pub(super) fn set_table(&mut self, table: KeyTableRef) -> Option<KeyTableRef> {
        self.table
            .replace(table)
    }

    /// Transfers this client's table owner without invalidating callback snapshots.
    pub(super) fn clear_table(&mut self) -> Option<KeyTableRef> {
        self.table
            .take()
    }

    /// The last recorded binding key; a fresh client uses C's zero value, not `Key::NONE`.
    pub(super) fn last_key(&self) -> Key {
        self.last_key
    }

    /// Records the dispatched binding key for repeat handling, independently of table selection.
    pub(super) fn record_binding(&mut self, key: Key) {
        self.last_key = key;
    }

    /// Looks up or creates a named table and refreshes its activity timestamp
    /// before returning a counted reference. Ports `server_client_set_key_table()`
    /// selection without changing the client's current reference itself.
    pub fn activate_table(bindings: &KeyBindings, name: &[u8]) -> KeyTableRef {
        let key_table = KeyTableRef::lookup(bindings, name, true).expect("created key table should exist");
        key_table
            .table()
            .set_activity_time(Timestamp::now());
        key_table
    }

    /// Port of `server_client_key_table_activity_diff()`: milliseconds since
    /// the active table's timestamp at the supplied client activity sample.
    /// Requires a selected table; negative deltas floor and wrap like the C timeout.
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
    use crate::client::Client;
    use crate::client_view::ClientView;
    use crate::test_fixtures::ClientFixture;

    mod activity_interval {
        use super::*;

        /// Given table activity near a second boundary, when measured, then milliseconds floor and wrap like C.
        #[test]
        fn milliseconds_keep_cross_second_and_negative_deltas() {
            // Given
            let fixture = ClientFixture::new();
            let table = KeyTableRef::lookup(
                fixture
                    .borrow()
                    .bindings(),
                b"interval",
                true,
            )
            .unwrap();
            table
                .table()
                .set_activity_time(Timestamp::new(123, 999_500_000).unwrap());
            let mut keys = ClientKeys::default();
            assert!(
                keys.set_table(table)
                    .is_none()
            );
            let cases = [(124, 499, 0), (124, 500, 1), (123, 999_499, u64::MAX)];
            for (seconds, microseconds, expected) in cases {
                // When / Then
                let time = Timestamp::new(seconds, microseconds * 1_000).unwrap();
                assert_eq!(keys.activity_diff(time), expected, "{seconds}.{microseconds:06}");
            }
            keys.clear_table()
                .unwrap()
                .release();
        }
    }

    mod selection {
        use super::*;

        /// Given a registered unattached client, when a named table is reset, then root is selected
        /// and the previous non-UTF-8 table snapshot stays live.
        #[test]
        fn resetting_by_key_preserves_the_previous_snapshot() {
            // Given
            let fixture = ClientFixture::new();
            let clients = fixture.borrow();
            let key = clients.with_clients_mut(|clients| clients.insert_client(Client::empty()));
            ClientView::new(clients, key).set_key_table(Some(b"custom-\xff"));
            let previous = clients.with_clients(|clients| {
                clients
                    .client(key)
                    .unwrap()
                    .key_table_ref()
                    .unwrap()
            });

            // When
            ClientView::new(clients, key).set_key_table(None);

            // Then
            clients.with_clients(|clients| {
                let client = clients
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
                current.release();
            });
            assert_eq!(ClientView::new(clients, key).default_key_table(), b"root", "default table changed");
            assert_eq!(
                previous
                    .table()
                    .name(),
                b"custom-\xff",
                "retained table changed"
            );
            let client = clients.with_clients_mut(|clients| {
                assert!(clients.detach_client(key));
                assert_eq!(clients.unpin_client(key), Ok(0));
                clients
                    .remove_client(key)
                    .unwrap()
            });
            drop(client);
            previous.release();
        }
    }
}
