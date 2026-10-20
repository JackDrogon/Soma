//! Command-parser quoting and template replacement for raw bytes, distinct from shell quoting.

use crate::platform::log::LogBytes;
use crate::platform::text_diagnostics::WidthTableExt;
use crate::text::vis::VisFlags;
use crate::text::width::WidthTable;
use bstr::BString;

/// How a `%` replacement is quoted, chosen by the `%` that follows it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum TemplateQuote {
    /// `%1`…`%9`: the text as it is.
    Plain,
    /// `%%`: for inside single quotes, each `'` becomes `'\''`.
    Single,
    /// `%1%` or `%%%`: for inside double quotes, `"\$;~` are backslashed.
    Double,
}

/// Bytes a double-quoted replacement backslashes.
const DOUBLE_QUOTE_ESCAPED: &[u8] = b"\"\\$;~";

/// `template` with `%<index>` replaced by `replacement` wherever it appears,
/// and the first `%%` too; see [`TemplateQuote`] for the quoting forms. A `%`
/// that starts neither is kept.
pub fn template_replace(template: &[u8], replacement: &[u8], index: i32) -> Vec<u8> {
    if !template.contains(&b'%') {
        return template.to_vec();
    }

    let mut replaced = Vec::with_capacity(template.len());
    let mut double_percent_used = false;
    let mut rest = template;
    while let Some((&byte, after)) = rest.split_first() {
        rest = after;
        if byte != b'%' {
            replaced.push(byte);
            continue;
        }

        // Step 1: which form this `%` starts, if any.
        let names_index = rest
            .first()
            .is_some_and(|&digit| (b'1'..=b'9').contains(&digit) && i32::from(digit - b'0') == index);
        let quote = if names_index {
            rest = &rest[1..];
            TemplateQuote::Plain
        } else if rest.first() == Some(&b'%') && !double_percent_used {
            double_percent_used = true;
            rest = &rest[1..];
            TemplateQuote::Single
        } else {
            replaced.push(byte);
            continue;
        };
        let quote = match rest.strip_prefix(b"%") {
            Some(after) => {
                rest = after;
                TemplateQuote::Double
            }
            None => quote,
        };

        // Step 2: the replacement, quoted for where it lands.
        for &character in replacement {
            match quote {
                TemplateQuote::Single if character == b'\'' => {
                    replaced.extend_from_slice(b"'\\''");
                    continue;
                }
                TemplateQuote::Double if DOUBLE_QUOTE_ESCAPED.contains(&character) => {
                    replaced.push(b'\\');
                }
                _ => {}
            }
            replaced.push(character);
        }
    }
    crate::log_debug!("cmd_template_replace: {} -> {}", LogBytes::new(template), LogBytes::new(&replaced));
    replaced
}

/// Joins argv bytes into the command line the parser reads back.
pub fn cmd_stringify_words<'a>(utf8: &WidthTable, words: impl IntoIterator<Item = &'a [u8]>) -> BString {
    let mut line = Vec::new();
    for (index, word) in words
        .into_iter()
        .enumerate()
    {
        let escaped = args_escape(utf8, word);
        crate::log_debug!("cmd_stringify_argv: {} {} = {}", index, LogBytes::new(word), LogBytes::new(&escaped));
        if index > 0 {
            line.push(b' ');
        }
        line.extend_from_slice(&escaped);
    }
    BString::from(line)
}

const ESCAPE_DOUBLE: u8 = 1;
const ESCAPE_SINGLE: u8 = 2;
const ESCAPE_VIS: u8 = 4;

/// Quoting and vis requirements share one byte walk, but remain independent decisions.
const ESCAPE_CLASSES: [u8; 256] = {
    let mut classes = [0; 256];
    let mut index = 0;
    while index < classes.len() {
        let byte = index as u8;
        if matches!(byte, b' ' | b'#' | b'\'' | b';' | b'$' | b'{' | b'}' | b'%') {
            classes[index] |= ESCAPE_DOUBLE;
        }
        if matches!(byte, b' ' | b'"') {
            classes[index] |= ESCAPE_SINGLE;
        }
        if !matches!(byte, 0x20..=0x7e) || matches!(byte, b'\\' | b'"' | b'$') {
            classes[index] |= ESCAPE_VIS;
        }
        index += 1;
    }
    classes
};

/// `word` quoted and escaped so the command parser reads it back unchanged.
pub fn args_escape(utf8: &WidthTable, word: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    args_escape_into(utf8, word, &mut out);
    out
}

