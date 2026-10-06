//! UTF-8 characters as terminal cells hold them.
//!
//! A cell stores its character packed into a 32-bit [`PackedUtf8Char`]; characters too long to
//! pack are kept in a registry and the packed form carries their index instead. Display
//! widths come from Unicode, except for code points with a width override: tmux's
//! defaults and the `codepoint-widths` option.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ops::RangeInclusive;

use unicode_width::UnicodeWidthChar;

use crate::app::log::LogBytes;
use crate::platform::compat::strtonum::strtonum;
use crate::platform::compat::vis::{VisFlags, vis_into};
use crate::platform::is_c_space;
use crate::terminal::grid::PackedUtf8Char;

// glibc accepts extended UTF-8 beyond Unicode scalars, up to signed 32-bit wchar's limit.
const MAX_CODEPOINT: u32 = 0x7fff_ffff;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Utf8DecodeStatus(u32);
impl Utf8DecodeStatus {
    pub const UTF8_MORE: Self = Self(0);
    pub const UTF8_DONE: Self = Self(1);
    pub const UTF8_ERROR: Self = Self(2);
}

/// One character as a terminal cell holds it: up to [`Utf8Char::CAPACITY`] bytes of
/// UTF-8 (a code point plus any combining sequence) and its display width.
///
/// A zero length means "no character"; arrays built by [`Utf8State::characters`] end with one.
/// Between [`Self::open`] and the [`Self::append`] that finishes a character the value also
/// carries decode progress: the length is the expected size and
/// [`decoded_len`](Self::decoded_len) counts the bytes received so far.
///
/// Stored bytes past the length are kept as written rather than cleared: the packed
/// `PackedUtf8Char` form of a short character copies its first three stored bytes whatever
/// the length, so they are observable through the grid.
#[derive(Copy, Clone)]
pub struct Utf8Char {
    // `len` is the character length and never exceeds `CAPACITY`. While
    // `open`/`append` are still collecting a sequence, `decoded`
    // counts the bytes received so far.
    bytes: [u8; Utf8Char::CAPACITY],
    decoded: u8,
    len: u8,
    width: u8,
}

impl Utf8Char {
    pub const CAPACITY: usize = 32;

    /// No character: zero length, zero width.
    pub const EMPTY: Self = Self {
        bytes: [0; Self::CAPACITY],
        decoded: 0,
        len: 0,
        width: 0,
    };

    /// A single byte one column wide.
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

    /// A complete character made of `bytes` and `width` columns wide.
    ///
    /// # Panics
    ///
    /// If `bytes` is longer than [`Self::CAPACITY`].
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

    /// No character, but with `byte` left in the storage.
    ///
    /// The padding cell uses this: the grid's packed form of a short character keeps
    /// its first stored bytes, so the marker survives storing and reading the cell.
    #[inline]
    #[must_use]
    pub const fn placeholder(byte: u8) -> Self {
        let mut value = Self::EMPTY;
        value.bytes[0] = byte;
        value
    }

    #[inline]
    #[must_use]
    pub const fn len(&self) -> usize {
        self.len as usize
    }

    #[inline]
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[inline]
    #[must_use]
    pub const fn width(&self) -> u8 {
        self.width
    }

    #[inline]
    pub fn set_width(&mut self, width: u8) {
        self.width = width;
    }

    /// Bytes received so far by [`Self::open`]/[`Self::append`], which is how far a caller
    /// backs up after a sequence turns out to be invalid or cut short.
    #[inline]
    #[must_use]
    pub const fn decoded_len(&self) -> usize {
        self.decoded as usize
    }

    #[inline]
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.len as usize]
    }

    /// Complete storage, including bytes retained past the current character length.
    pub(crate) fn stored_bytes(&self) -> &[u8; Self::CAPACITY] {
        &self.bytes
    }

    /// The first stored byte, whatever the length; see [`Self::placeholder`].
    #[inline]
    #[must_use]
    pub const fn first_byte(&self) -> u8 {
        self.bytes[0]
    }

    /// Replaces the character's bytes, keeping its width.
    ///
    /// # Panics
    ///
    /// If `bytes` is longer than [`Self::CAPACITY`].
    #[inline]
    pub fn set_bytes(&mut self, bytes: &[u8]) {
        assert!(bytes.len() <= Self::CAPACITY, "UTF-8 character too long");
        self.bytes[..bytes.len()].copy_from_slice(bytes);
        self.len = bytes.len() as u8;
    }

    /// Appends `bytes` to the character (a combining sequence), keeping its width.
    ///
    /// # Panics
    ///
    /// If the result would be longer than [`Self::CAPACITY`].
    #[inline]
    pub fn push_bytes(&mut self, bytes: &[u8]) {
        let start = self.len as usize;
        let end = start + bytes.len();
        assert!(end <= Self::CAPACITY, "UTF-8 character too long");
        self.bytes[start..end].copy_from_slice(bytes);
        self.len = end as u8;
    }

    /// Copies `source`, clearing stored bytes past its length so the result packs like a
    /// freshly decoded character.
    #[inline]
    pub fn copy_from(&mut self, source: &Self) {
        let mut copy = *source;
        copy.bytes[copy.len as usize..].fill(0);
        *self = copy;
    }

    /// Starts collecting a multi-byte UTF-8 sequence at `byte`.
    #[inline]
    pub fn open(&mut self, byte: u8) -> Utf8DecodeStatus {
        start_character(self, byte)
    }

    /// Adds the next byte to a sequence started by [`Self::open`].
    #[inline]
    pub(crate) fn append(&mut self, utf8: &Utf8State, byte: u8) -> Utf8DecodeStatus {
        append_byte(self, byte, WidthLookup::Measure(utf8))
    }

    /// Whether any code point in the stored character is Unicode whitespace.
    #[inline]
    pub fn has_whitespace(&self) -> bool {
        has_whitespace(self)
    }

    /// Whether the character ends with a zero width joiner, so the next one joins it.
    pub fn ends_with_zwj(&self) -> bool {
        self.as_bytes()
            .ends_with(ZERO_WIDTH_JOINER)
    }

    /// Whether the character is exactly a zero width joiner.
    pub fn is_zwj(&self) -> bool {
        self.as_bytes() == ZERO_WIDTH_JOINER
    }

    /// Whether the character is the emoji variation selector.
    pub fn is_emoji_variation_selector(&self) -> bool {
        self.as_bytes() == EMOJI_VARIATION_SELECTOR
    }

    /// Whether the character is the Hangul filler.
    pub fn is_hangul_filler(&self) -> bool {
        self.as_bytes() == HANGUL_FILLER
    }
}

/// U+200D ZERO WIDTH JOINER.
const ZERO_WIDTH_JOINER: &[u8] = "\u{200d}".as_bytes();
/// U+FE0F VARIATION SELECTOR-16, emoji presentation.
const EMOJI_VARIATION_SELECTOR: &[u8] = "\u{fe0f}".as_bytes();
/// U+3164 HANGUL FILLER.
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

/// Characters too long for the packed `PackedUtf8Char` form, indexed in the order they were
/// first packed.
///
/// Grid cells store the indices, so an index keeps naming the same bytes for the life of
/// the role and entries are never removed.
#[derive(Default)]
struct CharacterRegistry {
    /// Each character's bytes, zero-padded, at its index.
    bytes_by_index: Vec<[u8; Utf8Char::CAPACITY]>,
    index_by_bytes: BTreeMap<Box<[u8]>, u32>,
}

impl CharacterRegistry {
    /// The packed form has 24 bits for the index.
    const INDEX_LIMIT: usize = 1 << 24;

    /// The index of `bytes`, registering them first if they are new; `None` once every
    /// index is taken.
    fn index_of(&mut self, bytes: &[u8]) -> Option<u32> {
        if let Some(&index) = self
            .index_by_bytes
            .get(bytes)
        {
            crate::log_debug!("utf8_put_item: found {} = {}", LogBytes(until_nul(bytes)), index);
            return Some(index);
        }
        let characters = &mut self.bytes_by_index;
        let index = characters.len();
        if index == Self::INDEX_LIMIT {
            return None;
        }

        let index = index as u32;
        let mut stored = [0; Utf8Char::CAPACITY];
        stored[..bytes.len()].copy_from_slice(bytes);
        characters.push(stored);
        self.index_by_bytes
            .insert(bytes.into(), index);
        crate::log_debug!("utf8_put_item: added {} = {}", LogBytes(until_nul(bytes)), index);
        Some(index)
    }

