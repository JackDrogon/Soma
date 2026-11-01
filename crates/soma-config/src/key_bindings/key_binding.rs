use std::rc::Rc;

use bstr::{BStr, BString};
use soma_kernel::key::key::Key;
use soma_language::cmd_list::CmdList;
use soma_text::c_string::c_string_bytes;

/// One key bound to a command list in a table. A clone shares the list.
/// Mirrors `struct key_binding`: the whole key has no event flag bits, and the
/// owned table name and optional note survive table mutation alongside the retained commands.
#[derive(Clone)]
pub struct KeyBinding {
    /// Never has flag bits; the table's map is keyed by it.
    key: Key,
    /// Shared with queued commands, which keep running after a rebind.
    command_list: Rc<CmdList>,
    note: Option<BString>,
    /// The table the binding is in, shown and sorted on by `list-keys`.
    table_name: BString,
    /// The key can be pressed again without the prefix within `repeat-time`.
    repeat: bool,
}

impl KeyBinding {
    /// Stores a flag-free key, retained commands and owned binding metadata.
    pub(crate) fn new(
        key: Key,
        command_list: Rc<CmdList>,
        note: Option<BString>,
        table_name: BString,
        repeat: bool,
    ) -> Self {
        Self {
            key,
            command_list,
            note,
            table_name,
            repeat,
        }
    }

    /// Whole key code without event flags, including any binding modifiers.
    #[inline]
    #[must_use]
    pub fn key(&self) -> Key {
        self.key
    }

    /// The shared command list.
    #[inline]
    #[must_use]
    pub fn command_list(&self) -> &Rc<CmdList> {
        &self.command_list
    }

    /// The optional binding note as raw bytes.
    #[inline]
    #[must_use]
    pub fn note(&self) -> Option<&BStr> {
        self.note
            .as_ref()
            .map(|note| BStr::new(note.as_slice()))
    }

    /// Replaces the note with raw bytes, ending it at the first NUL.
    pub fn set_note(&mut self, note: Option<&[u8]>) {
        self.note = note.map(|note| BString::from(c_string_bytes(note)));
    }

    /// The containing table name as raw bytes.
    #[inline]
    #[must_use]
    pub fn table_name(&self) -> &BStr {
        self.table_name
            .as_ref()
    }

    /// Whether another press may omit the prefix during the client's repeat interval.
    #[inline]
    #[must_use]
    pub fn repeat(&self) -> bool {
        self.repeat
    }

    /// Sets whether the binding can repeat without another prefix key.
    pub(crate) fn set_repeat(&mut self, repeat: bool) {
        self.repeat = repeat;
    }
}
