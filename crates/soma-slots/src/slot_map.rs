use std::cmp::{Ordering, Reverse};
use std::collections::BinaryHeap;
use std::marker::PhantomData;
use std::num::NonZeroU32;

use crate::key::{Key, KeyData};

/// One storage cell: the generation its current or next key carries, and the value while occupied.
struct Slot<V> {
    generation: NonZeroU32,
    value: Option<V>,
}

impl<V> Slot<V> {
    fn data(&self, index: usize) -> KeyData {
        let number = u32::try_from(index + 1).expect("slot count exceeds u32 numbering space");
        KeyData::new(NonZeroU32::new(number).expect("index + 1 is non-zero"), self.generation)
    }
}

/// Owns values under typed generational keys, rejecting stale keys after removal and reuse.
///
/// Insertion reuses the lowest free slot and advances its generation, or appends a slot at generation one.
/// A removed slot at generation `u32::MAX` is permanently retired. All iterators visit ascending slot order,
/// not key ordering. Keys are local to their issuing map, not globally unique across maps of the same type.
///
/// # Examples
///
/// ```
/// use soma_slots::key_type;
/// use soma_slots::slot_map::SlotMap;
/// key_type! { struct ItemKey; }
/// let mut items = SlotMap::<ItemKey, _>::new();
/// let old = items.insert("first");
/// assert_eq!(items.remove(old), Some("first"));
/// let new = items.insert("second");
/// assert_ne!(old, new);
/// assert_eq!(items.get(old), None);
/// assert_eq!(items.get(new), Some(&"second"));
/// ```
pub struct SlotMap<K: Key, V> {
    slots: Vec<Slot<V>>,
    free: BinaryHeap<Reverse<u32>>,
    len: usize,
    key: PhantomData<fn() -> K>,
}

impl<K: Key, V> Default for SlotMap<K, V> {
    /// Creates an empty map without allocating or issuing keys.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_slots::key_type;
    /// use soma_slots::slot_map::SlotMap;
    /// key_type! { struct ItemKey; }
    /// let items = SlotMap::<ItemKey, String>::default();
    /// assert!(items.is_empty());
    /// ```
    fn default() -> Self {
        Self::new()
    }
}

impl<K: Key, V> SlotMap<K, V> {
    /// Creates an empty map without allocating or issuing keys.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_slots::key_type;
    /// use soma_slots::slot_map::SlotMap;
    /// key_type! { struct ItemKey; }
    /// let items = SlotMap::<ItemKey, String>::new();
    /// assert_eq!(items.len(), 0);
    /// ```
    pub fn new() -> Self {
        Self {
            slots: Vec::new(),
            free: BinaryHeap::new(),
            len: 0,
            key: PhantomData,
        }
    }

    /// Stores `value` and returns its new identity, reusing the lowest free slot when possible.
    ///
    /// Reuse advances the slot's generation; appending starts at generation one. Exhausted generations are
    /// never reused. Selecting a free slot takes `O(log n)` time; appending is amortized `O(1)`.
    ///
    /// # Panics
    ///
    /// Panics if a new slot is needed and its one-based number no longer fits in `u32`.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_slots::key::Key;
    /// use soma_slots::key_type;
    /// use soma_slots::slot_map::SlotMap;
    /// key_type! { struct ItemKey; }
    /// let mut items = SlotMap::<ItemKey, _>::new();
    /// let old = items.insert("old");
    /// items.remove(old);
    /// let new = items.insert("new");
    /// assert_eq!(
    ///     new.data()
    ///         .slot(),
    ///     old.data()
    ///         .slot()
    /// );
    /// assert_eq!(
    ///     new.data()
    ///         .generation(),
    ///     old.data()
    ///         .generation()
    ///         + 1
    /// );
    /// ```
    pub fn insert(&mut self, value: V) -> K {
        if let Some(Reverse(index)) = self
            .free
            .pop()
        {
            let slot = &mut self.slots[index as usize];
            // Only removed slots whose generation can advance enter the free heap.
            slot.generation = NonZeroU32::new(
                slot.generation
                    .get()
                    + 1,
            )
            .expect("free slots have an advanceable generation");
            slot.value = Some(value);
            self.len += 1;
            return K::from(slot.data(index as usize));
        }

        let slot = Slot {
            generation: NonZeroU32::MIN,
            value: Some(value),
        };
        let key = K::from(
            slot.data(
                self.slots
                    .len(),
            ),
        );
        self.slots
            .push(slot);
        self.len += 1;
        key
    }

