//! Parsed argument storage and command-tree copying/printing from tmux `arguments.c`.
//! Flag syntax and positional acceptance rules live in `argument_parse_spec`.

use super::args_copy_frame::ArgsCopyFrame;
use super::command_printer::CommandPrinter;
use super::{ArgString, ArgValue, CmdList, ListGroupIssuer};
use crate::kernel::error::{CommandError, NumberRefusal, Result};
use crate::kernel::number::{parse_number, parse_percentage};
use crate::log_debug;
use crate::platform::log::LogBytes;

use crate::text::width::WidthTable;
use bstr::{BStr, BString};
use smallvec::SmallVec;
use std::mem;
use std::rc::Rc;

/// One flag as it was given: how many times, and with which values.
/// Mirrors `struct args_entry`; the first occurrence fixes the optional-value mark.
pub(crate) struct ArgEntry {
    flag: u8,
    /// Whether the occurrence that created the entry left out an optional
    /// value; later occurrences do not change it.
    optional_value: bool,
    /// Times the flag appeared. A flag given without a value counts here
    /// without adding a value, so this can exceed `values.len()`.
    count: u32,
    /// Values in the order they were given.
    values: SmallVec<[ArgValue; 1]>,
}

impl ArgEntry {
    /// Returns the flag byte identifying this entry.
    pub(crate) fn flag(&self) -> u8 {
        self.flag
    }

    /// Reports whether the first occurrence omitted its optional value.
    pub(crate) fn optional_value(&self) -> bool {
        self.optional_value
    }

    /// Returns the occurrence count, including occurrences without values.
    pub(crate) fn count(&self) -> u32 {
        self.count
    }

    /// Borrows the retained flag values in occurrence order.
    pub(crate) fn values(&self) -> &SmallVec<[ArgValue; 1]> {
        &self.values
    }
}

/// A command's parsed arguments: its flags and the positional values after
/// them.
/// Mirrors `struct args`; owns values while command-block values share their lists.
#[derive(Default)]
pub struct Args {
    /// Sorted by flag byte: printing and the hook payload walk flags in byte
    /// order, as the C tree did.
    flags: SmallVec<[ArgEntry; 2]>,
    values: SmallVec<[ArgValue; 2]>,
}

impl Args {
    /// Records one occurrence of `flag`, keeping `value` unless it is absent
    /// or of no kind. `optional_value` only takes effect when this is the
    /// flag's first occurrence.
    /// Port of `args_set()`; insertion preserves the byte-sorted flag walk.
    pub fn set(&mut self, flag: u8, value: Option<ArgValue>, optional_value: bool) {
        let index = match self
            .flags
            .binary_search_by_key(&flag, |entry| entry.flag)
        {
            Ok(index) => index,
            Err(index) => {
                self.flags
                    .insert(
                        index,
                        ArgEntry {
                            flag,
                            optional_value,
                            count: 0,
                            values: SmallVec::new(),
                        },
                    );
                index
            }
        };
        let entry = &mut self.flags[index];
        entry.count += 1;
        if let Some(value) = value
            && !matches!(value, ArgValue::None)
        {
            entry
                .values
                .push(value);
        }
    }

    /// Finds the entry without changing the byte order shared by all flag walks.
    /// Port of `args_find()`; missing flags have no entry.
    pub(super) fn flag_entry(&self, flag: u8) -> Option<&ArgEntry> {
        let index = self
            .flags
            .binary_search_by_key(&flag, |entry| entry.flag)
            .ok()?;
        Some(&self.flags[index])
    }

    /// The last value given for `flag`, which is what a single-valued flag
    /// means.
    #[inline]
    fn last_value(&self, flag: u8) -> Option<&ArgValue> {
        self.flag_entry(flag)?
            .values
            .last()
    }

    /// How many times `flag` appeared, including occurrences without a value.
    #[inline]
    #[must_use]
    pub fn flag_count(&self, flag: u8) -> u32 {
        self.flag_entry(flag)
            .map_or(0, |entry| entry.count)
    }

    /// The last string value given for `flag`.
    #[inline]
    #[must_use]
    pub fn get(&self, flag: u8) -> Option<&BStr> {
        self.last_value(flag)?
            .string()
    }

    /// The flags that were given, in byte order.
    #[inline]
    pub fn flags(&self) -> impl Iterator<Item = u8> + '_ {
        self.flags
            .iter()
            .map(|entry| entry.flag)
    }

    /// Borrows complete flag entries in byte order without copying their values.
    pub(crate) fn flag_entries(&self) -> &[ArgEntry] {
        &self.flags
    }

    /// The values given for `flag`, in occurrence order.
    /// Ports the `args_first_value()`/`args_next_value()` walk; missing flags yield an empty slice.
    #[inline]
    #[must_use]
    pub fn flag_values(&self, flag: u8) -> &[ArgValue] {
        self.flag_entry(flag)
            .map_or(&[], |entry| {
                entry
                    .values
                    .as_slice()
            })
    }

    /// The number of positional values.
    #[inline]
    #[must_use]
    pub fn count(&self) -> usize {
        self.values
            .len()
    }

    /// The positional values in order.
    #[inline]
    #[must_use]
    pub fn values(&self) -> &[ArgValue] {
        &self.values
    }

    /// Mutably borrows positional storage without changing flag entries.
    pub(crate) fn values_mut(&mut self) -> &mut SmallVec<[ArgValue; 2]> {
        &mut self.values
    }

    /// Positional value `index`, if present.
    #[inline]
    #[must_use]
    pub fn value(&self, index: usize) -> Option<&ArgValue> {
        self.values
            .get(index)
    }

    /// Positional value `index` as bytes, including a printed command block.
    #[inline]
    #[must_use]
    pub fn string(&self, index: usize) -> Option<&BStr> {
        Some(
            self.value(index)?
                .text(),
        )
    }

    /// A copy with `%1`, `%2`… in every value replaced by `words`.
    ///
    /// The copy is rebuilt one occurrence at a time, so an optional-value
    /// mark is not carried over and a flag with values counts only those
    /// values.
    /// Port of `args_copy()` with an explicit frame for nested command lists.
    pub fn copy_with_template(
        &self,
        issuer: &ListGroupIssuer,
        widths: &Rc<WidthTable>,
        words: &[BString],
    ) -> Args {
        // Step 1: keep the destination outside the frame, just as the list copier does.
        let mut copy = Args::default();
        let mut frame = ArgsCopyFrame::new(self, &mut copy, words);
        // Step 2: fill values in order, letting the list copier handle each block's descendants.
        while let Some(list) = frame.next_child(&mut copy, words) {
            frame.accept(&mut copy, ArgValue::from(Rc::new(list.copy_with_template(issuer, widths, words))));
        }
        copy
    }

    /// Removes both kinds of block edges before the command's fields are dropped.
    /// Transfers each list to the iterative drop worklist instead of recursively releasing descendants.
    pub(super) fn drain_command_lists(&mut self, pending: &mut Vec<Rc<CmdList>>) {
        let flag_values = self
            .flags
            .iter_mut()
            .flat_map(|entry| {
                entry
                    .values
                    .iter_mut()
            });
        for value in self
            .values
            .iter_mut()
            .chain(flag_values)
        {
            if let ArgValue::Commands(list) = mem::take(value) {
                pending.push(list);
            }
        }
    }

    /// The arguments the way the parser would accept them back.
    pub fn print(&self, utf8: &WidthTable) -> Vec<u8> {
        CommandPrinter::arguments(self, utf8)
    }

    /// Port of `args_parse_flag_argument()`: takes a flag's word tail, else the next word.
    /// `following` begins at cursor `i`; accepted separate values move out and increment that cursor.
    /// An optional value is omitted if absent or flag-like, but a non-string value is always refused.
    /// Required missing values are refused without recording the flag.
    ///
    /// # Errors
    /// Returns the original missing-value or non-string flag diagnostic without consuming a refused word.
    pub(super) fn parse_flag_argument(
        &mut self,
        following: &mut [ArgValue],
        i: &mut usize,
        rest: &[u8],
        flag: u8,
        optional_argument: bool,
    ) -> Result<()> {
        // Step 1: choose the attached or following value before recording an accepted flag.
        let value = if !rest.is_empty() {
            ArgValue::String(ArgString::from(rest))
        } else {
            match following.first_mut() {
                Some(value @ ArgValue::String(_)) if !(optional_argument && looks_like_flag(value.text())) => {
                    *i += 1;
                    mem::take(value)
                }
                Some(ArgValue::String(_)) | None if !optional_argument => {
                    return Err(CommandError::ArgumentsFlagArgumentMissing {
                        flag,
                    }
                    .into());
                }
                // Nothing follows, or an optional value would take the next flag.
                Some(ArgValue::String(_)) | None => {
                    log_debug!("args_parse_flag_argument: -{} (optional)", LogBytes::new(&[flag]));
                    self.set(flag, None, true);
                    return Ok(());
                }
                Some(_) => {
                    return Err(CommandError::ArgumentsFlagArgumentNotString {
                        flag,
                    }
                    .into());
                }
            }
        };
        // Step 2: log and store exactly once, after any separate word has moved out.
        log_debug!("args_parse_flag_argument: -{} = {}", LogBytes::new(&[flag]), LogBytes::new(value.text()));
        self.set(flag, Some(value), false);
        Ok(())
    }

    /// The last value of `flag` for the number parsers. A flag that is not
    /// there is "missing"; one given without a value is `valueless`.
    /// Shared lookup for `args_strtonum()` and `args_percentage()`, borrowing cached block text if present.
    pub fn number_text(&self, flag: u8, valueless: NumberRefusal) -> std::result::Result<&BStr, NumberRefusal> {
        let entry = self
            .flag_entry(flag)
            .ok_or(NumberRefusal::Missing)?;
        let value = entry
            .values
            .last()
            .ok_or(valueless)?;
        Ok(value.text())
    }

    /// The last value of `flag` parsed as a number in `min_value..=max_value`.
    /// Port of `args_strtonum()`; absent/valueless flags return `Missing`, otherwise parsing retains range errors.
    pub fn number(&self, flag: u8, min_value: i64, max_value: i64) -> std::result::Result<i64, NumberRefusal> {
        let value = self.number_text(flag, NumberRefusal::Missing)?;
        parse_number(value, min_value, max_value)
    }

    /// The last value of `flag` parsed as a number or percentage of `current_value`.
    /// Port of `args_percentage()`; absent flags are `Missing`, while valueless/empty values are `Empty`.
    pub fn percentage(
        &self,
        flag: u8,
        min_value: i64,
        max_value: i64,
        current_value: i64,
    ) -> std::result::Result<i64, NumberRefusal> {
        let value = self.number_text(flag, NumberRefusal::Empty)?;
        parse_percentage(value, min_value, max_value, current_value)
    }
}

