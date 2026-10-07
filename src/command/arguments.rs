use crate::app::core::CoreState;
use crate::app::log::LogBytes;
use crate::command::cmd::{CmdList, CmdListPrint, Command, log_argv_bytes, template_replace};
use crate::command::cmd_queue::{QueueItemHandle, QueueItemId, RetainedClient};
use crate::command::command_queues::CommandQueues;
use crate::command::parser::CommandParseInput;
use crate::error::{CommandError, NumberRefusal};

use crate::platform::bytes::c_string_bytes;
use crate::platform::compat::strtonum::{StrtonumError, strtonum};
use crate::terminal::utf8::Utf8State;
use bstr::{BStr, BString};
use smallvec::SmallVec;
use std::ffi::CStr;
use std::mem;
use std::rc::Rc;
use std::slice;

pub(crate) use super::arg_string::ArgString;

/// One argument value: a word, or a `{ }` block the command parser has
/// already turned into a command list. Text borrows last as long as the value is borrowed.
#[derive(Clone, Default)]
pub enum ArgValue {
    /// A value of no kind, which C left in zeroed slots; it prints as nothing.
    #[default]
    None,
    String(ArgString),
    /// A block shares its list with whatever else holds it, such as the key
    /// binding `bind-key` makes from it. The list caches its text for string readers.
    Commands(Rc<CmdList>),
}

impl From<Rc<CmdList>> for ArgValue {
    #[inline]
    fn from(list: Rc<CmdList>) -> Self {
        Self::Commands(list)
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
            Self::Commands(list) => list.printed_text(),
        }
    }

    /// The kind as the parse log names it.
    #[inline]
    fn kind_name(&self) -> &'static str {
        match self {
            Self::None => "NONE",
            Self::String(_) => "STRING",
            Self::Commands(_) => "COMMANDS",
        }
    }

    /// Checks the command's positional kind before transferring the parser-owned value.
    // Keep conversion separate so the caller moves the whole value instead of rebuilding its fields.
    #[inline(never)]
    fn parsed_as(self, kind: ArgumentParseKind, number: usize) -> crate::error::Result<Self> {
        match kind {
            ArgumentParseKind::ARGS_PARSE_INVALID => crate::fatalx!("unexpected argument type"),
            ArgumentParseKind::ARGS_PARSE_STRING if !matches!(self, Self::String(_)) => {
                Err(CommandError::ArgumentsStringRequired {
                    position: number,
                }
                .into())
            }
            ArgumentParseKind::ARGS_PARSE_COMMANDS if !matches!(self, Self::Commands(_)) => {
                Err(CommandError::ArgumentsCommandsRequired {
                    position: number,
                }
                .into())
            }
            ArgumentParseKind::ARGS_PARSE_STRING
            | ArgumentParseKind::ARGS_PARSE_COMMANDS
            | ArgumentParseKind::ARGS_PARSE_COMMANDS_OR_STRING => Ok(self),
            _ => Ok(Self::None),
        }
    }
}

impl From<&CStr> for ArgValue {
    fn from(string: &CStr) -> Self {
        Self::String(ArgString::from(string.to_bytes()))
    }
}

