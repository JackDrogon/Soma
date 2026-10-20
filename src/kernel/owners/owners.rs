use crate::kernel::slots::{GenerationalKey, GenerationalSlots};

/// Owns boxed values under generational keys, preserving their addresses while the slot vector grows.
/// Removing a value transfers the box; stale keys cannot borrow a replacement in the same slot.
pub struct Owners<K, T> {
    entries: GenerationalSlots<K, Box<T>>,
}

impl<K, T> Default for Owners<K, T> {
    /// Creates an empty owner table without allocating a box or issuing a key.
    fn default() -> Self {
        Self {
            entries: GenerationalSlots::default(),
        }
    }
}

impl<K: GenerationalKey, T> Owners<K, T> {
    /// Takes ownership under a fresh key while preserving the box's address across table growth.
    ///
    /// # Panics
    /// Panics if slot numbering is exhausted or `K` rejects a nonzero slot/generation pair.
    pub fn insert(&mut self, value: Box<T>) -> K {
        self.entries
            .insert(value)
    }

    /// Borrows a live matching owner; removed or stale keys yield `None`.
    pub fn get(&self, key: K) -> Option<&T> {
        self.entries
            .get(key)
            .map(Box::as_ref)
    }

    /// Exclusively borrows a live matching owner without changing its key or retention.
    pub fn get_mut(&mut self, key: K) -> Option<&mut T> {
        self.entries
            .get_mut(key)
            .map(Box::as_mut)
    }

    /// Transfers the matching box out and retires its key; missing or stale keys leave storage unchanged.
    pub fn remove(&mut self, key: K) -> Option<Box<T>> {
        self.entries
            .remove(key)
    }

    /// Iterates all stored keys in slot storage order.
    pub fn keys(&self) -> impl Iterator<Item = K> + '_ {
        self.entries
            .keys()
    }
}

#[cfg(test)]
mod tests {
    use super::Owners;
    use crate::kernel::identity::ResourceId as FixtureKey;
    use crate::kernel::test_support::Fixture;
    use std::cell::Cell;
    use std::rc::Rc;

    #[test]
    fn owner_slots_reuse_generation_and_keep_box_addresses_stable() {
        let drops = Rc::new(Cell::new(0));
        let mut owners = Owners::<FixtureKey, Fixture>::default();
        let first = owners.insert(Box::new(Fixture::new(drops.clone())));
        let first_address = owners
            .get(first)
            .unwrap() as *const Fixture;

        for _ in 0..128 {
            owners.insert(Box::new(Fixture::new(drops.clone())));
        }
        assert_eq!(
            owners
                .get(first)
                .unwrap() as *const Fixture,
            first_address
        );

        drop(
            owners
                .remove(first)
                .expect("fixture removal failed"),
        );
        let reused = owners.insert(Box::new(Fixture::new(drops.clone())));
        assert_eq!(reused.slot(), first.slot());
        assert_eq!(reused.generation(), first.generation() + 1);
        assert!(
            owners
                .get(first)
                .is_none()
        );
        assert!(
            owners
                .get(reused)
                .is_some()
        );

        drop(owners);
        assert_eq!(drops.get(), 130);
    }
}
