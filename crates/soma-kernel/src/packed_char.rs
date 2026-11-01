//! The shared 32-bit character encoding used by keys and grid cells.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::marker::PhantomData;

use soma_text::utf8::utf8_char::{Utf8Char, Utf8DecodeStatus};

use crate::utf8::diagnostics::TextDiagnostics;

/// Inline bytes or a role-local character index, with length and width in the header.
pub type PackedUtf8Char = u32;

/// Interned character bytes indexed in first-seen order, backing tmux's `utf8_put_item()` role.
/// Both maps grow together and indices fit in the packed format's low 24 bits.
#[derive(Default)]
struct CharacterRegistry {
    bytes_by_index: Vec<[u8; Utf8Char::CAPACITY]>,
    index_by_bytes: BTreeMap<Box<[u8]>, u32>,
}

impl CharacterRegistry {
    const INDEX_LIMIT: usize = 1 << 24;

    /// Port of `utf8_put_item()`: reuses an identity or stores new bytes and logs the decision.
    /// Input must fit character storage; exhausting the 24-bit index space yields `None` unchanged.
    fn index_of<D: TextDiagnostics>(&mut self, bytes: &[u8]) -> Option<u32> {
        if let Some(&index) = self
            .index_by_bytes
            .get(bytes)
        {
            D::log_registry(bytes, index, false);
            return Some(index);
        }
        let index = self
            .bytes_by_index
            .len();
        if index == Self::INDEX_LIMIT {
            return None;
        }
        let index = index as u32;
        let mut stored = [0; Utf8Char::CAPACITY];
        stored[..bytes.len()].copy_from_slice(bytes);
        self.bytes_by_index
            .push(stored);
        self.index_by_bytes
            .insert(bytes.into(), index);
        D::log_registry(bytes, index, true);
        Some(index)
    }

    fn bytes_at(&self, index: u32) -> Option<&[u8; Utf8Char::CAPACITY]> {
        self.bytes_by_index
            .get(index as usize)
    }
}

/// Role-local identities for characters too long for three inline bytes.
/// Entries are never removed: keys and grid cells retain their indices.
pub struct CharacterTable<D: TextDiagnostics> {
    registry: RefCell<CharacterRegistry>,
    diagnostics: PhantomData<D>,
}

impl<D: TextDiagnostics> Default for CharacterTable<D> {
    fn default() -> Self {
        Self {
            registry: RefCell::default(),
            diagnostics: PhantomData,
        }
    }
}

impl<D: TextDiagnostics> CharacterTable<D> {
    /// Packs retained inline storage or an index that remains stable for this table's lifetime.
    /// Packing from `utf8_from_data()`; widths above two terminate the process, and index exhaustion
    /// yields `None`. Long characters must later be unpacked through this same table.
    pub(crate) fn pack(&self, character: &Utf8Char) -> Option<PackedUtf8Char> {
        if character.width() > 2 {
            D::reject_width(character.width());
        }
        let index = if character.len() <= 3 {
            let bytes = character.stored_bytes();
            u32::from_le_bytes([bytes[0], bytes[1], bytes[2], 0])
        } else {
            self.registry
                .borrow_mut()
                .index_of::<D>(character.as_bytes())?
        };
        let packed = packed_header(character.len() as u32, u32::from(character.width())) | index;
        D::log_packed(character.as_bytes(), character.width(), packed);
        Some(packed)
    }

    /// Uses width-preserving blanks when all registry indices are occupied.
    pub fn pack_or_blank(&self, character: &Utf8Char) -> (Utf8DecodeStatus, PackedUtf8Char) {
        match self.pack(character) {
            Some(packed) => (Utf8DecodeStatus::UTF8_DONE, packed),
            None => (Utf8DecodeStatus::UTF8_ERROR, blank_packed(character.width())),
        }
    }

    /// Restores inline storage or this table's indexed bytes; missing indices become spaces.
    /// Port of `utf8_to_data()`; it logs the restored value without modifying the registry.
    pub fn unpack(&self, packed: PackedUtf8Char) -> Utf8Char {
        let len = ((packed >> 24) & 0x1f) as u8;
        // A zero width header decodes to 255, as in C's unsigned packed format.
        let width = ((packed >> 29) as u8).wrapping_sub(1);
        let mut bytes = [0; Utf8Char::CAPACITY];
        if len <= 3 {
            bytes[..3].copy_from_slice(&packed.to_le_bytes()[..3]);
        } else {
            let registry = self
                .registry
                .borrow();
            let len = usize::from(len);
            match registry.bytes_at(packed & 0xffffff) {
                Some(stored) => bytes[..len].copy_from_slice(&stored[..len]),
                None => bytes[..len].fill(b' '),
            }
        }
        let character = Utf8Char::from_stored_bytes(bytes, len, width);
        D::log_unpacked(packed, character.as_bytes(), character.width());
        character
    }
}

