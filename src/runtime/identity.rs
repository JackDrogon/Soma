use std::num::{NonZeroU32, NonZeroU64};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct ResourceId {
    slot: NonZeroU32,
    generation: NonZeroU32,
}

impl ResourceId {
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

    pub(crate) const fn slot(self) -> u32 {
        self.slot
            .get()
    }

    pub(crate) const fn generation(self) -> u32 {
        self.generation
            .get()
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct JobId(NonZeroU64);

impl JobId {
    pub(crate) const fn new(value: u64) -> Option<Self> {
        match NonZeroU64::new(value) {
            Some(value) => Some(Self(value)),
            None => None,
        }
    }

    pub(crate) const fn get(self) -> u64 {
        self.0
            .get()
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct IoEpoch(NonZeroU64);

impl IoEpoch {
    pub(crate) const INITIAL: Self = Self(NonZeroU64::MIN);

    pub(crate) const fn new(value: u64) -> Option<Self> {
        match NonZeroU64::new(value) {
            Some(value) => Some(Self(value)),
            None => None,
        }
    }

    pub(crate) const fn get(self) -> u64 {
        self.0
            .get()
    }

    pub(crate) const fn checked_next(self) -> Option<Self> {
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
        #[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
        pub(crate) struct $name(u64);

        impl $name {
            pub(crate) const ZERO: Self = Self(0);

            pub(crate) const fn new(value: u64) -> Self {
                Self(value)
            }

            pub(crate) const fn get(self) -> u64 {
                self.0
            }

            pub(crate) fn checked_advance(self, bytes: usize) -> Option<Self> {
                let bytes = u64::try_from(bytes).ok()?;
                self.get()
                    .checked_add(bytes)
                    .map(Self)
            }
        }
    };
}

byte_offset!(SourceOffset);
byte_offset!(EncodedOffset);
byte_offset!(ConsumedOffset);
byte_offset!(PhysicalOffset);

#[cfg(test)]
mod tests {
    use super::*;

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
    fn byte_offset_types_start_at_zero_and_advance_independently() {
        let source = SourceOffset::ZERO
            .checked_advance(1)
            .unwrap();
        let encoded = EncodedOffset::ZERO
            .checked_advance(2)
            .unwrap();
        let consumed = ConsumedOffset::ZERO
            .checked_advance(3)
            .unwrap();
        let physical = PhysicalOffset::ZERO
            .checked_advance(4)
            .unwrap();

        assert_eq!(source.get(), 1);
        assert_eq!(encoded.get(), 2);
        assert_eq!(consumed.get(), 3);
        assert_eq!(physical.get(), 4);
    }

    #[test]
    fn every_byte_offset_rejects_overflow() {
        assert_eq!(SourceOffset::new(u64::MAX).checked_advance(1), None);
        assert_eq!(EncodedOffset::new(u64::MAX).checked_advance(1), None);
        assert_eq!(ConsumedOffset::new(u64::MAX).checked_advance(1), None);
        assert_eq!(PhysicalOffset::new(u64::MAX).checked_advance(1), None);
    }
}
