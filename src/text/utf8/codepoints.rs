use super::decode_codepoint;

/// Each component of a stored combining sequence, stopping at malformed or truncated bytes.
pub struct Codepoints<'a> {
    rest: &'a [u8],
}

impl<'a> Codepoints<'a> {
    /// Borrows bytes for code-point iteration without validating them eagerly; malformed input stops iteration.
    pub fn new(bytes: &'a [u8]) -> Self {
        Self {
            rest: bytes,
        }
    }
}

impl<'a> Iterator for Codepoints<'a> {
    type Item = (&'a [u8], u32);

    /// Advances by one complete 1-4 byte code point, including ASCII NUL, borrowing its original bytes.
    /// Invalid leads or truncation exhaust the iterator; malformed sequences stop without consuming them.
    fn next(&mut self) -> Option<Self::Item> {
        let &first = self
            .rest
            .first()?;
        let size = match first {
            0x00..=0x7f => 1,
            0xc2..=0xdf => 2,
            0xe0..=0xef => 3,
            0xf0..=0xf4 => 4,
            _ => {
                self.rest = &[];
                return None;
            }
        };
        let Some((sequence, after)) = self
            .rest
            .split_at_checked(size)
        else {
            self.rest = &[];
            return None;
        };
        let codepoint = if size == 1 {
            u32::from(first)
        } else {
            decode_codepoint(sequence)?
        };
        self.rest = after;
        Some((sequence, codepoint))
    }
}

/// Classifies the fixed code point set used by `utf8_has_whitespace()`, independently of locale.
#[inline]
pub const fn is_whitespace(codepoint: u32) -> bool {
    matches!(codepoint, 0x09..=0x0d | 0x20 | 0x85 | 0xa0 | 0x1680 | 0x2000..=0x200a
        | 0x2028 | 0x2029 | 0x202f | 0x205f | 0x3000)
}

#[cfg(test)]
mod tests {
    use super::{Codepoints, is_whitespace};

    #[test]
    fn has_whitespace_checks_every_code_point() {
        let check = |bytes: &[u8]| Codepoints::new(bytes).any(|(_, codepoint)| is_whitespace(codepoint));
        assert!(check("x\u{3000}".as_bytes()));
        assert!(check(b"\t"));
        assert!(check("\u{85}".as_bytes()));
        assert!(!check("\u{e9}\u{301}".as_bytes()));
        // An undecodable sequence stops the search before a later space.
        assert!(!check(b"\xff "));
        assert!(!check(b"\xe4 "));
    }
}
