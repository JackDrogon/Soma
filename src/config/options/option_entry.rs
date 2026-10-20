use super::OptionArrayItem;
use super::value::{ArrayKey, OptionValue, owned_text};
use crate::config::option_monitor::OptionMonitor;
use crate::config::options::{OptionDef, OptionKind};
use crate::kernel::colour::Colour;
use crate::kernel::error::bytes::build_bytes;
use crate::kernel::error::{ConfigError, KernelError, OptionName as ErrorOptionName, Result};
use crate::kernel::style::Style;
use crate::language::CmdList;
use crate::platform::bytes::c_string_bytes;
use crate::platform::log::LogBytes;
use crate::platform::text_diagnostics::LoggedCharacterTable;
use bstr::{BStr, BString};
use std::collections::btree_map::Entry;
use std::rc::Rc;

/// One locally stored option, mirroring tmux's `struct options_entry`.
/// The store owns a box for stable identity; consumers borrow it only while that store is borrowed.
/// Its schema governs the value kind, and its hook monitor is released after the stored value.
pub struct OptionEntry {
    name: BString,
    /// The schema entry; `None` for a user (`@`) option.
    definition: Option<&'static OptionDef>,
    value: OptionValue,
    /// The parsed value, only while its source text has no format to expand.
    cached_style: Option<Style>,
    /// Taken explicitly on removal; registration release follows value disposal outside the store borrow.
    monitor: Option<OptionMonitor>,
    fire_count: u32,
    /// Unix seconds of the latest hook firing, or zero before any firing.
    fire_time: i64,
}

impl OptionEntry {
    /// Creates an empty entry whose representation follows its schema, or a user string without one.
    pub(super) fn new(name: BString, definition: Option<&'static OptionDef>) -> Self {
        Self {
            name,
            definition,
            value: OptionValue::empty(definition),
            cached_style: None,
            monitor: None,
            fire_count: 0,
            fire_time: 0,
        }
    }

    /// Prepares an append with this entry's separator before the store changes the value.
    pub(super) fn appended_string(&self, value: &[u8]) -> BString {
        let separator = self
            .definition()
            .and_then(|definition| definition.separator)
            .unwrap_or("");
        owned_text(build_bytes(|message| {
            message.bytes(
                self.value
                    .string(),
            );
            message.bytes(separator.as_bytes());
            message.bytes(value);
        }))
    }

    /// Replaces a string and invalidates its parsed style, preserving the caller's diagnostic name.
    pub(super) fn set_string(&mut self, name: &[u8], value: BString) -> &mut Self {
        require_kind(name, self.is_string(), "string");
        self.value = OptionValue::String(value);
        self.cached_style = None;
        self
    }

    /// Stores a number only in a numeric schema entry.
    pub(super) fn set_number(&mut self, name: &[u8], value: i64) -> &mut Self {
        require_kind(name, self.is_number(), "number");
        self.value = OptionValue::Number(value);
        self
    }

    /// Stores an already parsed command only in a command schema entry.
    pub(super) fn set_command(&mut self, name: &[u8], value: Rc<CmdList>) -> &mut Self {
        require_kind(name, self.is_command(), "command");
        self.value = OptionValue::Command(Some(value));
        self
    }

    /// Assigns defaults after command parsing has completed, ignoring invalid array defaults as C did.
    pub(super) fn set_default(&mut self, command: Option<Rc<CmdList>>) -> &mut Self {
        let definition = self
            .definition()
            .expect("defaulted entry has a schema");
        if !definition.is_array() {
            return self.set_scalar_default(command);
        }
        let defaults = definition.default_array;
        if defaults.is_empty() {
            let text = definition
                .default_text()
                .as_bytes();
            let _ = self.array_assign(text);
        } else {
            for (index, item) in (0u32..).zip(defaults) {
                let _ = self.set_item_text(ArrayKey::Index(index), item.as_bytes(), false);
            }
        }
        self
    }

    /// Scalar setters use `None` to avoid parsing the command default they immediately replace.
    pub(super) fn set_scalar_default(&mut self, command: Option<Rc<CmdList>>) -> &mut Self {
        let definition = self
            .definition()
            .expect("defaulted entry has a schema");
        self.value = OptionValue::scalar_default(definition, command);
        self
    }

