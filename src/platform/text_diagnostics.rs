//! Caller-side terminal text diagnostics.
//! Pure character storage, decoding and text operations live in `text`.

use crate::kernel::packed_char::{CharacterTable, PackedUtf8Char};
use crate::kernel::utf8::{self, TextDiagnostics};
use crate::platform::log::LogBytes;
use crate::text::c_string_bytes;
use crate::text::utf8::{Utf8Char, Utf8DecodeStatus};
use crate::text::vis::VisFlags;
use crate::text::width::WidthTable;
use bstr::BString;

/// The production character-table specialization; diagnostic dispatch is monomorphized.
pub type LoggedCharacterTable = CharacterTable<PlatformTextDiagnostics>;

/// Preserves the platform's byte logs and process-fatal text at each kernel diagnostic boundary.
pub struct PlatformTextDiagnostics;

impl TextDiagnostics for PlatformTextDiagnostics {
    #[inline]
    fn log_registry(bytes: &[u8], index: u32, added: bool) {
        if added {
            crate::log_debug!("utf8_put_item: added {} = {}", LogBytes::new(c_string_bytes(bytes)), index);
        } else {
            crate::log_debug!("utf8_put_item: found {} = {}", LogBytes::new(c_string_bytes(bytes)), index);
        }
    }

    #[inline]
    fn log_packed(bytes: &[u8], width: u8, packed: PackedUtf8Char) {
        crate::log_debug!(
            "utf8_from_data: ({} {} {}) -> {:08x}",
            width,
            bytes.len(),
            LogBytes::new(c_string_bytes(bytes)),
            packed
        );
    }

    #[inline]
    fn log_unpacked(packed: PackedUtf8Char, bytes: &[u8], width: u8) {
        crate::log_debug!(
            "utf8_to_data: {:08x} -> ({} {} {})",
            packed,
            width,
            bytes.len(),
            LogBytes::new(c_string_bytes(bytes))
        );
    }

    #[inline]
    fn reject_width(width: u8) -> ! {
        crate::fatalx!("invalid UTF-8 width: {}", width);
    }

    #[inline]
    fn log_character(bytes: &[u8], codepoint: u32) {
        crate::log_debug!("UTF-8 {} is U+{:06X}", LogBytes::new(c_string_bytes(bytes)), codepoint);
    }

    #[inline]
    fn log_cached_width(codepoint: u32, width: u8) {
        crate::log_debug!("cached width for {:08X} is {}", codepoint, width);
    }

    #[inline]
    fn character_overflow() -> ! {
        crate::fatalx!("UTF-8 character overflow");
    }

    #[inline]
    fn zero_size() -> ! {
        crate::fatalx!("xreallocarray: zero size");
    }
}

/// Concrete diagnostic entry for tmux's shared name-cleaning policy.
pub fn clean_name(widths: &WidthTable, name: &[u8], untrusted: bool) -> Option<BString> {
    crate::kernel::name::clean_name::<PlatformTextDiagnostics>(widths, name, untrusted)
}

/// Caller-side diagnostics for the pure character decoder.
pub trait Utf8CharExt: Sized {
    /// Appends and measures completed text; overflow preserves the fatal contract.
    fn append(&mut self, widths: &WidthTable, byte: u8) -> Utf8DecodeStatus;
    /// Encodes and measures one code point; NUL or invalid points yield `None`.
    fn from_wide(widths: &WidthTable, codepoint: u32) -> Option<Self>;
    /// Logs multibyte points while searching for whitespace, stopping at undecodable input.
    fn has_whitespace(&self) -> bool;
}

impl Utf8CharExt for Utf8Char {
    #[inline]
    fn append(&mut self, widths: &WidthTable, byte: u8) -> Utf8DecodeStatus {
        utf8::append::<PlatformTextDiagnostics>(self, widths, byte)
    }

    #[inline]
    fn from_wide(widths: &WidthTable, codepoint: u32) -> Option<Self> {
        utf8::from_wide::<PlatformTextDiagnostics>(widths, codepoint)
    }

    #[inline]
    fn has_whitespace(&self) -> bool {
        utf8::has_whitespace::<PlatformTextDiagnostics>(self)
    }
}

/// The first code point of `character`, including glibc's extended UTF-8 range, with diagnostics.
pub fn character_to_wide(character: &Utf8Char) -> Option<u32> {
    utf8::character_to_wide::<PlatformTextDiagnostics>(character)
}

