use super::error::OptionError;
use crate::command::cmd::{CmdList, CmdListPrint};
use crate::command::cmd_parse::ParseError;
use crate::config::options::{OptionDef, OptionFlags, OptionKind};
use crate::platform::bytes::{build_bytes, c_string_bytes};
use crate::terminal::utf8::Utf8State;
use bstr::{BStr, BString};
use std::collections::BTreeMap;
use std::fmt;
use std::rc::Rc;

/// A stored option value. Which variant an entry holds follows from its schema
/// entry (see [`OptionValue::empty`]); an array item holds the scalar variant of
/// its entry's kind.
#[derive(Clone)]
pub(crate) enum OptionValue {
    String(BString),
    /// Number, key, colour, flag and choice options.
    Number(i64),
    /// A command list, shared with the hooks queued from it; `None` when a
    /// default did not parse.
    Command(Option<Rc<CmdList>>),
    Array(BTreeMap<ArrayKey, Box<OptionArrayItem>>),
}

impl OptionValue {
    /// Scalar defaults share one representation; command parsing happens before borrowing a store.
    pub(super) fn scalar_default(definition: &OptionDef, command: Option<Rc<CmdList>>) -> Self {
        match definition.kind {
            OptionKind::String => Self::String(BString::from(definition.default_text())),
            OptionKind::Command => Self::Command(command),
            _ => Self::Number(definition.default_number),
        }
    }

    /// What an entry holds before its first assignment: C's zeroed union read as
    /// the kind its schema entry gives it. A string starts empty rather than
    /// null; every path assigns it before it is read.
    pub(super) fn empty(definition: Option<&OptionDef>) -> Self {
        match definition {
            Some(definition)
                if definition
                    .flags
                    .contains(OptionFlags::ARRAY) =>
            {
                Self::Array(BTreeMap::new())
            }
            Some(definition) if definition.kind == OptionKind::Command => Self::Command(None),
            Some(definition) if definition.kind != OptionKind::String => Self::Number(0),
            _ => Self::String(BString::default()),
        }
    }

    pub(super) fn string(&self) -> &BStr {
        match self {
            Self::String(string) => BStr::new(string.as_slice()),
            _ => unreachable!("option value is not a string"),
        }
    }

    pub(super) fn number(&self) -> i64 {
        match self {
            Self::Number(number) => *number,
            _ => unreachable!("option value is not a number"),
        }
    }

    pub(super) fn command(&self) -> Option<&Rc<CmdList>> {
        match self {
            Self::Command(list) => list.as_ref(),
            _ => unreachable!("option value is not a command"),
        }
    }

    pub(super) fn array(&self) -> &BTreeMap<ArrayKey, Box<OptionArrayItem>> {
        match self {
            Self::Array(items) => items,
            _ => unreachable!("option value is not an array"),
        }
    }

    pub(super) fn array_mut(&mut self) -> &mut BTreeMap<ArrayKey, Box<OptionArrayItem>> {
        match self {
            Self::Array(items) => items,
            _ => unreachable!("option value is not an array"),
        }
    }

    /// Renders this stored value as owned bytes.
    pub(super) fn to_bytes(&self, utf8: &Utf8State, definition: Option<&OptionDef>, numeric: bool) -> BString {
        let Some(definition) = definition else {
            return owned_text(build_bytes(|message| message.bytes(self.string())));
        };
        match definition.kind {
            OptionKind::String => owned_text(build_bytes(|message| message.bytes(self.string()))),
            OptionKind::Command => {
                let command = self
                    .command()
                    .expect("command option is unset");
                BString::from(command.print(CmdListPrint::empty()))
            }
            OptionKind::Flag if numeric => {
                owned_text(build_bytes(|message| write!(message, "{}", self.number())))
            }
            _ => definition.format_number(utf8, self.number()),
        }
    }
}

impl fmt::Debug for OptionValue {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::String(value) => formatter
                .debug_tuple("String")
                .field(value)
                .finish(),
            Self::Number(value) => formatter
                .debug_tuple("Number")
                .field(value)
                .finish(),
            Self::Command(value) => formatter
                .debug_tuple("Command")
                .field(&value.is_some())
                .finish(),
            Self::Array(value) => formatter
                .debug_tuple("Array")
                .field(value)
                .finish(),
        }
    }
}

