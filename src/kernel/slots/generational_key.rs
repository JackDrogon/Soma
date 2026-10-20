/// Copyable identity for a one-based slot and its nonzero generation.
/// Implementations must round-trip valid parts; keys do not retain the stored value.
pub trait GenerationalKey: Copy {
    /// Constructs an identity from nonzero parts, or rejects parts outside the key's value domain.
    fn from_parts(slot: u32, generation: u32) -> Option<Self>;
    /// One-based storage position; zero is not an issued slot number.
    fn slot(self) -> u32;
    /// Incarnation of this slot, changed whenever removed storage is reused.
    fn generation(self) -> u32;
}
