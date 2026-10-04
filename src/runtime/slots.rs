use std::marker::PhantomData;

use super::identity::ResourceId;

pub(crate) trait GenerationalKey: Copy {
    fn from_parts(slot: u32, generation: u32) -> Option<Self>;
    fn slot(self) -> u32;
    fn generation(self) -> u32;
}

struct Slot<T> {
    generation: u32,
    value: Option<T>,
}

pub(crate) struct GenerationalSlots<K, T> {
    slots: Vec<Slot<T>>,
    key: PhantomData<fn() -> K>,
}

impl<K, T> Default for GenerationalSlots<K, T> {
    fn default() -> Self {
        Self {
            slots: Vec::new(),
            key: PhantomData,
        }
    }
}

impl<K: GenerationalKey, T> GenerationalSlots<K, T> {
    /// Stores `value` under a fresh key. Slot numbers are u32: memory runs out long before four billion values
    /// are alive at once, so a new slot number always exists.
    pub(crate) fn insert(&mut self, value: T) -> K {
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

    pub(crate) fn get(&self, key: K) -> Option<&T> {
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

    pub(crate) fn get_mut(&mut self, key: K) -> Option<&mut T> {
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

    pub(crate) fn remove(&mut self, key: K) -> Option<T> {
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

    pub(crate) fn values(&self) -> impl Iterator<Item = &T> {
        self.slots
            .iter()
            .filter_map(|slot| {
                slot.value
                    .as_ref()
            })
    }

    pub(crate) fn values_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.slots
            .iter_mut()
            .filter_map(|slot| {
                slot.value
                    .as_mut()
            })
    }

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

fn slot_index<K: GenerationalKey>(key: K) -> Option<usize> {
    usize::try_from(
        key.slot()
            .checked_sub(1)?,
    )
    .ok()
}

fn slot_number(index: usize) -> Option<u32> {
    u32::try_from(index)
        .ok()?
        .checked_add(1)
}

pub(super) struct ResourceSlots<T> {
    slots: GenerationalSlots<ResourceId, T>,
}

impl<T> Default for ResourceSlots<T> {
    fn default() -> Self {
        Self {
            slots: GenerationalSlots::default(),
        }
    }
}

impl<T> ResourceSlots<T> {
    pub(super) fn reserve(&mut self, value: T) -> ResourceId {
        self.slots
            .insert(value)
    }

    pub(super) fn get(&self, id: ResourceId) -> Option<&T> {
        self.slots
            .get(id)
    }

    pub(super) fn get_mut(&mut self, id: ResourceId) -> Option<&mut T> {
        self.slots
            .get_mut(id)
    }

    pub(super) fn take(&mut self, id: ResourceId) -> Option<T> {
        self.slots
            .remove(id)
    }

    pub(super) fn is_removed(&self, id: ResourceId) -> bool {
        self.slots
            .is_removed(id)
    }
}

impl GenerationalKey for ResourceId {
    fn from_parts(slot: u32, generation: u32) -> Option<Self> {
        Self::new(slot, generation)
    }

    fn slot(self) -> u32 {
        self.slot()
    }

    fn generation(self) -> u32 {
        self.generation()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    fn reserve_resource(slots: &mut ResourceSlots<&'static str>, value: &'static str) -> ResourceId {
        slots.reserve(value)
    }

    #[test]
    fn resource_slots_reject_stale_ids_after_reuse() {
        let mut slots = ResourceSlots::default();
        let first = reserve_resource(&mut slots, "first");
        assert_eq!(
            slots
                .slots
                .values()
                .count(),
            1
        );
        assert_eq!(slots.get(first), Some(&"first"));
        *slots
            .get_mut(first)
            .expect("resource disappeared") = "updated";
        assert_eq!(slots.take(first), Some("updated"));

        let reused = reserve_resource(&mut slots, "reused");
        assert_eq!(reused.slot(), first.slot());
        assert_eq!(reused.generation(), first.generation() + 1);
        assert_eq!(slots.get(first), None);
        assert_eq!(slots.get(reused), Some(&"reused"));
    }

    #[test]
    fn resource_slots_retire_exhausted_generations_without_wrap() {
        let mut slots = ResourceSlots::default();
        let first = reserve_resource(&mut slots, "first");
        assert_eq!(slots.take(first), Some("first"));
        let exhausted = &mut slots
            .slots
            .slots[usize::try_from(first.slot() - 1).unwrap()];
        exhausted.generation = u32::MAX - 1;
        assert_eq!(exhausted.generation, u32::MAX - 1);

        let last = reserve_resource(&mut slots, "last");
        assert_eq!(last.slot(), first.slot());
        assert_eq!(last.generation(), u32::MAX);
        assert_eq!(slots.take(last), Some("last"));

        let next = reserve_resource(&mut slots, "next");
        assert_eq!(next.slot(), 2);
        assert_eq!(next.generation(), 1);
        assert_eq!(slots.get(last), None);
        assert_eq!(slots.get(next), Some(&"next"), "retiring an exhausted slot lost its replacement");
    }
}
