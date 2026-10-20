/// Whether `text` contains a format expression that needs expansion.
#[inline]
pub fn has_format(text: &[u8]) -> bool {
    text.windows(2)
        .any(|pair| pair == b"#{")
}

#[cfg(test)]
mod tests {
    use super::has_format;

    #[test]
    fn marker_detection_requires_adjacent_hash_and_open_brace() {
        assert!(!has_format(b""));
        assert!(!has_format(b"#"));
        assert!(!has_format(b"{"));
        assert!(!has_format(b"plain text"));
        assert!(!has_format(b"# {"));
        assert!(!has_format(b"{#"));
        assert!(!has_format(b"#[fg=red]"));
    }

    #[test]
    fn marker_detection_does_not_parse_or_truncate_bytes() {
        assert!(has_format(b"#{"));
        assert!(has_format(b"#{name}"));
        assert!(has_format(b"before #{unfinished"));
        assert!(has_format(b"##{escaped}"));
        assert!(has_format(b"\xff#{\xfe"));
        assert!(has_format(b"before\0#{after}"));
        assert!(!has_format(b"#\0{"));
    }
}
