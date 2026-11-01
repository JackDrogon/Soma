use std::fmt;
use std::hash::Hash;
use std::num::{NonZeroU32, NonZeroU64};

/// Opaque slot identity with a nonzero, one-based slot and a nonzero generation.
///
/// Obtain this data from a key issued by [`SlotMap`](crate::slot_map::SlotMap). Ordering compares the generation first,
/// then the slot, matching the packed `(generation << 32) | slot` representation. Data does not identify its
/// issuing map: callers must keep keys associated with the map that issued them.
///
/// # Examples
///
/// ```
/// use soma_slots::key::Key;
/// use soma_slots::key_type;
/// use soma_slots::slot_map::SlotMap;
/// key_type! { struct ItemKey; }
/// let mut items = SlotMap::<ItemKey, _>::new();
/// let data = items
///     .insert("item")
///     .data();
/// assert_eq!(data.slot(), 1);
/// assert_eq!(data.generation(), 1);
/// assert_eq!(format!("{data:?}"), "1v1");
/// ```
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(transparent)]
pub struct KeyData(NonZeroU64);

impl KeyData {
    /// Returns the one-based slot number, which is always nonzero.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_slots::key::Key;
    /// use soma_slots::key_type;
    /// use soma_slots::slot_map::SlotMap;
    /// key_type! { struct ItemKey; }
    /// let mut items = SlotMap::<ItemKey, _>::new();
    /// assert_eq!(
    ///     items
    ///         .insert(())
    ///         .data()
    ///         .slot(),
    ///     1
    /// );
    /// assert_eq!(
    ///     items
    ///         .insert(())
    ///         .data()
    ///         .slot(),
    ///     2
    /// );
    /// ```
    pub const fn slot(self) -> u32 {
        self.0
            .get() as u32
    }

    /// Returns the nonzero generation, advanced whenever the slot is reused.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_slots::key::Key;
    /// use soma_slots::key_type;
    /// use soma_slots::slot_map::SlotMap;
    /// key_type! { struct ItemKey; }
    /// let mut items = SlotMap::<ItemKey, _>::new();
    /// let old = items.insert(());
    /// items.remove(old);
    /// let new = items.insert(());
    /// assert_eq!(
    ///     old.data()
    ///         .generation(),
    ///     1
    /// );
    /// assert_eq!(
    ///     new.data()
    ///         .generation(),
    ///     2
    /// );
    /// ```
    pub const fn generation(self) -> u32 {
        (self
            .0
            .get()
            >> 32) as u32
    }

    /// Fabricates identity data for a test fixture; returns `None` if either part is zero.
    ///
    /// Available only in this crate's own tests: fabricated data does not establish that a map issued the identity.
    #[cfg(test)]
    pub const fn from_parts(slot: u32, generation: u32) -> Option<Self> {
        let Some(slot) = NonZeroU32::new(slot) else {
            return None;
        };
        let Some(generation) = NonZeroU32::new(generation) else {
            return None;
        };
        Some(Self::new(slot, generation))
    }

    /// Packs generation above slot, so the derived order sorts by generation first, as keys always have.
    pub(crate) const fn new(slot: NonZeroU32, generation: NonZeroU32) -> Self {
        let packed = ((generation.get() as u64) << 32) | slot.get() as u64;
        Self(NonZeroU64::new(packed).expect("a non-zero slot keeps the packed value non-zero"))
    }

    /// The storage index of this key: slot numbers start at 1 so that `KeyData` can be `NonZero`.
    pub(crate) fn index(self) -> usize {
        (self.slot() - 1) as usize
    }
}

impl fmt::Debug for KeyData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}v{}", self.slot(), self.generation())
    }
}

/// Writes the packed `(generation << 32) | slot` value, so `{:#x}` names an object in the shape of a C `%p`.
///
/// The value is stable for the identity's whole life and differs after slot reuse, which is what a log reader
/// needs from an object name.
///
/// # Examples
///
/// ```
/// use soma_slots::key::Key;
/// use soma_slots::key_type;
/// use soma_slots::slot_map::SlotMap;
/// key_type! { struct ItemKey; }
/// let mut items = SlotMap::<ItemKey, _>::new();
/// let old = items.insert(());
/// assert_eq!(format!("{:#x}", old.data()), "0x100000001");
/// items.remove(old);
/// let new = items.insert(());
/// assert_eq!(format!("{new:#x}"), "0x200000001");
/// ```
impl fmt::LowerHex for KeyData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::LowerHex::fmt(&self.0, f)
    }
}

