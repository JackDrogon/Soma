//! UTF-8 characters as terminal cells hold them.
//!
//! A cell stores its character packed into a 32-bit [`utf8_char`]; characters too long to
//! pack are kept in a registry and the packed form carries their index instead. Display
//! widths come from `wcwidth`, except for code points with a width override: tmux's
//! defaults and the `codepoint-widths` option.

use core::ffi::{CStr, c_char, c_int};
use std::collections::BTreeMap;
use std::ops::RangeInclusive;

use nix::errno::Errno;

use crate::app::log::LogBytes;
use crate::app::tmux::global_options;
use crate::config::options::{options_array_first, options_array_item_string, options_array_next, options_get};
use crate::platform::compat::strtonum::strtonum_bytes;
use crate::platform::compat::vis::vis_into;
use crate::platform::libc_bindings::{
    __ctype_get_mb_cur_max, VIS_DQ, WCHAR_MAX, mbtowc, size_t, ssize_t, strtoull, u_char, u_int, wchar_t,
    wctomb, wcwidth,
};
use crate::platform::xmalloc::{xmemdup, xreallocarray};
use crate::terminal::grid::utf8_char;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct utf8_state(pub ::core::ffi::c_uint);
impl utf8_state {
    pub const UTF8_MORE: Self = Self(0);
    pub const UTF8_DONE: Self = Self(1);
    pub const UTF8_ERROR: Self = Self(2);
}

/// One character as a terminal cell holds it: up to [`Utf8Char::CAPACITY`] bytes of
/// UTF-8 (a code point plus any combining sequence) and its display width.
///
/// A zero length means "no character"; arrays built by `utf8_fromcstr` end with one.
/// Between `utf8_open` and the `utf8_append` that finishes a character the value also
/// carries decode progress: the length is the expected size and
/// [`decoded_len`](Self::decoded_len) counts the bytes received so far.
///
/// Stored bytes past the length are kept as written rather than cleared: the packed
/// `utf8_char` form of a short character copies its first three stored bytes whatever
/// the length, so they are observable through the grid.
#[derive(Copy, Clone)]
pub struct Utf8Char {
    // `len` is the character length and never exceeds `CAPACITY`. While
    // `utf8_open`/`utf8_append` are still collecting a sequence, `decoded`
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

    /// A single byte one column wide, the value `utf8_set` builds.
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

    /// Bytes received so far by `utf8_open`/`utf8_append`, which is how far a caller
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

    /// The first stored byte, whatever the length; see [`Self::placeholder`].
    #[inline]
    #[must_use]
    pub const fn first_byte(&self) -> u8 {
        self.bytes[0]
    }

    /// Start of the byte storage, valid for [`Self::CAPACITY`] bytes.
    #[inline]
    #[must_use]
    pub const fn as_ptr(&self) -> *const u8 {
        self.bytes
            .as_ptr()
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
}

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

/// Characters too long for the packed `utf8_char` form, indexed in the order they were
/// first packed.
///
/// Grid cells store the indices, so an index keeps naming the same bytes for the life of
/// the server and entries are never removed.
struct CharacterRegistry {
    /// Each character's bytes, zero-padded, at its index.
    bytes_by_index: Vec<[u8; Utf8Char::CAPACITY]>,
    index_by_bytes: BTreeMap<Box<[u8]>, u32>,
}

impl CharacterRegistry {
    /// The packed form has 24 bits for the index.
    const INDEX_LIMIT: usize = 1 << 24;

    const fn new() -> Self {
        Self {
            bytes_by_index: Vec::new(),
            index_by_bytes: BTreeMap::new(),
        }
    }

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
        if self
            .bytes_by_index
            .len()
            == Self::INDEX_LIMIT
        {
            return None;
        }