impl From<ParseError> for OptionError {
    fn from(error: ParseError) -> Self {
        Self::new(|message| {
            message.bytes(
                error
                    .message()
                    .to_bytes(),
            )
        })
    }
}

/// An array item's key, ordered as C's `options_array_cmp` ordered them: indexes
/// by value, then names byte-wise.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum ArrayKey {
    Index(u32),
    Name(BString),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct InvalidArrayKey;

impl TryFrom<&[u8]> for ArrayKey {
    type Error = InvalidArrayKey;

    /// An all-digit key is an index and must fit `u32`, as `strtonum` required;
    /// leading zeros name the same index. Any other non-empty key is a name.
    fn try_from(key: &[u8]) -> Result<Self, InvalidArrayKey> {
        if key.is_empty() {
            return Err(InvalidArrayKey);
        }
        if !key
            .iter()
            .all(u8::is_ascii_digit)
        {
            return Ok(Self::Name(BString::from(key)));
        }
        let digits = std::str::from_utf8(key).map_err(|_| InvalidArrayKey)?;
        digits
            .parse()
            .map(Self::Index)
            .map_err(|_| InvalidArrayKey)
    }
}

/// The key as consumers read it back: C's `%u` for an index, the name otherwise.
impl From<&ArrayKey> for BString {
    fn from(key: &ArrayKey) -> Self {
        match key {
            ArrayKey::Index(index) => BString::from(index.to_string()),
            ArrayKey::Name(name) => name.clone(),
        }
    }
}

/// One array item. Consumers hold it by pointer, so the array boxes it to keep
/// its address while other items come and go.
#[derive(Debug, Clone)]
pub struct OptionArrayItem {
    /// The key as consumers read it back.
    pub(super) key: BString,
    pub(super) value: OptionValue,
}

impl OptionArrayItem {
    /// Clones the canonical key bytes held by this item.
    pub fn key(&self) -> BString {
        self.key
            .clone()
    }

    /// Clones the string bytes held by this item.
    pub fn string(&self) -> BString {
        let value = self
            .value
            .string();
        BString::from(value)
    }

    /// Returns the number held by this item.
    pub fn number(&self) -> i64 {
        self.value
            .number()
    }

    /// Clones the command list held by this item.
    pub fn command(&self) -> Option<Rc<CmdList>> {
        self.value
            .command()
            .cloned()
    }
}

/// Returns completed option text or ends the process under the allocation policy it replaces.
/// Applies the first-NUL boundary shared by every option text renderer.
pub(super) fn owned_text(mut message: Vec<u8>) -> BString {
    let visible_length = c_string_bytes(&message).len();
    message.truncate(visible_length);
    BString::from(message)
}

#[cfg(test)]
mod tests {
    mod options_string {
        //! Rendering options as text, against real `options` objects.

        use crate::app::server::tests::message::global_options_guard;
        use crate::config::key_string::Key;
        use crate::config::options::store::test_support::empty_option;
        use crate::config::options::{OptionEntry, OptionStore};

        use super::super::*;

        /// A table entry of one type, owned by the test rather than the options table.
        fn table_entry(name: &'static str, kind: OptionKind) -> OptionDef {
            OptionDef {
                name,
                kind,
                default_string: Some(""),
                ..OptionDef::UNSPECIFIED
            }
        }

        /// One entry holding `number`, rendered both ways C could ask for it.
        fn number_entry_text(kind: OptionKind, number: i64) -> (BString, BString) {
            let _guard = global_options_guard();
            let mut options = Box::new(OptionStore::new(None));
            let definition = Box::leak(Box::new(table_entry("test-number", kind)));
            let option = empty_option(&mut options, definition);
            option.set_number(b"test-number", number);
            let utf8 = Utf8State::default();
            let plain = option.to_bytes(&utf8, None, false);
            let numeric = option.to_bytes(&utf8, None, true);
            (plain, numeric)
        }

