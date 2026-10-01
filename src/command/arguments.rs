use crate::app::core::CoreState;
use crate::app::log::LogBytes;
use crate::command::cmd::{CmdList, Command, log_argv_bytes, template_replace};
use crate::command::cmd_find::cmd_find_copy_state;
use crate::command::cmd_parse::{CommandParseInput, ParseError};
use crate::command::cmd_queue::{QueueItemHandle, QueueItemId, RetainedClient};
use crate::command::command_queues::CommandQueues;

use crate::platform::bytes::{ByteWriter, c_string_bytes, try_build_bytes};
use crate::platform::compat::strtonum::{StrtonumError, strtonum};
use crate::terminal::utf8::strvis_bytes;
use bstr::{BStr, BString};
use nix::errno::Errno;
use std::cell::OnceCell;
use std::collections::BTreeMap;
use std::ffi::CStr;
use std::rc::Rc;

/// One argument value: a word, or a `{ }` block the command parser has
/// already turned into a command list.
///
/// Text borrowed from a value lives in a heap buffer of its own, so it stays
/// valid while the value moves (for instance when the vector holding it
/// grows) and ends when the value is dropped.
#[derive(Default)]
pub enum ArgValue {
    /// A value of no kind, which C left in zeroed slots; it prints as nothing.
    #[default]
    None,
    String(BString),
    /// A block shares its list with whatever else holds it, such as the key
    /// binding `bind-key` makes from it. `printed` caches the list's text for
    /// callers that read the value as a string.
    Commands {
        list: Rc<CmdList>,
        printed: OnceCell<BString>,
    },
}

impl From<Rc<CmdList>> for ArgValue {
    #[inline]
    fn from(list: Rc<CmdList>) -> Self {
        Self::Commands {
            list,
            printed: OnceCell::new(),
        }
    }
}

impl ArgValue {
    /// The bytes of a string value, borrowed for as long as this value.
    #[inline]
    #[must_use]
    pub(crate) fn string(&self) -> Option<&BStr> {
        match self {
            Self::String(string) => Some(BStr::new(string.as_slice())),
            _ => None,
        }
    }

    /// The value as text: the word, the command block printed back, or
    /// nothing. The printed block is kept so the text can be borrowed.
    fn text(&self) -> &BStr {
        match self {
            Self::None => BStr::new(b""),
            Self::String(string) => BStr::new(string.as_slice()),
            Self::Commands {
                list,
                printed,
            } => BStr::new(
                printed
                    .get_or_init(|| BString::from(list.print(0)))
                    .as_slice(),
            ),
        }
    }

    /// The kind as the parse log names it.
    #[inline]
    fn kind_name(&self) -> &'static str {
        match self {
            Self::None => "NONE",
            Self::String(_) => "STRING",
            Self::Commands {
                ..
            } => "COMMANDS",
        }
    }

    /// Checks the command's positional kind before copying the parser-owned value.
    fn parsed_as(&self, kind: ArgumentParseKind, number: usize) -> Result<Self, ArgsError> {
        match kind {
            ArgumentParseKind::ARGS_PARSE_INVALID => crate::fatalx!("unexpected argument type"),
            ArgumentParseKind::ARGS_PARSE_STRING if !matches!(self, Self::String(_)) => {
                Err(ArgsError::Cause(format!("argument {number} must be \"string\"").into_bytes()))
            }
            ArgumentParseKind::ARGS_PARSE_COMMANDS if !matches!(self, Self::Commands { .. }) => {
                Err(ArgsError::Cause(format!("argument {number} must be {{ commands }}").into_bytes()))
            }
            ArgumentParseKind::ARGS_PARSE_STRING
            | ArgumentParseKind::ARGS_PARSE_COMMANDS
            | ArgumentParseKind::ARGS_PARSE_COMMANDS_OR_STRING => Ok(self.clone()),
            _ => Ok(Self::None),
        }
    }
}

impl From<&CStr> for ArgValue {
    fn from(string: &CStr) -> Self {
        Self::String(BString::from(string.to_bytes()))
    }
}

/// A clone shares the command list and starts without the printed text, as
/// C's value copy did.
impl Clone for ArgValue {
    fn clone(&self) -> Self {
        match self {
            Self::None => Self::None,
            Self::String(string) => Self::String(string.clone()),
            Self::Commands {
                list,
                ..
            } => Self::from(Rc::clone(list)),
        }
    }
}

/// One flag as it was given: how many times, and with which values.
struct ArgEntry {
    /// Times the flag appeared. A flag given without a value counts here
    /// without adding a value, so this can exceed `values.len()`.
    count: u32,
    /// Values in the order they were given.
    values: Vec<ArgValue>,
    /// Whether the occurrence that created the entry left out an optional
    /// value; later occurrences do not change it.
    optional_value: bool,
}

/// A command's parsed arguments: its flags and the positional values after
/// them.
#[derive(Default)]
pub struct Args {
    /// Keyed by flag byte: printing and the hook payload walk flags in byte
    /// order, as the C tree did.
    flags: BTreeMap<u8, ArgEntry>,
    values: Vec<ArgValue>,
}

impl Args {
    /// Records one occurrence of `flag`, keeping `value` unless it is absent
    /// or of no kind. `optional_value` only takes effect when this is the
    /// flag's first occurrence.
    pub fn set(&mut self, flag: u8, value: Option<ArgValue>, optional_value: bool) {
        let entry = self
            .flags
            .entry(flag)
            .or_insert_with(|| ArgEntry {
                count: 0,
                values: Vec::new(),
                optional_value,
            });
        entry.count += 1;
        if let Some(value) = value
            && !matches!(value, ArgValue::None)
        {
            entry
                .values
                .push(value);
        }
    }

    /// The last value given for `flag`, which is what a single-valued flag
    /// means.
    #[inline]
    fn last_value(&self, flag: u8) -> Option<&ArgValue> {
        self.flags
            .get(&flag)?
            .values
            .last()
    }

    /// How many times `flag` appeared, including occurrences without a value.
    #[inline]
    #[must_use]
    pub(crate) fn flag_count(&self, flag: u8) -> u32 {
        self.flags
            .get(&flag)
            .map_or(0, |entry| entry.count)
    }

