//! Command-specific flag and positional argument rules from tmux `arguments.c`.
//! Parsing transfers accepted values into the parent's `Args` storage without copying command blocks.

use super::flag_rules::FlagRules;
use super::{ArgValue, Args};
use crate::kernel::error::{CommandError, Result};
use crate::log_debug;
use crate::platform::log::LogBytes;
use bstr::BString;
use std::ffi::CStr;
use std::mem;

/// The positional kind requested by a command's argument callback.
/// Mirrors `enum args_parse_type`; `ARGS_PARSE_INVALID` must be reported as a callback error,
/// not returned as an accepted kind. The numeric representation retains tmux's sentinel handling.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ArgumentParseKind(u32);
impl ArgumentParseKind {
    pub const ARGS_PARSE_INVALID: Self = Self(0);
    pub const ARGS_PARSE_STRING: Self = Self(1);
    pub const ARGS_PARSE_COMMANDS_OR_STRING: Self = Self(2);
    pub const ARGS_PARSE_COMMANDS: Self = Self(3);
}
/// Called once per increasing position with the accepted prefix and a callback-owned cursor.
/// The cursor starts at zero for each command and never survives argument parsing.
/// Mirrors `struct args_parse::cb`; absence accepts strings, and errors stop before moving that value.
pub(crate) type ArgumentParseCallback = Option<fn(&Args, usize, &mut usize) -> Result<ArgumentParseKind>>;

/// Static command argument grammar, mirroring tmux's `struct args_parse`.
/// The borrowed template defines flags and their value requirements; bounds and the optional callback
/// constrain positional values after flag scanning. Counts are checked only after all kinds are accepted.
#[derive(Copy, Clone)]
pub struct ArgumentParseSpec {
    /// ASCII flag letters/digits, followed by `:` for a required value or `::` for an optional value.
    pub template: &'static CStr,
    /// Fewest positional arguments accepted.
    pub lower: u32,
    /// Most positional arguments accepted; `u32::MAX` leaves the count unbounded.
    pub upper: u32,
    pub cb: ArgumentParseCallback,
}

/// Bit positions are raw ASCII bytes, matching the flag masks rather than compact alphabet indices.
const ALPHANUMERIC_FLAGS: u128 = {
    let mut mask = 0;
    let mut byte = 0u8;
    while byte < 128 {
        if byte.is_ascii_alphanumeric() {
            mask |= 1 << byte;
        }
        byte += 1;
    }
    mask
};

impl ArgumentParseSpec {
    /// Port of `args_parse()`: parses command-name-first values into a new argument set.
    /// Accepted positional and separate-word flag values move out, leaving `ArgValue::None` slots.
    /// Returns the earliest flag/kind/count refusal; consumed input values are not restored on error.
    pub fn parse(&self, values: &mut [ArgValue], name: &[u8], usage: &[u8]) -> Result<Args> {
        let mut args = Args::default();
        let rules = FlagRules::new(self.template);
        self.parse_into(&rules, &mut args, values, name, usage)?;
        Ok(args)
    }