    fn bytes_at(&self, index: u32) -> Option<&[u8; Utf8Char::CAPACITY]> {
        self.bytes_by_index
            .get(index as usize)
    }
}

/// Role-local terminal character identities and width overrides.
#[derive(Default)]
pub(crate) struct Utf8State {
    character_registry: RefCell<CharacterRegistry>,
    width_overrides: RefCell<BTreeMap<u32, u8>>,
}

impl Utf8State {
    /// Packs inline bytes or a role-local registry index.
    pub(crate) fn pack(&self, character: &Utf8Char) -> Option<PackedUtf8Char> {
        if character.width > 2 {
            crate::fatalx!("invalid UTF-8 width: {}", character.width);
        }
        let index = if character.len <= 3 {
            // Stored bytes past a shorter length are packed too; see `Utf8Char`.
            u32::from_le_bytes([character.bytes[0], character.bytes[1], character.bytes[2], 0])
        } else {
            let mut registry = self
                .character_registry
                .borrow_mut();
            registry.index_of(character.as_bytes())?
        };
        let packed = packed_header(u32::from(character.len), u32::from(character.width)) | index;
        crate::log_debug!(
            "utf8_from_data: ({} {} {}) -> {:08x}",
            character.width,
            character.len,
            LogBytes(until_nul(character.as_bytes())),
            packed
        );
        Some(packed)
    }

    /// Uses width-preserving blanks when the registry has no room for a character.
    pub(crate) fn pack_or_blank(&self, character: &Utf8Char) -> (Utf8DecodeStatus, PackedUtf8Char) {
        match self.pack(character) {
            Some(packed) => (Utf8DecodeStatus::UTF8_DONE, packed),
            None => (Utf8DecodeStatus::UTF8_ERROR, blank_packed(character.width)),
        }
    }

    /// Restores inline bytes or a character from this role's registry.
    pub(crate) fn unpack(&self, packed: PackedUtf8Char) -> Utf8Char {
        let len = ((packed >> 24) & 0x1f) as u8;
        let mut character = Utf8Char {
            bytes: [0; Utf8Char::CAPACITY],
            decoded: len,
            len,
            // A zero width header decodes to 255, as in C's unsigned packed format.
            width: ((packed >> 29) as u8).wrapping_sub(1),
        };
        let len = usize::from(len);
        if len <= 3 {
            character.bytes[..3].copy_from_slice(&packed.to_le_bytes()[..3]);
        } else {
            let registry = self
                .character_registry
                .borrow();
            match registry.bytes_at(packed & 0xffffff) {
                Some(stored) => character.bytes[..len].copy_from_slice(&stored[..len]),
                None => character.bytes[..len].fill(b' '),
            }
        }
        crate::log_debug!(
            "utf8_to_data: {:08x} -> ({} {} {})",
            packed,
            character.width,
            character.len,
            LogBytes(until_nul(character.as_bytes()))
        );
        character
    }

    fn replace_width_overrides(&self, overrides: BTreeMap<u32, u8>) {
        *self
            .width_overrides
            .borrow_mut() = overrides;
    }

    /// Whether `text` consists only of complete UTF-8 characters and printable ASCII.
    pub(crate) fn is_valid(&self, text: &[u8]) -> bool {
        self.text_pieces(until_nul(text))
            .all(|piece| match piece {
                TextPiece::Character(_) => true,
                TextPiece::Byte(byte) => is_printable_ascii(byte),
            })
    }

    /// A copy of `text` with each character replaced by one `_` per column and
    /// each byte other than printable ASCII by `_`.
    pub(crate) fn sanitize(&self, text: &[u8]) -> Vec<u8> {
        let text = until_nul(text);
        // A character is never wider than its bytes, so the result is no longer than `text`.
        let mut sanitized = Vec::with_capacity(text.len());
        for piece in self.text_pieces(text) {
            match piece {
                TextPiece::Character(character) => {
                    // tmux grows its buffer by the width before writing, a fatal zero-size
                    // allocation when a zero-width character comes first.
                    if sanitized.is_empty() && character.width == 0 {
                        crate::fatalx!("xreallocarray: zero size");
                    }
                    sanitized.resize(sanitized.len() + usize::from(character.width), b'_');
                }
                TextPiece::Byte(byte) => sanitized.push(if is_printable_ascii(byte) { byte } else { b'_' }),
            }
        }
        sanitized
    }

    /// Splits `text` into characters, a byte that starts none becoming a
    /// one-column character of its own, followed by an empty terminator.
    pub(crate) fn characters(&self, text: &[u8]) -> Vec<Utf8Char> {
        let text = until_nul(text);
        // At most one character per byte, plus the terminator.
        let mut characters = Vec::with_capacity(text.len() + 1);
        let pieces = self.text_pieces(text);
        characters.extend(pieces.map(Utf8Char::from));
        characters.push(Utf8Char::EMPTY);
        characters
    }

    /// Columns taken by `text` before its first NUL.
    pub(crate) fn width(&self, text: &[u8]) -> u32 {
        self.text_pieces(until_nul(text))
            .fold(0, |width: u32, piece| {
                let columns = match piece {
                    TextPiece::Character(character) => u32::from(character.width),
                    TextPiece::Byte(byte) => is_printable_ascii(byte).into(),
                };
                // Wraps like C: an external string's column total is a u32 sum.
                width.wrapping_add(columns)
            })
    }

    /// A copy of `text` with spaces after it up to `width` columns.
    pub(crate) fn pad(&self, text: &[u8], width: u32) -> Vec<u8> {
        let text = until_nul(text);
        let padding = self.padding_to(text, width);
        let mut padded = Vec::with_capacity(text.len() + padding);
        padded.extend_from_slice(text);
        padded.resize(text.len() + padding, b' ');
        padded
    }

    /// A copy of `text` with spaces before it up to `width` columns.
    pub(crate) fn rpad(&self, text: &[u8], width: u32) -> Vec<u8> {
        let text = until_nul(text);
        let padding = self.padding_to(text, width);
        let mut padded = Vec::with_capacity(text.len() + padding);
        padded.resize(padding, b' ');
        padded.extend_from_slice(text);
        padded
    }

    /// Whether `text`, split as [`Self::characters`] would, contains `character`.
    pub(crate) fn contains(&self, text: &[u8], character: &Utf8Char) -> bool {
        let wanted = character.as_bytes();
        self.text_pieces(until_nul(text))
            .any(|piece| Utf8Char::from(piece).as_bytes() == wanted)
    }

    /// Escapes terminal text with `vis(3)`, passing complete UTF-8 characters through unchanged.
    pub(crate) fn strvis(&self, text: &[u8], flags: VisFlags) -> Vec<u8> {
        self.text_pieces(text)
            .strvis(flags)
    }

    /// Appends escaped terminal text, leaving complete UTF-8 characters unchanged.
    pub(crate) fn strvis_into(&self, out: &mut Vec<u8>, text: &[u8], flags: VisFlags) {
        self.text_pieces(text)
            .strvis_into(out, flags);
    }

    fn padding_to(&self, text: &[u8], width: u32) -> usize {
        width.saturating_sub(self.width(text)) as usize
    }

    fn text_pieces<'a>(&'a self, text: &'a [u8]) -> TextPieces<'a> {
        TextPieces {
            rest: text,
            width_lookup: WidthLookup::Measure(self),
        }
    }
}