/// Whether a word would be read as a flag rather than as an optional value:
/// `-` followed by `-` or a letter, as in `args_parse_flag_argument()`.
///
/// C asked `isalpha`, which in the C locale and the UTF-8 locales tmux runs
/// in holds for ASCII letters only (checked by a differential run).
fn looks_like_flag(word: &[u8]) -> bool {
    let bytes = word;
    bytes.first() == Some(&b'-')
        && bytes
            .get(1)
            .is_some_and(|&next| next == b'-' || next.is_ascii_alphabetic())
}

#[cfg(test)]
mod tests {
    //! The exact bytes a set of arguments prints as.
    //!
    //! `args_print` is the half of the command round trip that the parser has to be
    //! able to read back, so every case here pins the serialization rather than a
    //! shape: flag grouping and repeats, the `--` that closes an optional value,
    //! the separators between argument values, and the escaping each value keeps.
    //!
    //! Cases build a real `Args` through its own entry points, because what is
    //! printed depends on the flag order and on the value list the parser would
    //! have produced.

    use smallvec::smallvec;
    use std::ffi::{CStr, CString};

    use super::*;
    use crate::app::core::CoreState;
    use crate::app::core::test_support::test_core;
    use crate::command::parser::CommandParseInput;
    use crate::kernel::error::Message;
    use crate::kernel::number::{parse_number, parse_percentage};
    use crate::language::{ArgumentParseKind, ArgumentParseSpec};
    use crate::language::{CmdListPrint, Command};
    use crate::platform::bytes::c_string_bytes;
    use crate::platform::command_words::{args_escape, args_escape_into};
    use crate::platform::text_diagnostics::WidthTableExt;
    use crate::text::vis::VisFlags;

    fn positional_words(args: &Args) -> Vec<&BStr> {
        args.values()
            .iter()
            .filter_map(|value| match value {
                ArgValue::None => None,
                _ => Some(BStr::new(c_string_bytes(value.text()))),
            })
            .collect()
    }

    fn number_message(result: std::result::Result<i64, NumberRefusal>) -> std::result::Result<i64, Vec<u8>> {
        result.map_err(|refusal| refusal.message())
    }

    /// Given raw words around the inline limit, when parsed and copied, then bytes and long storage are shared.
    #[test]
    fn word_storage() {
        let core = crate::app::core::test_support::test_core();
        let spec = ArgumentParseSpec {
            template: c"t:",
            lower: 1,
            upper: 1,
            cb: None,
        };
        for length in [0, 1, 23, 24, 4096] {
            let mut bytes = vec![0xff; length];
            if length > 1 {
                bytes[1] = 0;
            }
            for word in [
                ArgString::from(bytes.as_slice()),
                ArgString::from(bytes.clone()),
                ArgString::from(BString::from(bytes.as_slice())),
            ] {
                let value = ArgValue::String(word);
                let mut values = [ArgValue::from(c"cmd"), ArgValue::from(c"-t"), value.clone(), value.clone()];
                let args = spec
                    .parse(&mut values, b"cmd", b"")
                    .unwrap();
                let copy = args.copy_with_template(
                    core.client_borrow()
                        .queue()
                        .list_groups(),
                    core.mux_borrow()
                        .widths(),
                    &[BString::from(b"unused")],
                );
                for text in [args.get(b't'), args.string(0), copy.get(b't'), copy.string(0)] {
                    let text = text.unwrap();
                    assert_eq!(text, BStr::new(&bytes));
                    if length > 23 {
                        assert_eq!(
                            text.as_ptr(),
                            value
                                .text()
                                .as_ptr()
                        );
                    }
                }
            }
        }
    }

    /// Given out-of-order repeated flags, when read, printed and copied, then ordering and first marks survive.
    #[test]
    fn flag_order() {
        let core = crate::app::core::test_support::test_core();
        let mux = core.mux_borrow();
        let mut args = Args::default();
        args.set(b'z', None, true);
        args.set(b'A', Some(ArgValue::from(c"%1")), false);
        args.set(b't', Some(ArgValue::from(c"%2")), false);
        args.set(b'a', None, false);
        args.set(b'A', Some(ArgValue::from(c"raw-\xff")), false);
        args.set(b'z', Some(ArgValue::from(c"%1")), false);
        args.set(b'a', Some(ArgValue::None), true);
        args.set(b'A', None, true);
        args.set(b't', None, false);
        args.set(b'z', None, true);

        assert_eq!(
            args.flags()
                .collect::<Vec<_>>(),
            b"Aatz"
        );
        let cases: &[(u8, u32, &[&[u8]])] = &[
            (b'A', 3, &[b"%1", b"raw-\xff"]),
            (b'a', 2, &[]),
            (b't', 2, &[b"%2"]),
            (b'z', 3, &[b"%1"]),
            (b'x', 0, &[]),
        ];
        for &(flag, count, expected) in cases {
            assert_eq!(args.flag_count(flag), count);
            let flag_values = args.flag_values(flag);
            let values: Vec<_> = flag_values
                .iter()
                .map(ArgValue::string)
                .collect();
            let expected_values: Vec<_> = expected
                .iter()
                .map(|value| Some(BStr::new(value)))
                .collect();
            assert_eq!(values, expected_values);
            assert_eq!(
                args.get(flag),
                expected
                    .last()
                    .map(BStr::new)
            );
        }
        assert_eq!(args.print(mux.widths()), b"-aa -A \"%1\" -A raw-\\377 -t \"%2\" -z --");

        let copy = args.copy_with_template(
            core.client_borrow()
                .queue()
                .list_groups(),
            mux.widths(),
            &[BString::from(b"one"), BString::from(b"two")],
        );
        assert_eq!(
            copy.flags()
                .collect::<Vec<_>>(),
            b"Aatz"
        );
        for (flag, count) in [(b'A', 2), (b'a', 2), (b't', 1), (b'z', 1)] {
            assert_eq!(copy.flag_count(flag), count);
        }
        assert_eq!(copy.print(mux.widths()), b"-aa -A one -A raw-\\377 -t two -z one");
    }

