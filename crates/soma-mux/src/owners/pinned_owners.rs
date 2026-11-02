use soma_slots::key::Key;
use soma_slots::slot_map::SlotMap;

use super::use_count::{decrement, increment};

/// Inline owners retained by temporary pins rather than session links.
/// New entries start pinned once; releasing the final pin leaves storage until explicit removal.
pub struct PinnedOwners<K: Key, T> {
    entries: SlotMap<K, PinnedEntry<T>>,
}

/// A stored value and the temporary uses that keep it from being removed.
struct PinnedEntry<T> {
    value: T,
    pins: usize,
}

/// Pin failure; failed operations leave the count unchanged.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PinError {
    /// The key is stale, removed or absent from the table.
    Missing,
    /// The pin count cannot grow beyond `usize::MAX`.
    Overflow,
    /// No outstanding pin remains to release.
    NoPin,
}

impl<K: Key, T> Default for PinnedOwners<K, T> {
    /// Creates empty storage without retaining any owner.
    fn default() -> Self {
        Self {
            entries: SlotMap::default(),
        }
    }
}

impl<K: Key, T> PinnedOwners<K, T> {
    /// Takes a value under a fresh key and installs its initial pin before exposing that key.
    pub fn insert(&mut self, value: T) -> K {
        self.entries
            .insert(PinnedEntry {
                value,
                pins: 1,
            })
    }

    /// Borrows a matching owner even when unpinned; stale or removed keys yield `None`.
    pub fn get(&self, key: K) -> Option<&T> {
        self.entries
            .get(key)
            .map(|entry| &entry.value)
    }

    /// Exclusively borrows a matching owner without acquiring or releasing a pin.
    pub fn get_mut(&mut self, key: K) -> Option<&mut T> {
        self.entries
            .get_mut(key)
            .map(|entry| &mut entry.value)
    }

    /// Includes retained owners regardless of their pin count, in slot storage order.
    pub fn keys(&self) -> impl Iterator<Item = K> + '_ {
        self.entries
            .keys()
    }

    /// Includes retained owners with their keys regardless of their pin count, in slot storage order.
    pub fn iter(&self) -> impl Iterator<Item = (K, &T)> {
        self.entries
            .iter()
            .map(|(key, entry)| (key, &entry.value))
    }

    /// Includes retained owners regardless of their pin count, in slot storage order.
    pub fn values(&self) -> impl Iterator<Item = &T> {
        self.entries
            .values()
            .map(|entry| &entry.value)
    }

    /// Includes retained owners regardless of their pin count, in slot storage order.
    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.entries
            .values_mut()
            .map(|entry| &mut entry.value)
    }

    /// Retains another temporary use and reports the new pin count.
    ///
    /// # Errors
    /// Returns `Missing` for a stale/removed key or `Overflow`, leaving counts unchanged.
    pub fn pin(&mut self, key: K) -> Result<usize, PinError> {
        let entry = self
            .entries
            .get_mut(key)
            .ok_or(PinError::Missing)?;
        increment(&mut entry.pins).ok_or(PinError::Overflow)
    }

    /// Releases one temporary use without automatically removing the owner at zero.
    ///
    /// # Errors
    /// Returns `Missing` for a stale/removed key or `NoPin` when no pin remains.
    pub fn unpin(&mut self, key: K) -> Result<usize, PinError> {
        let entry = self
            .entries
            .get_mut(key)
            .ok_or(PinError::Missing)?;
        decrement(&mut entry.pins).ok_or(PinError::NoPin)
    }

    /// Current pin count, including zero for retained storage; absent/stale owners yield `None`.
    pub fn pins(&self, key: K) -> Option<usize> {
        self.entries
            .get(key)
            .map(|entry| entry.pins)
    }

    /// Transfers an unpinned live value out; stale keys or outstanding pins yield `None` unchanged.
    pub fn remove_unpinned(&mut self, key: K) -> Option<T> {
        if self.pins(key)? != 0 {
            return None;
        }
        self.entries
            .remove(key)
            .map(|entry| entry.value)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use super::{PinError, PinnedOwners};
    use crate::test_fixtures::drop_counter::Fixture;

    soma_slots::key_type! {
        struct FixtureKey;
    }

    #[test]
    fn pins_keep_owner_storage_until_the_last_release() {
        let drops = Rc::new(Cell::new(0));
        let mut owners = PinnedOwners::<FixtureKey, Fixture>::default();
        let key = owners.insert(Fixture::new(drops.clone()));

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
        assert_eq!(owners.pin(key), Err(PinError::Missing));
    }

    #[test]
    fn iterators_keep_slot_order_and_include_unpinned_storage() {
        let mut pinned = PinnedOwners::<FixtureKey, u32>::default();
        let first = pinned.insert(1);
        let second = pinned.insert(2);
        assert_eq!(pinned.unpin(first), Ok(0));
        assert_eq!(pinned.remove_unpinned(first), Some(1));
        let reused = pinned.insert(3);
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
        assert_eq!(
            pinned
                .iter()
                .map(|(key, value)| (key, *value))
                .collect::<Vec<_>>(),
            vec![(reused, 3), (second, 2)]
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
