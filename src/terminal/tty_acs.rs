use crate::app::server_client::CLIENT_UTF8;
use crate::terminal::tty::{tty, tty_code_code};
use crate::terminal::tty_term::{tty_term_has, tty_term_number};
use crate::terminal::utf8::Utf8Char;
use std::slice;

/// The UTF-8 drawing of each VT100 alternate character set character, for a
/// terminal that is sent UTF-8 instead. Sorted by character.
static ACS_UTF8: [(u8, &[u8]); 36] = [
    (b'+', b"\xE2\x86\x92"),
    (b',', b"\xE2\x86\x90"),
    (b'-', b"\xE2\x86\x91"),
    (b'.', b"\xE2\x86\x93"),
    (b'0', b"\xE2\x96\xAE"),
    (b'`', b"\xE2\x97\x86"),
    (b'a', b"\xE2\x96\x92"),
    (b'b', b"\xE2\x90\x89"),
    (b'c', b"\xE2\x90\x8C"),
    (b'd', b"\xE2\x90\x8D"),
    (b'e', b"\xE2\x90\x8A"),
    (b'f', b"\xC2\xB0"),
    (b'g', b"\xC2\xB1"),
    (b'h', b"\xE2\x90\xA4"),
    (b'i', b"\xE2\x90\x8B"),
    (b'j', b"\xE2\x94\x98"),
    (b'k', b"\xE2\x94\x90"),
    (b'l', b"\xE2\x94\x8C"),
    (b'm', b"\xE2\x94\x94"),
    (b'n', b"\xE2\x94\xBC"),
    (b'o', b"\xE2\x8E\xBA"),
    (b'p', b"\xE2\x8E\xBB"),
    (b'q', b"\xE2\x94\x80"),
    (b'r', b"\xE2\x8E\xBC"),
    (b's', b"\xE2\x8E\xBD"),
    (b't', b"\xE2\x94\x9C"),
    (b'u', b"\xE2\x94\xA4"),
    (b'v', b"\xE2\x94\xB4"),
    (b'w', b"\xE2\x94\xAC"),
    (b'x', b"\xE2\x94\x82"),
    (b'y', b"\xE2\x89\xA4"),
    (b'z', b"\xE2\x89\xA5"),
    (b'{', b"\xCF\x80"),
    (b'|', b"\xE2\x89\xA0"),
    (b'}', b"\xC2\xA3"),
    (b'~', b"\xC2\xB7"),
];

/// Two-byte UTF-8 characters a terminal without UTF-8 draws from its
/// alternate character set instead. Sorted by bytes.
static ACS_REVERSE_TWO_BYTES: [(&[u8], u8); 1] = [(b"\xC2\xB7", b'~')];

/// Three-byte UTF-8 line drawing characters a terminal without UTF-8 draws
/// from its alternate character set instead. Sorted by bytes.
static ACS_REVERSE_THREE_BYTES: [(&[u8], u8); 32] = [
    (b"\xE2\x94\x80", b'q'),
    (b"\xE2\x94\x81", b'q'),
    (b"\xE2\x94\x82", b'x'),
    (b"\xE2\x94\x83", b'x'),
    (b"\xE2\x94\x8C", b'l'),
    (b"\xE2\x94\x8F", b'k'),
    (b"\xE2\x94\x90", b'k'),
    (b"\xE2\x94\x93", b'l'),
    (b"\xE2\x94\x94", b'm'),
    (b"\xE2\x94\x97", b'm'),
    (b"\xE2\x94\x98", b'j'),
    (b"\xE2\x94\x9B", b'j'),
    (b"\xE2\x94\x9C", b't'),
    (b"\xE2\x94\xA3", b't'),
    (b"\xE2\x94\xA4", b'u'),
    (b"\xE2\x94\xAB", b'u'),
    (b"\xE2\x94\xB3", b'w'),
    (b"\xE2\x94\xB4", b'v'),
    (b"\xE2\x94\xBB", b'v'),
    (b"\xE2\x94\xBC", b'n'),
    (b"\xE2\x95\x8B", b'n'),
    (b"\xE2\x95\x90", b'q'),
    (b"\xE2\x95\x91", b'x'),
    (b"\xE2\x95\x94", b'l'),
    (b"\xE2\x95\x97", b'k'),
    (b"\xE2\x95\x9A", b'm'),
    (b"\xE2\x95\x9D", b'j'),
    (b"\xE2\x95\xA0", b't'),
    (b"\xE2\x95\xA3", b'u'),
    (b"\xE2\x95\xA6", b'w'),
    (b"\xE2\x95\xA9", b'v'),
    (b"\xE2\x95\xAC", b'n'),
];

