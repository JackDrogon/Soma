use std::marker::PhantomData;

use super::{EventToken, identity::ResourceId};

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
        self.try_insert_with(value, || Ok(()))
    }

    pub(crate) fn try_insert_with(
        &mut self,
        value: T,
        before_new_slot: impl FnOnce() -> Result<(), ()>,
    ) -> Result<K, T> {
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

        let Some(slot) = slot_number(self.slots.len()) else {
            return Err(value);
        };
        if before_new_slot().is_err() || self.slots.try_reserve(1).is_err() {
            return Err(value);
        }
        let key = K::from_parts(slot, 1).expect("slot identities are nonzero");
        self.slots.push(Slot {
            generation: 1,
            value: Some(value),
        });
        Ok(key)
    }

    pub(crate) fn get(&self, key: K) -> Option<&T> {
        let slot = self.slots.get(slot_index(key)?)?;
        (slot.generation == key.generation())
            .then_some(slot.value.as_ref())
            .flatten()
    }

    pub(crate) fn get_mut(&mut self, key: K) -> Option<&mut T> {
        let slot = self.slots.get_mut(slot_index(key)?)?;
        (slot.generation == key.generation())
            .then_some(slot.value.as_mut())
            .flatten()
    }

    pub(crate) fn replace(&mut self, key: K, value: T) -> bool {
        let Some(slot) = slot_index(key).and_then(|index| self.slots.get_mut(index)) else {
            return false;
        };
        if slot.generation != key.generation() || slot.value.is_none() {
            return false;
        }
        slot.value = Some(value);
        true
    }

    pub(crate) fn remove(&mut self, key: K) -> Option<T> {
        let slot = self.slots.get_mut(slot_index(key)?)?;
        if slot.generation != key.generation() {
            return None;
        }
        slot.value.take()
    }

    pub(crate) fn remove_next(&mut self) -> Option<T> {
        self.slots.iter_mut().find_map(|slot| slot.value.take())
    }

    pub(crate) fn len(&self) -> usize {
        self.slots
            .iter()
            .filter(|slot| slot.value.is_some())
            .count()
    }

    pub(crate) fn keys(&self) -> impl Iterator<Item = K> + '_ {
        self.slots.iter().enumerate().filter_map(|(index, slot)| {
            slot.value.as_ref()?;
            K::from_parts(slot_number(index)?, slot.generation)
        })
    }

    pub(crate) fn values(&self) -> impl Iterator<Item = &T> {
        self.slots.iter().filter_map(|slot| slot.value.as_ref())
    }

    pub(crate) fn values_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.slots.iter_mut().filter_map(|slot| slot.value.as_mut())
    }

    pub(crate) fn will_add_slot(&self) -> bool {
        self.reusable_slot_index().is_none()
    }

    fn reusable_slot_index(&self) -> Option<usize> {
        self.slots
            .iter()
            .position(|slot| slot.value.is_none() && slot.generation != u32::MAX)
    }

    #[cfg(test)]
    pub(crate) fn generations(&self) -> impl Iterator<Item = u32> + '_ {
        self.slots.iter().map(|slot| slot.generation)
    }

    #[cfg(test)]
    pub(crate) fn set_generation_for_test(&mut self, slot: u32, generation: u32) -> bool {
        let Some(slot) = slot
            .checked_sub(1)
            .and_then(|index| usize::try_from(index).ok())
            .and_then(|index| self.slots.get_mut(index))
        else {
            return false;
        };
        slot.generation = generation;
        true
    }

    #[cfg(test)]
    pub(crate) fn reserve_physical_for_test(&mut self, additional: usize) -> bool {
        self.slots.try_reserve(additional).is_ok()
    }
}

fn slot_index<K: GenerationalKey>(key: K) -> Option<usize> {
    usize::try_from(key.slot().checked_sub(1)?).ok()
}

fn slot_number(index: usize) -> Option<u32> {
    u32::try_from(index).ok()?.checked_add(1)
}

pub(super) struct TokenSlots<T> {
    slots: GenerationalSlots<EventToken, T>,
}

pub(super) struct ResourceSlots<T> {
    slots: GenerationalSlots<ResourceId, T>,
}