    /// In-place `args_parse()` for an empty destination and rules compiled from this spec's template.
    /// Scans flags, checks positional kinds, then checks counts; callbacks see only accepted arguments.
    /// Empty input bypasses count checks. On refusal, the caller discards the partially filled command.
    pub(crate) fn parse_into(
        &self,
        rules: &FlagRules,
        args: &mut Args,
        values: &mut [ArgValue],
        name: &[u8],
        usage: &[u8],
    ) -> Result<()> {
        if values.is_empty() {
            return Ok(());
        }

        // Flag scanning ends at the first positional word or explicit --.
        let mut cursor = 1;
        while cursor < values.len() {
            match Self::flags(rules, values, args, &mut cursor)? {
                FlagWord::Parsed => {}
                FlagWord::End => break,
                FlagWord::Usage => {
                    return Err(CommandError::ArgumentsUsage {
                        name: BString::from(name),
                        usage: BString::from(usage),
                    }
                    .into());
                }
            }
        }
        log_debug!("args_parse: flags end at {} of {}", cursor, values.len());

        // Positional callbacks see accepted arguments only; diagnostics number them from one.
        let mut callback_cursor = 0;
        for (index, value) in values
            .iter_mut()
            .enumerate()
            .skip(cursor)
        {
            log_debug!("args_parse: {} = {} (type {})", index, LogBytes::new(value.text()), value.kind_name());
            let position = args
                .values()
                .len();
            let kind = self.callback_type(args, position, &mut callback_cursor)?;
            let accepted = mem::take(value).parsed_as(kind, position + 1)?;
            args.values_mut()
                .push(accepted);
        }

        let count = args
            .values()
            .len() as u32;
        if count < self.lower {
            return Err(CommandError::ArgumentsBelowMinimum {
                minimum: self.lower as usize,
            }
            .into());
        }
        if count > self.upper {
            return Err(CommandError::ArgumentsAboveMaximum {
                maximum: self.upper as usize,
            }
            .into());
        }
        Ok(())
    }

    /// Port of `args_parse_flags()`: scans the group at `*index`, which must be within `values`.
    /// Records flags in order and moves separate-word values, advancing the cursor past consumed words.
    /// The first invalid/unknown flag or value refusal wins; `-?` requests usage without scanning its tail.
    fn flags(
        rules: &FlagRules,
        values: &mut [ArgValue],
        args: &mut Args,
        index: &mut usize,
    ) -> Result<FlagWord> {
        // Keep the flag word borrowed while a separate-word value moves out of the disjoint suffix.
        let (head, following) = values.split_at_mut(*index + 1);
        let ArgValue::String(word) = &head[*index] else {
            return Ok(FlagWord::End);
        };
        log_debug!("args_parse_flags: next {}", LogBytes::new(word));
        let bytes = word.as_slice();
        if bytes.first() != Some(&b'-') || bytes.len() == 1 {
            return Ok(FlagWord::End);
        }
        *index += 1;
        if bytes == b"--" {
            return Ok(FlagWord::End);
        }

        for (position, &flag) in bytes
            .iter()
            .enumerate()
            .skip(1)
        {
            if flag == b'?' {
                return Ok(FlagWord::Usage);
            }
            // Bound the shift before rejecting non-ASCII bytes, so they cannot alias valid flags.
            let bit = 1u128 << (flag & 0x7f);
            // C asked `isalnum`; see `looks_like_flag` for why ASCII is the same.
            if flag >= 128 || ALPHANUMERIC_FLAGS & bit == 0 {
                return Err(CommandError::ArgumentsFlagInvalid {
                    flag,
                }
                .into());
            }
            if rules.known() & bit == 0 {
                return Err(CommandError::ArgumentsFlagUnknown {
                    flag,
                }
                .into());
            }
            if rules.takes_value() & bit == 0 {
                log_debug!("args_parse_flags: -{}", LogBytes::new(&[flag]));
                args.set(flag, None, false);
                continue;
            }
            let optional_argument = rules.optional_value() & bit != 0;
            let rest = &word[position + 1..];
            args.parse_flag_argument(following, index, rest, flag, optional_argument)?;
            return Ok(FlagWord::Parsed);
        }
        Ok(FlagWord::Parsed)
    }

    /// Dispatches `args_parse()`'s positional callback with the accepted prefix and per-command cursor.
    /// An absent callback accepts strings; callback errors propagate before the input value moves.
    fn callback_type(&self, args: &Args, index: usize, cursor: &mut usize) -> Result<ArgumentParseKind> {
        let Some(callback) = self.cb else {
            return Ok(ArgumentParseKind::ARGS_PARSE_STRING);
        };
        callback(args, index, cursor)
    }
}