/// Copyable, non-owning identity issued by a [`SlotMap`](crate::slot_map::SlotMap).
///
/// Prefer [`key_type!`](crate::key_type) to implementing this trait manually. Implementations must preserve
/// `KeyData` when converting with `From` and returning it with [`data`](Self::data); equality, ordering and
/// hashing must agree with that data. A key neither retains a value nor distinguishes maps of the same key
/// type. Only the issuing map may interpret it.
///
/// # Examples
///
/// ```
/// use soma_slots::key::{Key, KeyData};
/// use soma_slots::key_type;
/// use soma_slots::slot_map::SlotMap;
/// key_type! { struct ItemKey; }
/// fn identity<K: Key>(key: K) -> KeyData {
///     key.data()
/// }
/// let mut items = SlotMap::<ItemKey, _>::new();
/// let key = items.insert("item");
/// assert_eq!(ItemKey::from(identity(key)), key);
/// ```
pub trait Key: Copy + Eq + Ord + Hash + fmt::Debug + From<KeyData> {
    /// Returns the unchanged identity data originally supplied by the issuing map.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_slots::key::Key;
    /// use soma_slots::key_type;
    /// use soma_slots::slot_map::SlotMap;
    /// key_type! { struct ItemKey; }
    /// let mut items = SlotMap::<ItemKey, _>::new();
    /// let key = items.insert(());
    /// assert_eq!(ItemKey::from(key.data()), key);
    /// ```
    fn data(self) -> KeyData;
}

/// Declares one or more opaque, typed keys implementing [`Key`].
///
/// Each declaration generates a transparent wrapper around [`KeyData`] with `Clone`, `Copy`, `Eq`, `Ord`, `Hash`,
/// `Debug` and `LowerHex` (the [`KeyData`] packed value). The field stays private, and there is no constructor from
/// numbers: keys come only from a map's `insert`, in tests too (insert then remove for a stale key).
///
/// Attributes written inside the macro (docs, lints) apply to the struct only, not to the generated impls. To
/// declare a key conditionally, put `#[cfg(..)]` on the macro invocation, which removes the struct and its impls
/// together.
///
/// # Examples
///
/// ```
/// use soma_slots::key_type;
/// use soma_slots::slot_map::SlotMap;
/// key_type! {
///     /// Identity of an item.
///     pub struct ItemKey;
///     struct OtherKey;
/// }
/// #[cfg(target_os = "none")]
/// key_type! { struct DisabledKey; }
/// let mut items = SlotMap::<ItemKey, _>::new();
/// let key = items.insert("item");
/// assert_eq!(items.get(key), Some(&"item"));
/// let mut others = SlotMap::<OtherKey, _>::new();
/// let other = others.insert(42);
/// assert_eq!(others.get(other), Some(&42));
/// ```
#[macro_export]
macro_rules! key_type {
    ($($(#[$meta:meta])* $vis:vis struct $name:ident;)+) => { $(
        $(#[$meta])*
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
        #[repr(transparent)]
        $vis struct $name($crate::key::KeyData);

        impl ::core::convert::From<$crate::key::KeyData> for $name {
            fn from(data: $crate::key::KeyData) -> Self {
                Self(data)
            }
        }

        impl $crate::key::Key for $name {
            fn data(self) -> $crate::key::KeyData {
                self.0
            }
        }

        impl ::core::fmt::LowerHex for $name {
            fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                ::core::fmt::LowerHex::fmt(&self.0, f)
            }
        }
    )+ };
}

#[cfg(test)]
mod tests {
    use super::{Key, KeyData};

    crate::key_type! { struct FixtureKey; }

    #[test]
    fn zero_parts_are_rejected() {
        assert_eq!(KeyData::from_parts(0, 0), None);
        assert_eq!(KeyData::from_parts(0, 1), None);
        assert_eq!(KeyData::from_parts(1, 0), None);
        assert_eq!(KeyData::from_parts(0, 1).map(FixtureKey::from), None);
        assert_eq!(KeyData::from_parts(1, 0).map(FixtureKey::from), None);
    }

    #[test]
    fn key_data_round_trips_through_typed_keys() {
        let data = KeyData::from_parts(17, 42).unwrap();
        let key = FixtureKey::from(data);
        assert_eq!(key.data(), data);
        assert_eq!(data.slot(), 17);
        assert_eq!(data.generation(), 42);
        assert_eq!(data.index(), 16);
        assert_eq!(format!("{data:?}"), "17v42");
        assert_eq!(size_of::<KeyData>(), size_of::<u64>());
        assert_eq!(size_of::<Option<FixtureKey>>(), size_of::<u64>());
    }

    #[test]
    fn ordering_matches_packed_u64_order() {
        let parts = [(u32::MAX, 1), (1, 2), (2, 1), (1, 1), (u32::MAX, u32::MAX)];
        let mut data: Vec<_> = parts
            .map(|(slot, generation)| KeyData::from_parts(slot, generation).unwrap())
            .into();
        let mut packed: Vec<_> = parts
            .map(|(slot, generation)| (u64::from(generation) << 32) | u64::from(slot))
            .into();
        data.sort();
        packed.sort();
        let observed: Vec<_> = data
            .iter()
            .map(|data| {
                data.0
                    .get()
            })
            .collect();
        assert_eq!(observed, packed);
    }
}
