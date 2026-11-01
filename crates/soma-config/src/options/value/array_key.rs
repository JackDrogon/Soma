use std::str;

use bstr::BString;

/// An array item's key, ordered as C's `options_array_cmp` ordered them: indexes
/// by value, then names byte-wise.
/// Owns named keys; numeric keys collapse alternate leading-zero spellings into the same index.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ArrayKey {
    /// A numeric slot whose leading-zero spellings resolve to the same index.
    Index(u32),
    /// A nonempty byte name ordered after all numeric slots.
    Name(BString),
}

/// Key conversion failure for empty input or an all-digit index outside the `u32` range.
/// Carries no borrowed input; callers attach the original bytes when constructing user diagnostics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct InvalidArrayKey;

impl TryFrom<&[u8]> for ArrayKey {
    type Error = InvalidArrayKey;

    /// An all-digit key is an index and must fit `u32`, as `strtonum` required;
    /// leading zeros name the same index. Any other non-empty key is a name.
    fn try_from(key: &[u8]) -> Result<Self, InvalidArrayKey> {
        if key.is_empty() {
            return Err(InvalidArrayKey);
        }
        if !key
            .iter()
            .all(u8::is_ascii_digit)
        {
            return Ok(Self::Name(BString::from(key)));
        }
        let digits = str::from_utf8(key).map_err(|_| InvalidArrayKey)?;
        digits
            .parse()
            .map(Self::Index)
            .map_err(|_| InvalidArrayKey)
    }
}

/// The key as consumers read it back: C's `%u` for an index, the name otherwise.
impl From<&ArrayKey> for BString {
    /// Copies a canonical key spelling, matching `options_array_correct_key()` without C allocation.
    fn from(key: &ArrayKey) -> Self {
        match key {
            ArrayKey::Index(index) => BString::from(index.to_string()),
            ArrayKey::Name(name) => name.clone(),
        }
    }
}
