//! Values attached to generational identities without issuing keys or retaining issuer storage.

use std::marker::PhantomData;

use crate::key::{Key, KeyData};

/// A registration conflict that leaves the previously attached value untouched.
///
/// # Examples
///
/// ```
/// use soma_slots::companion_slots::{CompanionError, CompanionSlots};
/// use soma_slots::key_type;
/// use soma_slots::slot_map::SlotMap;
/// key_type! { struct ItemKey; }
/// let mut issuer = SlotMap::<ItemKey, _>::new();
/// let key = issuer.insert(());
/// let mut companions = CompanionSlots::default();
/// companions
///     .register(key, 10)
///     .unwrap();
/// assert_eq!(companions.register(key, 20), Err(CompanionError::AlreadyRegistered));
/// assert_eq!(companions.get(key), Some(&10));
/// ```
#[derive(Debug, PartialEq, Eq)]
pub enum CompanionError {
    /// The same slot and generation already have an attached value.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_slots::companion_slots::{CompanionError, CompanionSlots};
    /// use soma_slots::key_type;
    /// use soma_slots::slot_map::SlotMap;
    /// key_type! { struct ItemKey; }
    /// let mut issuer = SlotMap::<ItemKey, _>::new();
    /// let key = issuer.insert(());
    /// let mut companions = CompanionSlots::default();
    /// companions
    ///     .register(key, 10)
    ///     .unwrap();
    /// assert_eq!(companions.register(key, 20), Err(CompanionError::AlreadyRegistered));
    /// ```
    AlreadyRegistered,
    /// Another generation occupies the slot and must be taken before registration.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_slots::companion_slots::{CompanionError, CompanionSlots};
    /// use soma_slots::key_type;
    /// use soma_slots::slot_map::SlotMap;
    /// key_type! { struct ItemKey; }
    /// let mut issuer = SlotMap::<ItemKey, _>::new();
    /// let old = issuer.insert(());
    /// let mut companions = CompanionSlots::default();
    /// companions
    ///     .register(old, 10)
    ///     .unwrap();
    /// issuer.remove(old);
    /// let new = issuer.insert(());
    /// assert_eq!(companions.register(new, 20), Err(CompanionError::StaleOccupant));
    /// assert_eq!(companions.take(old), Some(10));
    /// companions
    ///     .register(new, 20)
    ///     .unwrap();
    /// ```
    StaleOccupant,
}

/// Values attached to identities issued by another slot map (the issuer).
///
/// This storage neither issues keys nor retains the issuer's values. Issuer removal does not remove a
/// companion: callers must explicitly [`take`](Self::take) it before registering a reused slot's generation.
/// Use keys from one issuer only; keys do not distinguish different maps of the same key type.
///
/// # Examples
///
/// ```
/// use soma_slots::companion_slots::CompanionSlots;
/// use soma_slots::key_type;
/// use soma_slots::slot_map::SlotMap;
/// key_type! { struct ItemKey; }
/// let mut issuer = SlotMap::<ItemKey, _>::new();
/// let key = issuer.insert("item");
/// let mut companions = CompanionSlots::default();
/// companions
///     .register(key, "metadata")
///     .unwrap();
/// issuer.remove(key);
/// assert_eq!(companions.take(key), Some("metadata"));
/// ```
pub struct CompanionSlots<K, T> {
    // Retaining issued data avoids reconstructing slot numbers during iteration.
    slots: Vec<Option<(KeyData, T)>>,
    key: PhantomData<fn() -> K>,
}

impl<K: Key, T> Default for CompanionSlots<K, T> {
    /// Creates empty companion storage without allocating slots or issuing identities.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_slots::companion_slots::CompanionSlots;
    /// use soma_slots::key_type;
    /// use soma_slots::slot_map::SlotMap;
    /// key_type! { struct ItemKey; }
    /// let mut issuer = SlotMap::<ItemKey, _>::new();
    /// let key = issuer.insert(());
    /// let companions = CompanionSlots::<ItemKey, i32>::default();
    /// assert_eq!(companions.get(key), None);
    /// ```
    fn default() -> Self {
        Self {
            slots: Vec::new(),
            key: PhantomData,
        }
    }
}