/// Appends a quoted and escaped word without replacing existing output bytes.
/// Port of `args_escape()`; only complete UTF-8 characters bypass byte escaping through the width table.
pub fn args_escape_into(utf8: &WidthTable, word: &[u8], out: &mut Vec<u8>) {
    // Step 1: an empty word would vanish without quotes.
    if word.is_empty() {
        out.extend_from_slice(b"''");
        return;
    }

    // Step 2: the quotes the word needs; a lone quotable byte or `~` is
    // backslashed instead.
    let mut classes = 0;
    for &byte in word {
        classes |= ESCAPE_CLASSES[usize::from(byte)];
    }
    let quote = if classes & ESCAPE_DOUBLE != 0 {
        Some(b'"')
    } else if classes & ESCAPE_SINGLE != 0 {
        Some(b'\'')
    } else {
        None
    };
    if let &[only] = word
        && only != b' '
        && (quote.is_some() || only == b'~')
    {
        out.extend_from_slice(&[b'\\', only]);
        return;
    }

    // Step 3: a leading `~` needs protection except inside single quotes.
    if let Some(quote) = quote {
        out.push(quote);
    }
    if quote != Some(b'\'') && word.first() == Some(&b'~') {
        out.push(b'\\');
    }

    // Step 4: vis is the identity for printable ASCII without its escape-sensitive bytes.
    if classes & ESCAPE_VIS == 0 {
        out.extend_from_slice(word);
    } else {
        let mut flags = VisFlags::OCTAL | VisFlags::CSTYLE | VisFlags::TAB | VisFlags::NL;
        if quote == Some(b'"') {
            flags |= VisFlags::DQ;
        }
        utf8.strvis_into(out, word, flags);
    }
    if let Some(quote) = quote {
        out.push(quote);
    }
}

#[cfg(test)]
mod tests {
    use super::{args_escape, cmd_stringify_words, template_replace};
    use crate::app::core::test_support::test_core;

    #[test]
    fn template_forms() {
        type TemplateCase<'a> = (&'a [u8], &'a [u8], i32, &'a [u8]);
        let cases: &[TemplateCase<'_>] = &[
            (b"plain", b"it's", 1, b"plain"),
            (b"%1", b"it's", 1, b"it's"),
            (b"%2", b"it's", 1, b"%2"),
            (b"'%%'", b"it's", 1, b"'it'\\''s'"),
            (b"\"%1%\"", b"a\"b $c;~", 1, b"\"a\\\"b \\$c\\;\\~\""),
            (b"%%%", b"a\"b", 1, b"a\\\"b"),
            // Only the first `%%` is replaced; later ones stay.
            (b"%% %%", b"X", 1, b"X %%"),
            (b"%1 %1", b"X", 1, b"X X"),
            (b"x%", b"X", 1, b"x%"),
            (b"\xe9%1\xff", b"\x80", 1, b"\xe9\x80\xff"),
        ];
        for &(template, replacement, index, expected) in cases {
            assert_eq!(
                template_replace(template, replacement, index),
                expected,
                "{} with {}",
                template.escape_ascii(),
                replacement.escape_ascii()
            );
        }
    }

    /// Given UTF-8 and invalid bytes, when escaped, then complete characters stay byte-identical.
    #[test]
    fn escaping_keeps_four_byte_characters() {
        // Given
        let _ctype = test_core();

        // When / Then
        assert_eq!(
            args_escape(
                _ctype
                    .mux_borrow()
                    .widths(),
                "😀".as_bytes()
            ),
            "😀".as_bytes()
        );
        assert_eq!(
            args_escape(
                _ctype
                    .mux_borrow()
                    .widths(),
                b"a\xf0\x9f\x98\x80\xff"
            ),
            b"a\xf0\x9f\x98\x80\\377"
        );
    }

    /// Escaping forms kept from the differential run against the C-shaped
    /// `args_escape`.
    #[test]
    fn escaping_edge_cases() {
        let _guard = test_core();
        let cases: &[(&[u8], &[u8])] = &[
            (b"~x", b"\\~x"),
            (b"~/dir", b"\\~/dir"),
            (b"~ home", b"\"\\~ home\""),
            (b" ", b"\" \""),
            (b"'", b"\\'"),
            (b"$HOME", b"\"\\$HOME\""),
            (b"it's", b"\"it's\""),
            (b"tab\there", b"tab\\there"),
            (b"\xe9\xff", b"\\351\\377"),
            (b"\x63\x61\x66\xc3\xa9", b"\x63\x61\x66\xc3\xa9"),
        ];
        for &(word, escaped) in cases {
            assert_eq!(
                args_escape(
                    _guard
                        .mux_borrow()
                        .widths(),
                    word
                ),
                escaped,
                "{}",
                word.escape_ascii()
            );
        }
    }

    #[test]
    fn argv_stringifying() {
        let _guard = test_core();
        let words = [b"new-window".as_slice(), b"", b"echo hi", b"~", b"\xe9"];
        let line = |count: usize| {
            cmd_stringify_words(
                _guard
                    .mux_borrow()
                    .widths(),
                words[..count]
                    .iter()
                    .copied(),
            )
        };
        assert_eq!(line(0), b"");
        assert_eq!(line(5), b"new-window '' \"echo hi\" \\~ \\351");
    }
}