    /// Copies string array items in C key order; non-array entries have no items.
    pub(super) fn string_array_snapshot(&self) -> Vec<(ArrayKey, BString)> {
        if !self.is_array() {
            return Vec::new();
        }
        let items = self
            .value
            .array();
        items
            .iter()
            .map(|(key, item)| (key.clone(), item.string()))
            .collect()
    }

    /// Reads the parsed style only while the stored text is unchanged.
    pub fn cached_style(&self) -> Option<Style> {
        self.cached_style
    }

    /// Commits a parsed style whose source text contains no format expansion.
    pub fn cache_style(&mut self, style: Style) {
        self.cached_style = Some(style);
    }

    /// Borrows the option name bytes held by this entry.
    pub fn name(&self) -> &BStr {
        BStr::new(&self.name)
    }

    /// Borrows the hook monitor this entry owns, when it has one.
    pub fn monitor(&self) -> Option<&OptionMonitor> {
        self.monitor
            .as_ref()
    }

    /// Takes ownership of the hook monitor so it can be released after store borrows end.
    pub fn take_monitor(&mut self) -> Option<OptionMonitor> {
        self.monitor
            .take()
    }

    /// Gives this entry sole ownership of a newly registered hook monitor.
    pub fn set_monitor(&mut self, monitor: OptionMonitor) {
        debug_assert!(
            self.monitor
                .is_none()
        );
        self.monitor = Some(monitor);
    }

    /// Port of `options_hook_fired()`: increments hook statistics and records the server's current Unix seconds.
    /// Does not execute hook commands or emit another notification.
    pub fn hook_fired(&mut self, current_time: i64) {
        self.fire_count += 1;
        self.fire_time = current_time;
    }

    /// Number of hook firings recorded on this entry, initially zero.
    pub fn fire_count(&self) -> u32 {
        self.fire_count
    }

    /// Last recorded hook firing in Unix seconds, or zero before the first firing.
    pub fn fire_time(&self) -> i64 {
        self.fire_time
    }

    /// Borrows string bytes after a schema-kind check; a wrong kind is fatal with the caller's diagnostic name.
    pub fn required_string(&self, name: &[u8]) -> &BStr {
        require_kind(name, self.is_string(), "string");
        self.value
            .string()
    }

    /// Returns the stored number, preserving the fatal contract for a wrong kind.
    pub fn required_number(&self, name: &[u8]) -> i64 {
        require_kind(name, self.is_number(), "number");
        self.value
            .number()
    }

    /// Shares a stored command list after a schema-kind check; a wrong kind is fatal.
    /// Returns `None` when the command value has not been initialized or its default did not parse.
    pub fn required_command(&self, name: &[u8]) -> Option<Rc<CmdList>> {
        require_kind(name, self.is_command(), "command");
        self.value
            .command()
            .cloned()
    }

