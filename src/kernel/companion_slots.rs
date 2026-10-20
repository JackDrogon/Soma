//! Values attached to generational identities without issuing keys or retaining issuer storage.

use std::marker::PhantomData;

use super::slots::GenerationalKey;

/// A registration conflict that leaves the previously attached value untouched.
#[derive(Debug, PartialEq, Eq)]
pub enum CompanionError {
    /// The same slot and generation already have an attached value.
    AlreadyRegistered,
    /// Another generation occupies the slot and must be taken before registration.
    StaleOccupant,
}

/// Values attached to identities issued by another generational store (the issuer).
/// Callers must take an attached value before registering a reused slot's new generation.
/// Slot zero is never issued: lookups treat it as missing and registration is a no-op.
pub struct CompanionSlots<K, T> {
    slots: Vec<Option<(u32, T)>>,
    key: PhantomData<fn() -> K>,
}

impl<K: GenerationalKey, T> Default for CompanionSlots<K, T> {
    /// Creates empty companion storage without allocating slots or issuing identities.
    fn default() -> Self {
        Self {
            slots: Vec::new(),
            key: PhantomData,
        }
    }
}

impl<K: GenerationalKey, T> CompanionSlots<K, T> {
    /// Attaches `value` to an issued key, growing storage on first use of a slot (cold path).
    /// Returns `AlreadyRegistered` for an occupied matching generation or `StaleOccupant` for
    /// any other occupied generation, leaving the existing value untouched in either case.
    /// Slot zero cannot be issued; if supplied, returns `Ok(())` without storing `value`.
    pub fn register(&mut self, key: K, value: T) -> std::result::Result<(), CompanionError> {
        let Some(index) = slot_index(key) else {
            return Ok(());
        };
        if self
            .slots
            .len()
            <= index
        {
            self.slots
                .resize_with(index + 1, || None);
        }

        match &self.slots[index] {
            Some((generation, _)) if *generation == key.generation() => {
                return Err(CompanionError::AlreadyRegistered);
            }
            Some(_) => return Err(CompanionError::StaleOccupant),
            None => {}
        }
        self.slots[index] = Some((key.generation(), value));
        Ok(())
    }

    /// Borrows an attached value only when slot and generation match; missing or zero slots yield `None`.
    pub fn get(&self, key: K) -> Option<&T> {
        let (generation, value) = self
            .slots
            .get(slot_index(key)?)?
            .as_ref()?;
        if *generation != key.generation() {
            return None;
        }
        Some(value)
    }

    /// Exclusively borrows a matching value; stale, empty, missing or zero slots yield `None`.
    pub fn get_mut(&mut self, key: K) -> Option<&mut T> {
        let (generation, value) = self
            .slots
            .get_mut(slot_index(key)?)?
            .as_mut()?;
        if *generation != key.generation() {
            return None;
        }
        Some(value)
    }

    /// Borrows distinct attached values in ascending slot order, like the issuer's value iterator.
    /// Reconstructs the existing identities without issuing keys, retaining pins or allocating.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (K, &mut T)> {
        self.slots
            .iter_mut()
            .enumerate()
            .filter_map(|(index, slot)| {
                let (generation, value) = slot.as_mut()?;
                let key = K::from_parts((index + 1) as u32, *generation)
                    .expect("registered companion has a valid issued key");
                Some((key, value))
            })
    }

    /// Transfers a matching value out, leaving its slot empty without issuing or retiring any key.
    /// Stale, empty, missing or zero slots yield `None` without changing the stored value.
    pub fn take(&mut self, key: K) -> Option<T> {
        let slot = self
            .slots
            .get_mut(slot_index(key)?)?;
        let (generation, _) = slot.as_ref()?;
        if *generation != key.generation() {
            return None;
        }
        slot.take()
            .map(|(_, value)| value)
    }
}

/// Mirrors the issuer's one-based slot conversion, rejecting zero or an unrepresentable index.
fn slot_index<K: GenerationalKey>(key: K) -> Option<usize> {
    usize::try_from(
        key.slot()
            .checked_sub(1)?,
    )
    .ok()
}

#[cfg(test)]
mod tests {
    use super::{CompanionError, CompanionSlots};
    use crate::kernel::model_key::WindowKey;
    use crate::kernel::slots::{GenerationalKey, GenerationalSlots};

    /// Joint mutable borrows follow issuer slot order even when companions were registered in reverse order.
    #[test]
    fn mutable_iteration_keeps_issuer_slot_order_and_skips_taken_records() {
        let mut issuer = GenerationalSlots::<WindowKey, i32>::default();
        let first = issuer.insert(1);
        let second = issuer.insert(2);
        let third = issuer.insert(3);
        let mut companions = CompanionSlots::default();
        companions
            .register(third, 30)
            .unwrap();
        companions
            .register(first, 10)
            .unwrap();
        companions
            .register(second, 20)
            .unwrap();
        assert_eq!(companions.take(second), Some(20));
        let mut observed = Vec::new();
        for (key, value) in companions.iter_mut() {
            observed.push(key);
            *value += 1;
        }
        assert_eq!(observed, vec![first, third]);
        assert_eq!(companions.get(first), Some(&11));
        assert_eq!(companions.get(third), Some(&31));
    }

