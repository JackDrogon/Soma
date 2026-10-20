use crate::kernel::error::NumberRefusal;
use crate::text::{StrtonumError, strtonum};

/// Parses raw bytes as a number in `min_value..=max_value`.
/// Implements `args_strtonum()`'s conversion, preserving invalid, too-small and too-large refusals.
pub fn parse_number(value: &[u8], min_value: i64, max_value: i64) -> std::result::Result<i64, NumberRefusal> {
    strtonum(value, min_value, max_value).map_err(|error| match error {
        StrtonumError::Invalid => NumberRefusal::Invalid,
        StrtonumError::TooSmall => NumberRefusal::TooSmall,
        StrtonumError::TooLarge => NumberRefusal::TooLarge,
    })
}

/// `value` as a number in `minval..=maxval`, or, when it ends in `%`, as that
/// percentage (at most 1000) of `curval`, which must then be in range.
/// `expand` gives the text that is actually parsed.
/// Shared conversion from `args_string_percentage()` and `args_string_percentage_and_expand()`;
/// percentage bounds are checked before scaling, then the result must satisfy the requested range.
pub fn parse_number_or_percentage(
    value: &[u8],
    min_value: i64,
    max_value: i64,
    current_value: i64,
    expand: impl FnOnce(&[u8]) -> Vec<u8>,
) -> std::result::Result<i64, NumberRefusal> {
    let Some(percentage) = value.strip_suffix(b"%") else {
        return parse_number(&expand(value), min_value, max_value);
    };
    let percentage = parse_number(&expand(percentage), 0, 1000)?;
    let number = current_value * percentage / 100;
    if number < min_value {
        return Err(NumberRefusal::TooSmall);
    }
    if number > max_value {
        return Err(NumberRefusal::TooLarge);
    }
    Ok(number)
}

/// Parses raw bytes as a number or a percentage of `current_value`.
/// Port of `args_string_percentage()`; empty input is `Empty`, and conversion/range refusals propagate.
pub fn parse_percentage(
    value: &[u8],
    min_value: i64,
    max_value: i64,
    current_value: i64,
) -> std::result::Result<i64, NumberRefusal> {
    if value.is_empty() {
        return Err(NumberRefusal::Empty);
    }
    parse_number_or_percentage(value, min_value, max_value, current_value, <[u8]>::to_vec)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::error::Message;
    use bstr::BStr;

    fn number_message(result: std::result::Result<i64, NumberRefusal>) -> std::result::Result<i64, Vec<u8>> {
        result.map_err(|refusal| refusal.message())
    }

    /// Percentage forms kept from the differential run against the old
    /// C-string parser.
    #[test]
    fn percentage_edge_cases() {
        let cases: &[(&[u8], std::result::Result<i64, &BStr>)] = &[
            (b"", Err(BStr::new(b"empty"))),
            (b"%", Err(BStr::new(b"invalid"))),
            (b"50%", Ok(100)),
            (b"1000%", Err(BStr::new(b"too large"))),
            (b"1001%", Err(BStr::new(b"too large"))),
            (b"-1%", Err(BStr::new(b"too small"))),
            (b"50%%", Err(BStr::new(b"invalid"))),
            (b" 7", Ok(7)),
            (b"7 ", Err(BStr::new(b"invalid"))),
            (b"abc", Err(BStr::new(b"invalid"))),
        ];
        for &(value, expected) in cases {
            assert_eq!(
                number_message(parse_percentage(value, 0, 1000, 200)),
                expected.map_err(|refusal| refusal.to_vec()),
                "{}",
                value.escape_ascii()
            );
        }
    }

    mod refusals {
        use super::*;

        /// Given numeric boundary inputs, when parsed, then empty, invalid and range errors remain distinct.
        #[test]
        fn number_boundaries() {
            assert_eq!(number_message(parse_number(b"", 0, 10)), Err(b"invalid".to_vec()));
            assert_eq!(number_message(parse_number(b"-1", 0, 10)), Err(b"too small".to_vec()));
            assert_eq!(number_message(parse_number(b"11", 0, 10)), Err(b"too large".to_vec()));
            assert_eq!(number_message(parse_percentage(b"", 0, 10, 10)), Err(b"empty".to_vec()));
            assert_eq!(
                number_message(parse_number_or_percentage(b"", 0, 10, 10, <[u8]>::to_vec)),
                Err(b"invalid".to_vec())
            );
            assert_eq!(
                number_message(parse_number_or_percentage(b"50%", 6, 10, 10, <[u8]>::to_vec)),
                Err(b"too small".to_vec())
            );
            assert_eq!(
                number_message(parse_number_or_percentage(b"200%", 0, 10, 10, <[u8]>::to_vec)),
                Err(b"too large".to_vec())
            );
        }
    }
}