    /// The schema entry, or `None` for a user option.
    pub fn definition(&self) -> Option<&'static OptionDef> {
        self.definition
    }

    /// Finds an array item by byte key.
    /// Port of `options_array_item()`; non-arrays, invalid keys and absent items return `None`.
    pub fn array_item(&self, key: &[u8]) -> Option<&OptionArrayItem> {
        if !self.is_array() {
            return None;
        }
        let Ok(key) = ArrayKey::try_from(c_string_bytes(key)) else {
            return None;
        };
        self.value
            .array()
            .get(&key)
            .map(Box::as_ref)
    }

    /// Finds an array item by numeric index.
    /// Returns `None` for non-arrays or unassigned indices, without consulting inherited stores.
    pub fn array_item_at(&self, index: u32) -> Option<&OptionArrayItem> {
        if !self.is_array() {
            return None;
        }
        self.value
            .array()
            .get(&ArrayKey::Index(index))
            .map(Box::as_ref)
    }

    /// Array items in C key order; non-array entries yield no items.
    pub fn array_items(&self) -> impl Iterator<Item = &OptionArrayItem> {
        let items = match &self.value {
            OptionValue::Array(items) => Some(items.values()),
            _ => None,
        };
        items
            .into_iter()
            .flatten()
            .map(Box::as_ref)
    }

    /// Stores an item while preserving the address of an existing item.
    pub fn store_item(&mut self, key: ArrayKey, value: OptionValue) {
        match self
            .value
            .array_mut()
            .entry(key)
        {
            Entry::Occupied(mut item) => item
                .get_mut()
                .set_value(value),
            Entry::Vacant(slot) => {
                let spelling = BString::from(slot.key());
                slot.insert(Box::new(OptionArrayItem::new(spelling, value)));
            }
        }
    }

    /// Returns the first unused numeric index, or `u32::MAX` when none exists.
    pub fn free_index(&self) -> u32 {
        let items = self
            .value
            .array();
        (0..u32::MAX)
            .find(|&index| !items.contains_key(&ArrayKey::Index(index)))
            .unwrap_or(u32::MAX)
    }

    /// Parses an array key after checking that this entry is an array.
    pub fn array_key(&self, key: &[u8]) -> Result<ArrayKey> {
        if !self.is_array() {
            return Err(ConfigError::OptionNotArray {
                name: ErrorOptionName::Omitted,
            }
            .into());
        }
        ArrayKey::try_from(key).map_err(|_| {
            ConfigError::OptionArrayKeyInvalid {
                key: key.into(),
            }
            .into()
        })
    }

    /// Finds an array item mutably by its canonical key.
    pub(crate) fn item_mut(&mut self, key: &ArrayKey) -> Option<&mut OptionArrayItem> {
        self.value
            .array_mut()
            .get_mut(key)
            .map(Box::as_mut)
    }

    /// Parses and stores one array item's text according to this entry's kind.
    /// Port of the non-command conversion in `options_array_set()`; colour parse failures
    /// propagate before installation. Commands are committed as compiled values with `store_item`.
    /// String append concatenates without a separator; callers must already have an array entry.
    pub fn set_item_text(&mut self, key: ArrayKey, value: &[u8], append: bool) -> Result<()> {
        let value = match self
            .definition
            .map(|definition| definition.kind)
        {
            None | Some(OptionKind::String) => {
                let text = if let Some(existing) = self
                    .item_mut(&key)
                    .filter(|_| append)
                {
                    owned_text(build_bytes(|message| {
                        message.bytes(
                            existing
                                .value()
                                .string(),
                        );
                        message.bytes(value);
                    }))
                } else {
                    BString::from(value)
                };
                OptionValue::String(text)
            }
            Some(OptionKind::Colour) => OptionValue::Number(Colour::parse_option(value).map_err(|_| {
                KernelError::ColourOptionInvalid {
                    value: value.into(),
                }
            })?),
            Some(_) => return Err(ConfigError::OptionArrayTypeInvalid.into()),
        };
        self.store_item(key, value);
        Ok(())
    }

    /// Removes an array item; a missing item is no error.
    /// Port of `options_array_set()`'s unset path; non-array and invalid-key errors precede removal.
    pub fn array_unset(&mut self, key: &[u8]) -> Result<()> {
        let key = self.array_key(key)?;
        drop(
            self.value
                .array_mut()
                .remove(&key),
        );
        Ok(())
    }

    /// Port of `options_array_clear()`: releases all directly stored array items in key order.
    /// Non-array entries are unchanged; no inheritance or schema defaults are applied.
    pub fn array_clear(&mut self) {
        if !self.is_array() {
            return;
        }
        // Items are released in key order, as C walked them.
        self.value
            .array_mut()
            .clear();
    }

    /// Stores `value`, parsed as this entry's kind, under `key`.
    pub fn array_set(&mut self, key: &[u8], value: &[u8], append: bool) -> Result<()> {
        let key = self.array_key(key)?;
        self.set_item_text(key, value, append)
    }

    /// Installs a compiled command item after validating its key, without re-entering a parser.
    /// Callers select whether key validation precedes compilation or follows its effects.
    pub fn array_set_command(&mut self, key: &[u8], command: Rc<CmdList>) -> Result<()> {
        let key = self.array_key(key)?;
        self.store_item(key, OptionValue::Command(Some(command)));
        Ok(())
    }

    /// Splits `text` on this entry's separator and stores the nonempty pieces.
    /// Port of `options_array_assign()`; fills the lowest free indices without clearing existing items.
    /// Non-array and item conversion errors propagate, retaining earlier inserted pieces.
    /// Empty text is a no-op, and exhausted numeric indices stop assignment without an error.
    pub fn array_assign(&mut self, text: &[u8]) -> Result<()> {
        if text.is_empty() {
            return Ok(());
        }
        let Some(definition) = self
            .definition
            .filter(|_| self.is_array())
        else {
            return Err(ConfigError::OptionNotArray {
                name: ErrorOptionName::Omitted,
            }
            .into());
        };
        let separator = definition
            .separator
            .unwrap_or(" ,")
            .as_bytes();
        if separator.is_empty() {
            let index = self.free_index();
            return self.set_item_text(ArrayKey::Index(index), text, false);
        }
        let pieces = text
            .split(|byte| separator.contains(byte))
            .filter(|piece| !piece.is_empty());
        for piece in pieces {
            let index = self.free_index();
            // Every index is taken: the rest of the text is dropped, as C stopped here.
            if index == u32::MAX {
                break;
            }
            self.set_item_text(ArrayKey::Index(index), piece, false)?;
        }
        Ok(())
    }

    /// Renders this entry as owned bytes. `None` joins a whole array in key order.
    /// Port of `options_to_string()`; invalid or absent item keys render as empty bytes.
    /// Scalar command rendering requires an initialized command, and numeric mode changes flag spelling.
    pub fn to_bytes(&self, characters: &LoggedCharacterTable, key: Option<&[u8]>, numeric: bool) -> BString {
        let definition = self.definition;
        if !self.is_array() {
            return self
                .value
                .to_bytes(characters, definition, numeric);
        }
        let Some(key) = key else {
            return owned_text(build_bytes(|message| {
                for (index, item) in self
                    .value
                    .array()
                    .values()
                    .enumerate()
                {
                    if index != 0 {
                        message.bytes(b" ");
                    }
                    let text = item
                        .value()
                        .to_bytes(characters, definition, numeric);
                    message.bytes(&text);
                }
            }));
        };
        let Ok(array_key) = ArrayKey::try_from(c_string_bytes(key)) else {
            return BString::default();
        };
        let Some(item) = self
            .value
            .array()
            .get(&array_key)
        else {
            return BString::default();
        };
        item.value()
            .to_bytes(characters, definition, numeric)
    }

    /// Whether the value is an array of items.
    #[inline]
    pub fn is_array(&self) -> bool {
        self.definition
            .is_some_and(OptionDef::is_array)
    }

    /// Whether the value is a string: every user option, and string schema options.
    #[inline]
    pub fn is_string(&self) -> bool {
        self.definition
            .is_none_or(|definition| {
                definition
                    .kind
                    .is_string()
            })
    }

    /// Whether the value is a number, which key, colour, flag and choice options store too.
    #[inline]
    pub(super) fn is_number(&self) -> bool {
        self.definition
            .is_some_and(|definition| {
                definition
                    .kind
                    .stores_number()
            })
    }

    /// Recognizes command schema entries; user options never have command values.
    #[inline]
    pub(super) fn is_command(&self) -> bool {
        self.definition
            .is_some_and(|definition| {
                definition
                    .kind
                    .is_command()
            })
    }
}