impl<K: Key, T> CompanionSlots<K, T> {
    /// Attaches `value` to an issued key, growing storage on first use of a slot.
    ///
    /// # Errors
    ///
    /// Returns [`CompanionError::AlreadyRegistered`] for an occupied matching generation or
    /// [`CompanionError::StaleOccupant`] for any other occupied generation. Both leave the existing value
    /// untouched; the rejected `value` is dropped.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_slots::companion_slots::CompanionSlots;
    /// use soma_slots::key_type;
    /// use soma_slots::slot_map::SlotMap;
    /// key_type! { struct ItemKey; }
    /// let mut issuer = SlotMap::<ItemKey, _>::new();
    /// let key = issuer.insert(());
    /// let mut companions = CompanionSlots::default();
    /// companions
    ///     .register(key, 10)
    ///     .unwrap();
    /// assert_eq!(companions.get(key), Some(&10));
    /// ```
    pub fn register(&mut self, key: K, value: T) -> Result<(), CompanionError> {
        let data = key.data();
        let index = data.index();
        if self
            .slots
            .len()
            <= index
        {
            self.slots
                .resize_with(index + 1, || None);
        }

        match &self.slots[index] {
            Some((occupant, _)) if *occupant == data => return Err(CompanionError::AlreadyRegistered),
            Some(_) => return Err(CompanionError::StaleOccupant),
            None => {}
        }
        self.slots[index] = Some((data, value));
        Ok(())
    }

    /// Borrows an attached value only when slot and generation match; missing or empty slots yield `None`.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_slots::companion_slots::CompanionSlots;
    /// use soma_slots::key_type;
    /// use soma_slots::slot_map::SlotMap;
    /// key_type! { struct ItemKey; }
    /// let mut issuer = SlotMap::<ItemKey, _>::new();
    /// let key = issuer.insert(());
    /// let mut companions = CompanionSlots::default();
    /// assert_eq!(companions.get(key), None);
    /// companions
    ///     .register(key, 10)
    ///     .unwrap();
    /// assert_eq!(companions.get(key), Some(&10));
    /// ```
    pub fn get(&self, key: K) -> Option<&T> {
        let data = key.data();
        let (occupant, value) = self
            .slots
            .get(data.index())?
            .as_ref()?;
        if *occupant != data {
            return None;
        }
        Some(value)
    }

    /// Exclusively borrows a matching value; stale, empty or missing slots yield `None`.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_slots::companion_slots::CompanionSlots;
    /// use soma_slots::key_type;
    /// use soma_slots::slot_map::SlotMap;
    /// key_type! { struct ItemKey; }
    /// let mut issuer = SlotMap::<ItemKey, _>::new();
    /// let key = issuer.insert(());
    /// let mut companions = CompanionSlots::default();
    /// companions
    ///     .register(key, 10)
    ///     .unwrap();
    /// *companions
    ///     .get_mut(key)
    ///     .unwrap() += 1;
    /// assert_eq!(companions.get(key), Some(&11));
    /// ```
    pub fn get_mut(&mut self, key: K) -> Option<&mut T> {
        let data = key.data();
        let (occupant, value) = self
            .slots
            .get_mut(data.index())?
            .as_mut()?;
        if *occupant != data {
            return None;
        }
        Some(value)
    }

    /// Borrows distinct attached values in ascending slot order, skipping empty slots.
    ///
    /// Returns their existing identities without issuing keys, retaining issuer values or allocating.
    /// Companions remain iterable even after the issuer removes their values.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_slots::companion_slots::CompanionSlots;
    /// use soma_slots::key_type;
    /// use soma_slots::slot_map::SlotMap;
    /// key_type! { struct ItemKey; }
    /// let mut issuer = SlotMap::<ItemKey, _>::new();
    /// let first = issuer.insert(());
    /// let second = issuer.insert(());
    /// let mut companions = CompanionSlots::default();
    /// companions
    ///     .register(second, 20)
    ///     .unwrap();
    /// companions
    ///     .register(first, 10)
    ///     .unwrap();
    /// let mut visited = Vec::new();
    /// for (key, value) in companions.iter_mut() {
    ///     visited.push(key);
    ///     *value += 1;
    /// }
    /// assert_eq!(visited, vec![first, second]);
    /// assert_eq!(companions.get(first), Some(&11));
    /// ```
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (K, &mut T)> {
        self.slots
            .iter_mut()
            .filter_map(|slot| {
                let (data, value) = slot.as_mut()?;
                Some((K::from(*data), value))
            })
    }