    /// The last string value given for `flag`.
    #[inline]
    #[must_use]
    pub(crate) fn get(&self, flag: u8) -> Option<&BStr> {
        self.last_value(flag)?
            .string()
    }

    /// The flags that were given, in byte order.
    #[inline]
    pub(crate) fn flags(&self) -> impl Iterator<Item = u8> + '_ {
        self.flags
            .keys()
            .copied()
    }

    /// The values given for `flag`, in occurrence order.
    #[inline]
    #[must_use]
    pub(crate) fn flag_values(&self, flag: u8) -> &[ArgValue] {
        self.flags
            .get(&flag)
            .map_or(&[], |entry| {
                entry
                    .values
                    .as_slice()
            })
    }

    /// The number of positional values.
    #[inline]
    #[must_use]
    pub(crate) fn count(&self) -> usize {
        self.values
            .len()
    }

    /// The positional values in order.
    #[inline]
    #[must_use]
    pub(crate) fn values(&self) -> &[ArgValue] {
        &self.values
    }

    /// Positional words for argv consumers: command blocks are printed and empty slots omitted.
    pub(crate) fn words(&self) -> impl Iterator<Item = &BStr> + '_ {
        self.values
            .iter()
            .filter_map(|value| match value {
                ArgValue::None => None,
                _ => Some(BStr::new(c_string_bytes(value.text()))),
            })
    }

    /// Positional value `index`, if present.
    #[inline]
    #[must_use]
    pub(crate) fn value(&self, index: usize) -> Option<&ArgValue> {
        self.values
            .get(index)
    }

    /// Positional value `index` as bytes, including a printed command block.
    #[inline]
    #[must_use]
    pub(crate) fn string(&self, index: usize) -> Option<&BStr> {
        Some(
            self.value(index)?
                .text(),
        )
    }
}

/// A command argument prepared to be turned into a command list, possibly
/// several times with different `%1`… values (confirm-before, if-shell,
/// run-shell, command-prompt, display-panes).
///
/// Preparation returns an owned box retained by the deferred command's state.
#[derive(Default)]
pub struct PreparedCommandState {
    retained_client: Option<RetainedClient>,
    /// The argument was a `{ }` block: the list, shared with the command.
    commands: Option<Rc<CmdList>>,
    /// The argument's text, format-expanded when asked; empty for a block.
    command: BString,
    /// Where the commands are parsed from, with owned source bytes.
    input: CommandParseInput,
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct ArgumentParseKind(pub u32);
impl ArgumentParseKind {
    pub const ARGS_PARSE_INVALID: Self = Self(0);
    pub const ARGS_PARSE_STRING: Self = Self(1);
    pub const ARGS_PARSE_COMMANDS_OR_STRING: Self = Self(2);
    pub const ARGS_PARSE_COMMANDS: Self = Self(3);
}
pub type ArgumentParseCallback = Option<fn(&Args, usize) -> Result<ArgumentParseKind, ArgsError>>;
#[derive(Copy, Clone)]
pub struct ArgumentParseSpec {
    pub template: &'static CStr,
    pub lower: i32,
    pub upper: i32,
    pub cb: ArgumentParseCallback,
}

impl ArgumentParseSpec {
    /// Reads the flag group at `*index`, if present, and advances past its value.
    fn flags(&self, values: &[ArgValue], args: &mut Args, index: &mut usize) -> Result<FlagWord, ArgsError> {
        let ArgValue::String(word) = &values[*index] else {
            return Ok(FlagWord::End);
        };
        crate::log_debug!("args_parse_flags: next {}", LogBytes(word));
        let bytes = word.as_slice();
        if bytes.first() != Some(&b'-') || bytes.len() == 1 {
            return Ok(FlagWord::End);
        }
        *index += 1;
        if bytes == b"--" {
            return Ok(FlagWord::End);
        }

        let template = self
            .template
            .to_bytes();
        for (position, &flag) in bytes
            .iter()
            .enumerate()
            .skip(1)
        {
            if flag == b'?' {
                return Err(ArgsError::Usage);
            }
            // C asked `isalnum`; see `looks_like_flag` for why ASCII is the same.
            if !flag.is_ascii_alphanumeric() {
                return Err(flag_error(b"invalid flag ", flag, b""));
            }
            let Some(found) = template
                .iter()
                .position(|&candidate| candidate == flag)
            else {
                return Err(flag_error(b"unknown flag ", flag, b""));
            };
            // In the template, `x:` takes a value and `x::` takes an optional one.
            if template.get(found + 1) != Some(&b':') {
                crate::log_debug!("args_parse_flags: -{}", LogBytes(&[flag]));
                args.set(flag, None, false);
                continue;
            }
            let optional_argument = template.get(found + 2) == Some(&b':');
            let rest = &word[position + 1..];
            args.parse_flag_argument(values, index, rest, flag, optional_argument)?;
            return Ok(FlagWord::Parsed);
        }
        Ok(FlagWord::Parsed)
    }