// Border pieces, indexed by the `CELL_*` cell type.

static DOUBLE_BORDERS: [Utf8Char; 13] = [
    Utf8Char::EMPTY,
    Utf8Char::from_parts(b"\xE2\x95\x91", 1),
    Utf8Char::from_parts(b"\xE2\x95\x90", 1),
    Utf8Char::from_parts(b"\xE2\x95\x94", 1),
    Utf8Char::from_parts(b"\xE2\x95\x97", 1),
    Utf8Char::from_parts(b"\xE2\x95\x9A", 1),
    Utf8Char::from_parts(b"\xE2\x95\x9D", 1),
    Utf8Char::from_parts(b"\xE2\x95\xA6", 1),
    Utf8Char::from_parts(b"\xE2\x95\xA9", 1),
    Utf8Char::from_parts(b"\xE2\x95\xA0", 1),
    Utf8Char::from_parts(b"\xE2\x95\xA3", 1),
    Utf8Char::from_parts(b"\xE2\x95\xAC", 1),
    Utf8Char::from_parts(b"\xC2\xB7", 1),
];
static HEAVY_BORDERS: [Utf8Char; 13] = [
    Utf8Char::EMPTY,
    Utf8Char::from_parts(b"\xE2\x94\x83", 1),
    Utf8Char::from_parts(b"\xE2\x94\x81", 1),
    Utf8Char::from_parts(b"\xE2\x94\x8F", 1),
    Utf8Char::from_parts(b"\xE2\x94\x93", 1),
    Utf8Char::from_parts(b"\xE2\x94\x97", 1),
    Utf8Char::from_parts(b"\xE2\x94\x9B", 1),
    Utf8Char::from_parts(b"\xE2\x94\xB3", 1),
    Utf8Char::from_parts(b"\xE2\x94\xBB", 1),
    Utf8Char::from_parts(b"\xE2\x94\xA3", 1),
    Utf8Char::from_parts(b"\xE2\x94\xAB", 1),
    Utf8Char::from_parts(b"\xE2\x95\x8B", 1),
    Utf8Char::from_parts(b"\xC2\xB7", 1),
];
static ROUNDED_BORDERS: [Utf8Char; 13] = [
    Utf8Char::EMPTY,
    Utf8Char::from_parts(b"\xE2\x94\x82", 1),
    Utf8Char::from_parts(b"\xE2\x94\x80", 1),
    Utf8Char::from_parts(b"\xE2\x95\xAD", 1),
    Utf8Char::from_parts(b"\xE2\x95\xAE", 1),
    Utf8Char::from_parts(b"\xE2\x95\xB0", 1),
    Utf8Char::from_parts(b"\xE2\x95\xAF", 1),
    Utf8Char::from_parts(b"\xE2\x94\xB3", 1),
    Utf8Char::from_parts(b"\xE2\x94\xBB", 1),
    Utf8Char::from_parts(b"\xE2\x94\x9C", 1),
    Utf8Char::from_parts(b"\xE2\x94\xA4", 1),
    Utf8Char::from_parts(b"\xE2\x95\x8B", 1),
    Utf8Char::from_parts(b"\xC2\xB7", 1),
];

/// The double-line border piece for a `CELL_*` cell type.
#[inline]
#[must_use]
pub fn tty_acs_double_borders(cell_type: i32) -> &'static Utf8Char {
    &DOUBLE_BORDERS[cell_type as usize]
}

/// The heavy-line border piece for a `CELL_*` cell type.
#[inline]
#[must_use]
pub fn tty_acs_heavy_borders(cell_type: i32) -> &'static Utf8Char {
    &HEAVY_BORDERS[cell_type as usize]
}

/// The rounded border piece for a `CELL_*` cell type.
#[inline]
#[must_use]
pub fn tty_acs_rounded_borders(cell_type: i32) -> &'static Utf8Char {
    &ROUNDED_BORDERS[cell_type as usize]
}

/// Whether the terminal draws line characters from its own alternate
/// character set rather than being sent UTF-8: always without a tty, and
/// when the terminal says `U8#0` or the client is not UTF-8.
pub unsafe fn tty_acs_needed(tty: *mut tty) -> bool {
    if tty.is_null() {
        return false;
    }
    let terminal = &*tty;
    let term = terminal.term;
    if tty_term_has(term, tty_code_code::TTYC_U8) != 0 && tty_term_number(term, tty_code_code::TTYC_U8) == 0 {
        return true;
    }
    let client = &*terminal.client;
    client.flags & CLIENT_UTF8 as u64 == 0
}