/// One flag as it was given: how many times, and with which values.
struct ArgEntry {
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

/// A command's parsed arguments: its flags and the positional values after
/// them.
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
    fn flag_entry(&self, flag: u8) -> Option<&ArgEntry> {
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
    pub(crate) fn flag_count(&self, flag: u8) -> u32 {
        self.flag_entry(flag)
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
            .iter()
            .map(|entry| entry.flag)
    }

    /// The values given for `flag`, in occurrence order.
    #[inline]
    #[must_use]
    pub(crate) fn flag_values(&self, flag: u8) -> &[ArgValue] {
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
pub struct ArgumentParseKind(u32);
impl ArgumentParseKind {
    pub const ARGS_PARSE_INVALID: Self = Self(0);
    pub const ARGS_PARSE_STRING: Self = Self(1);
    pub const ARGS_PARSE_COMMANDS_OR_STRING: Self = Self(2);
    pub const ARGS_PARSE_COMMANDS: Self = Self(3);
}
/// Called once per increasing position with the accepted prefix and a callback-owned cursor.
/// The cursor starts at zero for each command and never survives argument parsing.
pub(crate) type ArgumentParseCallback =
    Option<fn(&Args, usize, &mut usize) -> crate::error::Result<ArgumentParseKind>>;
#[derive(Copy, Clone)]
pub struct ArgumentParseSpec {
    pub template: &'static CStr,
    /// Fewest positional arguments accepted.
    pub lower: u32,
    /// Most positional arguments accepted; `u32::MAX` leaves the count unbounded.
    pub upper: u32,
    pub cb: ArgumentParseCallback,
}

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

/// Compiled from the template; only ASCII alphanumeric flags can reach its value rules.
#[derive(Clone, Copy)]
pub(super) struct FlagRules {
    known: u128,
    takes_value: u128,
    optional_value: u128,
}

impl FlagRules {
    pub(super) const fn new(template: &CStr) -> Self {
        let template = template.to_bytes();
        let mut rules = Self {
            known: 0,
            takes_value: 0,
            optional_value: 0,
        };
        let mut index = 0;
        while index < template.len() {
            let flag = template[index];
            if flag.is_ascii_alphanumeric() {
                let bit = 1 << flag;
                // Linear lookup used the first occurrence, even if a later one has different colons.
                if rules.known & bit == 0 {
                    rules.known |= bit;
                    if index + 1 < template.len() && template[index + 1] == b':' {
                        rules.takes_value |= bit;
                        if index + 2 < template.len() && template[index + 2] == b':' {
                            rules.optional_value |= bit;
                        }
                    }
                }
            }
            index += 1;
        }
        rules
    }
}

impl ArgumentParseSpec {
    /// Reads the flag group at `*index`, if present, and advances past its value.
    fn flags(
        rules: &FlagRules,
        values: &mut [ArgValue],
        args: &mut Args,
        index: &mut usize,
    ) -> crate::error::Result<FlagWord> {
        // Keep the flag word borrowed while a separate-word value moves out of the disjoint suffix.
        let (head, following) = values.split_at_mut(*index + 1);
        let ArgValue::String(word) = &head[*index] else {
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
            if rules.known & bit == 0 {
                return Err(CommandError::ArgumentsFlagUnknown {
                    flag,
                }
                .into());
            }
            if rules.takes_value & bit == 0 {
                crate::log_debug!("args_parse_flags: -{}", LogBytes(&[flag]));
                args.set(flag, None, false);
                continue;
            }
            let optional_argument = rules.optional_value & bit != 0;
            let rest = &word[position + 1..];
            args.parse_flag_argument(following, index, rest, flag, optional_argument)?;
            return Ok(FlagWord::Parsed);
        }
        Ok(FlagWord::Parsed)
    }

    /// Returns the kind accepted at positional `index`, preserving the callback's refusal reason.
    fn callback_type(
        &self,
        args: &Args,
        index: usize,
        cursor: &mut usize,
    ) -> crate::error::Result<ArgumentParseKind> {
        let Some(callback) = self.cb else {
            return Ok(ArgumentParseKind::ARGS_PARSE_STRING);
        };
        callback(args, index, cursor)
    }
}
use crate::platform::compat::vis::VisFlags;

/// How far one argv word took the flag scan.
enum FlagWord {
    /// A flag group; the scan goes on with the next word.
    Parsed,
    /// Not a flag group, or `--`: the positional arguments start here.
    End,
    /// The caller supplies the command's canonical name and usage specification.
    Usage,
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
        following: &mut [ArgValue],
        i: &mut usize,
        rest: &[u8],
        flag: u8,
        optional_argument: bool,
    ) -> crate::error::Result<()> {
        let value = if !rest.is_empty() {
            ArgValue::String(ArgString::from(rest))
        } else {
            match following.first_mut() {
                Some(value @ ArgValue::String(_)) if !(optional_argument && looks_like_flag(value.text())) => {
                    *i += 1;
                    mem::take(value)
                }
                // Nothing follows, or an optional value would take the next flag.
                Some(ArgValue::String(_)) | None => {
                    if !optional_argument {
                        return Err(CommandError::ArgumentsFlagArgumentMissing {
                            flag,
                        }
                        .into());
                    }
                    crate::log_debug!("args_parse_flag_argument: -{} (optional)", LogBytes(&[flag]));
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
        crate::log_debug!("args_parse_flag_argument: -{} = {}", LogBytes(&[flag]), LogBytes(value.text()));
        self.set(flag, Some(value), false);
        Ok(())
    }
}

impl ArgumentParseSpec {
    /// Parses command-name-first values against this command's flag and positional rules.
    /// Accepted positional and separate-word flag values are moved out, leaving `ArgValue::None` slots.
    pub(crate) fn parse(
        &self,
        values: &mut [ArgValue],
        name: &[u8],
        usage: &[u8],
    ) -> crate::error::Result<Args> {
        let mut args = Args::default();
        let rules = FlagRules::new(self.template);
        self.parse_into(&rules, &mut args, values, name, usage)?;
        Ok(args)
    }

    /// Fills an empty destination in its owning command; on refusal the caller discards that command.
    pub(super) fn parse_into(
        &self,
        rules: &FlagRules,
        args: &mut Args,
        values: &mut [ArgValue],
        name: &[u8],
        usage: &[u8],
    ) -> crate::error::Result<()> {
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
        crate::log_debug!("args_parse: flags end at {} of {}", cursor, values.len());

        // Positional callbacks see accepted arguments only; diagnostics number them from one.
        let mut callback_cursor = 0;
        for (index, value) in values
            .iter_mut()
            .enumerate()
            .skip(cursor)
        {
            crate::log_debug!("args_parse: {} = {} (type {})", index, LogBytes(value.text()), value.kind_name());
            let position = args
                .values
                .len();
            let kind = self.callback_type(args, position, &mut callback_cursor)?;
            let accepted = mem::take(value).parsed_as(kind, position + 1)?;
            args.values
                .push(accepted);
        }

        let count = args
            .values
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
}

impl Args {
    /// A copy with `%1`, `%2`… in every value replaced by `words`.
    ///
    /// The copy is rebuilt one occurrence at a time, so an optional-value
    /// mark is not carried over and a flag with values counts only those
    /// values.
    pub(crate) fn copy_with_template(&self, core: &crate::app::core::CoreState, words: &[BString]) -> Args {
        // Step 1: keep the destination outside the frame, just as the list copier does.
        let mut copy = Args::default();
        let mut frame = ArgsCopyFrame::new(self, &mut copy, words);
        // Step 2: fill values in order, letting the list copier handle each block's descendants.
        while let Some(list) = frame.next_child(&mut copy, words) {
            frame.accept(&mut copy, ArgValue::from(Rc::new(list.copy_with_template(core, words))));
        }
        copy
    }

    /// Removes both kinds of block edges before the command's fields are dropped.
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
    pub(crate) fn print(&self, utf8: &Utf8State) -> Vec<u8> {
        CommandPrinter::arguments(self, utf8)
    }
}

/// Where an Args copy has got to: each flag's values in byte order, then the positional values.
enum CopyCursor<'a> {
    Flag {
        index: usize,
        entry: &'a ArgEntry,
        next: usize,
    },
    Value(usize),
}

/// Suspends an Args copy at a block edge; the list copier supplies that child's copy.
///
/// The list copier pushes and pops one of these for every nested block, so it
/// holds only its source and cursor; the destination Args stays in its command.
pub(super) struct ArgsCopyFrame<'a> {
    source: &'a Args,
    cursor: CopyCursor<'a>,
}

impl<'a> ArgsCopyFrame<'a> {
    /// Starts copying into an empty destination, reserving its positional storage once.
    pub(super) fn new(args: &'a Args, copy: &mut Args, words: &[BString]) -> Self {
        log_argv_bytes(
            words
                .iter()
                .map(|word| word.as_slice()),
            c"args_copy",
        );
        copy.values
            .reserve(
                args.values
                    .len(),
            );
        let mut frame = Self {
            source: args,
            cursor: CopyCursor::Value(0),
        };
        frame.enter_flag(copy, 0);
        frame
    }

    /// Moves on to `next`, rebuilding a valueless flag's count at once, or to
    /// the positional values once no flag is left.
    fn enter_flag(&mut self, copy: &mut Args, index: usize) {
        let Some(entry) = self
            .source
            .flags
            .get(index)
        else {
            self.cursor = CopyCursor::Value(0);
            return;
        };
        if entry
            .values
            .is_empty()
        {
            for _ in 0..entry.count {
                copy.set(entry.flag, None, false);
            }
        }
        self.cursor = CopyCursor::Flag {
            index,
            entry,
            next: 0,
        };
    }

    fn next_value(&mut self, copy: &mut Args) -> Option<&'a ArgValue> {
        loop {
            match self.cursor {
                CopyCursor::Flag {
                    index,
                    entry,
                    ref mut next,
                } => {
                    if let Some(value) = entry
                        .values
                        .get(*next)
                    {
                        *next += 1;
                        return Some(value);
                    }
                    self.enter_flag(copy, index + 1);
                }
                CopyCursor::Value(ref mut next) => {
                    let value = self
                        .source
                        .values
                        .get(*next)?;
                    *next += 1;
                    return Some(value);
                }
            }
        }
    }

    pub(super) fn next_child(&mut self, copy: &mut Args, words: &[BString]) -> Option<&'a CmdList> {
        while let Some(value) = self.next_value(copy) {
            let copied = match value {
                ArgValue::None => ArgValue::None,
                ArgValue::String(string) => {
                    let mut expanded = string.clone();
                    // A replaced word may bring a `%` for the next one, so check before each
                    // word; without one, template_replace would only copy the text again.
                    for (index, word) in (1..).zip(words) {
                        if expanded.contains(&b'%') {
                            expanded = ArgString::from(template_replace(&expanded, word, index));
                        }
                    }
                    ArgValue::String(expanded)
                }
                ArgValue::Commands(list) => return Some(list),
            };
            self.accept(copy, copied);
        }
        None
    }

    /// Stores the copy of the value `next_value` last returned.
    pub(super) fn accept(&mut self, copy: &mut Args, value: ArgValue) {
        match self.cursor {
            CopyCursor::Flag {
                entry,
                ..
            } => copy.set(entry.flag, Some(value), false),
            CopyCursor::Value(_) => copy
                .values
                .push(value),
        }
    }
}

/// One Args scope owns its C-string boundary, never the bytes of a nested list.
struct ArgsPrintFrame<'a> {
    utf8: &'a Utf8State,
    start: usize,
    first_nul: Option<usize>,
    command_space: bool,
    flags: slice::Iter<'a, ArgEntry>,
    flag_values: slice::Iter<'a, ArgValue>,
    flag: u8,
    last_optional: bool,
    flags_done: bool,
    values: slice::Iter<'a, ArgValue>,
}

impl<'a> ArgsPrintFrame<'a> {
    fn bare_flags(&mut self, args: &Args, out: &mut Vec<u8>) {
        // The bare group precedes valued flags, regardless of byte order.
        for entry in &args.flags {
            if entry.optional_value
                || !entry
                    .values
                    .is_empty()
            {
                continue;
            }
            if self.is_empty(out) {
                out.push(b'-');
            }
            for _ in 0..entry.count {
                self.bytes(out, &[entry.flag]);
            }
        }
    }

