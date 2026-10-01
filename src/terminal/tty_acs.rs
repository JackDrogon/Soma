use crate::terminal::tty::{Tty, TtyCode};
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

pub(crate) fn tty_acs_needed_for(terminal: &Tty, flags: crate::app::server_client::ClientFlags) -> bool {
    let term = terminal.term();
    if term.has(TtyCode::TTYC_U8) && term.number(TtyCode::TTYC_U8) == 0 {
        return true;
    }
    !flags.intersects(crate::app::server_client::ClientFlags::UTF8)
}

/// What to send for alternate character set character `character`: the
/// terminal's own mapping when it needs one, else the UTF-8 drawing. `None`
/// when there is no mapping and the byte is sent as it is.
pub(crate) fn tty_acs_get(character: u8) -> Option<AcsDrawing> {
    ACS_UTF8
        .binary_search_by_key(&character, |&(key, _)| key)
        .ok()
        .map(|index| AcsDrawing::Utf8(ACS_UTF8[index].1))
}

pub(crate) fn tty_acs_get_for(
    terminal: &Tty,
    flags: crate::app::server_client::ClientFlags,
    character: u8,
) -> Option<AcsDrawing> {
    if tty_acs_needed_for(terminal, flags) {
        let mapped = terminal
            .term()
            .acs[character as usize];
        return (mapped != 0).then_some(AcsDrawing::Terminal(mapped));
    }
    tty_acs_get(character)
}

/// Copies a terminal mapping so output need not retain a borrow of its terminal description.
#[derive(Clone, Copy, Debug)]
pub(crate) enum AcsDrawing {
    Terminal(u8),
    Utf8(&'static [u8]),
}

impl AsRef<[u8]> for AcsDrawing {
    fn as_ref(&self) -> &[u8] {
        match self {
            Self::Terminal(byte) => slice::from_ref(byte),
            Self::Utf8(bytes) => bytes,
        }
    }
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
    let storage = character.stored_bytes();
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

    mod stored_reverse_lookup {
        use super::*;

        /// Given a shortened character with a stored NUL, when looked up, then bytes after that NUL are ignored.
        #[test]
        fn nul_ends_the_stored_comparison() {
            // Given
            let mut character = Utf8Char::from_parts(b"\xe2\x94\x80\0\xff", 1);
            character.set_bytes(b"\xe2\x94\x80");
            // When / Then
            assert_eq!(tty_acs_reverse_get(&character), Some(b'q'), "stored NUL ends the ACS key");
        }
    }

    mod terminal_mapping {
        use super::*;
        use crate::terminal::tty_term::{TermCaps, tty_term_apply};

        /// A terminal whose U8 capability selects its own alternate character set.
        fn terminal() -> Tty {
            let mut tty = Tty::new();
            let mut term = TermCaps::unregistered_for_test();
            tty_term_apply(&mut term, b"U8=0", false);
            term.acs[b'q' as usize] = b'x';
            tty.term = Some(term);
            tty
        }

        /// Given a terminal mapping, when selected, then its byte survives the description's retirement.
        #[test]
        fn selected_mapping_owns_the_terminal_byte() {
            // Given
            let mut tty = terminal();
            // When
            let drawing = tty_acs_get_for(&tty, crate::app::server_client::ClientFlags::empty(), b'q')
                .expect("q is mapped by the terminal");
            drop(
                tty.term
                    .take(),
            );
            // Then
            assert_eq!(drawing.as_ref(), b"x", "the selected byte does not borrow the retired description");
        }

        /// Given an unmapped terminal character, when selected, then output falls back to the original byte.
        #[test]
        fn missing_terminal_mapping_stays_absent() {
            // Given
            let tty = terminal();
            // When / Then
            assert!(
                tty_acs_get_for(&tty, crate::app::server_client::ClientFlags::empty(), b'a').is_none(),
                "an absent terminal mapping is not UTF-8 fallback"
            );
        }
    }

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
            // Without a terminal, only the static UTF-8 table is used.
            let actual = tty_acs_get(character);
            assert_eq!(
                actual
                    .as_ref()
                    .map(AsRef::as_ref),
                expected,
                "{character:#x}"
            );
        }
        let horizontal = tty_acs_get(b'q').expect("horizontal line has a UTF-8 drawing");
        assert_eq!(horizontal.as_ref(), b"\xE2\x94\x80");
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