/// tmux's own widths for emoji and modifiers whose width terminals agree on but `wcwidth`
/// may not; the `codepoint-widths` option can still replace them.
#[rustfmt::skip]
const DEFAULT_WIDTH_OVERRIDES: [(u32, u8); 162] = [
    (0x261d, 2), (0x26f9, 2), (0x270a, 2), (0x270b, 2), (0x270c, 2), (0x270d, 2),
    (0x1f1e6, 1), (0x1f1e7, 1), (0x1f1e8, 1), (0x1f1e9, 1), (0x1f1ea, 1), (0x1f1eb, 1),
    (0x1f1ec, 1), (0x1f1ed, 1), (0x1f1ee, 1), (0x1f1ef, 1), (0x1f1f0, 1), (0x1f1f1, 1),
    (0x1f1f2, 1), (0x1f1f3, 1), (0x1f1f4, 1), (0x1f1f5, 1), (0x1f1f6, 1), (0x1f1f7, 1),
    (0x1f1f8, 1), (0x1f1f9, 1), (0x1f1fa, 1), (0x1f1fb, 1), (0x1f1fc, 1), (0x1f1fd, 1),
    (0x1f1fe, 1), (0x1f1ff, 1), (0x1f385, 2), (0x1f3c2, 2), (0x1f3c3, 2), (0x1f3c4, 2),
    (0x1f3c7, 2), (0x1f3ca, 2), (0x1f3cb, 2), (0x1f3cc, 2), (0x1f3fb, 2), (0x1f3fc, 2),
    (0x1f3fd, 2), (0x1f3fe, 2), (0x1f3ff, 2), (0x1f442, 2), (0x1f443, 2), (0x1f446, 2),
    (0x1f447, 2), (0x1f448, 2), (0x1f449, 2), (0x1f44a, 2), (0x1f44b, 2), (0x1f44c, 2),
    (0x1f44d, 2), (0x1f44e, 2), (0x1f44f, 2), (0x1f450, 2), (0x1f466, 2), (0x1f467, 2),
    (0x1f468, 2), (0x1f469, 2), (0x1f46b, 2), (0x1f46c, 2), (0x1f46d, 2), (0x1f46e, 2),
    (0x1f470, 2), (0x1f471, 2), (0x1f472, 2), (0x1f473, 2), (0x1f474, 2), (0x1f475, 2),
    (0x1f476, 2), (0x1f477, 2), (0x1f478, 2), (0x1f47c, 2), (0x1f481, 2), (0x1f482, 2),
    (0x1f483, 2), (0x1f485, 2), (0x1f486, 2), (0x1f487, 2), (0x1f48f, 2), (0x1f491, 2),
    (0x1f4aa, 2), (0x1f574, 2), (0x1f575, 2), (0x1f57a, 2), (0x1f590, 2), (0x1f595, 2),
    (0x1f596, 2), (0x1f645, 2), (0x1f646, 2), (0x1f647, 2), (0x1f64b, 2), (0x1f64c, 2),
    (0x1f64d, 2), (0x1f64e, 2), (0x1f64f, 2), (0x1f6a3, 2), (0x1f6b4, 2), (0x1f6b5, 2),
    (0x1f6b6, 2), (0x1f6c0, 2), (0x1f6cc, 2), (0x1f90c, 2), (0x1f90f, 2), (0x1f918, 2),
    (0x1f919, 2), (0x1f91a, 2), (0x1f91b, 2), (0x1f91c, 2), (0x1f91d, 2), (0x1f91e, 2),
    (0x1f91f, 2), (0x1f926, 2), (0x1f930, 2), (0x1f931, 2), (0x1f932, 2), (0x1f933, 2),
    (0x1f934, 2), (0x1f935, 2), (0x1f936, 2), (0x1f937, 2), (0x1f938, 2), (0x1f939, 2),
    (0x1f93d, 2), (0x1f93e, 2), (0x1f977, 2), (0x1f9b5, 2), (0x1f9b6, 2), (0x1f9b8, 2),
    (0x1f9b9, 2), (0x1f9bb, 2), (0x1f9cd, 2), (0x1f9ce, 2), (0x1f9cf, 2), (0x1f9d1, 2),
    (0x1f9d2, 2), (0x1f9d3, 2), (0x1f9d4, 2), (0x1f9d5, 2), (0x1f9d6, 2), (0x1f9d7, 2),
    (0x1f9d8, 2), (0x1f9d9, 2), (0x1f9da, 2), (0x1f9db, 2), (0x1f9dc, 2), (0x1f9dd, 2),
    (0x1fac3, 2), (0x1fac4, 2), (0x1fac5, 2), (0x1faf0, 2), (0x1faf1, 2), (0x1faf2, 2),
    (0x1faf3, 2), (0x1faf4, 2), (0x1faf5, 2), (0x1faf6, 2), (0x1faf7, 2), (0x1faf8, 2),
];

/// Rebuilds the width overrides: tmux's defaults, then each `codepoint-widths` entry in
/// order, a later entry replacing an earlier width. Malformed entries are skipped.
pub(crate) fn utf8_update_width_cache(core: &crate::app::core::CoreState) {
    let mut overrides = BTreeMap::new();
    overrides.extend(DEFAULT_WIDTH_OVERRIDES);

    let entries = core
        .global_options()
        .borrow()
        .array_items(b"codepoint-widths");
    for (_, entry) in entries {
        if let Some((codepoints, width)) = parse_width_override(&entry) {
            for codepoint in codepoints {
                crate::log_debug!("Unicode width cache: {:08X}={}", codepoint, width);
                overrides.insert(codepoint, width);
            }
        }
    }
    core.utf8()
        .replace_width_overrides(overrides);
}

/// Parses one `codepoint-widths` entry, `U+XXXX=W`, `U+XXXX-U+YYYY=W` or `<character>=W`
/// with a width from 0 to 2, into the code points it covers and their width.
fn parse_width_override(entry: &[u8]) -> Option<(RangeInclusive<u32>, u8)> {
    let equals = entry
        .iter()
        .position(|&byte| byte == b'=')?;
    let (name, width) = (&entry[..equals], &entry[equals + 1..]);
    let width = strtonum(width, 0, 2).ok()? as u8;
    let codepoints = match name.strip_prefix(b"U+") {
        Some(hex) => codepoint_range(hex)?,
        None => {
            let codepoint = named_character(name)?;
            codepoint..=codepoint
        }
    };
    Some((codepoints, width))
}

/// `XXXX` or `XXXX-U+YYYY` after the leading `U+`. Each number goes through `strtoull` as
/// in tmux, so leading spaces, a `+` and a `0x` prefix are accepted.
fn codepoint_range(hex: &[u8]) -> Option<RangeInclusive<u32>> {
    if hex.contains(&0) {
        return None;
    }
    let (start, rest) = parse_codepoint(hex)?;
    if rest.is_empty() {
        return Some(start..=start);
    }
    let (end, rest) = parse_codepoint(rest.strip_prefix(b"-U+")?)?;
    if !rest.is_empty() || end < start {
        return None;
    }
    Some(start..=end)
}

/// A non-zero hexadecimal code point at the start of `text` and the bytes after it.
fn parse_codepoint(text: &[u8]) -> Option<(u32, &[u8])> {
    let (value, consumed) = hex_prefix(text);
    let codepoint = u32::try_from(value).ok()?;
    (1..=MAX_CODEPOINT)
        .contains(&codepoint)
        .then_some((codepoint, &text[consumed..]))
}

/// strtoull's base-16 prefix rule, including signed values and saturation after overflow.
fn hex_prefix(text: &[u8]) -> (u64, usize) {
    let mut index = text
        .iter()
        .take_while(|&&byte| is_c_space(byte))
        .count();
    let negative = text.get(index) == Some(&b'-');
    if matches!(text.get(index), Some(b'+' | b'-')) {
        index += 1;
    }
    let rest = &text[index..];
    if (rest.starts_with(b"0x") || rest.starts_with(b"0X"))
        && rest
            .get(2)
            .is_some_and(u8::is_ascii_hexdigit)
    {
        index += 2;
    }
    let digits_start = index;
    let mut value = Some(0u64);
    for &byte in &text[index..] {
        let Some(digit) = char::from(byte).to_digit(16) else {
            break;
        };
        value = value.and_then(|value| {
            value
                .checked_mul(16)?
                .checked_add(u64::from(digit))
        });
        index += 1;
    }
    if index == digits_start {
        return (0, 0);
    }
    let value = match value {
        // strtoull accepts a leading minus and negates the parsed magnitude modulo u64.
        Some(value) if negative => value.wrapping_neg(),
        Some(value) => value,
        None => u64::MAX,
    };
    (value, index)
}