impl<T> Default for TokenSlots<T> {
    fn default() -> Self {
        Self {
            slots: GenerationalSlots::default(),
        }
    }
}

impl<T> Default for ResourceSlots<T> {
    fn default() -> Self {
        Self {
            slots: GenerationalSlots::default(),
        }
    }
}

impl<T> TokenSlots<T> {
    pub(super) fn reserve_with(
        &mut self,
        value: T,
        before_new_slot: impl FnOnce() -> Result<(), ()>,
    ) -> Result<EventToken, ()> {
        self.slots
            .try_insert_with(value, before_new_slot)
            .map_err(drop)
    }

    pub(super) fn get(&self, token: EventToken) -> Option<&T> {
        self.slots.get(token)
    }

    pub(super) fn get_mut(&mut self, token: EventToken) -> Option<&mut T> {
        self.slots.get_mut(token)
    }

    pub(super) fn replace(&mut self, token: EventToken, value: T) -> bool {
        self.slots.replace(token, value)
    }

    pub(super) fn take(&mut self, token: EventToken) -> Option<T> {
        self.slots.remove(token)
    }

    pub(super) fn take_next(&mut self) -> Option<T> {
        self.slots.remove_next()
    }

    pub(super) fn len(&self) -> usize {
        self.slots.len()
    }

    pub(super) fn tokens(&self) -> impl Iterator<Item = EventToken> + '_ {
        self.slots.keys()
    }

    pub(super) fn values_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.slots.values_mut()
    }

    pub(super) fn will_add_slot(&self) -> bool {
        self.slots.will_add_slot()
    }

    #[cfg(any(test, soma_internal_resource_probe))]
    pub(super) fn values(&self) -> impl Iterator<Item = &T> {
        self.slots.values()
    }

    #[cfg(test)]
    pub(super) fn generations(&self) -> impl Iterator<Item = u32> + '_ {
        self.slots.generations()
    }

    #[cfg(test)]
    pub(super) fn set_generation_for_test(&mut self, slot: u32, generation: u32) -> bool {
        self.slots.set_generation_for_test(slot, generation)
    }

    #[cfg(test)]
    fn reserve_physical_for_test(&mut self, additional: usize) -> bool {
        self.slots.reserve_physical_for_test(additional)
    }
}

impl<T> ResourceSlots<T> {
    pub(super) fn reserve(&mut self, value: T) -> Result<ResourceId, ()> {
        self.try_reserve(value).map_err(drop)
    }

    pub(super) fn try_reserve(&mut self, value: T) -> Result<ResourceId, T> {
        self.slots.try_insert(value)
    }

    pub(super) fn get(&self, id: ResourceId) -> Option<&T> {
        self.slots.get(id)
    }

    pub(super) fn get_mut(&mut self, id: ResourceId) -> Option<&mut T> {
        self.slots.get_mut(id)
    }

    pub(super) fn take(&mut self, id: ResourceId) -> Option<T> {
        self.slots.remove(id)
    }

    pub(super) fn len(&self) -> usize {
        self.slots.len()
    }

    #[cfg(any(test, soma_internal_resource_probe))]
    pub(super) fn values(&self) -> impl Iterator<Item = &T> {
        self.slots.values()
    }

    #[cfg(test)]
    fn set_generation_for_test(&mut self, slot: u32, generation: u32) -> bool {
        self.slots.set_generation_for_test(slot, generation)
    }
}

impl GenerationalKey for EventToken {
    fn from_parts(slot: u32, generation: u32) -> Option<Self> {
        (slot != 0 && generation != 0).then_some(Self { slot, generation })
    }

    fn slot(self) -> u32 {
        self.slot
    }

