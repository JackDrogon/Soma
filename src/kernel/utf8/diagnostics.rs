use crate::kernel::packed_char::PackedUtf8Char;

/// Static diagnostics at the original character decoding and identity boundaries.
/// Implementations borrow values without retaining callbacks or changing algorithm ownership.
pub trait TextDiagnostics {
    /// Reports whether character bytes were added to or found in the registry.
    fn log_registry(bytes: &[u8], index: u32, added: bool);
    /// Reports a successful packed representation.
    fn log_packed(bytes: &[u8], width: u8, packed: PackedUtf8Char);
    /// Reports the bytes restored from a packed representation.
    fn log_unpacked(packed: PackedUtf8Char, bytes: &[u8], width: u8);
    /// Rejects a width outside the packed representation before packing starts.
    fn reject_width(width: u8) -> !;
    /// Reports a completed character's first code point.
    fn log_character(bytes: &[u8], codepoint: u32);
    /// Reports an explicit width-table override after lookup.
    fn log_cached_width(codepoint: u32, width: u8);
    /// Rejects appending beyond the opened character's capacity.
    fn character_overflow() -> !;
    /// Rejects a zero-size sanitized buffer at the original allocation boundary.
    fn zero_size() -> !;
}
