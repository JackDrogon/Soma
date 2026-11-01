//! Display-width overrides and iterator-driven text operations.

use std::cell::RefCell;
use std::collections::BTreeMap;

use unicode_width::UnicodeWidthChar;

/// A shared, replaceable width table. Defaults contain no application policy overrides.
///
/// # Examples
///
/// ```
/// use soma_text::width::width_table::WidthTable;
///
/// let table = WidthTable::default();
/// assert_eq!(table.lookup(u32::from('界')), (2, false));
/// assert_eq!(table.lookup(0x301), (0, false));
/// ```
#[derive(Default)]
pub struct WidthTable {
    overrides: RefCell<BTreeMap<u32, u8>>,
}

impl WidthTable {
    /// Replaces all role-selected overrides in place, preserving the identity seen by shared borrowers.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::collections::BTreeMap;
    ///
    /// use soma_text::width::width_table::WidthTable;
    ///
    /// let table = WidthTable::default();
    /// let borrowed = &table;
    /// table.replace_overrides(BTreeMap::from([(0xe9, 2)]));
    /// assert_eq!(borrowed.lookup(0xe9), (2, true));
    /// assert_eq!(WidthTable::default().lookup(0xe9), (1, false));
    /// table.replace_overrides(BTreeMap::new());
    /// assert_eq!(borrowed.lookup(0xe9), (1, false));
    /// ```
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
    ///
    /// # Examples
    ///
    /// ```
    /// use std::collections::BTreeMap;
    ///
    /// use soma_text::width::width_table::WidthTable;
    ///
    /// let table = WidthTable::default();
    /// table.replace_overrides(BTreeMap::from([(0x301, 1)]));
    /// assert_eq!(table.lookup(0x301), (1, true));
    /// assert_eq!(table.lookup(0x85), (0, false));
    /// assert_eq!(table.lookup(0x110000), (1, false));
    /// ```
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
    use std::collections::BTreeMap;

    use super::WidthTable;
    use crate::test_fixtures::pieces;
    use crate::width::measured_text::width;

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
