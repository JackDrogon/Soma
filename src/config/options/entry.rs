use super::error::OptionError;
use super::owner::OptionView;
use super::store::OptionStore;
use super::value::{ArrayKey, OptionArrayItem, OptionValue, text_or_fatal};
use crate::app::log::LogBytes;
use crate::app::server::current_time;
use crate::command::cmd::CmdList;
use crate::config::options::{OptionDef, OptionKind};
use crate::events::hooks::HookMonitor;
use crate::format::FormatTree;
use crate::platform::bytes::{c_string_bytes, try_build_bytes};
use crate::terminal::colour::Colour;
use crate::terminal::grid::grid_default_cell;
use crate::terminal::style::{Style, StyleHyperlinkStore};
use bstr::{BStr, BString};
use std::collections::btree_map::Entry;
use std::rc::Rc;

/// One option set in a tree. Consumers hold it by pointer, so the store boxes it.
pub struct OptionEntry {
    pub(super) name: BString,
    /// The schema entry; `None` for a user (`@`) option.
    pub(super) definition: Option<&'static OptionDef>,
    pub(super) value: OptionValue,
    /// Whether `style` holds the parsed value, which it can only when the value
    /// has no format to expand.
    pub(super) cached: bool,
    pub(super) style: Style,
    /// Declared after `value` so the value is released first, as C did.
    pub(super) monitor: Option<HookMonitor>,
    pub(super) fire_count: u32,
    pub(super) fire_time: i64,
}

impl OptionEntry {
    /// Borrows the option name bytes held by this entry.
    pub fn name(&self) -> &BStr {
        BStr::new(&self.name)
    }

    /// Borrows the hook monitor this entry owns, when it has one.
    pub(crate) fn monitor(&self) -> Option<&HookMonitor> {
        self.monitor
            .as_ref()
    }

    /// Takes ownership of the hook monitor so it can be released after store borrows end.
    pub(crate) fn take_monitor(&mut self) -> Option<HookMonitor> {
        self.monitor
            .take()
    }

    /// Gives this entry sole ownership of a newly registered hook monitor.
    pub(crate) fn set_monitor(&mut self, monitor: HookMonitor) {
        debug_assert!(
            self.monitor
                .is_none()
        );
        self.monitor = Some(monitor);
    }

    pub fn hook_fired(&mut self) {
        self.fire_count += 1;
        self.fire_time = current_time();
    }

    pub fn fire_count(&self) -> u32 {
        self.fire_count
    }

    pub fn fire_time(&self) -> i64 {
        self.fire_time
    }

    pub(super) fn required_string(&self, name: &[u8]) -> BString {
        if !self.is_string() {
            crate::fatalx!("option {} is not a string", LogBytes(name));
        }
        BString::from(
            self.value
                .string(),
        )
    }

    /// Returns the stored number, preserving the fatal contract for a wrong kind.
    pub(crate) fn required_number(&self, name: &[u8]) -> i64 {
        if !self.is_number() {
            crate::fatalx!("option {} is not a number", LogBytes(name));
        }
        self.value
            .number()
    }

    pub(super) fn required_command(&self, name: &[u8]) -> Option<Rc<CmdList>> {
        if !self.is_command() {
            crate::fatalx!("option {} is not a command", LogBytes(name));
        }
        self.value
            .command()
            .cloned()
    }