    /// Returns the kind accepted at positional `index`, preserving the callback's refusal reason.
    fn callback_type(&self, args: &Args, index: usize) -> Result<ArgumentParseKind, ArgsError> {
        let Some(callback) = self.cb else {
            return Ok(ArgumentParseKind::ARGS_PARSE_STRING);
        };
        callback(args, index)
    }
}
use crate::platform::libc_bindings::{VIS_CSTYLE, VIS_DQ, VIS_NL, VIS_OCTAL, VIS_TAB};

/// Why [`args_parse`] refused a command's arguments.
#[derive(Debug, PartialEq, Eq)]
pub enum ArgsError {
    /// The arguments do not fit the command; the caller shows its usage.
    Usage,
    /// The reason, as the bytes of the message.
    Cause(Vec<u8>),
}

/// A refusal naming `flag`, spliced between `before` and `after`. The flag is
/// its raw byte, as C's `%c` printed it.
fn flag_error(before: &[u8], flag: u8, after: &[u8]) -> ArgsError {
    ArgsError::Cause([before, b"-", &[flag], after].concat())
}

/// How far one argv word took the flag scan.
enum FlagWord {
    /// A flag group; the scan goes on with the next word.
    Parsed,
    /// Not a flag group, or `--`: the positional arguments start here.
    End,
}

/// Whether a word would be read as a flag rather than as an optional value:
/// `-` followed by `-` or a letter.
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

impl Args {
    /// Takes the value of `flag`: the rest of its word, else the next word.
    ///
    /// An optional value is left out when no word follows or the next word looks
    /// like a flag; the flag is then recorded without a value.
    fn parse_flag_argument(
        &mut self,
        values: &[ArgValue],
        i: &mut usize,
        rest: &[u8],
        flag: u8,
        optional_argument: bool,
    ) -> Result<(), ArgsError> {
        let value = if !rest.is_empty() {
            ArgValue::String(BString::from(rest))
        } else {
            match values.get(*i) {
                Some(ArgValue::String(word)) if !(optional_argument && looks_like_flag(word)) => {
                    *i += 1;
                    ArgValue::String(word.clone())
                }
                // Nothing follows, or an optional value would take the next flag.
                Some(ArgValue::String(_)) | None => {
                    if !optional_argument {
                        return Err(flag_error(b"", flag, b" expects an argument"));
                    }
                    crate::log_debug!("args_parse_flag_argument: -{} (optional)", LogBytes(&[flag]));
                    self.set(flag, None, true);
                    return Ok(());
                }
                Some(_) => return Err(flag_error(b"", flag, b" argument must be a string")),
            }
        };
        crate::log_debug!("args_parse_flag_argument: -{} = {}", LogBytes(&[flag]), LogBytes(value.text()));
        self.set(flag, Some(value), false);
        Ok(())
    }
}

/// Parses `values` (the command name first) against the command's spec.
pub fn args_parse(parse: &ArgumentParseSpec, values: &[ArgValue]) -> Result<Box<Args>, ArgsError> {
    let mut args = Box::<Args>::default();
    if values.is_empty() {
        return Ok(args);
    }

    // Step 1: flag groups, from the word after the command name up to the
    // first word that is not one.
    let mut i = 1;
    while i < values.len() {
        match parse.flags(values, &mut args, &mut i)? {
            FlagWord::Parsed => {}
            FlagWord::End => break,
        }
    }
    crate::log_debug!("args_parse: flags end at {} of {}", i, values.len());

    // Step 2: positional arguments, each checked against the kind the command
    // accepts at its index.
    for (index, value) in values
        .iter()
        .enumerate()
        .skip(i)
    {
        crate::log_debug!("args_parse: {} = {} (type {})", index, LogBytes(value.text()), value.kind_name());
        let position = args
            .values
            .len();
        let r#type = parse.callback_type(&args, position)?;
        // Errors number arguments from 1.
        let number = args
            .values
            .len()
            + 1;
        let accepted = value.parsed_as(r#type, number)?;
        args.values
            .push(accepted);
    }

    // Step 3: the positional count against the command's bounds; -1 is no
    // bound. C printed the bounds with `%u`.
    let count = args
        .values
        .len() as u32;
    if parse.lower != -1 && count < parse.lower as u32 {
        let reason = format!("too few arguments (need at least {})", parse.lower as u32);
        return Err(ArgsError::Cause(reason.into_bytes()));
    }
    if parse.upper != -1 && count > parse.upper as u32 {
        let reason = format!("too many arguments (need at most {})", parse.upper as u32);
        return Err(ArgsError::Cause(reason.into_bytes()));
    }
    Ok(args)
}

/// A copy of `value` with `%1`, `%2`… replaced by `words`; a command block is
/// copied the same way, command by command.
impl ArgValue {
    fn copy_with_template(&self, core: &crate::app::core::CoreState, words: &[BString]) -> Self {
        match self {
            ArgValue::None => ArgValue::None,
            ArgValue::String(string) => {
                let mut expanded = string.to_vec();
                for (index, word) in (1..).zip(words) {
                    expanded = template_replace(&expanded, word, index);
                }
                ArgValue::String(BString::from(expanded))
            }
            ArgValue::Commands {
                list,
                ..
            } => ArgValue::from(Rc::new(list.copy_with_template(core, words))),
        }
    }
}

impl Args {
    /// A copy with `%1`, `%2`… in every value replaced by `words`.
    ///
    /// The copy is rebuilt one occurrence at a time, so an optional-value
    /// mark is not carried over and a flag with values counts only those
    /// values.
    pub(crate) fn copy_with_template(&self, core: &crate::app::core::CoreState, words: &[BString]) -> Args {
        log_argv_bytes(
            words
                .iter()
                .map(|word| word.as_slice()),
            c"args_copy",
        );
        let mut copy = Args::default();
        for (&flag, entry) in &self.flags {
            if entry
                .values
                .is_empty()
            {
                for _ in 0..entry.count {
                    copy.set(flag, None, false);
                }
            } else {
                for value in &entry.values {
                    let value = value.copy_with_template(core, words);
                    copy.set(flag, Some(value), false);
                }
            }
        }
        copy.values = self
            .values
            .iter()
            .map(|value| value.copy_with_template(core, words))
            .collect();
        copy
    }
}

/// Appends `-x`, separated from whatever the message already holds.
///
/// C spelled the separator into the format string and picked between two
/// `args_print_add` calls; the choice is the same one every appended piece
/// makes, so it is written once here.
fn args_print_flag(out: &mut ByteWriter, flag: u8) {
    if !out.is_c_string_empty() {
        out.bytes(b" ");
    }
    out.bytes(b"-");
    out.narrow_char(flag as i32);
}

impl ArgValue {
    /// Appends one argument value: a nested command list in braces, or an escaped
    /// word.
    fn print_to(&self, out: &mut ByteWriter) {
        // C separated before it looked at the type, so a value with nothing to
        // print still spaces the next one away.
        if !out.is_c_string_empty() {
            out.bytes(b" ");
        }

        match self {
            ArgValue::Commands {
                list,
                ..
            } => {
                out.bytes(b"{ ");
                out.bytes(&list.print(0));
                out.bytes(b" }");
            }
            ArgValue::String(string) => out.bytes(&args_escape(string)),
            ArgValue::None => {}
        }
    }
}

impl Args {
    /// Appends the flags that carry no value at all, as one `-abc` group.
    ///
    /// The leading `-` is written by whichever flag comes first. A flag repeated
    /// `count` times is printed that many times, which is how `-vvv` survives a
    /// round trip.
    fn print_bare_flags(&self, out: &mut ByteWriter) {
        for (&flag, entry) in &self.flags {
            if entry.optional_value
                || !entry
                    .values
                    .is_empty()
            {
                continue;
            }
            if out.is_c_string_empty() {
                out.bytes(b"-");
            }
            for _ in 0..entry.count {
                out.narrow_char(flag as i32);
            }
        }
    }

    /// Appends the flags that take a value, and reports the last entry printed.
    ///
    /// A flag with an optional value prints bare here rather than in the group
    /// above, because it has to stay separate from it; `args_print` needs the last
    /// entry to decide whether that leaves a trailing optional value to close.
    fn print_valued_flags(&self, out: &mut ByteWriter) -> Option<&ArgEntry> {
        let mut last = None;
        for (&flag, entry) in &self.flags {
            if entry.optional_value {
                args_print_flag(out, flag);
                last = Some(entry);
            } else if !entry
                .values
                .is_empty()
            {
                // The flag is repeated before each of its values, so `-t a -t b`
                // comes back as it was given.
                for value in &entry.values {
                    args_print_flag(out, flag);
                    value.print_to(out);
                }
                last = Some(entry);
            }
        }
        last
    }

    /// The arguments the way the parser would accept them back.
    ///
    /// A refused allocation is fatal, as it was when this grew the string
    /// through `xrealloc`/`xvasprintf`: there is no half-printed argument list
    /// worth returning. The failure is reported under the same name so the
    /// line stays comparable with the fixed C tmux.
    pub(crate) fn print(&self) -> Vec<u8> {
        let printed = try_build_bytes(|out| {
            // Step 1: the valueless flags, then the ones that take a value.
            self.print_bare_flags(out);
            let last = self.print_valued_flags(out);

            // Step 2: an optional value left open at the end would swallow
            // the first argument, so `--` closes it.
            if last.is_some_and(|entry| entry.optional_value) {
                out.bytes(b" --");
            }

            // Step 3: the argument vector.
            for value in &self.values {
                value.print_to(out);
            }
        });
        let mut printed = printed.unwrap_or_else(|_| crate::fatal!(Errno::ENOMEM, "xvasprintf"));
        // Callers read the result as a C string, as `strlcat` made it.
        printed.truncate(c_string_bytes(&printed).len());
        printed
    }
}

/// Bytes that make a word double-quoted when it is printed back.
const DOUBLE_QUOTED_BYTES: &[u8] = b" #';${}%";
/// Bytes that make a word single-quoted when none of the double-quoted ones
/// is present.
const SINGLE_QUOTED_BYTES: &[u8] = b" \"";

/// `word` quoted and escaped so the command parser reads it back unchanged.
pub(crate) fn args_escape(word: &[u8]) -> Vec<u8> {
    // Step 1: an empty word would vanish without quotes.
    if word.is_empty() {
        return b"''".to_vec();
    }

    // Step 2: the quotes the word needs; a lone quotable byte or `~` is
    // backslashed instead.
    let quote = if word
        .iter()
        .any(|byte| DOUBLE_QUOTED_BYTES.contains(byte))
    {
        Some(b'"')
    } else if word
        .iter()
        .any(|byte| SINGLE_QUOTED_BYTES.contains(byte))
    {
        Some(b'\'')
    } else {
        None
    };
    if let &[only] = word
        && only != b' '
        && (quote.is_some() || only == b'~')
    {
        return vec![b'\\', only];
    }

    // Step 3: the escaped text inside its quotes; a leading `~` would be a
    // home directory to the parser.
    let mut flags = VIS_OCTAL | VIS_CSTYLE | VIS_TAB | VIS_NL;
    if quote == Some(b'"') {
        flags |= VIS_DQ;
    }
    let escaped = strvis_bytes(word, flags);
    let home: &[u8] = if escaped.first() == Some(&b'~') { b"\\" } else { b"" };
    match quote {
        Some(b'\'') => [b"'", escaped.as_slice(), b"'"].concat(),
        Some(_) => [b"\"", home, escaped.as_slice(), b"\""].concat(),
        None if home.is_empty() => escaped,
        None => [home, escaped.as_slice()].concat(),
    }
}

impl PreparedCommandState {
    /// Reads positional argument `index` of `command`, or `default_command`
    /// when there are not that many, for turning into commands later.
    ///
    /// Text is format-expanded now when `expand` is set. With `wait`, the
    /// parsed commands run as part of `item`; the target client is held
    /// until the state is dropped.
    fn prepare(
        command: &Command,
        queued: QueueItemHandle<'_>,
        index: usize,
        default_command: Option<&[u8]>,
        wait: bool,
        expand: bool,
    ) -> Box<Self> {
        let core = queued.core;
        let item = queued.id;
        let mut state = Box::<PreparedCommandState>::default();
        let arguments = command.args();
        let text = match arguments.value(index) {
            Some(ArgValue::Commands {
                list,
                ..
            }) => {
                state.commands = Some(Rc::clone(list));
                return state;
            }
            Some(value) => value.text(),
            None => match default_command {
                Some(default) => BStr::new(default),
                None => crate::fatalx!("argument out of range"),
            },
        };
        state.command = if expand {
            let expanded = expand_for_target(core, item, text);
            BString::from(c_string_bytes(&expanded))
        } else {
            BString::from(text)
        };
        crate::log_debug!("args_make_commands_prepare: {}", LogBytes(&state.command));

        if wait {
            state
                .input
                .queue_item = Some((core.handle(), item));
        }
        state
            .input
            .file = command
            .file()
            .map(BString::from);
        state
            .input
            .line = command.line();
        let (target_client, target) = queued.target_keys();
        state
            .input
            .client = target_client;
        state
            .input
            .core = Some(core.handle());
        crate::command::cmd_queue::retain_queue_client(core, target_client, 1);
        state.retained_client = target_client.map(|client| RetainedClient::from_retained(core, client));
        cmd_find_copy_state(
            &mut state
                .input
                .fs,
            &target,
        );
        state
    }

    /// The commands, with `%1`, `%2`… replaced by `words`: a copy of the
    /// block, or the text parsed after replacement.
    pub(crate) fn commands(
        &mut self,
        core: &crate::app::core::CoreState,
        words: &[BString],
    ) -> Result<Rc<CmdList>, ParseError> {
        if let Some(list) = &self.commands {
            if words.is_empty() {
                return Ok(Rc::clone(list));
            }
            return Ok(Rc::new(list.copy_with_template(core, words)));
        }

        crate::log_debug!("args_make_commands: {}", LogBytes(&self.command));
        log_argv_bytes(
            words
                .iter()
                .map(|word| word.as_slice()),
            c"args_make_commands",
        );
        let mut text = self
            .command
            .to_vec();
        for (index, word) in (1..).zip(words) {
            text = template_replace(&text, word, index);
            crate::log_debug!("args_make_commands: %{} {}: {}", index, LogBytes(word), LogBytes(&text));
        }
        crate::log_debug!("args_make_commands: {}", LogBytes(&text));
        CmdList::parse(core, &text, Some(&mut self.input))
    }
}

/// The commands argument `index` of `command` makes, parsed at once; a
/// parse error is reported on `item` and gives null.
pub(crate) fn args_make_commands_now(
    core: &crate::app::core::CoreState,
    command: &Command,
    item: QueueItemId,
    index: usize,
    expand: bool,
) -> Option<Rc<CmdList>> {
    let queued = CommandQueues::new(core).item(item);
    let mut state = PreparedCommandState::prepare(command, queued, index, None, false, expand);
    match state.commands(core, &[]) {
        Ok(list) => Some(list),
        Err(error) => {
            CommandQueues::new(core)
                .item(item)
                .error_fmt(|message| {
                    message.bytes(
                        error
                            .message()
                            .to_bytes(),
                    )
                });
            None
        }
    }
}
/// Prepares an owned command argument using the queue's borrowed role root.
pub(crate) fn args_make_commands_prepare(
    core: &CoreState,
    command: &Command,
    item: QueueItemId,
    index: usize,
    default_command: Option<&[u8]>,
    wait: bool,
    expand: bool,
) -> Box<PreparedCommandState> {
    let queued = CommandQueues::new(core).item(item);
    PreparedCommandState::prepare(command, queued, index, default_command, wait, expand)
}
impl PreparedCommandState {
    /// The first command of a block, or the text up to its first space or comma, for a prompt.
    pub(crate) fn command_name(&self) -> &[u8] {
        let name = match &self.commands {
            Some(list) => list
                .commands()
                .first()
                .map_or(&b""[..], |command| {
                    command
                        .entry()
                        .name
                        .to_bytes()
                }),
            None => {
                let text = self
                    .command
                    .as_slice();
                let end = text
                    .iter()
                    .position(|byte| b" ,".contains(byte))
                    .unwrap_or(text.len());
                &text[..end]
            }
        };
        c_string_bytes(name)
    }
}
/// Why a number argument is refused: the text tmux prints after the flag.
type NumberError = &'static BStr;

fn strtonum_error(error: StrtonumError) -> NumberError {
    BStr::new(error.as_bytes())
}

impl Args {
    /// The last value of `flag` for the number parsers. A flag that is not
    /// there is "missing"; one given without a value is `valueless`.
    fn number_text(&self, flag: u8, valueless: NumberError) -> Result<&BStr, NumberError> {
        let entry = self
            .flags
            .get(&flag)
            .ok_or(BStr::new(b"missing"))?;
        let value = entry
            .values
            .last()
            .ok_or(valueless)?;
        Ok(value.text())
    }

    /// The last value of `flag` parsed as a number in `min_value..=max_value`.
    pub(crate) fn number(&self, flag: u8, min_value: i64, max_value: i64) -> Result<i64, &'static BStr> {
        let value = self.number_text(flag, BStr::new(b"missing"))?;
        parse_number(value, min_value, max_value)
    }

    /// The last value of `flag` parsed as a number or percentage of `current_value`.
    pub(crate) fn percentage(
        &self,
        flag: u8,
        min_value: i64,
        max_value: i64,
        current_value: i64,
    ) -> Result<i64, &'static BStr> {
        let value = self.number_text(flag, BStr::new(b"empty"))?;
        parse_percentage(value, min_value, max_value, current_value)
    }