    /// Given more than two positions with a block, when parsed and copied, then values, words and bytes agree.
    #[test]
    fn positional_order() {
        let core = crate::app::core::test_support::test_core();
        let mux = core.mux_borrow();
        let block = crate::command::parser::parse(core.command_borrow(), b"send-keys '%2'", None).unwrap();
        let mut values = [
            ArgValue::from(c"cmd"),
            ArgValue::from(c"%1"),
            ArgValue::from(c"raw-\xff"),
            ArgValue::from(Rc::clone(&block)),
            ArgValue::from(c"tail"),
        ];
        let spec = ArgumentParseSpec {
            template: c"",
            lower: 0,
            upper: u32::MAX,
            cb: Some(|_, _, _| Ok(ArgumentParseKind::ARGS_PARSE_COMMANDS_OR_STRING)),
        };
        let args = spec
            .parse(&mut values, b"cmd", b"")
            .unwrap();
        let positions = args.values();
        assert_eq!(positions.len(), 4);
        assert_eq!(positions[0].string(), Some(BStr::new(b"%1")));
        assert_eq!(positions[1].string(), Some(BStr::new(b"raw-\xff")));
        let ArgValue::Commands(retained) = &positions[2] else {
            panic!("positional block retained");
        };
        assert!(Rc::ptr_eq(retained, &block));
        assert_eq!(positions[3].string(), Some(BStr::new(b"tail")));
        assert_eq!(
            positional_words(&args),
            [BStr::new(b"%1"), BStr::new(b"raw-\xff"), BStr::new(b"send-keys \"%2\""), BStr::new(b"tail")]
        );
        assert_eq!(args.print(mux.widths()), b"\"%1\" raw-\\377 { send-keys \"%2\" } tail");

        let copy = args.copy_with_template(
            core.client_borrow()
                .queue()
                .list_groups(),
            mux.widths(),
            &[BString::from(b"one"), BString::from(b"two")],
        );
        assert_eq!(
            copy.values()
                .len(),
            4
        );
        assert_eq!(
            positional_words(&copy),
            [BStr::new(b"one"), BStr::new(b"raw-\xff"), BStr::new(b"send-keys two"), BStr::new(b"tail")]
        );
        assert_eq!(copy.print(mux.widths()), b"one raw-\\377 { send-keys two } tail");
    }

    #[test]
    fn positional_words_omit_empty_slots_and_keep_empty_raw_and_nul_cut_strings() {
        let args = Args {
            flags: SmallVec::new(),
            values: smallvec![
                ArgValue::None,
                ArgValue::String(ArgString::default()),
                ArgValue::String(ArgString::from(b"\xff")),
                ArgValue::String(ArgString::from(b"before\0after")),
            ],
        };
        let words = positional_words(&args);
        assert_eq!(words, [BStr::new(b""), BStr::new(b"\xff"), BStr::new(b"before")]);
    }

    /// The printed arguments, as the bytes a caller reads through the returned C
    /// string. The result is released here, on the caller's side of the contract.
    fn printed(args: &Args) -> Vec<u8> {
        args.print(&WidthTable::default())
    }

    /// Arguments holding only positional words.
    fn with_vector(items: &[&CStr]) -> Args {
        Args {
            values: items
                .iter()
                .map(|item| ArgValue::from(*item))
                .collect(),
            ..Default::default()
        }
    }

    /// The bytes a single argument prints as, which is the whole message when
    /// there are no flags.
    fn printed_argument(text: &CStr) -> Vec<u8> {
        printed(&with_vector(&[text]))
    }

    #[test]
    fn no_arguments_print_as_nothing() {
        assert_eq!(printed(&Args::default()), b"");
    }

    mod print_growth {
        use super::*;

        /// Given a long positional word and repeated flags, when printed, then the whole message is retained.
        #[test]
        fn long_words_follow_the_complete_flag_group() {
            // Given
            let word = vec![b'a'; 4099];
            let mut args = Args::default();
            args.set(b'v', None, false);
            args.set(b'v', None, false);
            args.values
                .push(ArgValue::String(ArgString::from(word.clone())));
            let mut expected = b"-vv ".to_vec();
            expected.extend_from_slice(&word);
            // When
            let actual = printed(&args);
            // Then
            assert_eq!(actual, expected);
        }
    }

    /// Flags without values share one `-` group, and a flag given more than once
    /// is printed that many times so `-vvv` survives the round trip.
    #[test]
    fn valueless_flags_share_one_group_and_keep_their_repeats() {
        let mut args = Args::default();
        args.set(b'a', None, false);
        args.set(b'v', None, false);
        args.set(b'v', None, false);
        args.set(b'v', None, false);

        assert_eq!(printed(&args), b"-avvv");
    }

    /// A flag is repeated in front of each of its values, which is the only form
    /// the parser reads back as the same list.
    #[test]
    fn a_flag_with_several_values_is_repeated_before_each() {
        let mut args = Args::default();
        args.set(b't', Some(ArgValue::from(c"first")), false);
        args.set(b't', Some(ArgValue::from(c"second")), false);

        assert_eq!(printed(&args), b"-t first -t second");
    }

    /// The valueless group comes first whatever the flag letters are, so a flag
    /// with a value never lands inside it.
    #[test]
    fn valued_flags_follow_the_valueless_group() {
        let mut args = Args::default();
        // 'a' sorts before 't' and 'z' after it, so neither order is incidental.
        args.set(b'z', None, false);
        args.set(b'a', None, false);
        args.set(b't', Some(ArgValue::from(c"target")), false);

        assert_eq!(printed(&args), b"-az -t target");
    }

    /// A flag whose value is optional prints bare, and an argument after it would
    /// otherwise be read as that value, so `--` closes it.
    #[test]
    fn a_trailing_optional_value_flag_is_closed_with_a_separator() {
        let mut args = with_vector(&[c"argument"]);
        args.set(b'p', None, true);

        assert_eq!(printed(&args), b"-p -- argument");
    }

    /// `--` follows the last entry printed, not the last optional one, so a valued
    /// flag after it leaves nothing open to close.
    #[test]
    fn a_valued_flag_after_the_optional_one_needs_no_separator() {
        let mut args = with_vector(&[c"argument"]);
        args.set(b'p', None, true);
        args.set(b't', Some(ArgValue::from(c"target")), false);

        assert_eq!(printed(&args), b"-p -t target argument");
    }

    /// A value of no type contributes nothing but is still separated from its
    /// neighbours, which leaves the run of spaces the C string had.
    #[test]
    fn a_value_without_a_type_prints_only_its_separator() {
        let mut args = with_vector(&[c"before", c"ignored", c"after"]);
        args.values[1] = ArgValue::None;

        assert_eq!(printed(&args), b"before  after");
    }

    /// A nested command list prints as the braced form the parser accepts.
    #[test]
    fn a_command_list_value_prints_inside_braces() {
        let _core = crate::app::core::test_support::test_core();
        // An empty list is the one whose inner text needs no parser to produce,
        // which leaves the braces and their separators as the whole message.
        let cmdlist = Rc::new(CmdList::new(
            _core
                .client_borrow()
                .queue()
                .list_groups(),
            _core
                .mux_borrow()
                .widths(),
        ));
        let mut args = Args::default();
        args.values
            .push(ArgValue::from(Rc::clone(&cmdlist)));

        let mut expected = b"{ ".to_vec();
        expected.extend_from_slice(&cmdlist.print(CmdListPrint::empty()));
        expected.extend_from_slice(b" }");

        assert_eq!(expected, b"{  }");
        assert_eq!(printed(&args), expected);
    }

    /// Each escaping rule is `args_escape`'s; these cases pin which of them the
    /// values a real command carries actually meet on the way through
    /// `args_print`.
    #[test]
    fn arguments_keep_the_escaping_the_parser_reads_back() {
        // An empty argument would vanish without quotes.
        assert_eq!(printed_argument(c""), b"''");
        // A lone `~` would be a home directory to the parser.
        assert_eq!(printed_argument(c"~"), b"\\~");
        // A space forces quoting, and double quotes are tried first.
        assert_eq!(printed_argument(c"echo hi"), b"\"echo hi\"");
        // `%` and `#` are in the double-quoted set too, so a pane target and a
        // status format are quoted even though neither holds a space.
        assert_eq!(printed_argument(c"%1"), b"\"%1\"");
        assert_eq!(printed_argument(c"#[fg=red]#S"), b"\"#[fg=red]#S\"");
        // Only an argument that holds a `"` and none of the double-quoted set
        // falls through to single quotes.
        assert_eq!(printed_argument(c"say\"hi\""), b"'say\"hi\"'");
        // A `"` together with a space is double quoted after all, with the inner
        // quotes escaped.
        assert_eq!(printed_argument(c"say \"hi\""), b"\"say \\\"hi\\\"\"");
        // A plain word needs nothing, including one that looks like a flag: the
        // parser stops reading flags at the first argument anyway.
        assert_eq!(printed_argument(c"plain"), b"plain");
        assert_eq!(printed_argument(c"-x"), b"-x");
    }

