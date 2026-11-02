use soma_text::c_string::c_string_bytes;

use super::expander::Expander;

/// Port of `format_skip()`: finds a delimiter outside nested formats and hash escapes.
/// Starts at a byte offset; returns `None` when no delimiter is found or the optional expander's
/// time budget expires. Budget checks may log diagnostics but this scan does not expand values.
pub(crate) fn format_skip_bytes(
    mut state: Option<&mut Expander<'_, '_>>,
    input: &[u8],
    mut offset: usize,
    end: &[u8],
) -> Option<usize> {
    if let Some(state) = state.as_deref_mut()
        && !state.check_time(None)
    {
        return None;
    }
    let mut brackets = 0;
    let mut check = 0;
    while offset < input.len() {
        if let Some(state) = state.as_deref_mut()
            && !state.check_time(Some(&mut check))
        {
            return None;
        }
        if input[offset..].starts_with(b"#{") {
            brackets += 1;
        }
        if input[offset] == b'#'
            && input
                .get(offset + 1)
                .is_some_and(|byte| b",#{}:".contains(byte))
        {
            offset += 2;
            continue;
        }
        if input[offset] == b'}' {
            brackets -= 1;
        }
        if brackets == 0 && end.contains(&input[offset]) {
            return Some(offset);
        }
        offset += 1;
    }
    None
}

/// Port of `format_skip()` for callers outside an expansion, such as style drawing, which have no time budget.
pub fn format_skip(input: &[u8], offset: usize, end: &[u8]) -> Option<usize> {
    format_skip_bytes(None, input, offset, end)
}

/// Tests the byte value using tmux's format truth rule.
/// Port of `format_true()`: only empty bytes or exactly `0` before the first NUL are false.
pub fn format_true(value: &[u8]) -> bool {
    let value = c_string_bytes(value);
    !value.is_empty() && value != b"0"
}

#[cfg(test)]
mod tests {
    use super::{format_skip_bytes, format_true};
    use crate::test_fixtures::FormatFixture;

    #[test]
    fn expired_budget_rejects_even_an_immediate_delimiter() {
        use crate::FORMAT_TIME_LIMIT;
        use crate::expander::{ExpandFlags, Expander};

        let fixture = FormatFixture::new();
        let mut tree = fixture.tree();
        let mut state = Expander::new(&mut tree, ExpandFlags::empty()).state();
        state.start_time -= FORMAT_TIME_LIMIT;
        let mut expander = Expander::with_state(&mut tree, state);
        assert_eq!(format_skip_bytes(Some(&mut expander), b",tail", 0, b","), None);
        assert_eq!(format_skip_bytes(Some(&mut expander), b"a,b", 0, b","), None);
        assert_eq!(format_skip_bytes(None, b",tail", 0, b","), Some(0));
    }

    #[test]
    fn byte_truth_rule_cuts_at_nul() {
        assert!(!format_true(b""));
        assert!(!format_true(b"0"));
        assert!(!format_true(b"0\0true"));
        assert!(format_true(b"00"));
        assert!(format_true(b"\xff"));
    }

    #[test]
    fn separator_scan_skips_nested_formats_and_escaped_delimiters() {
        assert_eq!(format_skip_bytes(None, b"#{?flag,a,b},tail", 0, b","), Some(12));
        assert_eq!(format_skip_bytes(None, b"a#,b,tail", 0, b","), Some(4));
        assert_eq!(format_skip_bytes(None, b"#{unfinished", 0, b","), None);
        assert_eq!(format_skip_bytes(None, b"a#", 0, b","), None);
        assert_eq!(format_skip_bytes(None, b"\xff,tail", 0, b","), Some(1));
    }
}
