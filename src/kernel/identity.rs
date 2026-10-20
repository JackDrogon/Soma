use crate::kernel::slots::GenerationalKey;
use std::num::{NonZeroU32, NonZeroU64};

/// Process-local resource identity: a nonzero slot and generation, not an owned resource.
/// Reusing a slot changes its generation so retired identities cannot name the new value.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct ResourceId {
    slot: NonZeroU32,
    generation: NonZeroU32,
}

impl ResourceId {
    /// Rejects zero identity components; construction does not reserve or validate a live slot.
    pub(crate) const fn new(slot: u32, generation: u32) -> Option<Self> {
        let Some(slot) = NonZeroU32::new(slot) else {
            return None;
        };
        let Some(generation) = NonZeroU32::new(generation) else {
            return None;
        };
        Some(Self {
            slot,
            generation,
        })
    }

    /// Nonzero one-based storage position; only the matching generation identifies its current occupant.
    pub const fn slot(self) -> u32 {
        self.slot
            .get()
    }

    /// Nonzero incarnation of this slot, used to reject identities from an earlier occupant.
    pub const fn generation(self) -> u32 {
        self.generation
            .get()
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

/// Nonzero process-local job identity, independent of an OS process ID or resource slot.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct JobId(NonZeroU64);

impl JobId {
    /// Rejects the zero sentinel without registering or retaining a job.
    pub const fn new(value: u64) -> Option<Self> {
        match NonZeroU64::new(value) {
            Some(value) => Some(Self(value)),
            None => None,
        }
    }
}

/// Nonzero I/O incarnation used to distinguish successive lifetimes of a resource.
/// Advancing an epoch must never wrap back to an earlier incarnation.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct IoEpoch(NonZeroU64);

impl IoEpoch {
    pub const INITIAL: Self = Self(NonZeroU64::MIN);

    /// Rejects zero; callers remain responsible for assigning epochs to resource incarnations.
    pub(crate) const fn new(value: u64) -> Option<Self> {
        match NonZeroU64::new(value) {
            Some(value) => Some(Self(value)),
            None => None,
        }
    }

    /// Nonzero incarnation number, independent of the resource's slot generation.
    pub const fn get(self) -> u64 {
        self.0
            .get()
    }

    /// Advances one incarnation, or yields `None` when the epoch space is exhausted.
    pub const fn checked_next(self) -> Option<Self> {
        match self
            .get()
            .checked_add(1)
        {
            Some(value) => Self::new(value),
            None => None,
        }
    }
}

macro_rules! byte_offset {
    ($name:ident) => {
        /// Monotonic byte position in a physical I/O stream; zero precedes all transferred bytes.
        #[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
        pub struct $name(u64);

        impl $name {
            pub const ZERO: Self = Self(0);

            /// Bytes transferred since the start of this physical stream; zero precedes its first byte.
            pub const fn get(self) -> u64 {
                self.0
            }

            /// Advances by transferred bytes, rejecting conversion or addition overflow without wrapping.
            pub fn checked_advance(self, bytes: usize) -> Option<Self> {
                let bytes = u64::try_from(bytes).ok()?;
                self.get().checked_add(bytes).map(Self)
            }
        }
    };
}

byte_offset!(PhysicalOffset);

#[cfg(test)]
mod tests {
    use super::{IoEpoch, PhysicalOffset, ResourceId};

    #[test]
    fn resource_id_rejects_zero_parts() {
        assert_eq!(ResourceId::new(0, 1), None);
        assert_eq!(ResourceId::new(1, 0), None);

        let id = ResourceId::new(7, 11).expect("nonzero resource identity was rejected");
        assert_eq!(id.slot(), 7);
        assert_eq!(id.generation(), 11);
    }

    #[test]
    fn io_epoch_is_nonzero_and_advances_independently() {
        assert_eq!(IoEpoch::new(0), None);
        assert_eq!(IoEpoch::INITIAL.get(), 1);
        assert_eq!(
            IoEpoch::INITIAL
                .checked_next()
                .map(IoEpoch::get),
            Some(2)
        );

        let exhausted = IoEpoch::new(u64::MAX).expect("maximum epoch is nonzero");
        assert_eq!(exhausted.checked_next(), None);
    }

    #[test]
    fn physical_offset_starts_at_zero_and_advances() {
        let physical = PhysicalOffset::ZERO
            .checked_advance(4)
            .unwrap();
        assert_eq!(physical.get(), 4);
    }

    #[test]
    fn physical_offset_rejects_overflow() {
        assert_eq!(PhysicalOffset(u64::MAX).checked_advance(1), None);
    }
}
