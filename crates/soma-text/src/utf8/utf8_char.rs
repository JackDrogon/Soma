//! Byte-preserving UTF-8 character storage and decoding.

use std::array;

use super::MAX_CODEPOINT;
use super::text_pieces::{TextPiece, TextPieces};

/// Incremental terminal decode outcome, mirroring tmux's `enum utf8_state`.
/// `UTF8_MORE` requires further bytes; completion and malformed input are distinct final outcomes.
///
/// # Examples
///
/// ```
/// use soma_text::utf8::utf8_char::{Utf8Char, Utf8DecodeStatus};
///
/// let mut character = Utf8Char::EMPTY;
/// let state: Utf8DecodeStatus = character.open(0xc2);
/// assert_eq!(state, Utf8DecodeStatus::UTF8_MORE);
/// assert_eq!(character.append_byte(0xa2), Ok(Utf8DecodeStatus::UTF8_DONE));
/// assert_eq!(character.as_bytes(), "¢".as_bytes());
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Utf8DecodeStatus(u32);
impl Utf8DecodeStatus {
    /// # Examples
    ///
    /// ```
    /// use soma_text::utf8::utf8_char::{Utf8Char, Utf8DecodeStatus};
    ///
    /// let mut character = Utf8Char::EMPTY;
    /// assert_eq!(character.open(0xe4), Utf8DecodeStatus::UTF8_MORE);
    /// assert_eq!(character.append_byte(0xb8), Ok(Utf8DecodeStatus::UTF8_MORE));
    /// assert_eq!(character.decoded_len(), 2);
    /// assert_eq!(character.len(), 3);
    /// ```
    pub const UTF8_MORE: Self = Self(0);
    /// # Examples
    ///
    /// ```
    /// use soma_text::utf8::utf8_char::{Utf8Char, Utf8DecodeStatus};
    ///
    /// let mut character = Utf8Char::EMPTY;
    /// # assert_eq!(character.open(0xc2), Utf8DecodeStatus::UTF8_MORE);
    /// assert_eq!(character.append_byte(0xa2), Ok(Utf8DecodeStatus::UTF8_DONE));
    /// assert_eq!(character.as_bytes(), "¢".as_bytes());
    /// assert_eq!(character.decoded_len(), character.len());
    /// ```
    pub const UTF8_DONE: Self = Self(1);
    /// # Examples
    ///
    /// ```
    /// use soma_text::utf8::utf8_char::{Utf8Char, Utf8DecodeStatus};
    ///
    /// let mut character = Utf8Char::EMPTY;
    /// assert_eq!(character.open(0x80), Utf8DecodeStatus::UTF8_ERROR);
    /// assert!(character.is_empty());
    /// # assert_eq!(character.open(0xe4), Utf8DecodeStatus::UTF8_MORE);
    /// assert_eq!(character.append_byte(b'A'), Ok(Utf8DecodeStatus::UTF8_MORE));
    /// assert_eq!(character.append_byte(0xb8), Ok(Utf8DecodeStatus::UTF8_ERROR));
    /// ```
    pub const UTF8_ERROR: Self = Self(2);
}

/// Attempt to append beyond an opened sequence's expected size, distinct from malformed UTF-8 bytes.
///
/// # Examples
///
/// ```
/// use soma_text::utf8::utf8_char::{Utf8Char, Utf8DecodeStatus};
///
/// let mut character = Utf8Char::EMPTY;
/// # assert_eq!(character.open(0xc2), Utf8DecodeStatus::UTF8_MORE);
/// assert_eq!(character.append_byte(b'X'), Ok(Utf8DecodeStatus::UTF8_ERROR));
/// let overflow = character
///     .append_byte(0x80)
///     .unwrap_err();
/// assert_eq!(format!("{overflow:?}"), "DecodeOverflow");
/// assert_eq!(character.as_bytes(), b"\xc2X");
/// ```
#[derive(Debug, PartialEq, Eq)]
pub struct DecodeOverflow;

/// A byte sequence with display width and incremental decode progress.
/// A zero length means no character; text arrays end with this empty terminator.
/// Between `open` and completion, the length is the expected size and `decoded_len`
/// counts received bytes. Stored bytes past the length remain observable when a
/// caller encodes the storage, including a zero-length placeholder's marker.
/// Mirrors tmux's `struct utf8_data`, owning its fixed-capacity byte storage.
///
/// # Examples
///
/// ```
/// use soma_text::utf8::utf8_char::Utf8Char;
///
/// let mut character = Utf8Char::from_parts(b"e", 1);
/// character.push_bytes("\u{301}".as_bytes());
/// assert_eq!(character.as_bytes(), "e\u{301}".as_bytes());
/// assert_eq!(character.len(), 3);
/// assert_eq!(character.width(), 1);
/// ```
#[derive(Copy, Clone)]
pub struct Utf8Char {
    bytes: [u8; Self::CAPACITY],
    decoded: u8,
    len: u8,
    width: u8,
}