    /// Borrows a value if the slot is occupied by this generation; otherwise returns `None`.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_slots::key_type;
    /// use soma_slots::slot_map::SlotMap;
    /// key_type! { struct ItemKey; }
    /// let mut items = SlotMap::<ItemKey, _>::new();
    /// let key = items.insert(10);
    /// assert_eq!(items.get(key), Some(&10));
    /// items.remove(key);
    /// assert_eq!(items.get(key), None);
    /// ```
    pub fn get(&self, key: K) -> Option<&V> {
        self.issued_slot(key.data())?
            .value
            .as_ref()
    }

    /// Exclusively borrows a live matching value; stale, missing or removed keys return `None`.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_slots::key_type;
    /// use soma_slots::slot_map::SlotMap;
    /// key_type! { struct ItemKey; }
    /// let mut items = SlotMap::<ItemKey, _>::new();
    /// let key = items.insert(10);
    /// *items
    ///     .get_mut(key)
    ///     .unwrap() += 5;
    /// assert_eq!(items.get(key), Some(&15));
    /// ```
    pub fn get_mut(&mut self, key: K) -> Option<&mut V> {
        self.issued_slot_mut(key.data())?
            .value
            .as_mut()
    }

    /// Transfers a live matching value out; stale, missing or already removed keys return `None`.
    ///
    /// The generation is retained until reuse. A slot with an exhausted generation is retired instead of
    /// becoming reusable. No other value is affected.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_slots::key_type;
    /// use soma_slots::slot_map::SlotMap;
    /// key_type! { struct ItemKey; }
    /// let mut items = SlotMap::<ItemKey, _>::new();
    /// let key = items.insert("owned");
    /// assert_eq!(items.remove(key), Some("owned"));
    /// assert_eq!(items.remove(key), None);
    /// assert!(items.is_empty());
    /// ```
    pub fn remove(&mut self, key: K) -> Option<V> {
        let data = key.data();
        let slot = self.issued_slot_mut(data)?;
        let value = slot
            .value
            .take()?;
        // A slot whose generation cannot advance any further is retired instead of freed.
        let reusable = slot
            .generation
            .get()
            != u32::MAX;
        self.len -= 1;
        if reusable {
            self.free
                .push(Reverse(data.slot() - 1));
        }
        Some(value)
    }

    /// Returns whether `key` currently identifies an occupied slot at its matching generation.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_slots::key_type;
    /// use soma_slots::slot_map::SlotMap;
    /// key_type! { struct ItemKey; }
    /// let mut items = SlotMap::<ItemKey, _>::new();
    /// let key = items.insert(());
    /// assert!(items.contains_key(key));
    /// items.remove(key);
    /// assert!(!items.contains_key(key));
    /// ```
    pub fn contains_key(&self, key: K) -> bool {
        self.get(key)
            .is_some()
    }

    /// Returns whether this map issued `key` and its value has since been removed, even after slot reuse.
    ///
    /// Live keys, missing slots and generations newer than this map has issued return `false`. Like all key
    /// operations, this assumes keys come from this map: equal data from another map cannot be distinguished.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_slots::key_type;
    /// use soma_slots::slot_map::SlotMap;
    /// key_type! { struct ItemKey; }
    /// let mut items = SlotMap::<ItemKey, _>::new();
    /// let old = items.insert(());
    /// assert!(!items.is_removed(old));
    /// items.remove(old);
    /// assert!(items.is_removed(old));
    /// let new = items.insert(());
    /// assert!(items.is_removed(old));
    /// assert!(!items.is_removed(new));
    /// ```
    pub fn is_removed(&self, key: K) -> bool {
        let data = key.data();
        let Some(slot) = self
            .slots
            .get(data.index())
        else {
            return false;
        };
        // A newer generation means the key's value was removed before the slot was reused.
        match slot
            .generation
            .get()
            .cmp(&data.generation())
        {
            Ordering::Greater => true,
            Ordering::Equal => slot
                .value
                .is_none(),
            Ordering::Less => false,
        }
    }

