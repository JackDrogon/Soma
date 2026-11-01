//! Application width policy and `codepoint-widths` option parsing.

use std::collections::BTreeMap;
use std::ops::RangeInclusive;

use soma_text::strtonum;
use soma_text::utf8::MAX_CODEPOINT;
use soma_text::utf8::bytes::is_c_space;
use soma_text::utf8::utf8_char::single_codepoint;
use soma_text::width::width_table::WidthTable;

use super::options::option_store::OptionStore;

/// tmux's own widths for emoji and modifiers whose width terminals agree on but `wcwidth`
/// may not; the `codepoint-widths` option can still replace them.
#[rustfmt::skip]
const DEFAULT_WIDTH_OVERRIDES: [(u32, u8); 158] = [
    (0x270a, 2), (0x270b, 2),
    (0x1f1e6, 1), (0x1f1e7, 1), (0x1f1e8, 1), (0x1f1e9, 1), (0x1f1ea, 1), (0x1f1eb, 1),
    (0x1f1ec, 1), (0x1f1ed, 1), (0x1f1ee, 1), (0x1f1ef, 1), (0x1f1f0, 1), (0x1f1f1, 1),
    (0x1f1f2, 1), (0x1f1f3, 1), (0x1f1f4, 1), (0x1f1f5, 1), (0x1f1f6, 1), (0x1f1f7, 1),
    (0x1f1f8, 1), (0x1f1f9, 1), (0x1f1fa, 1), (0x1f1fb, 1), (0x1f1fc, 1), (0x1f1fd, 1),
    (0x1f1fe, 1), (0x1f1ff, 1), (0x1f385, 2), (0x1f3c2, 2), (0x1f3c3, 2), (0x1f3c4, 2),
    (0x1f3c7, 2), (0x1f3ca, 2), (0x1f3cb, 2), (0x1f3cc, 2), (0x1f3fb, 2), (0x1f3fc, 2),
    (0x1f3fd, 2), (0x1f3fe, 2), (0x1f3ff, 2), (0x1f442, 2), (0x1f443, 2), (0x1f446, 2),
    (0x1f447, 2), (0x1f448, 2), (0x1f449, 2), (0x1f44a, 2), (0x1f44b, 2), (0x1f44c, 2),
    (0x1f44d, 2), (0x1f44e, 2), (0x1f44f, 2), (0x1f450, 2), (0x1f466, 2), (0x1f467, 2), (0x1f468, 2),
    (0x1f469, 2), (0x1f46b, 2), (0x1f46c, 2), (0x1f46d, 2), (0x1f46e, 2), (0x1f470, 2),
    (0x1f471, 2), (0x1f472, 2), (0x1f473, 2), (0x1f474, 2), (0x1f475, 2), (0x1f476, 2),
    (0x1f477, 2), (0x1f478, 2), (0x1f47c, 2), (0x1f481, 2), (0x1f482, 2), (0x1f483, 2),
    (0x1f485, 2), (0x1f486, 2), (0x1f487, 2), (0x1f48f, 2), (0x1f491, 2), (0x1f4aa, 2),
    (0x1f574, 2), (0x1f575, 2), (0x1f57a, 2), (0x1f590, 2), (0x1f595, 2), (0x1f596, 2),
    (0x1f645, 2), (0x1f646, 2), (0x1f647, 2), (0x1f64b, 2), (0x1f64c, 2), (0x1f64d, 2),
    (0x1f64e, 2), (0x1f64f, 2), (0x1f6a3, 2), (0x1f6b4, 2), (0x1f6b5, 2), (0x1f6b6, 2),
    (0x1f6c0, 2), (0x1f6cc, 2), (0x1f90c, 2), (0x1f90f, 2), (0x1f918, 2), (0x1f919, 2),
    (0x1f91a, 2), (0x1f91b, 2), (0x1f91c, 2), (0x1f91d, 2), (0x1f91e, 2), (0x1f91f, 2),
    (0x1f926, 2), (0x1f930, 2), (0x1f931, 2), (0x1f932, 2), (0x1f933, 2), (0x1f934, 2),
    (0x1f935, 2), (0x1f936, 2), (0x1f937, 2), (0x1f938, 2), (0x1f939, 2), (0x1f93d, 2),
    (0x1f93e, 2), (0x1f977, 2), (0x1f9b5, 2), (0x1f9b6, 2), (0x1f9b8, 2), (0x1f9b9, 2),
    (0x1f9bb, 2), (0x1f9cd, 2), (0x1f9ce, 2), (0x1f9cf, 2), (0x1f9d1, 2), (0x1f9d2, 2),
    (0x1f9d3, 2), (0x1f9d4, 2), (0x1f9d5, 2), (0x1f9d6, 2), (0x1f9d7, 2), (0x1f9d8, 2),
    (0x1f9d9, 2), (0x1f9da, 2), (0x1f9db, 2), (0x1f9dc, 2), (0x1f9dd, 2), (0x1fac3, 2),
    (0x1fac4, 2), (0x1fac5, 2), (0x1faf0, 2), (0x1faf1, 2), (0x1faf2, 2), (0x1faf3, 2),
    (0x1faf4, 2), (0x1faf5, 2), (0x1faf6, 2), (0x1faf7, 2), (0x1faf8, 2),
];

