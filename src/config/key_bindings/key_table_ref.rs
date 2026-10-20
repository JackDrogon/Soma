use super::{KeyBindings, KeyTable};
use std::rc::{Rc, Weak};

/// One non-cloneable table owner, retained and released explicitly by its caller.
/// Ordinary destruction only frees local Rc-owned memory, including during shutdown.
#[must_use = "release the key table lease at its owner's release point"]
pub struct KeyTableRef {
    table: Rc<KeyTable>,
}

/// Allocation identity without a counted table user, distinct even after same-name recreation.
/// The weak reference reserves the allocation's identity but does not keep its bindings alive.
#[derive(Clone)]
pub struct KeyTableId {
    table: Weak<KeyTable>,
}

impl KeyTableRef {
    /// Creates the name map's initial owner; the name has already been NUL-truncated.
    pub(super) fn new(name: &[u8]) -> Self {
        Self {
            table: Rc::new(KeyTable::new(name)),
        }
    }

    /// Borrows the table without retaining another owner.
    pub fn table(&self) -> &KeyTable {
        &self.table
    }

    /// Retains one independent owner of this allocation, whether listed or removed.
    pub fn retain(&self) -> Self {
        Self {
            table: Rc::clone(&self.table),
        }
    }

    /// Releases this owner without resetting clients or accessing another repository.
    pub fn release(self) {
        drop(self);
    }

    /// Captures allocation identity without extending the table or binding lifetime.
    pub fn identity(&self) -> KeyTableId {
        KeyTableId {
            table: Rc::downgrade(&self.table),
        }
    }

    /// Looks up a table and retains one counted use when it exists.
    /// Port of `key_bindings_get_table()`; creates a missing table only when `create` is true,
    /// otherwise returns `None`. Input names stop at their first NUL.
    pub fn lookup(bindings: &KeyBindings, name: &[u8], create: bool) -> Option<Self> {
        bindings.acquire(name, create)
    }

    /// Retains every listed table in name order for a stable traversal.
    pub fn all(bindings: &KeyBindings) -> Vec<Self> {
        bindings.snapshot()
    }

    /// Whether two leases retain the same allocation, not merely equal table names.
    #[inline]
    #[must_use]
    pub fn ptr_eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.table, &other.table)
    }
}

impl KeyTableId {
    /// Compares allocations, not table names, without acquiring a table user.
    pub fn ptr_eq(&self, other: &Self) -> bool {
        Weak::ptr_eq(&self.table, &other.table)
    }
}

#[cfg(test)]
mod tests {
    use super::{KeyBindings, KeyTableRef, Rc};
    use crate::app::core::test_support::test_core;
    use crate::client::remove_key_table;
    use crate::config::key_bindings::key_bindings::tests::{bind, read_binding, table};
    use crate::config::key_bindings::save_binding_defaults;
    use crate::kernel::key::Key;
    use bstr::BStr;

    /// Explicit and compatibility owners share C key-bindings.c:154,173's single allocation count.
    #[test]
    fn explicit_leases_count_only_owners_and_share_compatibility_retains() {
        let bindings = KeyBindings::new();
        assert!(
            bindings
                .acquire(b"lease-\xff", false)
                .is_none()
        );
        let lease = bindings
            .acquire(b"lease-\xff\0ignored", true)
            .unwrap();
        let identity = lease.identity();
        let identity_copy = identity.clone();
        assert_eq!(
            lease
                .table()
                .name(),
            BStr::new(b"lease-\xff")
        );
        assert!(identity.ptr_eq(&identity_copy));
        assert_eq!(Rc::strong_count(&lease.table), 2, "only the name map and acquired owner count");

        let retained = lease.retain();
        assert!(identity.ptr_eq(&retained.identity()));
        assert_eq!(Rc::strong_count(&lease.table), 3);
        let compatibility = KeyTableRef::lookup(&bindings, b"lease-\xff", false).unwrap();
        assert_eq!(Rc::strong_count(&lease.table), 4);
        let compatibility_copy = compatibility.retain();
        assert!(compatibility.ptr_eq(&compatibility_copy));
        assert_eq!(Rc::strong_count(&lease.table), 5);

        compatibility_copy.release();
        compatibility.release();
        retained.release();
        assert_eq!(Rc::strong_count(&lease.table), 2);
        let removed = bindings
            .take_table(b"lease-\xff")
            .unwrap();
        assert_eq!(Rc::strong_count(&lease.table), 2, "taking the map owner does not retain or release it");
        assert!(
            bindings
                .take_table(b"lease-\xff")
                .is_none()
        );
        removed.release();
        assert_eq!(Rc::strong_count(&lease.table), 1);
        let allocation = Rc::downgrade(&lease.table);
        lease.release();
        assert!(
            allocation
                .upgrade()
                .is_none(),
            "identities do not keep the table alive"
        );
    }