    fn is_empty(&self, out: &[u8]) -> bool {
        matches!(out.get(self.start), None | Some(0))
    }

    fn separate(&self, out: &mut Vec<u8>) {
        if !self.is_empty(out) {
            out.push(b' ');
        }
    }

    fn bytes(&mut self, out: &mut Vec<u8>, bytes: &[u8]) {
        if self
            .first_nul
            .is_none()
            && let Some(index) = bytes
                .iter()
                .position(|&byte| byte == 0)
        {
            self.first_nul = Some(out.len() + index);
        }
        out.extend_from_slice(bytes);
    }

    fn print_flag(&mut self, out: &mut Vec<u8>, flag: u8) {
        self.separate(out);
        self.bytes(out, &[b'-', flag]);
    }

    fn next_value(&mut self, out: &mut Vec<u8>) -> Option<&'a ArgValue> {
        while !self.flags_done {
            if let Some(value) = self
                .flag_values
                .next()
            {
                self.print_flag(out, self.flag);
                return Some(value);
            }
            match self
                .flags
                .next()
            {
                Some(entry) if entry.optional_value => {
                    self.print_flag(out, entry.flag);
                    self.last_optional = true;
                }
                Some(entry)
                    if !entry
                        .values
                        .is_empty() =>
                {
                    self.flag = entry.flag;
                    self.flag_values = entry
                        .values
                        .iter();
                    self.last_optional = false;
                }
                Some(_) => {}
                None => {
                    self.flags_done = true;
                    if self.last_optional {
                        out.extend_from_slice(b" --");
                    }
                }
            }
        }
        self.values
            .next()
    }

