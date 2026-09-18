use super::EventToken;

struct Slot<T> {
    generation: u32,
    value: Option<T>,
}

pub(super) struct TokenSlots<T> {
    slots: Vec<Slot<T>>,
}

impl<T> Default for TokenSlots<T> {
    fn default() -> Self {
        Self { slots: Vec::new() }
    }
}

impl<T> TokenSlots<T> {
    pub(super) fn reserve_with(
        &mut self,
        value: T,
        before_new_slot: impl FnOnce() -> Result<(), ()>,
    ) -> Result<EventToken, ()> {
        if let Some(index) = self.reusable_slot_index() {
            let slot = &mut self.slots[index];
            slot.generation = slot.generation.checked_add(1).ok_or(())?;
            slot.value = Some(value);
            return Ok(EventToken {
                slot: new_slot_number(index).ok_or(())?,
                generation: slot.generation,
            });
        }

        let slot = new_slot_number(self.slots.len()).ok_or(())?;
        before_new_slot()?;
        self.slots.try_reserve(1).map_err(|_| ())?;
        self.slots.push(Slot {
            generation: 1,
            value: Some(value),
        });
        Ok(EventToken {
            slot,
            generation: 1,
        })
    }

    pub(super) fn get(&self, token: EventToken) -> Option<&T> {
        let slot = self.slots.get(slot_index(token)?)?;
        (slot.generation == token.generation)
            .then_some(slot.value.as_ref())
            .flatten()
    }

    pub(super) fn get_mut(&mut self, token: EventToken) -> Option<&mut T> {
        let slot = self.slots.get_mut(slot_index(token)?)?;
        (slot.generation == token.generation)
            .then_some(slot.value.as_mut())
            .flatten()
    }

    pub(super) fn replace(&mut self, token: EventToken, value: T) -> bool {
        let Some(index) = slot_index(token) else {
            return false;
        };
        let Some(slot) = self.slots.get_mut(index) else {
            return false;
        };
        if slot.generation != token.generation || slot.value.is_none() {
            return false;
        }
        slot.value = Some(value);
        true
    }

    pub(super) fn take(&mut self, token: EventToken) -> Option<T> {
        let slot = self.slots.get_mut(slot_index(token)?)?;
        if slot.generation != token.generation {
            return None;
        }
        slot.value.take()
    }

    pub(super) fn take_next(&mut self) -> Option<T> {
        self.slots.iter_mut().find_map(|slot| slot.value.take())
    }

    pub(super) fn len(&self) -> usize {
        self.slots
            .iter()
            .filter(|slot| slot.value.is_some())
            .count()
    }

    pub(super) fn tokens(&self) -> impl Iterator<Item = EventToken> + '_ {
        self.slots.iter().enumerate().filter_map(|(index, slot)| {
            slot.value.as_ref()?;
            Some(EventToken {
                slot: new_slot_number(index)?,
                generation: slot.generation,
            })
        })
    }

    pub(super) fn values_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.slots.iter_mut().filter_map(|slot| slot.value.as_mut())
    }

    pub(super) fn will_add_slot(&self) -> bool {
        self.reusable_slot_index().is_none()
    }

    fn reusable_slot_index(&self) -> Option<usize> {
        self.slots
            .iter()
            .position(|slot| slot.value.is_none() && slot.generation != u32::MAX)
    }

    #[cfg(any(test, soma_internal_resource_probe))]
    pub(super) fn values(&self) -> impl Iterator<Item = &T> {
        self.slots.iter().filter_map(|slot| slot.value.as_ref())
    }

    #[cfg(test)]
    pub(super) fn generations(&self) -> impl Iterator<Item = u32> + '_ {
        self.slots.iter().map(|slot| slot.generation)
    }

    #[cfg(test)]
    pub(super) fn set_generation_for_test(&mut self, slot: u32, generation: u32) -> bool {
        let Some(index) = slot
            .checked_sub(1)
            .and_then(|index| usize::try_from(index).ok())
        else {
            return false;
        };
        let Some(slot) = self.slots.get_mut(index) else {
            return false;
        };
        slot.generation = generation;
        true
    }
}

fn slot_index(token: EventToken) -> Option<usize> {
    usize::try_from(token.slot.checked_sub(1)?).ok()
}

fn new_slot_number(index: usize) -> Option<u32> {
    u32::try_from(index).ok()?.checked_add(1)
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
        slots.slots[0].generation = u32::MAX - 1;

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
        assert_eq!(new_slot_number(usize::MAX), None);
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

        slots
            .slots
            .try_reserve(1)
            .expect("failed to create spare physical capacity");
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
}
