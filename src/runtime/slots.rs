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
    pub(crate) fn try_insert(&mut self, value: T) -> Result<K, T> {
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
            return Ok(key);
        }

        let Some(slot) = slot_number(
            self.slots
                .len(),
        ) else {
            return Err(value);
        };
        if self
            .slots
            .try_reserve(1)
            .is_err()
        {
            return Err(value);
        }
        let key = K::from_parts(slot, 1).expect("slot identities are nonzero");
        self.slots
            .push(Slot {
                generation: 1,
                value: Some(value),
            });
        Ok(key)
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

    pub(crate) fn len(&self) -> usize {
        self.slots
            .iter()
            .filter(|slot| {
                slot.value
                    .is_some()
            })
            .count()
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

    #[cfg(test)]
    pub(crate) fn set_generation_for_test(&mut self, slot: u32, generation: u32) -> bool {
        let Some(slot) = slot
            .checked_sub(1)
            .and_then(|index| usize::try_from(index).ok())
            .and_then(|index| {
                self.slots
                    .get_mut(index)
            })
        else {
            return false;
        };
        slot.generation = generation;
        true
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
    pub(super) fn reserve(&mut self, value: T) -> Result<ResourceId, ()> {
        self.try_reserve(value)
            .map_err(drop)
    }

    pub(super) fn try_reserve(&mut self, value: T) -> Result<ResourceId, T> {
        self.slots
            .try_insert(value)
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

    pub(super) fn len(&self) -> usize {
        self.slots
            .len()
    }

    #[cfg(any(test, soma_internal_resource_probe))]
    pub(super) fn values(&self) -> impl Iterator<Item = &T> {
        self.slots
            .values()
    }

    #[cfg(test)]
    fn set_generation_for_test(&mut self, slot: u32, generation: u32) -> bool {
        self.slots
            .set_generation_for_test(slot, generation)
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

    fn reserve_resource(slots: &mut ResourceSlots<&'static str>, value: &'static str) -> ResourceId {
        slots
            .reserve(value)
            .expect("resource reservation failed")
    }

    #[test]
    fn resource_slots_reject_stale_ids_after_reuse() {
        let mut slots = ResourceSlots::default();
        let first = reserve_resource(&mut slots, "first");
        assert_eq!(slots.len(), 1);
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
        assert!(slots.set_generation_for_test(first.slot(), u32::MAX - 1));

        let last = reserve_resource(&mut slots, "last");
        assert_eq!(last.slot(), first.slot());
        assert_eq!(last.generation(), u32::MAX);
        assert_eq!(slots.take(last), Some("last"));

        let next = reserve_resource(&mut slots, "next");
        assert_eq!(next.slot(), 2);
        assert_eq!(next.generation(), 1);
        assert_eq!(slots.get(last), None);
    }
}