/// Caller-side diagnostics for pure width-dependent text operations.
pub trait WidthTableExt {
    /// Port of `utf8_isvalid()`, checking complete characters or printable ASCII before the first NUL.
    fn is_valid(&self, text: &[u8]) -> bool;
    /// Port of `utf8_sanitize()`, replacing multibyte columns and invalid bytes with underscores.
    /// Stops at NUL; a zero-width character before any output preserves the fatal allocation error.
    fn sanitize(&self, text: &[u8]) -> Vec<u8>;
    /// Port of `utf8_fromcstr()`, splitting the NUL prefix into measured characters plus an empty terminator.
    fn characters(&self, text: &[u8]) -> Vec<Utf8Char>;
    /// Port of `utf8_cstrwidth()`, summing measured columns before NUL with unsigned accumulation.
    fn width(&self, text: &[u8]) -> u32;
    /// Port of `utf8_padcstr()`, adding trailing spaces without truncating text already wide enough.
    fn pad(&self, text: &[u8], width: u32) -> Vec<u8>;
    /// Port of `utf8_rpadcstr()`, adding leading spaces without truncating text already wide enough.
    fn rpad(&self, text: &[u8], width: u32) -> Vec<u8>;
    /// Port of `utf8_cstrhas()`, comparing character bytes before NUL without requiring equal widths.
    fn contains(&self, text: &[u8], character: &Utf8Char) -> bool;
    /// Allocates escaped bytes as `utf8_stravisx()` does, preserving valid UTF-8 and processing embedded NUL.
    fn strvis(&self, text: &[u8], flags: VisFlags) -> Vec<u8>;
    /// Appends `utf8_strvis()` output without a terminator, preserving existing output and valid UTF-8 bytes.
    fn strvis_into(&self, out: &mut Vec<u8>, text: &[u8], flags: VisFlags);
}

impl WidthTableExt for WidthTable {
    /// Whether `text` consists only of complete UTF-8 characters and printable ASCII.
    fn is_valid(&self, text: &[u8]) -> bool {
        utf8::is_valid::<PlatformTextDiagnostics>(self, text)
    }

    /// A copy of `text` with each character replaced by one `_` per column and
    /// each byte other than printable ASCII by `_`.
    fn sanitize(&self, text: &[u8]) -> Vec<u8> {
        utf8::sanitize::<PlatformTextDiagnostics>(self, text)
    }

    /// Splits `text` into characters, a byte that starts none becoming a
    /// one-column character of its own, followed by an empty terminator.
    fn characters(&self, text: &[u8]) -> Vec<Utf8Char> {
        utf8::characters::<PlatformTextDiagnostics>(self, text)
    }

    /// Columns taken by `text` before its first NUL.
    fn width(&self, text: &[u8]) -> u32 {
        utf8::width::<PlatformTextDiagnostics>(self, text)
    }

    /// A copy of `text` with spaces after it up to `width` columns.
    fn pad(&self, text: &[u8], width: u32) -> Vec<u8> {
        utf8::pad::<PlatformTextDiagnostics>(self, text, width, false)
    }

    /// A copy of `text` with spaces before it up to `width` columns.
    fn rpad(&self, text: &[u8], width: u32) -> Vec<u8> {
        utf8::pad::<PlatformTextDiagnostics>(self, text, width, true)
    }

    /// Whether `text`, split as [`Self::characters`] would, contains `character`.
    fn contains(&self, text: &[u8], character: &Utf8Char) -> bool {
        utf8::contains::<PlatformTextDiagnostics>(self, text, character)
    }

    /// Escapes terminal text with `vis(3)`, passing complete UTF-8 characters through unchanged.
    fn strvis(&self, text: &[u8], flags: VisFlags) -> Vec<u8> {
        utf8::strvis::<PlatformTextDiagnostics>(self, text, flags)
    }

    /// Appends escaped terminal text, leaving complete UTF-8 characters unchanged.
    fn strvis_into(&self, out: &mut Vec<u8>, text: &[u8], flags: VisFlags) {
        utf8::strvis_into::<PlatformTextDiagnostics>(self, out, text, flags);
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Utf8Char, Utf8CharExt, Utf8DecodeStatus, VisFlags, WidthTable, WidthTableExt, character_to_wide,
    };
    use crate::app::core::test_support::test_core;
    use std::collections::BTreeMap;

    mod character_decoding {
        use super::{
            Utf8Char, Utf8CharExt, Utf8DecodeStatus, WidthTable, WidthTableExt, character_to_wide, test_core,
        };
        use std::collections::BTreeMap;

