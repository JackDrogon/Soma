//! Stable boxed owners keyed by generational slots.

use crate::kernel::slots::{GenerationalKey, GenerationalSlots};

/// Explicit retention counts: session links and temporary pins independently prevent removal.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WindowUsage {
    pub links: usize,
    pub pins: usize,
}

/// Retention failure: an absent key, exhausted counter or release without a matching use.
/// Failed operations leave the stored counts unchanged.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WindowUseError {
    Missing,
    LinkOverflow,
    PinOverflow,
    NoLink,
    NoPin,
}

/// Removal refusal, distinguishing an absent identity from an owner with outstanding uses.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WindowRemoveError {
    Missing,
    InUse(WindowUsage),
}

/// A stable boxed owner together with the link and pin counts governing its removal.
struct WindowEntry<T> {
    value: Box<T>,
    usage: WindowUsage,
}

/// Owns shared windows under generational keys with independent link and pin counts.
/// Empty use counts permit explicit removal; dropping the table drops all boxes regardless of counts.
pub struct WindowOwners<K, T> {
    entries: GenerationalSlots<K, WindowEntry<T>>,
}

impl<K, T> Default for WindowOwners<K, T> {
    /// Creates an empty owner table without issuing any window keys.
    fn default() -> Self {
        Self {
            entries: GenerationalSlots::default(),
        }
    }
}

impl<K: GenerationalKey, T> WindowOwners<K, T> {
    /// Takes ownership of a box under a fresh key with no links or pins yet retained.
    pub fn insert(&mut self, value: Box<T>) -> K {
        self.entries
            .insert(WindowEntry {
                value,
                usage: WindowUsage::default(),
            })
    }

    /// Borrows a live owner regardless of its use counts; stale or removed keys yield `None`.
    pub fn get(&self, key: K) -> Option<&T> {
        self.entries
            .get(key)
            .map(|entry| {
                entry
                    .value
                    .as_ref()
            })
    }

    /// Exclusively borrows a live owner without changing retention; stale or removed keys yield `None`.
    pub fn get_mut(&mut self, key: K) -> Option<&mut T> {
        self.entries
            .get_mut(key)
            .map(|entry| {
                entry
                    .value
                    .as_mut()
            })
    }

    /// Visits retained owner keys in slot order, including entries with no links or pins.
    pub(super) fn keys(&self) -> impl Iterator<Item = K> + '_ {
        self.entries
            .keys()
    }

    /// Borrows all retained boxes in slot order, including entries with no outstanding uses.
    pub(super) fn values(&self) -> impl Iterator<Item = &T> {
        self.entries
            .values()
            .map(|entry| {
                entry
                    .value
                    .as_ref()
            })
    }

    /// Exclusively visits all retained boxes in slot order without altering link or pin counts.
    pub(super) fn values_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.entries
            .values_mut()
            .map(|entry| {
                entry
                    .value
                    .as_mut()
            })
    }

    /// Records another session link and reports the new count; missing keys or overflow leave it unchanged.
    pub fn retain_link(&mut self, key: K) -> std::result::Result<usize, WindowUseError> {
        let entry = self
            .entries
            .get_mut(key)
            .ok_or(WindowUseError::Missing)?;
        entry
            .usage
            .links = entry
            .usage
            .links
            .checked_add(1)
            .ok_or(WindowUseError::LinkOverflow)?;
        Ok(entry
            .usage
            .links)
    }

    /// Releases one link and reports the remaining count, rejecting missing keys or a zero count.
    /// Reaching zero does not remove the owner or release its pins.
    pub fn release_link(&mut self, key: K) -> std::result::Result<usize, WindowUseError> {
        let entry = self
            .entries
            .get_mut(key)
            .ok_or(WindowUseError::Missing)?;
        entry
            .usage
            .links = entry
            .usage
            .links
            .checked_sub(1)
            .ok_or(WindowUseError::NoLink)?;
        Ok(entry
            .usage
            .links)
    }

    /// Retains a temporary use and reports the new pin count; missing keys or overflow leave it unchanged.
    pub fn pin(&mut self, key: K) -> std::result::Result<usize, WindowUseError> {
        let entry = self
            .entries
            .get_mut(key)
            .ok_or(WindowUseError::Missing)?;
        entry
            .usage
            .pins = entry
            .usage
            .pins
            .checked_add(1)
            .ok_or(WindowUseError::PinOverflow)?;
        Ok(entry
            .usage
            .pins)
    }

    /// Releases one temporary use, rejecting missing keys or a zero pin count without removing the owner.
    pub fn unpin(&mut self, key: K) -> std::result::Result<usize, WindowUseError> {
        let entry = self
            .entries
            .get_mut(key)
            .ok_or(WindowUseError::Missing)?;
        entry
            .usage
            .pins = entry
            .usage
            .pins
            .checked_sub(1)
            .ok_or(WindowUseError::NoPin)?;
        Ok(entry
            .usage
            .pins)
    }

    /// Copies current link/pin counts without retaining the owner; absent or stale keys yield `None`.
    pub fn usage(&self, key: K) -> Option<WindowUsage> {
        self.entries
            .get(key)
            .map(|entry| entry.usage)
    }

    /// Transfers an unused live box out and retires its key.
    /// Missing keys or nonzero link/pin counts fail without changing storage.
    pub fn remove(&mut self, key: K) -> std::result::Result<Box<T>, WindowRemoveError> {
        let usage = self
            .usage(key)
            .ok_or(WindowRemoveError::Missing)?;
        if usage != WindowUsage::default() {
            return Err(WindowRemoveError::InUse(usage));
        }
        Ok(self
            .entries
            .remove(key)
            .expect("checked window entry disappeared")
            .value)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use super::{WindowOwners, WindowRemoveError, WindowUsage};
    use crate::kernel::identity::ResourceId as FixtureKey;
    use crate::kernel::test_support::Fixture;

    #[test]
    fn shared_links_and_pins_block_removal_until_released() {
        let drops = Rc::new(Cell::new(0));
        let mut windows = WindowOwners::<FixtureKey, Fixture>::default();
        let key = windows.insert(Box::new(Fixture::new(drops.clone())));

        assert_eq!(windows.retain_link(key), Ok(1));
        assert_eq!(windows.retain_link(key), Ok(2));
        assert_eq!(windows.pin(key), Ok(1));
        assert_eq!(
            windows
                .remove(key)
                .err(),
            Some(WindowRemoveError::InUse(WindowUsage {
                links: 2,
                pins: 1
            }))
        );
        assert_eq!(drops.get(), 0);

        assert_eq!(windows.release_link(key), Ok(1));
        assert!(matches!(
            windows.remove(key),
            Err(WindowRemoveError::InUse(WindowUsage {
                links: 1,
                pins: 1
            }))
        ));
        assert_eq!(windows.release_link(key), Ok(0));
        assert_eq!(windows.unpin(key), Ok(0));

        let value = windows
            .remove(key)
            .expect("unused window was not removed");
        assert_eq!(drops.get(), 0);
        drop(value);
        assert_eq!(drops.get(), 1);
        assert_eq!(
            windows
                .remove(key)
                .err(),
            Some(WindowRemoveError::Missing)
        );
    }
}