impl Utf8Char {
    /// # Examples
    ///
    /// ```
    /// use soma_text::utf8::utf8_char::Utf8Char;
    ///
    /// assert_eq!(Utf8Char::CAPACITY, 32);
    /// let character = Utf8Char::from_parts(&[b'a'; Utf8Char::CAPACITY], 1);
    /// assert_eq!(character.len(), Utf8Char::CAPACITY);
    /// assert_eq!(character.stored_bytes(), &[b'a'; Utf8Char::CAPACITY]);
    /// ```
    pub const CAPACITY: usize = 32;
    /// # Examples
    ///
    /// ```
    /// use soma_text::utf8::utf8_char::Utf8Char;
    ///
    /// let empty = Utf8Char::EMPTY;
    /// assert!(empty.is_empty());
    /// assert_eq!(empty.as_bytes(), b"");
    /// assert_eq!(empty.decoded_len(), 0);
    /// assert_eq!(empty.width(), 0);
    /// assert_eq!(empty.stored_bytes(), &[0; Utf8Char::CAPACITY]);
    /// ```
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
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_text::utf8::utf8_char::Utf8Char;
    ///
    /// let character = Utf8Char::from_byte(0xff);
    /// assert_eq!(character.as_bytes(), b"\xff");
    /// assert_eq!(character.width(), 1);
    /// assert_eq!(character.decoded_len(), 1);
    /// assert_eq!(&character.stored_bytes()[1..], &[0; Utf8Char::CAPACITY - 1]);
    /// ```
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
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_text::utf8::utf8_char::Utf8Char;
    ///
    /// let character = Utf8Char::from_parts("世".as_bytes(), 2);
    /// assert_eq!(character.as_bytes(), b"\xe4\xb8\x96");
    /// assert_eq!(character.width(), 2);
    /// assert_eq!(character.decoded_len(), 3);
    /// assert_eq!(&character.stored_bytes()[3..], &[0; Utf8Char::CAPACITY - 3]);
    /// ```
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
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_text::utf8::utf8_char::Utf8Char;
    ///
    /// let mut storage = [0; Utf8Char::CAPACITY];
    /// storage[..2].copy_from_slice(b"ab");
    /// let character = Utf8Char::from_stored_bytes(storage, 1, 2);
    /// assert_eq!(character.as_bytes(), b"a");
    /// assert_eq!(character.stored_bytes(), &storage);
    /// assert_eq!(character.decoded_len(), 1);
    /// assert_eq!(character.width(), 2);
    /// ```
    pub const fn from_stored_bytes(bytes: [u8; Self::CAPACITY], len: u8, width: u8) -> Self {
        Self {
            bytes,
            decoded: len,
            len,
            width,
        }
    }

    /// No character, with a marker retained in storage.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_text::utf8::utf8_char::Utf8Char;
    ///
    /// let placeholder = Utf8Char::placeholder(b'_');
    /// assert!(placeholder.is_empty());
    /// assert_eq!(placeholder.as_bytes(), b"");
    /// assert_eq!(placeholder.first_byte(), b'_');
    /// assert_eq!(placeholder.width(), 0);
    /// assert_eq!(placeholder.decoded_len(), 0);
    /// ```
    #[inline]
    #[must_use]
    pub const fn placeholder(byte: u8) -> Self {
        let mut value = Self::EMPTY;
        value.bytes[0] = byte;
        value
    }

    /// Stored length in bytes, or expected sequence length during decoding; zero is the empty terminator.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_text::utf8::utf8_char::{Utf8Char, Utf8DecodeStatus};
    ///
    /// assert_eq!(Utf8Char::EMPTY.len(), 0);
    /// let mut character = Utf8Char::EMPTY;
    /// # assert_eq!(character.open(0xe4), Utf8DecodeStatus::UTF8_MORE);
    /// assert_eq!(character.len(), 3);
    /// assert_eq!(character.decoded_len(), 1);
    /// ```
    #[inline]
    #[must_use]
    pub const fn len(&self) -> usize {
        self.len as usize
    }

