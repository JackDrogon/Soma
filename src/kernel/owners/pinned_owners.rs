use super::{WindowOwners, WindowUseError};
use crate::kernel::slots::GenerationalKey;

/// Boxed owners retained by temporary pins rather than session links.
/// New entries start pinned once; releasing the final pin leaves storage until explicit removal.
pub struct PinnedOwners<K, T> {
    owners: WindowOwners<K, T>,
}

impl<K, T> Default for PinnedOwners<K, T> {
    /// Creates empty storage without retaining any owner.
    fn default() -> Self {
        Self {
            owners: WindowOwners::default(),
        }
    }
}

impl<K: GenerationalKey, T> PinnedOwners<K, T> {
    /// Takes a box under a fresh key and installs its initial pin before exposing that key.
    pub fn insert(&mut self, value: Box<T>) -> K {
        let key = self
            .owners
            .insert(value);
        self.owners
            .pin(key)
            .expect("new owner disappeared before its initial pin");
        key
    }

    /// Borrows a matching owner even when unpinned; stale or removed keys yield `None`.
    pub fn get(&self, key: K) -> Option<&T> {
        self.owners
            .get(key)
    }

    /// Exclusively borrows a matching owner without acquiring or releasing a pin.
    pub fn get_mut(&mut self, key: K) -> Option<&mut T> {
        self.owners
            .get_mut(key)
    }

    /// Includes retained owners regardless of their pin count, in slot storage order.
    pub fn keys(&self) -> impl Iterator<Item = K> + '_ {
        self.owners
            .keys()
    }

    /// Includes retained owners regardless of their pin count, in slot storage order.
    pub fn values(&self) -> impl Iterator<Item = &T> {
        self.owners
            .values()
    }

    /// Includes retained owners regardless of their pin count, in slot storage order.
    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.owners
            .values_mut()
    }

    /// Retains another temporary use and reports the new pin count.
    ///
    /// # Errors
    /// Returns `Missing` for a stale/removed key or `PinOverflow`, leaving counts unchanged.
    pub fn pin(&mut self, key: K) -> std::result::Result<usize, WindowUseError> {
        self.owners
            .pin(key)
    }

    /// Releases one temporary use without automatically removing the owner at zero.
    ///
    /// # Errors
    /// Returns `Missing` for a stale/removed key or `NoPin` when no pin remains.
    pub fn unpin(&mut self, key: K) -> std::result::Result<usize, WindowUseError> {
        self.owners
            .unpin(key)
    }

    /// Current pin count, including zero for retained storage; absent/stale owners yield `None`.
    pub fn pins(&self, key: K) -> Option<usize> {
        self.owners
            .usage(key)
            .map(|usage| usage.pins)
    }

    /// Transfers an unpinned live box out; stale keys or outstanding pins yield `None` unchanged.
    pub fn remove_unpinned(&mut self, key: K) -> Option<Box<T>> {
        self.owners
            .remove(key)
            .ok()
    }
}

#[cfg(test)]
mod tests {
    use super::super::Owners;
    use super::{PinnedOwners, WindowUseError};
    use crate::kernel::identity::ResourceId as FixtureKey;
    use crate::kernel::test_support::Fixture;
    use std::cell::Cell;
    use std::rc::Rc;

    #[test]
    fn pins_keep_owner_storage_until_the_last_release() {
        let drops = Rc::new(Cell::new(0));
        let mut owners = PinnedOwners::<FixtureKey, Fixture>::default();
        let key = owners.insert(Box::new(Fixture::new(drops.clone())));

        assert_eq!(owners.pins(key), Some(1));
        assert_eq!(owners.pin(key), Ok(2));
        assert!(
            owners
                .remove_unpinned(key)
                .is_none()
        );
        assert_eq!(owners.unpin(key), Ok(1));
        assert_eq!(owners.unpin(key), Ok(0));

        let owner = owners
            .remove_unpinned(key)
            .expect("unpinned fixture was not removed");
        assert_eq!(drops.get(), 0);
        drop(owner);
        assert_eq!(drops.get(), 1);
        assert_eq!(owners.pins(key), None);
        assert_eq!(owners.pin(key), Err(WindowUseError::Missing));
    }

    #[test]
    fn iterators_keep_slot_order_and_include_unpinned_storage() {
        let mut owners = Owners::<FixtureKey, u32>::default();
        let first = owners.insert(Box::new(1));
        let second = owners.insert(Box::new(2));
        assert_eq!(owners.remove(first), Some(Box::new(1)));
        let reused = owners.insert(Box::new(3));
        assert_eq!(
            owners
                .keys()
                .collect::<Vec<_>>(),
            vec![reused, second]
        );

        let mut pinned = PinnedOwners::<FixtureKey, u32>::default();
        let first = pinned.insert(Box::new(1));
        let second = pinned.insert(Box::new(2));
        assert_eq!(pinned.unpin(first), Ok(0));
        assert_eq!(pinned.remove_unpinned(first), Some(Box::new(1)));
        let reused = pinned.insert(Box::new(3));
        assert_eq!(pinned.unpin(second), Ok(0));

        assert_eq!(
            pinned
                .keys()
                .collect::<Vec<_>>(),
            vec![reused, second]
        );
        assert_eq!(
            pinned
                .values()
                .copied()
                .collect::<Vec<_>>(),
            vec![3, 2]
        );
        for (index, value) in pinned
            .values_mut()
            .enumerate()
        {
            *value += 10 * (u32::try_from(index).unwrap() + 1);
        }
        assert_eq!(
            pinned
                .values()
                .copied()
                .collect::<Vec<_>>(),
            vec![13, 22]
        );
    }
}
