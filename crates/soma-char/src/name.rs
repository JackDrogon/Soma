use std::str;

use bstr::BString;
use soma_text::c_string::c_string_bytes;
use soma_text::vis::VisFlags;
use soma_text::width::width_table::WidthTable;

use crate::utf8::diagnostics::TextDiagnostics;
use crate::utf8::width::strvis;

/// Cleans a valid name and blocks format commands in untrusted input.
pub fn clean_name<D: TextDiagnostics>(widths: &WidthTable, name: &[u8], untrusted: bool) -> Option<BString> {
    let name = c_string_bytes(name);
    if !check_name(name) {
        return None;
    }
    let mut copy = name.to_vec();
    if untrusted {
        for index in 0..copy.len() {
            if copy[index] == b'#' && copy.get(index + 1) == Some(&b'(') {
                copy[index] = b'_';
            }
        }
    }
    Some(BString::from(strvis::<D>(
        widths,
        &copy,
        VisFlags::OCTAL | VisFlags::CSTYLE | VisFlags::TAB | VisFlags::NL,
    )))
}

/// Whether a name contains only complete UTF-8 and printable ASCII bytes.
pub fn check_name(name: &[u8]) -> bool {
    let name = c_string_bytes(name);
    let printable = name
        .iter()
        .all(|&byte| !byte.is_ascii() || matches!(byte, 0x20..=0x7e));
    str::from_utf8(name).is_ok() && printable
}

#[cfg(test)]
mod tests {
    use bstr::BString;
    use soma_text::width::width_table::WidthTable;

    use super::{TextDiagnostics, check_name};
    use crate::packed_char::PackedUtf8Char;

    struct RejectDiagnostics;
    impl TextDiagnostics for RejectDiagnostics {
        fn log_registry(_: &[u8], _: u32, _: bool) {
            panic!("name cleaning must not intern characters")
        }
        fn log_packed(_: &[u8], _: u8, _: PackedUtf8Char) {
            panic!("name cleaning must not pack characters")
        }
        fn log_unpacked(_: PackedUtf8Char, _: &[u8], _: u8) {
            panic!("name cleaning must not unpack characters")
        }
        fn reject_width(_: u8) -> ! {
            panic!("name cleaning must not pack characters")
        }
        fn log_character(_: &[u8], _: u32) {}
        fn log_cached_width(_: u32, _: u8) {}
        fn character_overflow() -> ! {
            panic!("name cleaning must not append characters")
        }
        fn zero_size() -> ! {
            panic!("name cleaning must not sanitize text")
        }
    }

    fn clean_name(widths: &WidthTable, name: &[u8], untrusted: bool) -> Option<BString> {
        super::clean_name::<RejectDiagnostics>(widths, name, untrusted)
    }

    #[test]
    fn name_helpers_keep_byte_semantics() {
        let utf8 = WidthTable::default();
        assert!(check_name(b""));
        assert!(check_name(b"caf\xc3\xa9"));
        assert!(check_name(b"ok\0\xff"));
        assert!(!check_name(b"bad\xff"));
        assert!(!check_name(b"line\n"));

        assert_eq!(&clean_name(&utf8, b"", false).unwrap()[..], b"");
        assert_eq!(&clean_name(&utf8, b"plain", false).unwrap()[..], b"plain");
        assert_eq!(&clean_name(&utf8, b"#(cmd)", true).unwrap()[..], b"_(cmd)");
        assert_eq!(&clean_name(&utf8, b"ok\0ignored", false).unwrap()[..], b"ok");
        assert_eq!(clean_name(&utf8, b"bad\xff", false), None);
    }

    /// Given UTF-8 names, cleaning preserves four-byte characters while blocking untrusted commands.
    #[test]
    fn clean_name_keeps_four_byte_characters() {
        // Given
        let utf8 = WidthTable::default();

        // When / Then
        assert_eq!(clean_name(&utf8, "w😀".as_bytes(), false), Some(BString::from("w😀")));
        assert_eq!(clean_name(&utf8, "#(😀)".as_bytes(), true), Some(BString::from("_(😀)")));
    }
}