// Readers and setters share the same wrong-kind diagnostic.
/// Enforces the internal schema-kind contract with tmux's fatal wrong-kind diagnostic.
fn require_kind(name: &[u8], matches_kind: bool, kind: &str) {
    if !matches_kind {
        crate::fatalx!("option {} is not a {}", LogBytes::new(name), kind);
    }
}

#[cfg(test)]
mod tests {
    mod hook_clock {
        use super::super::OptionEntry;
        use bstr::BString;

        #[test]
        fn firing_records_each_supplied_time_and_counts_once() {
            let mut entry = OptionEntry::new(BString::from("@hook"), None);
            assert_eq!((entry.fire_count(), entry.fire_time()), (0, 0));

            entry.hook_fired(1_700_000_001);
            assert_eq!((entry.fire_count(), entry.fire_time()), (1, 1_700_000_001));

            entry.hook_fired(0);
            assert_eq!((entry.fire_count(), entry.fire_time()), (2, 0));
        }
    }

    mod option_array_lookup {
        //! Array lookups preserve canonical keys, holes, missing items and non-arrays.

        use std::io::Write as _;

        use crate::app::role::server::tests::message::{global_options_guard, try_global_options_guard};
        use crate::config::options::{OptionDef, OptionFlags, OptionScope, OptionStore};
        use crate::config::test_support::empty_option;
        use crate::kernel::error::Message;

        use super::super::*;

        const MAX_INDEX: u32 = u32::MAX;

        fn leaked_definition(definition: OptionDef) -> &'static OptionDef {
            Box::leak(Box::new(OptionDef {
                default_string: Some(""),
                ..definition
            }))
        }

