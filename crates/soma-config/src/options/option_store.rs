use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::rc::Rc;

use bstr::BString;
use soma_cell::style::StyleLinks;
use soma_colour::colour::Colour;
use soma_error::error::{ConfigError, Result, ValueError};
use soma_key::key::Key;
use soma_language::cmd_list::CmdList;
use soma_log::log_bytes::LogBytes;
use soma_log::text_diagnostics::LoggedCharacterTable;
use soma_text::c_string::c_string_bytes;
use soma_text::strtonum;
use soma_text::strtonum::StrtonumError;
use soma_text::width::width_table::WidthTable;

use crate::option_monitor::OptionMonitor;
use crate::options::option_def::OptionDef;
use crate::options::option_entry::OptionEntry;
use crate::options::option_name::OptionName;
use crate::options::schema::{OptionKind, OptionScope};
use crate::options::value::array_key::ArrayKey;

/// Text and update rules supplied by option commands and the interactive editor.
/// Borrows the incoming text; an optional inherited number is the snapshot used for flag or choice toggles.
pub struct OptionTextUpdate<'a> {
    /// Incoming option bytes; omitted text requests a toggle for flag or choice options.
    pub value: Option<&'a [u8]>,
    /// Whether string text is appended to the existing value instead of replacing it.
    pub append: bool,
    /// Parent-chain value used for toggles when no local numeric entry exists.
    pub inherited_number: Option<i64>,
}

/// One owned local option tree, mirroring tmux's `struct options`.
/// Boxes preserve entry identity and byte-name ordering. The inherited schema scope governs creation;
/// runtime parent lookup belongs to `OptionOwner`, not to a stored parent pointer here.
pub struct OptionStore {
    /// Ordered by name bytes, the order C's `strcmp` tree listed them in.
    entries: BTreeMap<BString, Box<OptionEntry>>,
    /// The global schema scope this local tree inherits when creating an entry.
    inherits: Option<OptionScope>,
    global: bool,
}

impl OptionStore {
    /// Creates an empty option tree with its inherited schema scope.
    pub fn new(inherits: Option<OptionScope>) -> Self {
        Self {
            entries: BTreeMap::new(),
            inherits,
            global: false,
        }
    }

    /// Creates a global tree whose schema entries reset to defaults instead of disappearing on unset.
    pub(crate) fn new_global() -> Self {
        let mut options = Self::new(None);
        options.global = true;
        options
    }

    /// Entries set directly in this tree, in C `strcmp` name order.
    pub fn entries(&self) -> impl Iterator<Item = &OptionEntry> {
        self.entries
            .values()
            .map(Box::as_ref)
    }

    /// Finds this tree's entry for a byte name, including an accepted old name.
    pub fn get_only(&self, name: &[u8]) -> Option<&OptionEntry> {
        let name = c_string_bytes(name);
        if let Some(entry) = self
            .entries
            .get(name)
        {
            return Some(entry);
        }
        let canonical_name = OptionDef::canonical_name(name);
        if canonical_name == name {
            return None;
        }
        self.entries
            .get(canonical_name)
            .map(Box::as_ref)
    }

    /// Finds this tree's entry mutably, including an accepted old name.
    pub fn get_only_mut(&mut self, name: &[u8]) -> Option<&mut OptionEntry> {
        let name = c_string_bytes(name);
        let canonical_name = OptionDef::canonical_name(name);
        let name = if canonical_name != name
            && self
                .entries
                .contains_key(name)
        {
            name
        } else {
            canonical_name
        };
        self.entries
            .get_mut(name)
            .map(Box::as_mut)
    }

    /// Snapshots the string items set directly on an array option in key order.
    pub fn array_items(&self, name: &[u8]) -> Vec<(ArrayKey, BString)> {
        self.get_only(name)
            .map(OptionEntry::string_array_snapshot)
            .unwrap_or_default()
    }

    /// Snapshots only the values of an array option in key order, for consumers that ignore the keys.
    pub fn array_values(&self, name: &[u8]) -> Vec<BString> {
        self.array_items(name)
            .into_iter()
            .map(|(_, value)| value)
            .collect()
    }

    /// Snapshots the numerically keyed items of an array option in key order; named items are skipped.
    pub fn array_indexed_values(&self, name: &[u8]) -> Vec<(u32, BString)> {
        let mut indexed = Vec::new();
        for (key, value) in self.array_items(name) {
            if let ArrayKey::Index(index) = key {
                indexed.push((index, value));
            }
        }
        indexed
    }

