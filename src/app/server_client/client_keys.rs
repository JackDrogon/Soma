use super::*;
use crate::mux::model::PaneKey;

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
                    pane.flags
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
                .options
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
        let now = crate::mux::session::SessionTime::now();
        key_table
            .table()
            .set_activity_time(timeval {
                tv_sec: now.tv_sec,
                tv_usec: now.tv_usec,
            });
        key_table
    }

    pub(super) fn activity_diff(&self, activity_time: timeval) -> u64 {
        let key_table = self
            .table_ref()
            .expect("active client has a key table");
        let key_table_activity = key_table
            .table()
            .activity_time();
        let mut seconds = activity_time.tv_sec - key_table_activity.tv_sec;
        let mut microseconds = activity_time.tv_usec - key_table_activity.tv_usec;
        if microseconds < 0 {
            seconds -= 1;
            microseconds += 1_000_000;
        }
        // Wraps like C: a negative activity delta is a u64 multiply modulo 2^64.
        let seconds = seconds as u64;
        let milliseconds = microseconds as u64 / 1_000;
        seconds.wrapping_mul(1_000) + milliseconds
    }
}

/// Sets a named key table, or the client's default table when no name is given.
pub fn server_client_set_key_table(core: &CoreState, client: ClientKey, name: Option<&[u8]>) {
    let session = core.with_registry(|registry| {
        registry
            .client(client)
            .expect("key-table client disappeared")
            .session_key()
    });
    let name = match name {
        Some(name) => BString::from(name),
        None => default_key_table(core, session),
    };
    let table = ClientKeys::activate_table(core, &name);
    core.with_registry_mut(|registry| {
        registry
            .client_mut(client)
            .expect("key-table client disappeared")
            .set_key_table(table);
    });
}

pub(super) fn default_key_table(core: &CoreState, session: Option<SessionKey>) -> BString {
    let Some(session) = session else {
        return BString::from("root");
    };
    let name = option_string(core, OptionOwner::Session(session), b"key-table");
    if name.is_empty() {
        return BString::from("root");
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    mod selection {
        use super::*;

        /// Given a registered unattached client, when a named table is reset, then root is selected
        /// and the previous non-UTF-8 table snapshot stays live.
        #[test]
        fn resetting_by_key_preserves_the_previous_snapshot() {
            // Given
            let core = crate::app::core::test_core();
            let key = core.with_registry_mut(|registry| {
                registry
                    .try_insert_client(Box::new(Client::empty()))
                    .unwrap_or_else(|_| panic!("client fixture"))
            });
            server_client_set_key_table(&core, key, Some(b"custom-\xff"));
            let previous = core.with_registry(|registry| {
                registry
                    .client(key)
                    .unwrap()
                    .key_table_ref()
                    .unwrap()
            });

            // When
            server_client_set_key_table(&core, key, None);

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
            assert_eq!(default_key_table(&core, None), b"root", "default table changed");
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