/// Length starts at bit 24, width plus one at bit 29.
#[inline]
const fn packed_header(len: u32, width: u32) -> PackedUtf8Char {
    (len << 24) | ((width + 1) << 29)
}

/// Encodes the fallback from `utf8_from_data()` when interning fails, retaining its exact blank bits.
#[inline]
const fn blank_packed(width: u8) -> PackedUtf8Char {
    match width {
        0 => packed_header(0, 0),
        1 => packed_header(1, 1) | 0x20,
        _ => packed_header(1, 1) | 0x2020,
    }
}

/// The packed form of a single one-column byte.
#[inline]
#[must_use]
pub const fn utf8_build_one(ch: u8) -> PackedUtf8Char {
    packed_header(1, 1) | ch as PackedUtf8Char
}

#[cfg(test)]
mod tests {
    use soma_text::utf8::utf8_char::{Utf8Char, Utf8DecodeStatus};

    use super::{PackedUtf8Char, TextDiagnostics, blank_packed, packed_header, utf8_build_one};

    type CharacterTable = super::CharacterTable<RejectDiagnostics>;

    struct RejectDiagnostics;

    impl TextDiagnostics for RejectDiagnostics {
        fn log_registry(_: &[u8], _: u32, _: bool) {}
        fn log_packed(_: &[u8], _: u8, _: PackedUtf8Char) {}
        fn log_unpacked(_: PackedUtf8Char, _: &[u8], _: u8) {}
        fn reject_width(_: u8) -> ! {
            panic!("unexpected width rejection")
        }
        fn log_character(_: &[u8], _: u32) {
            panic!("packing must not decode characters")
        }
        fn log_cached_width(_: u32, _: u8) {
            panic!("packing must not measure characters")
        }
        fn character_overflow() -> ! {
            panic!("packing must not append characters")
        }
        fn zero_size() -> ! {
            panic!("packing must not sanitize text")
        }
    }

    mod character_registry {
        use super::super::CharacterRegistry;
        use super::RejectDiagnostics;

        #[test]
        fn registry_indexes_long_characters_in_first_seen_order() {
            let mut registry = CharacterRegistry::default();
            let grin = "\u{1f600}".as_bytes();
            let wave = "\u{1f44b}".as_bytes();
            assert_eq!(registry.index_of::<RejectDiagnostics>(grin), Some(0));
            assert_eq!(registry.index_of::<RejectDiagnostics>(wave), Some(1));
            assert_eq!(registry.index_of::<RejectDiagnostics>(grin), Some(0));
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
    }

    #[test]
    fn long_characters_round_trip_and_unknown_indices_come_back_as_spaces() {
        let utf8 = CharacterTable::default();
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
        assert_eq!(blank_packed(0), 0x2000_0000);
        assert_eq!(blank_packed(1), 0x4100_0020);
        assert_eq!(blank_packed(2), 0x4100_2020);
        assert_eq!(utf8_build_one(b'x'), 0x4100_0078);
    }

    /// Retained inline bytes survive even when the packed length is zero or one.
    #[test]
    fn inline_storage_and_zero_width_headers_keep_their_bit_patterns() {
        let table = CharacterTable::default();
        let marker = Utf8Char::placeholder(b'!');
        let (status, packed) = table.pack_or_blank(&marker);
        assert!(status == Utf8DecodeStatus::UTF8_DONE);
        assert_eq!(packed, 0x2000_0021);
        let restored = table.unpack(packed);
        assert!(restored.is_empty());
        assert_eq!(restored.first_byte(), b'!');
        assert_eq!(restored.width(), 0);

        let mut short = Utf8Char::from_parts(b"abc", 1);
        short.set_bytes(b"z");
        let packed = table
            .pack(&short)
            .unwrap();
        assert_eq!(packed, 0x4163_627a);
        assert_eq!(
            table
                .unpack(packed)
                .stored_bytes()[..3],
            *b"zbc"
        );
        assert_eq!(
            table
                .unpack(0)
                .width(),
            255
        );
    }

    #[test]
    fn copy_clears_storage_past_the_length() {
        let table = CharacterTable::default();
        let mut from = Utf8Char::from_parts(b"abc", 1);
        from.set_bytes(b"z");
        let mut to = Utf8Char::EMPTY;
        to.copy_from(&from);
        assert_eq!(to.as_bytes(), b"z");
        // The packed form reads three stored bytes; the cleared tail must encode like a fresh "z".
        let (_, copied) = table.pack_or_blank(&to);
        let (_, fresh) = table.pack_or_blank(&Utf8Char::from_byte(b'z'));
        assert_eq!(copied, fresh);
    }