    /// Returns the number of live values, excluding removed and retired slots, in constant time.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_slots::key_type;
    /// use soma_slots::slot_map::SlotMap;
    /// key_type! { struct ItemKey; }
    /// let mut items = SlotMap::<ItemKey, _>::new();
    /// let key = items.insert(());
    /// assert_eq!(items.len(), 1);
    /// items.remove(key);
    /// assert_eq!(items.len(), 0);
    /// ```
    pub fn len(&self) -> usize {
        self.len
    }

    /// Returns whether the map has no live values, even if removed or retired slots remain allocated.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_slots::key_type;
    /// use soma_slots::slot_map::SlotMap;
    /// key_type! { struct ItemKey; }
    /// let mut items = SlotMap::<ItemKey, _>::new();
    /// assert!(items.is_empty());
    /// let key = items.insert(());
    /// assert!(!items.is_empty());
    /// items.remove(key);
    /// assert!(items.is_empty());
    /// ```
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Visits live keys and borrowed values in ascending slot order, skipping empty slots.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_slots::key_type;
    /// use soma_slots::slot_map::SlotMap;
    /// key_type! { struct ItemKey; }
    /// let mut items = SlotMap::<ItemKey, _>::new();
    /// let first = items.insert(10);
    /// let second = items.insert(20);
    /// assert_eq!(
    ///     items
    ///         .iter()
    ///         .collect::<Vec<_>>(),
    ///     vec![(first, &10), (second, &20)]
    /// );
    /// ```
    pub fn iter(&self) -> impl Iterator<Item = (K, &V)> {
        self.slots
            .iter()
            .enumerate()
            .filter_map(|(index, slot)| {
                let value = slot
                    .value
                    .as_ref()?;
                Some((K::from(slot.data(index)), value))
            })
    }

    /// Visits live keys and distinct mutable values in ascending slot order, without changing identities.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_slots::key_type;
    /// use soma_slots::slot_map::SlotMap;
    /// key_type! { struct ItemKey; }
    /// let mut items = SlotMap::<ItemKey, _>::new();
    /// let key = items.insert(10);
    /// for (visited, value) in items.iter_mut() {
    ///     assert_eq!(visited, key);
    ///     *value += 1;
    /// }
    /// assert_eq!(items.get(key), Some(&11));
    /// ```
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (K, &mut V)> {
        self.slots
            .iter_mut()
            .enumerate()
            .filter_map(|(index, slot)| {
                let key = K::from(slot.data(index));
                let value = slot
                    .value
                    .as_mut()?;
                Some((key, value))
            })
    }

    /// Visits live keys in ascending slot order, not their generation-first [`Ord`] order.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_slots::key_type;
    /// use soma_slots::slot_map::SlotMap;
    /// key_type! { struct ItemKey; }
    /// let mut items = SlotMap::<ItemKey, _>::new();
    /// let first = items.insert(());
    /// let second = items.insert(());
    /// items.remove(first);
    /// let reused = items.insert(());
    /// assert_eq!(
    ///     items
    ///         .keys()
    ///         .collect::<Vec<_>>(),
    ///     vec![reused, second]
    /// );
    /// ```
    pub fn keys(&self) -> impl Iterator<Item = K> + '_ {
        self.iter()
            .map(|(key, _)| key)
    }

    /// Borrows live values in ascending slot order, skipping removed and retired slots.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_slots::key_type;
    /// use soma_slots::slot_map::SlotMap;
    /// key_type! { struct ItemKey; }
    /// let mut items = SlotMap::<ItemKey, _>::new();
    /// let removed = items.insert(10);
    /// items.insert(20);
    /// items.remove(removed);
    /// assert_eq!(
    ///     items
    ///         .values()
    ///         .copied()
    ///         .collect::<Vec<_>>(),
    ///     vec![20]
    /// );
    /// ```
    pub fn values(&self) -> impl Iterator<Item = &V> {
        self.slots
            .iter()
            .filter_map(|slot| {
                slot.value
                    .as_ref()
            })
    }

    /// Exclusively borrows live values in ascending slot order, without changing identities.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_slots::key_type;
    /// use soma_slots::slot_map::SlotMap;
    /// key_type! { struct ItemKey; }
    /// let mut items = SlotMap::<ItemKey, _>::new();
    /// let key = items.insert(10);
    /// for value in items.values_mut() {
    ///     *value *= 2;
    /// }
    /// assert_eq!(items.get(key), Some(&20));
    /// ```
    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut V> {
        self.slots
            .iter_mut()
            .filter_map(|slot| {
                slot.value
                    .as_mut()
            })
    }

    /// The slot `data` names, if it still carries that generation (occupied or just removed).
    fn issued_slot(&self, data: KeyData) -> Option<&Slot<V>> {
        self.slots
            .get(data.index())
            .filter(|slot| {
                slot.generation
                    .get()
                    == data.generation()
            })
    }

    /// Mutable twin of [`issued_slot`](Self::issued_slot).
    fn issued_slot_mut(&mut self, data: KeyData) -> Option<&mut Slot<V>> {
        self.slots
            .get_mut(data.index())
            .filter(|slot| {
                slot.generation
                    .get()
                    == data.generation()
            })
    }
}

