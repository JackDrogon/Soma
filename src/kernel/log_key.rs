//! Object names in the server log: where tmux prints a `%p` pointer, Soma prints the object's key in the same shape.

use std::fmt;

use crate::kernel::slots::Key;

/// An optional key in the spelling of a C `%p`: `0x…` (the packed key) or glibc's `(nil)` for an absent object.
///
/// A key names one object for its whole life and changes when its slot is reused, which is what a log reader
/// matches lines by; a Rust value's address does neither.
pub struct LogKey<K>(Option<K>);

impl<K> LogKey<K> {
    /// Names `key` for one log line.
    pub fn new(key: Option<K>) -> Self {
        Self(key)
    }
}

impl<K: Key + fmt::LowerHex> fmt::Display for LogKey<K> {
    /// Writes the key or `(nil)`; propagates any error from the formatter.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Some(key) => write!(formatter, "{key:#x}"),
            None => formatter.write_str("(nil)"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::LogKey;
    use crate::kernel::model_key::ClientKey;

    #[test]
    fn keys_print_like_c_pointers() {
        let key = ClientKey::from_parts(3, 1).unwrap();
        assert_eq!(LogKey::new(Some(key)).to_string(), "0x100000003");
        assert_eq!(LogKey::<ClientKey>::new(None).to_string(), "(nil)");
    }
}