        let index = self
            .bytes_by_index
            .len() as u32;
        let mut stored = [0; Utf8Char::CAPACITY];
        stored[..bytes.len()].copy_from_slice(bytes);
        self.bytes_by_index
            .push(stored);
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

// Server-wide state owned by the single role thread (moves to its state in B10).
static mut CHARACTER_REGISTRY: CharacterRegistry = CharacterRegistry::new();

/// Widths used instead of `wcwidth` for these code points; rebuilt by
/// [`utf8_update_width_cache`]. Owned by the single role thread (moves to its state in B10).
static mut WIDTH_OVERRIDES: BTreeMap<wchar_t, u8> = BTreeMap::new();

/// tmux's own widths for emoji and modifiers whose width terminals agree on but `wcwidth`
/// may not; the `codepoint-widths` option can still replace them.
#[rustfmt::skip]
const DEFAULT_WIDTH_OVERRIDES: [(wchar_t, u8); 162] = [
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
///
/// # Safety
/// The global options must be set up.
pub unsafe fn utf8_update_width_cache() {
    let overrides = &mut *(&raw mut WIDTH_OVERRIDES);
    overrides.clear();
    overrides.extend(DEFAULT_WIDTH_OVERRIDES);

    let option = options_get(global_options, c"codepoint-widths".as_ptr());
    let mut item = options_array_first(option);
    while !item.is_null() {
        let entry = CStr::from_ptr(options_array_item_string(item)).to_bytes();
        if let Some((codepoints, width)) = parse_width_override(entry) {
            for codepoint in codepoints {
                crate::log_debug!("Unicode width cache: {:08X}={}", codepoint as u32, width);
                overrides.insert(codepoint, width);
            }
        }
        item = options_array_next(item);
    }
}

/// Parses one `codepoint-widths` entry, `U+XXXX=W`, `U+XXXX-U+YYYY=W` or `<character>=W`
/// with a width from 0 to 2, into the code points it covers and their width.
fn parse_width_override(entry: &[u8]) -> Option<(RangeInclusive<wchar_t>, u8)> {
    let equals = entry
        .iter()
        .position(|&byte| byte == b'=')?;
    let (name, width) = (&entry[..equals], &entry[equals + 1..]);
    let width = strtonum_bytes(width, 0, 2).ok()? as u8;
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
fn codepoint_range(hex: &[u8]) -> Option<RangeInclusive<wchar_t>> {
    let mut text = hex.to_vec();
    text.push(0);
    let (start, rest) = parse_codepoint(&text)?;
    let end = match rest {
        [0] => start,
        [b'-', after @ ..] => {
            let (end, rest) = parse_codepoint(after.strip_prefix(b"U+")?)?;
            if rest != [0] || end < start {
                return None;
            }
            end
        }
        _ => return None,
    };
    Some(start..=end)
}

/// A non-zero hexadecimal code point at the start of `text` (which must end with a NUL)
/// and the bytes after it.
fn parse_codepoint(text: &[u8]) -> Option<(wchar_t, &[u8])> {
    debug_assert_eq!(text.last(), Some(&0));
    let mut end: *mut c_char = ::core::ptr::null_mut();
    // SAFETY: `text` is NUL-terminated, so `strtoull` stops inside it and leaves `end`
    // pointing into it.
    let (value, consumed) = unsafe {
        let value = strtoull(
            text.as_ptr()
                .cast(),
            &raw mut end,
            16,
        );
        (
            value,
            end.cast_const()
                .cast::<u8>()
                .offset_from(text.as_ptr()) as usize,
        )
    };
    // An overflow saturates to ULLONG_MAX, which is above WCHAR_MAX as well, so tmux's
    // extra `errno == ERANGE` test never changes the outcome and is not repeated.
    if value == 0 || value > WCHAR_MAX as u64 {
        return None;
    }
    Some((value as wchar_t, &text[consumed..]))
}

/// The code point of `name` when it is exactly one character.
fn named_character(name: &[u8]) -> Option<wchar_t> {
    // The entry is what gives the character a width, so its current width (or lack of
    // one) must not reject it.
    let mut pieces = TextPieces {
        rest: name,
        width_lookup: WidthLookup::Skip,
    };
    let character = Utf8Char::from(pieces.next()?);
    if pieces
        .next()
        .is_some()
    {
        return None;
    }
    let bytes = character.as_bytes();
    let mut codepoint: wchar_t = 0;
    // SAFETY: `bytes` is readable for its length. As in tmux this calls `mbtowc` directly,
    // without the logging and state reset of `character_to_wide`.
    let decoded = unsafe {
        mbtowc(
            &raw mut codepoint,
            bytes
                .as_ptr()
                .cast(),
            bytes.len(),
        )
    };
    (decoded > 0).then_some(codepoint)
}

/// The packed form holds the length from bit 24 and the width plus one from bit 29; the
/// low 24 bits are the bytes of a character of up to three bytes, or a registry index.
#[inline]
const fn packed_header(len: u32, width: u32) -> utf8_char {
    (len << 24) | ((width + 1) << 29)
}

/// What a character that cannot be packed is stored as: nothing when it is zero width,
/// otherwise one or two spaces in a one-column cell.
#[inline]
const fn blank_packed(width: u8) -> utf8_char {
    match width {
        0 => packed_header(0, 0),
        1 => packed_header(1, 1) | 0x20,
        _ => packed_header(1, 1) | 0x2020,
    }
}

/// The packed form of `character`, or `None` when the registry has no index left for it.
fn pack_character(character: &Utf8Char) -> Option<utf8_char> {
    if character.width > 2 {
        crate::fatalx!("invalid UTF-8 width: {}", character.width);
    }
    let index = if character.len <= 3 {
        // Stored bytes past a shorter length are packed too; see `Utf8Char`.
        u32::from_le_bytes([character.bytes[0], character.bytes[1], character.bytes[2], 0])
    } else {
        // SAFETY: the registry is only touched by the single role thread.
        unsafe { (*(&raw mut CHARACTER_REGISTRY)).index_of(character.as_bytes())? }
    };
    let packed = packed_header(
        character
            .len
            .into(),
        character
            .width
            .into(),
    ) | index;
    crate::log_debug!(
        "utf8_from_data: ({} {} {}) -> {:08x}",
        character.width,
        character.len,
        LogBytes(until_nul(character.as_bytes())),
        packed
    );
    Some(packed)
}

/// The character `packed` stands for. An index the registry does not know comes back as
/// spaces of the packed length.
fn unpack_character(packed: utf8_char) -> Utf8Char {
    let len = ((packed >> 24) & 0x1f) as u8;
    let mut character = Utf8Char {
        bytes: [0; Utf8Char::CAPACITY],
        decoded: len,
        len,
        // Wraps like C: the packed width is stored as width + 1.
        width: (packed >> 29).wrapping_sub(1) as u8,
    };
    let len = usize::from(len);
    if len <= 3 {
        character.bytes[..3].copy_from_slice(&packed.to_le_bytes()[..3]);
    } else {
        // SAFETY: the registry is only touched by the single role thread.
        let stored = unsafe { (*(&raw const CHARACTER_REGISTRY)).bytes_at(packed & 0xffffff) };
        match stored {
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

/// Packs `*ud` into `*uc`. A character the registry has no room for is stored as blanks
/// of its width and the result is `UTF8_ERROR`.
///
/// # Safety
/// `ud` must be valid to read and `uc` valid to write.
pub unsafe fn utf8_from_data(ud: *const Utf8Char, uc: *mut utf8_char) -> utf8_state {
    let character = &*ud;
    let (state, packed) = match pack_character(character) {
        Some(packed) => (utf8_state::UTF8_DONE, packed),
        None => (utf8_state::UTF8_ERROR, blank_packed(character.width)),
    };
    *uc = packed;
    state
}

/// Unpacks `uc` into `*ud`.
///
/// # Safety
/// `ud` must be valid to write.
pub unsafe fn utf8_to_data(uc: utf8_char, ud: *mut Utf8Char) {
    *ud = unpack_character(uc);
}

/// The packed form of the single one-column byte `ch`.
#[inline]
#[must_use]
pub const fn utf8_build_one(ch: u_char) -> utf8_char {
    packed_header(1, 1) | ch as utf8_char
}

/// # Safety
/// `ud` must be valid to write.
pub unsafe fn utf8_set(ud: *mut Utf8Char, ch: u_char) {
    *ud = Utf8Char::from_byte(ch);
}

/// Copies `*from` to `*to`, clearing the stored bytes past its length so the copy packs
/// like a freshly decoded character.
///
/// # Safety
/// `from` must be valid to read and `to` valid to write.
pub unsafe fn utf8_copy(to: *mut Utf8Char, from: *const Utf8Char) {
    let mut copy = *from;
    copy.bytes[copy.len as usize..].fill(0);
    *to = copy;
}

/// Display width of `character`: its override if it has one, else `wcwidth`, with a code
/// point `wcwidth` rejects taken as one column (zero for C1 controls).
fn character_width(character: &Utf8Char) -> Option<u8> {
    let codepoint = character_to_wide(character)?;
    // SAFETY: the overrides are only touched by the single role thread.
    if let Some(&width) = unsafe { (*(&raw const WIDTH_OVERRIDES)).get(&codepoint) } {
        crate::log_debug!("cached width for {:08X} is {}", codepoint as u32, width);
        return Some(width);
    }
    // SAFETY: `wcwidth` only consults the locale.
    let width = unsafe { wcwidth(codepoint) };
    crate::log_debug!("wcwidth({:05X}) returned {}", codepoint as u32, width);
    if width < 0 {
        return Some(if (0x80..=0x9f).contains(&codepoint) { 0 } else { 1 });
    }
    u8::try_from(width).ok()
}

/// The wide character `character` encodes in the current `LC_CTYPE`.
pub(crate) fn character_to_wide(character: &Utf8Char) -> Option<wchar_t> {
    let bytes = character.as_bytes();
    let mut codepoint: wchar_t = 0;
    // SAFETY: `bytes` is readable for its length.
    match unsafe {
        mbtowc(
            &raw mut codepoint,
            bytes
                .as_ptr()
                .cast(),
            bytes.len(),
        )
    } {
        -1 => {
            let error = Errno::last();
            crate::log_debug!("UTF-8 {}, mbtowc() {}", LogBytes(until_nul(bytes)), error as i32);
            // Reset the conversion state the failure may have left behind.
            // SAFETY: a null string only resets the state.
            unsafe { mbtowc(::core::ptr::null_mut(), ::core::ptr::null(), __ctype_get_mb_cur_max()) };
            None
        }
        0 => None,
        _ => {
            crate::log_debug!("UTF-8 {} is U+{:06X}", LogBytes(until_nul(bytes)), codepoint as u32);
            Some(codepoint)
        }
    }
}

/// Converts `*ud` to a wide character in `*wc`, which is only written on `UTF8_DONE`.
///
/// # Safety
/// `ud` must be valid to read and `wc` valid to write.
pub unsafe fn utf8_towc(ud: *const Utf8Char, wc: *mut wchar_t) -> utf8_state {
    match character_to_wide(&*ud) {
        Some(codepoint) => {
            *wc = codepoint;
            utf8_state::UTF8_DONE
        }
        None => utf8_state::UTF8_ERROR,
    }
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
            wchar_t::from(first)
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

/// # Safety
/// `ud` must be valid to read.
pub unsafe fn utf8_has_whitespace(ud: *const Utf8Char) -> c_int {
    has_whitespace(&*ud).into()
}

/// Encodes the wide character `wc` into `*ud` with its width. On failure `*ud` may be
/// partly written.
///
/// # Safety
/// `ud` must be valid to write.
pub unsafe fn utf8_fromwc(wc: wchar_t, ud: *mut Utf8Char) -> utf8_state {
    let character = &mut *ud;
    // SAFETY: the storage has room for `MB_CUR_MAX` bytes, which is at most 16.
    let size = wctomb(
        character
            .bytes
            .as_mut_ptr()
            .cast(),
        wc,
    );
    if size < 0 {
        let error = Errno::last();
        crate::log_debug!("UTF-8 {}, wctomb() {}", wc, error as i32);
        // Reset the conversion state the failure may have left behind.
        wctomb(::core::ptr::null_mut(), 0);
        return utf8_state::UTF8_ERROR;
    }
    if size == 0 {
        return utf8_state::UTF8_ERROR;
    }
    character.len = size as u8;
    character.decoded = character.len;
    match character_width(character) {
        Some(width) => {
            character.width = width;
            utf8_state::UTF8_DONE
        }
        None => utf8_state::UTF8_ERROR,
    }
}

/// Whether finishing a character looks up its display width.
#[derive(Clone, Copy, PartialEq, Eq)]
enum WidthLookup {
    /// Look it up and reject the character when there is none.
    Measure,
    /// Leave the width alone; the character is accepted if its bytes are complete.
    Skip,
}

/// Starts decoding a character at `byte`, the lead byte of a 2-, 3- or 4-byte sequence
/// (C2-DF, E0-EF, F0-F4). Any other byte is `UTF8_ERROR` and leaves `character` empty.
fn start_character(character: &mut Utf8Char, byte: u8) -> utf8_state {
    *character = Utf8Char::EMPTY;
    character.len = match byte {
        0xc2..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf4 => 4,
        _ => return utf8_state::UTF8_ERROR,
    };
    append_byte(character, byte, WidthLookup::Measure);
    utf8_state::UTF8_MORE
}

/// Adds the next byte of the sequence `character` is collecting. The result is
/// `UTF8_MORE` until all bytes are in, then `UTF8_DONE`, or `UTF8_ERROR` when a byte was
/// not a continuation byte or the width lookup rejects the character.
fn append_byte(character: &mut Utf8Char, byte: u8, width_lookup: WidthLookup) -> utf8_state {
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
        return utf8_state::UTF8_MORE;
    }

    if width_lookup == WidthLookup::Skip {
        return utf8_state::UTF8_DONE;
    }
    if character.width == 0xff {
        return utf8_state::UTF8_ERROR;
    }
    match character_width(character) {
        Some(width) => {
            character.width = width;
            utf8_state::UTF8_DONE
        }
        None => utf8_state::UTF8_ERROR,
    }
}

/// # Safety
/// `ud` must be valid to write.
pub unsafe fn utf8_open(ud: *mut Utf8Char, ch: u_char) -> utf8_state {
    start_character(&mut *ud, ch)
}

/// # Safety
/// `ud` must be valid to read and write and hold a sequence started by `utf8_open`.
pub unsafe fn utf8_append(ud: *mut Utf8Char, ch: u_char) -> utf8_state {
    append_byte(&mut *ud, ch, WidthLookup::Measure)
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
    width_lookup: WidthLookup,
}

#[inline]
fn text_pieces(text: &[u8]) -> TextPieces<'_> {
    TextPieces {
        rest: text,
        width_lookup: WidthLookup::Measure,
    }
}

impl Iterator for TextPieces<'_> {
    type Item = TextPiece;

    fn next(&mut self) -> Option<TextPiece> {
        let (&first, after) = self
            .rest
            .split_first()?;
        let mut character = Utf8Char::EMPTY;
        if start_character(&mut character, first) == utf8_state::UTF8_MORE {
            let mut state = utf8_state::UTF8_MORE;
            for &byte in after {
                state = append_byte(&mut character, byte, self.width_lookup);
                if state != utf8_state::UTF8_MORE {
                    break;
                }
            }
            if state == utf8_state::UTF8_DONE {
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

/// An empty buffer with room for `capacity` items. tmux sized these buffers with
/// `xreallocarray`, so running out of memory ends the process like `fatal` rather than
/// aborting in the allocator.
fn reserve_or_fatal<T>(capacity: usize) -> Vec<T> {
    let mut buffer = Vec::new();
    if buffer
        .try_reserve_exact(capacity)
        .is_err()
    {
        crate::fatal!(
            Errno::ENOMEM,
            "xreallocarray: allocating {} bytes",
            capacity.saturating_mul(::core::mem::size_of::<T>())
        );
    }
    buffer
}

/// `vis(3)` for terminal text: complete UTF-8 characters pass through and every other
/// byte is encoded with `flag`.
pub(crate) fn strvis_bytes(src: &[u8], flag: c_int) -> Vec<u8> {
    // No byte encodes to more than four, the room tmux reserved.
    let mut out = reserve_or_fatal(
        src.len()
            .saturating_add(1)
            .saturating_mul(4),
    );
    let mut pieces = text_pieces(src);
    while let Some(piece) = pieces.next() {
        match piece {
            TextPiece::Character(character) => out.extend_from_slice(character.as_bytes()),
            TextPiece::Byte(byte) => match pieces
                .rest
                .first()
                .copied()
            {
                // Inside double quotes a `$` that starts a name would expand when read back.
                Some(next) if flag & VIS_DQ != 0 && byte == b'$' => {
                    if next.is_ascii_alphabetic() || matches!(next, b'_' | b'{') {
                        out.push(b'\\');
                    }
                    out.push(b'$');
                }
                next => vis_into(&mut out, byte, flag, next.unwrap_or(0)),
            },
        }
    }
    out
}

/// The `len` bytes at `src`; a null `src` is fine when `len` is zero.
///
/// # Safety
/// `src` must be readable for `len` bytes that outlive `'a`.
unsafe fn raw_bytes<'a>(src: *const c_char, len: size_t) -> &'a [u8] {
    if len == 0 {
        return &[];
    }
    ::core::slice::from_raw_parts(src.cast(), len)
}

/// Encodes `len` bytes at `src` into `dst` with a terminating NUL and returns the
/// encoded length.
///
/// # Safety
/// `src` must be readable for `len` bytes and `dst` writable for `4 * len + 1`.
pub unsafe fn utf8_strvis(dst: *mut c_char, src: *const c_char, len: size_t, flag: c_int) -> size_t {
    let encoded = strvis_bytes(raw_bytes(src, len), flag);
    ::core::ptr::copy_nonoverlapping(encoded.as_ptr(), dst.cast(), encoded.len());
    *dst.add(encoded.len()) = 0;
    encoded.len()
}

/// Encodes the C string `src` into a new C string in `*dst` and returns its length.
///
/// # Safety
/// `src` must be a C string and `dst` valid to write; `*dst` is for `free`.
pub unsafe fn utf8_stravis(dst: *mut *mut c_char, src: *const c_char, flag: c_int) -> size_t {
    let encoded = strvis_bytes(CStr::from_ptr(src).to_bytes(), flag);
    *dst = xmemdup(
        encoded
            .as_ptr()
            .cast(),
        encoded.len(),
    );
    encoded.len()
}

/// [`utf8_stravis`] for `srclen` bytes that may include NULs.
///
/// # Safety
/// `src` must be readable for `srclen` bytes and `dst` valid to write; `*dst` is for `free`.
pub unsafe fn utf8_stravisx(dst: *mut *mut c_char, src: *const c_char, srclen: size_t, flag: c_int) -> size_t {
    let encoded = strvis_bytes(raw_bytes(src, srclen), flag);
    *dst = xmemdup(
        encoded
            .as_ptr()
            .cast(),
        encoded.len(),
    );
    encoded.len()
}

/// Whether the C string `s` is complete UTF-8 characters and printable ASCII only.
///
/// # Safety
/// `s` must be a C string.
pub unsafe fn utf8_isvalid(s: *const c_char) -> c_int {
    text_pieces(CStr::from_ptr(s).to_bytes())
        .all(|piece| match piece {
            TextPiece::Character(_) => true,
            TextPiece::Byte(byte) => is_printable_ascii(byte),
        })
        .into()
}

/// A copy of the C string `src` with each character replaced by one `_` per column and
/// each byte other than printable ASCII by `_`.
///
/// # Safety
/// `src` must be a C string. The result is for `free`.
pub unsafe fn utf8_sanitize(src: *const c_char) -> *mut c_char {
    let text = CStr::from_ptr(src).to_bytes();
    // A character is never wider than its bytes, so the result is no longer than `text`.
    let mut sanitized = reserve_or_fatal(text.len());
    for piece in text_pieces(text) {
        match piece {
            TextPiece::Character(character) => {
                // tmux grows its buffer by the width before writing, a fatal zero-size
                // allocation when a zero-width character comes first.
                if sanitized.is_empty() && character.width == 0 {
                    crate::fatalx!("xreallocarray: zero size");
                }
                sanitized.resize(sanitized.len() + usize::from(character.width), b'_');
            }
            TextPiece::Byte(byte) => {
                sanitized.push(if is_printable_ascii(byte) { byte } else { b'_' });
            }
        }
    }
    xmemdup(
        sanitized
            .as_ptr()
            .cast(),
        sanitized.len(),
    )
}

/// The characters of an array built by `utf8_fromcstr`, without its empty terminator.
///
/// # Safety
/// `array` must point at such an array that outlives `'a`.
unsafe fn terminated_characters<'a>(array: *const Utf8Char) -> &'a [Utf8Char] {
    let mut len = 0;
    while !(*array.add(len)).is_empty() {
        len += 1;
    }
    ::core::slice::from_raw_parts(array, len)
}

/// # Safety
/// `s` must point at an array built by `utf8_fromcstr`.
pub unsafe fn utf8_strlen(s: *const Utf8Char) -> size_t {
    terminated_characters(s).len()
}

/// Columns taken by the first `n` characters of `s`, or all of them when `n` is -1.
///
/// # Safety
/// `s` must point at an array built by `utf8_fromcstr`.
pub unsafe fn utf8_strwidth(s: *const Utf8Char, n: ssize_t) -> u_int {
    let count = usize::try_from(n).unwrap_or(usize::MAX);
    terminated_characters(s)
        .iter()
        .take(count)
        .fold(0, |width: u_int, character| {
            // Wraps like C: a string's column total is an unsigned sum.
            width.wrapping_add(
                character
                    .width
                    .into(),
            )
        })
}

/// Splits the C string `src` into characters, a byte that starts none becoming a
/// one-column character of its own, followed by an empty terminator.
///
/// # Safety
/// `src` must be a C string. The result is for `free`.
pub unsafe fn utf8_fromcstr(src: *const c_char) -> *mut Utf8Char {
    let text = CStr::from_ptr(src).to_bytes();
    // At most one character per byte, plus the terminator.
    let mut characters = reserve_or_fatal(text.len() + 1);
    characters.extend(text_pieces(text).map(Utf8Char::from));
    characters.push(Utf8Char::EMPTY);
    let array = xreallocarray(::core::ptr::null_mut(), characters.len(), ::core::mem::size_of::<Utf8Char>())
        .cast::<Utf8Char>();
    ::core::ptr::copy_nonoverlapping(characters.as_ptr(), array, characters.len());
    array
}

/// Joins an array built by `utf8_fromcstr` back into a C string.
///
/// # Safety
/// `src` must point at such an array. The result is for `free`.
pub unsafe fn utf8_tocstr(src: *mut Utf8Char) -> *mut c_char {
    let characters = terminated_characters(src);
    let mut text = reserve_or_fatal(
        characters
            .iter()
            .map(Utf8Char::len)
            .sum(),
    );
    for character in characters {
        text.extend_from_slice(character.as_bytes());
    }
    xmemdup(
        text.as_ptr()
            .cast(),
        text.len(),
    )
}

/// Columns `text` takes: each character's width, one for each printable ASCII byte.
fn text_width(text: &[u8]) -> u_int {
    text_pieces(text).fold(0, |width: u_int, piece| {
        let columns = match piece {
            TextPiece::Character(character) => character
                .width
                .into(),
            TextPiece::Byte(byte) => is_printable_ascii(byte).into(),
        };
        // Wraps like C: a string's column total is an unsigned sum.
        width.wrapping_add(columns)
    })
}

/// # Safety
/// `s` must be a C string.
pub unsafe fn utf8_cstrwidth(s: *const c_char) -> u_int {
    text_width(CStr::from_ptr(s).to_bytes())
}

/// Spaces needed to bring `text` up to `width` columns.
fn padding_to(text: &[u8], width: u_int) -> usize {
    width.saturating_sub(text_width(text)) as usize
}

/// A copy of the C string `s` with spaces after it up to `width` columns.
///
/// # Safety
/// `s` must be a C string. The result is for `free`.
pub unsafe fn utf8_padcstr(s: *const c_char, width: u_int) -> *mut c_char {
    let text = CStr::from_ptr(s).to_bytes();
    let padding = padding_to(text, width);
    let mut padded = reserve_or_fatal(text.len() + padding);
    padded.extend_from_slice(text);
    padded.resize(text.len() + padding, b' ');
    xmemdup(
        padded
            .as_ptr()
            .cast(),
        padded.len(),
    )
}

/// A copy of the C string `s` with spaces before it up to `width` columns.
///
/// # Safety
/// `s` must be a C string. The result is for `free`.
pub unsafe fn utf8_rpadcstr(s: *const c_char, width: u_int) -> *mut c_char {
    let text = CStr::from_ptr(s).to_bytes();
    let padding = padding_to(text, width);
    let mut padded = reserve_or_fatal(text.len() + padding);
    padded.resize(padding, b' ');
    padded.extend_from_slice(text);
    xmemdup(
        padded
            .as_ptr()
            .cast(),
        padded.len(),
    )
}

/// Whether the C string `s`, read as `utf8_fromcstr` would, contains the character `*ud`.
///
/// # Safety
/// `s` must be a C string and `ud` valid to read.
pub unsafe fn utf8_cstrhas(s: *const c_char, ud: *const Utf8Char) -> c_int {
    let wanted = (*ud).as_bytes();
    text_pieces(CStr::from_ptr(s).to_bytes())
        .any(|piece| Utf8Char::from(piece).as_bytes() == wanted)
        .into()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::app::server::tests::message::global_options_guard;
    use crate::platform::libc_bindings::{LC_CTYPE, free, setlocale};
    use std::sync::MutexGuard;

    /// Selects a UTF-8 `LC_CTYPE`, since width comes from `mbtowc`/`wcwidth`.
    ///
    /// The returned guard is the one every test touching process-wide state takes,
    /// so the locale switch cannot race another test's decoding.
    pub(crate) fn utf8_ctype() -> MutexGuard<'static, ()> {
        let guard = global_options_guard();
        let chosen = unsafe { setlocale(LC_CTYPE, c"en_US.UTF-8".as_ptr()) };
        if chosen.is_null() {
            assert!(
                !unsafe { setlocale(LC_CTYPE, c"C.UTF-8".as_ptr()) }.is_null(),
                "no UTF-8 LC_CTYPE is available, so character width cannot be observed",
            );
        }
        guard
    }

    /// Feeds `bytes` through `utf8_open`/`utf8_append` the way the input parsers do,
    /// stopping at the first state that is not `UTF8_MORE`.
    fn decode(bytes: &[u8]) -> (utf8_state, Utf8Char) {
        let mut ud = Utf8Char::EMPTY;
        let (&first, rest) = bytes
            .split_first()
            .expect("something to decode");
        let mut state = unsafe { utf8_open(&mut ud, first) };
        if state != utf8_state::UTF8_MORE {
            return (state, ud);
        }
        for &byte in rest {
            state = unsafe { utf8_append(&mut ud, byte) };
            if state != utf8_state::UTF8_MORE {
                break;
            }
        }
        (state, ud)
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
    fn from_byte_matches_utf8_set() {
        let mut set = Utf8Char::placeholder(b'x');
        unsafe { utf8_set(&mut set, b'q') };
        let built = Utf8Char::from_byte(b'q');
        for value in [set, built] {
            assert_eq!(value.as_bytes(), b"q");
            assert_eq!(value.width(), 1);
            assert_eq!(value.decoded_len(), 1);
        }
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
        let mut from = Utf8Char::from_parts(b"abc", 1);
        from.set_bytes(b"z");
        let mut to = Utf8Char::EMPTY;
        unsafe { utf8_copy(&mut to, &from) };
        assert_eq!(to.as_bytes(), b"z");
        // The packed form of a short character reads three stored bytes, so the
        // cleared tail is what makes the copy encode like a fresh "z".
        let (mut copied, mut fresh) = (0, 0);
        unsafe {
            utf8_from_data(&to, &mut copied);
            utf8_from_data(&Utf8Char::from_byte(b'z'), &mut fresh);
        }
        assert_eq!(copied, fresh);
    }

    #[test]
    fn placeholder_byte_survives_the_packed_form() {
        let padding = Utf8Char::placeholder(b'!');
        assert!(padding.is_empty());
        assert_eq!(padding.first_byte(), b'!');

        let mut packed: utf8_char = 0;
        let mut unpacked = Utf8Char::EMPTY;
        unsafe {
            assert!(utf8_from_data(&padding, &mut packed) == utf8_state::UTF8_DONE);
            utf8_to_data(packed, &mut unpacked);
        }
        assert!(unpacked.is_empty());
        assert_eq!(unpacked.width(), 0);
        assert_eq!(unpacked.first_byte(), b'!');
    }

    #[test]
    fn fromcstr_ends_with_an_empty_entry() {
        let _ctype = utf8_ctype();
        let text = c"a世b";
        unsafe {
            let chars = utf8_fromcstr(text.as_ptr());
            assert_eq!(utf8_strlen(chars), 3);
            assert_eq!((*chars.add(1)).as_bytes(), "世".as_bytes());
            assert!((*chars.add(3)).is_empty());
            assert_eq!(utf8_strwidth(chars, -1), 4);
            assert_eq!(utf8_strwidth(chars, 1), 1);

            let back = utf8_tocstr(chars);
            assert_eq!(::core::ffi::CStr::from_ptr(back), text);
            free(back.cast());
            free(chars.cast());
        }
    }

    #[test]
    fn decodes_multibyte_characters_with_their_width() {
        let _ctype = utf8_ctype();

        let (state, accent) = decode("é".as_bytes());
        assert!(state == utf8_state::UTF8_DONE);
        assert_eq!(accent.as_bytes(), "é".as_bytes());
        assert_eq!(accent.width(), 1);
        assert_eq!(accent.decoded_len(), 2);

        let (state, wide) = decode("世".as_bytes());
        assert!(state == utf8_state::UTF8_DONE);
        assert_eq!(wide.as_bytes(), "世".as_bytes());
        assert_eq!(wide.width(), 2);

        let (state, emoji) = decode("😀".as_bytes());
        assert!(state == utf8_state::UTF8_DONE);
        assert_eq!(emoji.len(), 4);
        assert_eq!(emoji.width(), 2);
    }

    #[test]
    fn rejects_bytes_that_cannot_start_a_sequence() {
        for byte in [b'A', 0x80, 0xc0, 0xc1, 0xf5, 0xff] {
            let mut ud = Utf8Char::EMPTY;
            assert!(unsafe { utf8_open(&mut ud, byte) } == utf8_state::UTF8_ERROR);
            assert!(ud.is_empty(), "{byte:#x} left a length behind");
        }
    }

    #[test]
    fn reports_how_far_a_broken_sequence_got() {
        let _ctype = utf8_ctype();

        // A non-continuation byte is only reported once the expected length is in.
        let (state, broken) = decode(b"\xe4A");
        assert!(state == utf8_state::UTF8_MORE);
        assert_eq!(broken.decoded_len(), 2);
        let (state, broken) = decode(b"\xe4AB");
        assert!(state == utf8_state::UTF8_ERROR);
        assert_eq!(broken.len(), 3);
        assert_eq!(broken.decoded_len(), 3);

        // Cut short: still waiting, with the expected length already known.
        let (state, short) = decode(b"\xe4\xb8");
        assert!(state == utf8_state::UTF8_MORE);
        assert_eq!(short.len(), 3);
        assert_eq!(short.decoded_len(), 2);

        // Well formed bytes that encode no character (a UTF-16 surrogate).
        let (state, surrogate) = decode(b"\xed\xa0\x80");
        assert!(state == utf8_state::UTF8_ERROR);
        assert_eq!(surrogate.decoded_len(), 3);
    }

    // The registry, width overrides, text helpers and combining rules were rewritten
    // over slices after a differential run against the C2Rust translation (identical
    // output over 17,000 byte strings, every Hangul Jamo lead byte, the emoji planes,
    // U+0000-U+07FF through wctomb, hand-built packed forms and 46 `codepoint-widths`
    // entries). These cases pin each rule.

    #[test]
    fn registry_indexes_long_characters_in_first_seen_order() {
        let mut registry = CharacterRegistry::new();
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
        // The registry is process-wide; hold the shared guard while touching it.
        let _ctype = utf8_ctype();
        let grin = Utf8Char::from_parts("\u{1f600}".as_bytes(), 2);
        let packed = pack_character(&grin).expect("room in the registry");
        assert_eq!(packed & !0xffffff, packed_header(4, 2));
        let back = unpack_character(packed);
        assert_eq!(back.as_bytes(), grin.as_bytes());
        assert_eq!((back.width(), back.decoded_len()), (2, 4));

        let unknown = unpack_character(packed_header(4, 1) | 0xffffff);
        assert_eq!(unknown.as_bytes(), b"    ");
        assert_eq!(unknown.width(), 1);

        // Blanks for a character that cannot be packed keep its width.
        assert_eq!(blank_packed(0), 0x2000_0000);
        assert_eq!(blank_packed(1), 0x4100_0020);
        assert_eq!(blank_packed(2), 0x4100_2020);
        assert_eq!(utf8_build_one(b'x'), 0x4100_0078);
    }

    #[test]
    fn default_width_overrides_are_sorted_without_duplicates() {
        assert!(
            DEFAULT_WIDTH_OVERRIDES
                .windows(2)
                .all(|pair| pair[0].0 < pair[1].0)
        );
    }

    /// DIFF.md "codepoint-widths 区间终点为 U+7FFFFFFF": tmux's `wchar_t` loop counter
    /// overflows (UB, never ends); the inclusive range here stops after the last code point.
    #[test]
    fn a_range_ending_at_the_largest_code_point_terminates() {
        let (codepoints, width) = parse_width_override(b"U+7FFFFFFE-U+7FFFFFFF=2").unwrap();
        assert_eq!(codepoints.collect::<Vec<_>>(), [0x7fff_fffe, 0x7fff_ffff]);
        assert_eq!(width, 2);
    }

    #[test]
    fn codepoint_width_entries_parse_like_tmux() {
        let _ctype = utf8_ctype();
        let parse = |entry: &[u8]| {
            // A failed `mbtowc` keeps its partial state, as in tmux; start each case clean.
            unsafe { mbtowc(::core::ptr::null_mut(), ::core::ptr::null(), 0) };
            parse_width_override(entry)
                .map(|(codepoints, width)| (*codepoints.start(), *codepoints.end(), width))
        };
        let cases: [(&[u8], Option<(wchar_t, wchar_t, u8)>); 24] = [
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

    #[test]
    fn strvis_passes_characters_and_escapes_bytes_and_variables() {
        let _ctype = utf8_ctype();
        let log = crate::platform::libc_bindings::VIS_OCTAL
            | crate::platform::libc_bindings::VIS_CSTYLE
            | crate::platform::libc_bindings::VIS_TAB
            | crate::platform::libc_bindings::VIS_NL;
        assert_eq!(strvis_bytes("a\u{4e16}\u{e9}".as_bytes(), log), "a\u{4e16}\u{e9}".as_bytes());
        assert_eq!(strvis_bytes(b"\xe4A\xff", log), b"\\344A\\377");
        assert_eq!(strvis_bytes(b"\xff", 0), b"\\M^?");
        assert_eq!(strvis_bytes(b"\x001", log), b"\\0001");

        let text = b"$HOME ${x} $_ $1 $";
        assert_eq!(strvis_bytes(text, log), text);
        assert_eq!(strvis_bytes(text, log | VIS_DQ), b"\\$HOME \\${x} \\$_ $1 $");
    }

    #[test]
    fn text_helpers_read_characters_and_printable_bytes() {
        let _ctype = utf8_ctype();
        let owned = |text: *mut c_char| unsafe {
            let bytes = CStr::from_ptr(text)
                .to_bytes()
                .to_vec();
            free(text.cast());
            bytes
        };
        unsafe {
            let wide = c"a\u{4e16}b".as_ptr();
            assert_eq!(utf8_isvalid(wide), 1);
            assert_eq!(owned(utf8_sanitize(wide)), b"a__b");
            assert_eq!(utf8_cstrwidth(wide), 4);
            assert_eq!(owned(utf8_padcstr(wide, 6)), "a\u{4e16}b  ".as_bytes());
            assert_eq!(owned(utf8_rpadcstr(wide, 6)), "  a\u{4e16}b".as_bytes());
            assert_eq!(owned(utf8_padcstr(wide, 3)), "a\u{4e16}b".as_bytes());
            let han = Utf8Char::from_parts("\u{4e16}".as_bytes(), 2);
            assert_eq!(utf8_cstrhas(wide, &han), 1);

            // A broken sequence falls back to its first byte, then reading resumes.
            let broken = c"\xe4A".as_ptr();
            assert_eq!(utf8_isvalid(broken), 0);
            assert_eq!(owned(utf8_sanitize(broken)), b"_A");
            assert_eq!(utf8_cstrwidth(broken), 1);
            let lead = Utf8Char::from_byte(0xe4);
            assert_eq!(utf8_cstrhas(broken, &lead), 1);

            let control = c"\x7f\t".as_ptr();
            assert_eq!(utf8_isvalid(control), 0);
            assert_eq!(owned(utf8_sanitize(control)), b"__");
            assert_eq!(utf8_cstrwidth(control), 0);
        }
    }

    #[test]
    fn has_whitespace_checks_every_code_point() {
        let _ctype = utf8_ctype();
        let check = |bytes: &[u8]| has_whitespace(&Utf8Char::from_parts(bytes, 1));
        assert!(check("x\u{3000}".as_bytes()));
        assert!(check(b"\t"));
        assert!(check("\u{85}".as_bytes()));
        assert!(!check("\u{e9}\u{301}".as_bytes()));
        // An undecodable sequence stops the search before a later space.
        assert!(!check(b"\xff "));
        assert!(!check(b"\xe4 "));
    }
}
