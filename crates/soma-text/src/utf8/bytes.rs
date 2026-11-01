/// Whether a byte is an ASCII space or graphic character (`0x20..=0x7e`), excluding controls and DEL.
#[inline]
pub(crate) const fn is_printable_ascii(byte: u8) -> bool {
    matches!(byte, 0x20..=0x7e)
}

/// C `isspace` in the C and UTF-8 locales tmux runs under. Unlike
/// [`u8::is_ascii_whitespace`] it includes the vertical tab.
///
/// # Examples
///
/// ```
/// use soma_text::utf8::bytes::is_c_space;
///
/// assert!(is_c_space(0x0b));
/// assert!(is_c_space(b'\n'));
/// assert!(!is_c_space(0));
/// assert!(!is_c_space(0xa0));
/// ```
#[inline]
pub const fn is_c_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

#[cfg(test)]
mod tests {
    use super::is_c_space;

    #[test]
    fn only_the_six_c_whitespace_bytes_are_spaces() {
        let spaces = [b' ', b'\t', b'\n', 0x0b, 0x0c, b'\r'];
        for byte in u8::MIN..=u8::MAX {
            assert_eq!(is_c_space(byte), spaces.contains(&byte), "{byte:#04x}");
        }
    }
}