/// Replaces the holder's overrides in place: defaults first, then valid option entries in
/// key order. Later entries win; malformed entries are skipped.
pub fn update_widths(widths: &WidthTable, options: &OptionStore) {
    let mut overrides = BTreeMap::from(DEFAULT_WIDTH_OVERRIDES);
    for (_, entry) in options.array_items(b"codepoint-widths") {
        let Some((codepoints, width)) = parse_width_override(&entry) else {
            continue;
        };
        for codepoint in codepoints {
            soma_platform::log_debug!("Unicode width cache: {:08X}={}", codepoint, width);
            overrides.insert(codepoint, width);
        }
    }
    widths.replace_overrides(overrides);
}

/// Parses `U+XXXX=W`, `U+XXXX-U+YYYY=W` or `<character>=W`, with width 0 to 2.
fn parse_width_override(entry: &[u8]) -> Option<(RangeInclusive<u32>, u8)> {
    let equals = entry
        .iter()
        .position(|&byte| byte == b'=')?;
    let (name, width) = (&entry[..equals], &entry[equals + 1..]);
    let width = strtonum::strtonum(width, 0, 2).ok()? as u8;
    let codepoints = match name.strip_prefix(b"U+") {
        Some(hex) => codepoint_range(hex)?,
        None => {
            // This entry supplies the width, so its current width must not reject it.
            let codepoint = single_codepoint(name)?;
            codepoint..=codepoint
        }
    };
    Some((codepoints, width))
}

/// `XXXX` or `XXXX-U+YYYY` after the leading `U+`. Each number goes through strtoull's
/// prefix rules, so leading spaces, a `+` and a `0x` prefix are accepted.
fn codepoint_range(hex: &[u8]) -> Option<RangeInclusive<u32>> {
    if hex.contains(&0) {
        return None;
    }
    let (start, rest) = parse_codepoint(hex)?;
    if rest.is_empty() {
        return Some(start..=start);
    }
    let (end, rest) = parse_codepoint(rest.strip_prefix(b"-U+")?)?;
    if !rest.is_empty() || end < start {
        return None;
    }
    Some(start..=end)
}

/// A non-zero hexadecimal code point at the start of `text` and the bytes after it.
fn parse_codepoint(text: &[u8]) -> Option<(u32, &[u8])> {
    let (value, consumed) = hex_prefix(text);
    let codepoint = u32::try_from(value).ok()?;
    (1..=MAX_CODEPOINT)
        .contains(&codepoint)
        .then_some((codepoint, &text[consumed..]))
}

