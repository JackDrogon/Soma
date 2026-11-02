use std::num::{NonZeroU32, TryFromIntError};

/// A hyperlink's number within its registry (tmux's "inner"), as cells and
/// styles carry it. Packed grid entries store it as a `u32` where 0 means no
/// link, which is why it is non-zero.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LinkId(NonZeroU32);

impl LinkId {
    /// Starts a registry's link numbering at one, leaving zero for cells without a hyperlink.
    pub const FIRST: Self = Self(NonZeroU32::MIN);

    /// The number after this one. tmux's counter wraps through 0, which no cell
    /// can carry; skipping it cannot collide, because the global limit evicts
    /// every link long before 2^32 newer ones exist.
    pub fn next(self) -> Self {
        Self(
            self.0
                .checked_add(1)
                .unwrap_or(NonZeroU32::MIN),
        )
    }
}

impl From<LinkId> for u32 {
    #[inline]
    fn from(link: LinkId) -> u32 {
        link.0
            .get()
    }
}

impl TryFrom<u32> for LinkId {
    type Error = TryFromIntError;

    /// Fails for 0, packed storage's "no link".
    #[inline]
    fn try_from(raw: u32) -> Result<Self, Self::Error> {
        NonZeroU32::try_from(raw).map(Self)
    }
}

#[cfg(test)]
mod tests {
    use super::LinkId;

    fn link(raw: u32) -> LinkId {
        LinkId::try_from(raw).unwrap()
    }

    #[test]
    fn packed_storage_zero_is_no_link() {
        assert!(LinkId::try_from(0).is_err());
        assert_eq!(u32::from(link(7)), 7);
        assert_eq!(link(u32::MAX).next(), LinkId::FIRST);
    }
}