    /// The message is bytes, not text: whatever `args_escape` produces is appended
    /// unchanged, with no UTF-8 round trip in between.
    #[test]
    fn an_argument_is_appended_as_the_bytes_it_escapes_to() {
        let raw = CString::new(*b"caf\xe9 au lait").expect("no NUL in the raw argument");

        let escaped = args_escape(&WidthTable::default(), raw.to_bytes());

        assert_eq!(printed_argument(&raw), escaped);
    }

    /// Given a long argument, when printed, then it is returned whole.
    #[test]
    fn long_arguments_print_whole() {
        // Given
        let text = CString::new(vec![b'x'; 6151]).expect("no NUL in the argument");
        let args = with_vector(&[&text]);
        // When
        let message = printed(&args);
        // Then
        assert_eq!(message, text.as_bytes(), "the argument did not print whole");
    }

    #[test]
    fn byte_accessors_cover_empty_non_utf8_nul_cut_and_missing_values() {
        let cut = CStr::from_bytes_until_nul(b"before\0after").expect("fixture has a NUL");
        let raw = c"\xe9\xff";
        let mut args = Args::default();
        args.set(b'e', Some(ArgValue::from(c"")), false);
        args.set(b'r', Some(ArgValue::from(raw)), false);
        args.set(b'r', Some(ArgValue::from(cut)), false);
        args.values = smallvec![ArgValue::from(c""), ArgValue::from(raw), ArgValue::from(cut)];

        assert_eq!(args.flag_count(b'r'), 2);
        assert_eq!(args.flag_count(b'x'), 0);
        assert_eq!(args.get(b'e'), Some(BStr::new(b"")));
        assert_eq!(args.get(b'r'), Some(BStr::new(b"before")));
        assert_eq!(args.get(b'x'), None);
        let repeated: Vec<&BStr> = args
            .flag_values(b'r')
            .iter()
            .map(|value| {
                value
                    .string()
                    .expect("flag values are strings")
            })
            .collect();
        assert_eq!(repeated, [BStr::new(b"\xe9\xff"), BStr::new(b"before")]);
        assert!(
            args.flag_values(b'x')
                .is_empty()
        );
        assert_eq!(
            args.flags()
                .collect::<Vec<_>>(),
            [b'e', b'r']
        );

        assert_eq!(args.count(), 3);
        assert_eq!(
            args.values()
                .len(),
            3
        );
        assert_eq!(
            args.value(1)
                .and_then(ArgValue::string),
            Some(BStr::new(b"\xe9\xff"))
        );
        assert_eq!(args.string(0), Some(BStr::new(b"")));
        assert_eq!(args.string(2), Some(BStr::new(b"before")));
        assert_eq!(args.string(3), None);
        assert_eq!(ArgValue::None.string(), None);
    }

    #[test]
    fn number_messages_stay_distinct() {
        let mut args = Args::default();
        args.set(b'n', Some(ArgValue::from(c" 12")), false);
        args.set(b'p', Some(ArgValue::from(c"50%")), false);
        args.set(b'e', None, false);

        assert_eq!(number_message(parse_number(b" 12", 0, 20)), Ok(12));
        assert_eq!(number_message(parse_number(b"\xff", 0, 20)), Err(b"invalid".to_vec()));
        assert_eq!(number_message(parse_number(b"12\0ignored", 0, 20)), Err(b"invalid".to_vec()));
        assert_eq!(number_message(parse_percentage(b"50%", 0, 1000, 200)), Ok(100));
        assert_eq!(number_message(args.number(b'n', 0, 20)), Ok(12));
        assert_eq!(number_message(args.number(b'x', 0, 20)), Err(b"missing".to_vec()));
        assert_eq!(number_message(args.percentage(b'p', 0, 1000, 200)), Ok(100));
        assert_eq!(number_message(args.percentage(b'e', 0, 1000, 200)), Err(b"empty".to_vec()));
    }

    mod escape_append {
        use super::*;
        use crate::command::table::cmd_find;

        fn words() -> Vec<Vec<u8>> {
            let mut words: Vec<_> = [
                b"".as_slice(),
                b"plain",
                b"~plain",
                b"~ home",
                b"~\"quoted\"",
                b"~\tcontrol",
                b"~ \xff",
                b"~\"\xff",
                b"$HOME",
                b"$_",
                b"${name}",
                b"$1",
                b"end$",
                b"say \"$HOME\"",
                b"tabs\tand\nnewlines\r\x1b\x7f",
                b"\x001",
                b"before\0after",
                "caf\u{e9} \u{4e16}\u{754c} \u{1f600} e\u{301}".as_bytes(),
                b"\xff",
                b"\xc2",
                b"\xe4\xb8",
                b"\xf0\x9f\x98",
                b"\xe4A\xff",
                b"\xed\xa0\x80",
                b"\xc0\x80",
            ]
            .into_iter()
            .map(<[u8]>::to_vec)
            .collect();
            for byte in 0..=u8::MAX {
                words.push(vec![byte]);
                words.push(vec![b'a', byte, b'z']);
            }
            words.push(vec![b'x'; 16_384]);
            words
        }

        /// Given raw words and existing output, when escaped into it, then the prefix and escaped bytes match.
        #[test]
        fn equivalent() {
            let fixture = test_core();
            let mux = fixture.mux_borrow();
            let prefix = b"existing\0output\\";
            let mut out = prefix.to_vec();
            for word in words() {
                let expected = args_escape(mux.widths(), &word);
                out.truncate(prefix.len());
                args_escape_into(mux.widths(), &word, &mut out);
                assert_eq!(&out[..prefix.len()], prefix);
                assert_eq!(&out[prefix.len()..], expected, "{}", word.escape_ascii());
                assert!(!expected.contains(&0), "{}", word.escape_ascii());
                args_escape_into(mux.widths(), &word, &mut out);
                assert_eq!(&out[prefix.len() + expected.len()..], expected, "{}", word.escape_ascii());
            }
        }

        /// Given arbitrary leading bytes, when strvis escapes a word, then only a leading tilde stays a tilde.
        #[test]
        fn home_prefix() {
            let fixture = test_core();
            let flags = VisFlags::OCTAL | VisFlags::CSTYLE | VisFlags::TAB | VisFlags::NL;
            for mut word in words() {
                for leading_tilde in [false, true] {
                    if leading_tilde {
                        word.insert(0, b'~');
                    }
                    for flags in [flags, flags | VisFlags::DQ] {
                        let escaped = fixture
                            .mux_borrow()
                            .widths()
                            .strvis(&word, flags);
                        assert_eq!(
                            escaped.first() == Some(&b'~'),
                            word.first() == Some(&b'~'),
                            "{} with flags {}",
                            word.escape_ascii(),
                            flags.bits()
                        );
                    }
                }
            }
        }

        /// Given raw flag and positional words, when Args and CmdList print, then all escaping stays identical.
        #[test]
        fn printed_words() {
            let core = crate::app::core::test_support::test_core();
            let mux = core.mux_borrow();
            let entry = cmd_find(b"display-message").unwrap();
            let mut list = CmdList::new(
                core.client_borrow()
                    .queue()
                    .list_groups(),
                mux.widths(),
            );
            let mut expected_list = Vec::new();
            for word in words() {
                let value = ArgValue::String(ArgString::from(word.as_slice()));
                let mut args = with_vector(&[c"prefix", c"", c"tail"]);
                args.values[1] = value.clone();
                args.set(b't', Some(value), false);
                let escaped = args_escape(mux.widths(), &word);
                let mut expected = b"-t ".to_vec();
                expected.extend_from_slice(&escaped);
                expected.extend_from_slice(b" prefix ");
                expected.extend_from_slice(&escaped);
                expected.extend_from_slice(b" tail");
                assert_eq!(args.print(mux.widths()), expected, "{}", word.escape_ascii());
                if !expected_list.is_empty() {
                    expected_list.extend_from_slice(b" ; ");
                }
                expected_list.extend_from_slice(b"display-message ");
                expected_list.extend_from_slice(&expected);
                list.append(Command::new(entry, args, None, 0, crate::language::CmdParseFlags::empty()));
            }
            assert_eq!(list.print(CmdListPrint::empty()), expected_list);
        }