    /// The schema entry, or `None` for a user option.
    pub fn definition(&self) -> Option<&'static OptionDef> {
        self.definition
    }

    /// Finds an array item by byte key.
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
    pub(crate) fn store_item(&mut self, key: ArrayKey, value: OptionValue) {
        match self
            .value
            .array_mut()
            .entry(key)
        {
            Entry::Occupied(mut item) => {
                item.get_mut()
                    .value = value
            }
            Entry::Vacant(slot) => {
                let spelling = BString::from(slot.key());
                slot.insert(Box::new(OptionArrayItem {
                    key: spelling,
                    value,
                }));
            }
        }
    }

    /// Returns the first unused numeric index, or `u32::MAX` when none exists.
    pub(crate) fn free_index(&self) -> u32 {
        let items = self
            .value
            .array();
        (0..u32::MAX)
            .find(|&index| !items.contains_key(&ArrayKey::Index(index)))
            .unwrap_or(u32::MAX)
    }

    /// Parses an array key after checking that this entry is an array.
    pub(crate) fn array_key(&self, key: &[u8]) -> Result<ArrayKey, OptionError> {
        if !self.is_array() {
            return Err("not an array".into());
        }
        ArrayKey::try_from(key).map_err(|_| OptionError::quoting("bad array key", key))
    }

    /// Finds an array item mutably by its canonical key.
    pub(crate) fn item_mut(&mut self, key: &ArrayKey) -> Option<&mut OptionArrayItem> {
        self.value
            .array_mut()
            .get_mut(key)
            .map(Box::as_mut)
    }

    /// Parses and stores one array item's text according to this entry's kind.
    pub(crate) fn set_item_text(
        &mut self,
        key: ArrayKey,
        value: &[u8],
        append: bool,
    ) -> Result<(), OptionError> {
        let value = match self
            .definition
            .map(|definition| definition.kind)
        {
            Some(OptionKind::Command) => {
                OptionValue::Command(Some(CmdList::parse(value, None).map_err(OptionError::from)?))
            }
            None | Some(OptionKind::String) => {
                let text = if let Some(existing) = self
                    .item_mut(&key)
                    .filter(|_| append)
                {
                    text_or_fatal(
                        try_build_bytes(|message| {
                            message.bytes(
                                existing
                                    .value
                                    .string(),
                            );
                            message.bytes(value);
                        }),
                        "xvasprintf",
                    )
                } else {
                    BString::from(value)
                };
                OptionValue::String(text)
            }
            Some(OptionKind::Colour) => OptionValue::Number(
                Colour::parse_option(value).map_err(|_| OptionError::quoting("bad colour", value))?,
            ),
            Some(_) => return Err("wrong array type".into()),
        };
        self.store_item(key, value);
        Ok(())
    }

    /// Removes an array item; a missing item is no error.
    pub fn array_unset(&mut self, key: &[u8]) -> Result<(), OptionError> {
        let key = self.array_key(key)?;
        drop(
            self.value
                .array_mut()
                .remove(&key),
        );
        Ok(())
    }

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
    pub fn array_set(&mut self, key: &[u8], value: &[u8], append: bool) -> Result<(), OptionError> {
        let key = self.array_key(key)?;
        self.set_item_text(key, value, append)
    }

    /// Splits `text` on this entry's separator and stores the nonempty pieces.
    pub fn array_assign(&mut self, text: &[u8]) -> Result<(), OptionError> {
        if text.is_empty() {
            return Ok(());
        }
        let Some(definition) = self
            .definition
            .filter(|_| self.is_array())
        else {
            return Err("not an array".into());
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
    pub(crate) fn to_bytes(&self, key: Option<&[u8]>, numeric: bool) -> BString {
        let definition = self.definition;
        if !self.is_array() {
            return self
                .value
                .to_bytes(definition, numeric);
        }
        let Some(key) = key else {
            return text_or_fatal(
                try_build_bytes(|message| {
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
                            .value
                            .to_bytes(definition, numeric);
                        message.bytes(&text);
                    }
                }),
                "xvasprintf",
            );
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
        item.value
            .to_bytes(definition, numeric)
    }

    /// Whether the value is an array of items.
    #[inline]
    pub(crate) fn is_array(&self) -> bool {
        self.definition
            .is_some_and(OptionDef::is_array)
    }

    /// Whether the value is a string: every user option, and string schema options.
    #[inline]
    pub(crate) fn is_string(&self) -> bool {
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

impl OptionStore {
    /// Parses a resolved style option, caching values that contain no format expansion.
    pub fn style(
        &mut self,
        links: &StyleHyperlinkStore,
        name: &[u8],
        tree: Option<&mut FormatTree>,
    ) -> Option<Style> {
        let name = crate::platform::bytes::c_string_bytes(name);
        let option = self.get_only_mut(name)?;
        if !option.is_string() {
            return None;
        }
        if option.cached {
            return Some(option.style);
        }
        let value = option
            .value
            .string();
        crate::log_debug!("options_string_to_style: {} is '{}'", LogBytes(name), LogBytes(value));
        option.style = Style::from(grid_default_cell);
        option.cached = !crate::format::has_format(value);
        let colour_only = option
            .definition
            .is_some_and(|definition| {
                definition
                    .flags
                    .contains(crate::config::options::OptionFlags::COLOUR)
            });
        let parsed = match tree {
            Some(tree) if !option.cached => {
                let expanded = tree.expand(value);
                option
                    .style
                    .parse_option(links, &expanded, colour_only)
                    .is_ok()
            }
            _ => option
                .style
                .parse_option(links, value, colour_only)
                .is_ok(),
        };
        parsed.then_some(option.style)
    }
}

impl OptionView<'_> {
    /// Parses the nearest inherited style without holding an option borrow across expansion.
    pub(crate) fn style(self, name: &[u8], tree: Option<&mut FormatTree>) -> Option<Style> {
        let name = crate::platform::bytes::c_string_bytes(name);
        let source = self.with_entry(name, |option| {
            let option = option?;
            if !option.is_string() {
                return None;
            }
            Some((
                option
                    .cached
                    .then_some(option.style),
                BString::from(
                    option
                        .value
                        .string(),
                ),
                option
                    .definition
                    .is_some_and(|definition| {
                        definition
                            .flags
                            .contains(crate::config::options::OptionFlags::COLOUR)
                    }),
            ))
        })?;
        let (cached, value, colour_only) = source;
        if let Some(style) = cached {
            return Some(style);
        }

        crate::log_debug!("options_string_to_style: {} is '{}'", LogBytes(name), LogBytes(&value));
        let cacheable = !crate::format::has_format(&value);
        let expanded = match tree {
            Some(tree) if !cacheable => tree.expand(&value),
            _ => value,
        };
        let mut style = Style::from(grid_default_cell);
        if self
            .core()
            .with_style_hyperlinks(|links| style.parse_option(links, &expanded, colour_only))
            .is_err()
        {
            return None;
        }
        if cacheable {
            self.with_entry_mut(name, |option| {
                let option = option.expect("the parsed option remains present");
                option.style = style;
                option.cached = true;
            });
        }
        Some(style)
    }
}

#[cfg(test)]
mod tests {
    mod option_array_lookup {
        //! Array lookups preserve canonical keys, holes, missing items and non-arrays.

        use std::io::Write as _;

        use crate::app::server::tests::message::{global_options_guard, try_global_options_guard};
        use crate::config::options::{OptionDef, OptionFlags, OptionScope};

        use super::super::*;

        const MAX_INDEX: u32 = u32::MAX;

        fn leaked_definition(definition: OptionDef) -> &'static OptionDef {
            Box::leak(Box::new(definition))
        }

        fn with_string_array(body: impl FnOnce(&mut OptionEntry)) {
            let _guard = global_options_guard();
            let mut options = OptionStore::new(None);
            let definition = leaked_definition(OptionDef {
                name: "test-array",
                flags: OptionFlags::ARRAY,
                ..OptionDef::UNSPECIFIED
            });
            body(options.insert_empty(definition));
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
            for index in [0 as u32, 1, 10, MAX_INDEX] {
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
            let item = options
                .insert_empty(definition)
                .array_item_at(0);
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

                for index in [0 as u32, 1, MAX_INDEX] {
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
            let _core = crate::app::core::test_core();
            let mut options = OptionStore::new(Some(OptionScope::WINDOW));
            let definition = leaked_definition(OptionDef {
                name: "test-array",
                flags: OptionFlags::ARRAY,
                ..OptionDef::UNSPECIFIED
            });
            let entry = options.insert_empty(definition);
            set_at(entry, b"0", b"child");

            assert_eq!(string_at(entry.array_item_at(0)), b"child");
            options.set_number(b"pane-base-index", 7);
            assert_eq!(
                options
                    .get_only(b"pane-base-index")
                    .expect("window schema entry was created")
                    .to_bytes(None, true),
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
            let entry = options.insert_empty(definition);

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
            let entry = options.insert_empty(definition);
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