        fn with_string_array(body: impl FnOnce(&mut OptionEntry)) {
            let _guard = global_options_guard();
            let mut options = OptionStore::new(None);
            let definition = leaked_definition(OptionDef {
                name: "test-array",
                flags: OptionFlags::ARRAY,
                ..OptionDef::UNSPECIFIED
            });
            body(empty_option(&mut options, definition));
        }

        #[test]
        fn array_fixtures_hold_the_canonical_global_options_guard() {
            with_string_array(|_| {
                assert!(
                    try_global_options_guard().is_none(),
                    "array fixture did not hold the shared global-options guard"
                );
            });
        }

        fn set_at(option: &mut OptionEntry, key: &[u8], value: &[u8]) {
            if let Err(error) = option.array_set(key, value, false) {
                panic!("options_array_set {key:?} failed: {:?}", error.message());
            }
        }

        #[test]
        fn compiled_command_admission_rejects_before_replacing_array_items() {
            let core = crate::app::core::test_support::test_core();
            let mut options = OptionStore::new(None);
            let definition = OptionDef::find(b"after-bind-key").unwrap();
            let entry = options.set_default(definition, None);
            let command =
                crate::command::parser::parse(core.command_borrow(), b"display-message original", None).unwrap();
            entry
                .array_set_command(b"0", command)
                .unwrap();
            let before = entry.to_bytes(
                core.format_borrow()
                    .characters(),
                Some(b"0"),
                false,
            );

            assert!(
                crate::command::parser::parse(core.command_borrow(), b"if -x {", None)
                    .and_then(|command| entry.array_set_command(b"0", command))
                    .is_err()
            );
            assert_eq!(
                entry.to_bytes(
                    core.format_borrow()
                        .characters(),
                    Some(b"0"),
                    false
                ),
                before
            );
        }

        /// Given sparse indexes and named keys, when assigned, then gaps fill first and iteration keeps key order.
        #[test]
        fn assignment_fills_gaps_before_appending_and_names_follow_indexes() {
            with_string_array(|entry| {
                // Given
                set_at(entry, b"2", b"two");
                set_at(entry, b"0", b"zero");
                set_at(entry, b"z", b"named");
                set_at(entry, b"\xff", b"\xfe");

                // When
                entry
                    .array_assign(b"one three")
                    .unwrap();
                let keys: Vec<_> = entry
                    .array_items()
                    .map(OptionArrayItem::key)
                    .collect();

                // Then
                assert_eq!(
                    keys,
                    [
                        BString::from("0"),
                        BString::from("1"),
                        BString::from("2"),
                        BString::from("3"),
                        BString::from("z"),
                        BString::from(b"\xff".as_slice()),
                    ],
                    "array order {keys:?}"
                );
                assert_eq!(
                    entry.to_bytes(&LoggedCharacterTable::default(), None, false),
                    b"zero one two three named \xfe",
                    "array values"
                );
                let error = entry
                    .array_set(b"", b"value", false)
                    .unwrap_err();
                assert_eq!(error.message(), b"bad array key: ", "invalid key error");
            });
        }

        fn string_at(item: Option<&OptionArrayItem>) -> BString {
            item.expect("expected an array item")
                .string()
        }

        fn c_percent_u(index: u32) -> Vec<u8> {
            let mut text = Vec::new();
            write!(&mut text, "{index}").expect("writing to a byte vector cannot fail");
            text
        }

        /// An index key reads back as C's `"%u"`: digits only, no leading zeros.
        #[test]
        fn index_key_spelling_matches_c_percent_u() {
            for index in [0u32, 1, 10, MAX_INDEX] {
                let key = BString::from(&ArrayKey::Index(index));
                let expected = c_percent_u(index);
                assert_eq!(key.as_slice(), expected.as_slice(), "index {index}");
                assert!(
                    expected
                        .iter()
                        .all(u8::is_ascii_digit),
                    "index {index} key {expected:?} is not all digits"
                );
            }
        }

        #[test]
        fn index_zero_and_max_return_the_stored_values() {
            with_string_array(|option| {
                set_at(option, b"0", b"zero");
                set_at(option, b"4294967295", b"max");

                assert_eq!(string_at(option.array_item_at(0)), b"zero");
                assert_eq!(string_at(option.array_item_at(MAX_INDEX)), b"max");
            });
        }

