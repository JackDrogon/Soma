use core::ffi::c_char;
use std::ptr;

use super::prepared_environment::{PreparedEnvironment, PreparedEnvironmentVariant};
use crate::platform::bytes::c_string_bytes;

/// Immutable envp view borrowing both the terminal-null pointer table and its strings.
/// The preparation owner must remain live through exec or `_exit`; copying this view
/// neither allocates nor transfers ownership to the forked child.
#[derive(Clone, Copy)]
pub struct ChildEnvp<'a> {
    pointers: &'a [*const c_char],
    bytes: &'a [u8],
}

/// Insertion rule for a missing variable; replacing an existing entry always keeps its position.
/// Sorted insertion is used for PWD in an ordered base, while late variables append at the end.
#[derive(Clone, Copy)]
pub(super) enum MissingVariablePosition {
    Sorted,
    End,
}

impl<'a> ChildEnvp<'a> {
    /// Couples frozen entry bytes with the terminal-null table pointing into them.
    /// Only preparation owners in this context can construct a view.
    pub(super) fn borrowed(bytes: &'a [u8], pointers: &'a [*const c_char]) -> Self {
        Self {
            pointers,
            bytes,
        }
    }

    /// Exposes the immutable exec table, including its terminal null, without its owner.
    pub(super) fn pointers(self) -> &'a [*const c_char] {
        self.pointers
    }

    /// Iterates raw entries including their trailing NUL without reading through pointers.
    pub(super) fn entries(self) -> impl Iterator<Item = &'a [u8]> + Clone {
        self.bytes
            .split_inclusive(|byte| *byte == 0)
    }

    /// Prepares an owned replacement before fork, leaving this snapshot unchanged.
    /// `name` must be a valid environment name; values stop at their first NUL.
    /// An existing variable retains its position; a missing one is appended.
    pub fn with_variable(self, name: &[u8], value: &[u8]) -> PreparedEnvironmentVariant<'static> {
        self.prepare_environment_variant(name, value, MissingVariablePosition::End)
    }

    /// Copies one variable replacement into a fully reserved buffer and pointer table.
    /// Counts storage before taking any pointer, preserves other entries and their order,
    /// and uses `missing_position` only when the exact variable name is absent.
    /// `name` must be NUL-free and contain no `=`; the value uses its C-string prefix.
    pub(super) fn prepare_environment_variant(
        self,
        name: &[u8],
        value: &[u8],
        missing_position: MissingVariablePosition,
    ) -> PreparedEnvironmentVariant<'static> {
        let source_entries = self.entries();
        let source_count = source_entries
            .clone()
            .count();
        let existing = source_entries
            .clone()
            .position(|entry| Self::environment_name(entry) == name);
        // Keep the exported C-string prefix, including for raw late SHELL values.
        let value = c_string_bytes(value);
        let replacement_length = name.len() + 1 + value.len() + 1;
        let source_bytes = source_entries
            .clone()
            .map(<[u8]>::len)
            .sum::<usize>();
        let replaced_length = match existing {
            Some(index) => source_entries
                .clone()
                .nth(index)
                .expect("indexed environment entry disappeared")
                .len(),
            None => 0,
        };
        let byte_count = source_bytes - replaced_length + replacement_length;
        let capacity = source_count + usize::from(existing.is_none()) + 1;
        let mut bytes = Vec::with_capacity(byte_count);
        let mut pointers = Vec::with_capacity(capacity);

        let mut inserted = false;
        for (index, entry) in source_entries.enumerate() {
            let pointer_name = Self::environment_name(entry);
            if existing == Some(index) {
                Self::append_environment_variable(&mut bytes, &mut pointers, name, value);
                inserted = true;
            } else {
                if !inserted
                    && matches!(missing_position, MissingVariablePosition::Sorted)
                    && pointer_name > name
                {
                    Self::append_environment_variable(&mut bytes, &mut pointers, name, value);
                    inserted = true;
                }
                Self::append_environment_entry(&mut bytes, &mut pointers, entry);
            }
        }
        if !inserted {
            Self::append_environment_variable(&mut bytes, &mut pointers, name, value);
        }
        pointers.push(ptr::null());
        PreparedEnvironmentVariant::Owned(PreparedEnvironment::new(bytes, pointers))
    }

    /// Appends one NUL-terminated entry and its address to the reserved destination.
    /// The complete byte capacity must already be reserved so earlier pointers stay valid.
    fn append_environment_entry(bytes: &mut Vec<u8>, pointers: &mut Vec<*const c_char>, entry: &[u8]) {
        let offset = bytes.len();
        bytes.extend_from_slice(entry);
        pointers.push(
            bytes[offset..]
                .as_ptr()
                .cast(),
        );
    }

    /// Appends a raw `name=value` C string and its address to the reserved destination.
    /// Both inputs must be NUL-free, and the buffer must have room for all remaining entries.
    fn append_environment_variable(
        bytes: &mut Vec<u8>,
        pointers: &mut Vec<*const c_char>,
        name: &[u8],
        value: &[u8],
    ) {
        let offset = bytes.len();
        bytes.extend_from_slice(name);
        bytes.push(b'=');
        bytes.extend_from_slice(value);
        bytes.push(0);
        pointers.push(
            bytes[offset..]
                .as_ptr()
                .cast(),
        );
    }

    /// Borrows the name prefix of a NUL-terminated entry, or all bytes before NUL
    /// when there is no `=`; this keeps exact names distinct from shared prefixes.
    fn environment_name(entry: &[u8]) -> &[u8] {
        let bytes = &entry[..entry.len() - 1];
        let equals = bytes
            .iter()
            .position(|byte| *byte == b'=')
            .unwrap_or(bytes.len());
        &bytes[..equals]
    }
}