    /// Whether this is the zero-length terminator or placeholder, regardless of its retained storage bytes.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_text::utf8::utf8_char::Utf8Char;
    ///
    /// assert!(Utf8Char::EMPTY.is_empty());
    /// assert!(Utf8Char::placeholder(b'_').is_empty());
    /// assert!(!Utf8Char::from_byte(0).is_empty());
    /// ```
    #[inline]
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Assigned display columns; while decoding, `0xff` records an invalid continuation byte.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_text::utf8::utf8_char::{Utf8Char, Utf8DecodeStatus};
    ///
    /// assert_eq!(Utf8Char::from_parts("世".as_bytes(), 2).width(), 2);
    /// let mut character = Utf8Char::EMPTY;
    /// # assert_eq!(character.open(0xe4), Utf8DecodeStatus::UTF8_MORE);
    /// assert_eq!(character.append_byte(b'A'), Ok(Utf8DecodeStatus::UTF8_MORE));
    /// assert_eq!(character.width(), 0xff);
    /// ```
    #[inline]
    #[must_use]
    pub const fn width(&self) -> u8 {
        self.width
    }

    /// Assigns the caller-measured display width without changing bytes or decode progress.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_text::utf8::utf8_char::Utf8Char;
    ///
    /// let mut character = Utf8Char::from_parts("世".as_bytes(), 1);
    /// character.set_width(2);
    /// assert_eq!(character.width(), 2);
    /// assert_eq!(character.as_bytes(), "世".as_bytes());
    /// assert_eq!(character.decoded_len(), 3);
    /// ```
    #[inline]
    pub fn set_width(&mut self, width: u8) {
        self.width = width;
    }