        /// Given byte words and nested scopes, when printed through every entry point, then bytes stay frozen.
        #[test]
        fn golden_printer_corpus() {
            use std::fmt::Write as _;

            // Recorded before changing either frame advancement or escape classification.
            const HASH: u64 = 3_293_910_840_007_864_197;
            let core = crate::app::core::test_support::test_core();
            let mux = core.mux_borrow();
            let clients = core.client_borrow();
            let entry = cmd_find(b"display-message").unwrap();
            let command = |args| Command::new(entry, args, None, 0, crate::language::CmdParseFlags::empty());
            let word = |bytes: &[u8]| ArgValue::String(ArgString::from(bytes));
            let mut corpus = words();
            for byte in 0..=u8::MAX {
                corpus.push(vec![b'~', byte, b' ', b'"', b'$', b'\\', b'z']);
                corpus.push(vec![b'a', b'~', byte]);
            }
            // Xorshift has a fixed seed and wrapping bit operations, independent of host RNG state.
            let mut seed = 0x739a_5c21_u32;
            for length in (0..=40)
                .cycle()
                .take(2048)
            {
                let mut bytes = Vec::with_capacity(length);
                for _ in 0..length {
                    seed ^= seed << 13;
                    seed ^= seed >> 17;
                    seed ^= seed << 5;
                    bytes.push(seed as u8);
                }
                corpus.push(bytes);
            }

            let mut list = CmdList::new(
                clients
                    .queue()
                    .list_groups(),
                mux.widths(),
            );
            for (index, bytes) in corpus
                .iter()
                .enumerate()
            {
                let mut args = Args::default();
                args.set(b't', Some(word(bytes)), false);
                args.values
                    .extend([ArgValue::None, word(bytes), word(b""), ArgValue::None]);
                if index % 7 == 0 {
                    list.start_group(
                        clients
                            .queue()
                            .list_groups(),
                    );
                }
                list.append(command(args));
            }

            // Bare repeats precede the sorted valued/optional walk. None in a valued entry is deliberate:
            // Args::set omits it, but the printer still has a separator rule for every value kind.
            for optional in *b"az" {
                let mut args = Args::default();
                for _ in 0..3 {
                    args.set(b'r', None, false);
                    args.set(optional, None, true);
                }
                for value in [word(b"first"), word(b"before\0after"), word(b"~ last")] {
                    args.set(b't', Some(value), false);
                }
                args.set(b't', None, false);
                let valued = args
                    .flags
                    .iter_mut()
                    .find(|entry| entry.flag == b't')
                    .unwrap();
                valued
                    .values
                    .push(ArgValue::None);
                args.values
                    .extend([ArgValue::None, word(b"pos\0tail"), ArgValue::None]);
                list.append(command(args));
            }
            list.append(command(Args::default()));
            let mut none = Args::default();
            none.values
                .push(ArgValue::None);
            list.append(command(none));

            let mut child = CmdList::new(
                clients
                    .queue()
                    .list_groups(),
                mux.widths(),
            );
            child.append(command(Args::default()));
            for flag in [0, b'a', 0xff] {
                let mut args = Args::default();
                args.set(flag, None, false);
                args.set(flag, None, false);
                args.values
                    .extend([word(b"before\0after"), ArgValue::None]);
                child.append(command(args));
            }
            // Each child finishes its own NUL boundary; siblings and the parent keep their bytes.
            for depth in 0..3 {
                let mut parent = CmdList::new(
                    clients
                        .queue()
                        .list_groups(),
                    mux.widths(),
                );
                let mut args = Args::default();
                args.set(b't', Some(ArgValue::Commands(Rc::new(child))), false);
                args.values
                    .extend([
                        word(b"parent\0tail"),
                        ArgValue::Commands(Rc::new(CmdList::new(
                            clients
                                .queue()
                                .list_groups(),
                            mux.widths(),
                        ))),
                        ArgValue::None,
                    ]);
                if depth == 1 {
                    args.set(0, Some(word(b"flag\0value")), false);
                }
                parent.append(command(args));
                parent.start_group(
                    clients
                        .queue()
                        .list_groups(),
                );
                let mut sibling = Args::default();
                sibling
                    .values
                    .push(word(b"surviving sibling"));
                parent.append(command(sibling));
                child = parent;
            }
            let mut nested = Args::default();
            nested
                .values
                .push(ArgValue::Commands(Rc::new(child)));
            list.start_group(
                clients
                    .queue()
                    .list_groups(),
            );
            list.append(command(nested));

            let mut transcript = String::new();
            for (index, command) in list
                .commands()
                .iter()
                .enumerate()
            {
                writeln!(
                    transcript,
                    "args {index}: {}",
                    command
                        .args()
                        .print(mux.widths())
                        .escape_ascii()
                )
                .unwrap();
                writeln!(
                    transcript,
                    "command {index}: {}",
                    command
                        .print(mux.widths())
                        .escape_ascii()
                )
                .unwrap();
            }
            for flags in [
                CmdListPrint::empty(),
                CmdListPrint::ESCAPED,
                CmdListPrint::NO_GROUPS,
                CmdListPrint::ESCAPED | CmdListPrint::NO_GROUPS,
            ] {
                writeln!(
                    transcript,
                    "list {}: {}",
                    flags.bits(),
                    list.print(flags)
                        .escape_ascii()
                )
                .unwrap();
            }
            writeln!(
                transcript,
                "cached: {}",
                list.printed_text()
                    .escape_ascii()
            )
            .unwrap();
            writeln!(
                transcript,
                "cached again: {}",
                list.printed_text()
                    .escape_ascii()
            )
            .unwrap();
            let hash = super::snapshot::digest(transcript.as_bytes());
            if hash != HASH && std::env::var_os("SOMA_DUMP_PRINTER_CORPUS").is_some() {
                eprintln!("{transcript}");
            }
            assert_eq!(hash, HASH, "printer corpus changed; set SOMA_DUMP_PRINTER_CORPUS to dump it");
        }
    }

    mod refusals {
        use super::*;

        /// Given invalid command arguments, when parsed, then the reported bytes retain their command context.
        #[test]
        fn messages() {
            let core = crate::app::core::test_support::test_core();
            let cases: &[(&[u8], &[u8])] = &[
                (b"start -?", b"usage: start-server "),
                (b"kill-server extra", b"command kill-server: too many arguments (need at most 0)"),
                (b"bind-key", b"command bind-key: too few arguments (need at least 1)"),
                (b"display-message -Q", b"command display-message: unknown flag -Q"),
                (b"display-message -\xfe", b"command display-message: invalid flag -\xfe"),
                (b"display-message -t", b"command display-message: -t expects an argument"),
                (
                    b"display-message -t { kill-server }",
                    b"command display-message: -t argument must be a string",
                ),
                (b"display-message { kill-server }", b"command display-message: argument 1 must be \"string\""),
            ];
            for &(source, expected) in cases {
                let error = crate::command::parser::parse(core.command_borrow(), source, None)
                    .err()
                    .expect("arguments are refused");
                assert_eq!(error.message(), expected, "{}", source.escape_ascii());
            }
        }
    }

    /// Behaviour pinned across the change of the argument representation.
    ///
    /// Every argv in the corpus is parsed under every spec, and everything a
    /// consumer can observe is written down: the parse error, the printed form,
    /// positional kinds and text, flag order, repeat counts, values in order,
    /// the numeric accessors, `args_to_vector` and a template `args_copy`. A
    /// second corpus runs whole command strings through the command parser so
    /// `{ }` blocks reach `args_parse` the way they do in a configuration file.
    /// The transcript is long, so only its hash is kept; a mismatch prints it.
    mod snapshot {
        use std::ffi::CStr;
        use std::fmt::Write as _;

        use super::super::*;
        use crate::app::core::CoreState;
        use crate::command::parser::CommandParseInput;
        use crate::kernel::error::{Code, Message};
        use crate::language::argument_parse_spec::ArgumentParseCallback;
        use crate::language::{ArgumentParseKind, ArgumentParseSpec};
        use crate::language::{CmdListPrint, CmdParseFlags};

        /// Recorded from the old C-shaped argument representation.
        const SNAPSHOT_HASH: u64 = 15_248_573_545_854_796_605;

