use core::fmt;

/// Raw bytes for a log argument, the old `%s` of a C string.
///
/// Inside a log message the bytes reach the escape step unchanged, so
/// non-UTF-8 input is escaped octally exactly as C did. Formatted anywhere
/// else it falls back to a lossy rendering.
#[derive(Clone, Copy)]
pub struct LogBytes<'a>(&'a [u8]);

impl<'a> LogBytes<'a> {
    /// Borrows raw bytes for one log argument without requiring UTF-8.
    #[inline]
    pub const fn new(value: &'a [u8]) -> Self {
        Self(value)
    }

    /// Returns the original byte borrow without copying or decoding it.
    pub fn into_inner(self) -> &'a [u8] {
        self.0
    }

    /// A borrowed byte argument; absence prints as `(null)`, as glibc's `%s` did (a
    /// client's name is null until it identifies).
    #[inline]
    pub fn optional(value: Option<&'a [u8]>) -> Self {
        match value {
            Some(value) => Self::new(value),
            None => Self::new(b"(null)"),
        }
    }
}

impl fmt::Display for LogBytes<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(bstr::BStr::new(self.0), f)
    }
}

#[cfg(test)]
mod tests {
    use crate::log::log_bytes::LogBytes;

    #[test]
    fn byte_argument_borrows_all_input_bytes() {
        for value in [&b""[..], b"caf\xe9", b"head\0tail"] {
            assert_eq!(LogBytes::new(value).0, value);
        }
    }

    #[test]
    fn old_null_c_string_entry_keeps_its_placeholder() {
        assert_eq!(LogBytes::optional(None).0, b"(null)");
    }
}