        /// One string entry holding `value`, rendered as text.
        fn string_entry_text(value: &[u8]) -> BString {
            let _guard = global_options_guard();
            let stored = BString::from(value);
            let mut options = Box::new(OptionStore::new(None));
            let definition = Box::leak(Box::new(table_entry("test-string", OptionKind::String)));
            let option = empty_option(&mut options, definition);
            option.set_string(b"test-string", stored);
            option.to_bytes(&Utf8State::default(), None, false)
        }

        /// Given a long raw string, when rendered, then growth preserves bytes up to its first NUL.
        #[test]
        fn long_string_values_keep_their_visible_raw_bytes() {
            // Given
            let mut source = vec![0xff; 4099];
            let expected = source.clone();
            source.extend_from_slice(b"\0hidden");
            // When
            let rendered = string_entry_text(&source);
            // Then
            assert_eq!(rendered.as_slice(), expected);
        }

        /// A string array holding `elements` in the given key order, plus whatever the
        /// body asks it for.
        fn with_string_array(elements: &[(&[u8], &[u8])], body: impl FnOnce(&mut OptionEntry)) {
            let _guard = global_options_guard();
            let mut options = OptionStore::new(None);
            let mut table = table_entry("test-array", OptionKind::String);
            table.flags = OptionFlags::ARRAY;
            let definition = Box::leak(Box::new(table));
            let option = empty_option(&mut options, definition);
            for &(key, value) in elements {
                if let Err(error) = option.array_set(&crate::app::core::CoreState::new(), key, value, false) {
                    panic!("options_array_set {key:?} failed: {:?}", error.message());
                }
            }
            body(option);
        }

        #[test]
        fn scalar_types_render_the_way_c_printed_them() {
            assert_eq!(string_entry_text(b"hello").as_slice(), b"hello");
            assert_eq!(string_entry_text(b"").as_slice(), b"");

            let (plain, numeric) = number_entry_text(OptionKind::Number, 42);
            assert_eq!(plain.as_slice(), b"42");
            assert_eq!(numeric.as_slice(), b"42", "a number ignores the numeric request");

            let (colour, _) = number_entry_text(OptionKind::Colour, 1);
            assert_eq!(colour.as_slice(), b"red");
        }

        #[test]
        fn numbers_keep_the_whole_signed_range() {
            for number in [i64::MIN, -1, 0, i64::MAX] {
                let (plain, _) = number_entry_text(OptionKind::Number, number);
                assert_eq!(
                    plain.as_slice(),
                    number
                        .to_string()
                        .as_bytes(),
                    "number {number} did not survive"
                );
            }
        }

        /// A flag is `on`/`off` by name and the stored number when the caller asks for
        /// it numerically, which is what the format tree reads.
        #[test]
        fn flags_keep_both_spellings() {
            let (off, off_numeric) = number_entry_text(OptionKind::Flag, 0);
            assert_eq!(off.as_slice(), b"off");
            assert_eq!(off_numeric.as_slice(), b"0");

            let (on, on_numeric) = number_entry_text(OptionKind::Flag, 1);
            assert_eq!(on.as_slice(), b"on");
            assert_eq!(on_numeric.as_slice(), b"1");
        }

        #[test]
        fn choices_and_keys_render_their_names() {
            let _guard = global_options_guard();
            let utf8 = Utf8State::default();
            let mut options = Box::new(OptionStore::new(None));
            let mut definition = table_entry("test-choice", OptionKind::Choice);
            definition.choices = &["first", "second"];
            let definition = Box::leak(Box::new(definition));
            let option = empty_option(&mut options, definition);
            option.set_number(b"test-choice", 1);
            let text = option.to_bytes(&utf8, None, false);
            assert_eq!(text.as_slice(), b"second");
            drop(options);

            let mut options = Box::new(OptionStore::new(None));
            let definition = Box::leak(Box::new(table_entry("test-key", OptionKind::Key)));
            let option = empty_option(&mut options, definition);
            option.set_number(b"test-key", 'a' as i64);
            let text = option.to_bytes(&utf8, None, false);
            assert_eq!(
                text.as_slice(),
                &Key::from_char('a').name(&utf8, false)[..],
                "a key renders through the same lookup C used"
            );
        }