        enum Input {
            Word(&'static [u8]),
            Commands(&'static CStr),
        }
        use Input::{Commands, Word};

        const ARGVS: &[&[Input]] = &[
            &[],
            &[Word(b"cmd")],
            &[Word(b"cmd"), Word(b"-a")],
            &[Word(b"cmd"), Word(b"-abv")],
            &[Word(b"cmd"), Word(b"-vvv"), Word(b"-v")],
            &[Word(b"cmd"), Word(b"-c"), Word(b"x")],
            &[Word(b"cmd"), Word(b"-cx")],
            &[Word(b"cmd"), Word(b"-c")],
            &[Word(b"cmd"), Word(b"-ac"), Word(b"val"), Word(b"pos")],
            &[Word(b"cmd"), Word(b"-d")],
            &[Word(b"cmd"), Word(b"-d"), Word(b"-a")],
            &[Word(b"cmd"), Word(b"-d"), Word(b"--"), Word(b"pos")],
            &[Word(b"cmd"), Word(b"-d"), Word(b"-")],
            &[Word(b"cmd"), Word(b"-d"), Word(b"-1")],
            &[Word(b"cmd"), Word(b"-d"), Word(b"val"), Word(b"pos")],
            &[Word(b"cmd"), Word(b"-dval"), Word(b"-d")],
            &[Word(b"cmd"), Word(b"-t"), Word(b"1"), Word(b"-t"), Word(b"20"), Word(b"-t30%")],
            &[Word(b"cmd"), Word(b"-t"), Word(b"abc")],
            &[Word(b"cmd"), Word(b"-t"), Word(b"")],
            &[Word(b"cmd"), Word(b"--"), Word(b"-a")],
            &[Word(b"cmd"), Word(b"-")],
            &[Word(b"cmd"), Word(b"pos"), Word(b"-a")],
            &[Word(b"cmd"), Word(b"-?")],
            &[Word(b"cmd"), Word(b"-z")],
            &[Word(b"cmd"), Word(b"-a-")],
            &[Word(b"cmd"), Word(b"-\xe9")],
            &[Word(b"cmd"), Word(b"-c"), Commands(c"display-message hi")],
            &[Word(b"cmd"), Commands(c"display-message hi ; list-keys")],
            &[Word(b"cmd"), Word(b"-C"), Commands(c"kill-server")],
            &[Word(b"cmd"), Word(b"a"), Word(b"b c"), Word(b"~")],
            &[Word(b"cmd"), Word(b"%1-%2"), Commands(c"display-message '%1'")],
            &[Word(b"cmd"), Word(b""), Word(b"\"q\"")],
            &[Word(b"cmd"), Word(b"-p"), Word(b"-C"), Word(b"x")],
            &[Word(b"cmd"), Word(b"-bC"), Word(b"x"), Word(b"y")],
        ];

        fn commands_at_zero(_args: &Args, index: usize, _cursor: &mut usize) -> Result<ArgumentParseKind> {
            if index == 0 {
                return Ok(ArgumentParseKind::ARGS_PARSE_COMMANDS);
            }
            Ok(ArgumentParseKind::ARGS_PARSE_STRING)
        }

        fn commands_or_string(_args: &Args, _index: usize, _cursor: &mut usize) -> Result<ArgumentParseKind> {
            Ok(ArgumentParseKind::ARGS_PARSE_COMMANDS_OR_STRING)
        }

        fn refuse_second(_args: &Args, index: usize, _cursor: &mut usize) -> Result<ArgumentParseKind> {
            if index == 1 {
                return Err(CommandError::ArgumentsAboveMaximum {
                    maximum: 1,
                }
                .into());
            }
            Ok(ArgumentParseKind::ARGS_PARSE_STRING)
        }

        fn depends_on_flag(args: &Args, _index: usize, _cursor: &mut usize) -> Result<ArgumentParseKind> {
            if args.flag_count(b'C') != 0 {
                return Ok(ArgumentParseKind::ARGS_PARSE_COMMANDS_OR_STRING);
            }
            Ok(ArgumentParseKind::ARGS_PARSE_STRING)
        }

        fn specs() -> Vec<ArgumentParseSpec> {
            let spec = |template: &'static CStr, lower, upper, cb: ArgumentParseCallback| ArgumentParseSpec {
                template,
                lower,
                upper,
                cb,
            };
            vec![
                spec(c"abc:d::vt:", 0, u32::MAX, None),
                spec(c"nrN:T:", 1, u32::MAX, Some(commands_or_string)),
                spec(c"", 0, 2, None),
                spec(c"Cp::t:", 1, 3, Some(commands_at_zero)),
                spec(c"x:", 0, u32::MAX, Some(refuse_second)),
                spec(c"Cbt:", 0, u32::MAX, Some(depends_on_flag)),
            ]
        }

        const SOURCES: &[&CStr] = &[
            c"bind-key -n x { display-message hi ; list-keys }",
            c"bind-key -T copy-mode -N note x send-keys -X cancel",
            c"bind -r C-a send-prefix",
            c"if-shell -F 1 { display-message yes } { display-message no }",
            c"new-window -e A=1 -e B=2 -n name 'echo hi'",
            c"display-message -p '#{session_name}'",
            c"display-message -Q",
            c"display-message -?",
            c"run-shell -C { display-message x }",
            c"run-shell { display-message x }",
            c"set-option -g status-left '~'",
            c"confirm-before -p 'ok?' kill-server",
            c"split-window -l 50% -e X=y",
            c"send-keys -t0 a b c",
            c"unknown-command",
            c"s",
            c"list-keys -T",
            c"kill-server extra",
            c"resize-pane -Z -x 10",
            c"command-prompt -p a,b { rename-window '%1' }",
            c"display-menu -T title a b { display-message a } '' c d { kill-server }",
            c"set-option -g @x \"a b\" ; set-option -g @y 'it''s'",
        ];

        /// FNV-1a: a fixed, dependency-free digest of the transcript. The
        /// multiplication is modular by definition of the hash.
        pub(super) fn digest(bytes: &[u8]) -> u64 {
            bytes
                .iter()
                .fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
                    (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
                })
        }

        fn shown(text: &[u8]) -> String {
            text.escape_ascii()
                .to_string()
        }

        fn shown_number(result: std::result::Result<i64, NumberRefusal>) -> (i64, String) {
            match result {
                Ok(number) => (number, "(null)".to_owned()),
                Err(refusal) => (0, shown(&refusal.message())),
            }
        }

        fn parsed_list(core: &CoreState, source: &CStr) -> Rc<CmdList> {
            let mut input = CommandParseInput {
                flags: CmdParseFlags::NO_ALIAS,
                ..Default::default()
            };
            let Ok(list) =
                crate::command::parser::parse(core.command_borrow(), source.to_bytes(), Some(&mut input))
            else {
                panic!("the test source parses");
            };
            list
        }

        // --- the representation-specific half of the harness ---

        fn input_values(core: &CoreState, inputs: &[Input]) -> Vec<ArgValue> {
            inputs
                .iter()
                .map(|input| match input {
                    Word(bytes) => ArgValue::String(ArgString::from(*bytes)),
                    Commands(source) => ArgValue::from(parsed_list(core, source)),
                })
                .collect()
        }

        /// The parsed arguments, or the refusal as the transcript shows it: the
        /// reason, or "(null)" for a usage error.
        fn parse(
            core: &CoreState,
            spec: &ArgumentParseSpec,
            inputs: &[Input],
        ) -> std::result::Result<Args, String> {
            spec.parse(&mut input_values(core, inputs), b"cmd", b"")
                .map_err(|error| match error.code() {
                    Code::Command(CommandError::ArgumentsUsage {
                        ..
                    }) => "(null)".to_owned(),
                    // Preserve the synthetic callback label in the recorded transcript, not in production errors.
                    Code::Command(CommandError::ArgumentsAboveMaximum {
                        maximum: 1,
                    }) => "second refused".to_owned(),
                    _ => shown(&error.message()),
                })
        }

        fn positional_kind(arguments: &Args, index: usize) -> &'static str {
            match arguments.value(index) {
                Some(ArgValue::String(_)) => "string",
                Some(ArgValue::Commands(_)) => "commands",
                _ => "none",
            }
        }

        fn flag_values(arguments: &Args, flag: u8) -> Vec<String> {
            arguments
                .flag_values(flag)
                .iter()
                .map(|value| shown(value.text()))
                .collect()
        }

        // --- end of the representation-specific half ---