        #[test]
        fn missing_and_hole_return_null() {
            with_string_array(|entry| {
                set_at(entry, b"0", b"zero");
                set_at(entry, b"2", b"two");

                let hole = entry.array_item_at(1);
                let missing = entry.array_item_at(3);
                assert!(hole.is_none(), "a hole must not invent an item");
                assert!(missing.is_none(), "a missing index must not invent an item");
                assert_eq!(string_at(entry.array_item_at(0)), b"zero");
                assert_eq!(string_at(entry.array_item_at(2)), b"two");
            });
        }

        #[test]
        fn non_array_entry_returns_null() {
            let _guard = global_options_guard();
            let mut options = OptionStore::new(None);
            let definition = leaked_definition(OptionDef {
                name: "not-array",
                ..OptionDef::UNSPECIFIED
            });
            let item = empty_option(&mut options, definition).array_item_at(0);
            assert!(item.is_none(), "a non-array entry must not be read as an array");
        }

        /// Numeric keys use `"%u"` spelling, so `"00"` and index 0 find the same item.
        #[test]
        fn numeric_keys_are_canonical_percent_u() {
            with_string_array(|entry| {
                set_at(entry, b"00", b"canonical-zero");
                set_at(entry, b"0000000001", b"canonical-one");

                let zero = entry.array_item_at(0);
                let one = entry.array_item_at(1);
                assert_eq!(string_at(zero), b"canonical-zero");
                assert_eq!(string_at(one), b"canonical-one");

                let via_get_zero = entry.array_item(b"0");
                let via_get_one = entry.array_item(b"1");
                assert_eq!(string_at(via_get_zero), b"canonical-zero");
                assert_eq!(string_at(via_get_one), b"canonical-one");

                for index in [0u32, 1, MAX_INDEX] {
                    let key = c_percent_u(index);
                    let via_get = entry
                        .array_item(&key)
                        .map(|item| (item.key(), item.string()));
                    let via_index = entry
                        .array_item_at(index)
                        .map(|item| (item.key(), item.string()));
                    assert_eq!(via_get, via_index, "index {index} diverged from %u get");
                }
            });
        }

        #[test]
        fn array_updates_keep_the_inherited_schema_scope() {
            let _guard = global_options_guard();
            let _core = crate::app::core::test_support::test_core();
            let mut options = OptionStore::new(Some(OptionScope::WINDOW));
            let definition = leaked_definition(OptionDef {
                name: "test-array",
                flags: OptionFlags::ARRAY,
                ..OptionDef::UNSPECIFIED
            });
            let entry = empty_option(&mut options, definition);
            set_at(entry, b"0", b"child");

            assert_eq!(string_at(entry.array_item_at(0)), b"child");
            options.set_number(b"pane-base-index", 7);
            assert_eq!(
                options
                    .get_only(b"pane-base-index")
                    .expect("window schema entry was created")
                    .to_bytes(
                        _core
                            .format_borrow()
                            .characters(),
                        None,
                        true
                    ),
                b"7"
            );
        }

        /// Missing stays a null handle. A stored empty string and a stored number 0
        /// are payloads on an existing item, not sentinels for absence.
        #[test]
        fn accessors_keep_missing_null_string_and_number_zero_distinct() {
            let _guard = global_options_guard();
            let mut options = OptionStore::new(None);
            let definition = leaked_definition(OptionDef {
                name: "test-array",
                flags: OptionFlags::ARRAY,
                ..OptionDef::UNSPECIFIED
            });
            let entry = empty_option(&mut options, definition);

            let missing = entry.array_item(b"");
            assert!(missing.is_none(), "a bad key must stay missing");

            set_at(entry, b"fresh", b"");
            let fresh = entry.array_item(b"fresh");
            assert!(fresh.is_some(), "a stored empty string is not a missing item");
            assert_eq!(string_at(fresh), b"");

            let raw = [0xff, b'k'];
            set_at(entry, &raw, b"raw");
            assert_eq!(string_at(entry.array_item(&raw)), b"raw");

            drop(options);

            let mut options = OptionStore::new(None);
            let definition = leaked_definition(OptionDef {
                name: "colour-array",
                kind: OptionKind::Colour,
                flags: OptionFlags::ARRAY,
                ..OptionDef::UNSPECIFIED
            });
            let entry = empty_option(&mut options, definition);
            set_at(entry, b"0", b"0");
            let zero = entry.array_item_at(0);
            assert!(zero.is_some());
            assert_eq!(
                zero.expect("stored zero")
                    .number(),
                0
            );
            let missing = entry.array_item_at(1);
            assert!(missing.is_none(), "a missing index must stay a null handle, not number 0");
        }
    }
}