    /// Sets a string from raw bytes, preserving the existing append and cache path.
    /// Port of `options_set_string()`; names and values stop at NUL and every update invalidates style cache.
    /// User options are created as strings; unknown schema names or wrong kinds are fatal.
    pub fn set_string(&mut self, name: &[u8], value: impl AsRef<[u8]>, append: bool) -> &mut OptionEntry {
        let name = c_string_bytes(name);
        let value = c_string_bytes(value.as_ref());
        let existing = self.get_only(name);
        let text = if let Some(existing) = existing.filter(|entry| append && entry.is_string()) {
            existing.appended_string(value)
        } else {
            BString::from(value)
        };
        if existing.is_none() {
            if OptionName::is_user(name) {
                self.insert_entry(name, None);
            } else {
                self.own_entry(name);
            }
        }
        self.get_only_mut(name)
            .expect("the string setter created its entry")
            .set_string(name, text)
    }

    /// Sets a number through the same entry-creation path as the legacy setter.
    /// Port of `options_set_number()`; user names, missing parent definitions and wrong kinds are fatal.
    pub fn set_number(&mut self, name: &[u8], value: i64) -> &mut OptionEntry {
        let name = c_string_bytes(name);
        Self::refuse_user_option(name);
        self.own_entry(name)
            .set_number(name, value)
    }

    /// Inserts a fresh schema entry holding its default value.
    /// Port of `options_default()`; the caller compiles scalar commands before replacing the stored entry.
    pub fn set_default(
        &mut self,
        definition: &'static OptionDef,
        command: Option<Rc<CmdList>>,
    ) -> &mut OptionEntry {
        let name = definition
            .name
            .as_bytes();
        self.insert_entry(name, Some(definition))
            .set_default(command)
    }

    /// Only strings can be user options; setting one to anything else is a bug.
    fn refuse_user_option(name: &[u8]) {
        if OptionName::is_user(name) {
            soma_log::fatalx!("user option {} must be a string", LogBytes::new(name));
        }
    }

    /// Reuses a local schema entry or creates one from the inherited scope's scalar default.
    /// Mirrors `options_parent_table_entry()` and setter creation; missing parent schema is fatal.
    /// Command defaults are left unparsed because the scalar setter will immediately replace them.
    pub(super) fn own_entry(&mut self, name: &[u8]) -> &mut OptionEntry {
        if self
            .get_only(name)
            .is_some()
        {
            return self
                .get_only_mut(name)
                .expect("the existing entry remains in this store");
        }
        let definition = self.parent_definition(name);
        // Scalar setters immediately replace command values; parsing the displaced default would re-enter stores.
        self.insert_entry(name, Some(definition))
            .set_scalar_default(None)
    }

    /// Inserts a fresh entry for `name`, replacing an existing canonical or aliased entry.
    fn insert_entry(&mut self, name: &[u8], definition: Option<&'static OptionDef>) -> &mut OptionEntry {
        let fresh = Box::new(OptionEntry::new(BString::from(name), definition));

        // Step 1: an old name with no entry of its own replaces the entry under its current name.
        let canonical_name = OptionDef::canonical_name(name);
        if canonical_name != name
            && !self
                .entries
                .contains_key(name)
        {
            drop(
                self.entries
                    .remove(canonical_name),
            );
        }

        // Step 2: one tree search replaces an existing entry under `name` or adds the fresh one.
        match self
            .entries
            .entry(BString::from(name))
        {
            Entry::Occupied(mut existing) => {
                drop(existing.insert(fresh));
                existing.into_mut()
            }
            Entry::Vacant(slot) => slot.insert(fresh),
        }
    }

