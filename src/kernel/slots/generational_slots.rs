use std::marker::PhantomData;

use super::GenerationalKey;

/// One storage position retaining its last generation even after the value is removed.
pub(crate) struct Slot<T> {
    generation: u32,
    value: Option<T>,
}

#[cfg(test)]
impl<T> Slot<T> {
    /// Returns the last generation issued for this storage position.
    pub(crate) fn generation(&self) -> u32 {
        self.generation
    }

    /// Replaces the retained generation without changing the stored value.
    pub(crate) fn set_generation(&mut self, generation: u32) {
        self.generation = generation;
    }
}

/// Owns values under generational keys and rejects stale keys after reuse.
/// Empty slots with exhausted generations are retired permanently; iteration follows slot order.
pub struct GenerationalSlots<K, T> {
    slots: Vec<Slot<T>>,
    key: PhantomData<fn() -> K>,
}

impl<K, T> Default for GenerationalSlots<K, T> {
    /// Starts with no issued identities or allocated slots.
    fn default() -> Self {
        Self {
            slots: Vec::new(),
            key: PhantomData,
        }
    }
}

impl<K: GenerationalKey, T> GenerationalSlots<K, T> {
    /// Mutably borrows storage slots, including empty slots retaining their last generation.
    #[cfg(test)]
    pub(crate) fn slots_mut(&mut self) -> &mut Vec<Slot<T>> {
        &mut self.slots
    }

    /// Stores `value` under a fresh key. Slot numbers are u32: memory runs out long before four billion values
    /// are alive at once, so a new slot number always exists.
    pub fn insert(&mut self, value: T) -> K {
        if let Some(index) = self.reusable_slot_index() {
            let slot = &mut self.slots[index];
            let generation = slot
                .generation
                .checked_add(1)
                .expect("reusable generations cannot be exhausted");
            let key = K::from_parts(
                slot_number(index).expect("existing slots have representable indices"),
                generation,
            )
            .expect("slot identities are nonzero");
            slot.generation = generation;
            slot.value = Some(value);
            return key;
        }

        let slot = slot_number(
            self.slots
                .len(),
        )
        .expect("live values fit in u32 slot numbers");
        let key = K::from_parts(slot, 1).expect("slot identities are nonzero");
        self.slots
            .push(Slot {
                generation: 1,
                value: Some(value),
            });
        key
    }

    /// Borrows a live value only when both slot and generation match; stale or empty keys yield `None`.
    pub fn get(&self, key: K) -> Option<&T> {
        let slot = self
            .slots
            .get(slot_index(key)?)?;
        (slot.generation == key.generation())
            .then_some(
                slot.value
                    .as_ref(),
            )
            .flatten()
    }

    /// Exclusively borrows a live matching generation; stale, missing or removed values yield `None`.
    pub fn get_mut(&mut self, key: K) -> Option<&mut T> {
        let slot = self
            .slots
            .get_mut(slot_index(key)?)?;
        (slot.generation == key.generation())
            .then_some(
                slot.value
                    .as_mut(),
            )
            .flatten()
    }

    /// Transfers a matching live value out, leaving its generation for reuse; other keys yield `None`.
    pub fn remove(&mut self, key: K) -> Option<T> {
        let slot = self
            .slots
            .get_mut(slot_index(key)?)?;
        if slot.generation != key.generation() {
            return None;
        }
        slot.value
            .take()
    }

    /// Whether `key` was issued and its value has since been removed, whether
    /// or not the slot has been reused.
    pub(crate) fn is_removed(&self, key: K) -> bool {
        slot_index(key)
            .and_then(|index| {
                self.slots
                    .get(index)
            })
            .is_some_and(|slot| {
                slot.generation > key.generation()
                    || (slot.generation == key.generation()
                        && slot
                            .value
                            .is_none())
            })
    }

    /// Visits occupied slots in storage order, reconstructing only their current identities.
    pub(crate) fn keys(&self) -> impl Iterator<Item = K> + '_ {
        self.slots
            .iter()
            .enumerate()
            .filter_map(|(index, slot)| {
                slot.value
                    .as_ref()?;
                K::from_parts(slot_number(index)?, slot.generation)
            })
    }

    /// Borrows occupied values in slot order, skipping removed storage.
    pub(crate) fn values(&self) -> impl Iterator<Item = &T> {
        self.slots
            .iter()
            .filter_map(|slot| {
                slot.value
                    .as_ref()
            })
    }

    /// Exclusively visits occupied values in slot order without changing their identities.
    pub(crate) fn values_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.slots
            .iter_mut()
            .filter_map(|slot| {
                slot.value
                    .as_mut()
            })
    }

    /// Selects the first empty slot whose generation can advance; exhausted slots are never reused.
    fn reusable_slot_index(&self) -> Option<usize> {
        self.slots
            .iter()
            .position(|slot| {
                slot.value
                    .is_none()
                    && slot.generation != u32::MAX
            })
    }
}

/// Converts a one-based key position to a vector index, rejecting zero or an unrepresentable index.
fn slot_index<K: GenerationalKey>(key: K) -> Option<usize> {
    usize::try_from(
        key.slot()
            .checked_sub(1)?,
    )
    .ok()
}

/// Converts a vector index to a nonzero slot number, rejecting exhausted numbering space.
fn slot_number(index: usize) -> Option<u32> {
    u32::try_from(index)
        .ok()?
        .checked_add(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::identity::ResourceId;

    mod growth {
        use super::*;

        /// Given many live slots, when one is reused after growth, then every other key retains its value.
        #[test]
        fn growing_and_reusing_preserves_other_keys() {
            // Given
            let mut slots = GenerationalSlots::<ResourceId, usize>::default();
            let keys: Vec<_> = (0..128)
                .map(|value| slots.insert(value))
                .collect();

            // When
            assert_eq!(slots.remove(keys[17]), Some(17));
            let replacement = slots.insert(999);

            // Then
            assert_eq!(replacement.slot(), keys[17].slot());
            assert_eq!(slots.get(keys[17]), None);
            assert_eq!(slots.get(replacement), Some(&999));
            for (value, key) in keys
                .into_iter()
                .enumerate()
                .filter(|(value, _)| *value != 17)
            {
                assert_eq!(slots.get(key), Some(&value));
            }
        }
    }
}
