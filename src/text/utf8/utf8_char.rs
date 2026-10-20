//! Byte-preserving UTF-8 character storage and decoding.

use super::{MAX_CODEPOINT, TextPiece, TextPieces};

/// Incremental terminal decode outcome, mirroring tmux's `enum utf8_state`.
/// `UTF8_MORE` requires further bytes; completion and malformed input are distinct final outcomes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Utf8DecodeStatus(u32);
impl Utf8DecodeStatus {
    pub const UTF8_MORE: Self = Self(0);
    pub const UTF8_DONE: Self = Self(1);
    pub const UTF8_ERROR: Self = Self(2);
}

/// Attempt to append beyond an opened sequence's expected size, distinct from malformed UTF-8 bytes.
#[derive(Debug, PartialEq, Eq)]
pub struct DecodeOverflow;

/// A byte sequence with display width and incremental decode progress.
/// A zero length means no character; text arrays end with this empty terminator.
/// Between `open` and completion, the length is the expected size and `decoded_len`
/// counts received bytes. Stored bytes past the length remain observable when a
/// caller encodes the storage, including a zero-length placeholder's marker.
/// Mirrors tmux's `struct utf8_data`, owning its fixed-capacity byte storage.
#[derive(Copy, Clone)]
pub struct Utf8Char {
    bytes: [u8; Self::CAPACITY],
    decoded: u8,
    len: u8,
    width: u8,
}

impl Utf8Char {
    pub const CAPACITY: usize = 32;
    pub const EMPTY: Self = Self {
        bytes: [0; Self::CAPACITY],
        decoded: 0,
        len: 0,
        width: 0,
    };

    /// Mutably borrows complete storage without changing decode progress or width.
    pub(crate) fn bytes_mut(&mut self) -> &mut [u8; Self::CAPACITY] {
        &mut self.bytes
    }

    /// Number of bytes received, in the decoder's stored representation.
    pub(crate) const fn decoded(&self) -> u8 {
        self.decoded
    }

    /// Updates decode progress without changing stored bytes or expected length.
    pub(crate) fn set_decoded(&mut self, decoded: u8) {
        self.decoded = decoded;
    }

    /// Port of `utf8_set()`: stores any single byte as a complete one-column character with a cleared tail.
    /// It does not validate UTF-8 or measure the byte's display width.
    #[inline]
    #[must_use]
    pub const fn from_byte(byte: u8) -> Self {
        let mut bytes = [0; Self::CAPACITY];
        bytes[0] = byte;
        Self {
            bytes,
            decoded: 1,
            len: 1,
            width: 1,
        }
    }

    /// Constructs complete storage, clearing its tail.
    ///
    /// # Panics
    /// If `bytes` exceeds [`Self::CAPACITY`].
    #[inline]
    #[must_use]
    pub const fn from_parts(bytes: &[u8], width: u8) -> Self {
        assert!(bytes.len() <= Self::CAPACITY, "UTF-8 character too long");
        let mut stored_bytes = [0; Self::CAPACITY];
        stored_bytes
            .split_at_mut(bytes.len())
            .0
            .copy_from_slice(bytes);
        Self {
            bytes: stored_bytes,
            decoded: bytes.len() as u8,
            len: bytes.len() as u8,
            width,
        }
    }

    /// Restores complete storage, including retained bytes beyond the character length.
    pub const fn from_stored_bytes(bytes: [u8; Self::CAPACITY], len: u8, width: u8) -> Self {
        Self {
            bytes,
            decoded: len,
            len,
            width,
        }
    }

    /// No character, with a marker retained in storage.
    #[inline]
    #[must_use]
    pub const fn placeholder(byte: u8) -> Self {
        let mut value = Self::EMPTY;
        value.bytes[0] = byte;
        value
    }

    /// Stored length in bytes, or expected sequence length during decoding; zero is the empty terminator.
    #[inline]
    #[must_use]
    pub const fn len(&self) -> usize {
        self.len as usize
    }

    /// Whether this is the zero-length terminator or placeholder, regardless of its retained storage bytes.
    #[inline]
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Assigned display columns; while decoding, `0xff` records an invalid continuation byte.
    #[inline]
    #[must_use]
    pub const fn width(&self) -> u8 {
        self.width
    }

    /// Assigns the caller-measured display width without changing bytes or decode progress.
    #[inline]
    pub fn set_width(&mut self, width: u8) {
        self.width = width;
    }