    /// Transfers a matching value out, leaving its slot empty without issuing or retiring any key.
    ///
    /// Stale, empty or missing slots yield `None` without changing the stored value.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_slots::companion_slots::CompanionSlots;
    /// use soma_slots::key_type;
    /// use soma_slots::slot_map::SlotMap;
    /// key_type! { struct ItemKey; }
    /// let mut issuer = SlotMap::<ItemKey, _>::new();
    /// let key = issuer.insert(());
    /// let mut companions = CompanionSlots::default();
    /// companions
    ///     .register(key, 10)
    ///     .unwrap();
    /// assert_eq!(companions.take(key), Some(10));
    /// assert_eq!(companions.take(key), None);
    /// companions
    ///     .register(key, 20)
    ///     .unwrap();
    /// ```
    pub fn take(&mut self, key: K) -> Option<T> {
        let data = key.data();
        let slot = self
            .slots
            .get_mut(data.index())?;
        let (occupant, _) = slot.as_ref()?;
        if *occupant != data {
            return None;
        }
        slot.take()
            .map(|(_, value)| value)
    }
}

#[cfg(test)]
mod tests {
    use super::{CompanionError, CompanionSlots};
    use crate::key::Key;
    use crate::slot_map::SlotMap;

    crate::key_type! { struct WindowKey; }

    /// Joint mutable borrows follow issuer slot order even when companions were registered in reverse order.
    #[test]
    fn mutable_iteration_keeps_issuer_slot_order_and_skips_taken_records() {
        let mut issuer = SlotMap::<WindowKey, i32>::default();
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
        let mut issuer = SlotMap::<WindowKey, ()>::new();
        let key = issuer.insert(());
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
        let mut issuer = SlotMap::<WindowKey, ()>::new();
        let first = issuer.insert(());
        issuer.remove(first);
        let second = issuer.insert(());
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
        let mut issuer = SlotMap::<WindowKey, ()>::new();
        let key = issuer.insert(());
        let mut companions = CompanionSlots::default();
        assert_eq!(companions.register(key, 10), Ok(()));

        assert_eq!(companions.register(key, 20), Err(CompanionError::AlreadyRegistered));
        assert_eq!(companions.get(key), Some(&10));
        assert_eq!(companions.take(key), Some(10));
    }

    /// Issuer slot reuse requires explicitly taking the old companion before attaching the new generation.
    #[test]
    fn issuer_slot_reuse_requires_taking_old_companion() {
        let mut issuer = SlotMap::<WindowKey, ()>::default();
        let mut companions = CompanionSlots::default();
        let first = issuer.insert(());
        assert_eq!(
            first
                .data()
                .slot(),
            1
        );
        assert_eq!(
            first
                .data()
                .generation(),
            1
        );
        assert_eq!(companions.register(first, 10), Ok(()));

        assert_eq!(issuer.remove(first), Some(()));
        let second = issuer.insert(());
        assert_eq!(
            second
                .data()
                .slot(),
            first
                .data()
                .slot()
        );
        assert_eq!(
            second
                .data()
                .generation(),
            2
        );
        assert_eq!(companions.register(second, 20), Err(CompanionError::StaleOccupant));
        assert_eq!(companions.take(first), Some(10));

        assert_eq!(companions.register(second, 20), Ok(()));
        assert_eq!(companions.get(second), Some(&20));
        assert_eq!(companions.get(first), None);
    }

    /// Growing to a later slot preserves earlier values and leaves skipped slots empty and usable.
    #[test]
    fn registering_later_slot_preserves_unrelated_slots() {
        let mut issuer = SlotMap::<WindowKey, ()>::new();
        let first = issuer.insert(());
        let second = issuer.insert(());
        let third = issuer.insert(());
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