    /// C key-bindings.c:173,328: the transferred map owner pins both binding sets until explicit release.
    #[test]
    fn removed_table_lease_preserves_bindings_and_identity_until_its_release() {
        let core = test_core();
        let bindings = core
            .client_borrow()
            .bindings();
        let key = Key::from_char('x');
        let default = bind(&core, c"removed-lease", key, None, false);
        save_binding_defaults(bindings);
        let current = bind(&core, c"removed-lease", key, None, true);
        let lease = bindings
            .acquire(b"removed-lease", false)
            .unwrap();
        let identity = lease.identity();
        let allocation = Rc::downgrade(&lease.table);

        let removed = bindings
            .take_table(b"removed-lease")
            .unwrap();
        let removed_lease = removed.lease();
        assert!(
            bindings
                .acquire(b"removed-lease", false)
                .is_none()
        );
        assert!(identity.ptr_eq(&removed_lease.identity()));
        assert_eq!(Rc::strong_count(&removed_lease.table), 2);
        lease.release();
        assert_eq!(Rc::strong_count(&removed_lease.table), 1);
        read_binding(removed_lease.table(), key, |binding| {
            assert!(Rc::ptr_eq(binding.command_list(), &current));
        });
        let saved = removed_lease
            .table()
            .default_binding_cloned(key)
            .unwrap();
        assert!(Rc::ptr_eq(saved.command_list(), &default));
        drop(saved);

        let recreated = bindings
            .acquire(b"removed-lease", true)
            .unwrap();
        assert!(!identity.ptr_eq(&recreated.identity()));
        assert_eq!(Rc::strong_count(&recreated.table), 2);
        assert_eq!(Rc::strong_count(&current), 2);
        assert_eq!(Rc::strong_count(&default), 2);
        removed.release();
        assert!(
            allocation
                .upgrade()
                .is_none()
        );
        assert_eq!(Rc::strong_count(&current), 1);
        assert_eq!(Rc::strong_count(&default), 1);
        assert!(!identity.ptr_eq(&recreated.identity()), "a released identity cannot alias its replacement");
        recreated.release();
        bindings
            .take_table(b"removed-lease")
            .unwrap()
            .release();
    }

    /// C key-bindings.c:154,173: an explicit name-ordered snapshot owns each table across map removal.
    #[test]
    fn explicit_table_snapshot_keeps_each_owner_until_released() {
        let bindings = KeyBindings::new();
        for name in [b"z".as_slice(), b"a"] {
            bindings
                .acquire(name, true)
                .unwrap()
                .release();
        }
        let snapshot = bindings.snapshot();
        let names: Vec<_> = snapshot
            .iter()
            .map(|lease| {
                lease
                    .table()
                    .name()
            })
            .collect();
        assert_eq!(names, [BStr::new(b"a"), BStr::new(b"z")]);
        for lease in snapshot {
            assert_eq!(Rc::strong_count(&lease.table), 2);
            let allocation = Rc::downgrade(&lease.table);
            bindings
                .take_table(
                    lease
                        .table()
                        .name(),
                )
                .unwrap()
                .release();
            assert_eq!(Rc::strong_count(&lease.table), 1);
            lease.release();
            assert!(
                allocation
                    .upgrade()
                    .is_none()
            );
        }
        assert!(
            bindings
                .snapshot()
                .is_empty()
        );
    }

    /// C key-bindings.c:154,173,328: removal releases the name-map owner, not another table user's bindings.
    #[test]
    fn referenced_table_outlives_its_removal() {
        let _core = test_core();
        let clients = _core.client_borrow();
        {
            let name = c"kbt-refs";
            let reference =
                KeyTableRef::lookup(clients.bindings(), name.to_bytes(), true).expect("table should be created");
            assert_eq!(Rc::strong_count(&reference.table), 2, "the list and handle each own a reference");
            assert!(
                reference
                    .table()
                    .is_empty()
            );
            assert!(
                KeyTableRef::lookup(clients.bindings(), name.to_bytes(), true)
                    .expect("table exists")
                    .ptr_eq(&reference)
            );

            let list = bind(&_core, name, Key::from_char('r'), None, false);
            remove_key_table(clients, name.to_bytes());
            assert!(table(&_core, name).is_none(), "the table left the list");
            assert_eq!(Rc::strong_count(&reference.table), 1);
            assert!(
                reference
                    .table()
                    .binding_cloned(Key::from_char('r'))
                    .is_some(),
                "a user still sees the bindings"
            );
            assert_eq!(Rc::strong_count(&list), 2);

            let recreated =
                KeyTableRef::lookup(clients.bindings(), name.to_bytes(), true).expect("table recreated");
            assert!(!recreated.ptr_eq(&reference), "the name is free for a new table");

            drop(reference);
            assert_eq!(Rc::strong_count(&list), 1, "the last reference freed the bindings");
            remove_key_table(clients, name.to_bytes());
            assert!(table(&_core, name).is_none());
        }
    }

    /// C key-bindings.c:154,173: a retained traversal keeps current and default bindings until its last release.
    #[test]
    fn table_snapshot_pins_current_and_default_bindings_until_released() {
        let core = test_core();
        let clients = core.client_borrow();
        let key = Key::from_char('x');
        let default = bind(&core, c"snapshot-pin", key, None, false);
        save_binding_defaults(clients.bindings());
        let current = bind(&core, c"snapshot-pin", key, None, true);
        let snapshot = KeyTableRef::all(clients.bindings());
        assert_eq!(snapshot.len(), 1);
        let allocation = Rc::downgrade(&snapshot[0].table);

        remove_key_table(clients, b"snapshot-pin");

        assert!(table(&core, c"snapshot-pin").is_none());
        assert_eq!(allocation.strong_count(), 1, "only the traversal retains the table");
        read_binding(snapshot[0].table(), key, |binding| {
            assert!(Rc::ptr_eq(binding.command_list(), &current));
        });
        let saved = snapshot[0]
            .table()
            .default_binding_cloned(key)
            .unwrap();
        assert!(Rc::ptr_eq(saved.command_list(), &default));
        drop(saved);
        assert_eq!(Rc::strong_count(&current), 2);
        assert_eq!(Rc::strong_count(&default), 2);

        drop(snapshot);

        assert!(
            allocation
                .upgrade()
                .is_none()
        );
        assert_eq!(Rc::strong_count(&current), 1);
        assert_eq!(Rc::strong_count(&default), 1);
    }
}