    /// Number of bytes received by the incremental decoder.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_text::utf8::utf8_char::{Utf8Char, Utf8DecodeStatus};
    ///
    /// let mut character = Utf8Char::EMPTY;
    /// assert_eq!(character.decoded_len(), 0);
    /// # assert_eq!(character.open(0xe4), Utf8DecodeStatus::UTF8_MORE);
    /// assert_eq!(character.decoded_len(), 1);
    /// # assert_eq!(character.append_byte(0xb8), Ok(Utf8DecodeStatus::UTF8_MORE));
    /// assert_eq!(character.decoded_len(), 2);
    /// assert_eq!(character.len(), 3);
    /// ```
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
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_text::utf8::utf8_char::{Utf8Char, Utf8DecodeStatus};
    ///
    /// assert_eq!(Utf8Char::from_parts(b"\xff\0", 1).as_bytes(), b"\xff\0");
    /// let mut character = Utf8Char::EMPTY;
    /// # assert_eq!(character.open(0xe4), Utf8DecodeStatus::UTF8_MORE);
    /// // The declared length includes bytes that have not arrived yet.
    /// assert_eq!(character.as_bytes(), b"\xe4\0\0");
    /// assert_eq!(character.decoded_len(), 1);
    /// ```
    #[inline]
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.len as usize]
    }

    /// Complete storage, including bytes retained past the current character length.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_text::utf8::utf8_char::Utf8Char;
    ///
    /// let mut character = Utf8Char::from_parts(b"ab", 1);
    /// character.set_bytes(b"x");
    /// assert_eq!(character.as_bytes(), b"x");
    /// assert_eq!(&character.stored_bytes()[..2], b"xb");
    /// assert_eq!(&character.stored_bytes()[2..], &[0; Utf8Char::CAPACITY - 2]);
    /// ```
    pub fn stored_bytes(&self) -> &[u8; Self::CAPACITY] {
        &self.bytes
    }

    /// First storage byte, including a placeholder marker when the declared character length is zero.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_text::utf8::utf8_char::Utf8Char;
    ///
    /// assert_eq!(Utf8Char::EMPTY.first_byte(), 0);
    /// let placeholder = Utf8Char::placeholder(b'_');
    /// assert!(placeholder.is_empty());
    /// assert_eq!(placeholder.first_byte(), b'_');
    /// assert_eq!(Utf8Char::from_byte(b'A').first_byte(), b'A');
    /// ```
    #[inline]
    #[must_use]
    pub const fn first_byte(&self) -> u8 {
        self.bytes[0]
    }

    /// Replaces bytes without clearing the tail or changing width.
    ///
    /// # Panics
    /// If `bytes` exceeds [`Self::CAPACITY`].
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_text::utf8::utf8_char::Utf8Char;
    ///
    /// let mut character = Utf8Char::from_parts(b"abc", 2);
    /// character.set_bytes(b"x");
    /// assert_eq!(character.as_bytes(), b"x");
    /// assert_eq!(&character.stored_bytes()[..3], b"xbc");
    /// assert_eq!(character.width(), 2);
    /// assert_eq!(character.decoded_len(), 3);
    /// ```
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
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_text::utf8::utf8_char::Utf8Char;
    ///
    /// let mut character = Utf8Char::from_byte(b'e');
    /// character.push_bytes("\u{301}".as_bytes());
    /// assert_eq!(character.as_bytes(), b"e\xcc\x81");
    /// assert_eq!(character.width(), 1);
    /// assert_eq!(character.decoded_len(), 1);
    /// ```
    #[inline]
    pub fn push_bytes(&mut self, bytes: &[u8]) {
        let start = self.len as usize;
        let end = start + bytes.len();
        assert!(end <= Self::CAPACITY, "UTF-8 character too long");
        self.bytes[start..end].copy_from_slice(bytes);
        self.len = end as u8;
    }

    /// Copies a character and clears stored bytes past its length.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_text::utf8::utf8_char::Utf8Char;
    ///
    /// let mut source = Utf8Char::from_parts(b"ab", 2);
    /// source.set_bytes(b"x");
    /// let mut copy = Utf8Char::EMPTY;
    /// copy.copy_from(&source);
    /// assert_eq!(copy.as_bytes(), b"x");
    /// assert_eq!(copy.width(), 2);
    /// assert_eq!(copy.decoded_len(), source.decoded_len());
    /// assert_eq!(&copy.stored_bytes()[1..], &[0; Utf8Char::CAPACITY - 1]);
    /// assert_eq!(source.stored_bytes()[1], b'b');
    /// ```
    #[inline]
    pub fn copy_from(&mut self, source: &Self) {
        // Select each byte instead of copying and then clearing the tail: a variable-length clear calls memset, and
        // the whole-value read that follows cannot be forwarded from its stores. This runs for every printed character.
        let len = usize::from(source.len);
        let bytes = array::from_fn(|index| if index < len { source.bytes[index] } else { 0 });
        *self = Self {
            bytes,
            ..*source
        };
    }

    /// Starts a 2–4 byte sequence; other lead bytes leave the character empty.
    /// Port of `utf8_open()`, resetting all previous storage and decode progress before checking the lead.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_text::utf8::utf8_char::{Utf8Char, Utf8DecodeStatus};
    ///
    /// let mut character = Utf8Char::from_byte(b'q');
    /// assert_eq!(character.open(0xe4), Utf8DecodeStatus::UTF8_MORE);
    /// assert_eq!(character.len(), 3);
    /// assert_eq!(character.decoded_len(), 1);
    /// assert_eq!(character.open(b'A'), Utf8DecodeStatus::UTF8_ERROR);
    /// assert!(character.is_empty());
    /// assert_eq!(character.decoded_len(), 0);
    /// assert_eq!(character.stored_bytes(), &[0; Utf8Char::CAPACITY]);
    /// ```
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
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_text::utf8::utf8_char::{Utf8Char, Utf8DecodeStatus};
    ///
    /// let mut character = Utf8Char::EMPTY;
    /// # assert_eq!(character.open(0xe4), Utf8DecodeStatus::UTF8_MORE);
    /// assert_eq!(character.append_byte(b'A'), Ok(Utf8DecodeStatus::UTF8_MORE));
    /// assert_eq!(character.append_byte(0xb8), Ok(Utf8DecodeStatus::UTF8_ERROR));
    /// assert_eq!(character.as_bytes(), b"\xe4A\xb8");
    /// assert_eq!(character.decoded_len(), 3);
    /// let overflow = character.append_byte(0x96);
    /// assert!(overflow.is_err());
    /// ```
    #[inline]
    pub fn append_byte(&mut self, byte: u8) -> Result<Utf8DecodeStatus, DecodeOverflow> {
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
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_text::utf8::utf8_char::Utf8Char;
    ///
    /// let nul = Utf8Char::from_codepoint(0).unwrap();
    /// assert_eq!(nul.as_bytes(), b"\0");
    /// let extended = Utf8Char::from_codepoint(0x7fff_ffff).unwrap();
    /// assert_eq!(extended.as_bytes(), b"\xfd\xbf\xbf\xbf\xbf\xbf");
    /// assert_eq!(extended.width(), 1);
    /// assert!(Utf8Char::from_codepoint(0xd800).is_none());
    /// assert!(Utf8Char::from_codepoint(0x8000_0000).is_none());
    /// ```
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
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_text::utf8::utf8_char::Utf8Char;
    ///
    /// let joined = Utf8Char::from_parts("\u{1f468}\u{200d}".as_bytes(), 2);
    /// assert!(joined.ends_with_zwj());
    /// assert!(!joined.is_zwj());
    /// assert!(!Utf8Char::from_byte(b'A').ends_with_zwj());
    /// ```
    pub fn ends_with_zwj(&self) -> bool {
        self.as_bytes()
            .ends_with(ZERO_WIDTH_JOINER)
    }
    /// Whether the complete declared sequence is exactly the UTF-8 encoding of U+200D.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_text::utf8::utf8_char::Utf8Char;
    ///
    /// assert!(Utf8Char::from_parts("\u{200d}".as_bytes(), 0).is_zwj());
    /// let joined = Utf8Char::from_parts("a\u{200d}".as_bytes(), 1);
    /// assert!(!joined.is_zwj());
    /// assert!(joined.ends_with_zwj());
    /// ```
    pub fn is_zwj(&self) -> bool {
        self.as_bytes() == ZERO_WIDTH_JOINER
    }
    /// Whether the complete declared sequence is U+FE0F, the emoji presentation selector.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_text::utf8::utf8_char::Utf8Char;
    ///
    /// assert!(Utf8Char::from_parts("\u{fe0f}".as_bytes(), 0).is_emoji_variation_selector());
    /// assert!(!Utf8Char::from_parts("\u{fe0e}".as_bytes(), 0).is_emoji_variation_selector());
    /// assert!(!Utf8Char::from_parts("a\u{fe0f}".as_bytes(), 1).is_emoji_variation_selector());
    /// ```
    pub fn is_emoji_variation_selector(&self) -> bool {
        self.as_bytes() == EMOJI_VARIATION_SELECTOR
    }
    /// Whether the complete declared sequence is U+3164, the Hangul filler used by terminal width rules.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_text::utf8::utf8_char::Utf8Char;
    ///
    /// assert!(Utf8Char::from_parts("\u{3164}".as_bytes(), 2).is_hangul_filler());
    /// assert!(!Utf8Char::from_byte(b' ').is_hangul_filler());
    /// assert!(!Utf8Char::from_parts("a\u{3164}".as_bytes(), 2).is_hangul_filler());
    /// ```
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
///
/// # Examples
///
/// ```
/// use soma_text::utf8::utf8_char::decode_codepoint;
///
/// assert_eq!(decode_codepoint("é!".as_bytes()), Some(0xe9));
/// assert_eq!(decode_codepoint(b"\xfd\xbf\xbf\xbf\xbf\xbf"), Some(0x7fff_ffff));
/// assert_eq!(decode_codepoint(b""), None);
/// assert_eq!(decode_codepoint(b"\0"), None);
/// assert_eq!(decode_codepoint(b"\xe4\xb8"), None);
/// assert_eq!(decode_codepoint(b"\xc2A"), None);
/// assert_eq!(decode_codepoint(b"\xe0\x80\x80"), None);
/// assert_eq!(decode_codepoint(b"\xed\xa0\x80"), None);
/// ```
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
///
/// # Examples
///
/// ```
/// use soma_text::utf8::utf8_char::single_codepoint;
///
/// assert_eq!(single_codepoint("é".as_bytes()), Some(0xe9));
/// assert_eq!(single_codepoint(b"ab"), None);
/// assert_eq!(single_codepoint("e\u{301}".as_bytes()), None);
/// assert_eq!(single_codepoint(b""), None);
/// assert_eq!(single_codepoint(b"\0"), None);
/// assert_eq!(single_codepoint(b"\xff"), None);
/// assert_eq!(single_codepoint(b"\xe4\xb8"), None);
/// ```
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
    fn copy_from_keeps_every_counted_byte_and_clears_only_the_tail() {
        let full = Utf8Char::from_parts(&[b'f'; Utf8Char::CAPACITY], 2);
        let mut shortened = Utf8Char::from_parts(b"abc", 1);
        shortened.set_bytes(b"x");
        let mut target = Utf8Char::from_parts(&[b'z'; Utf8Char::CAPACITY], 1);

        target.copy_from(&full);
        assert_eq!(target.bytes, full.bytes);
        assert_eq!((target.decoded, target.len, target.width), (full.decoded, full.len, full.width));

        target.copy_from(&shortened);
        assert_eq!(target.as_bytes(), b"x");
        assert_eq!(&target.bytes[1..], &[0; Utf8Char::CAPACITY - 1]);
        assert_eq!(
            (target.decoded, target.len, target.width),
            (shortened.decoded, shortened.len, shortened.width)
        );
        assert_eq!(&shortened.bytes[..3], b"xbc", "the source keeps its stale tail");

        target.copy_from(&Utf8Char::EMPTY);
        assert_eq!(target.bytes, [0; Utf8Char::CAPACITY]);
        assert!(target.is_empty());
    }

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
