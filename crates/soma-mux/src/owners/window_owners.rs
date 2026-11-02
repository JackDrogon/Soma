//! Inline owners keyed by generational slots.

use soma_slots::key::Key;
use soma_slots::slot_map::SlotMap;

use super::use_count::{decrement, increment};

/// Explicit retention counts: session links and temporary pins independently prevent removal.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WindowUsage {
    /// Outstanding session links, each of which prevents removal of the window.
    pub links: usize,
    /// Outstanding temporary uses, counted independently of session links.
    pub pins: usize,
}

/// Retention failure: an absent key, exhausted counter or release without a matching use.
/// Failed operations leave the stored counts unchanged.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WindowUseError {
    /// The key is stale, removed or absent from the owner table.
    Missing,
    /// Retaining another session link would exceed `usize::MAX`.
    LinkOverflow,
    /// Retaining another temporary use would exceed `usize::MAX`.
    PinOverflow,
    /// A link release was requested with no outstanding session link.
    NoLink,
    /// A pin release was requested with no outstanding temporary use.
    NoPin,
}

/// Removal refusal, distinguishing an absent identity from an owner with outstanding uses.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WindowRemoveError {
    /// The key is stale, removed or absent from the owner table.
    Missing,
    /// Outstanding links or pins prevent removal; the payload records their counts.
    InUse(WindowUsage),
}

/// An inline owner together with the link and pin counts governing its removal.
struct WindowEntry<T> {
    value: T,
    usage: WindowUsage,
}

/// Owns shared windows under generational keys with independent link and pin counts.
/// Empty use counts permit explicit removal; dropping the table drops all values regardless of counts.
pub struct WindowOwners<K: Key, T> {
    entries: SlotMap<K, WindowEntry<T>>,
}

impl<K: Key, T> Default for WindowOwners<K, T> {
    /// Creates an empty owner table without issuing any window keys.
    fn default() -> Self {
        Self {
            entries: SlotMap::default(),
        }
    }
}

impl<K: Key, T> WindowOwners<K, T> {
    /// Takes ownership of a value under a fresh key with no links or pins yet retained.
    pub fn insert(&mut self, value: T) -> K {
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
            .map(|entry| &entry.value)
    }

    /// Exclusively borrows a live owner without changing retention; stale or removed keys yield `None`.
    pub fn get_mut(&mut self, key: K) -> Option<&mut T> {
        self.entries
            .get_mut(key)
            .map(|entry| &mut entry.value)
    }

    /// Records another session link and reports the new count; missing keys or overflow leave it unchanged.
    pub fn retain_link(&mut self, key: K) -> Result<usize, WindowUseError> {
        let entry = self
            .entries
            .get_mut(key)
            .ok_or(WindowUseError::Missing)?;
        increment(
            &mut entry
                .usage
                .links,
        )
        .ok_or(WindowUseError::LinkOverflow)
    }

    /// Releases one link and reports the remaining count, rejecting missing keys or a zero count.
    /// Reaching zero does not remove the owner or release its pins.
    pub fn release_link(&mut self, key: K) -> Result<usize, WindowUseError> {
        let entry = self
            .entries
            .get_mut(key)
            .ok_or(WindowUseError::Missing)?;
        decrement(
            &mut entry
                .usage
                .links,
        )
        .ok_or(WindowUseError::NoLink)
    }

    /// Retains a temporary use and reports the new pin count; missing keys or overflow leave it unchanged.
    pub fn pin(&mut self, key: K) -> Result<usize, WindowUseError> {
        let entry = self
            .entries
            .get_mut(key)
            .ok_or(WindowUseError::Missing)?;
        increment(
            &mut entry
                .usage
                .pins,
        )
        .ok_or(WindowUseError::PinOverflow)
    }

    /// Releases one temporary use, rejecting missing keys or a zero pin count without removing the owner.
    pub fn unpin(&mut self, key: K) -> Result<usize, WindowUseError> {
        let entry = self
            .entries
            .get_mut(key)
            .ok_or(WindowUseError::Missing)?;
        decrement(
            &mut entry
                .usage
                .pins,
        )
        .ok_or(WindowUseError::NoPin)
    }

    /// Copies current link/pin counts without retaining the owner; absent or stale keys yield `None`.
    pub fn usage(&self, key: K) -> Option<WindowUsage> {
        self.entries
            .get(key)
            .map(|entry| entry.usage)
    }

    /// Transfers an unused live value out and retires its key.
    /// Missing keys or nonzero link/pin counts fail without changing storage.
    pub fn remove(&mut self, key: K) -> Result<T, WindowRemoveError> {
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
    use crate::test_fixtures::drop_counter::Fixture;

    soma_slots::key_type! {
        struct FixtureKey;
    }

    #[test]
    fn shared_links_and_pins_block_removal_until_released() {
        let drops = Rc::new(Cell::new(0));
        let mut windows = WindowOwners::<FixtureKey, Fixture>::default();
        let key = windows.insert(Fixture::new(drops.clone()));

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