/// What to send for alternate character set character `character`: the
/// terminal's own mapping when it needs one, else the UTF-8 drawing. `None`
/// when there is no mapping and the byte is sent as it is.
///
/// # Safety
/// `tty` must be null or a live tty with a description. The bytes borrow from
/// that description or from a static table and must not outlive the
/// description.
pub unsafe fn tty_acs_get<'a>(tty: *mut tty, character: u8) -> Option<&'a [u8]> {
    if tty_acs_needed(tty) {
        let terminal = &*tty;
        let term = &*terminal.term;
        let mapped = &term.acs[character as usize];
        return (*mapped != 0).then(|| slice::from_ref(mapped));
    }
    ACS_UTF8
        .binary_search_by_key(&character, |&(key, _)| key)
        .ok()
        .map(|index| ACS_UTF8[index].1)
}

/// The alternate character set character that draws `character`, for a
/// terminal without UTF-8.
///
/// Like C `strcmp` on the stored bytes, the key runs to the first NUL in the
/// storage, which may lie past the character's length.
#[must_use]
pub fn tty_acs_reverse_get(character: &Utf8Char) -> Option<u8> {
    let table: &[(&[u8], u8)] = match character.len() {
        2 => &ACS_REVERSE_TWO_BYTES,
        3 => &ACS_REVERSE_THREE_BYTES,
        _ => return None,
    };
    // SAFETY: `as_ptr` is valid for `Utf8Char::CAPACITY` bytes.
    let storage = unsafe { ::core::slice::from_raw_parts(character.as_ptr(), Utf8Char::CAPACITY) };
    let key = match storage
        .iter()
        .position(|&byte| byte == 0)
    {
        Some(end) => &storage[..end],
        None => storage,
    };
    table
        .binary_search_by(|&(bytes, _)| bytes.cmp(key))
        .ok()
        .map(|index| table[index].1)
}

// The lookups replaced libc `bsearch`, which finds an equal key in a table
// sorted by `strcmp`/byte order. These pin that contract for every table.
#[cfg(test)]
mod tests {
    use super::*;
    use std::ptr;

    #[test]
    fn tables_are_sorted_for_binary_search() {
        assert!(
            ACS_UTF8
                .windows(2)
                .all(|pair| pair[0].0 < pair[1].0)
        );
        for table in [&ACS_REVERSE_TWO_BYTES[..], &ACS_REVERSE_THREE_BYTES[..]] {
            assert!(
                table
                    .windows(2)
                    .all(|pair| pair[0].0 < pair[1].0)
            );
        }
    }

    #[test]
    fn utf8_drawing_is_found_for_every_mapped_character() {
        for character in 0..=u8::MAX {
            let expected = ACS_UTF8
                .iter()
                .find(|(key, _)| *key == character)
                .map(|(_, bytes)| *bytes);
            // A null tty never needs the terminal's own mapping.
            let actual = unsafe { tty_acs_get(ptr::null_mut(), character) };
            assert_eq!(actual, expected, "{character:#x}");
        }
        assert_eq!(unsafe { tty_acs_get(ptr::null_mut(), b'q') }, Some(&b"\xE2\x94\x80"[..]));
    }

    #[test]
    fn reverse_lookup_matches_the_whole_stored_string() {
        for (bytes, key) in ACS_REVERSE_TWO_BYTES
            .iter()
            .chain(&ACS_REVERSE_THREE_BYTES)
        {
            assert_eq!(tty_acs_reverse_get(&Utf8Char::from_parts(bytes, 1)), Some(*key));
        }
        assert_eq!(tty_acs_reverse_get(&Utf8Char::from_parts(b"\xE2\x94\x84", 1)), None);
        assert_eq!(tty_acs_reverse_get(&Utf8Char::from_parts(b"\xE2\x94", 1)), None);
        assert_eq!(tty_acs_reverse_get(&Utf8Char::from_byte(b'q')), None);

        // A stale byte after the length is part of the C string compared.
        let mut stale = Utf8Char::from_parts(b"\xE2\x94\x80\x80", 1);
        stale.set_bytes(b"\xE2\x94\x80");
        assert_eq!(tty_acs_reverse_get(&stale), None);
    }
}
