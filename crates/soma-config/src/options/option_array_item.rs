use std::rc::Rc;

use bstr::BString;
use soma_language::cmd_list::CmdList;

use super::value::option_value::OptionValue;

/// One boxed array item, mirroring tmux's `struct options_array_item`.
/// The array owns its canonical key and scalar value; boxing keeps its identity stable during map growth.
#[derive(Debug, Clone)]
pub struct OptionArrayItem {
    /// The key as consumers read it back.
    key: BString,
    value: OptionValue,
}

impl OptionArrayItem {
    /// Stores the canonical array key and its scalar value without conversion.
    pub(crate) fn new(key: BString, value: OptionValue) -> Self {
        Self {
            key,
            value,
        }
    }

    /// Borrows the scalar value for schema-aware rendering or appending.
    pub(crate) fn value(&self) -> &OptionValue {
        &self.value
    }

    /// Replaces the scalar value while preserving this item's identity and key.
    pub(crate) fn set_value(&mut self, value: OptionValue) {
        self.value = value;
    }

    /// Clones the canonical key bytes held by this item.
    pub fn key(&self) -> BString {
        self.key
            .clone()
    }

    /// Clones the string bytes held by this item.
    /// The containing option's schema must establish a string array before this accessor is called.
    pub fn string(&self) -> BString {
        let value = self
            .value
            .string();
        BString::from(value)
    }

    /// Returns the number held by this item.
    /// The containing option's schema must establish numeric items before this accessor is called.
    pub fn number(&self) -> i64 {
        self.value
            .number()
    }

    /// Clones the command list held by this item.
    /// Requires a command array; an uninitialized or unparsed command value returns `None`.
    pub fn command(&self) -> Option<Rc<CmdList>> {
        self.value
            .command()
            .cloned()
    }
}
