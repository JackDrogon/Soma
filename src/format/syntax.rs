/// Whether `text` contains a format expression that needs expansion.
#[inline]
pub(crate) fn has_format(text: &[u8]) -> bool {
    text.windows(2)
        .any(|pair| pair == b"#{")
}

use super::*;

pub(crate) fn format_skip_bytes(
    mut state: Option<&mut Expander<'_, '_>>,
    input: &[u8],
    mut offset: usize,
    end: &[u8],
) -> Option<usize> {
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

/// Tests the byte value using tmux's format truth rule.
pub fn format_true(value: &[u8]) -> bool {
    let value = c_string_bytes(value);
    !value.is_empty() && value != b"0"
}

#[cfg(test)]
mod tests {
    use super::*;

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
