use super::exec_string::ExecString;
use super::prepared_environment::{PreparedEnvironment, PreparedEnvironmentVariant};

/// Immutable envp view borrowing both the terminal-null pointer table and its strings.
/// The preparation owner must remain live through exec or `_exit`; copying this view
/// neither allocates nor transfers ownership to the forked child.
#[derive(Clone, Copy)]
pub struct ChildEnvp<'a> {
    pointers: &'a [*const u8],
    strings: &'a [ExecString],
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
    pub(super) fn borrowed(strings: &'a [ExecString], pointers: &'a [*const u8]) -> Self {
        Self {
            pointers,
            strings,
        }
    }

    /// Exposes the immutable exec table, including its terminal null, without its owner.
    pub(super) fn pointers(self) -> &'a [*const u8] {
        self.pointers
    }

    /// Iterates raw entries including their trailing NUL without reading through pointers.
    pub(super) fn entries(self) -> impl Iterator<Item = &'a [u8]> + Clone {
        self.strings
            .iter()
            .map(ExecString::as_bytes_with_nul)
    }

    /// Prepares an owned replacement before fork, leaving this snapshot unchanged.
    /// `name` must be a valid environment name; values stop at their first NUL.
    /// An existing variable retains its position; a missing one is appended.
    pub fn with_variable(self, name: &[u8], value: &[u8]) -> PreparedEnvironmentVariant<'static> {
        self.prepare_environment_variant(name, value, MissingVariablePosition::End)
    }

    /// Copies one variable replacement into frozen entries and a pointer table.
    /// Preserves other entries and their order, using `missing_position` only when the exact name is absent.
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
        let capacity = source_count + usize::from(existing.is_none());
        let mut strings = Vec::with_capacity(capacity);

        let mut inserted = false;
        for (index, entry) in source_entries.enumerate() {
            let pointer_name = Self::environment_name(entry);
            if existing == Some(index) {
                strings.push(ExecString::variable(name, value));
                inserted = true;
            } else {
                if !inserted
                    && matches!(missing_position, MissingVariablePosition::Sorted)
                    && pointer_name > name
                {
                    strings.push(ExecString::variable(name, value));
                    inserted = true;
                }
                strings.push(ExecString::new(entry));
            }
        }
        if !inserted {
            strings.push(ExecString::variable(name, value));
        }
        PreparedEnvironmentVariant::Owned(PreparedEnvironment::new(strings))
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