/// strtoull's base-16 prefix rule, including signed values and saturation after overflow.
fn hex_prefix(text: &[u8]) -> (u64, usize) {
    let mut index = text
        .iter()
        .take_while(|&&byte| is_c_space(byte))
        .count();
    let negative = text.get(index) == Some(&b'-');
    if matches!(text.get(index), Some(b'+' | b'-')) {
        index += 1;
    }
    let rest = &text[index..];
    if (rest.starts_with(b"0x") || rest.starts_with(b"0X"))
        && rest
            .get(2)
            .is_some_and(u8::is_ascii_hexdigit)
    {
        index += 2;
    }
    let digits_start = index;
    let mut value = Some(0u64);
    for &byte in &text[index..] {
        let Some(digit) = char::from(byte).to_digit(16) else {
            break;
        };
        value = value.and_then(|value| {
            value
                .checked_mul(16)?
                .checked_add(u64::from(digit))
        });
        index += 1;
    }
    if index == digits_start {
        return (0, 0);
    }
    let value = match value {
        // strtoull accepts a leading minus and negates the parsed magnitude modulo u64.
        Some(value) if negative => value.wrapping_neg(),
        Some(value) => value,
        None => u64::MAX,
    };
    (value, index)
}

#[cfg(test)]
mod tests {
    use soma_text::width::width_table::WidthTable;

    use super::{DEFAULT_WIDTH_OVERRIDES, hex_prefix, parse_width_override, update_widths};
    use crate::options::option_def::OptionDef;
    use crate::options::option_store::OptionStore;