    fn finish(&self, out: &mut Vec<u8>) {
        if let Some(end) = self.first_nul {
            out.truncate(end);
        }
        if self.command_space && out.len() == self.start {
            out.pop();
        }
    }
}

enum PrintFrame<'a> {
    List {
        list: &'a CmdList,
        flags: CmdListPrint,
        index: usize,
    },
    Args(ArgsPrintFrame<'a>),
    CloseBlock,
}

/// All three print entry points share one buffer and a heap-backed path stack.
#[derive(Default)]
pub(super) struct CommandPrinter<'a> {
    out: Vec<u8>,
    frames: Vec<PrintFrame<'a>>,
}

impl<'a> CommandPrinter<'a> {
    pub(super) fn list(list: &'a CmdList, flags: CmdListPrint) -> Vec<u8> {
        let mut printer = Self::default();
        printer
            .frames
            .push(PrintFrame::List {
                list,
                flags,
                index: 0,
            });
        printer.finish()
    }

    pub(super) fn command(command: &'a Command, utf8: &'a Utf8State) -> Vec<u8> {
        let mut printer = Self::default();
        printer.start_command(command, utf8);
        printer.finish()
    }

    fn arguments(args: &'a Args, utf8: &'a Utf8State) -> Vec<u8> {
        let mut printer = Self::default();
        printer.start_args(args, utf8, false);
        printer.finish()
    }

    fn start_args(&mut self, args: &'a Args, utf8: &'a Utf8State, command_space: bool) {
        // Establish the frame in its slot before output mutates its scope state.
        self.frames
            .push(PrintFrame::Args(ArgsPrintFrame {
                utf8,
                start: self
                    .out
                    .len(),
                first_nul: None,
                command_space,
                flags: args
                    .flags
                    .iter(),
                flag_values: [].iter(),
                flag: 0,
                last_optional: false,
                flags_done: false,
                values: args
                    .values
                    .iter(),
            }));
        let PrintFrame::Args(scope) = self
            .frames
            .last_mut()
            .unwrap()
        else {
            unreachable!("the newly pushed frame is an Args scope");
        };
        scope.bare_flags(args, &mut self.out);
    }

    fn start_command(&mut self, command: &'a Command, utf8: &'a Utf8State) {
        self.out
            .extend_from_slice(
                command
                    .entry()
                    .name
                    .to_bytes(),
            );
        self.out
            .push(b' ');
        self.start_args(command.args(), utf8, true);
    }

    fn separator(&mut self, flags: CmdListPrint, group_changes: bool) {
        let double = group_changes && !flags.contains(CmdListPrint::NO_GROUPS);
        let separator: &[u8] = match (flags.contains(CmdListPrint::ESCAPED), double) {
            (false, false) => b" ; ",
            (false, true) => b" ;; ",
            (true, false) => b" \\; ",
            (true, true) => b" \\;\\; ",
        };
        self.out
            .extend_from_slice(separator);
    }

    fn finish(mut self) -> Vec<u8> {
        while let Some(frame) = self
            .frames
            .last_mut()
        {
            match frame {
                PrintFrame::List {
                    list,
                    flags,
                    index,
                } => {
                    let commands = list.commands();
                    let Some(command) = commands.get(*index) else {
                        self.frames
                            .pop();
                        continue;
                    };
                    let previous = *index;
                    *index += 1;
                    let (flags, utf8) = (*flags, list.utf8());
                    if previous != 0 {
                        self.separator(flags, commands[previous - 1].group() != command.group());
                    }
                    self.start_command(command, utf8);
                }
                PrintFrame::Args(scope) => {
                    let Some(value) = scope.next_value(&mut self.out) else {
                        scope.finish(&mut self.out);
                        self.frames
                            .pop();
                        continue;
                    };
                    // Even None receives its separator before its kind is inspected.
                    scope.separate(&mut self.out);
                    match value {
                        ArgValue::String(string) => {
                            // Escaping encodes NUL; quoting and complete UTF-8 characters cannot introduce it.
                            args_escape_into(scope.utf8, string, &mut self.out);
                        }
                        ArgValue::None => {}
                        ArgValue::Commands(list) => {
                            self.out
                                .extend_from_slice(b"{ ");
                            self.frames
                                .push(PrintFrame::CloseBlock);
                            // Child Args truncate their own NULs; names and separators are
                            // NUL-free. Never scan or recopy the completed child output.
                            self.frames
                                .push(PrintFrame::List {
                                    list,
                                    flags: CmdListPrint::empty(),
                                    index: 0,
                                });
                        }
                    }
                }
                PrintFrame::CloseBlock => {
                    self.out
                        .extend_from_slice(b" }");
                    self.frames
                        .pop();
                }
            }
        }
        self.out
    }
}

const ESCAPE_DOUBLE: u8 = 1;
const ESCAPE_SINGLE: u8 = 2;
const ESCAPE_VIS: u8 = 4;

/// Quoting and vis requirements share one byte walk, but remain independent decisions.
const ESCAPE_CLASSES: [u8; 256] = {
    let mut classes = [0; 256];
    let mut index = 0;
    while index < classes.len() {
        let byte = index as u8;
        if matches!(byte, b' ' | b'#' | b'\'' | b';' | b'$' | b'{' | b'}' | b'%') {
            classes[index] |= ESCAPE_DOUBLE;
        }
        if matches!(byte, b' ' | b'"') {
            classes[index] |= ESCAPE_SINGLE;
        }
        if !matches!(byte, 0x20..=0x7e) || matches!(byte, b'\\' | b'"' | b'$') {
            classes[index] |= ESCAPE_VIS;
        }
        index += 1;
    }
    classes
};

/// `word` quoted and escaped so the command parser reads it back unchanged.
pub(crate) fn args_escape(utf8: &Utf8State, word: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    args_escape_into(utf8, word, &mut out);
    out
}