    /// Requires a named schema definition valid for this tree's inherited scope.
    /// Port of `options_parent_table_entry()`; no scope or a mismatched definition is fatal.
    fn parent_definition(&self, name: &[u8]) -> &'static OptionDef {
        let Some(scope) = self.inherits else {
            soma_log::fatalx!("no parent options for {}", LogBytes::new(name));
        };
        let Some(definition) = OptionDef::find(name).filter(|definition| {
            definition
                .scope
                .contains(scope)
        }) else {
            soma_log::fatalx!("{} not in parent options", LogBytes::new(name));
        };
        definition
    }

    /// Returns the entry for `definition`, creating an empty one when absent.
    pub fn entry_or_insert(&mut self, definition: &'static OptionDef) -> &mut OptionEntry {
        let name = definition
            .name
            .as_bytes();
        if self
            .get_only(name)
            .is_none()
        {
            return self.insert_entry(name, Some(definition));
        }
        self.get_only_mut(name)
            .expect("the array entry exists")
    }

    /// Port of `options_remove()`: disposes the value and returns its monitor for explicit release.
    /// Accepts old names; the caller releases the lease after ending the store borrow.
    pub fn remove(&mut self, name: &[u8]) -> Option<OptionMonitor> {
        let name = c_string_bytes(name);
        let mut entry = self
            .entries
            .remove(name)
            .or_else(|| {
                self.entries
                    .remove(OptionDef::canonical_name(name))
            })?;
        let monitor = entry.take_monitor();
        drop(entry);
        monitor
    }

    /// Takes this owner's monitor leases in option-name order before its store is destroyed.
    /// Port of the monitor-release portion of `options_free()`; no registrations are released here.
    pub fn take_monitors(&mut self) -> Vec<OptionMonitor> {
        self.entries
            .values_mut()
            .filter_map(|entry| entry.take_monitor())
            .collect()
    }

    /// Stores a parsed command list in a scalar command option.
    pub fn set_command(&mut self, name: &[u8], value: Rc<CmdList>) -> &mut OptionEntry {
        let name = c_string_bytes(name);
        Self::refuse_user_option(name);
        self.own_entry(name)
            .set_command(name, value)
    }

    /// Unsets an option or one array item, restoring a global schema default when required.
    /// Missing local entries are ignored; invalid array keys or non-array item removal return errors.
    /// A prepared command default avoids parsing while an outer store borrow is active.
    /// Returns the removed or default-replaced entry's lease for release outside the store borrow.
    pub fn unset(
        &mut self,
        name: &[u8],
        key: Option<&[u8]>,
        prepared_default: Option<Rc<CmdList>>,
    ) -> Result<Option<OptionMonitor>> {
        let name = c_string_bytes(name);
        if let Some(key) = key {
            let Some(option) = self.get_only_mut(name) else {
                return Ok(None);
            };
            option.array_unset(key)?;
            return Ok(None);
        }
        let definition = self
            .get_only(name)
            .and_then(OptionEntry::definition);
        let monitor = self.remove(name);
        if self.global
            && let Some(definition) = definition
        {
            self.set_default(definition, prepared_default);
        }
        Ok(monitor)
    }

    /// Parses and stores non-command text according to its definition; rejected strings are rolled back.
    /// Port of `options_from_string()`; reports missing definitions or values and kind-specific parse errors.
    /// Flag and choice updates may toggle an inherited snapshot; only string validation requires rollback.
    ///
    /// # Errors
    /// Rejects absent definitions/values, invalid scalar text and string validation failures.
    ///
    /// # Panics
    /// Panics if the supplied definition disagrees with the numeric option's schema.
    pub fn set_from_text(
        &mut self,
        links: &impl StyleLinks,
        (widths, characters): (&WidthTable, &LoggedCharacterTable),
        definition: Option<&'static OptionDef>,
        name: &[u8],
        update: OptionTextUpdate<'_>,
    ) -> Result<()> {
        // Step 1: normalize C-string inputs and resolve kind before any store mutation.
        let name = c_string_bytes(name);
        let value = update
            .value
            .map(c_string_bytes);
        let kind = match definition {
            Some(definition) => definition.kind,
            None if OptionName::is_user(name) => OptionKind::String,
            None => return Err(ConfigError::OptionDefinitionMissing.into()),
        };
        // Step 2: handle toggles before requiring text, since flags and choices accept an omitted value.
        match (kind, definition) {
            (OptionKind::Flag, _) => return self.set_flag_from_text(name, value, update.inherited_number),
            (OptionKind::Choice, Some(definition)) => {
                return self.set_choice_from_text(definition, name, value, update.inherited_number);
            }
            _ => {}
        }
        let Some(value) = value else {
            return Err(ConfigError::OptionValueEmpty.into());
        };
        // Step 3: parse and commit the selected kind; only strings need post-write validation and rollback.
        match kind {
            OptionKind::String => {
                self.set_string_from_text(links, characters, definition, name, value, update.append)?;
            }
            OptionKind::Number => {
                let definition = definition.expect("only schema options are numbers");
                self.set_number_from_text(definition, name, value)?;
            }
            OptionKind::Key => {
                self.set_key_from_text(widths, characters, name, value)?;
            }
            OptionKind::Colour => {
                let colour = Colour::parse_option(value).map_err(|_| ValueError::ColourOptionInvalid {
                    value: value.into(),
                })?;
                self.set_number(name, colour);
            }
            OptionKind::Flag | OptionKind::Choice => unreachable!("handled above"),
            OptionKind::Command => unreachable!("command text is compiled before committing with set_command"),
        }
        Ok(())
    }

    /// Commits then validates a string as in `options_from_string()`, restoring its prior local value on rejection.
    /// The schema may be absent for user options; style-link side effects remain those of validation.
    ///
    /// # Errors
    /// Propagates schema validation errors after restoring the old string or removing the newly created entry.
    ///
    /// # Panics
    /// Panics if the string setter's created entry is unexpectedly absent during the synchronous update.
    fn set_string_from_text(
        &mut self,
        links: &impl StyleLinks,
        characters: &LoggedCharacterTable,
        definition: Option<&OptionDef>,
        name: &[u8],
        value: &[u8],
        append: bool,
    ) -> Result<()> {
        let old = self
            .get_only(name)
            .map(|entry| entry.to_bytes(characters, None, false));
        let new = self
            .set_string(name, value, append)
            .to_bytes(characters, None, false);
        if let Some(definition) = definition
            && let Err(error) = definition.validate(links, new.as_ref())
        {
            match old {
                Some(old) => {
                    self.set_string(name, old, false);
                }
                None => {
                    let _ = self.remove(name);
                }
            }
            return Err(error);
        }
        Ok(())
    }

    /// Parses the bounded numeric branch of `options_from_string()` before creating or changing an entry.
    /// The caller supplies the already-resolved numeric schema and NUL-truncated input.
    ///
    /// # Errors
    /// Preserves invalid, too-small and too-large diagnostics, including the original value bytes.
    ///
    /// # Panics
    /// Panics if the scalar setter's existing-entry invariant is broken.
    fn set_number_from_text(&mut self, definition: &OptionDef, name: &[u8], value: &[u8]) -> Result<()> {
        let number = strtonum::strtonum(value, i64::from(definition.minimum), i64::from(definition.maximum))
            .map_err(|error| {
                let value = BString::from(value);
                match error {
                    StrtonumError::Invalid => ConfigError::OptionValueInvalid {
                        value,
                    },
                    StrtonumError::TooSmall => ConfigError::OptionValueTooSmall {
                        value,
                    },
                    StrtonumError::TooLarge => ConfigError::OptionValueTooLarge {
                        value,
                    },
                }
            })?;
        self.set_number(name, number);
        Ok(())
    }

    /// Parses the key branch of `options_from_string()` before committing the whole key code as a number.
    /// The supplied name must identify a key option; input has already been truncated at its first NUL.
    ///
    /// # Errors
    /// Rejects missing or UNKNOWN key names with the original value bytes, leaving the store unchanged.
    ///
    /// # Panics
    /// Panics if the scalar setter's existing-entry invariant is broken.
    fn set_key_from_text(
        &mut self,
        widths: &WidthTable,
        characters: &LoggedCharacterTable,
        name: &[u8],
        value: &[u8],
    ) -> Result<()> {
        let key = match Key::from_name(widths, characters, value) {
            Some(key) if key != Key::UNKNOWN => key,
            _ => {
                return Err(ValueError::KeyOptionInvalid {
                    value: value.into(),
                }
                .into());
            }
        };
        // The parsed key's bits fit in i64; C stored them as a long long.
        self.set_number(name, key.bits() as i64);
        Ok(())
    }

    /// Parses on/off spellings or toggles the current numeric value for missing or empty text.
    /// Port of `options_from_string_flag()`; invalid text returns `OptionFlagInvalid` before storage.
    fn set_flag_from_text(
        &mut self,
        name: &[u8],
        value: Option<&[u8]>,
        inherited_number: Option<i64>,
    ) -> Result<()> {
        let flag = match value {
            None | Some(b"") => self.current_number(name, inherited_number) == 0,
            Some(text)
                if text == b"1" || text.eq_ignore_ascii_case(b"on") || text.eq_ignore_ascii_case(b"yes") =>
            {
                true
            }
            Some(text)
                if text == b"0" || text.eq_ignore_ascii_case(b"off") || text.eq_ignore_ascii_case(b"no") =>
            {
                false
            }
            Some(text) => {
                return Err(ConfigError::OptionFlagInvalid {
                    value: text.into(),
                }
                .into());
            }
        };
        self.set_number(name, i64::from(flag));
        Ok(())
    }

    /// Resolves a choice name or applies tmux's missing-value toggle to the current numeric choice.
    /// Port of `options_from_string_choice()`; an unknown explicit choice fails before mutation.
    fn set_choice_from_text(
        &mut self,
        definition: &OptionDef,
        name: &[u8],
        value: Option<&[u8]>,
        inherited_number: Option<i64>,
    ) -> Result<()> {
        let choice = match value {
            None => {
                // C narrows the stored long long to int before toggling a choice.
                let current = self.current_number(name, inherited_number) as i32;
                if current < 2 { i32::from(current == 0) } else { current }
            }
            Some(value) => definition.choice_index(value)? as i32,
        };
        self.set_number(name, i64::from(choice));
        Ok(())
    }

    /// Selects a supplied inherited snapshot, then local numeric value, then schema default for toggling.
    /// The option must have a numeric schema; an incompatible stored kind is fatal.
    fn current_number(&self, name: &[u8], inherited_number: Option<i64>) -> i64 {
        if let Some(number) = inherited_number {
            return number;
        }
        if let Some(entry) = self.get_only(name) {
            return entry.required_number(name);
        }
        OptionDef::find(name)
            .expect("number option has a current value")
            .default_number
    }
}

