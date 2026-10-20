//! Parent-side environment snapshots and variants borrowed across fork and exec.
//! These Rust-native preparation tables preserve the child environment contracts of
//! tmux's `job.c` and `spawn.c`; they are not copies of upstream C data structures.

use core::ffi::c_char;
use std::ffi::CStr;
use std::ptr;

use super::child_envp::{ChildEnvp, MissingVariablePosition};
use crate::kernel::environment::{Environment, EnvironmentEntryView};

/// Selects whether a child keeps the base PWD or uses a parent-prepared cwd value.
/// `Set` borrows raw C-string bytes only during preparation, not through exec.
#[derive(Clone, Copy)]
pub enum PwdMode<'a> {
    Preserve,
    Set(&'a CStr),
}

/// Owns exported environment strings and their stable terminal-null exec table.
/// Preparation reserves the complete byte buffer before taking any entry address;
/// the owner remains on the parent stack across fork and is never dropped in the child.
pub struct PreparedEnvironment {
    bytes: Vec<u8>,
    pointers: Vec<*const c_char>,
}

/// Keeps an unchanged base or an owned replacement snapshot alive until child exec.
/// Replacements own their complete storage so chained variants never borrow a moved sibling;
/// both variants expose only immutable child views, not their backing containers.
pub enum PreparedEnvironmentVariant<'a> {
    Borrowed(&'a PreparedEnvironment),
    Owned(PreparedEnvironment),
}

impl PreparedEnvironment {
    /// Takes stable environment storage and its already prepared terminal-null pointer table.
    pub(crate) fn new(bytes: Vec<u8>, pointers: Vec<*const c_char>) -> Self {
        Self {
            bytes,
            pointers,
        }
    }

    /// Prepares raw exported entries in name order without changing the source environment.
    /// Hidden, cleared, empty-name and `=`-containing names are excluded, matching tmux's
    /// child export rules. Both sizing and copying finish in the parent before fork.
    pub fn prepare(environment: &Environment) -> Self {
        let mut byte_count = 0usize;
        let mut entry_count = 0usize;
        for entry in environment.entries() {
            if Self::environment_entry_is_exported(entry) {
                let Some(value) = entry.value() else {
                    continue;
                };
                let name = entry.name();
                byte_count += name.len() + 1 + value.len() + 1;
                entry_count += 1;
            }
        }

        let pointer_count = entry_count + 1;
        let mut bytes = Vec::with_capacity(byte_count);
        let mut pointers = Vec::with_capacity(pointer_count);

        for entry in environment.entries() {
            if Self::environment_entry_is_exported(entry) {
                let Some(value) = entry.value() else {
                    continue;
                };
                let offset = bytes.len();
                bytes.extend_from_slice(entry.name());
                bytes.push(b'=');
                bytes.extend_from_slice(&value);
                bytes.push(0);
                pointers.push(
                    bytes[offset..]
                        .as_ptr()
                        .cast(),
                );
            }
        }

        // The complete byte count was reserved before any pointer was taken;
        // later entries cannot relocate this exec table's backing allocation.
        pointers.push(ptr::null());
        Self {
            bytes,
            pointers,
        }
    }

    /// Borrows the frozen exec table and strings without allocating or changing the owner.
    pub(crate) fn child_view(&self) -> ChildEnvp<'_> {
        ChildEnvp::borrowed(&self.bytes, &self.pointers)
    }

    /// Preserves the exact base storage or prepares a PWD replacement before fork.
    /// Neither choice mutates the base or the current process environment.
    pub fn variant(&self, pwd: PwdMode<'_>) -> PreparedEnvironmentVariant<'_> {
        match pwd {
            PwdMode::Preserve => PreparedEnvironmentVariant::Borrowed(self),
            PwdMode::Set(value) => self.with_pwd(value),
        }
    }

    /// Copies a PWD replacement, retaining its position or inserting a missing PWD in name order.
    /// The base stays unchanged and the replacement no longer borrows `value`.
    pub(crate) fn with_pwd(&self, value: &CStr) -> PreparedEnvironmentVariant<'_> {
        self.child_view()
            .prepare_environment_variant(b"PWD", value.to_bytes(), MissingVariablePosition::Sorted)
    }

    /// Applies tmux's child export filter to one environment entry.
    /// Hidden or cleared entries and names unusable in `name=value` strings are excluded.
    fn environment_entry_is_exported(entry: EnvironmentEntryView) -> bool {
        if entry.is_hidden()
            || entry
                .value()
                .is_none()
        {
            return false;
        }
        let name = entry.name();
        !name.is_empty() && !name.contains(&b'=')
    }
}