#[cfg(test)]
mod tests {
    use std::{cell, rc};

    use super::*;

    crate::key_type! { struct FixtureKey; }

    #[test]
    fn reuse_advances_generation_and_rejects_stale_keys() {
        let mut slots = SlotMap::<FixtureKey, _>::new();
        let old = slots.insert("first");
        assert_eq!(slots.remove(old), Some("first"));
        assert_eq!(slots.remove(old), None);
        let new = slots.insert("second");
        assert_eq!(
            old.data()
                .slot(),
            new.data()
                .slot()
        );
        assert_eq!(
            new.data()
                .generation(),
            old.data()
                .generation()
                + 1
        );
        assert_eq!(slots.get(old), None);
        assert_eq!(slots.get_mut(old), None);
        assert_eq!(slots.remove(old), None);
        assert!(!slots.contains_key(old));
        assert!(slots.contains_key(new));
        assert_eq!(slots.get(new), Some(&"second"));
        assert_eq!(slots.len(), 1);
    }

    #[test]
    fn reuse_selects_lowest_free_slot_not_removal_order() {
        let mut slots = SlotMap::<FixtureKey, _>::new();
        let keys: Vec<_> = (0..5)
            .map(|value| slots.insert(value))
            .collect();
        assert_eq!(slots.remove(keys[3]), Some(3));
        assert_eq!(slots.remove(keys[1]), Some(1));
        assert_eq!(slots.remove(keys[0]), Some(0));
        for original in [keys[0], keys[1], keys[3]] {
            let reused = slots.insert(99);
            assert_eq!(
                reused
                    .data()
                    .slot(),
                original
                    .data()
                    .slot()
            );
            assert_eq!(
                reused
                    .data()
                    .generation(),
                2
            );
        }
        let appended = slots.insert(100);
        assert_eq!(
            appended
                .data()
                .slot(),
            6
        );
        assert_eq!(
            appended
                .data()
                .generation(),
            1
        );
    }

    #[test]
    fn retires_exhausted_generations_without_wrap() {
        let mut slots = SlotMap::<FixtureKey, _>::default();
        let first = slots.insert("first");
        assert_eq!(slots.remove(first), Some("first"));
        // Natural reuse would take ~2^32 cycles; set the retained generation one short of exhaustion directly.
        let exhausted = &mut slots.slots[first
            .data()
            .index()];
        exhausted.generation = NonZeroU32::new(u32::MAX - 1).unwrap();
        assert_eq!(
            exhausted
                .generation
                .get(),
            u32::MAX - 1
        );

        let last = slots.insert("last");
        assert_eq!(
            last.data()
                .slot(),
            first
                .data()
                .slot()
        );
        assert_eq!(
            last.data()
                .generation(),
            u32::MAX
        );
        assert_eq!(slots.remove(last), Some("last"));
        assert!(slots.is_removed(last));
        assert!(slots.is_empty());

        let next = slots.insert("next");
        assert_eq!(
            next.data()
                .slot(),
            2
        );
        assert_eq!(
            next.data()
                .generation(),
            1
        );
        assert_eq!(slots.get(last), None);
        assert_eq!(slots.get(next), Some(&"next"), "retiring an exhausted slot lost its replacement");
        assert_eq!(slots.len(), 1);
    }

