use bstr::BString;

/// Escapes tmux's shell-special bytes with backslashes while preserving all other bytes.
/// Port of `format_quote_shell()`; returns owned bytes without surrounding quotes.
pub(super) fn quote_shell(value: &[u8]) -> BString {
    const SPECIAL: &[u8] = b"|&;<>(){}$`\\\"'*?[# =%\n\t";

    let mut quoted = Vec::with_capacity(value.len() * 2);
    for &byte in value {
        if SPECIAL.contains(&byte) {
            quoted.push(b'\\');
        }
        quoted.push(byte);
    }
    quoted.into()
}

/// Wraps raw bytes in shell single quotes, breaking and reopening quotes around each apostrophe.
/// Port of `format_quote_shell_single()`; even an empty value receives enclosing quotes.
pub(super) fn quote_shell_single(value: &[u8]) -> BString {
    let mut quoted = Vec::with_capacity(value.len() * 4 + 2);
    quoted.push(b'\'');
    for &byte in value {
        if byte == b'\'' {
            quoted.extend_from_slice(br"'\''");
        } else {
            quoted.push(byte);
        }
    }
    quoted.push(b'\'');
    quoted.into()
}

/// Doubles hash bytes so a value remains literal when consumed as tmux styled text.
/// Port of `format_quote_style()`; does not parse or normalize the input.
pub(super) fn quote_style(value: &[u8]) -> BString {
    let mut quoted = Vec::with_capacity(value.len() * 2);
    for &byte in value {
        if byte == b'#' {
            quoted.push(b'#');
        }
        quoted.push(byte);
    }
    quoted.into()
}

#[cfg(test)]
mod tests {
    use super::{quote_shell, quote_shell_single, quote_style};

    #[test]
    fn byte_quoting_preserves_non_utf8() {
        assert_eq!(quote_shell(b"a b\xff").as_slice(), b"a\\ b\xff");
        assert_eq!(quote_shell_single(b"it's\xff").as_slice(), b"'it'\\''s\xff'");
        assert_eq!(quote_style(b"a#\xff").as_slice(), b"a##\xff");
    }
}
