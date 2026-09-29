use super::error::OptionError;
use super::name::OptionName;
use super::store::OptionStore;
use crate::command::cmd::CmdList;
use crate::command::cmd_parse::ParseError;
use crate::config::key_string::Key;
use crate::config::options::{OptionDef, OptionFlags, OptionKind};
use crate::platform::bytes::{c_string_bytes, try_build_bytes};
use crate::platform::compat::strtonum::strtonum;
use crate::terminal::colour::Colour;
use crate::terminal::style::StyleHyperlinkStore;
use bstr::{BStr, BString};
use nix::errno::Errno;
use std::collections::{BTreeMap, TryReserveError};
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
    pub(super) fn to_bytes(&self, definition: Option<&OptionDef>, numeric: bool) -> BString {
        let Some(definition) = definition else {
            return text_or_fatal(try_build_bytes(|message| message.bytes(self.string())), "xstrdup");
        };
        match definition.kind {
            OptionKind::String => {
                text_or_fatal(try_build_bytes(|message| message.bytes(self.string())), "xstrdup")
            }
            OptionKind::Command => {
                let command = self
                    .command()
                    .expect("command option is unset");
                BString::from(command.print(0))
            }
            OptionKind::Flag if numeric => {
                text_or_fatal(try_build_bytes(|message| write!(message, "{}", self.number())), "xvasprintf")
            }
            _ => definition.format_number(self.number()),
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
pub(super) fn text_or_fatal(built: Result<Vec<u8>, TryReserveError>, diagnostic: &str) -> BString {
    // A refused reservation is the ENOMEM the C allocators reported.
    let mut message = built.unwrap_or_else(|_| crate::fatal!(Errno::ENOMEM, "{diagnostic}"));
    let visible_length = c_string_bytes(&message).len();
    message.truncate(visible_length);
    BString::from(message)
}

impl OptionStore {
    /// Parses and stores text according to an option definition; rejected strings are rolled back.
    pub fn set_from_text(
        &mut self,
        links: &StyleHyperlinkStore,
        definition: Option<&'static OptionDef>,
        name: &[u8],
        value: Option<&[u8]>,
        append: bool,
        inherited_number: Option<i64>,
    ) -> Result<(), OptionError> {
        let name = c_string_bytes(name);
        let value = value.map(c_string_bytes);
        let kind = match definition {
            Some(definition) => definition.kind,
            None if OptionName::is_user(name) => OptionKind::String,
            None => return Err("bad option name".into()),
        };
        match (kind, definition) {
            (OptionKind::Flag, _) => return self.set_flag_from_text(name, value, inherited_number),
            (OptionKind::Choice, Some(definition)) => {
                return self.set_choice_from_text(definition, name, value, inherited_number);
            }
            _ => {}
        }
        let Some(value) = value else {
            return Err("empty value".into());
        };
        if matches!(kind, OptionKind::Command) {
            let command = CmdList::parse(value, None).map_err(OptionError::from)?;
            self.set_command(name, command);
            return Ok(());
        }
        match kind {
            OptionKind::String => {
                let old = self
                    .get_only(name)
                    .map(|entry| entry.to_bytes(None, false));
                let new = self
                    .set_string(name, value, append)
                    .to_bytes(None, false);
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
                        OptionError::new(|message| {
                            message.bytes(b"value is ");
                            message.bytes(error.as_bytes());
                            message.bytes(b": ");
                            message.bytes(value);
                        })
                    })?;
                self.set_number(name, number);
            }
            OptionKind::Key => {
                let key = match Key::from_name(value) {
                    Some(key) if key != Key::UNKNOWN => key,
                    _ => return Err(OptionError::quoting("bad key", value)),
                };
                // The parsed key's bits fit in i64; C stored them as a long long.
                self.set_number(name, key.bits() as i64);
            }
            OptionKind::Colour => {
                let colour =
                    Colour::parse_option(value).map_err(|_| OptionError::quoting("bad colour", value))?;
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
    ) -> Result<(), OptionError> {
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
            Some(text) => return Err(OptionError::quoting("bad value", text)),
        };
        self.set_number(name, flag as i64);
        Ok(())
    }

    fn set_choice_from_text(
        &mut self,
        definition: &OptionDef,
        name: &[u8],
        value: Option<&[u8]>,
        inherited_number: Option<i64>,
    ) -> Result<(), OptionError> {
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
        inherited_number.unwrap_or_else(|| {
            self.get_only(name)
                .map(|entry| entry.required_number(name))
                .or_else(|| OptionDef::find(name).map(|definition| definition.default_number))
                .expect("number option has a current value")
        })
    }
}

#[cfg(test)]
mod tests {
    mod options_string {
        //! Rendering options as text, against real `options` objects.

        use crate::app::log::{log_add_level, log_open};
        use crate::app::server::tests::message::global_options_guard;
        use crate::config::options::OptionEntry;
        use crate::platform::alloc_failure_harness::{
            arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root, run_child,
        };

        use super::super::*;

        const CHILD_ENV: &str = "SOMA_OPTIONS_STRING_ALLOC_CHILD";
        const CHILD_TEST: &str = "config::options::value::tests::options_string::allocation_failure_child";
        const LOG_PREFIX: &str = "tmux-options-string-";
        const PROCEEDED: &str = "proceeded";

        /// The value the copy path is armed against: long enough that its reservation
        /// is not a size the fixture or the log also asks for.
        const COPY_VALUE_LEN: usize = 4099;

        /// A table entry of one type, owned by the test rather than the options table.
        fn table_entry(name: &'static str, kind: OptionKind) -> OptionDef {
            OptionDef {
                name,
                kind,
                ..OptionDef::UNSPECIFIED
            }
        }

        /// One entry holding `number`, rendered both ways C could ask for it.
        fn number_entry_text(kind: OptionKind, number: i64) -> (BString, BString) {
            let _guard = global_options_guard();
            let mut options = Box::new(OptionStore::new(None));
            let definition = Box::leak(Box::new(table_entry("test-number", kind)));
            let option = options.insert_empty(definition);
            option.value = OptionValue::Number(number);
            let plain = option.to_bytes(None, false);
            let numeric = option.to_bytes(None, true);
            (plain, numeric)
        }

        /// One string entry holding `value`, rendered as text.
        fn string_entry_text(value: &[u8]) -> BString {
            string_entry_text_after(value, || {})
        }

        fn string_entry_text_after(value: &[u8], before_render: impl FnOnce()) -> BString {
            let _guard = global_options_guard();
            let stored = BString::from(value);
            let mut options = Box::new(OptionStore::new(None));
            let definition = Box::leak(Box::new(table_entry("test-string", OptionKind::String)));
            let option = options.insert_empty(definition);
            option.value = OptionValue::String(stored);
            before_render();
            option.to_bytes(None, false)
        }

        /// A string array holding `elements` in the given key order, plus whatever the
        /// body asks it for.
        fn with_string_array(elements: &[(&[u8], &[u8])], body: impl FnOnce(&mut OptionEntry)) {
            let _guard = global_options_guard();
            let mut options = OptionStore::new(None);
            let mut table = table_entry("test-array", OptionKind::String);
            table.flags = OptionFlags::ARRAY;
            let definition = Box::leak(Box::new(table));
            let option = options.insert_empty(definition);
            for &(key, value) in elements {
                if let Err(error) = option.array_set(key, value, false) {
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
            let mut options = Box::new(OptionStore::new(None));
            let mut definition = table_entry("test-choice", OptionKind::Choice);
            definition.choices = &["first", "second"];
            let definition = Box::leak(Box::new(definition));
            let option = options.insert_empty(definition);
            option.value = OptionValue::Number(1);
            let text = option.to_bytes(None, false);
            assert_eq!(text.as_slice(), b"second");
            drop(options);

            let mut options = Box::new(OptionStore::new(None));
            let definition = Box::leak(Box::new(table_entry("test-key", OptionKind::Key)));
            let option = options.insert_empty(definition);
            option.value = OptionValue::Number('a' as i64);
            let text = option.to_bytes(None, false);
            assert_eq!(
                text.as_slice(),
                &Key::from_char('a').name(false)[..],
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
            let core = crate::app::core::test_core();
            let mut definition = table_entry("test-command", OptionKind::Command);
            definition.default_string = Some("display-message hi");
            let definition = Box::leak(Box::new(definition));
            let prepared = definition.default_command();
            let mut options = core
                .global_options()
                .borrow_mut();
            let option = options.set_default_prepared(definition, prepared);

            let text = option.to_bytes(None, false);
            let printed = option
                .value
                .command()
                .expect("command option is set")
                .print(0);
            assert_eq!(text.as_slice(), printed, "the owned value must be the printer's text");
        }

        #[test]
        fn arrays_join_elements_with_one_space_in_key_order() {
            with_string_array(&[(b"0", b"zero"), (b"2", b"two"), (b"1", b"one")], |option| {
                let joined = option.to_bytes(None, false);
                assert_eq!(joined.as_slice(), b"zero one two");
            });
        }

        /// An element that renders as nothing still takes its place in the join, so the
        /// separators keep counting the elements.
        #[test]
        fn empty_elements_keep_their_place_in_the_join() {
            with_string_array(&[(b"0", b""), (b"1", b"one"), (b"2", b"")], |option| {
                let joined = option.to_bytes(None, false);
                assert_eq!(joined.as_slice(), b" one ");
            });
        }

        #[test]
        fn empty_array_and_unusable_keys_render_as_the_empty_value() {
            with_string_array(&[], |option| {
                assert_eq!(
                    option
                        .to_bytes(None, false)
                        .as_slice(),
                    b"",
                    "an array with no elements has no text"
                );
                assert_eq!(
                    option
                        .to_bytes(Some(b"0"), false)
                        .as_slice(),
                    b"",
                    "a missing key has no text"
                );
                assert_eq!(
                    option
                        .to_bytes(Some(b""), false)
                        .as_slice(),
                    b"",
                    "an unusable key has no text"
                );
            });

            with_string_array(&[(b"0", b"zero")], |option| {
                assert_eq!(
                    option
                        .to_bytes(Some(b"0"), false)
                        .as_slice(),
                    b"zero",
                    "a present key still renders its element"
                );
            });
        }

        /// The reservation the armed case refuses, taken from the same allocator the
        /// writer uses rather than from the requested length.
        fn reservation_size(bytes: usize) -> usize {
            let mut probe = Vec::<u8>::new();
            probe
                .try_reserve(bytes)
                .expect("probe reserve");
            probe.capacity()
        }

        fn array_join_reservation_size() -> usize {
            let mut probe = Vec::new();
            for index in 0..3 {
                if index != 0 {
                    probe.push(b' ');
                }
                probe.extend_from_slice(ARRAY_ELEMENT);
            }
            probe.capacity()
        }

        #[test]
        fn copy_allocation_failure_exits_like_xstrdup() {
            // The copied branches are the ones C reached through `xstrdup`.
            prove_fatal(
                "options-string-copy",
                reservation_size(COPY_VALUE_LEN),
                "fatal: Cannot allocate memory: xstrdup",
            );
        }

        #[test]
        fn number_allocation_failure_exits_like_xvasprintf() {
            // The formatted branches are the ones C reached through `xasprintf`.
            prove_fatal(
                "options-string-number",
                reservation_size(
                    i64::MIN
                        .to_string()
                        .len(),
                ),
                "fatal: Cannot allocate memory: xvasprintf",
            );
        }

        #[test]
        fn array_join_allocation_failure_exits_like_xvasprintf() {
            prove_fatal(
                "options-string-array",
                array_join_reservation_size(),
                "fatal: Cannot allocate memory: xvasprintf",
            );
        }

        /// Negative control: the same child and the same payloads with only the refused
        /// reservation removed, so the fatal exits above are attributable to the
        /// injected failure rather than to the fixture.
        #[test]
        fn rendering_succeeds_without_the_injected_failure() {
            let run_root = new_run_root("options-string-control");

            let output = run_child(&run_root, CHILD_ENV, CHILD_TEST, reservation_size(COPY_VALUE_LEN), None);
            let log = child_log(&run_root, LOG_PREFIX);

            assert_eq!(
                output
                    .status
                    .code(),
                Some(0),
                "control child did not finish normally: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            assert!(
                !log.contains("fatal:"),
                "control child reported a fatal without an injected failure:\n{log}",
            );
            assert!(
                run_root
                    .join(PROCEEDED)
                    .is_file(),
                "control child never rendered the options",
            );

            std::fs::remove_dir_all(&run_root).expect("failed to clean options-string allocation directory");
        }

        fn prove_fatal(case: &str, fail_size: usize, expected_fatal: &str) {
            let run_root = new_run_root(case);
            let preload = compile_interposer(&run_root);

            let output = run_child(&run_root, CHILD_ENV, CHILD_TEST, fail_size, Some(&preload));
            let log = child_log(&run_root, LOG_PREFIX);

            assert_eq!(
                output
                    .status
                    .code(),
                Some(1),
                "{case} refused allocation did not exit like fatal: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                !stderr.contains("memory allocation of"),
                "{case} aborted in the allocator instead of exiting like fatal:\n{stderr}",
            );
            assert_timestamped_fatal(&log, expected_fatal);
            assert!(
                !run_root
                    .join(PROCEEDED)
                    .exists(),
                "{case} proceeded after a refused allocation",
            );

            std::fs::remove_dir_all(&run_root).expect("failed to clean options-string allocation directory");
        }

        /// Elements chosen so the joined length is distinctive, and so the join's own
        /// buffer is the reservation the array case refuses.
        const ARRAY_ELEMENT: &[u8] = b"0123456789012345678901234567890123456789012345678901234567890123";
        const ARRAY_JOIN_LEN: usize = 64 * 3 + 2;

        /// Same real options for the injected failures and the control. Arm after the
        /// log and the fixtures are in place so the one-shot refusal hits a rendering
        /// reservation rather than setup.
        #[test]
        fn allocation_failure_child() {
            if std::env::var_os(CHILD_ENV).is_none() {
                return;
            }
            log_add_level();
            log_open(b"options-string");
            // The payload itself is as long as the refused reservation, so it is built
            // before arming: only a rendering allocation may meet the injected failure.
            let payload = vec![b'v'; COPY_VALUE_LEN];
            let copied = string_entry_text_after(&payload, arm_interposer);
            assert_eq!(
                copied
                    .as_slice()
                    .len(),
                COPY_VALUE_LEN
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
                    let joined = option.to_bytes(None, false);
                    assert_eq!(
                        joined
                            .as_slice()
                            .len(),
                        ARRAY_JOIN_LEN
                    );
                },
            );

            std::fs::write(PROCEEDED, b"1").expect("failed to record options-string progress");
        }
    }
}