    fn generation(self) -> u32 {
        self.generation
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
    use std::cell::Cell;
    use std::mem::size_of;

    use super::*;

    fn reserve(slots: &mut TokenSlots<&'static str>, value: &'static str) -> EventToken {
        slots
            .reserve_with(value, || Ok(()))
            .expect("slot reservation failed")
    }

    fn reserve_resource(
        slots: &mut ResourceSlots<&'static str>,
        value: &'static str,
    ) -> ResourceId {
        slots.reserve(value).expect("resource reservation failed")
    }

    #[test]
    fn identities_reuse_first_vacancy_and_reject_stale_tokens() {
        assert_eq!(size_of::<EventToken>(), 8);
        let mut slots = TokenSlots::default();
        let first = reserve(&mut slots, "first");
        let second = reserve(&mut slots, "second");
        let third = reserve(&mut slots, "third");
        assert_eq!((first.slot, second.slot, third.slot), (1, 2, 3));
        assert_eq!(slots.take(second), Some("second"));
        assert_eq!(slots.take(first), Some("first"));

        let reused_first = reserve(&mut slots, "reused-first");
        let reused_second = reserve(&mut slots, "reused-second");
        assert_eq!(reused_first.slot, first.slot);
        assert_eq!(reused_second.slot, second.slot);
        assert_eq!(reused_first.generation, first.generation + 1);
        assert_eq!(reused_second.generation, second.generation + 1);
        assert_eq!(slots.get(first), None);
        assert_eq!(slots.take(second), None);
        assert_eq!(slots.get(reused_first), Some(&"reused-first"));
        assert_eq!(slots.get(reused_second), Some(&"reused-second"));
        assert_eq!(
            slots.get(EventToken {
                slot: 0,
                generation: 1
            }),
            None
        );
    }

    #[test]
    fn maximum_generation_permanently_retires_a_vacant_slot() {
        let mut slots = TokenSlots::default();
        let first = reserve(&mut slots, "first");
        assert_eq!(slots.take(first), Some("first"));
        assert!(slots.set_generation_for_test(first.slot, u32::MAX - 1));

        let last = reserve(&mut slots, "last");
        assert_eq!(
            last,
            EventToken {
                slot: 1,
                generation: u32::MAX
            }
        );
        assert_eq!(slots.take(last), Some("last"));
        let next = reserve(&mut slots, "next");
        assert_eq!(
            next,
            EventToken {
                slot: 2,
                generation: 1
            }
        );
    }

    #[test]
    fn new_slot_hook_is_lazy_and_failure_does_not_consume_identity() {
        let mut slots = TokenSlots::default();
        let hook_calls = Cell::new(0);
        let first = slots
            .reserve_with("first", || {
                hook_calls.set(hook_calls.get() + 1);
                Ok(())
            })
            .expect("first reservation failed");
        assert_eq!(hook_calls.get(), 1);
        assert_eq!(slots.take(first), Some("first"));

        let reused = slots
            .reserve_with("reused", || {
                hook_calls.set(hook_calls.get() + 1);
                Err(())
            })
            .expect("vacant slot did not bypass the new-slot hook");
        assert_eq!(
            reused,
            EventToken {
                slot: 1,
                generation: 2
            }
        );
        assert_eq!(hook_calls.get(), 1);

        assert!(slots.reserve_physical_for_test(1));
        let generations = slots.generations().collect::<Vec<_>>();
        assert_eq!(
            slots.reserve_with("failed", || {
                hook_calls.set(hook_calls.get() + 1);
                Err(())
            }),
            Err(())
        );
        assert_eq!(hook_calls.get(), 2);
        assert_eq!(slots.generations().collect::<Vec<_>>(), generations);
        assert_eq!(slots.values().copied().collect::<Vec<_>>(), ["reused"]);

        let second = reserve(&mut slots, "second");
        assert_eq!(
            second,
            EventToken {
                slot: 2,
                generation: 1
            }
        );
    }

    #[test]
    fn draining_preserves_slot_order_and_generation_history() {
        let mut slots = TokenSlots::default();
        let first = reserve(&mut slots, "first");
        let second = reserve(&mut slots, "second");
        let generations = slots.generations().collect::<Vec<_>>();

        assert_eq!(slots.take_next(), Some("first"));
        assert_eq!(slots.take_next(), Some("second"));
        assert_eq!(slots.take_next(), None);
        assert_eq!(slots.generations().collect::<Vec<_>>(), generations);
        assert_eq!(slots.get(first), None);
        assert_eq!(slots.get(second), None);
    }

    #[test]
    fn resource_slots_reject_stale_ids_after_reuse() {
        let mut slots = ResourceSlots::default();
        let first = reserve_resource(&mut slots, "first");
        assert_eq!(slots.len(), 1);
        assert_eq!(slots.get(first), Some(&"first"));
        *slots.get_mut(first).expect("resource disappeared") = "updated";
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