        /// Feeds `bytes` through [`Utf8Char::open`]/[`Utf8Char::append`] the way the input parsers do,
        /// stopping at the first state that is not `UTF8_MORE`.
        fn decode(utf8: &WidthTable, bytes: &[u8]) -> (Utf8DecodeStatus, Utf8Char) {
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
            use super::{Utf8DecodeStatus, decode, test_core};

            /// Given valid, incomplete and invalid UTF-8, when decoded, then terminal decode states remain distinct.
            #[test]
            fn complete_incomplete_and_invalid_sequences_keep_their_status() {
                let fixture = test_core();
                for (bytes, expected) in [
                    (b"\xc2".as_slice(), Utf8DecodeStatus::UTF8_MORE),
                    (b"\xe4\xb8", Utf8DecodeStatus::UTF8_MORE),
                    (b"\xc2\xa2", Utf8DecodeStatus::UTF8_DONE),
                    (b"\xe4\xb8\x96", Utf8DecodeStatus::UTF8_DONE),
                    (b"\xff", Utf8DecodeStatus::UTF8_ERROR),
                    (b"\xc2X", Utf8DecodeStatus::UTF8_ERROR),
                    (b"\xe0\x80\x80", Utf8DecodeStatus::UTF8_ERROR),
                ] {
                    assert!(
                        decode(
                            fixture
                                .mux_borrow()
                                .widths(),
                            bytes
                        )
                        .0 == expected,
                        "{bytes:?}"
                    );
                }
            }
        }

        #[test]
        fn decodes_multibyte_characters_with_their_width() {
            let _ctype = test_core();
            let mux = _ctype.mux_borrow();
            let (state, accent) = decode(mux.widths(), "é".as_bytes());
            assert!(state == Utf8DecodeStatus::UTF8_DONE);
            assert_eq!(accent.as_bytes(), "é".as_bytes());
            assert_eq!(accent.width(), 1);
            assert_eq!(accent.decoded_len(), 2);

            let (state, wide) = decode(mux.widths(), "世".as_bytes());
            assert!(state == Utf8DecodeStatus::UTF8_DONE);
            assert_eq!(wide.as_bytes(), "世".as_bytes());
            assert_eq!(wide.width(), 2);

            let (state, emoji) = decode(mux.widths(), "😀".as_bytes());
            assert!(state == Utf8DecodeStatus::UTF8_DONE);
            assert_eq!(emoji.len(), 4);
            assert_eq!(emoji.width(), 2);
        }

        #[test]
        fn reports_how_far_a_broken_sequence_got() {
            let _ctype = test_core();
            let mux = _ctype.mux_borrow();
            // A non-continuation byte is only reported once the expected length is in.
            let (state, broken) = decode(mux.widths(), b"\xe4A");
            assert!(state == Utf8DecodeStatus::UTF8_MORE);
            assert_eq!(broken.decoded_len(), 2);
            let (state, broken) = decode(mux.widths(), b"\xe4AB");
            assert!(state == Utf8DecodeStatus::UTF8_ERROR);
            assert_eq!(broken.len(), 3);
            assert_eq!(broken.decoded_len(), 3);
            // Cut short: still waiting, with the expected length already known.
            let (state, short) = decode(mux.widths(), b"\xe4\xb8");
            assert!(state == Utf8DecodeStatus::UTF8_MORE);
            assert_eq!(short.len(), 3);
            assert_eq!(short.decoded_len(), 2);
            // Well formed bytes that encode no character (a UTF-16 surrogate).
            let (state, surrogate) = decode(mux.widths(), b"\xed\xa0\x80");
            assert!(state == Utf8DecodeStatus::UTF8_ERROR);
            assert_eq!(surrogate.decoded_len(), 3);
        }

        /// Given a role width override, decoding and text helpers use it without changing other widths.
        #[test]
        fn decoding_uses_the_role_width_overrides() {
            // Given
            let ctype = test_core();
            let mux = ctype.mux_borrow();
            mux.widths()
                .replace_overrides(BTreeMap::from([(0x1f600, 1)]));
            // When
            let (status, grin) = decode(mux.widths(), "😀".as_bytes());
            let (other_status, other) = decode(mux.widths(), "世".as_bytes());
            // Then
            assert!(status == Utf8DecodeStatus::UTF8_DONE, "override character did not finish decoding");
            assert_eq!(grin.width(), 1);
            assert_eq!(
                Utf8Char::from_wide(mux.widths(), 0x1f600)
                    .unwrap()
                    .width(),
                1
            );
            assert_eq!(
                mux.widths()
                    .width("😀".as_bytes()),
                1
            );
            assert_eq!(
                mux.widths()
                    .sanitize("😀".as_bytes()),
                b"_"
            );
            assert!(other_status == Utf8DecodeStatus::UTF8_DONE, "other character did not finish decoding");
            assert_eq!(other.width(), 2);
        }

