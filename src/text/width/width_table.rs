//! Display-width overrides and iterator-driven text operations.

use std::cell::RefCell;
use std::collections::BTreeMap;

use unicode_width::UnicodeWidthChar;

/// A shared, replaceable width table. Defaults contain no application policy overrides.
#[derive(Default)]
pub struct WidthTable {
    overrides: RefCell<BTreeMap<u32, u8>>,
}

impl WidthTable {
    /// Replaces all role-selected overrides in place, preserving the identity seen by shared borrowers.
    pub fn replace_overrides(&self, overrides: BTreeMap<u32, u8>) {
        *self
            .overrides
            .borrow_mut() = overrides;
    }

    /// Looks up only explicit overrides; absence yields `None` without consulting Unicode defaults.
    #[inline]
    pub(crate) fn override_width(&self, codepoint: u32) -> Option<u8> {
        self.overrides
            .borrow()
            .get(&codepoint)
            .copied()
    }

    /// Returns both the chosen width and whether it came from this table.
    #[inline]
    pub fn lookup(&self, codepoint: u32) -> (u8, bool) {
        if let Some(width) = self.override_width(codepoint) {
            return (width, true);
        }
        if let Some(width) = char::from_u32(codepoint).and_then(UnicodeWidthChar::width) {
            return (width as u8, false);
        }
        (if (0x80..=0x9f).contains(&codepoint) { 0 } else { 1 }, false)
    }
}

#[cfg(test)]
mod tests {
    use super::WidthTable;
    use crate::text::test_support::pieces;
    use crate::text::width::width;
    use std::collections::BTreeMap;

    #[test]
    fn replacing_overrides_preserves_table_identity_and_independent_tables() {
        let first = WidthTable::default();
        let second = WidthTable::default();
        assert_eq!(first.lookup(0xe9), (1, false));
        first.replace_overrides(BTreeMap::from([(0xe9, 2)]));
        assert_eq!(width(pieces(&first, "é".as_bytes())), 2);
        assert_eq!(width(pieces(&second, "é".as_bytes())), 1);
        first.replace_overrides(BTreeMap::new());
        assert_eq!(first.lookup(0xe9), (1, false));
    }
}