        fn describe(core: &CoreState, out: &mut String, arguments: &Args) {
            let mux = core.mux_borrow();
            writeln!(out, "  print: {}", shown(&arguments.print(mux.widths()))).unwrap();
            for index in 0..arguments.count() {
                let kind = positional_kind(arguments, index);
                let text = shown(
                    arguments
                        .string(index)
                        .expect("argument index is in range"),
                );
                writeln!(out, "  arg {index} {kind}: {text}").unwrap();
            }
            for flag in arguments.flags() {
                let (number, number_cause) = shown_number(arguments.number(flag, -5, 50));
                let (percent, percent_cause) = shown_number(arguments.percentage(flag, 0, 1000, 200));
                let value = arguments
                    .get(flag)
                    .map_or_else(|| "(null)".to_owned(), |value| shown(value));
                writeln!(
                    out,
                    "  flag -{} has {} get {} values {:?} number {number} ({number_cause}) percent {percent} ({})",
                    flag.escape_ascii(),
                    arguments.flag_count(flag),
                    value,
                    flag_values(arguments, flag),
                    percent_cause,
                )
                .unwrap();
            }

            let words: Vec<String> = super::positional_words(arguments)
                .into_iter()
                .map(|word| shown(word))
                .collect();
            writeln!(out, "  vector: {words:?}").unwrap();

            let copy = arguments.copy_with_template(
                core.client_borrow()
                    .queue()
                    .list_groups(),
                mux.widths(),
                &[BString::from(b"X"), BString::from(b"Y")],
            );
            let copied_flags: Vec<String> = copy
                .flags()
                .map(|flag| format!("{}x{}", flag.escape_ascii(), copy.flag_count(flag)))
                .collect();
            writeln!(out, "  copy: {} {copied_flags:?}", shown(&copy.print(mux.widths()))).unwrap();
        }

        fn transcript() -> String {
            let _core = crate::app::core::test_support::test_core();
            let mut out = String::new();
            for (spec_index, spec) in specs()
                .iter()
                .enumerate()
            {
                for inputs in ARGVS {
                    let shown: Vec<String> = inputs
                        .iter()
                        .map(|input| match input {
                            Word(bytes) => bytes
                                .escape_ascii()
                                .to_string(),
                            Commands(source) => format!(
                                "{{ {} }}",
                                source
                                    .to_str()
                                    .unwrap()
                            ),
                        })
                        .collect();
                    writeln!(out, "spec {spec_index} argv {shown:?}").unwrap();
                    match parse(&_core, spec, inputs) {
                        Ok(args) => describe(&_core, &mut out, &args),
                        Err(cause) => writeln!(out, "  error: {cause}").unwrap(),
                    }
                }
            }

            for source in SOURCES {
                let mut input = CommandParseInput {
                    flags: CmdParseFlags::NO_ALIAS,
                    ..Default::default()
                };
                let shown = match crate::command::parser::parse(
                    _core.command_borrow(),
                    source.to_bytes(),
                    Some(&mut input),
                ) {
                    Ok(list) => format!(
                        "ok {}",
                        list.print(CmdListPrint::empty())
                            .escape_ascii()
                    ),
                    Err(error) => {
                        format!(
                            "error {}",
                            error
                                .message()
                                .escape_ascii()
                        )
                    }
                };
                writeln!(
                    out,
                    "source {}: {shown}",
                    source
                        .to_str()
                        .unwrap()
                )
                .unwrap();
            }
            out
        }