        mod locale_conversion {
            use super::{Utf8Char, Utf8CharExt, character_to_wide, test_core};

            /// Given complete, malformed and truncated sequences, decoding keeps libc's first-character semantics.
            #[test]
            fn decoding_recovers_after_invalid_and_truncated_input() {
                // Given
                let _ctype = test_core();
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
                let ctype = test_core();
                let mux = ctype.mux_borrow();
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
                    let character = Utf8Char::from_wide(mux.widths(), codepoint).expect("locale encodes it");
                    // Then
                    assert_eq!(character.as_bytes(), bytes, "U+{codepoint:X}");
                    assert_eq!(character.width(), width, "U+{codepoint:X}");
                }
                for codepoint in [0, 0xd800, 0xdfff, u32::MAX] {
                    // When / Then
                    assert!(Utf8Char::from_wide(mux.widths(), codepoint).is_none(), "U+{codepoint:X}");
                    assert_eq!(
                        Utf8Char::from_wide(mux.widths(), 0x41)
                            .unwrap()
                            .as_bytes(),
                        b"A",
                        "after U+{codepoint:X}"
                    );
                }
            }
        }
    }

    /// Diagnostic wrappers keep the exact records and fatal exit status in a fresh process.
    #[test]
    fn diagnostic_bytes_and_fatal_exits_are_preserved() {
        use crate::platform::log::{log_add_level, log_close, log_open};
        use std::fs;
        use std::process::Command;
        use std::time::{SystemTime, UNIX_EPOCH};

        const CHILD_ENV: &str = "SOMA_UTF8_DIAGNOSTIC_CHILD";
        const CHILD_TEST: &str =
            "platform::text_diagnostics::tests::diagnostic_bytes_and_fatal_exits_are_preserved";
        if let Ok(scenario) = std::env::var(CHILD_ENV) {
            log_add_level();
            log_open(b"utf8");
            let utf8 = WidthTable::default();
            match scenario.as_str() {
                "logs" => {
                    utf8.replace_overrides(BTreeMap::from([(0xe9, 2)]));
                    assert_eq!(utf8.width("éX".as_bytes()), 3);
                    assert_eq!(utf8.width(b"\xe4A\xff"), 1);
                    log_close();
                }
                "zero" => {
                    utf8.sanitize("\u{301}".as_bytes());
                }
                "overflow" => {
                    let mut character = Utf8Char::EMPTY;
                    character.append(&utf8, 0);
                }
                _ => panic!("unknown diagnostic scenario"),
            }
            return;
        }

        let cases: [(&str, i32, &[&[u8]]); 3] = [
            ("logs", 0, &[b"UTF-8 \\303\\251 is U+0000E9", b"cached width for 000000E9 is 2"]),
            ("zero", 1, &[b"UTF-8 \\314\\201 is U+000301", b"fatal: xreallocarray: zero size"]),
            ("overflow", 1, &[b"fatal: UTF-8 character overflow"]),
        ];
        for (scenario, code, expected) in cases {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let run_root = crate::test_support::repo_root()
                .join("_ref/tmp")
                .join(format!("utf8-diagnostics-{}-{nonce}", std::process::id()));
            fs::create_dir(&run_root).unwrap();
            let output = Command::new("/usr/bin/timeout")
                .args(["--signal=TERM", "--kill-after=1s", "5s"])
                .arg(std::env::current_exe().unwrap())
                .args(["--exact", CHILD_TEST, "--nocapture", "--test-threads=1"])
                .env(CHILD_ENV, scenario)
                .current_dir(&run_root)
                .output()
                .unwrap();
            assert_eq!(
                output
                    .status
                    .code(),
                Some(code),
                "{scenario}: {output:?}; {run_root:?}"
            );
            assert!(String::from_utf8_lossy(&output.stdout).contains("running 1 test"), "{output:?}");
            let files: Vec<_> = fs::read_dir(&run_root)
                .unwrap()
                .map(|entry| {
                    entry
                        .unwrap()
                        .path()
                })
                .collect();
            assert_eq!(files.len(), 1, "{run_root:?}");
            let log = fs::read(&files[0]).unwrap();
            let messages: Vec<_> = log
                .split(|&byte| byte == b'\n')
                .filter(|line| !line.is_empty())
                .map(|line| {
                    let space = line
                        .iter()
                        .position(|&byte| byte == b' ')
                        .unwrap();
                    &line[space + 1..]
                })
                .collect();
            assert_eq!(messages, expected, "{scenario}: {run_root:?}");
            fs::remove_dir_all(run_root).unwrap();
        }
    }

    #[test]
    fn character_arrays_end_with_an_empty_entry() {
        let _ctype = test_core();
        let text = "a世b".as_bytes();
        let characters = _ctype
            .mux_borrow()
            .widths()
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

    // The registry, width overrides, text helpers and combining rules were rewritten
    // over slices after a differential run against the C2Rust translation (identical
    // output over 17,000 byte strings, every Hangul Jamo lead byte, the emoji planes,
    // U+0000-U+07FF through wctomb, hand-built packed forms and 46 `codepoint-widths`
    // entries). These cases pin each rule.

    #[test]
    fn strvis_passes_characters_and_escapes_bytes_and_variables() {
        let _ctype = test_core();
        let log = VisFlags::OCTAL | VisFlags::CSTYLE | VisFlags::TAB | VisFlags::NL;
        let utf8 = _ctype
            .mux_borrow()
            .widths();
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
        let fixture = test_core();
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
                "ca\u{66}\u{e9} \u{4e16} \u{1f600} e\u{301}".as_bytes(),
                b"\xff\xc2\xe4\xb8",
                b"\xed\xa0\x80\xc0\x80",
            ] {
                let prefix = b"existing\0$";
                let mut out = prefix.to_vec();
                let expected = fixture
                    .mux_borrow()
                    .widths()
                    .strvis(text, flags);
                fixture
                    .mux_borrow()
                    .widths()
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
        let ctype = test_core();
        ctype
            .mux_borrow()
            .widths()
            .replace_overrides(BTreeMap::from([(0x1f600, 0), (0xe9, 2)]));

        // When
        let escaped = ctype
            .mux_borrow()
            .widths()
            .strvis(b"\xc3\xa9\xf0\x9f\x98\x80\xff", VisFlags::OCTAL | VisFlags::CSTYLE);

        // Then
        assert_eq!(escaped, b"\xc3\xa9\xf0\x9f\x98\x80\\377");
    }

    /// Given a role width override, every text helper keeps that role's columns and character bytes.
    #[test]
    fn text_helpers_follow_the_role_width_overrides() {
        // Given
        let ctype = test_core();
        let mux = ctype.mux_borrow();
        mux.widths()
            .replace_overrides(BTreeMap::from([(0xe9, 2)]));
        let text = "é".as_bytes();

        // When
        let characters = mux
            .widths()
            .characters(text);

        // Then
        assert_eq!(
            mux.widths()
                .width(text),
            2
        );
        assert_eq!(
            mux.widths()
                .pad(text, 3),
            "é ".as_bytes()
        );
        assert_eq!(
            mux.widths()
                .rpad(text, 3),
            " é".as_bytes()
        );
        assert_eq!(
            mux.widths()
                .sanitize(text),
            b"__"
        );
        assert_eq!(characters[0].width(), 2);
        assert!(
            mux.widths()
                .is_valid(text),
            "override character was rejected"
        );
        assert!(
            mux.widths()
                .contains(text, &characters[0]),
            "override character was not found"
        );
    }

    #[test]
    fn text_helpers_read_characters_and_printable_bytes() {
        let _ctype = test_core();
        let mux = _ctype.mux_borrow();
        let wide = "a\u{4e16}b".as_bytes();
        assert!(
            mux.widths()
                .is_valid(wide)
        );
        assert_eq!(
            mux.widths()
                .sanitize(wide),
            b"a__b"
        );
        assert_eq!(
            mux.widths()
                .width(wide),
            4
        );
        assert_eq!(
            mux.widths()
                .pad(wide, 6),
            "a\u{4e16}b  ".as_bytes()
        );
        assert_eq!(
            mux.widths()
                .rpad(wide, 6),
            "  a\u{4e16}b".as_bytes()
        );
        assert_eq!(
            mux.widths()
                .pad(wide, 3),
            "a\u{4e16}b".as_bytes()
        );
        let han = Utf8Char::from_parts("\u{4e16}".as_bytes(), 2);
        assert!(
            mux.widths()
                .contains(wide, &han)
        );

        // A broken sequence falls back to its first byte, then reading resumes.
        let broken = b"\xe4A";
        assert!(
            !mux.widths()
                .is_valid(broken)
        );
        assert_eq!(
            mux.widths()
                .sanitize(broken),
            b"_A"
        );
        assert_eq!(
            mux.widths()
                .width(broken),
            1
        );
        let lead = Utf8Char::from_byte(0xe4);
        assert!(
            mux.widths()
                .contains(broken, &lead)
        );

        let control = b"\x7f\t";
        assert!(
            !mux.widths()
                .is_valid(control)
        );
        assert_eq!(
            mux.widths()
                .sanitize(control),
            b"__"
        );
        assert_eq!(
            mux.widths()
                .width(control),
            0
        );
    }

    #[test]
    fn c_string_text_helpers_stop_at_the_first_nul() {
        let _ctype = test_core();
        let mux = _ctype.mux_borrow();
        let text = b"a\0\xe4\xb8\x96";

        assert!(
            mux.widths()
                .is_valid(text)
        );
        assert_eq!(
            mux.widths()
                .sanitize(text),
            b"a"
        );
        assert_eq!(
            mux.widths()
                .width(text),
            1
        );
        assert_eq!(
            mux.widths()
                .pad(text, 3),
            b"a  "
        );
        assert!(
            !mux.widths()
                .contains(text, &Utf8Char::from_parts("世".as_bytes(), 2))
        );

        let characters = mux
            .widths()
            .characters(text);
        assert_eq!(characters.len(), 2);
    }

    mod text_buffer_growth {
        use super::{VisFlags, WidthTableExt, test_core};

        /// Given many invalid bytes, when escaped or sanitized, then every byte retains its conversion.
        #[test]
        fn sized_text_buffers_preserve_every_invalid_byte() {
            // Given
            let fixture = test_core();
            let text = vec![0xff; 4096];
            let utf8 = fixture
                .mux_borrow()
                .widths();
            // When / Then
            assert_eq!(utf8.sanitize(&text), vec![b'_'; text.len()]);
            assert_eq!(utf8.strvis(&text, VisFlags::OCTAL), b"\\377".repeat(text.len()));
        }
    }

    /// Production diagnostics keep registry decisions before packed records and reject widths first.
    #[test]
    fn packed_diagnostic_bytes_and_rejection_order_are_preserved() {
        use super::LoggedCharacterTable;
        use crate::app::test_support::{child_log, new_run_root, run_child};
        use crate::platform::log::{log_add_level, log_open};

        const CHILD_ENV: &str = "SOMA_PACKED_DIAGNOSTIC_CHILD";
        const CHILD_TEST: &str =
            "platform::text_diagnostics::tests::packed_diagnostic_bytes_and_rejection_order_are_preserved";
        if std::env::var_os(CHILD_ENV).is_some() {
            log_add_level();
            log_open(b"packed");
            let table = LoggedCharacterTable::default();
            let character = Utf8Char::from_parts("😀".as_bytes(), 2);
            let packed = table
                .pack(&character)
                .unwrap();
            assert_eq!(table.pack(&character), Some(packed));
            assert_eq!(
                table
                    .unpack(packed)
                    .as_bytes(),
                character.as_bytes()
            );
            let invalid = Utf8Char::from_parts("👋".as_bytes(), 3);
            let _ = table.pack(&invalid);
            unreachable!("invalid packed width must exit");
        }

        let root = new_run_root("packed-diagnostics");
        let output = run_child(&root, CHILD_ENV, CHILD_TEST);
        assert_eq!(
            output
                .status
                .code(),
            Some(1),
            "{output:?}"
        );
        assert!(String::from_utf8_lossy(&output.stdout).contains("running 1 test"), "{output:?}");
        let log = child_log(&root, "tmux-packed-");
        let messages: Vec<_> = log
            .lines()
            .map(|line| {
                line.split_once(' ')
                    .unwrap()
                    .1
            })
            .collect();
        assert_eq!(
            messages,
            [
                "utf8_put_item: added \\360\\237\\230\\200 = 0",
                "utf8_from_data: (2 4 \\360\\237\\230\\200) -> 64000000",
                "utf8_put_item: found \\360\\237\\230\\200 = 0",
                "utf8_from_data: (2 4 \\360\\237\\230\\200) -> 64000000",
                "utf8_to_data: 64000000 -> (2 4 \\360\\237\\230\\200)",
                "fatal: invalid UTF-8 width: 3",
            ]
        );
        std::fs::remove_dir_all(root).unwrap();
    }
}