    /// Number of bytes received by the incremental decoder.
    #[inline]
    #[must_use]
    pub const fn decoded_len(&self) -> usize {
        self.decoded as usize
    }

    /// Borrows bytes within the declared length, excluding retained tail storage; not necessarily valid UTF-8.
    /// During incremental decoding this also includes positions not received yet.
    ///
    /// # Panics
    /// Panics if internal storage restoration supplied a length greater than `CAPACITY`.
    #[inline]
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.len as usize]
    }

    /// Complete storage, including bytes retained past the current character length.
    pub fn stored_bytes(&self) -> &[u8; Self::CAPACITY] {
        &self.bytes
    }

    /// First storage byte, including a placeholder marker when the declared character length is zero.
    #[inline]
    #[must_use]
    pub const fn first_byte(&self) -> u8 {
        self.bytes[0]
    }

    /// Replaces bytes without clearing the tail or changing width.
    ///
    /// # Panics
    /// If `bytes` exceeds [`Self::CAPACITY`].
    #[inline]
    pub fn set_bytes(&mut self, bytes: &[u8]) {
        assert!(bytes.len() <= Self::CAPACITY, "UTF-8 character too long");
        self.bytes[..bytes.len()].copy_from_slice(bytes);
        self.len = bytes.len() as u8;
    }

    /// Appends a combining sequence without changing width.
    ///
    /// # Panics
    /// If the combined storage exceeds [`Self::CAPACITY`].
    #[inline]
    pub fn push_bytes(&mut self, bytes: &[u8]) {
        let start = self.len as usize;
        let end = start + bytes.len();
        assert!(end <= Self::CAPACITY, "UTF-8 character too long");
        self.bytes[start..end].copy_from_slice(bytes);
        self.len = end as u8;
    }

    /// Copies a character and clears stored bytes past its length.
    #[inline]
    pub fn copy_from(&mut self, source: &Self) {
        let mut copy = *source;
        copy.bytes[copy.len as usize..].fill(0);
        *self = copy;
    }

    /// Starts a 2–4 byte sequence; other lead bytes leave the character empty.
    /// Port of `utf8_open()`, resetting all previous storage and decode progress before checking the lead.
    #[inline]
    pub fn open(&mut self, byte: u8) -> Utf8DecodeStatus {
        *self = Self::EMPTY;
        self.len = match byte {
            0xc2..=0xdf => 2,
            0xe0..=0xef => 3,
            0xf0..=0xf4 => 4,
            _ => return Utf8DecodeStatus::UTF8_ERROR,
        };
        self.bytes[0] = byte;
        self.decoded = 1;
        Utf8DecodeStatus::UTF8_MORE
    }

    /// Collects bytes without measuring width. Bad continuation bytes are reported only
    /// after the expected sequence length has arrived, so callers can rewind the sequence.
    /// Byte-collection portion of `utf8_append()`; appending without remaining space is `DecodeOverflow`.
    #[inline]
    pub fn append_byte(&mut self, byte: u8) -> std::result::Result<Utf8DecodeStatus, DecodeOverflow> {
        if self.decoded >= self.len {
            return Err(DecodeOverflow);
        }
        if self.decoded != 0 && byte & 0xc0 != 0x80 {
            self.width = 0xff;
        }
        self.bytes[usize::from(self.decoded)] = byte;
        self.decoded += 1;
        let state = if self.decoded != self.len {
            Utf8DecodeStatus::UTF8_MORE
        } else if self.width == 0xff {
            Utf8DecodeStatus::UTF8_ERROR
        } else {
            Utf8DecodeStatus::UTF8_DONE
        };
        Ok(state)
    }

    /// Encodes glibc's 1–6 byte range, initially one column wide. NUL is retained.
    /// Surrogates or code points beyond the signed 32-bit wchar range yield `None`.
    pub fn from_codepoint(codepoint: u32) -> Option<Self> {
        let length = match codepoint {
            0..=0x7f => return Some(Self::from_byte(codepoint as u8)),
            0xd800..=0xdfff => return None,
            0x80..=0x7ff => 2,
            0x800..=0xffff => 3,
            0x10000..=0x1fffff => 4,
            0x200000..=0x3ffffff => 5,
            0x4000000..=MAX_CODEPOINT => 6,
            _ => return None,
        };
        let mut character = Self::EMPTY;
        let mut remaining = codepoint;
        for byte in character.bytes[1..length]
            .iter_mut()
            .rev()
        {
            *byte = 0x80 | (remaining & 0x3f) as u8;
            remaining >>= 6;
        }
        character.bytes[0] = (0xff << (8 - length)) | remaining as u8;
        character.len = length as u8;
        character.decoded = character.len;
        character.width = 1;
        Some(character)
    }

    /// Whether the declared bytes end in U+200D, including after other code points in a combining sequence.
    pub fn ends_with_zwj(&self) -> bool {
        self.as_bytes()
            .ends_with(ZERO_WIDTH_JOINER)
    }
    /// Whether the complete declared sequence is exactly the UTF-8 encoding of U+200D.
    pub fn is_zwj(&self) -> bool {
        self.as_bytes() == ZERO_WIDTH_JOINER
    }
    /// Whether the complete declared sequence is U+FE0F, the emoji presentation selector.
    pub fn is_emoji_variation_selector(&self) -> bool {
        self.as_bytes() == EMOJI_VARIATION_SELECTOR
    }
    /// Whether the complete declared sequence is U+3164, the Hangul filler used by terminal width rules.
    pub fn is_hangul_filler(&self) -> bool {
        self.as_bytes() == HANGUL_FILLER
    }
}