/// The code point of `name` when it is exactly one character.
fn named_character(name: &[u8]) -> Option<u32> {
    // The entry is what gives the character a width, so its current width (or lack of
    // one) must not reject it.
    let mut pieces = TextPieces {
        rest: name,
        width_lookup: WidthLookup::Skip,
    };
    let character = Utf8Char::from(pieces.next()?);
    if character.len() != name.len() {
        return None;
    }
    decode_codepoint(character.as_bytes())
}

/// Length starts at bit 24, width plus one at bit 29; the low 24 bits hold bytes or a registry index.
#[inline]
const fn packed_header(len: u32, width: u32) -> PackedUtf8Char {
    (len << 24) | ((width + 1) << 29)
}

/// What a character that cannot be packed is stored as: nothing when it is zero width,
/// otherwise one or two spaces in a one-column cell.
#[inline]
const fn blank_packed(width: u8) -> PackedUtf8Char {
    match width {
        0 => packed_header(0, 0),
        1 => packed_header(1, 1) | 0x20,
        _ => packed_header(1, 1) | 0x2020,
    }
}

/// The packed form of the single one-column byte `ch`.
#[inline]
#[must_use]
pub const fn utf8_build_one(ch: u8) -> PackedUtf8Char {
    packed_header(1, 1) | ch as PackedUtf8Char
}

impl Utf8State {
    fn character_width(&self, character: &Utf8Char) -> Option<u8> {
        character_to_wide(character).map(|codepoint| self.wide_width(codepoint))
    }

    /// Uses this role's width override before Unicode's widths and tmux's control-character fallback.
    fn wide_width(&self, codepoint: u32) -> u8 {
        let override_width = self
            .width_overrides
            .borrow()
            .get(&codepoint)
            .copied();
        if let Some(width) = override_width {
            crate::log_debug!("cached width for {:08X} is {}", codepoint, width);
            return width;
        }
        if let Some(width) = char::from_u32(codepoint).and_then(UnicodeWidthChar::width) {
            return width as u8;
        }
        if (0x80..=0x9f).contains(&codepoint) { 0 } else { 1 }
    }
}

/// The first code point of `character`, including glibc's extended UTF-8 range.
pub(crate) fn character_to_wide(character: &Utf8Char) -> Option<u32> {
    let bytes = character.as_bytes();
    let codepoint = decode_codepoint(bytes)?;
    crate::log_debug!("UTF-8 {} is U+{:06X}", LogBytes(until_nul(bytes)), codepoint);
    Some(codepoint)
}

/// glibc accepts shortest-form UTF-8 up to i32::MAX, but not NUL or UTF-16 surrogates.
fn decode_codepoint(bytes: &[u8]) -> Option<u32> {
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

/// Whether any code point in `character` is Unicode whitespace. A sequence that does not
/// decode ends the search with no.
fn has_whitespace(character: &Utf8Char) -> bool {
    let mut rest = character.as_bytes();
    while let Some(&first) = rest.first() {
        let size = match first {
            0x00..=0x7f => 1,
            0xc2..=0xdf => 2,
            0xe0..=0xef => 3,
            0xf0..=0xf4 => 4,
            _ => return false,
        };
        let Some((sequence, after)) = rest.split_at_checked(size) else {
            return false;
        };
        let codepoint = if size == 1 {
            u32::from(first)
        } else {
            let Some(codepoint) = character_to_wide(&Utf8Char::from_parts(sequence, 0)) else {
                return false;
            };
            codepoint
        };
        if matches!(
            codepoint,
            0x09..=0x0d
                | 0x20
                | 0x85
                | 0xa0
                | 0x1680
                | 0x2000..=0x200a
                | 0x2028
                | 0x2029
                | 0x202f
                | 0x205f
                | 0x3000
        ) {
            return true;
        }
        rest = after;
    }
    false
}

impl Utf8Char {
    /// Encodes glibc's 1–6 byte UTF-8 range with an initial one-column width, without a width lookup.
    /// NUL is retained for command escapes; [`Self::from_wide`] measures display characters instead.
    pub(crate) fn from_codepoint(codepoint: u32) -> Option<Self> {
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

    /// Encodes `codepoint` as UTF-8 and records its display width.
    pub(crate) fn from_wide(utf8: &Utf8State, codepoint: u32) -> Option<Self> {
        let mut character = Self::from_codepoint(codepoint)?;
        character.width = utf8.character_width(&character)?;
        Some(character)
    }
}

/// Whether finishing a character looks up its display width.
#[derive(Clone, Copy)]
enum WidthLookup<'a> {
    /// Look it up and reject the character when there is none.
    Measure(&'a Utf8State),
    /// Leave the width alone; the character is accepted if its bytes are complete.
    Skip,
}

/// Starts decoding a character at `byte`, the lead byte of a 2-, 3- or 4-byte sequence
/// (C2-DF, E0-EF, F0-F4). Any other byte is `UTF8_ERROR` and leaves `character` empty.
fn start_character(character: &mut Utf8Char, byte: u8) -> Utf8DecodeStatus {
    *character = Utf8Char::EMPTY;
    character.len = match byte {
        0xc2..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf4 => 4,
        _ => return Utf8DecodeStatus::UTF8_ERROR,
    };
    append_byte(character, byte, WidthLookup::Skip);
    Utf8DecodeStatus::UTF8_MORE
}

/// Adds the next byte of the sequence `character` is collecting. The result is
/// `UTF8_MORE` until all bytes are in, then `UTF8_DONE`, or `UTF8_ERROR` when a byte was
/// not a continuation byte or the width lookup rejects the character.
fn append_byte(character: &mut Utf8Char, byte: u8, width_lookup: WidthLookup<'_>) -> Utf8DecodeStatus {
    if character.decoded >= character.len {
        crate::fatalx!("UTF-8 character overflow");
    }
    // A non-continuation byte is only reported once the expected length is in, so
    // callers back up over the whole sequence.
    if character.decoded != 0 && byte & 0xc0 != 0x80 {
        character.width = 0xff;
    }
    character.bytes[usize::from(character.decoded)] = byte;
    character.decoded += 1;
    if character.decoded != character.len {
        return Utf8DecodeStatus::UTF8_MORE;
    }

    let width = match width_lookup {
        WidthLookup::Skip => return Utf8DecodeStatus::UTF8_DONE,
        // A bad continuation byte fails before any width lookup.
        _ if character.width == 0xff => return Utf8DecodeStatus::UTF8_ERROR,
        WidthLookup::Measure(utf8) => utf8.character_width(character),
    };
    match width {
        Some(width) => {
            character.width = width;
            Utf8DecodeStatus::UTF8_DONE
        }
        None => Utf8DecodeStatus::UTF8_ERROR,
    }
}

/// A byte string read as terminal text.
enum TextPiece {
    /// A complete UTF-8 character.
    Character(Utf8Char),
    /// A byte that does not start one. This includes the first byte of a sequence that
    /// turned out invalid or cut short; reading resumes at the byte after it.
    Byte(u8),
}

impl From<TextPiece> for Utf8Char {
    /// The character, or the byte as a one-column character.
    #[inline]
    fn from(piece: TextPiece) -> Self {
        match piece {
            TextPiece::Character(character) => character,
            TextPiece::Byte(byte) => Self::from_byte(byte),
        }
    }
}

/// The [`TextPiece`]s of a byte string, in order.
struct TextPieces<'a> {
    rest: &'a [u8],
    width_lookup: WidthLookup<'a>,
}

impl Iterator for TextPieces<'_> {
    type Item = TextPiece;

    fn next(&mut self) -> Option<TextPiece> {
        let (&first, after) = self
            .rest
            .split_first()?;
        let mut character = Utf8Char::EMPTY;
        if start_character(&mut character, first) == Utf8DecodeStatus::UTF8_MORE {
            let mut state = Utf8DecodeStatus::UTF8_MORE;
            for &byte in after {
                state = append_byte(&mut character, byte, self.width_lookup);
                if state != Utf8DecodeStatus::UTF8_MORE {
                    break;
                }
            }
            if state == Utf8DecodeStatus::UTF8_DONE {
                self.rest = &self.rest[character.len()..];
                return Some(TextPiece::Character(character));
            }
        }
        self.rest = after;
        Some(TextPiece::Byte(first))
    }
}

/// Space to `~`: the bytes the text helpers pass through unchanged.
#[inline]
const fn is_printable_ascii(byte: u8) -> bool {
    matches!(byte, 0x20..=0x7e)
}