        /// Raw bytes survive: an option value is not required to be UTF-8, and the
        /// owned value ends where the stored C string ended.
        #[test]
        fn non_utf8_values_are_kept_byte_for_byte() {
            let raw: &[u8] = &[0xff, 0xfe, b'x', 0x80];
            assert_eq!(string_entry_text(raw).as_slice(), raw);
        }

        /// A command option's text comes from the command list's owned rendering.
        #[test]
        fn command_options_print_through_the_c_printer() {
            let _guard = global_options_guard();
            let core = crate::app::core::test_support::test_core();
            let mut definition = table_entry("test-command", OptionKind::Command);
            definition.default_string = Some("display-message hi");
            let definition = Box::leak(Box::new(definition));
            let prepared = definition.default_command(&core);
            let mut options = core
                .global_options()
                .borrow_mut();
            let option = options.set_default_prepared(&core, definition, prepared);

            let text = option.to_bytes(core.utf8(), None, false);
            let printed = option
                .required_command(b"test-command")
                .expect("command option is set")
                .print(CmdListPrint::empty());
            assert_eq!(text.as_slice(), printed, "the owned value must be the printer's text");
        }

        #[test]
        fn arrays_join_elements_with_one_space_in_key_order() {
            with_string_array(&[(b"0", b"zero"), (b"2", b"two"), (b"1", b"one")], |option| {
                let joined = option.to_bytes(&Utf8State::default(), None, false);
                assert_eq!(joined.as_slice(), b"zero one two");
            });
        }

        /// An element that renders as nothing still takes its place in the join, so the
        /// separators keep counting the elements.
        #[test]
        fn empty_elements_keep_their_place_in_the_join() {
            with_string_array(&[(b"0", b""), (b"1", b"one"), (b"2", b"")], |option| {
                let joined = option.to_bytes(&Utf8State::default(), None, false);
                assert_eq!(joined.as_slice(), b" one ");
            });
        }

        #[test]
        fn empty_array_and_unusable_keys_render_as_the_empty_value() {
            with_string_array(&[], |option| {
                assert_eq!(
                    option
                        .to_bytes(&Utf8State::default(), None, false)
                        .as_slice(),
                    b"",
                    "an array with no elements has no text"
                );
                assert_eq!(
                    option
                        .to_bytes(&Utf8State::default(), Some(b"0"), false)
                        .as_slice(),
                    b"",
                    "a missing key has no text"
                );
                assert_eq!(
                    option
                        .to_bytes(&Utf8State::default(), Some(b""), false)
                        .as_slice(),
                    b"",
                    "an unusable key has no text"
                );
            });

            with_string_array(&[(b"0", b"zero")], |option| {
                assert_eq!(
                    option
                        .to_bytes(&Utf8State::default(), Some(b"0"), false)
                        .as_slice(),
                    b"zero",
                    "a present key still renders its element"
                );
            });
        }

        /// Given long scalar and array values, when rendered, then their complete text is retained.
        #[test]
        fn rendering_retains_complete_scalar_and_array_values() {
            // Given
            const ARRAY_ELEMENT: &[u8] = b"0123456789012345678901234567890123456789012345678901234567890123";
            let payload = vec![b'v'; 4099];
            // When / Then
            let copied = string_entry_text(&payload);
            assert_eq!(
                copied
                    .as_slice()
                    .len(),
                payload.len()
            );

            let (number, _) = number_entry_text(OptionKind::Number, i64::MIN);
            assert_eq!(
                number.as_slice(),
                i64::MIN
                    .to_string()
                    .as_bytes()
            );

            with_string_array(
                &[(b"0", ARRAY_ELEMENT), (b"1", ARRAY_ELEMENT), (b"2", ARRAY_ELEMENT)],
                |option| {
                    let joined = option.to_bytes(&Utf8State::default(), None, false);
                    assert_eq!(
                        joined
                            .as_slice()
                            .len(),
                        ARRAY_ELEMENT.len() * 3 + 2
                    );
                },
            );
        }
    }
}