        #[test]
        fn recorded_transcript_unchanged() {
            let transcript = transcript();
            assert_eq!(
                digest(transcript.as_bytes()),
                SNAPSHOT_HASH,
                "argument transcript changed:\n{transcript}"
            );
        }
    }

    /// Given a word that is itself a later marker, when copied, then the next word replaces it in turn.
    #[test]
    fn chained_markers() {
        let core = crate::app::core::test_support::test_core();
        let args = with_vector(&[c"%1", c"plain", c"100%%"]);
        let copy = args.copy_with_template(
            core.client_borrow()
                .queue()
                .list_groups(),
            core.mux_borrow()
                .widths(),
            &[BString::from(b"%2"), BString::from(b"last")],
        );
        assert_eq!(copy.string(0), Some(BStr::new(b"last")));
        assert_eq!(copy.string(1), Some(BStr::new(b"plain")));
        // `%%` takes the first word, which leaves `%2` for the second.
        assert_eq!(copy.string(2), Some(BStr::new(b"100last")));
    }

    mod tree_edges {
        use super::*;
        use crate::command::table::cmd_find;

        use crate::command::test_support::run_deep_stack;

        fn list(core: &CoreState, args: Args) -> Rc<CmdList> {
            let mut list = CmdList::new(
                core.client_borrow()
                    .queue()
                    .list_groups(),
                core.mux_borrow()
                    .widths(),
            );
            list.append(Command::new(
                cmd_find(b"display-message").unwrap(),
                args,
                None,
                0,
                crate::language::CmdParseFlags::empty(),
            ));
            Rc::new(list)
        }

        /// Given empty words and None inside a block, when printed, then spacing is local to each Args scope.
        #[test]
        fn nested_spacing() {
            let core = crate::app::core::test_support::test_core();
            for (values, expected) in [
                (vec![ArgValue::None], b"{ display-message }".as_slice()),
                (
                    vec![ArgValue::from(c""), ArgValue::None, ArgValue::from(c"tail")],
                    b"{ display-message ''  tail }",
                ),
                (vec![ArgValue::None, ArgValue::from(c"tail")], b"{ display-message tail }"),
            ] {
                let child = list(
                    &core,
                    Args {
                        values: values.into(),
                        ..Args::default()
                    },
                );
                let args = Args {
                    values: smallvec![ArgValue::from(child)],
                    ..Args::default()
                };
                assert_eq!(printed(&args), expected);
            }
        }

        /// Given a NUL flag inside a block, when printed, then only its own Args scope is truncated.
        #[test]
        fn nested_nul() {
            let core = crate::app::core::test_support::test_core();
            for valued in [false, true] {
                let mut child_args = with_vector(&[c"hidden"]);
                child_args.set(0, if valued { Some(ArgValue::from(c"value")) } else { None }, false);
                let child = list(&core, child_args);
                let mut args = Args {
                    values: smallvec![ArgValue::from(child), ArgValue::from(c"tail")],
                    ..Args::default()
                };
                args.set(b'z', None, false);
                assert_eq!(printed(&args), b"-z { display-message - } tail");
            }
        }

        /// Given a child shared by flags and positions, when printed and copied, then every edge is visited.
        #[test]
        fn shared_blocks() {
            let core = crate::app::core::test_support::test_core();
            let clients = core.client_borrow();
            let child = list(&core, with_vector(&[c"%1"]));
            let weak = Rc::downgrade(&child);
            let mut args = Args {
                values: smallvec![ArgValue::from(Rc::clone(&child)), ArgValue::from(Rc::clone(&child))],
                ..Args::default()
            };
            args.set(b'x', Some(ArgValue::from(Rc::clone(&child))), false);
            args.set(b'p', None, true);
            let original =
                b"-p -x { display-message \"%1\" } { display-message \"%1\" } { display-message \"%1\" }";
            assert_eq!(printed(&args), original);
            let before = clients
                .queue()
                .list_groups()
                .take();
            let copy = args.copy_with_template(
                clients
                    .queue()
                    .list_groups(),
                core.mux_borrow()
                    .widths(),
                &[BString::from(b"changed")],
            );
            assert_eq!(
                printed(&copy),
                b"-p -x { display-message changed } { display-message changed } { display-message changed }"
            );
            let ArgValue::Commands(left) = &copy.values[0] else {
                panic!("copied block")
            };
            let ArgValue::Commands(right) = &copy.values[1] else {
                panic!("copied block")
            };
            assert!(!Rc::ptr_eq(left, right));
            assert!(!Rc::ptr_eq(left, &child));
            let ArgValue::Commands(flag) = &copy.flag_values(b'x')[0] else {
                panic!("copied flag block")
            };
            assert_eq!(flag.commands()[0].group(), before + 1);
            assert_eq!(left.commands()[0].group(), before + 2);
            assert_eq!(right.commands()[0].group(), before + 3);
            assert_eq!(
                clients
                    .queue()
                    .list_groups()
                    .take(),
                before + 4
            );
            drop(child);
            let root = list(&core, args);
            drop(root);
            assert!(
                weak.upgrade()
                    .is_none()
            );
            assert_eq!(
                printed(&copy),
                b"-p -x { display-message changed } { display-message changed } { display-message changed }"
            );
        }

        /// Given 10000 flag-held blocks, when Args prints, copies and drops, then the 2 MiB stack stays bounded.
        #[test]
        fn deep_flags() {
            run_deep_stack(concat!(module_path!(), "::deep_flags"), || {
                let core = crate::app::core::test_support::test_core();
                let mux = core.mux_borrow();
                let mut child = list(&core, with_vector(&[c"%1"]));
                let leaf = Rc::downgrade(&child);
                for _ in 0..10_000 {
                    let mut args = Args::default();
                    args.set(b'x', Some(ArgValue::from(child)), false);
                    child = list(&core, args);
                }
                let mut args = Args::default();
                args.set(b'x', Some(ArgValue::from(child)), false);
                eprintln!("TRACE flag print before");
                let printed = args.print(mux.widths());
                assert_eq!(printed.len(), 10_001 * b"-x { display-message ".len() + 10_001 * 2 + 4);
                eprintln!("TRACE flag copy before");
                let copy = args.copy_with_template(
                    core.client_borrow()
                        .queue()
                        .list_groups(),
                    mux.widths(),
                    &[BString::from(b"changed")],
                );
                let printed = copy.print(mux.widths());
                assert!(
                    printed
                        .windows(7)
                        .any(|bytes| bytes == b"changed")
                );
                eprintln!("TRACE flag drop before");
                drop(args);
                drop(copy);
                assert!(
                    leaf.upgrade()
                        .is_none()
                );
            });
        }
    }

    /// Flag letters are ASCII only: C's `isalpha`/`isalnum` agree in every
    /// locale tmux runs in (differential over all bytes in `C`,
    /// `POSIX`, `C.UTF-8`, `en_US.UTF-8` and `zh_CN.UTF-8`).
    #[test]
    fn flag_letters_are_ascii_only() {
        assert!(looks_like_flag(c"-a".to_bytes()));
        assert!(looks_like_flag(c"--".to_bytes()));
        assert!(!looks_like_flag(c"-1".to_bytes()));
        assert!(!looks_like_flag(c"-\xe9".to_bytes()));
        assert!(!looks_like_flag(c"-\xc3\xa9".to_bytes()));

        let spec = ArgumentParseSpec {
            template: c"ab:",
            lower: 0,
            upper: u32::MAX,
            cb: None,
        };
        let parse = |words: &[&CStr]| {
            let mut values: Vec<ArgValue> = words
                .iter()
                .map(|word| ArgValue::from(*word))
                .collect();
            spec.parse(&mut values, b"cmd", b"")
                .map(|args| args.print(&WidthTable::default()))
        };
        assert_eq!(
            parse(&[c"cmd", c"-\xe9"])
                .err()
                .map(|error| error.message()),
            Some(b"invalid flag -\xe9".to_vec())
        );
        assert_eq!(
            parse(&[c"cmd", c"-a\xaa"])
                .err()
                .map(|error| error.message()),
            Some(b"invalid flag -\xaa".to_vec())
        );
        assert_eq!(
            parse(&[c"cmd", c"-?"])
                .err()
                .map(|error| error.message()),
            Some(b"usage: cmd ".to_vec())
        );
        assert_eq!(parse(&[c"cmd", c"-b", c"-\xe9"]).ok(), Some(b"-b -\\351".to_vec()));
    }

    /// Given flags with zero, one and many values, when copied, then order survives, counts normalize and marks drop.
    #[test]
    fn copy_flags() {
        let core = crate::app::core::test_support::test_core();
        let mut args = Args::default();
        args.set(b'z', None, true);
        args.set(b'z', Some(ArgValue::from(c"first")), false);
        args.set(b'z', Some(ArgValue::from(c"last")), false);
        args.set(b'z', None, false);
        args.set(b'c', Some(ArgValue::from(c"single")), true);
        for _ in 0..3 {
            args.set(b'b', None, false);
        }
        args.set(b'a', Some(ArgValue::None), true);
        assert_eq!(args.flag_count(b'z'), 4);
        let copy = args.copy_with_template(
            core.client_borrow()
                .queue()
                .list_groups(),
            core.mux_borrow()
                .widths(),
            &[],
        );
        assert_eq!(
            copy.flags()
                .collect::<Vec<_>>(),
            b"abcz"
        );
        for (flag, count, values) in [(b'a', 1, 0), (b'b', 3, 0), (b'c', 1, 1), (b'z', 2, 2)] {
            let entry = copy
                .flag_entry(flag)
                .unwrap();
            assert_eq!(entry.count, count);
            assert_eq!(
                entry
                    .values
                    .len(),
                values
            );
            assert!(!entry.optional_value);
        }
        assert_eq!(copy.flag_values(b'z')[0].string(), Some(BStr::new(b"first")));
        assert_eq!(copy.get(b'z'), Some(BStr::new(b"last")));
        assert_eq!(printed(&copy), b"-abbb -c single -z first -z last");
        assert!(
            args.flag_entry(b'z')
                .unwrap()
                .optional_value
        );
        assert_eq!(args.flag_count(b'z'), 4);
    }

    /// Given markers in flags and positions at both storage limits, when copied, then replacements ignore slack.
    #[test]
    fn copy_words() {
        let core = crate::app::core::test_support::test_core();
        let mut args = Args::default();
        let cases: &[(&[u8], &[u8])] = &[
            (b"%1", b"a'b$c"),
            (b"%%", b"a'\\''b$c"),
            (b"%1%", b"a'b\\$c"),
            (b"123456789012345678901%1", b"123456789012345678901a'b$c"),
            (b"1234567890123456789012%1", b"1234567890123456789012a'b$c"),
            (b"", b""),
        ];
        for &(source, _) in cases {
            let value = ArgValue::String(ArgString::from(source));
            args.set(b'x', Some(value.clone()), false);
            args.values
                .push(value);
        }
        let mut window = ArgString::default();
        ArgString::from_window_into(b"plain%1xxxxxxxxxxxxxxxxx", 5, &mut window);
        args.set(b'x', Some(ArgValue::String(window.clone())), false);
        args.values
            .push(ArgValue::String(window));
        args.values
            .push(ArgValue::None);
        let copy = args.copy_with_template(
            core.client_borrow()
                .queue()
                .list_groups(),
            core.mux_borrow()
                .widths(),
            &[BString::from(b"a'b$c")],
        );
        for (index, &(_, expected)) in cases
            .iter()
            .enumerate()
        {
            assert_eq!(copy.string(index), Some(BStr::new(expected)));
            assert_eq!(copy.flag_values(b'x')[index].string(), Some(BStr::new(expected)));
        }
        assert_eq!(copy.string(cases.len()), Some(BStr::new(b"plain")));
        assert_eq!(copy.flag_values(b'x')[cases.len()].string(), Some(BStr::new(b"plain")));
        assert!(matches!(copy.value(cases.len() + 1), Some(ArgValue::None)));
        assert_eq!(copy.count(), args.count());
        assert_eq!(args.string(0), Some(BStr::new(b"%1")));
    }

    /// Given nested blocks and split groups, when template copied, then every edge and group split is preserved.
    #[test]
    fn copy_groups() {
        let core = crate::app::core::test_support::test_core();
        let source = crate::command::parser::parse_config(
            core.command_borrow(),
            b"if-shell true { if-shell true { display-message -t '%1' '%1' }; display-message '%%' }\ndisplay-message '%1%'",
            &mut CommandParseInput::default(),
        ).unwrap();
        let before = source.print(CmdListPrint::empty());
        let copy = source.copy_with_template(
            core.client_borrow()
                .queue()
                .list_groups(),
            core.mux_borrow()
                .widths(),
            &[BString::from(b"done")],
        );
        assert_eq!(copy.print(CmdListPrint::empty()), b"if-shell true { if-shell true { display-message -t done done } ; display-message done } ;; display-message done");
        assert_ne!(copy.commands()[0].group(), copy.commands()[1].group());
        let ArgValue::Commands(child) = copy.commands()[0]
            .args()
            .value(1)
            .unwrap()
        else {
            panic!("copied outer block");
        };
        assert_eq!(child.commands()[0].group(), child.commands()[1].group());
        let ArgValue::Commands(leaf) = child.commands()[0]
            .args()
            .value(1)
            .unwrap()
        else {
            panic!("copied inner block");
        };
        assert_eq!(
            leaf.commands()[0]
                .args()
                .get(b't'),
            Some(BStr::new(b"done"))
        );
        assert_eq!(source.print(CmdListPrint::empty()), before);
    }
}