    type WidthCase<'a> = (&'a [u8], Option<(u32, u32, u8)>);

    #[test]
    fn text_presentation_hand_symbols_use_unicode_widths() {
        let widths = WidthTable::default();
        for codepoint in [0x261d, 0x26f9, 0x270c, 0x270d] {
            assert_eq!(widths.lookup(codepoint), (1, false), "U+{codepoint:04X} Unicode fallback");
        }
        update_widths(&widths, &OptionStore::new(None));
        for (codepoint, width, cached) in [
            (0x261d, 1, false),
            (0x26f9, 1, false),
            (0x270a, 2, true),
            (0x270b, 2, true),
            (0x270c, 1, false),
            (0x270d, 1, false),
        ] {
            assert_eq!(widths.lookup(codepoint), (width, cached), "U+{codepoint:04X}");
        }
    }

    #[test]
    fn refreshing_widths_includes_the_largest_codepoint_and_ordinary_endpoints() {
        let widths = WidthTable::default();
        let mut options = OptionStore::new(None);
        let entry = options.set_default(OptionDef::find(b"codepoint-widths").unwrap(), None);
        for (key, value) in [
            (b"0".as_slice(), b"U+7FFFFFFF=1".as_slice()),
            (b"1", b"U+7FFFFFFE-U+7FFFFFFF=2"),
            (b"2", b"U+03B1-U+03B3=2"),
        ] {
            entry
                .array_set(key, value, false)
                .unwrap();
        }
        update_widths(&widths, &options);
        for codepoint in [0x7fff_fffe, 0x7fff_ffff, 0x3b1, 0x3b2, 0x3b3] {
            assert_eq!(widths.lookup(codepoint), (2, true));
        }
        assert_eq!(widths.lookup(0x3b4), (1, false));
        assert_eq!(widths.lookup(0x7fff_fffd), (1, false));
    }

    #[test]
    fn default_width_overrides_are_sorted_without_duplicates() {
        assert!(
            DEFAULT_WIDTH_OVERRIDES
                .windows(2)
                .all(|pair| pair[0].0 < pair[1].0)
        );
    }

    /// The inclusive U+7FFFFFFF endpoint is yielded once, then the range terminates.
    #[test]
    fn a_range_ending_at_the_largest_code_point_terminates() {
        let (codepoints, width) = parse_width_override(b"U+7FFFFFFE-U+7FFFFFFF=2").unwrap();
        assert_eq!(codepoints.collect::<Vec<_>>(), [0x7fff_fffe, 0x7fff_ffff]);
        assert_eq!(width, 2);
    }

    #[test]
    fn codepoint_width_entries_parse_like_tmux() {
        let cases: [WidthCase<'_>; 24] = [
            (b"U+1F600=2", Some((0x1f600, 0x1f600, 2))),
            (b"U+1F600-U+1F602=0", Some((0x1f600, 0x1f602, 0))),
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
            let parsed = parse_width_override(entry)
                .map(|(codepoints, width)| (*codepoints.start(), *codepoints.end(), width));
            assert_eq!(parsed, expected, "{:?}", bstr::BStr::new(entry));
        }
    }

    #[test]
    fn width_numbers_keep_libc_edge_cases() {
        let cases: &[WidthCase<'_>] = &[
            (b"U+\t\n\x0b\x0c\r 0X41=1", Some((0x41, 0x41, 1))),
            (b"U+-FFFFFFFFFFFFFFFF=1", Some((1, 1, 1))),
            (b"U+-FFFFFFFFFFFFFFBF=2", Some((0x41, 0x41, 2))),
            (b"U+000000000000000000000041=1", Some((0x41, 0x41, 1))),
            (b"U+41\0ignored=1", None),
            (b"U+FFFFFFFFFFFFFFFF=1", None),
            (b"U+-10000000000000000=1", None),
            (b"U+0x=1", None),
            (b"U+0xg=1", None),
            (b"U++ 41=1", None),
            (b"U+41 =1", None),
            (b"U+\xff41=1", None),
            (b"U+41-U+42\0ignored=1", None),
        ];
        for &(entry, expected) in cases {
            let parsed = parse_width_override(entry)
                .map(|(codepoints, width)| (*codepoints.start(), *codepoints.end(), width));
            assert_eq!(parsed, expected, "{entry:?}");
        }
    }

    #[test]
    fn hexadecimal_prefixes_keep_signs_end_positions_and_saturation() {
        let cases: [(&[u8], u64, usize); 13] = [
            (b"", 0, 0),
            (b" \t+", 0, 0),
            (b"0x", 0, 1),
            (b"0xg", 0, 1),
            (b" \t+0X41-U+42", 0x41, 7),
            (b"-1!", u64::MAX, 2),
            (b"-FFFFFFFFFFFFFFFF", 1, 17),
            (b"FFFFFFFFFFFFFFFF", u64::MAX, 16),
            (b"10000000000000000!", u64::MAX, 17),
            (b"-10000000000000000!", u64::MAX, 18),
            (b"000000000000000000000041", 0x41, 24),
            (b"+ 41", 0, 0),
            (b"\xff41", 0, 0),
        ];
        for (text, value, consumed) in cases {
            assert_eq!(hex_prefix(text), (value, consumed), "{text:?}");
        }
    }

    #[test]
    fn refreshing_replaces_overrides_with_defaults_and_ordered_valid_entries() {
        let widths = WidthTable::default();
        let mut options = OptionStore::new(None);
        let entry = options.set_default(OptionDef::find(b"codepoint-widths").unwrap(), None);
        entry
            .array_set(b"0", b"U+261D=1", false)
            .unwrap();
        entry
            .array_set(b"1", b"U+41-U+42=2", false)
            .unwrap();
        entry
            .array_set(b"2", b"U+41=0", false)
            .unwrap();
        entry
            .array_set(b"3", b"U+42=3", false)
            .unwrap();
        update_widths(&widths, &options);
        assert_eq!(widths.lookup(0x261d), (1, true));
        assert_eq!(widths.lookup(0x41), (0, true));
        assert_eq!(widths.lookup(0x42), (2, true));
        update_widths(&widths, &OptionStore::new(None));
        assert_eq!(widths.lookup(0x261d), (1, false));
        assert_eq!(widths.lookup(0x41), (1, false));
    }
}