const ZERO_WIDTH_JOINER: &[u8] = "\u{200d}".as_bytes();
const EMOJI_VARIATION_SELECTOR: &[u8] = "\u{fe0f}".as_bytes();
const HANGUL_FILLER: &[u8] = "\u{3164}".as_bytes();

impl Default for Utf8Char {
    #[inline]
    fn default() -> Self {
        Self::EMPTY
    }
}

impl From<u8> for Utf8Char {
    #[inline]
    fn from(byte: u8) -> Self {
        Self::from_byte(byte)
    }
}

/// The first code point, including glibc's extended UTF-8 range, excluding NUL and surrogates.
pub fn decode_codepoint(bytes: &[u8]) -> Option<u32> {
    let (&first, rest) = bytes.split_first()?;
    let (length, minimum) = match first {
        0x01..=0x7f => return Some(u32::from(first)),
        0xc2..=0xdf => (2, 0x80),
        0xe0..=0xef => (3, 0x800),
        0xf0..=0xf7 => (4, 0x10000),
        0xf8..=0xfb => (5, 0x200000),
        0xfc..=0xfd => (6, 0x4000000),
        _ => return None,
    };
    let mut codepoint = u32::from(first & (0x7f >> length));
    for &byte in rest.get(..length - 1)? {
        if byte & 0xc0 != 0x80 {
            return None;
        }
        codepoint = (codepoint << 6) | u32::from(byte & 0x3f);
    }
    (codepoint >= minimum && !(0xd800..=0xdfff).contains(&codepoint)).then_some(codepoint)
}

impl From<TextPiece> for Utf8Char {
    /// Keeps a complete character's measured width, or promotes a fallback byte to one-column storage.
    #[inline]
    fn from(piece: TextPiece) -> Self {
        match piece {
            TextPiece::Character(character, _) => character,
            TextPiece::Byte(byte, _) => Self::from_byte(byte),
        }
    }
}

