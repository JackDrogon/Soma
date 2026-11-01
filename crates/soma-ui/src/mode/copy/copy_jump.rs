use bstr::BStr;
use soma_platform::text_diagnostics::Utf8CharExt;
use soma_text::utf8::utf8_char::Utf8Char;
use soma_text::width::width_table::WidthTable;

/// A character jump along a logical line, either onto the match or to its near-side neighbour.
/// The value carries no target; the mode owns the saved character separately for repetition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyJump {
    /// Scans forward and places the cursor on the matching character.
    Forward,
    /// Scans backward and places the cursor on the matching character.
    Backward,
    /// Scans forward and stops immediately before the matching character.
    ToForward,
    /// Scans backward and stops immediately after the matching character.
    ToBackward,
}

impl CopyJump {
    /// Reverse the scan direction while preserving whether the jump stops on or beside the match.
    pub(super) fn reversed(self) -> Self {
        match self {
            Self::Forward => Self::Backward,
            Self::Backward => Self::Forward,
            Self::ToForward => Self::ToBackward,
            Self::ToBackward => Self::ToForward,
        }
    }

    /// Decode the first character before the first NUL using the active width table.
    /// Empty C-string input returns `None`; malformed or incomplete UTF-8 falls back to the first raw byte.
    /// This is the target-decoding part of `window_copy_cmd_jump_forward()` and its three variants.
    pub fn character(widths: &WidthTable, text: &BStr) -> Option<Utf8Char> {
        use soma_text::utf8::utf8_char::Utf8DecodeStatus;

        let text = text
            .split(|&byte| byte == 0)
            .next()
            .expect("a byte slice has a first segment");
        let (&first, remaining) = text.split_first()?;
        let mut character = Utf8Char::EMPTY;
        if character.open(first) == Utf8DecodeStatus::UTF8_MORE {
            for &byte in remaining {
                let status = character.append(widths, byte);
                if status == Utf8DecodeStatus::UTF8_DONE {
                    return Some(character);
                }
                if status != Utf8DecodeStatus::UTF8_MORE {
                    break;
                }
            }
        }
        Some(Utf8Char::from_byte(first))
    }
}

#[cfg(test)]
mod tests {
    use bstr::ByteSlice;
    use soma_platform::text_diagnostics::WidthTableExt;

    use super::CopyJump;
    use crate::test_fixtures::UiFixture;

    #[test]
    fn jump_target_keeps_a_four_byte_character() {
        let fixture = UiFixture::new();
        let character = CopyJump::character(
            fixture
                .borrow()
                .mux()
                .widths(),
            "😀x"
                .as_bytes()
                .as_bstr(),
        )
        .expect("nonempty jump target");
        assert_eq!(character.as_bytes(), "😀".as_bytes());
        assert_eq!(character.width(), 2);
    }

    #[test]
    fn jump_target_decodes_only_the_first_c_string_character() {
        let fixture = UiFixture::new();
        let mux = fixture
            .borrow()
            .mux();
        for text in [
            b"xyz".as_slice(),
            "éx".as_bytes(),
            "世x".as_bytes(),
            b"\xc2",
            b"\xe4A",
            b"\xffx",
            b"x\0y",
            b"\xe4\0\xb8\xad",
        ] {
            let expected = mux
                .widths()
                .characters(text)[0];
            let actual = CopyJump::character(mux.widths(), text.as_bstr()).expect("nonempty jump target");
            assert_eq!(actual.as_bytes(), expected.as_bytes());
            assert_eq!(actual.width(), expected.width());
            assert_eq!(actual.decoded_len(), expected.decoded_len());
        }
        assert!(CopyJump::character(mux.widths(), b"".as_bstr()).is_none());
        assert!(CopyJump::character(mux.widths(), b"\0x".as_bstr()).is_none());
    }
}