    #[test]
    fn placeholder_byte_survives_the_packed_form() {
        let table = CharacterTable::default();
        let padding = Utf8Char::placeholder(b'!');
        assert!(padding.is_empty());
        assert_eq!(padding.first_byte(), b'!');
        let (state, packed) = table.pack_or_blank(&padding);
        assert!(state == Utf8DecodeStatus::UTF8_DONE);
        let unpacked = table.unpack(packed);
        assert!(unpacked.is_empty());
        assert_eq!(unpacked.width(), 0);
        assert_eq!(unpacked.first_byte(), b'!');
    }

    /// Packed identities belong to their own table without an installed role.
    #[test]
    fn packing_does_not_require_a_role_root() {
        let first = CharacterTable::default();
        let second = CharacterTable::default();
        let grin = Utf8Char::from_parts("😀".as_bytes(), 2);
        let wave = Utf8Char::from_parts("👋".as_bytes(), 2);
        let grin_index = first
            .pack(&grin)
            .unwrap();
        let wave_index = second
            .pack(&wave)
            .unwrap();
        let (status, packed) = first.pack_or_blank(&grin);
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

    /// Static dispatch preserves decoding, cached width, registry and packing diagnostic order.
    #[test]
    fn static_diagnostics_preserve_character_and_registry_order() {
        use std::sync::Mutex;
        use std::{cell, collections, panic};

        use soma_text::width::width_table::WidthTable;

        use crate::utf8;

        static EVENTS: Mutex<Vec<&str>> = Mutex::new(Vec::new());
        struct Recorder;
        impl TextDiagnostics for Recorder {
            fn log_registry(_: &[u8], _: u32, added: bool) {
                EVENTS
                    .lock()
                    .unwrap()
                    .push(if added { "added" } else { "found" });
            }
            fn log_packed(_: &[u8], _: u8, _: PackedUtf8Char) {
                EVENTS
                    .lock()
                    .unwrap()
                    .push("packed");
            }
            fn log_unpacked(_: PackedUtf8Char, _: &[u8], _: u8) {
                EVENTS
                    .lock()
                    .unwrap()
                    .push("unpacked");
            }
            fn reject_width(_: u8) -> ! {
                EVENTS
                    .lock()
                    .unwrap()
                    .push("reject");
                panic!("reject")
            }
            fn log_character(_: &[u8], _: u32) {
                EVENTS
                    .lock()
                    .unwrap()
                    .push("character");
            }
            fn log_cached_width(_: u32, _: u8) {
                EVENTS
                    .lock()
                    .unwrap()
                    .push("cached");
            }
            fn character_overflow() -> ! {
                EVENTS
                    .lock()
                    .unwrap()
                    .push("overflow");
                panic!("overflow")
            }
            fn zero_size() -> ! {
                EVENTS
                    .lock()
                    .unwrap()
                    .push("zero");
                panic!("zero")
            }
        }

        let widths = WidthTable::default();
        widths.replace_overrides(collections::BTreeMap::from([(0x1f600, 2)]));
        let characters = super::CharacterTable::<Recorder>::default();
        let mut character = Utf8Char::EMPTY;
        assert_eq!(character.open(0xf0), Utf8DecodeStatus::UTF8_MORE);
        assert_eq!(
            utf8::character::append::<Recorder>(&mut character, &widths, 0x9f),
            Utf8DecodeStatus::UTF8_MORE
        );
        assert_eq!(
            utf8::character::append::<Recorder>(&mut character, &widths, 0x98),
            Utf8DecodeStatus::UTF8_MORE
        );
        assert!(
            EVENTS
                .lock()
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            utf8::character::append::<Recorder>(&mut character, &widths, 0x80),
            Utf8DecodeStatus::UTF8_DONE
        );
        let packed = characters
            .pack(&character)
            .unwrap();
        assert_eq!(characters.pack(&character), Some(packed));
        assert_eq!(
            characters
                .unpack(packed)
                .as_bytes(),
            character.as_bytes()
        );
        character.set_width(3);
        assert!(panic::catch_unwind(panic::AssertUnwindSafe(|| characters.pack(&character))).is_err());
        assert_eq!(
            *EVENTS
                .lock()
                .unwrap(),
            ["character", "cached", "added", "packed", "found", "packed", "unpacked", "reject"]
        );
        assert_eq!(
            size_of::<super::CharacterTable<Recorder>>(),
            size_of::<cell::RefCell<super::CharacterRegistry>>()
        );
    }
}