/// How far one argv word took the flag scan, corresponding to `args_parse_flags()`'s stop result.
/// Carries no argument ownership; the cursor and destination record the scan's progress.
enum FlagWord {
    /// A flag group; the scan goes on with the next word.
    Parsed,
    /// Not a flag group, or `--`: the positional arguments start here.
    End,
    /// The caller supplies the command's canonical name and usage specification.
    Usage,
}

#[cfg(test)]
mod tests {
    use super::{ArgumentParseKind, ArgumentParseSpec};
    use crate::app::core::test_support::test_core;
    use crate::command::test_support::parse_command;
    use crate::kernel::error::{CommandError, Message};
    use crate::language::CmdList;
    use crate::language::catalogue::display::CMD_DISPLAY_MENU_ENTRY;
    use crate::language::{ArgString, ArgValue, Args};
    use crate::text::width::WidthTable;
    use bstr::BStr;
    use std::ffi::CStr;
    use std::rc::Rc;

    mod flag_rules {
        use super::{
            ArgString, ArgValue, Args, ArgumentParseSpec, BStr, CStr, CmdList, CommandError, Message, Rc,
            parse_command, test_core,
        };
        use crate::command::table::CMD_TABLE;
        use crate::kernel::error::{Code, Result};

        fn spec(template: &'static CStr) -> ArgumentParseSpec {
            ArgumentParseSpec {
                template,
                lower: 0,
                upper: u32::MAX,
                cb: None,
            }
        }

        fn parse(spec: &ArgumentParseSpec, words: &[&[u8]]) -> Result<Args> {
            let mut values = vec![ArgValue::from(c"cmd")];
            values.extend(
                words
                    .iter()
                    .map(|word| ArgValue::String(ArgString::from(*word))),
            );
            spec.parse(&mut values, b"cmd", b"[flags]")
        }

        /// Given empty and unusual templates, when every byte is a flag, then usage, validity and lookup agree.
        #[test]
        fn bytes() {
            for template in [c"", c"09AZaz?_:!\x7f\x80\xff"] {
                let spec = spec(template);
                for flag in 0..=u8::MAX {
                    let result = parse(&spec, &[&[b'-', flag]]);
                    if flag == b'-'
                        || (flag.is_ascii_alphanumeric()
                            && template
                                .to_bytes()
                                .contains(&flag))
                    {
                        let args = result.unwrap();
                        assert_eq!(args.flag_count(flag), u32::from(flag != b'-'));
                        continue;
                    }
                    let error = result
                        .err()
                        .expect("flag must be refused");
                    match error.code() {
                        Code::Command(CommandError::ArgumentsUsage {
                            ..
                        }) => assert_eq!(flag, b'?'),
                        Code::Command(CommandError::ArgumentsFlagInvalid {
                            flag: actual,
                        }) => {
                            assert_eq!(*actual, flag);
                            assert!(!flag.is_ascii_alphanumeric() && flag != b'?');
                        }
                        Code::Command(CommandError::ArgumentsFlagUnknown {
                            flag: actual,
                        }) => {
                            assert_eq!(*actual, flag);
                            assert!(flag.is_ascii_alphanumeric());
                        }
                        other => panic!("unexpected refusal for byte {flag}: {other:?}"),
                    }
                }
            }
        }

