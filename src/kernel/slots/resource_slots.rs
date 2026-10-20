use super::GenerationalSlots;
use crate::kernel::identity::ResourceId;

/// Resource-specific slot owner; taking a value retires its identity without closing it here.
pub struct ResourceSlots<T> {
    slots: GenerationalSlots<ResourceId, T>,
}

impl<T> Default for ResourceSlots<T> {
    /// Creates an empty resource table without issuing an identity.
    fn default() -> Self {
        Self {
            slots: GenerationalSlots::default(),
        }
    }
}

impl<T> ResourceSlots<T> {
    /// Takes a resource value under a fresh identity; reusing storage advances its generation.
    ///
    /// # Panics
    /// Panics if the slot count cannot be represented by a nonzero `u32`.
    pub fn reserve(&mut self, value: T) -> ResourceId {
        self.slots
            .insert(value)
    }

    /// Borrows a live matching incarnation; stale or removed identities yield `None`.
    pub fn get(&self, id: ResourceId) -> Option<&T> {
        self.slots
            .get(id)
    }

    /// Exclusively borrows a live matching incarnation without changing its identity.
    pub fn get_mut(&mut self, id: ResourceId) -> Option<&mut T> {
        self.slots
            .get_mut(id)
    }

    /// Transfers the value out and retires its identity without closing the resource here.
    pub fn take(&mut self, id: ResourceId) -> Option<T> {
        self.slots
            .remove(id)
    }

    /// Whether an issued identity has been removed, including after its storage was reused.
    pub fn is_removed(&self, id: ResourceId) -> bool {
        self.slots
            .is_removed(id)
    }
}

#[cfg(test)]
mod tests {
    use super::{ResourceId, ResourceSlots};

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
            .slots_mut()[usize::try_from(first.slot() - 1).unwrap()];
        exhausted.set_generation(u32::MAX - 1);
        assert_eq!(exhausted.generation(), u32::MAX - 1);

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
