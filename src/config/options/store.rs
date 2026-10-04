use super::entry::OptionEntry;
use super::name::OptionName;
use super::value::ArrayKey;
use crate::app::core::CoreState;
use crate::app::log::LogBytes;
use crate::command::cmd::CmdList;
use crate::config::key_string::Key;
use crate::config::options::{OptionDef, OptionKind, OptionScope};
use crate::error::{ConfigError, KernelError, Result};
use crate::platform::bytes::c_string_bytes;
use crate::platform::compat::strtonum::{StrtonumError, strtonum};
use crate::terminal::colour::Colour;
use crate::terminal::style::StyleHyperlinkStore;
use bstr::BString;
use std::collections::BTreeMap;
use std::rc::Rc;

/// Text and update rules supplied by option commands and the interactive editor.
pub(crate) struct OptionTextUpdate<'a> {
    pub value: Option<&'a [u8]>,
    pub append: bool,
    pub inherited_number: Option<i64>,
}

/// One option tree: the options set at one scope, and the scope a name that is
/// not set here is looked up in.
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
    pub(crate) fn array_items(&self, name: &[u8]) -> Vec<(ArrayKey, BString)> {
        self.get_only(name)
            .map(OptionEntry::string_array_snapshot)
            .unwrap_or_default()
    }

    /// Sets a string from raw bytes, preserving the existing append and cache path.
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
    pub fn set_number(&mut self, name: &[u8], value: i64) -> &mut OptionEntry {
        let name = c_string_bytes(name);
        Self::refuse_user_option(name);
        self.own_entry(name)
            .set_number(name, value)
    }

    /// Inserts a fresh schema entry holding its default value.
    pub fn set_default(&mut self, core: &CoreState, definition: &'static OptionDef) -> &mut OptionEntry {
        let command = definition.default_command(core);
        self.set_default_prepared(core, definition, command)
    }

    /// Inserts a default after any reentrant parsing has completed.
    pub(crate) fn set_default_prepared(
        &mut self,
        core: &CoreState,
        definition: &'static OptionDef,
        command: Option<Rc<CmdList>>,
    ) -> &mut OptionEntry {
        let name = definition
            .name
            .as_bytes();
        self.insert_entry(name, Some(definition))
            .set_default(core, command)
    }

    /// Only strings can be user options; setting one to anything else is a bug.
    fn refuse_user_option(name: &[u8]) {
        if OptionName::is_user(name) {
            crate::fatalx!("user option {} must be a string", LogBytes(name));
        }
    }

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
        if self
            .entries
            .remove(name)
            .is_none()
        {
            drop(
                self.entries
                    .remove(OptionDef::canonical_name(name)),
            );
        }
        let name = BString::from(name);
        self.entries
            .entry(name.clone())
            .or_insert_with(|| Box::new(OptionEntry::new(name, definition)))
    }

    fn parent_definition(&self, name: &[u8]) -> &'static OptionDef {
        let Some(scope) = self.inherits else {
            crate::fatalx!("no parent options for {}", LogBytes(name));
        };
        let Some(definition) = OptionDef::find(name).filter(|definition| {
            definition
                .scope
                .contains(scope)
        }) else {
            crate::fatalx!("{} not in parent options", LogBytes(name));
        };
        definition
    }

    /// Returns the entry for `definition`, creating an empty one when absent.
    pub(crate) fn entry_or_insert(&mut self, definition: &'static OptionDef) -> &mut OptionEntry {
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

    /// Removes this tree's entry for `name`, including an accepted old name.
    pub fn remove(&mut self, name: &[u8]) {
        let name = c_string_bytes(name);
        if self
            .entries
            .remove(name)
            .is_none()
        {
            let canonical_name = OptionDef::canonical_name(name);
            if canonical_name != name {
                drop(
                    self.entries
                        .remove(canonical_name),
                );
            }
        }
    }

    /// Stores a parsed command list in a scalar command option.
    pub fn set_command(&mut self, name: &[u8], value: Rc<CmdList>) -> &mut OptionEntry {
        let name = c_string_bytes(name);
        Self::refuse_user_option(name);
        self.own_entry(name)
            .set_command(name, value)
    }

    /// Unsets an option or one array item, restoring a global schema default when required.
    pub(crate) fn unset(
        &mut self,
        core: &CoreState,
        name: &[u8],
        key: Option<&[u8]>,
        prepared_default: Option<Option<Rc<CmdList>>>,
    ) -> Result<()> {
        let name = c_string_bytes(name);
        if let Some(key) = key {
            let Some(option) = self.get_only_mut(name) else {
                return Ok(());
            };
            return option.array_unset(key);
        }
        let definition = self
            .get_only(name)
            .and_then(OptionEntry::definition);
        if self.global
            && let Some(definition) = definition
        {
            let command = prepared_default.unwrap_or_else(|| definition.default_command(core));
            self.set_default_prepared(core, definition, command);
        } else {
            self.remove(name);
        }
        Ok(())
    }

    /// Parses and stores text according to an option definition; rejected strings are rolled back.
    pub(crate) fn set_from_text(
        &mut self,
        core: &CoreState,
        links: &StyleHyperlinkStore,
        definition: Option<&'static OptionDef>,
        name: &[u8],
        update: OptionTextUpdate<'_>,
    ) -> Result<()> {
        let name = c_string_bytes(name);
        let value = update
            .value
            .map(c_string_bytes);
        let kind = match definition {
            Some(definition) => definition.kind,
            None if OptionName::is_user(name) => OptionKind::String,
            None => return Err(ConfigError::OptionDefinitionMissing.into()),
        };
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
        if matches!(kind, OptionKind::Command) {
            let command = CmdList::parse(core, value, None)?;
            self.set_command(name, command);
            return Ok(());
        }
        match kind {
            OptionKind::String => {
                let old = self
                    .get_only(name)
                    .map(|entry| entry.to_bytes(core.utf8(), None, false));
                let new = self
                    .set_string(name, value, update.append)
                    .to_bytes(core.utf8(), None, false);
                if let Some(definition) = definition
                    && let Err(error) = definition.validate(links, new.as_ref())
                {
                    match old {
                        Some(old) => {
                            self.set_string(name, old, false);
                        }
                        None => self.remove(name),
                    }
                    return Err(error);
                }
            }
            OptionKind::Number => {
                let definition = definition.expect("only schema options are numbers");
                let number = strtonum(value, i64::from(definition.minimum), i64::from(definition.maximum))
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
            }
            OptionKind::Key => {
                let key = match Key::from_name(core.utf8(), value) {
                    Some(key) if key != Key::UNKNOWN => key,
                    _ => {
                        return Err(KernelError::KeyOptionInvalid {
                            value: value.into(),
                        }
                        .into());
                    }
                };
                // The parsed key's bits fit in i64; C stored them as a long long.
                self.set_number(name, key.bits() as i64);
            }
            OptionKind::Colour => {
                let colour = Colour::parse_option(value).map_err(|_| KernelError::ColourOptionInvalid {
                    value: value.into(),
                })?;
                self.set_number(name, colour);
            }
            OptionKind::Flag | OptionKind::Choice | OptionKind::Command => unreachable!("handled above"),
        }
        Ok(())
    }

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

#[cfg(test)]
pub(crate) mod test_support {
    use super::{CoreState, OptionDef, OptionEntry, OptionStore};

    /// Creates an entry through the default path, then clears array defaults before assigning fixture items.
    pub(crate) fn empty_option<'a>(
        options: &'a mut OptionStore,
        definition: &'static OptionDef,
    ) -> &'a mut OptionEntry {
        let entry = options.set_default_prepared(&CoreState::new(), definition, None);
        entry.array_clear();
        entry
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::empty_option;
    use super::*;
    use crate::error::Message;

    mod entry_updates {
        use super::*;
        use crate::config::options::OptionOwner;

        /// Given an array default, when cleared for replacement, then only explicitly assigned raw items remain.
        #[test]
        fn defaulted_arrays_can_be_replaced_without_retaining_default_items() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let definition = OptionDef::find(b"update-environment").unwrap();
            let mut options = OptionStore::new(None);
            let entry = options.set_default(&core, definition);
            assert!(
                entry
                    .array_items()
                    .count()
                    > 0
            );

            // When
            entry.array_clear();
            entry
                .array_set(&core, b"0", b"RAW_\xff", false)
                .unwrap();

            // Then
            assert_eq!(
                entry
                    .array_items()
                    .count(),
                1
            );
            assert_eq!(entry.to_bytes(core.utf8(), None, false), b"RAW_\xff");
        }

        /// Given an existing schema string, when appended, then its separator and address are preserved.
        #[test]
        fn appending_preserves_entry_identity_and_raw_bytes_with_the_schema_separator() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let definition = Box::leak(Box::new(OptionDef {
                name: "test-separated-string",
                separator: Some(":"),
                default_string: Some(""),
                ..OptionDef::UNSPECIFIED
            }));
            let mut options = OptionStore::new(None);
            empty_option(&mut options, definition);
            let entry = options.set_string(b"test-separated-string", b"first-\xff\0ignored", false);
            let original = std::ptr::from_ref(entry);

            // When
            let entry = options.set_string(b"test-separated-string", b"tail-\xfe\0ignored", true);

            // Then
            assert!(std::ptr::eq(original, entry), "append replaced the entry");
            assert_eq!(
                entry.to_bytes(core.utf8(), None, false),
                b"first-\xff:tail-\xfe",
                "append bytes changed"
            );
            assert!(
                std::ptr::eq(
                    entry
                        .definition()
                        .unwrap(),
                    definition
                ),
                "append replaced the schema"
            );
        }

        /// Given a cached style, when appended or replaced, then the next read parses the new value.
        #[test]
        fn append_and_replace_invalidate_the_style_cache() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let definition = OptionDef::find(b"window-status-style").unwrap();
            let mut options = core
                .global_window_options()
                .borrow_mut();
            options.set_default(&core, definition);
            options.set_string(b"window-status-style", b"fg=red", false);
            drop(options);
            let view = core.options(OptionOwner::GlobalWindow);
            let first = view
                .style(b"window-status-style", None)
                .unwrap();

            // When
            core.global_window_options()
                .borrow_mut()
                .set_string(b"window-status-style", b"bg=blue", true);
            let appended = view
                .style(b"window-status-style", None)
                .unwrap();
            core.global_window_options()
                .borrow_mut()
                .set_string(b"window-status-style", b"fg=green", false);
            let replaced = view
                .style(b"window-status-style", None)
                .unwrap();

            // Then
            core.with_style_hyperlinks(|links| {
                assert_ne!(first.to_bytes(links), appended.to_bytes(links), "append retained the old cache");
                assert_ne!(
                    appended.to_bytes(links),
                    replaced.to_bytes(links),
                    "replacement retained the old cache"
                );
            });
        }
    }

    mod defaults_and_errors {
        use super::*;
        use crate::app::server::tests::message::global_options_guard;

        /// Given raw user-option bytes, when text is appended, then NUL suffixes are ignored without UTF-8 loss.
        #[test]
        fn text_updates_keep_raw_bytes_and_append_to_the_existing_value() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let mut options = OptionStore::new(None);
            options.set_string(b"@raw", b"before-", false);

            // When
            core.with_style_hyperlinks(|links| {
                options.set_from_text(
                    &core,
                    links,
                    None,
                    b"@raw\0ignored",
                    OptionTextUpdate {
                        value: Some(b"\xff\0hidden"),
                        append: true,
                        inherited_number: None,
                    },
                )
            })
            .expect("raw user-option update succeeds");

            // Then
            assert_eq!(
                options
                    .get_only(b"@raw")
                    .unwrap()
                    .to_bytes(core.utf8(), None, false),
                b"before-\xff",
                "appended option bytes",
            );
        }

        /// Given an inherited flag, when no text is provided, then the local value toggles that inherited number.
        #[test]
        fn omitted_flag_text_toggles_the_inherited_value() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let definition = OptionDef::find(b"status").expect("status schema");
            for (inherited, expected) in [(0, b"on".as_slice()), (1, b"off".as_slice())] {
                let mut options = OptionStore::new(Some(OptionScope::SESSION));

                // When
                core.with_style_hyperlinks(|links| {
                    options.set_from_text(
                        &core,
                        links,
                        Some(definition),
                        b"status",
                        OptionTextUpdate {
                            value: None,
                            append: false,
                            inherited_number: Some(inherited),
                        },
                    )
                })
                .expect("inherited flag update succeeds");

                // Then
                assert_eq!(
                    options
                        .get_only(b"status")
                        .unwrap()
                        .to_bytes(core.utf8(), None, false),
                    expected,
                    "inherited {inherited}"
                );
            }
        }

        /// Given a command option, when command text is stored, then it is parsed and
        /// prints back as the same command bytes.
        #[test]
        fn command_text_is_parsed_into_a_command_option() {
            // Given
            let core = crate::app::core::test_support::test_core();
            core.global_options()
                .borrow_mut()
                .set_default(&core, OptionDef::find(b"command-alias").unwrap());
            let definition = OptionDef::find(b"default-client-command").unwrap();
            let mut options = OptionStore::new(None);
            empty_option(&mut options, definition);

            // When
            let result = core.with_style_hyperlinks(|links| {
                options.set_from_text(
                    &core,
                    links,
                    Some(definition),
                    b"default-client-command",
                    OptionTextUpdate {
                        value: Some(b"new-session"),
                        append: false,
                        inherited_number: None,
                    },
                )
            });

            // Then
            assert!(result.is_ok(), "{result:?}");
            let command = options
                .get_only(b"default-client-command")
                .unwrap()
                .to_bytes(core.utf8(), None, false);
            assert_eq!(command, b"new-session", "{command:?}");
        }

        /// Given a modified scalar and array, when defaulted again, then their schema values replace them.
        #[test]
        fn defaults_replace_scalar_values_and_array_items() {
            // Given
            let _guard = global_options_guard();
            let _core = crate::app::core::test_support::test_core();
            let mut options = OptionStore::new(Some(OptionScope::SESSION));
            let scalar = OptionDef::find(b"status-left").expect("status-left schema");
            let array = OptionDef::find(b"update-environment").expect("update-environment schema");
            options.set_string(b"status-left", b"changed", false);
            options
                .set_default(&_core, array)
                .array_set(&_core, b"99", b"extra", false)
                .unwrap();

            // When
            options.set_default(&_core, scalar);
            let entry = options.set_default(&_core, array);

            // Then
            assert_eq!(entry.to_bytes(_core.utf8(), None, false), array.default_text(), "array defaults");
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
                    .to_bytes(_core.utf8(), None, false),
                scalar.default_text(),
                "scalar default"
            );
        }

        /// Given invalid text, when parsed, then errors preserve their exact bytes and rejected values stay unset.
        #[test]
        fn rejected_values_keep_error_text_and_do_not_create_entries() {
            // Given
            let _guard = global_options_guard();
            let core = crate::app::core::test_support::test_core();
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
                let error = core
                    .with_style_hyperlinks(|links| {
                        options.set_from_text(
                            &core,
                            links,
                            OptionDef::find(name),
                            name,
                            OptionTextUpdate {
                                value,
                                append: false,
                                inherited_number: None,
                            },
                        )
                    })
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
                    (
                        BString::from(entry.name()),
                        entry.to_bytes(&crate::terminal::utf8::Utf8State::default(), None, false),
                    )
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
        use crate::app::core::CoreState;
        use crate::app::server::tests::message::global_options_guard;
        use crate::config::options::value::OptionValue;
        use crate::config::options::*;
        use crate::mux::model::{PaneKey, WindowKey};
        use crate::mux::window::Pane;
        use crate::terminal::style::Style;

        use super::super::*;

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

        #[test]
        fn methods_preserve_byte_names_values_parent_lookup_and_item_ownership() {
            let _guard = global_options_guard();
            let core = crate::app::core::test_support::test_core();
            let mut options = store(None);
            let raw_name = [b'@', 0xff, b'n', 0, b'x'];
            let entry = options.set_string(&raw_name, [0xfe, b'v', 0, b'x'], false);
            assert_eq!(entry.name(), &[b'@', 0xff, b'n']);
            assert_eq!(bytes(&entry.to_bytes(core.utf8(), None, false)), &[0xfe, b'v']);
            let initial_name = BString::from(entry.name());
            let initial_value = entry.to_bytes(core.utf8(), None, false);
            assert_eq!(
                options
                    .get_only(&raw_name)
                    .map(|entry| (BString::from(entry.name()), entry.to_bytes(core.utf8(), None, false))),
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
            assert_eq!(bytes(&entry.to_bytes(core.utf8(), None, false)), &[0xfe, b'v', b't', b'a', b'i', b'l']);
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
                    .to_bytes(core.utf8(), None, false),
                b""
            );

            {
                let mut parent = core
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
            let view = core.options(OptionOwner::GlobalWindow);
            assert_eq!(view.string(b"@parent"), b"inherited");
            assert_eq!(view.number(b"test-number"), -42);
            assert!(
                view.command(b"test-command")
                    .is_none()
            );
            view.with_entry(b"test-number", |entry| {
                let entry = entry.expect("number entry is present");
                assert_eq!(entry.name(), b"test-number");
                assert_eq!(entry.required_number(b"test-number"), -42);
            });
            view.with_entry(b"test-command", |entry| {
                let entry = entry.expect("command entry is present");
                assert_eq!(entry.name(), b"test-command");
                assert!(
                    entry
                        .required_command(b"test-command")
                        .is_none()
                );
            });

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
                .array_set(&core, &raw_key, &raw_value, false)
                .expect("raw array item");
            array
                .array_set(&core, b"0", b"zero", false)
                .expect("indexed array item");
            array
                .array_set(&core, b"empty", b"", false)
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
                .array_set(&core, &raw_key, b"changed", false)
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

        #[test]
        fn owner_lookup_releases_each_store_before_resolving_the_next_owner() {
            let _guard = global_options_guard();
            let core = crate::app::core::test_support::test_core();

            core.global_options()
                .borrow_mut()
                .set_string(b"@server", b"global", false);
            core.global_session_options()
                .borrow_mut()
                .set_string(b"@session", b"global-session", false);

            let definition = Box::leak(Box::new(OptionDef {
                name: "owner-number",
                kind: OptionKind::Number,
                ..OptionDef::UNSPECIFIED
            }));
            let command_definition = Box::leak(Box::new(OptionDef {
                name: "owner-command",
                kind: OptionKind::Command,
                ..OptionDef::UNSPECIFIED
            }));
            {
                let mut global_window = core
                    .global_window_options()
                    .borrow_mut();
                global_window.insert_entry(b"owner-number", Some(definition));
                global_window.set_number(b"owner-number", 42);
                global_window.insert_entry(b"owner-command", Some(command_definition));
            }

            let first_window = register_window(&core, b"first");
            let second_window = register_window(&core, b"second");
            let pane = register_pane(&core, first_window);

            assert_eq!(string(&core, OptionOwner::Global, b"@server"), b"global");
            assert_eq!(string(&core, OptionOwner::GlobalSession, b"@session"), b"global-session");
            assert_eq!(string(&core, OptionOwner::Pane(pane), b"@window"), b"first");
            assert_eq!(number(&core, OptionOwner::Pane(pane), b"owner-number"), 42);
            assert!(command(&core, OptionOwner::Pane(pane), b"owner-command").is_none());

            core.with_registry_mut(|registry| {
                registry
                    .pane_mut(pane)
                    .expect("registered pane exists")
                    .move_to_window(second_window);
            });
            assert_eq!(string(&core, OptionOwner::Pane(pane), b"@window"), b"second");
        }

        fn register_window(core: &CoreState, value: &[u8]) -> WindowKey {
            let mut window = Box::new(crate::mux::window::test_support::window_empty());
            window
                .options_mut()
                .set_string(b"@window", value, false);
            core.with_registry_mut(|registry| {
                let key = registry.insert_window(window);
                registry
                    .window_mut(key)
                    .expect("registered window exists")
                    .bind(crate::mux::WindowId::default(), key);
                key
            })
        }

        fn register_pane(core: &CoreState, window: WindowKey) -> PaneKey {
            let mut pane = Box::new(Pane::empty());
            pane.move_to_window(window);
            core.with_registry_mut(|registry| {
                let key = registry.insert_pane(pane);
                registry
                    .pane_mut(key)
                    .expect("registered pane exists")
                    .bind(crate::mux::PaneId::default(), key);
                key
            })
        }
    }

    mod option_store_snapshot {
        //! One pass over real option trees built from the whole schema, pinned by a hash
        //! of its rendered text.

        use crate::app::core::CoreState;
        use crate::app::server::tests::message::global_options_guard;
        use crate::config::options::store::test_support::empty_option;
        use crate::config::options::*;
        use crate::error::{Code, Message};
        use crate::mux::session::fixtures::register_session;
        use crate::mux::window::{Pane, test_support::window_empty};
        use crate::platform::bytes::build_c_string;
        use crate::terminal::style::Style;
        use std::ffi::CStr;
        use std::io::Write as _;

        use super::super::*;

        const LABELS: [&str; 6] = ["server", "global-session", "global-window", "session", "window", "pane"];
        const SESSION: usize = 3;
        const WINDOW: usize = 4;
        const PANE: usize = 5;

        /// FNV-1a over the transcript; stable across toolchains, unlike `DefaultHasher`.
        /// Recorded against the C-shaped storage (global side maps and a union)
        /// before it was replaced.
        const TRANSCRIPT_HASH: u64 = 16_937_469_333_577_967_902;

        fn fnv1a(bytes: &[u8]) -> u64 {
            // Wraps like C: FNV-1a multiplies modulo 2^64.
            bytes
                .iter()
                .fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
                    (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
                })
        }

        /// The trees a server builds from the schema, installed as the process globals
        /// so unset-to-default behaves as it does for real global options.
        fn build_trees(core: &CoreState) -> [OptionOwner; 6] {
            // Installed first, as tmux does: parsing command defaults reads
            // `command-alias` from the server options.
            for oe in OPTIONS_TABLE {
                if oe
                    .scope
                    .contains(OptionScope::SERVER)
                {
                    let prepared = oe.default_command(core);
                    let mut options = core
                        .global_options()
                        .borrow_mut();
                    options.set_default_prepared(core, oe, prepared);
                }
                if oe
                    .scope
                    .contains(OptionScope::SESSION)
                {
                    let prepared = oe.default_command(core);
                    let mut options = core
                        .global_session_options()
                        .borrow_mut();
                    options.set_default_prepared(core, oe, prepared);
                }
                if oe
                    .scope
                    .contains(OptionScope::WINDOW)
                {
                    let prepared = oe.default_command(core);
                    let mut options = core
                        .global_window_options()
                        .borrow_mut();
                    options.set_default_prepared(core, oe, prepared);
                }
            }

            let session = register_session(core, 0, b"", 1);
            let window = core.with_registry_mut(|registry| {
                let mut window = Box::new(window_empty());
                *window.options_mut() = OptionStore::new(Some(OptionScope::WINDOW));
                let key = registry.insert_window(window);
                registry
                    .window_mut(key)
                    .expect("registered window exists")
                    .bind(crate::mux::WindowId::default(), key);
                key
            });
            let pane = core.with_registry_mut(|registry| {
                let mut pane = Box::new(Pane::empty());
                pane.move_to_window(window);
                *pane.options_mut() = OptionStore::new(Some(OptionScope::WINDOW));
                let key = registry.insert_pane(pane);
                registry
                    .pane_mut(key)
                    .expect("registered pane exists")
                    .bind(crate::mux::PaneId::default(), key);
                key
            });
            [
                OptionOwner::Global,
                OptionOwner::GlobalSession,
                OptionOwner::GlobalWindow,
                OptionOwner::Session(session),
                OptionOwner::Window(window),
                OptionOwner::Pane(pane),
            ]
        }

        /// Given a session without a local value, when read and then overridden/unset, then inheritance stays live.
        #[test]
        fn session_lookups_fall_back_to_global_and_local_values_take_precedence() {
            // Given
            let _guard = global_options_guard();
            let core = crate::app::core::test_support::test_core();
            let trees = build_trees(&core);
            let session = core.options(trees[SESSION]);
            core.global_session_options()
                .borrow_mut()
                .set_string(b"status-left", b"global\xff", false);

            // When / Then
            assert_eq!(session.string(b"status-left"), b"global\xff", "global fallback");
            session.find_text(b"status-left", true, |found| {
                assert!(found.is_none(), "local-only lookup inherited")
            });
            session.find_text(b"status-left", false, |found| {
                assert_eq!(
                    found
                        .unwrap()
                        .0
                        .to_bytes(core.utf8(), None, false),
                    b"global\xff",
                    "resolved fallback"
                );
            });
            with_store_mut(&core, trees[SESSION], |options| {
                options.set_string(b"status-left", b"local", false);
            });
            assert_eq!(session.string(b"status-left"), b"local", "local precedence");
            with_store_mut(&core, trees[SESSION], |options| {
                options
                    .unset(&core, b"status-left", None, None)
                    .unwrap()
            });
            assert_eq!(session.string(b"status-left"), b"global\xff", "fallback after unset");
        }

        /// Given an inherited style, when parsed twice, then the cached style is unchanged and a setter invalidates it.
        #[test]
        fn inherited_style_cache_is_invalidated_by_a_new_value() {
            // Given
            let _guard = global_options_guard();
            let core = crate::app::core::test_support::test_core();
            let trees = build_trees(&core);
            let window = core.options(trees[WINDOW]);
            core.global_window_options()
                .borrow_mut()
                .set_string(b"window-status-style", b"fg=red", false);

            // When
            let first = window
                .style(b"window-status-style", None)
                .expect("valid red style");
            let cached = window
                .style(b"window-status-style", None)
                .expect("cached red style");
            core.global_window_options()
                .borrow_mut()
                .set_string(b"window-status-style", b"fg=blue", false);
            let changed = window
                .style(b"window-status-style", None)
                .expect("valid blue style");

            // Then
            core.with_style_hyperlinks(|links| {
                assert_eq!(first.to_bytes(links), cached.to_bytes(links), "cached style changed");
                assert_ne!(
                    first.to_bytes(links),
                    changed.to_bytes(links),
                    "style setter retained the old cache"
                );
            });
        }

        fn with_store<R>(core: &CoreState, owner: OptionOwner, read: impl FnOnce(&OptionStore) -> R) -> R {
            match owner {
                OptionOwner::Global => read(
                    &core
                        .global_options()
                        .borrow(),
                ),
                OptionOwner::GlobalSession => read(
                    &core
                        .global_session_options()
                        .borrow(),
                ),
                OptionOwner::GlobalWindow => read(
                    &core
                        .global_window_options()
                        .borrow(),
                ),
                OptionOwner::Session(key) => core.with_registry(|registry| {
                    read(
                        registry
                            .session(key)
                            .expect("registered session exists")
                            .options(),
                    )
                }),
                OptionOwner::Window(key) => core.with_registry(|registry| {
                    read(
                        registry
                            .window_storage(key)
                            .expect("registered window exists")
                            .options(),
                    )
                }),
                OptionOwner::Pane(key) => core.with_registry(|registry| {
                    read(
                        registry
                            .pane(key)
                            .expect("registered pane exists")
                            .options(),
                    )
                }),
            }
        }

        fn with_store_mut<R>(
            core: &CoreState,
            owner: OptionOwner,
            update: impl FnOnce(&mut OptionStore) -> R,
        ) -> R {
            match owner {
                OptionOwner::Global => update(
                    &mut core
                        .global_options()
                        .borrow_mut(),
                ),
                OptionOwner::GlobalSession => update(
                    &mut core
                        .global_session_options()
                        .borrow_mut(),
                ),
                OptionOwner::GlobalWindow => update(
                    &mut core
                        .global_window_options()
                        .borrow_mut(),
                ),
                OptionOwner::Session(key) => core.with_registry_mut(|registry| {
                    update(
                        registry
                            .session_mut(key)
                            .expect("registered session exists")
                            .options_mut(),
                    )
                }),
                OptionOwner::Window(key) => core.with_registry_mut(|registry| {
                    update(
                        registry
                            .window_mut(key)
                            .expect("registered window exists")
                            .options_mut(),
                    )
                }),
                OptionOwner::Pane(key) => core.with_registry_mut(|registry| {
                    update(
                        registry
                            .pane_mut(key)
                            .expect("registered pane exists")
                            .options_mut(),
                    )
                }),
            }
        }

        fn label(trees: &[OptionOwner; 6], owner: OptionOwner) -> &'static str {
            trees
                .iter()
                .position(|tree| *tree == owner)
                .map_or("unknown", |index| LABELS[index])
        }

        fn owner_chain(trees: &[OptionOwner; 6], from: usize) -> [Option<OptionOwner>; 3] {
            match from {
                SESSION => [Some(trees[SESSION]), Some(trees[1]), None],
                WINDOW => [Some(trees[WINDOW]), Some(trees[2]), None],
                PANE => [Some(trees[PANE]), Some(trees[WINDOW]), Some(trees[2])],
                _ => [Some(trees[from]), None, None],
            }
        }

        fn entry_owner(
            core: &CoreState,
            trees: &[OptionOwner; 6],
            from: usize,
            name: &[u8],
        ) -> Option<OptionOwner> {
            owner_chain(trees, from)
                .into_iter()
                .flatten()
                .find(|owner| {
                    with_store(core, *owner, |store| {
                        store
                            .get_only(name)
                            .is_some()
                    })
                })
        }

        /// A `Result` recorded in the same shape as a C return code and cause.
        fn record_result(out: &mut Vec<u8>, operation: &str, subject: &CStr, result: Result<()>) {
            match result {
                Ok(()) => writeln!(out, "{operation} {subject:?} -> 0").unwrap(),
                Err(error) => {
                    let message = BString::from(error.message());
                    writeln!(out, "{operation} {subject:?} -> -1 cause={message:?}").unwrap()
                }
            }
        }

        fn set(
            out: &mut Vec<u8>,
            core: &CoreState,
            owner: OptionOwner,
            name: &CStr,
            value: Option<&CStr>,
            append: bool,
        ) {
            let definition = OptionDef::find(name.to_bytes());
            let result = core.with_style_hyperlinks(|links| {
                with_store_mut(core, owner, |options| {
                    options.set_from_text(
                        core,
                        links,
                        definition,
                        name.to_bytes(),
                        OptionTextUpdate {
                            value: value.map(CStr::to_bytes),
                            append,
                            inherited_number: None,
                        },
                    )
                })
            });
            record_result(out, "set", name, result);
        }

        /// The entry `set-option` writes an array item into: this tree's own, created
        /// empty when only a parent holds the option.
        fn own_array<'a>(options: &'a mut OptionStore, name: &CStr) -> &'a mut OptionEntry {
            if options
                .get_only(name.to_bytes())
                .is_none()
            {
                let definition = OptionDef::find(name.to_bytes()).expect("array option is in the schema");
                empty_option(options, definition);
            }
            options
                .get_only_mut(name.to_bytes())
                .expect("the array entry exists")
        }

        fn array_set(
            out: &mut Vec<u8>,
            core: &CoreState,
            owner: OptionOwner,
            name: &CStr,
            key: &CStr,
            value: Option<&CStr>,
            append: bool,
        ) {
            let result = with_store_mut(core, owner, |options| {
                let option = own_array(options, name);
                match value {
                    Some(value) => option.array_set(core, key.to_bytes(), value.to_bytes(), append),
                    None => option.array_unset(key.to_bytes()),
                }
            });
            record_result(out, "array-set", key, result);
        }

        fn array_assign(out: &mut Vec<u8>, core: &CoreState, owner: OptionOwner, name: &CStr, value: &CStr) {
            let result = with_store_mut(core, owner, |options| {
                own_array(options, name).array_assign(core, value.to_bytes())
            });
            record_result(out, "array-assign", value, result);
        }

        fn unset(out: &mut Vec<u8>, core: &CoreState, owner: OptionOwner, name: &CStr, key: Option<&CStr>) {
            let is_set = with_store(core, owner, |options| {
                options
                    .get_only(name.to_bytes())
                    .is_some()
            });
            if !is_set {
                writeln!(out, "unset {name:?} -> not set here").unwrap();
                return;
            }
            let result = with_store_mut(core, owner, |options| {
                options.unset(core, name.to_bytes(), key.map(CStr::to_bytes), None)
            });
            record_result(out, "unset", name, result);
        }

        fn style(out: &mut Vec<u8>, core: &CoreState, trees: &[OptionOwner; 6], from: usize, name: &CStr) {
            let style = core
                .options(trees[from])
                .with_entry(name.to_bytes(), |entry| {
                    entry.and_then(|entry| {
                        if !entry.is_string() {
                            return None;
                        }
                        let colour_only = entry
                            .definition()
                            .is_some_and(|definition| {
                                definition
                                    .flags
                                    .contains(OptionFlags::COLOUR)
                            });
                        let mut style = Style::from(crate::terminal::grid::GRID_DEFAULT_CELL);
                        core.with_style_hyperlinks(|links| {
                            style
                                .parse_option(links, entry.required_string(name.to_bytes()), colour_only)
                                .ok()
                                .map(|()| style)
                        })
                    })
                });
            if let Some(style) = style {
                let text = core.with_style_hyperlinks(|links| style.to_bytes(links));
                writeln!(out, "style {name:?} -> {:?}", String::from_utf8_lossy(&text)).unwrap();
            } else {
                writeln!(out, "style {name:?} -> invalid").unwrap();
            }
        }

        /// Every entry in name order; arrays item by item in key order, then joined.
        fn dump_tree(out: &mut Vec<u8>, core: &CoreState, name: &str, owner: OptionOwner) {
            writeln!(out, "[{name}]").unwrap();
            with_store(core, owner, |options| {
                for entry in options.entries() {
                    let option = entry.name();
                    if entry.is_array() {
                        for item in entry.array_items() {
                            let key = item.key();
                            let key_c = build_c_string(|value| value.bytes(&key));
                            let value = entry.to_bytes(core.utf8(), Some(key_c.to_bytes()), false);
                            writeln!(out, "{option:?}[{key:?}] = {value:?}").unwrap();
                        }
                        let joined = entry.to_bytes(core.utf8(), None, false);
                        writeln!(out, "{option:?} = {joined:?}").unwrap();
                    } else {
                        let plain = entry.to_bytes(core.utf8(), None, false);
                        let numeric = entry.to_bytes(core.utf8(), None, true);
                        writeln!(out, "{option:?} = {plain:?} / {numeric:?}").unwrap();
                    }
                }
            });
        }

        fn lookups(out: &mut Vec<u8>, core: &CoreState, trees: &[OptionOwner; 6], from: usize) {
            for name in [
                c"base-index",
                c"status-left",
                c"@user",
                c"automatic-rename",
                c"pane-colours",
                c"update-environment",
                c"history-limit",
                c"window-status-style",
                c"no-such-option",
            ] {
                let value = core
                    .options(trees[from])
                    .with_entry(name.to_bytes(), |option| {
                        option.map(|option| option.to_bytes(core.utf8(), None, false))
                    });
                let Some(value) = value else {
                    writeln!(out, "get {} {name:?} -> missing", LABELS[from]).unwrap();
                    continue;
                };
                let owner =
                    entry_owner(core, trees, from, name.to_bytes()).expect("resolved entry has an owner");
                writeln!(out, "get {} {name:?} -> {} {value:?}", LABELS[from], label(trees, owner)).unwrap();
            }
        }

        fn matches(out: &mut Vec<u8>, core: &CoreState, trees: &[OptionOwner; 6], from: usize) {
            for text in [
                c"automatic-ren",
                c"status-l",
                c"pane-colours[3]",
                c"pane-colours[003]",
                c"update-environment[name]",
                c"pane-colours[]",
                c"@user",
                c"nope",
            ] {
                let found = OptionName::resolve(text.to_bytes()).map(|name| {
                    let (name, key) = name.into_parts();
                    let option_name = core
                        .options(trees[from])
                        .with_entry(&name, |option| option.map(|option| BString::from(option.name())));
                    option_name.map(|option_name| (option_name, name, key))
                });
                let ambiguous = found
                    .as_ref()
                    .is_err_and(|error| {
                        matches!(error.code(), Code::Config(ConfigError::OptionAmbiguous { .. }))
                    });
                write!(out, "match {} {text:?} -> ambiguous={}", LABELS[from], u8::from(ambiguous)).unwrap();
                if let Ok(Some((option_name, resolved_name, key))) = found {
                    let owner =
                        entry_owner(core, trees, from, &resolved_name).expect("resolved entry has an owner");
                    write!(out, " {option_name:?} in {}", label(trees, owner)).unwrap();
                    if let Some(key) = key {
                        write!(out, " key={key:?}").unwrap();
                    }
                }
                out.push(b'\n');
            }
        }

        fn run_corpus(out: &mut Vec<u8>, core: &CoreState, trees: &[OptionOwner; 6]) {
            let [server, global_session, global_window, session, window, pane] = *trees;

            // Scalars of every kind, their appends, toggles and rejected values.
            set(out, core, global_session, c"status-left", Some(c"[#S] x"), false);
            set(out, core, global_session, c"status-left", Some(c" more"), true);
            set(out, core, session, c"status-left", Some(c"mine"), false);
            set(out, core, session, c"base-index", Some(c"3"), false);
            set(out, core, session, c"base-index", Some(c"-5"), false);
            set(out, core, session, c"base-index", Some(c"x"), false);
            set(out, core, session, c"status", Some(c"2"), false);
            set(out, core, session, c"status", Some(c"sometimes"), false);
            set(out, core, window, c"mode-keys", None, false);
            set(out, core, global_session, c"prefix", Some(c"C-a"), false);
            set(out, core, global_session, c"prefix", Some(c"Nope-Nope"), false);
            set(out, core, global_session, c"status-bg", Some(c"colour123"), false);
            set(out, core, global_session, c"status-bg", Some(c"mauve"), false);
            set(out, core, global_window, c"display-panes-colour", Some(c"red"), false);
            set(out, core, global_window, c"display-panes-colour", Some(c"mauve"), false);
            set(out, core, window, c"automatic-rename", None, false);
            set(out, core, pane, c"automatic-rename", Some(c"yes"), false);
            set(out, core, pane, c"automatic-rename", Some(c"maybe"), false);
            set(out, core, server, c"buffer-limit", Some(c"1"), false);
            set(out, core, server, c"buffer-limit", Some(c"0"), false);
            set(out, core, global_window, c"window-status-style", Some(c"fg=red,bold"), false);
            set(out, core, window, c"window-status-style", Some(c"bg=blue"), false);
            set(out, core, window, c"window-status-style", Some(c"fg=nope"), false);
            set(out, core, global_session, c"status-left", None, false);
            set(out, core, pane, c"not-an-option", Some(c"x"), false);

            // User options are strings that append without a separator.
            with_store_mut(core, pane, |options| {
                options.set_string(b"@user", b"v1", false);
                options.set_string(b"@user", b"v2", true);
            });
            with_store_mut(core, session, |options| {
                options.set_string(b"@user", b"s", false);
            });

            // Styles, including the cached second read and a format that cannot be
            // expanded without a tree.
            style(out, core, trees, WINDOW, c"window-status-style");
            style(out, core, trees, WINDOW, c"window-status-style");
            style(out, core, trees, PANE, c"window-status-style");
            with_store_mut(core, window, |options| {
                options.set_string(b"window-status-style", b"#{?pane_active,fg=red,}", false);
            });
            style(out, core, trees, WINDOW, c"window-status-style");
            style(out, core, trees, WINDOW, c"status-left");
            style(out, core, trees, WINDOW, c"no-such-option");

            // A string array: assignment splits on the separator into the first free
            // indexes, and named keys sort after every number.
            with_store_mut(core, session, |options| {
                own_array(options, c"update-environment").array_clear();
            });
            array_assign(out, core, session, c"update-environment", c"FOO BAR,,BAZ");
            array_set(out, core, session, c"update-environment", c"7", Some(c"seven"), false);
            array_set(out, core, session, c"update-environment", c"7", Some(c"+"), true);
            array_set(out, core, session, c"update-environment", c"8", Some(c"eight"), true);
            array_set(out, core, session, c"update-environment", c"name", Some(c"named"), false);
            array_set(out, core, session, c"update-environment", c"Name", Some(c"Named"), false);
            array_set(out, core, session, c"update-environment", c"010", Some(c"ten"), false);
            array_set(out, core, session, c"update-environment", c"", Some(c"empty-key"), false);
            array_set(out, core, session, c"update-environment", c"99999999999", Some(c"too-big"), false);
            array_set(out, core, session, c"update-environment", c"4294967295", Some(c"max"), false);
            array_set(out, core, session, c"update-environment", c"1", None, false);
            array_assign(out, core, session, c"update-environment", c"FILL");
            array_assign(out, core, session, c"update-environment", c"");
            unset(out, core, session, c"update-environment", Some(c"8"));
            unset(out, core, session, c"update-environment", Some(c"x!"));
            unset(out, core, session, c"update-environment", Some(c""));

            // A colour array and its rejected values.
            array_set(out, core, window, c"pane-colours", c"3", Some(c"red"), false);
            array_set(out, core, window, c"pane-colours", c"0", Some(c"colour7"), false);
            array_set(out, core, window, c"pane-colours", c"1", Some(c"mauve"), false);
            array_set(out, core, window, c"pane-colours", c"1", Some(c"blue"), true);
            array_assign(out, core, window, c"pane-colours", c"green,yellow");

            // A hook: an array of commands whose separator is empty, so assignment
            // takes the whole text as one command.
            array_assign(
                out,
                core,
                global_session,
                c"after-bind-key",
                c"display-message hi; display-message there",
            );
            array_set(out, core, global_session, c"after-bind-key", c"4", Some(c"list-keys"), false);
            array_set(
                out,
                core,
                global_session,
                c"after-bind-key",
                c"5",
                Some(c"display-message \"unterminated"),
                false,
            );
            array_set(out, core, global_session, c"after-bind-key", c"4", Some(c"list-keys"), true);

            // A scalar option is not an array.
            array_set(out, core, session, c"base-index", c"0", Some(c"x"), false);

            // Unsetting removes a local value and resets a global one to its default.
            unset(out, core, session, c"base-index", None);
            unset(out, core, session, c"base-index", None);
            unset(out, core, global_session, c"status-left", None);
            unset(out, core, window, c"window-status-style", None);
            unset(out, core, pane, c"@user", None);
            unset(out, core, global_window, c"pane-colours", None);
        }

        #[test]
        fn listings_lookups_and_errors_are_unchanged() {
            let _guard = global_options_guard();
            let mut out = Vec::new();
            let core = crate::app::core::test_support::test_core();
            let trees = build_trees(&core);
            run_corpus(&mut out, &core, &trees);
            for (index, name) in LABELS
                .iter()
                .enumerate()
            {
                dump_tree(&mut out, &core, name, trees[index]);
            }
            for from in [SESSION, WINDOW, PANE] {
                lookups(&mut out, &core, &trees, from);
                matches(&mut out, &core, &trees, from);
            }
            let hash = fnv1a(&out);
            assert_eq!(hash, TRANSCRIPT_HASH, "option transcript changed:\n{}", String::from_utf8_lossy(&out));
        }
    }
}
