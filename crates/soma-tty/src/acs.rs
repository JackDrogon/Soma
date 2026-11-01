use std::slice;

use soma_text::utf8::utf8_char::Utf8Char;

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

/// What to send for alternate character set character `character`: the
/// terminal's own mapping when it needs one, else the UTF-8 drawing. `None`
/// when there is no mapping and the byte is sent as it is.
pub fn tty_acs_get(character: u8) -> Option<AcsDrawing> {
    ACS_UTF8
        .binary_search_by_key(&character, |&(key, _)| key)
        .ok()
        .map(|index| AcsDrawing::Utf8(ACS_UTF8[index].1))
}

/// Copies a terminal mapping so output need not retain a borrow of its terminal description.
#[derive(Clone, Copy, Debug)]
pub enum AcsDrawing {
    /// One byte copied from the terminal's own alternate-character-set mapping.
    Terminal(u8),
    /// Static UTF-8 bytes for the corresponding VT100 drawing character.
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
    use crate::client_tty::tty::Tty;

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
        use soma_kernel::client_flags::ClientFlags;
        use soma_terminfo::tparm::Variables;

        use super::*;
        use crate::term::TermCaps;

        /// Given a UTF-8 client without forced ACS, known drawings use UTF-8 and unknown bytes stay unmapped.
        #[test]
        fn utf8_clients_use_unicode_drawings_without_terminal_acs() {
            let mut tty = Tty::new();
            tty.install_term(Box::new(TermCaps::new(b"test", None)));
            let flags = ClientFlags::UTF8;

            assert_eq!(
                tty.acs_drawing(flags, b'q')
                    .unwrap()
                    .as_ref(),
                "─".as_bytes()
            );
            assert!(
                tty.acs_drawing(flags, b'Z')
                    .is_none()
            );
        }

        /// A terminal whose U8 capability selects its own alternate character set.
        fn terminal() -> Tty {
            let mut tty = Tty::new();
            let mut term = Box::new(TermCaps::new(b"test", None));
            term.apply(b"U8=0:acsc=qx", false);
            term.apply_overrides(&Variables::default(), &[]);
            tty.install_term(term);
            tty
        }

        /// Given U8=0, when a UTF-8 client selects ACS, then the terminal still requires its own mapping.
        #[test]
        fn terminal_u8_zero_overrides_the_client_utf8_flag() {
            // Given
            let tty = terminal();
            // When / Then
            assert!(
                tty.term()
                    .needs_acs(ClientFlags::UTF8)
            );
            assert_eq!(
                tty.acs_drawing(ClientFlags::UTF8, b'q')
                    .expect("terminal mapping")
                    .as_ref(),
                b"x"
            );
        }

        /// Given a terminal mapping, when selected, then its byte survives the description's retirement.
        #[test]
        fn selected_mapping_owns_the_terminal_byte() {
            // Given
            let mut tty = terminal();
            // When
            let drawing = tty
                .acs_drawing(ClientFlags::empty(), b'q')
                .expect("q is mapped by the terminal");
            drop(tty.take_term());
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
                tty.acs_drawing(ClientFlags::empty(), b'a')
                    .is_none(),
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