    pub(crate) fn number_and_expand(
        &self,
        core: &crate::app::core::CoreState,
        item: QueueItemId,
        flag: u8,
        min_value: i64,
        max_value: i64,
    ) -> Result<i64, NumberError> {
        let value = self.number_text(flag, BStr::new(b"missing"))?;
        let expanded = expand_for_target(core, item, value);
        parse_number(&expanded, min_value, max_value)
    }

    /// Expands the number (after removing a trailing `%`) against the queued target.
    /// Unlike `percentage`, an empty value keeps the legacy "invalid" error.
    pub(crate) fn percentage_and_expand(
        &self,
        core: &crate::app::core::CoreState,
        item: QueueItemId,
        flag: u8,
        min_value: i64,
        max_value: i64,
        current_value: i64,
    ) -> Result<i64, NumberError> {
        let value = self.number_text(flag, BStr::new(b"empty"))?;
        parse_number_or_percentage(value, min_value, max_value, current_value, |text| {
            expand_for_target(core, item, text)
        })
    }
}

/// Parses raw bytes as a number in `min_value..=max_value`.
pub(crate) fn parse_number(value: &[u8], min_value: i64, max_value: i64) -> Result<i64, &'static BStr> {
    strtonum(value, min_value, max_value).map_err(strtonum_error)
}