/// Appends a quoted and escaped word without replacing existing output bytes.
pub(crate) fn args_escape_into(utf8: &Utf8State, word: &[u8], out: &mut Vec<u8>) {
    // Step 1: an empty word would vanish without quotes.
    if word.is_empty() {
        out.extend_from_slice(b"''");
        return;
    }

    // Step 2: the quotes the word needs; a lone quotable byte or `~` is
    // backslashed instead.
    let mut classes = 0;
    for &byte in word {
        classes |= ESCAPE_CLASSES[usize::from(byte)];
    }
    let quote = if classes & ESCAPE_DOUBLE != 0 {
        Some(b'"')
    } else if classes & ESCAPE_SINGLE != 0 {
        Some(b'\'')
    } else {
        None
    };
    if let &[only] = word
        && only != b' '
        && (quote.is_some() || only == b'~')
    {
        out.extend_from_slice(&[b'\\', only]);
        return;
    }

    // Step 3: a leading `~` needs protection except inside single quotes.
    if let Some(quote) = quote {
        out.push(quote);
    }
    if quote != Some(b'\'') && word.first() == Some(&b'~') {
        out.push(b'\\');
    }

    // Step 4: vis is the identity for printable ASCII without its escape-sensitive bytes.
    if classes & ESCAPE_VIS == 0 {
        out.extend_from_slice(word);
    } else {
        let mut flags = VisFlags::OCTAL | VisFlags::CSTYLE | VisFlags::TAB | VisFlags::NL;
        if quote == Some(b'"') {
            flags |= VisFlags::DQ;
        }
        utf8.strvis_into(out, word, flags);
    }
    if let Some(quote) = quote {
        out.push(quote);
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
            Some(ArgValue::Commands(list)) => {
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
                .item = Some(item);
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
        core.command_queues()
            .retain_client(target_client, 1);
        state.retained_client = target_client.map(|client| RetainedClient::from_retained(core, client));
        state
            .input
            .target
            .copy_from(&target);
        state
    }

    /// The commands, with `%1`, `%2`… replaced by `words`: a copy of the
    /// block, or the text parsed after replacement.
    pub(crate) fn commands(
        &mut self,
        core: &crate::app::core::CoreState,
        words: &[BString],
    ) -> crate::error::Result<Rc<CmdList>> {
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
            // Text without a `%` would only be copied again.
            if text.contains(&b'%') {
                text = template_replace(&text, word, index);
            }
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
) -> crate::error::Result<Rc<CmdList>> {
    let queued = CommandQueues::new(core).item(item);
    let mut state = PreparedCommandState::prepare(command, queued, index, None, false, expand);
    let result = state.commands(core, &[]);
    if let Err(error) = &result {
        CommandQueues::new(core)
            .item(item)
            .report(error);
    }
    result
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
impl Args {
    /// The last value of `flag` for the number parsers. A flag that is not
    /// there is "missing"; one given without a value is `valueless`.
    fn number_text(&self, flag: u8, valueless: NumberRefusal) -> Result<&BStr, NumberRefusal> {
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
    pub(crate) fn number(&self, flag: u8, min_value: i64, max_value: i64) -> Result<i64, NumberRefusal> {
        let value = self.number_text(flag, NumberRefusal::Missing)?;
        parse_number(value, min_value, max_value)
    }

    /// The last value of `flag` parsed as a number or percentage of `current_value`.
    pub(crate) fn percentage(
        &self,
        flag: u8,
        min_value: i64,
        max_value: i64,
        current_value: i64,
    ) -> Result<i64, NumberRefusal> {
        let value = self.number_text(flag, NumberRefusal::Empty)?;
        parse_percentage(value, min_value, max_value, current_value)
    }

    pub(crate) fn number_and_expand(
        &self,
        core: &crate::app::core::CoreState,
        item: QueueItemId,
        flag: u8,
        min_value: i64,
        max_value: i64,
    ) -> Result<i64, NumberRefusal> {
        let value = self.number_text(flag, NumberRefusal::Missing)?;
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
    ) -> Result<i64, NumberRefusal> {
        let value = self.number_text(flag, NumberRefusal::Empty)?;
        parse_number_or_percentage(value, min_value, max_value, current_value, |text| {
            expand_for_target(core, item, text)
        })
    }
}

/// Parses raw bytes as a number in `min_value..=max_value`.
pub(crate) fn parse_number(value: &[u8], min_value: i64, max_value: i64) -> Result<i64, NumberRefusal> {
    strtonum(value, min_value, max_value).map_err(|error| match error {
        StrtonumError::Invalid => NumberRefusal::Invalid,
        StrtonumError::TooSmall => NumberRefusal::TooSmall,
        StrtonumError::TooLarge => NumberRefusal::TooLarge,
    })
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
) -> Result<i64, NumberRefusal> {
    let Some(percentage) = value.strip_suffix(b"%") else {
        return parse_number(&expand(value), min_value, max_value);
    };
    let percentage = parse_number(&expand(percentage), 0, 1000)?;
    let number = current_value * percentage / 100;
    if number < min_value {
        return Err(NumberRefusal::TooSmall);
    }
    if number > max_value {
        return Err(NumberRefusal::TooLarge);
    }
    Ok(number)
}

/// Parses raw bytes as a number or a percentage of `current_value`.
pub(crate) fn parse_percentage(
    value: &[u8],
    min_value: i64,
    max_value: i64,
    current_value: i64,
) -> Result<i64, NumberRefusal> {
    if value.is_empty() {
        return Err(NumberRefusal::Empty);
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

    use smallvec::smallvec;
    use std::ffi::{CStr, CString};

    use super::*;
    use crate::command::cmd::test_support::parse_command;
    use crate::error::Message;

    fn number_message(result: Result<i64, NumberRefusal>) -> Result<i64, Vec<u8>> {
        result.map_err(|refusal| refusal.message())
    }

    mod flag_rules {
        use super::*;
        use crate::error::Code;

        fn spec(template: &'static CStr) -> ArgumentParseSpec {
            ArgumentParseSpec {
                template,
                lower: 0,
                upper: u32::MAX,
                cb: None,
            }
        }

        fn parse(spec: &ArgumentParseSpec, words: &[&[u8]]) -> crate::error::Result<Args> {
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
                    .optional_value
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
                    .optional_value
            );
            assert_eq!(args.flag_count(b'a'), 1);
            assert_eq!(args.string(0), Some(BStr::new(b"-?")));
            for word in [b"-1".as_slice(), b"-?", b"-\xff", b""] {
                let args = parse(&spec, &[b"-o", word]).unwrap();
                assert_eq!(args.get(b'o'), Some(BStr::new(word)));
                assert_eq!(args.count(), 0);
            }
            let core = crate::app::core::test_support::test_core();
            for flag in *b"to" {
                let mut values = [
                    ArgValue::from(c"cmd"),
                    ArgValue::String(ArgString::from([b'-', flag].as_slice())),
                    ArgValue::Commands(Rc::new(CmdList::new(&core))),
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
            let core = crate::app::core::test_support::test_core();
            for entry in crate::command::cmd::CMD_TABLE {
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
                            args.print(core.utf8()),
                            command
                                .args()
                                .print(core.utf8())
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

        let core = crate::app::core::test_support::test_core();
        let block = Rc::new(CmdList::new(&core));
        let callback = crate::command::cmd_display_menu::CMD_DISPLAY_MENU_ENTRY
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
                args.values
                    .push(value);
            }
        }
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
                let copy = args.copy_with_template(&core, &[BString::from(b"unused")]);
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

    /// Given owned words and a block, when parsed, then consumed slots empty without cloning their storage.
    #[test]
    fn moves() {
        let core = crate::app::core::test_support::test_core();
        let block = Rc::new(CmdList::new(&core));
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
                .optional_value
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

    /// Given a cached block and its clone, when the sole owner's list is appended, then text is refreshed.
    #[test]
    fn cache_refresh() {
        let core = crate::app::core::test_support::test_core();
        let mut value = ArgValue::from(CmdList::parse(&core, b"send-keys first", None).unwrap());
        assert_eq!(value.text(), b"send-keys first");
        let clone = value.clone();
        assert_eq!(
            value
                .text()
                .as_ptr(),
            clone
                .text()
                .as_ptr()
        );
        drop(clone);

        let ArgValue::Commands(list) = &mut value else {
            panic!("command block retained");
        };
        let command = parse_command(&mut [ArgValue::from(c"kill-server")], None, 0, Default::default()).unwrap();
        Rc::get_mut(list)
            .unwrap()
            .append(command);
        assert_eq!(value.text(), b"send-keys first ;; kill-server");
    }

    /// Given out-of-order repeated flags, when read, printed and copied, then ordering and first marks survive.
    #[test]
    fn flag_order() {
        let core = crate::app::core::test_support::test_core();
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
        assert_eq!(args.print(core.utf8()), b"-aa -A \"%1\" -A raw-\\377 -t \"%2\" -z --");

        let copy = args.copy_with_template(&core, &[BString::from(b"one"), BString::from(b"two")]);
        assert_eq!(
            copy.flags()
                .collect::<Vec<_>>(),
            b"Aatz"
        );
        for (flag, count) in [(b'A', 2), (b'a', 2), (b't', 1), (b'z', 1)] {
            assert_eq!(copy.flag_count(flag), count);
        }
        assert_eq!(copy.print(core.utf8()), b"-aa -A one -A raw-\\377 -t two -z one");
    }

    /// Given more than two positions with a block, when parsed and copied, then values, words and bytes agree.
    #[test]
    fn positional_order() {
        let core = crate::app::core::test_support::test_core();
        let block = CmdList::parse(&core, b"send-keys '%2'", None).unwrap();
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
            args.words()
                .collect::<Vec<_>>(),
            [BStr::new(b"%1"), BStr::new(b"raw-\xff"), BStr::new(b"send-keys \"%2\""), BStr::new(b"tail")]
        );
        assert_eq!(args.print(core.utf8()), b"\"%1\" raw-\\377 { send-keys \"%2\" } tail");

        let copy = args.copy_with_template(&core, &[BString::from(b"one"), BString::from(b"two")]);
        assert_eq!(
            copy.values()
                .len(),
            4
        );
        assert_eq!(
            copy.words()
                .collect::<Vec<_>>(),
            [BStr::new(b"one"), BStr::new(b"raw-\xff"), BStr::new(b"send-keys two"), BStr::new(b"tail")]
        );
        assert_eq!(copy.print(core.utf8()), b"one raw-\\377 { send-keys two } tail");
    }

    mod positional_kinds {
        use super::*;

        /// Given a string or command block, when checked, then each accepted kind retains its original value.
        #[test]
        fn accepted_kinds_preserve_strings_and_command_identity() {
            let core = crate::app::core::test_support::test_core();
            let list = Rc::new(CmdList::new(&core));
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
        use super::*;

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
            assert_eq!(args.print(&Utf8State::default()), b"-a -b value word-\\377");
        }
    }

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
    fn numbered_errors_keep_blocks_shared() {
        let _core = crate::app::core::test_support::test_core();
        let string = ArgValue::String(ArgString::from(b"\xff"));
        assert_eq!(
            string
                .clone()
                .parsed_as(ArgumentParseKind::ARGS_PARSE_COMMANDS, 2)
                .err()
                .map(|error| error.message()),
            Some(b"argument 2 must be { commands }".to_vec())
        );
        let list = Rc::new(CmdList::new(&_core));
        let commands = ArgValue::from(Rc::clone(&list));
        assert_eq!(
            commands
                .clone()
                .parsed_as(ArgumentParseKind::ARGS_PARSE_STRING, 3)
                .err()
                .map(|error| error.message()),
            Some(b"argument 3 must be \"string\"".to_vec())
        );
        let copied = commands
            .parsed_as(ArgumentParseKind::ARGS_PARSE_COMMANDS_OR_STRING, 1)
            .ok()
            .unwrap();
        let ArgValue::Commands(copied) = copied else {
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
            flags: SmallVec::new(),
            values: smallvec![
                ArgValue::None,
                ArgValue::String(ArgString::default()),
                ArgValue::String(ArgString::from(b"\xff")),
                ArgValue::String(ArgString::from(b"before\0after")),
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
        args.print(&Utf8State::default())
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

    /// Given UTF-8 and invalid bytes, when escaped, then complete characters stay byte-identical.
    #[test]
    fn escaping_keeps_four_byte_characters() {
        // Given
        let _ctype = crate::terminal::utf8::tests::utf8_fixture();

        // When / Then
        assert_eq!(args_escape(_ctype.utf8(), "😀".as_bytes()), "😀".as_bytes());
        assert_eq!(args_escape(_ctype.utf8(), b"a\xf0\x9f\x98\x80\xff"), b"a\xf0\x9f\x98\x80\\377");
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
        let cmdlist = Rc::new(CmdList::new(&_core));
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

        let escaped = args_escape(&Utf8State::default(), raw.to_bytes());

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
                .map(|args| args.print(&Utf8State::default()))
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

    /// Escaping forms kept from the differential run against the C-shaped
    /// `args_escape`.
    #[test]
    fn escaping_edge_cases() {
        let _guard = crate::terminal::utf8::tests::utf8_fixture();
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
            assert_eq!(args_escape(_guard.utf8(), word), escaped, "{}", word.escape_ascii());
        }
    }

    mod escape_append {
        use super::*;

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
            let fixture = crate::terminal::utf8::tests::utf8_fixture();
            let prefix = b"existing\0output\\";
            let mut out = prefix.to_vec();
            for word in words() {
                let expected = args_escape(fixture.utf8(), &word);
                out.truncate(prefix.len());
                args_escape_into(fixture.utf8(), &word, &mut out);
                assert_eq!(&out[..prefix.len()], prefix);
                assert_eq!(&out[prefix.len()..], expected, "{}", word.escape_ascii());
                assert!(!expected.contains(&0), "{}", word.escape_ascii());
                args_escape_into(fixture.utf8(), &word, &mut out);
                assert_eq!(&out[prefix.len() + expected.len()..], expected, "{}", word.escape_ascii());
            }
        }

        /// Given arbitrary leading bytes, when strvis escapes a word, then only a leading tilde stays a tilde.
        #[test]
        fn home_prefix() {
            let fixture = crate::terminal::utf8::tests::utf8_fixture();
            let flags = VisFlags::OCTAL | VisFlags::CSTYLE | VisFlags::TAB | VisFlags::NL;
            for mut word in words() {
                for leading_tilde in [false, true] {
                    if leading_tilde {
                        word.insert(0, b'~');
                    }
                    for flags in [flags, flags | VisFlags::DQ] {
                        let escaped = fixture
                            .utf8()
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
            let entry = crate::command::cmd::cmd_find(b"display-message").unwrap();
            let mut list = CmdList::new(&core);
            let mut expected_list = Vec::new();
            for word in words() {
                let value = ArgValue::String(ArgString::from(word.as_slice()));
                let mut args = with_vector(&[c"prefix", c"", c"tail"]);
                args.values[1] = value.clone();
                args.set(b't', Some(value), false);
                let escaped = args_escape(core.utf8(), &word);
                let mut expected = b"-t ".to_vec();
                expected.extend_from_slice(&escaped);
                expected.extend_from_slice(b" prefix ");
                expected.extend_from_slice(&escaped);
                expected.extend_from_slice(b" tail");
                assert_eq!(args.print(core.utf8()), expected, "{}", word.escape_ascii());
                if !expected_list.is_empty() {
                    expected_list.extend_from_slice(b" ; ");
                }
                expected_list.extend_from_slice(b"display-message ");
                expected_list.extend_from_slice(&expected);
                list.append(Command::new(entry, args, None, 0, crate::command::parser::CmdParseFlags::empty()));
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
            let entry = crate::command::cmd::cmd_find(b"display-message").unwrap();
            let command =
                |args| Command::new(entry, args, None, 0, crate::command::parser::CmdParseFlags::empty());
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

            let mut list = CmdList::new(&core);
            for (index, bytes) in corpus
                .iter()
                .enumerate()
            {
                let mut args = Args::default();
                args.set(b't', Some(word(bytes)), false);
                args.values
                    .extend([ArgValue::None, word(bytes), word(b""), ArgValue::None]);
                if index % 7 == 0 {
                    list.start_group(&core);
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

            let mut child = CmdList::new(&core);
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
                let mut parent = CmdList::new(&core);
                let mut args = Args::default();
                args.set(b't', Some(ArgValue::Commands(Rc::new(child))), false);
                args.values
                    .extend([
                        word(b"parent\0tail"),
                        ArgValue::Commands(Rc::new(CmdList::new(&core))),
                        ArgValue::None,
                    ]);
                if depth == 1 {
                    args.set(0, Some(word(b"flag\0value")), false);
                }
                parent.append(command(args));
                parent.start_group(&core);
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
            list.start_group(&core);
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
                        .print(core.utf8())
                        .escape_ascii()
                )
                .unwrap();
                writeln!(
                    transcript,
                    "command {index}: {}",
                    command
                        .print(core.utf8())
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
            assert_eq!(
                number_message(parse_percentage(value, 0, 1000, 200)),
                expected.map_err(|refusal| refusal.to_vec()),
                "{}",
                value.escape_ascii()
            );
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
                let error = CmdList::parse(&core, source, None)
                    .err()
                    .expect("arguments are refused");
                assert_eq!(error.message(), expected, "{}", source.escape_ascii());
            }
        }

        /// Given numeric boundary inputs, when parsed, then empty, invalid and range errors remain distinct.
        #[test]
        fn number_boundaries() {
            assert_eq!(number_message(parse_number(b"", 0, 10)), Err(b"invalid".to_vec()));
            assert_eq!(number_message(parse_number(b"-1", 0, 10)), Err(b"too small".to_vec()));
            assert_eq!(number_message(parse_number(b"11", 0, 10)), Err(b"too large".to_vec()));
            assert_eq!(number_message(parse_percentage(b"", 0, 10, 10)), Err(b"empty".to_vec()));
            assert_eq!(
                number_message(parse_number_or_percentage(b"", 0, 10, 10, <[u8]>::to_vec)),
                Err(b"invalid".to_vec())
            );
            assert_eq!(
                number_message(parse_number_or_percentage(b"50%", 6, 10, 10, <[u8]>::to_vec)),
                Err(b"too small".to_vec())
            );
            assert_eq!(
                number_message(parse_number_or_percentage(b"200%", 0, 10, 10, <[u8]>::to_vec)),
                Err(b"too large".to_vec())
            );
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
        use crate::command::parser::{CmdParseFlags, CommandParseInput};
        use crate::error::{Code, Message};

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

        fn commands_at_zero(
            _args: &Args,
            index: usize,
            _cursor: &mut usize,
        ) -> crate::error::Result<ArgumentParseKind> {
            if index == 0 {
                return Ok(ArgumentParseKind::ARGS_PARSE_COMMANDS);
            }
            Ok(ArgumentParseKind::ARGS_PARSE_STRING)
        }

        fn commands_or_string(
            _args: &Args,
            _index: usize,
            _cursor: &mut usize,
        ) -> crate::error::Result<ArgumentParseKind> {
            Ok(ArgumentParseKind::ARGS_PARSE_COMMANDS_OR_STRING)
        }

        fn refuse_second(
            _args: &Args,
            index: usize,
            _cursor: &mut usize,
        ) -> crate::error::Result<ArgumentParseKind> {
            if index == 1 {
                return Err(CommandError::ArgumentsAboveMaximum {
                    maximum: 1,
                }
                .into());
            }
            Ok(ArgumentParseKind::ARGS_PARSE_STRING)
        }

        fn depends_on_flag(
            args: &Args,
            _index: usize,
            _cursor: &mut usize,
        ) -> crate::error::Result<ArgumentParseKind> {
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

        fn shown_number(result: Result<i64, NumberRefusal>) -> (i64, String) {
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
                    Word(bytes) => ArgValue::String(ArgString::from(*bytes)),
                    Commands(source) => ArgValue::from(parsed_list(core, source)),
                })
                .collect()
        }

        /// The parsed arguments, or the refusal as the transcript shows it: the
        /// reason, or "(null)" for a usage error.
        fn parse(core: &CoreState, spec: &ArgumentParseSpec, inputs: &[Input]) -> Result<Args, String> {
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
            writeln!(out, "  print: {}", shown(&arguments.print(core.utf8()))).unwrap();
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
            writeln!(out, "  copy: {} {copied_flags:?}", shown(&copy.print(core.utf8()))).unwrap();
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
                let shown = match CmdList::parse(&_core, source.to_bytes(), Some(&mut input)) {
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
        let copy = args.copy_with_template(&core, &[BString::from(b"%2"), BString::from(b"last")]);
        assert_eq!(copy.string(0), Some(BStr::new(b"last")));
        assert_eq!(copy.string(1), Some(BStr::new(b"plain")));
        // `%%` takes the first word, which leaves `%2` for the second.
        assert_eq!(copy.string(2), Some(BStr::new(b"100last")));
    }

    mod tree_edges {
        use super::*;

        include!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/command/deep_process_tests.rs"));

        fn list(core: &CoreState, args: Args) -> Rc<CmdList> {
            let mut list = CmdList::new(core);
            list.append(Command::new(
                crate::command::cmd::cmd_find(b"display-message").unwrap(),
                args,
                None,
                0,
                crate::command::parser::CmdParseFlags::empty(),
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
            let before = core
                .command_state()
                .take_list_group();
            let copy = args.copy_with_template(&core, &[BString::from(b"changed")]);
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
                core.command_state()
                    .take_list_group(),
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
            run(concat!(module_path!(), "::deep_flags"), || {
                let core = crate::app::core::test_support::test_core();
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
                let printed = args.print(core.utf8());
                assert_eq!(printed.len(), 10_001 * b"-x { display-message ".len() + 10_001 * 2 + 4);
                eprintln!("TRACE flag copy before");
                let copy = args.copy_with_template(&core, &[BString::from(b"changed")]);
                let printed = copy.print(core.utf8());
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
        let copy = args.copy_with_template(&core, &[]);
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
        let copy = args.copy_with_template(&core, &[BString::from(b"a'b$c")]);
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
        let source = CmdList::parse_config(
            &core,
            b"if-shell true { if-shell true { display-message -t '%1' '%1' }; display-message '%%' }\ndisplay-message '%1%'",
            &mut CommandParseInput::default(),
        ).unwrap();
        let before = source.print(CmdListPrint::empty());
        let copy = source.copy_with_template(&core, &[BString::from(b"done")]);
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
