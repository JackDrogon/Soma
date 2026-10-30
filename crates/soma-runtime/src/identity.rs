use std::num::NonZeroU64;

soma_slots::key_type! {
    /// Process-local resource identity: a nonzero slot and generation, not an owned resource.
    /// Reusing a slot changes its generation so retired identities cannot name the new value.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::identity::ResourceId;
    /// use soma_runtime::{IoResources, QuiesceIntent, ResourceLifecycle, UnregisteredResource};
    ///
    /// # let mut resources = IoResources::default();
    /// # let (socket, peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// let retired: ResourceId = resources.try_register(UnregisteredResource::fd(socket.into())).unwrap();
    /// resources.begin_quiesce(retired, QuiesceIntent::Close).unwrap();
    /// resources.finish_quiesce(retired).unwrap();
    /// let replacement = resources.try_register(UnregisteredResource::fd(peer.into())).unwrap();
    /// assert_ne!(retired, replacement);
    /// assert_eq!(resources.lifecycle(retired).unwrap(), ResourceLifecycle::Closed);
    /// assert_eq!(resources.source(replacement).unwrap().resource(), replacement);
    /// ```
    pub struct ResourceId;
}

/// Nonzero I/O incarnation used to distinguish successive lifetimes of a resource.
/// Advancing an epoch must never wrap back to an earlier incarnation.
///
/// # Examples
///
/// ```
/// use soma_runtime::identity::IoEpoch;
/// use soma_runtime::{IoResources, QuiesceIntent, UnregisteredResource};
///
/// # let mut resources = IoResources::default();
/// # let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
/// # let resource = resources.try_register(UnregisteredResource::fd(socket.into())).unwrap();
/// let initial: IoEpoch = resources.source(resource).unwrap().epoch();
/// resources.begin_quiesce(resource, QuiesceIntent::Suspend).unwrap();
/// resources.finish_quiesce(resource).unwrap();
/// let resumed = resources.resume(resource).unwrap();
/// assert_eq!(resumed.resource(), resource);
/// assert_ne!(resumed.epoch(), initial);
/// assert_eq!(resumed.epoch().get(), initial.get() + 1);
/// ```
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct IoEpoch(NonZeroU64);

impl IoEpoch {
    pub(crate) const INITIAL: Self = Self(NonZeroU64::MIN);

    /// Rejects zero; callers remain responsible for assigning epochs to resource incarnations.
    pub(crate) const fn new(value: u64) -> Option<Self> {
        match NonZeroU64::new(value) {
            Some(value) => Some(Self(value)),
            None => None,
        }
    }

    /// Nonzero incarnation number, independent of the resource's slot generation.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::{IoResources, UnregisteredResource};
    ///
    /// # let mut resources = IoResources::default();
    /// # let (socket, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
    /// let resource = resources
    ///     .try_register(UnregisteredResource::fd(socket.into()))
    ///     .unwrap();
    /// let epoch = resources
    ///     .source(resource)
    ///     .unwrap()
    ///     .epoch();
    /// assert_eq!(epoch.get(), 1);
    /// ```
    pub const fn get(self) -> u64 {
        self.0
            .get()
    }

    /// Advances one incarnation, or yields `None` when the epoch space is exhausted.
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
        /// Monotonic byte position in a physical I/O stream; zero precedes all transferred bytes.
        #[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
        pub struct $name(u64);

        impl $name {
            /// Initial stream position before any bytes have been physically transferred.
            ///
            /// # Examples
            ///
            /// ```
            /// use soma_runtime::identity::PhysicalOffset;
            ///
            /// assert_eq!(PhysicalOffset::ZERO.get(), 0);
            /// assert_eq!(PhysicalOffset::default(), PhysicalOffset::ZERO);
            /// ```
            pub const ZERO: Self = Self(0);

            /// Bytes transferred since the start of this physical stream; zero precedes its first byte.
            ///
            /// # Examples
            ///
            /// ```
            /// use soma_runtime::identity::PhysicalOffset;
            ///
            /// let written = PhysicalOffset::ZERO.checked_advance(12).unwrap();
            /// assert_eq!(written.get(), 12);
            /// ```
            pub const fn get(self) -> u64 {
                self.0
            }

            /// Advances by transferred bytes, rejecting conversion or addition overflow without wrapping.
            ///
            /// # Examples
            ///
            /// ```
            /// use soma_runtime::identity::PhysicalOffset;
            ///
            /// let written = PhysicalOffset::ZERO.checked_advance(4).unwrap();
            /// assert_eq!(written.checked_advance(3).unwrap().get(), 7);
            /// assert_eq!(written.checked_advance(0), Some(written));
            /// if let Ok(maximum) = usize::try_from(u64::MAX) {
            ///     let end = PhysicalOffset::ZERO.checked_advance(maximum).unwrap();
            ///     assert_eq!(end.checked_advance(1), None);
            /// }
            /// ```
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
    use soma_slots::Key;

    use super::{IoEpoch, PhysicalOffset, ResourceId};

    #[test]
    fn resource_id_rejects_zero_parts() {
        assert_eq!(ResourceId::from_parts(0, 1), None);
        assert_eq!(ResourceId::from_parts(1, 0), None);

        let id = ResourceId::from_parts(7, 11).expect("nonzero resource identity was rejected");
        assert_eq!(
            id.data()
                .slot(),
            7
        );
        assert_eq!(
            id.data()
                .generation(),
            11
        );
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