/// `value` as a number in `minval..=maxval`, or, when it ends in `%`, as that
/// percentage (at most 1000) of `curval`, which must then be in range.
/// `expand` gives the text that is actually parsed.
fn parse_number_or_percentage(
    value: &[u8],
    min_value: i64,
    max_value: i64,
    current_value: i64,
    expand: impl FnOnce(&[u8]) -> Vec<u8>,
) -> Result<i64, NumberError> {
    let Some(percentage) = value.strip_suffix(b"%") else {
        return parse_number(&expand(value), min_value, max_value);
    };
    let percentage = parse_number(&expand(percentage), 0, 1000)?;
    let number = current_value * percentage / 100;
    if number < min_value {
        return Err(BStr::new(b"too small"));
    }
    if number > max_value {
        return Err(BStr::new(b"too large"));
    }
    Ok(number)
}

/// Parses raw bytes as a number or a percentage of `current_value`.
pub(crate) fn parse_percentage(
    value: &[u8],
    min_value: i64,
    max_value: i64,
    current_value: i64,
) -> Result<i64, &'static BStr> {
    if value.is_empty() {
        return Err(BStr::new(b"empty"));
    }
    parse_number_or_percentage(value, min_value, max_value, current_value, <[u8]>::to_vec)
}

/// `text` format-expanded against `item`'s target.
fn expand_for_target(core: &crate::app::core::CoreState, item: QueueItemId, text: &[u8]) -> Vec<u8> {
    crate::format::format_single_from_target(core, item, text).into()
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
    //!
    //! Allocation failure ends the process, so it goes through the shared
    //! [`crate::platform::alloc_failure_harness`] instead of being observed here.

    use std::ffi::{CStr, CString};

    use crate::app::log::{log_add_level, log_open};
    use crate::platform::alloc_failure_harness::{
        arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root, run_child,
    };

    use super::*;

    mod prepared_names {
        use super::*;

        /// Given raw command text, when its prompt name is read, then the first space, comma or NUL ends it.
        #[test]
        fn names_preserve_bytes_and_legacy_delimiters() {
            // Given
            for (text, expected) in [
                (b"".as_slice(), b"".as_slice()),
                (b"display-message value", b"display-message"),
                (b"one,two", b"one"),
                (b"\xff\0hidden", b"\xff"),
            ] {
                let prepared = PreparedCommandState {
                    command: BString::from(text),
                    ..PreparedCommandState::default()
                };

                // When / Then
                assert_eq!(prepared.command_name(), expected, "command {text:?}");
            }
        }
    }

    #[test]
    fn positional_kind_checks_keep_numbered_errors_and_share_command_blocks() {
        let _core = crate::app::core::test_core();
        let string = ArgValue::String(BString::from(b"\xff"));
        assert_eq!(
            string
                .parsed_as(ArgumentParseKind::ARGS_PARSE_COMMANDS, 2)
                .err(),
            Some(ArgsError::Cause(b"argument 2 must be { commands }".to_vec()))
        );
        let list = Rc::new(CmdList::new(&_core));
        let commands = ArgValue::from(Rc::clone(&list));
        assert_eq!(
            commands
                .parsed_as(ArgumentParseKind::ARGS_PARSE_STRING, 3)
                .err(),
            Some(ArgsError::Cause(b"argument 3 must be \"string\"".to_vec()))
        );
        let copied = commands
            .parsed_as(ArgumentParseKind::ARGS_PARSE_COMMANDS_OR_STRING, 1)
            .ok()
            .unwrap();
        let ArgValue::Commands {
            list: copied,
            ..
        } = copied
        else {
            panic!("command block lost its kind")
        };
        assert!(Rc::ptr_eq(&list, &copied));
        let accepted = string
            .parsed_as(ArgumentParseKind::ARGS_PARSE_STRING, 1)
            .ok()
            .unwrap();
        assert_eq!(accepted.string(), Some(BStr::new(b"\xff")));
    }

    #[test]
    fn positional_words_omit_empty_slots_and_keep_empty_raw_and_nul_cut_strings() {
        let args = Args {
            flags: BTreeMap::new(),
            values: vec![
                ArgValue::None,
                ArgValue::String(BString::default()),
                ArgValue::String(BString::from(b"\xff")),
                ArgValue::String(BString::from(b"before\0after")),
            ],
        };
        let words: Vec<_> = args
            .words()
            .collect();
        assert_eq!(words, [BStr::new(b""), BStr::new(b"\xff"), BStr::new(b"before")]);
    }

    /// The printed arguments, as the bytes a caller reads through the returned C
    /// string. The result is released here, on the caller's side of the contract.
    fn printed(args: &Args) -> Vec<u8> {
        args.print()
    }

    /// Arguments holding only positional words.
    fn with_vector(items: &[&CStr]) -> Args {
        let mut args = Args::default();
        args.values = items
            .iter()
            .map(|item| ArgValue::from(*item))
            .collect();
        args
    }

    /// The bytes a single argument prints as, which is the whole message when
    /// there are no flags.
    fn printed_argument(text: &CStr) -> Vec<u8> {
        printed(&mut with_vector(&[text]))
    }

    #[test]
    fn no_arguments_print_as_nothing() {
        assert_eq!(printed(&mut Args::default()), b"");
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

        assert_eq!(printed(&mut args), b"-avvv");
    }

    /// A flag is repeated in front of each of its values, which is the only form
    /// the parser reads back as the same list.
    #[test]
    fn a_flag_with_several_values_is_repeated_before_each() {
        let mut args = Args::default();
        args.set(b't', Some(ArgValue::from(c"first")), false);
        args.set(b't', Some(ArgValue::from(c"second")), false);

        assert_eq!(printed(&mut args), b"-t first -t second");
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

        assert_eq!(printed(&mut args), b"-az -t target");
    }

    /// A flag whose value is optional prints bare, and an argument after it would
    /// otherwise be read as that value, so `--` closes it.
    #[test]
    fn a_trailing_optional_value_flag_is_closed_with_a_separator() {
        let mut args = with_vector(&[c"argument"]);
        args.set(b'p', None, true);

        assert_eq!(printed(&mut args), b"-p -- argument");
    }

    /// `--` follows the last entry printed, not the last optional one, so a valued
    /// flag after it leaves nothing open to close.
    #[test]
    fn a_valued_flag_after_the_optional_one_needs_no_separator() {
        let mut args = with_vector(&[c"argument"]);
        args.set(b'p', None, true);
        args.set(b't', Some(ArgValue::from(c"target")), false);

        assert_eq!(printed(&mut args), b"-p -t target argument");
    }

    /// A value of no type contributes nothing but is still separated from its
    /// neighbours, which leaves the run of spaces the C string had.
    #[test]
    fn a_value_without_a_type_prints_only_its_separator() {
        let mut args = with_vector(&[c"before", c"ignored", c"after"]);
        args.values[1] = ArgValue::None;

        assert_eq!(printed(&mut args), b"before  after");
    }

    /// A nested command list prints as the braced form the parser accepts.
    #[test]
    fn a_command_list_value_prints_inside_braces() {
        let _core = crate::app::core::test_core();
        // An empty list is the one whose inner text needs no parser to produce,
        // which leaves the braces and their separators as the whole message.
        let cmdlist = Rc::new(CmdList::new(&_core));
        let mut args = Args::default();
        args.values
            .push(ArgValue::from(Rc::clone(&cmdlist)));

        let mut expected = b"{ ".to_vec();
        expected.extend_from_slice(&cmdlist.print(0));
        expected.extend_from_slice(b" }");

        assert_eq!(expected, b"{  }");
        assert_eq!(printed(&mut args), expected);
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

        let escaped = args_escape(raw.to_bytes());

        assert_eq!(printed_argument(&raw), escaped);
    }

    /// Length of the single argument the child prints. It is odd and unusual so no
    /// unrelated allocation in the child matches the message reservation, and it is
    /// plain text so its escape has the same length and the message buffer's first
    /// reservation is exactly this many bytes.
    const MESSAGE_SIZE: usize = 6151;

    const CHILD_ENV: &str = "SOMA_ARGS_PRINT_ALLOC_FAILURE_CHILD";
    const CHILD_TEST: &str = "command::arguments::tests::allocation_failure_child";
    const LOG_PREFIX: &str = "tmux-args-print-allocation-";
    const PROCEEDED: &str = "proceeded";

    /// A refused message allocation ends the process the way `xvasprintf` did when
    /// it grew this string, rather than returning a half-printed argument list or
    /// aborting in the allocator.
    #[test]
    fn message_allocation_failure_exits_like_fatal() {
        let run_root = new_run_root("args-print");
        let preload = compile_interposer(&run_root);

        let output = run_child(&run_root, CHILD_ENV, CHILD_TEST, MESSAGE_SIZE, Some(&preload));
        let log = child_log(&run_root, LOG_PREFIX);

        assert_eq!(
            output
                .status
                .code(),
            Some(1),
            "refused allocation did not exit like fatal: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            !stderr.contains("memory allocation of"),
            "aborted in the allocator instead of exiting like fatal:\n{stderr}",
        );
        // `xvasprintf` is what the fixed C tmux reported for this same failure.
        assert_timestamped_fatal(&log, "fatal: Cannot allocate memory: xvasprintf");
        assert!(
            !run_root
                .join(PROCEEDED)
                .exists(),
            "a half-printed argument list was still returned",
        );

        std::fs::remove_dir_all(&run_root).expect("failed to clean args-print allocation failure directory");
    }

    /// Negative control: the same child and the same argument with only the refused
    /// reservation removed, so the fatal above is attributable to the injected
    /// failure rather than to the payload or the harness.
    #[test]
    fn printing_succeeds_without_the_injected_failure() {
        let run_root = new_run_root("args-print-control");

        let output = run_child(&run_root, CHILD_ENV, CHILD_TEST, MESSAGE_SIZE, None);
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
        assert!(!log.contains("fatal:"), "control child reported a fatal without an injected failure:\n{log}",);
        assert!(
            run_root
                .join(PROCEEDED)
                .is_file(),
            "control child never printed its argument",
        );

        std::fs::remove_dir_all(&run_root).expect("failed to clean args-print allocation control directory");
    }

    #[test]
    fn allocation_failure_child() {
        if std::env::var_os(CHILD_ENV).is_none() {
            return;
        }
        // `fatal` reports to the log file rather than to a standard stream.
        log_add_level();
        log_open(b"args-print-allocation");

        // The whole fixture is built before arming, so only the message buffer's
        // own reservation can match the refused size.
        let text = CString::new(vec![b'x'; MESSAGE_SIZE]).expect("no NUL in the argument");
        let mut args = with_vector(&[&text]);

        arm_interposer();
        let message = printed(&mut args);

        assert_eq!(message, text.as_bytes(), "the argument did not print whole");
        drop(args);
        std::fs::write(PROCEEDED, b"1").expect("failed to record args-print progress");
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
            upper: -1,
            cb: None,
        };
        let parse = |words: &[&CStr]| {
            let values: Vec<ArgValue> = words
                .iter()
                .map(|word| ArgValue::from(*word))
                .collect();
            args_parse(&spec, &values).map(|args| args.print())
        };
        assert_eq!(parse(&[c"cmd", c"-\xe9"]).err(), Some(flag_error(b"invalid flag ", 0xe9, b"")));
        assert_eq!(parse(&[c"cmd", c"-a\xaa"]).err(), Some(flag_error(b"invalid flag ", 0xaa, b"")));
        assert_eq!(parse(&[c"cmd", c"-?"]).err(), Some(ArgsError::Usage));
        assert_eq!(parse(&[c"cmd", c"-b", c"-\xe9"]).ok(), Some(b"-b -\\351".to_vec()));
    }

    #[test]
    fn byte_accessors_cover_empty_non_utf8_nul_cut_and_missing_values() {
        let cut = CStr::from_bytes_until_nul(b"before\0after").expect("fixture has a NUL");
        let raw = CStr::from_bytes_with_nul(b"\xe9\xff\0").expect("fixture is a C string");
        let mut args = Args::default();
        args.set(b'e', Some(ArgValue::from(c"")), false);
        args.set(b'r', Some(ArgValue::from(raw)), false);
        args.set(b'r', Some(ArgValue::from(cut)), false);
        args.values = vec![ArgValue::from(c""), ArgValue::from(raw), ArgValue::from(cut)];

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
    fn byte_number_parsers_and_argument_methods_keep_existing_errors() {
        let mut args = Args::default();
        args.set(b'n', Some(ArgValue::from(c" 12")), false);
        args.set(b'p', Some(ArgValue::from(c"50%")), false);
        args.set(b'e', None, false);

        assert_eq!(parse_number(b" 12", 0, 20), Ok(12));
        assert_eq!(parse_number(b"\xff", 0, 20), Err(BStr::new(b"invalid")));
        assert_eq!(parse_number(b"12\0ignored", 0, 20), Err(BStr::new(b"invalid")));
        assert_eq!(parse_percentage(b"50%", 0, 1000, 200), Ok(100));
        assert_eq!(args.number(b'n', 0, 20), Ok(12));
        assert_eq!(args.number(b'x', 0, 20), Err(BStr::new(b"missing")));
        assert_eq!(args.percentage(b'p', 0, 1000, 200), Ok(100));
        assert_eq!(args.percentage(b'e', 0, 1000, 200), Err(BStr::new(b"empty")));
    }

    /// Escaping forms kept from the differential run against the C-shaped
    /// `args_escape`.
    #[test]
    fn escaping_edge_cases() {
        let _guard = crate::terminal::utf8::tests::utf8_ctype();
        let cases: &[(&[u8], &[u8])] = &[
            (b"~x", b"\\~x"),
            (b"~/dir", b"\\~/dir"),
            (b"~ home", b"\"\\~ home\""),
            (b" ", b"\" \""),
            (b"'", b"\\'"),
            (b"$HOME", b"\"\\$HOME\""),
            (b"it's", b"\"it's\""),
            (b"tab\there", b"tab\\there"),
            (b"\xe9\xff", b"\\351\\377"),
            (b"caf\xc3\xa9", b"caf\xc3\xa9"),
        ];
        for &(word, escaped) in cases {
            assert_eq!(args_escape(word), escaped, "{}", word.escape_ascii());
        }
    }

    /// Percentage forms kept from the differential run against the old
    /// C-string parser.
    #[test]
    fn percentage_edge_cases() {
        let cases: &[(&[u8], Result<i64, &BStr>)] = &[
            (b"", Err(BStr::new(b"empty"))),
            (b"%", Err(BStr::new(b"invalid"))),
            (b"50%", Ok(100)),
            (b"1000%", Err(BStr::new(b"too large"))),
            (b"1001%", Err(BStr::new(b"too large"))),
            (b"-1%", Err(BStr::new(b"too small"))),
            (b"50%%", Err(BStr::new(b"invalid"))),
            (b" 7", Ok(7)),
            (b"7 ", Err(BStr::new(b"invalid"))),
            (b"abc", Err(BStr::new(b"invalid"))),
        ];
        for &(value, expected) in cases {
            assert_eq!(parse_percentage(value, 0, 1000, 200), expected, "{}", value.escape_ascii());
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
        use crate::command::cmd_parse::{CMD_PARSE_NOALIAS, CommandParseInput};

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

        fn commands_at_zero(_args: &Args, index: usize) -> Result<ArgumentParseKind, ArgsError> {
            if index == 0 {
                return Ok(ArgumentParseKind::ARGS_PARSE_COMMANDS);
            }
            Ok(ArgumentParseKind::ARGS_PARSE_STRING)
        }

        fn commands_or_string(_args: &Args, _index: usize) -> Result<ArgumentParseKind, ArgsError> {
            Ok(ArgumentParseKind::ARGS_PARSE_COMMANDS_OR_STRING)
        }

        fn refuse_second(_args: &Args, index: usize) -> Result<ArgumentParseKind, ArgsError> {
            if index == 1 {
                return Err(ArgsError::Cause(b"second refused".to_vec()));
            }
            Ok(ArgumentParseKind::ARGS_PARSE_STRING)
        }

        fn depends_on_flag(args: &Args, _index: usize) -> Result<ArgumentParseKind, ArgsError> {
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
                spec(c"abc:d::vt:", 0, -1, None),
                spec(c"nrN:T:", 1, -1, Some(commands_or_string)),
                spec(c"", 0, 2, None),
                spec(c"Cp::t:", 1, 3, Some(commands_at_zero)),
                spec(c"x:", 0, -1, Some(refuse_second)),
                spec(c"Cbt:", 0, -1, Some(depends_on_flag)),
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
        fn digest(bytes: &[u8]) -> u64 {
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

        fn shown_number(result: Result<i64, &'static BStr>) -> (i64, String) {
            match result {
                Ok(number) => (number, "(null)".to_owned()),
                Err(cause) => (0, shown(cause)),
            }
        }

        fn parsed_list(core: &CoreState, source: &CStr) -> Rc<CmdList> {
            let mut input = CommandParseInput {
                flags: CMD_PARSE_NOALIAS,
                ..Default::default()
            };
            let Ok(list) = CmdList::parse(core, source.to_bytes(), Some(&mut input)) else {
                panic!("the test source parses");
            };
            list
        }

        // --- the representation-specific half of the harness ---

        fn input_values(core: &CoreState, inputs: &[Input]) -> Vec<ArgValue> {
            inputs
                .iter()
                .map(|input| match input {
                    Word(bytes) => ArgValue::String(BString::from(*bytes)),
                    Commands(source) => ArgValue::from(parsed_list(core, source)),
                })
                .collect()
        }

        /// The parsed arguments, or the refusal as the transcript shows it: the
        /// reason, or "(null)" for a usage error.
        fn parse(core: &CoreState, spec: &ArgumentParseSpec, inputs: &[Input]) -> Result<Box<Args>, String> {
            args_parse(spec, &input_values(core, inputs)).map_err(|error| match error {
                ArgsError::Usage => "(null)".to_owned(),
                ArgsError::Cause(reason) => reason
                    .escape_ascii()
                    .to_string(),
            })
        }

        fn positional_kind(arguments: &Args, index: usize) -> &'static str {
            match arguments.value(index) {
                Some(ArgValue::String(_)) => "string",
                Some(ArgValue::Commands {
                    ..
                }) => "commands",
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
            writeln!(out, "  print: {}", shown(&arguments.print())).unwrap();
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

            let words: Vec<String> = arguments
                .words()
                .map(|word| shown(word))
                .collect();
            writeln!(out, "  vector: {words:?}").unwrap();

            let copy = arguments.copy_with_template(core, &[BString::from(b"X"), BString::from(b"Y")]);
            let copied_flags: Vec<String> = copy
                .flags()
                .map(|flag| format!("{}x{}", flag.escape_ascii(), copy.flag_count(flag)))
                .collect();
            writeln!(out, "  copy: {} {copied_flags:?}", shown(&copy.print())).unwrap();
        }

        fn transcript() -> String {
            let _core = crate::app::core::test_core();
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
                    flags: CMD_PARSE_NOALIAS,
                    ..Default::default()
                };
                let shown = match CmdList::parse(&_core, source.to_bytes(), Some(&mut input)) {
                    Ok(list) => format!(
                        "ok {}",
                        list.print(0)
                            .escape_ascii()
                    ),
                    Err(error) => {
                        format!(
                            "error {}",
                            error
                                .message()
                                .to_bytes()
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
        fn parse_print_and_accessors_match_the_recorded_transcript() {
            let transcript = transcript();
            assert_eq!(
                digest(transcript.as_bytes()),
                SNAPSHOT_HASH,
                "argument transcript changed:\n{transcript}"
            );
        }
    }
}