        /// Given mixed flag groups, when scanned, then the earliest refusal wins and value tails are not flags.
        #[test]
        fn order() {
            let spec = spec(c"at:o::");
            for word in [b"-?!".as_slice(), b"-a?z"] {
                let error = parse(&spec, &[word])
                    .err()
                    .unwrap();
                assert!(matches!(error.code(), Code::Command(CommandError::ArgumentsUsage { .. })));
                assert_eq!(error.message(), b"usage: cmd [flags]");
            }
            for (word, invalid) in [(b"-!?".as_slice(), b'!'), (b"-a:?", b':'), (b"-a\x80?", 0x80)] {
                let error = parse(&spec, &[word])
                    .err()
                    .unwrap();
                assert!(
                    matches!(error.code(), Code::Command(CommandError::ArgumentsFlagInvalid { flag }) if *flag == invalid)
                );
            }
            let error = parse(&spec, &[b"-az?"])
                .err()
                .unwrap();
            assert!(matches!(
                error.code(),
                Code::Command(CommandError::ArgumentsFlagUnknown {
                    flag: b'z'
                })
            ));
            for flag in *b"to" {
                let word = [b'-', b'a', flag, b'?', b':', 0xff];
                let args = parse(&spec, &[&word]).unwrap();
                assert_eq!(args.flag_count(b'a'), 1);
                assert_eq!(args.get(flag), Some(BStr::new(&word[3..])));
            }
        }

        /// Given repeated template flags, when parsed, then only their first occurrence defines value rules.
        #[test]
        fn first() {
            let args = parse(&spec(c"xx:y:y::"), &[b"-xx", b"-y", b"value"]).unwrap();
            assert_eq!(args.flag_count(b'x'), 2);
            assert_eq!(args.get(b'x'), None);
            assert_eq!(args.get(b'y'), Some(BStr::new(b"value")));
            let error = parse(&spec(c"xx:y:y::"), &[b"-y"])
                .err()
                .unwrap();
            assert!(matches!(
                error.code(),
                Code::Command(CommandError::ArgumentsFlagArgumentMissing {
                    flag: b'y'
                })
            ));
            let args = parse(&spec(c"x::xy:y"), &[b"-x"]).unwrap();
            assert!(
                args.flag_entry(b'x')
                    .unwrap()
                    .optional_value()
            );
            let args = parse(&spec(c"x:xx::"), &[b"-x", b"-?"]).unwrap();
            assert_eq!(args.get(b'x'), Some(BStr::new(b"-?")));
        }

        /// Given required and optional values, when absent, separated or non-string, then consumption stays exact.
        #[test]
        fn values() {
            let spec = spec(c"at:o::");
            let args = parse(&spec, &[b"-o", b"-a", b"--", b"-?"]).unwrap();
            assert!(
                args.flag_entry(b'o')
                    .unwrap()
                    .optional_value()
            );
            assert_eq!(args.flag_count(b'a'), 1);
            assert_eq!(args.string(0), Some(BStr::new(b"-?")));
            for word in [b"-1".as_slice(), b"-?", b"-\xff", b""] {
                let args = parse(&spec, &[b"-o", word]).unwrap();
                assert_eq!(args.get(b'o'), Some(BStr::new(word)));
                assert_eq!(args.count(), 0);
            }
            let core = test_core();
            for flag in *b"to" {
                let mut values = [
                    ArgValue::from(c"cmd"),
                    ArgValue::String(ArgString::from([b'-', flag].as_slice())),
                    ArgValue::Commands(Rc::new(CmdList::new(
                        core.client_borrow()
                            .queue()
                            .list_groups(),
                        core.mux_borrow()
                            .widths(),
                    ))),
                ];
                let error = spec
                    .parse(&mut values, b"cmd", b"")
                    .err()
                    .unwrap();
                assert!(
                    matches!(error.code(), Code::Command(CommandError::ArgumentsFlagArgumentNotString { flag: actual }) if *actual == flag)
                );
                assert!(matches!(values[2], ArgValue::Commands(_)));
            }
        }

