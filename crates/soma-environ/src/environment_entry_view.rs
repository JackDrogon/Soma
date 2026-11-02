use bstr::{BStr, BString};

use crate::environment::EnvironmentEntry;

/// One variable borrowed from an [`Environment`](crate::environment::Environment).
#[derive(Clone, Copy)]
pub struct EnvironmentEntryView<'a> {
    name: &'a BStr,
    entry: &'a EnvironmentEntry,
}

impl<'a> From<(&'a BString, &'a EnvironmentEntry)> for EnvironmentEntryView<'a> {
    /// Borrows the map key and its entry together; the view cannot outlive the environment borrow.
    #[inline]
    fn from((name, entry): (&'a BString, &'a EnvironmentEntry)) -> Self {
        Self {
            name: name.as_ref(),
            entry,
        }
    }
}

impl<'a> EnvironmentEntryView<'a> {
    /// The variable name as stored raw bytes.
    #[inline]
    pub fn name(self) -> &'a BStr {
        self.name
    }

    /// An owned byte value, or `None` when this entry is cleared.
    pub fn value(self) -> Option<BString> {
        self.entry
            .value
            .clone()
    }

    /// Whether the variable is hidden from the environment exported to child processes.
    #[inline]
    pub fn is_hidden(self) -> bool {
        self.entry
            .hidden
    }
}