impl PreparedEnvironmentVariant<'_> {
    /// Borrows the selected frozen snapshot; owned and borrowed variants allocate nothing here.
    pub fn child_view(&self) -> ChildEnvp<'_> {
        match self {
            Self::Borrowed(environment) => environment.child_view(),
            Self::Owned(environment) => environment.child_view(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::CString;

    use super::{PreparedEnvironment, PwdMode};
    use crate::kernel::environment::Environment;
    use crate::process::test_support::environment_entries;

    /// Given many raw entries, when a larger variant is prepared, then every table keeps its backing stable.
    #[test]
    fn large_environment_variants_keep_all_entries_and_the_base_snapshot() {
        // Given
        let mut environment = Environment::default();
        let value = vec![b'x'; 512];
        for index in 0..64 {
            environment.set(format!("ENTRY_{index:02}").as_bytes(), &value, false);
        }
        environment.set(b"RAW", b"value-\xff", false);
        let prepared = PreparedEnvironment::prepare(&environment);
        let before = environment_entries(prepared.child_view());

        // When
        let pwd = prepared.with_pwd(c"/selected");
        let shell = pwd
            .child_view()
            .with_variable(b"SHELL", b"/raw/\xfe\0ignored");
        let entries = environment_entries(shell.child_view());

        // Then
        assert_eq!(entries.len(), before.len() + 2);
        assert!(
            entries
                .iter()
                .any(|entry| entry == b"PWD=/selected")
        );
        assert_eq!(
            entries
                .last()
                .unwrap(),
            b"SHELL=/raw/\xfe"
        );
        for entry in &before {
            assert!(entries.contains(entry), "missing original entry {entry:?}");
        }
        assert_eq!(environment_entries(prepared.child_view()), before);
    }

    /// Given a prepared base, when preserved, then the exact backing and pointer table are borrowed.
    #[test]
    fn preserving_environment_reuses_the_base_snapshot() {
        // Given
        let mut environment = Environment::default();
        environment.set(b"PWD", b"raw-\xfe", false);
        let prepared = PreparedEnvironment::prepare(&environment);

        // When
        let preserved = prepared.variant(PwdMode::Preserve);

        // Then
        assert_eq!(
            preserved
                .child_view()
                .pointers()
                .as_ptr(),
            prepared
                .child_view()
                .pointers()
                .as_ptr()
        );
        assert_eq!(environment_entries(preserved.child_view()), [b"PWD=raw-\xfe".to_vec()]);
    }

    /// Given PWD prefixes but no PWD, when a raw cwd is selected, then PWD is inserted in name order.
    #[test]
    fn missing_pwd_is_inserted_without_replacing_prefix_names() {
        // Given
        let mut environment = Environment::default();
        for (name, value) in [(b"PW".as_slice(), b"before".as_slice()), (b"PWD-", b"dash"), (b"PX", b"after")] {
            environment.set(name, value, false);
        }
        let prepared = PreparedEnvironment::prepare(&environment);
        let cwd = CString::new(b"/raw/\xff".as_slice()).unwrap();

        // When
        let selected = prepared.variant(PwdMode::Set(&cwd));

        // Then
        assert_eq!(
            environment_entries(selected.child_view()),
            [b"PW=before".to_vec(), b"PWD=/raw/\xff".to_vec(), b"PWD-=dash".to_vec(), b"PX=after".to_vec()]
        );
        assert_eq!(
            environment_entries(prepared.child_view()),
            [b"PW=before".to_vec(), b"PWD-=dash".to_vec(), b"PX=after".to_vec()]
        );
    }

    /// Given an old PWD, when an empty cwd is selected, then only PWD changes and the base stays intact.
    #[test]
    fn empty_pwd_is_exported_without_mutating_the_base() {
        // Given
        let mut environment = Environment::default();
        environment.set(b"PWD", b"old", false);
        environment.set(b"RAW", b"value-\xfe", false);
        let prepared = PreparedEnvironment::prepare(&environment);

        // When
        let selected = prepared.variant(PwdMode::Set(c""));

        // Then
        assert_eq!(environment_entries(selected.child_view()), [b"PWD=".to_vec(), b"RAW=value-\xfe".to_vec()]);
        assert_eq!(
            environment_entries(prepared.child_view()),
            [b"PWD=old".to_vec(), b"RAW=value-\xfe".to_vec()]
        );
    }

    #[test]
    fn replacing_pwd_keeps_raw_environment_bytes_and_leaves_the_base_unchanged() {
        let mut environment = Environment::default();
        environment.set(b"PWD", b"old", false);
        environment.set(b"RAW", b"value-\xfe", false);
        let prepared = PreparedEnvironment::prepare(&environment);
        let selected = prepared.variant(PwdMode::Set(c"/selected"));
        let base_view = prepared.child_view();
        let selected_view = selected.child_view();
        let base_pointers = base_view.pointers();
        let selected_pointers = selected_view.pointers();

        assert_eq!(
            base_view
                .entries()
                .collect::<Vec<_>>()
                .concat(),
            b"PWD=old\0RAW=value-\xfe\0"
        );
        assert_eq!(
            selected_view
                .entries()
                .collect::<Vec<_>>()
                .concat(),
            b"PWD=/selected\0RAW=value-\xfe\0"
        );
        assert!(
            base_pointers
                .last()
                .unwrap()
                .is_null()
        );
        assert!(
            selected_pointers
                .last()
                .unwrap()
                .is_null()
        );
    }
}