/// Returns the first `command-alias` mapping in the supplied canonical array-key order.
pub fn command_alias(aliases: Vec<(ArrayKey, BString)>, name: &[u8]) -> Option<BString> {
    for (_, text) in aliases {
        if let Some(equals) = text
            .iter()
            .position(|&byte| byte == b'=')
            && &text[..equals] == name
        {
            return Some(BString::from(&text[equals + 1..]));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use soma_error::error::Message;
    use soma_slots::slot_map::SlotMap;

    use super::*;
    use crate::test_fixtures::empty_option;

    #[test]
    fn owner_monitors_are_taken_once_in_option_name_order() {
        use soma_id::model_key::HookMonitorKey;
        let mut store = OptionStore::new(None);
        let mut monitors = SlotMap::<HookMonitorKey, _>::new();
        let first = monitors.insert(());
        let second = monitors.insert(());
        store
            .set_string(b"@z", b"last", false)
            .set_monitor(OptionMonitor::new(second));
        store
            .set_string(b"@a", b"first", false)
            .set_monitor(OptionMonitor::new(first));
        let monitors = store.take_monitors();
        let keys: Vec<_> = monitors
            .iter()
            .map(OptionMonitor::key)
            .collect();
        assert_eq!(keys, [first, second]);
        assert!(
            store
                .take_monitors()
                .is_empty()
        );
        let entry = store
            .get_only(b"@a")
            .unwrap();
        assert_eq!(entry.to_bytes(&LoggedCharacterTable::default(), None, false), b"first");
    }

    #[test]
    fn global_default_reset_returns_the_replaced_entries_monitor() {
        use soma_id::model_key::HookMonitorKey;
        let mut store = OptionStore::new_global();
        let definition = OptionDef::find(b"status-left").unwrap();
        let key = SlotMap::<HookMonitorKey, _>::new().insert(());
        store
            .set_default(definition, None)
            .set_monitor(OptionMonitor::new(key));
        store.set_string(b"status-left", b"override", false);
        let monitor = store
            .unset(b"status-left", None, None)
            .unwrap()
            .unwrap();
        assert_eq!(monitor.key(), key);
        let entry = store
            .get_only(b"status-left")
            .unwrap();
        assert!(
            entry
                .monitor()
                .is_none()
        );
        assert!(
            store
                .take_monitors()
                .is_empty()
        );
    }

    mod entry_updates {
        use super::*;

        /// Given an array default, when cleared for replacement, then only explicitly assigned raw items remain.
        #[test]
        fn defaulted_arrays_can_be_replaced_without_retaining_default_items() {
            // Given
            let characters = LoggedCharacterTable::default();
            let definition = OptionDef::find(b"update-environment").unwrap();
            let mut options = OptionStore::new(None);
            let entry = options.set_default(definition, None);
            assert!(
                entry
                    .array_items()
                    .count()
                    > 0
            );

            // When
            entry.array_clear();
            entry
                .array_set(b"0", b"RAW_\xff", false)
                .unwrap();

            // Then
            assert_eq!(
                entry
                    .array_items()
                    .count(),
                1
            );
            assert_eq!(entry.to_bytes(&characters, None, false), b"RAW_\xff");
        }

        /// Given an existing schema string, when appended, then its separator and address are preserved.
        #[test]
        fn appending_preserves_entry_identity_and_raw_bytes_with_the_schema_separator() {
            use std::ptr;
            // Given
            let characters = LoggedCharacterTable::default();
            let definition = Box::leak(Box::new(OptionDef {
                name: "test-separated-string",
                separator: Some(":"),
                default_string: Some(""),
                ..OptionDef::UNSPECIFIED
            }));
            let mut options = OptionStore::new(None);
            empty_option(&mut options, definition);
            let entry = options.set_string(b"test-separated-string", b"first-\xff\0ignored", false);
            let original = ptr::from_ref(entry);

            // When
            let entry = options.set_string(b"test-separated-string", b"tail-\xfe\0ignored", true);

            // Then
            assert!(ptr::eq(original, entry), "append replaced the entry");
            assert_eq!(
                entry.to_bytes(&characters, None, false),
                b"first-\xff:tail-\xfe",
                "append bytes changed"
            );
            assert!(
                ptr::eq(
                    entry
                        .definition()
                        .unwrap(),
                    definition
                ),
                "append replaced the schema"
            );
        }
    }

    mod defaults_and_errors {
        use soma_log::text_diagnostics::LoggedCharacterTable;

        use super::*;

        /// Given raw user-option bytes, when text is appended, then NUL suffixes are ignored without UTF-8 loss.
        #[test]
        fn text_updates_keep_raw_bytes_and_append_to_the_existing_value() {
            use crate::test_fixtures::NoStyleLinks;
            // Given
            let characters = LoggedCharacterTable::default();
            let links = NoStyleLinks;
            let widths = WidthTable::default();
            let mut options = OptionStore::new(None);
            options.set_string(b"@raw", b"before-", false);

            // When
            options
                .set_from_text(
                    &links,
                    (&widths, &characters),
                    None,
                    b"@raw\0ignored",
                    OptionTextUpdate {
                        value: Some(b"\xff\0hidden"),
                        append: true,
                        inherited_number: None,
                    },
                )
                .expect("raw user-option update succeeds");

            // Then
            assert_eq!(
                options
                    .get_only(b"@raw")
                    .unwrap()
                    .to_bytes(&characters, None, false),
                b"before-\xff",
                "appended option bytes",
            );
        }

        /// Given an inherited flag, when no text is provided, then the local value toggles that inherited number.
        #[test]
        fn omitted_flag_text_toggles_the_inherited_value() {
            use crate::test_fixtures::NoStyleLinks;
            // Given
            let characters = LoggedCharacterTable::default();
            let links = NoStyleLinks;
            let widths = WidthTable::default();
            let definition = OptionDef::find(b"status").expect("status schema");
            for (inherited, expected) in [(0, b"on".as_slice()), (1, b"off".as_slice())] {
                let mut options = OptionStore::new(Some(OptionScope::SESSION));

                // When
                options
                    .set_from_text(
                        &links,
                        (&widths, &characters),
                        Some(definition),
                        b"status",
                        OptionTextUpdate {
                            value: None,
                            append: false,
                            inherited_number: Some(inherited),
                        },
                    )
                    .expect("inherited flag update succeeds");

                // Then
                assert_eq!(
                    options
                        .get_only(b"status")
                        .unwrap()
                        .to_bytes(&characters, None, false),
                    expected,
                    "inherited {inherited}"
                );
            }
        }

        /// Given a modified scalar and array, when defaulted again, then their schema values replace them.
        #[test]
        fn defaults_replace_scalar_values_and_array_items() {
            // Given
            let characters = LoggedCharacterTable::default();
            let mut options = OptionStore::new(Some(OptionScope::SESSION));
            let scalar = OptionDef::find(b"status-left").expect("status-left schema");
            let array = OptionDef::find(b"update-environment").expect("update-environment schema");
            options.set_string(b"status-left", b"changed", false);
            options
                .set_default(array, None)
                .array_set(b"99", b"extra", false)
                .unwrap();

            // When
            options.set_default(scalar, None);
            let entry = options.set_default(array, None);

            // Then
            assert_eq!(entry.to_bytes(&characters, None, false), array.default_text(), "array defaults");
            assert!(
                entry
                    .array_item_at(99)
                    .is_none(),
                "reset retained an extra item"
            );
            assert_eq!(
                options
                    .get_only(b"status-left")
                    .unwrap()
                    .to_bytes(&characters, None, false),
                scalar.default_text(),
                "scalar default"
            );
        }

        /// Given invalid text, when parsed, then errors preserve their exact bytes and rejected values stay unset.
        #[test]
        fn rejected_values_keep_error_text_and_do_not_create_entries() {
            use crate::test_fixtures::NoStyleLinks;
            // Given
            let characters = LoggedCharacterTable::default();
            let links = NoStyleLinks;
            let widths = WidthTable::default();
            let mut options = OptionStore::new(Some(OptionScope::SESSION));
            type RejectedText<'a> = (&'a [u8], Option<&'a [u8]>, &'a [u8]);
            let cases: [RejectedText<'_>; 5] = [
                (b"missing", Some(b"x"), b"bad option name"),
                (b"status-left", None, b"empty value"),
                (b"base-index", Some(b"-1"), b"value is too small: -1"),
                (b"base-index", Some(b"\xff"), b"value is invalid: \xff"),
                (b"status", Some(b"sometimes"), b"unknown value: sometimes"),
            ];
            for (name, value, expected) in cases {
                // When
                let error = options
                    .set_from_text(
                        &links,
                        (&widths, &characters),
                        OptionDef::find(name),
                        name,
                        OptionTextUpdate {
                            value,
                            append: false,
                            inherited_number: None,
                        },
                    )
                    .expect_err("invalid option text was accepted");

                // Then
                assert_eq!(error.message(), expected, "option {name:?}");
                assert!(
                    options
                        .get_only(name)
                        .is_none(),
                    "rejected option {name:?} was inserted"
                );
            }
        }

        /// Given byte names inserted out of order, when listed, then names and non-UTF-8 values keep C ordering.
        #[test]
        fn entries_sort_by_name_and_preserve_non_utf8_values() {
            // Given
            let mut options = OptionStore::new(None);
            options.set_string(b"@\xff", b"\xfe\0ignored", false);
            options.set_string(b"@z", b"last-ascii", false);
            options.set_string(b"@a", b"first", false);

            // When
            let values: Vec<_> = options
                .entries()
                .map(|entry| {
                    (BString::from(entry.name()), entry.to_bytes(&LoggedCharacterTable::default(), None, false))
                })
                .collect();

            // Then
            assert_eq!(
                values,
                [
                    (BString::from("@a"), BString::from("first")),
                    (BString::from("@z"), BString::from("last-ascii")),
                    (BString::from(b"@\xff".as_slice()), BString::from(b"\xfe".as_slice())),
                ],
                "ordered byte entries {values:?}"
            );
        }
    }

    mod byte_api {
        use soma_cell::style::Style;

        use super::super::*;
        use crate::config_globals::ConfigGlobals;
        use crate::options::schema::OptionFlags;
        use crate::options::value::option_value::OptionValue;

        fn store(inherits: Option<OptionScope>) -> OptionStore {
            OptionStore {
                entries: BTreeMap::new(),
                inherits,
                global: false,
            }
        }

        fn add_definition(options: &mut OptionStore, definition: OptionDef) -> &mut OptionEntry {
            let definition = Box::leak(Box::new(definition));
            options.insert_entry(
                definition
                    .name
                    .as_bytes(),
                Some(definition),
            )
        }

        fn bytes(value: &BString) -> &[u8] {
            value.as_ref()
        }

        /// Given entries under a current name and its old name, when either name is inserted, then an old
        /// name with no entry replaces the current-name entry, and a present name is replaced in place.
        #[test]
        fn insert_entry_replaces_the_own_or_current_name_entry() {
            let characters = LoggedCharacterTable::default();
            let definition = OptionDef::find(b"cursor-colour").expect("cursor-colour is a schema option");
            let entries = |options: &OptionStore| {
                options
                    .entries()
                    .map(|entry| {
                        let value = entry.to_bytes(&characters, None, false);
                        (BString::from(entry.name()), value)
                    })
                    .collect::<Vec<_>>()
            };
            let pair = |name: &str, value: &str| (BString::from(name), BString::from(value));
            let mut options = store(None);
            options
                .insert_entry(b"cursor-colour", Some(definition))
                .set_string(b"cursor-colour", BString::from("red"));

            options
                .insert_entry(b"cursor-color", Some(definition))
                .set_string(b"cursor-color", BString::from("green"));
            assert_eq!(entries(&options), [pair("cursor-color", "green")]);

            options
                .insert_entry(b"cursor-colour", Some(definition))
                .set_string(b"cursor-colour", BString::from("blue"));
            assert_eq!(entries(&options), [pair("cursor-color", "green"), pair("cursor-colour", "blue")]);

            options.insert_entry(b"cursor-color", Some(definition));
            assert_eq!(entries(&options), [pair("cursor-color", ""), pair("cursor-colour", "blue")]);
        }

        #[test]
        fn methods_preserve_byte_names_values_parent_lookup_and_item_ownership() {
            let characters = LoggedCharacterTable::default();
            let globals = ConfigGlobals::new();
            let mut options = store(None);
            let raw_name = [b'@', 0xff, b'n', 0, b'x'];
            let entry = options.set_string(&raw_name, [0xfe, b'v', 0, b'x'], false);
            assert_eq!(entry.name(), &[b'@', 0xff, b'n']);
            assert_eq!(bytes(&entry.to_bytes(&characters, None, false)), &[0xfe, b'v']);
            let initial_name = BString::from(entry.name());
            let initial_value = entry.to_bytes(&characters, None, false);
            assert_eq!(
                options
                    .get_only(&raw_name)
                    .map(|entry| (BString::from(entry.name()), entry.to_bytes(&characters, None, false))),
                Some((initial_name, initial_value))
            );
            assert!(
                options
                    .get_only(b"@missing")
                    .is_none()
            );
            assert!(
                options
                    .get_only(b"")
                    .is_none()
            );

            options
                .get_only_mut(&raw_name)
                .expect("raw option is present")
                .cache_style(Style::default());
            options.set_string(&raw_name, b"tail", true);
            let entry = options
                .get_only(&raw_name)
                .expect("raw option is still present");
            assert_eq!(bytes(&entry.to_bytes(&characters, None, false)), &[0xfe, b'v', b't', b'a', b'i', b'l']);
            assert!(
                entry
                    .cached_style()
                    .is_none(),
                "the shared setter path must invalidate the style cache"
            );
            options.set_string(b"@empty", b"", false);
            assert_eq!(
                options
                    .get_only(b"@empty")
                    .expect("empty option is present")
                    .to_bytes(&characters, None, false),
                b""
            );

            {
                let mut parent = globals
                    .global_window_options()
                    .borrow_mut();
                parent.set_string(b"@parent", b"inherited", false);
                add_definition(
                    &mut parent,
                    OptionDef {
                        name: "test-number",
                        kind: OptionKind::Number,
                        ..OptionDef::UNSPECIFIED
                    },
                );
                parent.set_number(b"test-number\0ignored", -42);
                add_definition(
                    &mut parent,
                    OptionDef {
                        name: "test-command",
                        kind: OptionKind::Command,
                        ..OptionDef::UNSPECIFIED
                    },
                );
            }
            let parent = globals
                .global_window_options()
                .borrow();
            assert_eq!(
                parent
                    .get_only(b"@parent")
                    .unwrap()
                    .required_string(b"@parent"),
                b"inherited".as_slice()
            );
            assert_eq!(
                parent
                    .get_only(b"test-number")
                    .unwrap()
                    .required_number(b"test-number"),
                -42
            );
            assert!(
                parent
                    .get_only(b"test-command")
                    .unwrap()
                    .required_command(b"test-command")
                    .is_none()
            );
            {
                let entry = parent.get_only(b"test-number");
                let entry = entry.expect("number entry is present");
                assert_eq!(entry.name(), b"test-number");
                assert_eq!(entry.required_number(b"test-number"), -42);
            }
            {
                let entry = parent.get_only(b"test-command");
                let entry = entry.expect("command entry is present");
                assert_eq!(entry.name(), b"test-command");
                assert!(
                    entry
                        .required_command(b"test-command")
                        .is_none()
                );
            }

            let array = add_definition(
                &mut options,
                OptionDef {
                    name: "test-array",
                    flags: OptionFlags::ARRAY,
                    ..OptionDef::UNSPECIFIED
                },
            );
            let raw_key = [0xff, b'k'];
            let raw_value = [0xfe, b'v'];
            array
                .array_set(&raw_key, &raw_value, false)
                .expect("raw array item");
            array
                .array_set(b"0", b"zero", false)
                .expect("indexed array item");
            array
                .array_set(b"empty", b"", false)
                .expect("empty array value");

            let snapshot = options.array_items(b"test-array");
            assert!(matches!(snapshot[0].0, ArrayKey::Index(0)));
            assert_eq!(snapshot[0].1, b"zero");
            assert_eq!(snapshot[1].1, b"");
            assert_eq!(snapshot[2].1, [0xfe, b'v']);
            assert!(
                options
                    .array_items(b"missing")
                    .is_empty()
            );

            let array = options
                .get_only_mut(b"test-array")
                .expect("array entry is present");
            let item = array.array_item(&[0xff, b'k', 0, b'x']);
            let item = item.expect("raw array item");
            let owned_key = item.key();
            let owned_value = item.string();
            assert_eq!(bytes(&owned_key), &[0xff, b'k']);
            assert_eq!(bytes(&owned_value), &[0xfe, b'v']);
            let indexed_item = array
                .array_item_at(0)
                .expect("indexed item");
            let numeric_key_item = array
                .array_item(b"0")
                .expect("numeric key item");
            assert_eq!(indexed_item.key(), numeric_key_item.key());
            assert_eq!(indexed_item.string(), numeric_key_item.string());
            let empty_item = array.array_item(b"empty");
            assert!(
                bytes(
                    &empty_item
                        .expect("empty item")
                        .string()
                )
                .is_empty()
            );
            assert!(
                array
                    .array_item(b"")
                    .is_none()
            );
            assert!(
                array
                    .array_item(b"missing")
                    .is_none()
            );
            assert!(
                array
                    .array_item_at(1)
                    .is_none()
            );
            array
                .array_set(&raw_key, b"changed", false)
                .expect("replace raw array item");
            assert_eq!(bytes(&owned_key), &[0xff, b'k']);
            assert_eq!(bytes(&owned_value), &[0xfe, b'v']);

            let number_array = add_definition(
                &mut options,
                OptionDef {
                    name: "number-array",
                    kind: OptionKind::Colour,
                    flags: OptionFlags::ARRAY,
                    ..OptionDef::UNSPECIFIED
                },
            );
            number_array.store_item(ArrayKey::Index(0), OptionValue::Number(7));
            let number_item = number_array.array_item_at(0);
            assert_eq!(
                number_item
                    .expect("number item")
                    .number(),
                7
            );

            let command_array = add_definition(
                &mut options,
                OptionDef {
                    name: "command-array",
                    kind: OptionKind::Command,
                    flags: OptionFlags::ARRAY,
                    ..OptionDef::UNSPECIFIED
                },
            );
            command_array.store_item(ArrayKey::Index(0), OptionValue::Command(None));
            let command_item = command_array.array_item_at(0);
            assert!(
                command_item
                    .expect("command item")
                    .command()
                    .is_none()
            );
        }
    }
}