        /// Given every registered command and flag byte, when parsed through either entry, then results agree.
        #[test]
        fn registry() {
            let core = test_core();
            for entry in CMD_TABLE {
                for flag in 0..=u8::MAX {
                    let mut values = [
                        ArgValue::from(entry.name),
                        ArgValue::String(ArgString::from([b'-', flag].as_slice())),
                        ArgValue::from(c"value"),
                    ];
                    let direct = entry
                        .args
                        .parse(
                            &mut values.clone(),
                            entry
                                .name
                                .to_bytes(),
                            entry
                                .usage
                                .to_bytes(),
                        );
                    let registered = parse_command(&mut values, None, 0, Default::default());
                    match (direct, registered) {
                        (Ok(args), Ok(command)) => assert_eq!(
                            args.print(
                                core.mux_borrow()
                                    .widths()
                            ),
                            command
                                .args()
                                .print(
                                    core.mux_borrow()
                                        .widths()
                                )
                        ),
                        (Err(expected), Err(actual)) => {
                            let cause = match actual.code() {
                                Code::Command(CommandError::ArgumentsCommand {
                                    cause,
                                    ..
                                }) => cause.as_ref(),
                                Code::Command(CommandError::ArgumentsUsage {
                                    ..
                                }) => &actual,
                                other => panic!("unexpected command refusal: {other:?}"),
                            };
                            assert_eq!(format!("{:?}", expected.code()), format!("{:?}", cause.code()));
                            assert_eq!(expected.message(), cause.message());
                        }
                        _ => panic!("parse results differ for {:?}, byte {flag}", entry.name),
                    }
                }
            }
        }
    }

    /// Given generated menu prefixes and partial items, when choosing each kind, then the original walk agrees.
    #[test]
    fn menu_kinds() {
        fn walk(arguments: &Args, index: usize) -> ArgumentParseKind {
            let mut position = 0;
            loop {
                if position == index {
                    return ArgumentParseKind::ARGS_PARSE_STRING;
                }
                let name = arguments
                    .string(position)
                    .unwrap();
                position += 1;
                if name.is_empty() {
                    continue;
                }
                if position == index {
                    return ArgumentParseKind::ARGS_PARSE_STRING;
                }
                position += 1;
                if position == index {
                    return ArgumentParseKind::ARGS_PARSE_COMMANDS_OR_STRING;
                }
                position += 1;
            }
        }

        let core = test_core();
        let block = Rc::new(CmdList::new(
            core.client_borrow()
                .queue()
                .list_groups(),
            core.mux_borrow()
                .widths(),
        ));
        let callback = CMD_DISPLAY_MENU_ENTRY
            .args
            .cb
            .unwrap();
        for seed in 0..512 {
            let mut args = Args::default();
            let mut cursor = 0;
            for index in 0..=60 {
                let expected = walk(&args, index);
                let actual = callback(&args, index, &mut cursor).unwrap();
                assert!(actual == expected, "seed {seed}, position {index}");
                let value = if (seed >> (index % 9)) & 1 == 0 {
                    ArgValue::from(c"")
                } else {
                    match (seed + index) % 3 {
                        0 => ArgValue::from(c"name-\xff"),
                        1 => ArgValue::Commands(Rc::clone(&block)),
                        _ => ArgValue::None,
                    }
                };
                args.values_mut()
                    .push(value);
            }
        }
    }