    /// Registration, mutation and taking preserve the key and allow registering it again.
    #[test]
    fn register_get_mut_take_round_trip() {
        let key = WindowKey::from_parts(1, 1).unwrap();
        let mut companions = CompanionSlots::default();
        assert_eq!(companions.get(key), None);
        assert_eq!(companions.get_mut(key), None);
        assert_eq!(companions.take(key), None);

        assert_eq!(companions.register(key, 10), Ok(()));
        assert_eq!(companions.get(key), Some(&10));
        *companions
            .get_mut(key)
            .unwrap() = 20;
        assert_eq!(companions.get(key), Some(&20));
        assert_eq!(companions.take(key), Some(20));
        assert_eq!(companions.get(key), None);
        assert_eq!(companions.get_mut(key), None);
        assert_eq!(companions.take(key), None);

        assert_eq!(companions.register(key, 30), Ok(()));
        assert_eq!(companions.get(key), Some(&30));
    }

    /// Mismatching generations cannot access, remove or replace an attached value in either direction.
    #[test]
    fn stale_generation_leaves_occupant_untouched() {
        let first = WindowKey::from_parts(1, 1).unwrap();
        let second = WindowKey::from_parts(1, 2).unwrap();
        let mut companions = CompanionSlots::default();
        assert_eq!(companions.register(first, 10), Ok(()));

        assert_eq!(companions.get(second), None);
        assert_eq!(companions.get_mut(second), None);
        assert_eq!(companions.take(second), None);
        assert_eq!(companions.register(second, 20), Err(CompanionError::StaleOccupant));
        assert_eq!(companions.get(first), Some(&10));

        assert_eq!(companions.take(first), Some(10));
        assert_eq!(companions.register(second, 20), Ok(()));
        assert_eq!(companions.get(first), None);
        assert_eq!(companions.get_mut(first), None);
        assert_eq!(companions.take(first), None);
        assert_eq!(companions.register(first, 30), Err(CompanionError::StaleOccupant));
        assert_eq!(companions.get(second), Some(&20));
    }

    /// Registering an occupied key again reports the conflict without replacing the original value.
    #[test]
    fn duplicate_registration_preserves_original_value() {
        let key = WindowKey::from_parts(1, 1).unwrap();
        let mut companions = CompanionSlots::default();
        assert_eq!(companions.register(key, 10), Ok(()));

        assert_eq!(companions.register(key, 20), Err(CompanionError::AlreadyRegistered));
        assert_eq!(companions.get(key), Some(&10));
        assert_eq!(companions.take(key), Some(10));
    }

    /// Issuer slot reuse requires explicitly taking the old companion before attaching the new generation.
    #[test]
    fn issuer_slot_reuse_requires_taking_old_companion() {
        let mut issuer = GenerationalSlots::<WindowKey, ()>::default();
        let mut companions = CompanionSlots::default();
        let first = issuer.insert(());
        assert_eq!(first.slot(), 1);
        assert_eq!(first.generation(), 1);
        assert_eq!(companions.register(first, 10), Ok(()));

        assert_eq!(issuer.remove(first), Some(()));
        let second = issuer.insert(());
        assert_eq!(second.slot(), first.slot());
        assert_eq!(second.generation(), 2);
        assert_eq!(companions.register(second, 20), Err(CompanionError::StaleOccupant));
        assert_eq!(companions.take(first), Some(10));

        assert_eq!(companions.register(second, 20), Ok(()));
        assert_eq!(companions.get(second), Some(&20));
        assert_eq!(companions.get(first), None);
    }

    /// Growing to a later slot preserves earlier values and leaves skipped slots empty and usable.
    #[test]
    fn registering_later_slot_preserves_unrelated_slots() {
        let first = WindowKey::from_parts(1, 1).unwrap();
        let second = WindowKey::from_parts(2, 1).unwrap();
        let third = WindowKey::from_parts(3, 1).unwrap();
        let mut companions = CompanionSlots::default();
        assert_eq!(companions.register(first, 10), Ok(()));
        assert_eq!(companions.get(first), Some(&10));
        assert_eq!(companions.get(second), None);

        assert_eq!(companions.register(third, 30), Ok(()));
        assert_eq!(
            companions
                .slots
                .len(),
            3
        );
        assert_eq!(companions.get(first), Some(&10));
        assert_eq!(companions.get(second), None);
        assert_eq!(companions.get(third), Some(&30));

        assert_eq!(companions.register(second, 20), Ok(()));
        assert_eq!(companions.get(first), Some(&10));
        assert_eq!(companions.get(second), Some(&20));
        assert_eq!(companions.get(third), Some(&30));
    }
}