/// The bytes a C `%.*s` prints: up to the first NUL.
#[inline]
pub(crate) fn until_nul(bytes: &[u8]) -> &[u8] {
    bytes
        .split(|&byte| byte == 0)
        .next()
        .unwrap_or_default()
}

impl TextPieces<'_> {
    fn strvis(self, flags: VisFlags) -> Vec<u8> {
        // No byte encodes to more than four, the room tmux reserved.
        let mut out = Vec::with_capacity(
            (self
                .rest
                .len()
                + 1)
                * 4,
        );
        self.strvis_into(&mut out, flags);
        out
    }

    fn strvis_into(mut self, out: &mut Vec<u8>, flags: VisFlags) {
        out.reserve(
            self.rest
                .len(),
        );
        while let Some(piece) = self.next() {
            match piece {
                TextPiece::Character(character) => out.extend_from_slice(character.as_bytes()),
                TextPiece::Byte(byte) => match self
                    .rest
                    .first()
                    .copied()
                {
                    // Inside double quotes a `$` that starts a name would expand when read back.
                    Some(next) if flags.contains(VisFlags::DQ) && byte == b'$' => {
                        if next.is_ascii_alphabetic() || matches!(next, b'_' | b'{') {
                            out.push(b'\\');
                        }
                        out.push(b'$');
                    }
                    next => vis_into(out, byte, flags, next.unwrap_or(0)),
                },
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::app::core::CoreOwner;

    pub(crate) struct Utf8Fixture {
        core: CoreOwner,
    }

    impl Utf8Fixture {
        pub(crate) fn core(&self) -> &crate::app::core::CoreState {
            &self.core
        }

        pub(crate) fn utf8(&self) -> &Utf8State {
            self.core
                .utf8()
        }
    }

    /// An independent role root and its UTF-8 tables, with no process locale changes.
    pub(crate) fn utf8_fixture() -> Utf8Fixture {
        Utf8Fixture {
            core: crate::app::core::test_support::test_core(),
        }
    }

    /// Feeds `bytes` through [`Utf8Char::open`]/[`Utf8Char::append`] the way the input parsers do,
    /// stopping at the first state that is not `UTF8_MORE`.
    fn decode(utf8: &Utf8State, bytes: &[u8]) -> (Utf8DecodeStatus, Utf8Char) {
        let mut ud = Utf8Char::EMPTY;
        let (&first, rest) = bytes
            .split_first()
            .expect("something to decode");
        let mut state = ud.open(first);
        if state != Utf8DecodeStatus::UTF8_MORE {
            return (state, ud);
        }
        for &byte in rest {
            state = ud.append(utf8, byte);
            if state != Utf8DecodeStatus::UTF8_MORE {
                break;
            }
        }
        (state, ud)
    }

    mod decode_status {
        use super::*;

        /// Given valid, incomplete and invalid UTF-8, when decoded, then terminal decode states remain distinct.
        #[test]
        fn complete_incomplete_and_invalid_sequences_keep_their_status() {
            let fixture = utf8_fixture();
            for (bytes, expected) in [
                (b"\xc2".as_slice(), Utf8DecodeStatus::UTF8_MORE),
                (b"\xe4\xb8", Utf8DecodeStatus::UTF8_MORE),
                (b"\xc2\xa2", Utf8DecodeStatus::UTF8_DONE),
                (b"\xe4\xb8\x96", Utf8DecodeStatus::UTF8_DONE),
                (b"\xff", Utf8DecodeStatus::UTF8_ERROR),
                (b"\xc2X", Utf8DecodeStatus::UTF8_ERROR),
                (b"\xe0\x80\x80", Utf8DecodeStatus::UTF8_ERROR),
            ] {
                assert!(decode(fixture.utf8(), bytes).0 == expected, "{bytes:?}");
            }
        }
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
    fn copy_clears_storage_past_the_length() {
        let utf8 = Utf8State::default();
        let mut from = Utf8Char::from_parts(b"abc", 1);
        from.set_bytes(b"z");
        let mut to = Utf8Char::EMPTY;
        to.copy_from(&from);
        assert_eq!(to.as_bytes(), b"z");
        // The packed form of a short character reads three stored bytes, so the
        // cleared tail is what makes the copy encode like a fresh "z".
        let (_, copied) = utf8.pack_or_blank(&to);
        let (_, fresh) = utf8.pack_or_blank(&Utf8Char::from_byte(b'z'));
        assert_eq!(copied, fresh);
    }

    #[test]
    fn placeholder_byte_survives_the_packed_form() {
        let utf8 = Utf8State::default();
        let padding = Utf8Char::placeholder(b'!');
        assert!(padding.is_empty());
        assert_eq!(padding.first_byte(), b'!');

        let (state, packed) = utf8.pack_or_blank(&padding);
        assert!(state == Utf8DecodeStatus::UTF8_DONE);
        let unpacked = utf8.unpack(packed);
        assert!(unpacked.is_empty());
        assert_eq!(unpacked.width(), 0);
        assert_eq!(unpacked.first_byte(), b'!');
    }

    #[test]
    fn character_arrays_end_with_an_empty_entry() {
        let _ctype = utf8_fixture();
        let text = "a世b".as_bytes();
        let characters = _ctype
            .utf8()
            .characters(text);
        assert_eq!(characters.len(), 4);
        assert_eq!(characters[1].as_bytes(), "世".as_bytes());
        assert!(characters[3].is_empty());
        assert_eq!(
            characters[..3]
                .iter()
                .map(|character| u32::from(character.width()))
                .sum::<u32>(),
            4
        );
        assert_eq!(characters[0].width(), 1);
        let bytes: Vec<u8> = characters[..3]
            .iter()
            .flat_map(|character| {
                character
                    .as_bytes()
                    .iter()
                    .copied()
            })
            .collect();
        assert_eq!(bytes, text);
    }

    #[test]
    fn decodes_multibyte_characters_with_their_width() {
        let _ctype = utf8_fixture();

        let (state, accent) = decode(_ctype.utf8(), "é".as_bytes());
        assert!(state == Utf8DecodeStatus::UTF8_DONE);
        assert_eq!(accent.as_bytes(), "é".as_bytes());
        assert_eq!(accent.width(), 1);
        assert_eq!(accent.decoded_len(), 2);

        let (state, wide) = decode(_ctype.utf8(), "世".as_bytes());
        assert!(state == Utf8DecodeStatus::UTF8_DONE);
        assert_eq!(wide.as_bytes(), "世".as_bytes());
        assert_eq!(wide.width(), 2);

        let (state, emoji) = decode(_ctype.utf8(), "😀".as_bytes());
        assert!(state == Utf8DecodeStatus::UTF8_DONE);
        assert_eq!(emoji.len(), 4);
        assert_eq!(emoji.width(), 2);
    }

    #[test]
    fn rejects_bytes_that_cannot_start_a_sequence() {
        for byte in [b'A', 0x80, 0xc0, 0xc1, 0xf5, 0xff] {
            let mut ud = Utf8Char::EMPTY;
            assert!(ud.open(byte) == Utf8DecodeStatus::UTF8_ERROR);
            assert!(ud.is_empty(), "{byte:#x} left a length behind");
        }
    }

    #[test]
    fn reports_how_far_a_broken_sequence_got() {
        let _ctype = utf8_fixture();

        // A non-continuation byte is only reported once the expected length is in.
        let (state, broken) = decode(_ctype.utf8(), b"\xe4A");
        assert!(state == Utf8DecodeStatus::UTF8_MORE);
        assert_eq!(broken.decoded_len(), 2);
        let (state, broken) = decode(_ctype.utf8(), b"\xe4AB");
        assert!(state == Utf8DecodeStatus::UTF8_ERROR);
        assert_eq!(broken.len(), 3);
        assert_eq!(broken.decoded_len(), 3);

        // Cut short: still waiting, with the expected length already known.
        let (state, short) = decode(_ctype.utf8(), b"\xe4\xb8");
        assert!(state == Utf8DecodeStatus::UTF8_MORE);
        assert_eq!(short.len(), 3);
        assert_eq!(short.decoded_len(), 2);

        // Well formed bytes that encode no character (a UTF-16 surrogate).
        let (state, surrogate) = decode(_ctype.utf8(), b"\xed\xa0\x80");
        assert!(state == Utf8DecodeStatus::UTF8_ERROR);
        assert_eq!(surrogate.decoded_len(), 3);
    }

    // The registry, width overrides, text helpers and combining rules were rewritten
    // over slices after a differential run against the C2Rust translation (identical
    // output over 17,000 byte strings, every Hangul Jamo lead byte, the emoji planes,
    // U+0000-U+07FF through wctomb, hand-built packed forms and 46 `codepoint-widths`
    // entries). These cases pin each rule.

    #[test]
    fn registry_indexes_long_characters_in_first_seen_order() {
        let mut registry = CharacterRegistry::default();
        let grin = "\u{1f600}".as_bytes();
        let wave = "\u{1f44b}".as_bytes();
        assert_eq!(registry.index_of(grin), Some(0));
        assert_eq!(registry.index_of(wave), Some(1));
        assert_eq!(registry.index_of(grin), Some(0));

        let stored = registry
            .bytes_at(1)
            .expect("registered");
        assert_eq!(&stored[..4], wave);
        assert!(
            stored[4..]
                .iter()
                .all(|&byte| byte == 0)
        );
        assert!(
            registry
                .bytes_at(2)
                .is_none()
        );
    }

    #[test]
    fn long_characters_round_trip_and_unknown_indices_come_back_as_spaces() {
        // The role fixture owns the registry used by this test.
        let _ctype = utf8_fixture();
        let utf8 = _ctype.utf8();
        let grin = Utf8Char::from_parts("\u{1f600}".as_bytes(), 2);
        let packed = utf8
            .pack(&grin)
            .expect("room in the registry");
        assert_eq!(packed & !0xffffff, packed_header(4, 2));
        let back = utf8.unpack(packed);
        assert_eq!(back.as_bytes(), grin.as_bytes());
        assert_eq!((back.width(), back.decoded_len()), (2, 4));

        let unknown = utf8.unpack(packed_header(4, 1) | 0xffffff);
        assert_eq!(unknown.as_bytes(), b"    ");
        assert_eq!(unknown.width(), 1);

        // Blanks for a character that cannot be packed keep its width.
        assert_eq!(blank_packed(0), 0x2000_0000);
        assert_eq!(blank_packed(1), 0x4100_0020);
        assert_eq!(blank_packed(2), 0x4100_2020);
        assert_eq!(utf8_build_one(b'x'), 0x4100_0078);
    }

    #[test]
    fn replacing_width_overrides_does_not_clear_character_identities() {
        let _ctype = utf8_fixture();
        let grin = Utf8Char::from_parts("\u{1f600}".as_bytes(), 2);
        let packed = _ctype
            .utf8()
            .pack(&grin)
            .expect("room in the registry");

        let mut overrides = BTreeMap::new();
        overrides.insert(u32::from(b'a'), 2);
        _ctype
            .utf8()
            .replace_width_overrides(overrides);
        assert_eq!(
            _ctype
                .utf8()
                .character_width(&Utf8Char::from_byte(b'a')),
            Some(2)
        );
        assert_eq!(
            _ctype
                .utf8()
                .unpack(packed)
                .as_bytes(),
            grin.as_bytes()
        );
    }

    /// Given a role width override, decoding and text helpers use it without changing other widths.
    #[test]
    fn decoding_uses_the_role_width_overrides() {
        // Given
        let ctype = utf8_fixture();
        ctype
            .utf8()
            .replace_width_overrides(BTreeMap::from([(0x1f600, 1)]));

        // When
        let (status, grin) = decode(ctype.utf8(), "😀".as_bytes());
        let (other_status, other) = decode(ctype.utf8(), "世".as_bytes());

        // Then
        assert!(status == Utf8DecodeStatus::UTF8_DONE, "override character did not finish decoding");
        assert_eq!(grin.width(), 1);
        assert_eq!(
            Utf8Char::from_wide(ctype.utf8(), 0x1f600)
                .unwrap()
                .width(),
            1
        );
        assert_eq!(
            ctype
                .utf8()
                .width("😀".as_bytes()),
            1
        );
        assert_eq!(
            ctype
                .utf8()
                .sanitize("😀".as_bytes()),
            b"_"
        );
        assert!(other_status == Utf8DecodeStatus::UTF8_DONE, "other character did not finish decoding");
        assert_eq!(other.width(), 2);
    }

    #[test]
    fn default_width_overrides_are_sorted_without_duplicates() {
        assert!(
            DEFAULT_WIDTH_OVERRIDES
                .windows(2)
                .all(|pair| pair[0].0 < pair[1].0)
        );
    }

    mod role_local_state {
        use super::*;

        /// Given independent tables without an installed role, packed identities belong to their own table.
        #[test]
        fn packing_does_not_require_a_role_root() {
            // Given
            let first = Utf8State::default();
            let second = Utf8State::default();
            let grin = Utf8Char::from_parts("😀".as_bytes(), 2);
            let wave = Utf8Char::from_parts("👋".as_bytes(), 2);

            // When
            let grin_index = first
                .pack(&grin)
                .unwrap();
            let wave_index = second
                .pack(&wave)
                .unwrap();
            let (status, packed) = first.pack_or_blank(&grin);

            // Then
            assert!(status == Utf8DecodeStatus::UTF8_DONE);
            assert_eq!(packed, grin_index);
            assert_eq!(grin_index, wave_index);
            assert_eq!(
                first
                    .unpack(packed)
                    .as_bytes(),
                grin.as_bytes()
            );
            assert_eq!(
                second
                    .unpack(packed)
                    .as_bytes(),
                wave.as_bytes()
            );
            let short = Utf8Char::from_byte(b'x');
            assert_eq!(first.pack(&short), Some(utf8_build_one(b'x')));
            assert_eq!(
                second
                    .unpack(utf8_build_one(b'x'))
                    .as_bytes(),
                b"x"
            );
        }

        /// Given a shared role handle, releasing the root does not discard the handle's character table.
        #[test]
        fn cloned_handle_keeps_character_identities() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let utf8 = std::rc::Rc::clone(core.utf8());
            let grin = Utf8Char::from_parts("😀".as_bytes(), 2);
            let packed = core
                .utf8()
                .pack(&grin)
                .unwrap();

            // When
            drop(core);

            // Then
            assert_eq!(
                utf8.unpack(packed)
                    .as_bytes(),
                grin.as_bytes()
            );
            assert_eq!(utf8.pack(&grin), Some(packed));
        }
    }

    /// DIFF.md "codepoint-widths 区间终点为 U+7FFFFFFF": tmux's `wchar_t` loop counter
    /// overflows (UB, never ends); the inclusive range here stops after the last code point.
    #[test]
    fn a_range_ending_at_the_largest_code_point_terminates() {
        let (codepoints, width) = parse_width_override(b"U+7FFFFFFE-U+7FFFFFFF=2").unwrap();
        assert_eq!(codepoints.collect::<Vec<_>>(), [0x7fff_fffe, 0x7fff_ffff]);
        assert_eq!(width, 2);
    }

    /// A `codepoint-widths` entry and the range and width it parses to.
    type WidthCase<'a> = (&'a [u8], Option<(u32, u32, u8)>);

    #[test]
    fn codepoint_width_entries_parse_like_tmux() {
        let _ctype = utf8_fixture();
        let parse = |entry: &[u8]| {
            parse_width_override(entry)
                .map(|(codepoints, width)| (*codepoints.start(), *codepoints.end(), width))
        };
        let cases: [WidthCase<'_>; 24] = [
            (b"U+1F600=2", Some((0x1f600, 0x1f600, 2))),
            (b"U+1F600-U+1F602=0", Some((0x1f600, 0x1f602, 0))),
            // strtoull's leading space, `+` and `0x` are accepted.
            (b"U+ 41=1", Some((0x41, 0x41, 1))),
            (b"U++41=1", Some((0x41, 0x41, 1))),
            (b"U+0x41=1", Some((0x41, 0x41, 1))),
            (b"U+41-U+ 43=1", Some((0x41, 0x43, 1))),
            (b"U+41=+2", Some((0x41, 0x41, 2))),
            (b"U+41= 1", Some((0x41, 0x41, 1))),
            (b"U+7FFFFFFE=1", Some((0x7fff_fffe, 0x7fff_fffe, 1))),
            (b"U+-41=1", None),
            (b"U+0=1", None),
            (b"U+=1", None),
            (b"U+80000000=1", None),
            (b"U+FFFFFFFFFFFFFFFFFFFF=1", None),
            (b"U+41-U+40=1", None),
            (b"U+41-u+43=1", None),
            (b"U+41x=1", None),
            (b"U+41=3", None),
            (b"U+41=1=2", None),
            (b"U+41", None),
            (b"\xc3\xa9=2", Some((0xe9, 0xe9, 2))),
            (b"a=1", Some((0x61, 0x61, 1))),
            (b"ab=1", None),
            (b"\xe4AB=0", None),
        ];
        for (entry, expected) in cases {
            assert_eq!(parse(entry), expected, "{:?}", bstr::BStr::new(entry));
        }
    }

    mod locale_conversion {
        use super::*;

        /// Given complete, malformed and truncated sequences, decoding keeps libc's first-character semantics.
        #[test]
        fn decoding_recovers_after_invalid_and_truncated_input() {
            // Given
            let _ctype = utf8_fixture();
            let cases: &[(&[u8], Option<u32>)] = &[
                (b"A", Some(0x41)),
                (b"\xc3\xa9", Some(0xe9)),
                (b"\xe4\xb8\x96", Some(0x4e16)),
                (b"\xf0\x9f\x98\x80", Some(0x1f600)),
                (b"\xf4\x90\x80\x80", Some(0x110000)),
                (b"\xf7\xbf\xbf\xbf", Some(0x1fffff)),
                (b"\xf8\x88\x80\x80\x80", Some(0x200000)),
                (b"\xfb\xbf\xbf\xbf\xbf", Some(0x3ffffff)),
                (b"\xfc\x84\x80\x80\x80\x80", Some(0x4000000)),
                (b"\xfd\xbf\xbf\xbf\xbf\xbf", Some(0x7fffffff)),
                (b"AB", Some(0x41)),
                (b"", None),
                (b"\0", None),
                (b"\xff", None),
                (b"\xc0\x80", None),
                (b"\xe0\x80\x80", None),
                (b"\xf0\x80\x80\x80", None),
                (b"\xf8\x80\x80\x80\x80", None),
                (b"\xfc\x80\x80\x80\x80\x80", None),
                (b"\xfe\x80\x80\x80\x80\x80", None),
                (b"\xf8\x88\x80\x80A", None),
                (b"\xed\xa0\x80", None),
                (b"\xc3", None),
                (b"\xe4\xb8", None),
                (b"\xf0\x9f\x98", None),
                (b"\xf8\x88\x80\x80", None),
                (b"\xfc\x84\x80\x80\x80", None),
            ];
            for &(bytes, expected) in cases {
                // When / Then
                assert_eq!(character_to_wide(&Utf8Char::from_parts(bytes, 0)), expected, "{bytes:?}");
                assert_eq!(character_to_wide(&Utf8Char::from_byte(b'A')), Some(0x41), "after {bytes:?}");
            }
        }

        /// Given wide, combining and control code points, encoding preserves locale bytes and tmux's widths.
        #[test]
        fn encoding_preserves_widths_and_recovers_after_rejection() {
            // Given
            let ctype = utf8_fixture();
            let cases: &[(u32, &[u8], u8)] = &[
                (0x41, b"A", 1),
                (0xe9, b"\xc3\xa9", 1),
                (0x4e16, b"\xe4\xb8\x96", 2),
                (0x4e00, b"\xe4\xb8\x80", 2),
                (0x301, b"\xcc\x81", 0),
                (0x378, b"\xcd\xb8", 1),
                (0x1f600, b"\xf0\x9f\x98\x80", 2),
                (0x1b, b"\x1b", 1),
                (0x7f, b"\x7f", 1),
                (0x85, b"\xc2\x85", 0),
                (0x110000, b"\xf4\x90\x80\x80", 1),
                (0x1fffff, b"\xf7\xbf\xbf\xbf", 1),
                (0x200000, b"\xf8\x88\x80\x80\x80", 1),
                (0x3ffffff, b"\xfb\xbf\xbf\xbf\xbf", 1),
                (0x4000000, b"\xfc\x84\x80\x80\x80\x80", 1),
                (0x7fffffff, b"\xfd\xbf\xbf\xbf\xbf\xbf", 1),
            ];
            for &(codepoint, bytes, width) in cases {
                // When
                let character = Utf8Char::from_wide(ctype.utf8(), codepoint).expect("locale encodes it");
                // Then
                assert_eq!(character.as_bytes(), bytes, "U+{codepoint:X}");
                assert_eq!(character.width(), width, "U+{codepoint:X}");
            }
            for codepoint in [0, 0xd800, 0xdfff, u32::MAX] {
                // When / Then
                assert!(Utf8Char::from_wide(ctype.utf8(), codepoint).is_none(), "U+{codepoint:X}");
                assert_eq!(
                    Utf8Char::from_wide(ctype.utf8(), 0x41)
                        .unwrap()
                        .as_bytes(),
                    b"A",
                    "after U+{codepoint:X}"
                );
            }
        }

        /// Given unusual strtoull inputs, the width option retains signs, prefixes, overflow and NUL handling.
        #[test]
        fn width_numbers_keep_libc_edge_cases() {
            // Given
            let _ctype = utf8_fixture();
            let cases: &[WidthCase<'_>] = &[
                (b"U+\t\n\x0b\x0c\r 0X41=1", Some((0x41, 0x41, 1))),
                (b"U+-FFFFFFFFFFFFFFFF=1", Some((1, 1, 1))),
                (b"U+-FFFFFFFFFFFFFFBF=2", Some((0x41, 0x41, 2))),
                (b"U+000000000000000000000041=1", Some((0x41, 0x41, 1))),
                (b"U+41\0ignored=1", None),
                (b"U+FFFFFFFFFFFFFFFF=1", None),
                (b"U+-10000000000000000=1", None),
                (b"U+0x=1", None),
                (b"U+0xg=1", None),
                (b"U++ 41=1", None),
                (b"U+41 =1", None),
                (b"U+\xff41=1", None),
                (b"U+41-U+42\0ignored=1", None),
            ];
            for &(entry, expected) in cases {
                // When
                let parsed = parse_width_override(entry)
                    .map(|(codepoints, width)| (*codepoints.start(), *codepoints.end(), width));
                // Then
                assert_eq!(parsed, expected, "{entry:?}");
            }
        }

        /// Given hexadecimal prefixes, parsing preserves strtoull's value and exact end position.
        #[test]
        fn hexadecimal_prefixes_keep_signs_end_positions_and_saturation() {
            // Given
            let cases = [
                (c"", 0, 0),
                (c" \t+", 0, 0),
                (c"0x", 0, 1),
                (c"0xg", 0, 1),
                (c" \t+0X41-U+42", 0x41, 7),
                (c"-1!", u64::MAX, 2),
                (c"-FFFFFFFFFFFFFFFF", 1, 17),
                (c"FFFFFFFFFFFFFFFF", u64::MAX, 16),
                (c"10000000000000000!", u64::MAX, 17),
                (c"-10000000000000000!", u64::MAX, 18),
                (c"000000000000000000000041", 0x41, 24),
                (c"+ 41", 0, 0),
                (c"\xff41", 0, 0),
            ];
            for (text, value, consumed) in cases {
                // When / Then
                assert_eq!(hex_prefix(text.to_bytes()), (value, consumed), "{text:?}");
            }
        }
    }

    #[test]
    fn strvis_passes_characters_and_escapes_bytes_and_variables() {
        let _ctype = utf8_fixture();
        let log = VisFlags::OCTAL | VisFlags::CSTYLE | VisFlags::TAB | VisFlags::NL;
        let utf8 = _ctype.utf8();
        assert_eq!(utf8.strvis("a\u{4e16}\u{e9}".as_bytes(), log), "a\u{4e16}\u{e9}".as_bytes());
        assert_eq!(utf8.strvis(b"\xe4A\xff", log), b"\\344A\\377");
        assert_eq!(utf8.strvis(b"\xff", VisFlags::empty()), b"\\M^?");
        assert_eq!(utf8.strvis(b"\x001", log), b"\\0001");

        let text = b"$HOME ${x} $_ $1 $";
        assert_eq!(utf8.strvis(text, log), text);
        assert_eq!(utf8.strvis(text, log | VisFlags::DQ), b"\\$HOME \\${x} \\$_ $1 $");
    }

    /// Given terminal bytes and existing output, when strvis appends, then flags and lookahead stay identical.
    #[test]
    fn strvis_append() {
        let fixture = utf8_fixture();
        let flags = VisFlags::OCTAL | VisFlags::CSTYLE | VisFlags::TAB | VisFlags::NL;
        for flags in [
            VisFlags::empty(),
            flags,
            flags | VisFlags::DQ,
            flags | VisFlags::NOSLASH,
            VisFlags::ALL | VisFlags::GLOB | VisFlags::SP,
        ] {
            for text in [
                b"".as_slice(),
                b"plain \\\"",
                b"$HOME $_ ${x} $1 $",
                b"\x001\x008\t\n\r\x1b\x7f",
                "caf\u{e9} \u{4e16} \u{1f600} e\u{301}".as_bytes(),
                b"\xff\xc2\xe4\xb8",
                b"\xed\xa0\x80\xc0\x80",
            ] {
                let prefix = b"existing\0$";
                let mut out = prefix.to_vec();
                let expected = fixture
                    .utf8()
                    .strvis(text, flags);
                fixture
                    .utf8()
                    .strvis_into(&mut out, text, flags);
                assert_eq!(&out[..prefix.len()], prefix);
                assert_eq!(
                    &out[prefix.len()..],
                    expected,
                    "{} with flags {}",
                    text.escape_ascii(),
                    flags.bits()
                );
            }
        }
    }

    /// Given width overrides, escaping preserves valid UTF-8 bytes and still escapes malformed bytes.
    #[test]
    fn strvis_output_does_not_depend_on_width_overrides() {
        // Given
        let ctype = utf8_fixture();
        ctype
            .utf8()
            .replace_width_overrides(BTreeMap::from([(0x1f600, 0), (0xe9, 2)]));

        // When
        let escaped = ctype
            .utf8()
            .strvis(b"\xc3\xa9\xf0\x9f\x98\x80\xff", VisFlags::OCTAL | VisFlags::CSTYLE);

        // Then
        assert_eq!(escaped, b"\xc3\xa9\xf0\x9f\x98\x80\\377");
    }

    /// Given a role width override, every text helper keeps that role's columns and character bytes.
    #[test]
    fn text_helpers_follow_the_role_width_overrides() {
        // Given
        let ctype = utf8_fixture();
        ctype
            .utf8()
            .replace_width_overrides(BTreeMap::from([(0xe9, 2)]));
        let text = "é".as_bytes();

        // When
        let characters = ctype
            .utf8()
            .characters(text);

        // Then
        assert_eq!(
            ctype
                .utf8()
                .width(text),
            2
        );
        assert_eq!(
            ctype
                .utf8()
                .pad(text, 3),
            "é ".as_bytes()
        );
        assert_eq!(
            ctype
                .utf8()
                .rpad(text, 3),
            " é".as_bytes()
        );
        assert_eq!(
            ctype
                .utf8()
                .sanitize(text),
            b"__"
        );
        assert_eq!(characters[0].width(), 2);
        assert!(
            ctype
                .utf8()
                .is_valid(text),
            "override character was rejected"
        );
        assert!(
            ctype
                .utf8()
                .contains(text, &characters[0]),
            "override character was not found"
        );
    }

    #[test]
    fn text_helpers_read_characters_and_printable_bytes() {
        let _ctype = utf8_fixture();
        let wide = "a\u{4e16}b".as_bytes();
        assert!(
            _ctype
                .utf8()
                .is_valid(wide)
        );
        assert_eq!(
            _ctype
                .utf8()
                .sanitize(wide),
            b"a__b"
        );
        assert_eq!(
            _ctype
                .utf8()
                .width(wide),
            4
        );
        assert_eq!(
            _ctype
                .utf8()
                .pad(wide, 6),
            "a\u{4e16}b  ".as_bytes()
        );
        assert_eq!(
            _ctype
                .utf8()
                .rpad(wide, 6),
            "  a\u{4e16}b".as_bytes()
        );
        assert_eq!(
            _ctype
                .utf8()
                .pad(wide, 3),
            "a\u{4e16}b".as_bytes()
        );
        let han = Utf8Char::from_parts("\u{4e16}".as_bytes(), 2);
        assert!(
            _ctype
                .utf8()
                .contains(wide, &han)
        );

        // A broken sequence falls back to its first byte, then reading resumes.
        let broken = b"\xe4A";
        assert!(
            !_ctype
                .utf8()
                .is_valid(broken)
        );
        assert_eq!(
            _ctype
                .utf8()
                .sanitize(broken),
            b"_A"
        );
        assert_eq!(
            _ctype
                .utf8()
                .width(broken),
            1
        );
        let lead = Utf8Char::from_byte(0xe4);
        assert!(
            _ctype
                .utf8()
                .contains(broken, &lead)
        );

        let control = b"\x7f\t";
        assert!(
            !_ctype
                .utf8()
                .is_valid(control)
        );
        assert_eq!(
            _ctype
                .utf8()
                .sanitize(control),
            b"__"
        );
        assert_eq!(
            _ctype
                .utf8()
                .width(control),
            0
        );
    }

    #[test]
    fn c_string_text_helpers_stop_at_the_first_nul() {
        let _ctype = utf8_fixture();
        let text = b"a\0\xe4\xb8\x96";

        assert!(
            _ctype
                .utf8()
                .is_valid(text)
        );
        assert_eq!(
            _ctype
                .utf8()
                .sanitize(text),
            b"a"
        );
        assert_eq!(
            _ctype
                .utf8()
                .width(text),
            1
        );
        assert_eq!(
            _ctype
                .utf8()
                .pad(text, 3),
            b"a  "
        );
        assert!(
            !_ctype
                .utf8()
                .contains(text, &Utf8Char::from_parts("世".as_bytes(), 2))
        );

        let characters = _ctype
            .utf8()
            .characters(text);
        assert_eq!(characters.len(), 2);
    }

    #[test]
    fn has_whitespace_checks_every_code_point() {
        let _ctype = utf8_fixture();
        let check = |bytes: &[u8]| has_whitespace(&Utf8Char::from_parts(bytes, 1));
        assert!(check("x\u{3000}".as_bytes()));
        assert!(check(b"\t"));
        assert!(check("\u{85}".as_bytes()));
        assert!(!check("\u{e9}\u{301}".as_bytes()));
        // An undecodable sequence stops the search before a later space.
        assert!(!check(b"\xff "));
        assert!(!check(b"\xe4 "));
    }

    mod text_buffer_growth {
        use super::*;

        /// Given many invalid bytes, when escaped or sanitized, then every byte retains its conversion.
        #[test]
        fn sized_text_buffers_preserve_every_invalid_byte() {
            // Given
            let fixture = utf8_fixture();
            let text = vec![0xff; 4096];
            let utf8 = fixture.utf8();
            // When / Then
            assert_eq!(utf8.sanitize(&text), vec![b'_'; text.len()]);
            assert_eq!(utf8.strvis(&text, VisFlags::OCTAL), b"\\377".repeat(text.len()));
        }
    }

    mod joining_marks {
        use super::*;

        fn character(text: &str) -> Utf8Char {
            Utf8Char::from_parts(text.as_bytes(), 1)
        }

        /// Given joiners, selectors and fillers, when tested, then only whole characters (or a trailing joiner) match.
        #[test]
        fn joiner_selector_and_filler_match_whole_characters() {
            let joined = character("\u{1f468}\u{200d}");
            assert!(joined.ends_with_zwj());
            assert!(!joined.is_zwj());
            assert!(character("\u{200d}").is_zwj());
            assert!(!character("a").ends_with_zwj());
            assert!(character("\u{fe0f}").is_emoji_variation_selector());
            assert!(!character("\u{fe0e}").is_emoji_variation_selector());
            assert!(character("\u{3164}").is_hangul_filler());
        }
    }
}