    #[test]
    fn is_removed_distinguishes_live_removed_reused_and_never_issued() {
        let mut slots = SlotMap::<FixtureKey, _>::new();
        let old = slots.insert(());
        let future = FixtureKey::from(KeyData::from_parts(1, 3).unwrap());
        let missing = FixtureKey::from(KeyData::from_parts(2, 1).unwrap());
        assert!(!slots.is_removed(old));
        assert!(!slots.is_removed(future));
        assert!(!slots.is_removed(missing));
        assert_eq!(slots.get(missing), None);
        assert_eq!(slots.get_mut(future), None);
        assert_eq!(slots.remove(future), None);
        assert_eq!(slots.remove(missing), None);
        assert_eq!(slots.remove(old), Some(()));
        assert!(slots.is_removed(old));
        assert!(!slots.is_removed(future));
        let new = slots.insert(());
        assert!(slots.is_removed(old));
        assert!(!slots.is_removed(new));
        assert!(!slots.is_removed(future));
    }

    #[test]
    fn length_and_iterators_follow_slot_order_after_reuse() {
        let mut slots = SlotMap::<FixtureKey, _>::default();
        assert!(slots.is_empty());
        let first = slots.insert(10);
        let second = slots.insert(20);
        let third = slots.insert(30);
        assert_eq!(slots.len(), 3);
        assert_eq!(slots.remove(first), Some(10));
        assert_eq!(slots.remove(third), Some(30));
        let reused = slots.insert(40);
        assert_eq!(slots.len(), 2);
        assert!(!slots.is_empty());
        assert!(second < reused, "key ordering is generation-first, unlike iteration");
        assert_eq!(
            slots
                .iter()
                .collect::<Vec<_>>(),
            vec![(reused, &40), (second, &20)]
        );
        assert_eq!(
            slots
                .keys()
                .collect::<Vec<_>>(),
            vec![reused, second]
        );
        assert_eq!(
            slots
                .values()
                .copied()
                .collect::<Vec<_>>(),
            vec![40, 20]
        );

        let mut observed = Vec::new();
        for (key, value) in slots.iter_mut() {
            observed.push(key);
            *value += 1;
        }
        assert_eq!(observed, vec![reused, second]);
        for value in slots.values_mut() {
            *value *= 2;
        }
        *slots
            .get_mut(second)
            .unwrap() += 1;
        assert_eq!(slots.get(reused), Some(&82));
        assert_eq!(slots.get(second), Some(&43));
    }

    #[test]
    fn growing_and_reusing_preserves_other_keys() {
        let mut slots = SlotMap::<FixtureKey, usize>::default();
        let keys: Vec<_> = (0..128)
            .map(|value| slots.insert(value))
            .collect();
        assert_eq!(slots.remove(keys[17]), Some(17));
        let replacement = slots.insert(999);
        assert_eq!(
            replacement
                .data()
                .slot(),
            keys[17]
                .data()
                .slot()
        );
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

    /// Counts its own drops, so ownership transfer and table teardown are observable.
    struct DropCounter(rc::Rc<cell::Cell<usize>>);

    impl Drop for DropCounter {
        fn drop(&mut self) {
            self.0
                .set(
                    self.0
                        .get()
                        + 1,
                );
        }
    }

    #[test]
    fn values_drop_once_on_removal_or_with_the_table() {
        use std::{cell, rc};
        let drops = rc::Rc::new(cell::Cell::new(0));
        let mut slots = SlotMap::<FixtureKey, _>::new();
        let keys: Vec<_> = (0..129)
            .map(|_| slots.insert(DropCounter(drops.clone())))
            .collect();

        let removed = slots
            .remove(keys[0])
            .expect("live value");
        assert_eq!(drops.get(), 0, "removal transfers the value instead of dropping it");
        drop(removed);
        assert_eq!(drops.get(), 1);

        slots.insert(DropCounter(drops.clone()));
        assert_eq!(
            slots
                .remove(keys[0])
                .map(drop),
            None,
            "a stale key cannot take the reused slot's value"
        );
        assert_eq!(drops.get(), 1);

        drop(slots);
        assert_eq!(drops.get(), 130, "the table drops every live value exactly once");
    }
}