/// Exactly one complete character, without consulting display-width overrides.
pub fn single_codepoint(name: &[u8]) -> Option<u32> {
    let character = Utf8Char::from(TextPieces::new(name).next()?);
    if character.len() != name.len() {
        return None;
    }
    decode_codepoint(character.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::{DecodeOverflow, Utf8Char, Utf8DecodeStatus};

    #[test]
    fn empty_is_the_zero_length_terminator() {
        let empty = Utf8Char::EMPTY;
        assert!(empty.is_empty());
        assert_eq!(empty.len(), 0);
        assert_eq!(empty.width(), 0);
        assert_eq!(empty.as_bytes(), b"");
    }

    #[test]
    fn default_is_empty_and_from_u8_matches_from_byte() {
        let empty = Utf8Char::default();
        assert_eq!(empty.bytes, Utf8Char::EMPTY.bytes);
        assert_eq!(empty.decoded, Utf8Char::EMPTY.decoded);
        assert_eq!(empty.len, Utf8Char::EMPTY.len);
        assert_eq!(empty.width, Utf8Char::EMPTY.width);
        assert!(empty.is_empty());
        assert_eq!(empty.decoded_len(), 0);
        let character = Utf8Char::from(b'q');
        let via_into: Utf8Char = b'q'.into();
        let from_byte = Utf8Char::from_byte(b'q');
        assert_eq!(character.bytes, from_byte.bytes);
        assert_eq!(character.decoded, from_byte.decoded);
        assert_eq!(character.len, from_byte.len);
        assert_eq!(character.width, from_byte.width);
        assert_eq!(via_into.bytes, character.bytes);
        assert_eq!(via_into.decoded, character.decoded);
        assert_eq!(via_into.len, character.len);
        assert_eq!(via_into.width, character.width);
        assert_eq!(character.as_bytes(), b"q");
        assert_eq!(character.width(), 1);
    }

    #[test]
    fn from_byte_sets_a_single_column_character() {
        let built = Utf8Char::from_byte(b'q');
        assert_eq!(built.as_bytes(), b"q");
        assert_eq!(built.width(), 1);
        assert_eq!(built.decoded_len(), 1);
    }

    #[test]
    fn from_parts_keeps_bytes_and_width() {
        let wide = Utf8Char::from_parts("世".as_bytes(), 2);
        assert_eq!(wide.as_bytes(), "世".as_bytes());
        assert_eq!(wide.len(), 3);
        assert_eq!(wide.width(), 2);
        assert!(!wide.is_empty());
        let full = Utf8Char::from_parts(&[b'a'; Utf8Char::CAPACITY], 1);
        assert_eq!(full.len(), Utf8Char::CAPACITY);
    }

    #[test]
    #[should_panic(expected = "UTF-8 character too long")]
    fn from_parts_rejects_more_than_capacity() {
        let _ = Utf8Char::from_parts(&[b'a'; Utf8Char::CAPACITY + 1], 1);
    }

    #[test]
    fn set_and_push_bytes_keep_width() {
        let mut ud = Utf8Char::from_parts(b"e", 1);
        ud.push_bytes("\u{301}".as_bytes());
        assert_eq!(ud.as_bytes(), "e\u{301}".as_bytes());
        assert_eq!(ud.width(), 1);
        ud.set_bytes(b"__");
        assert_eq!(ud.as_bytes(), b"__");
        assert_eq!(ud.width(), 1);
        ud.set_width(2);
        assert_eq!(ud.width(), 2);
    }

    #[test]
    #[should_panic(expected = "UTF-8 character too long")]
    fn push_bytes_rejects_overflow() {
        let mut ud = Utf8Char::from_parts(&[b'a'; Utf8Char::CAPACITY], 1);
        ud.push_bytes(b"b");
    }

    #[test]
    fn decoder_overflow_is_not_malformed_input() {
        let mut character = Utf8Char::EMPTY;
        assert_eq!(character.append_byte(0), Err(DecodeOverflow));
        assert!(character.open(0xc2) == Utf8DecodeStatus::UTF8_MORE);
        assert!(
            character
                .append_byte(b'X')
                .unwrap()
                == Utf8DecodeStatus::UTF8_ERROR
        );
        assert_eq!(character.decoded_len(), 2);
        assert_eq!(character.append_byte(0), Err(DecodeOverflow));
    }

    #[test]
    fn joiner_selector_and_filler_match_whole_characters() {
        let character = |text: &str| Utf8Char::from_parts(text.as_bytes(), 1);
        let joined = character("\u{1f468}\u{200d}");
        assert!(joined.ends_with_zwj());
        assert!(!joined.is_zwj());
        assert!(character("\u{200d}").is_zwj());
        assert!(!character("a").ends_with_zwj());
        assert!(character("\u{fe0f}").is_emoji_variation_selector());
        assert!(!character("\u{fe0e}").is_emoji_variation_selector());
        assert!(character("\u{3164}").is_hangul_filler());
    }

    #[test]
    fn rejects_bytes_that_cannot_start_a_sequence() {
        for byte in [b'A', 0x80, 0xc0, 0xc1, 0xf5, 0xff] {
            let mut character = Utf8Char::EMPTY;
            assert!(character.open(byte) == Utf8DecodeStatus::UTF8_ERROR);
            assert!(character.is_empty(), "{byte:#x} left a length behind");
        }
    }
}