    /// Given owned words and a block, when parsed, then consumed slots empty without cloning their storage.
    #[test]
    fn moves() {
        let core = test_core();
        let block = Rc::new(CmdList::new(
            core.client_borrow()
                .queue()
                .list_groups(),
            core.mux_borrow()
                .widths(),
        ));
        let mut values = [
            ArgValue::from(c"cmd"),
            ArgValue::from(c"-a"),
            ArgValue::from(c"-t"),
            ArgValue::String(ArgString::from(vec![0xff; 24])),
            ArgValue::from(c"-tfused"),
            ArgValue::String(ArgString::from(vec![b'x'; 24])),
            ArgValue::Commands(Rc::clone(&block)),
        ];
        let flag_storage = values[3]
            .text()
            .as_ptr();
        let positional_storage = values[5]
            .text()
            .as_ptr();
        let spec = ArgumentParseSpec {
            template: c"a::t:",
            lower: 2,
            upper: 2,
            cb: Some(|_, _, _| Ok(ArgumentParseKind::ARGS_PARSE_COMMANDS_OR_STRING)),
        };

        let args = spec
            .parse(&mut values, b"cmd", b"")
            .unwrap();

        for index in [3, 5, 6] {
            assert!(matches!(values[index], ArgValue::None));
        }
        for index in [0, 1, 2, 4] {
            assert!(matches!(values[index], ArgValue::String(_)));
        }
        assert_eq!(args.flag_count(b'a'), 1);
        assert!(
            args.flag_entry(b'a')
                .unwrap()
                .optional_value()
        );
        assert_eq!(args.flag_count(b't'), 2);
        assert_eq!(
            args.flag_values(b't')[0]
                .text()
                .as_ptr(),
            flag_storage
        );
        assert_eq!(args.get(b't'), Some(BStr::new(b"fused")));
        assert_eq!(
            args.string(0)
                .unwrap()
                .as_ptr(),
            positional_storage
        );
        let Some(ArgValue::Commands(retained)) = args.value(1) else {
            panic!("block retained its kind");
        };
        assert!(Rc::ptr_eq(retained, &block));
        assert_eq!(Rc::strong_count(&block), 2);
    }

    mod positional_kinds {
        use super::{ArgString, ArgValue, ArgumentParseKind, BStr, CmdList, Rc, test_core};

        /// Given a string or command block, when checked, then each accepted kind retains its original value.
        #[test]
        fn accepted_kinds_preserve_strings_and_command_identity() {
            let core = test_core();
            let list = Rc::new(CmdList::new(
                core.client_borrow()
                    .queue()
                    .list_groups(),
                core.mux_borrow()
                    .widths(),
            ));
            let commands = ArgValue::from(Rc::clone(&list));
            let string = ArgValue::String(ArgString::from(b"raw-\xff"));
            for kind in [ArgumentParseKind::ARGS_PARSE_STRING, ArgumentParseKind::ARGS_PARSE_COMMANDS_OR_STRING]
            {
                let accepted = string
                    .clone()
                    .parsed_as(kind, 1)
                    .unwrap();
                assert_eq!(accepted.string(), Some(BStr::new(b"raw-\xff")));
            }
            for kind in
                [ArgumentParseKind::ARGS_PARSE_COMMANDS, ArgumentParseKind::ARGS_PARSE_COMMANDS_OR_STRING]
            {
                let ArgValue::Commands(accepted) = commands
                    .clone()
                    .parsed_as(kind, 2)
                    .unwrap()
                else {
                    panic!("accepted command block changed kind");
                };
                assert!(Rc::ptr_eq(&list, &accepted));
            }
            assert!(matches!(
                string
                    .parsed_as(ArgumentParseKind(99), 1)
                    .unwrap(),
                ArgValue::None
            ));
        }
    }

    mod parse_round_trip {
        use super::{ArgValue, ArgumentParseSpec, BStr, WidthTable};

        /// Given an optional flag and raw positional bytes, when parsed and printed, then the separator survives.
        #[test]
        fn optional_flags_leave_following_flags_and_raw_words_intact() {
            // Given
            let spec = ArgumentParseSpec {
                template: c"a::b:",
                lower: 1,
                upper: 1,
                cb: None,
            };
            let mut values: Vec<_> = [c"cmd", c"-a", c"-b", c"value", c"word-\xff"]
                .into_iter()
                .map(ArgValue::from)
                .collect();

            // When
            let args = spec
                .parse(&mut values, b"cmd", b"[argument]")
                .unwrap();

            // Then
            assert_eq!(args.flag_count(b'a'), 1);
            assert_eq!(args.get(b'a'), None);
            assert_eq!(args.get(b'b'), Some(BStr::new(b"value")));
            assert_eq!(args.string(0), Some(BStr::new(b"word-\xff")));
            assert_eq!(args.print(&WidthTable::default()), b"-a -b value word-\\377");
        }
    }
}
