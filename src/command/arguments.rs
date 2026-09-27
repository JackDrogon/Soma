use crate::app::core::CoreHandle;
use crate::app::log::LogBytes;
use crate::app::server_client::server_client_unref;
use crate::command::cmd::{CmdList, argv_words, cmd_append_argv, cmd_get_args, cmd_log_argv, template_replace};
pub use crate::command::cmd::{cmd, cmd_list};
use crate::command::cmd_find::cmd_find_copy_state;
use crate::command::cmd_parse::{ParseError, cmd_parse_from_string, cmd_parse_input};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_target, cmdq_get_target_client};
use crate::format::format_single_from_target_bytes;
use std::ptr;

use crate::platform::bytes::{ByteWriter, build_c_string_or_fatal, c_string_bytes, try_build_bytes};
use crate::platform::compat::strtonum::{StrtonumError, strtonum_bytes};
use crate::platform::libc_bindings::free;
use crate::platform::xmalloc::{xmemdup, xstrdup};
use crate::terminal::utf8::strvis_bytes;
use bstr::BStr;
use nix::errno::Errno;
use std::cell::OnceCell;
use std::collections::BTreeMap;
use std::ffi::{CStr, CString};
use std::rc::Rc;

/// One argument value: a word, or a `{ }` block the command parser has
/// already turned into a command list.
///
/// Text borrowed from a value ([`ArgValue::string_ptr`], `args_get`,
/// `args_string`) lives in a heap buffer of its own, so it stays valid while
/// the value moves (for instance when the vector holding it grows) and ends
/// when the value is dropped.
#[derive(Default)]
pub enum ArgValue {
    /// A value of no kind, which C left in zeroed slots; it prints as nothing.
    #[default]
    None,
    String(CString),
    /// A block shares its list with whatever else holds it, such as the key
    /// binding `bind-key` makes from it. `printed` caches the list's text for
    /// callers that read the value as a string.
    Commands {
        list: Rc<CmdList>,
        printed: OnceCell<CString>,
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
            Self::String(string) => Some(BStr::new(string.to_bytes())),
            _ => None,
        }
    }

    /// A string value's text as the C string pointer consumers still take;
    /// null for any other kind, which reads as "no value".
    #[inline]
    #[must_use]
    pub fn string_ptr(&self) -> *const ::core::ffi::c_char {
        match self {
            Self::String(string) => string.as_ptr(),
            _ => ptr::null(),
        }
    }

    /// The value as text: the word, the command block printed back, or
    /// nothing. The printed block is kept so the text can be borrowed.
    fn as_text(&self) -> &CStr {
        match self {
            Self::None => c"",
            Self::String(string) => string,
            Self::Commands {
                list,
                printed,
            } => {
                printed.get_or_init(|| CString::new(list.print(0)).expect("a printed command list holds no NUL"))
            }
        }
    }

    /// The word or printed command block as bytes.
    #[inline]
    fn text(&self) -> &BStr {
        BStr::new(
            self.as_text()
                .to_bytes(),
        )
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
}

impl From<&CStr> for ArgValue {
    fn from(string: &CStr) -> Self {
        Self::String(string.to_owned())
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
    /// Keyed by flag byte: printing, [`args_flags`] and the hook payload walk
    /// flags in byte order, as the C tree did.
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
/// Callers hold it as the raw pointer [`args_make_commands_prepare`] gives
/// and release it with [`args_make_commands_free`].
pub struct args_command_state {
    /// The argument was a `{ }` block: the list, shared with the command.
    commands: Option<Rc<CmdList>>,
    /// The argument's text, format-expanded when asked; empty for a block.
    command: CString,
    /// Where the commands are parsed from; `input.file` points into `file`.
    input: cmd_parse_input,
    file: Option<CString>,
}

impl Drop for args_command_state {
    fn drop(&mut self) {
        if !self
            .input
            .c
            .is_null()
        {
            // SAFETY: the reference was taken on this client when the state
            // was prepared.
            unsafe {
                server_client_unref(
                    self.input
                        .c,
                )
            };
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct args_parse_type(pub u32);
impl args_parse_type {
    pub const ARGS_PARSE_INVALID: Self = Self(0);
    pub const ARGS_PARSE_STRING: Self = Self(1);
    pub const ARGS_PARSE_COMMANDS_OR_STRING: Self = Self(2);
    pub const ARGS_PARSE_COMMANDS: Self = Self(3);
}
pub type args_parse_cb = Option<unsafe fn(*mut Args, u32, *mut *mut ::core::ffi::c_char) -> args_parse_type>;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct args_parse {
    pub template: &'static CStr,
    pub lower: i32,
    pub upper: i32,
    pub cb: args_parse_cb,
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
fn looks_like_flag(word: &CStr) -> bool {
    let bytes = word.to_bytes();
    bytes.first() == Some(&b'-')
        && bytes
            .get(1)
            .is_some_and(|&next| next == b'-' || next.is_ascii_alphabetic())
}

/// Takes the value of `flag`: the rest of its word, else the next word.
///
/// An optional value is left out when no word follows or the next word looks
/// like a flag; the flag is then recorded without a value.
fn args_parse_flag_argument(
    values: &[ArgValue],
    args: &mut Args,
    i: &mut usize,
    rest: &CStr,
    flag: u8,
    optional_argument: bool,
) -> Result<(), ArgsError> {
    let value = if !rest.is_empty() {
        ArgValue::from(rest)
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
                args.set(flag, None, true);
                return Ok(());
            }
            Some(_) => return Err(flag_error(b"", flag, b" argument must be a string")),
        }
    };
    crate::log_debug!(
        "args_parse_flag_argument: -{} = {}",
        LogBytes(&[flag]),
        LogBytes(
            value
                .as_text()
                .to_bytes()
        )
    );
    args.set(flag, Some(value), false);
    Ok(())
}

/// Reads the flag group in word `*i`, if it is one, and moves `*i` past it
/// and past any value it took.
fn args_parse_flags(
    parse: &args_parse,
    values: &[ArgValue],
    args: &mut Args,
    i: &mut usize,
) -> Result<FlagWord, ArgsError> {
    let ArgValue::String(word) = &values[*i] else {
        return Ok(FlagWord::End);
    };
    crate::log_debug!("args_parse_flags: next {}", LogBytes(word.to_bytes()));
    let bytes = word.to_bytes();
    if bytes.first() != Some(&b'-') || bytes.len() == 1 {
        return Ok(FlagWord::End);
    }
    *i += 1;
    if bytes == b"--" {
        return Ok(FlagWord::End);
    }

    let template = parse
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
        let rest = &word.as_c_str()[position + 1..];
        args_parse_flag_argument(values, args, i, rest, flag, optional_argument)?;
        return Ok(FlagWord::Parsed);
    }
    Ok(FlagWord::Parsed)
}

/// The kind the command's callback accepts at positional `index`; a refusal
/// carries the reason the callback gave, if any.
unsafe fn args_parse_callback_type(
    parse: &args_parse,
    args: &mut Args,
    index: u32,
) -> Result<args_parse_type, ArgsError> {
    let Some(callback) = parse.cb else {
        return Ok(args_parse_type::ARGS_PARSE_STRING);
    };
    let mut cause: *mut ::core::ffi::c_char = ptr::null_mut();
    let r#type = callback(args, index, &raw mut cause);
    if r#type != args_parse_type::ARGS_PARSE_INVALID {
        return Ok(r#type);
    }
    if cause.is_null() {
        return Err(ArgsError::Usage);
    }
    // The callback's reason comes from the C allocator.
    let reason = CStr::from_ptr(cause)
        .to_bytes()
        .to_vec();
    free(cause.cast());
    Err(ArgsError::Cause(reason))
}

/// Parses `values` (the command name first) against the command's spec.
pub unsafe fn args_parse(parse: &args_parse, values: &[ArgValue]) -> Result<Box<Args>, ArgsError> {
    let mut args = Box::<Args>::default();
    if values.is_empty() {
        return Ok(args);
    }

    // Step 1: flag groups, from the word after the command name up to the
    // first word that is not one.
    let mut i = 1;
    while i < values.len() {
        match args_parse_flags(parse, values, &mut args, &mut i)? {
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
        crate::log_debug!(
            "args_parse: {} = {} (type {})",
            index,
            LogBytes(
                value
                    .as_text()
                    .to_bytes()
            ),
            value.kind_name()
        );
        let position = args
            .values
            .len() as u32;
        let r#type = args_parse_callback_type(parse, &mut args, position)?;
        // Errors number arguments from 1.
        let number = args
            .values
            .len()
            + 1;
        let accepted = match r#type {
            args_parse_type::ARGS_PARSE_INVALID => crate::fatalx!("unexpected argument type"),
            args_parse_type::ARGS_PARSE_STRING => {
                if !matches!(value, ArgValue::String(_)) {
                    let reason = format!("argument {number} must be \"string\"");
                    return Err(ArgsError::Cause(reason.into_bytes()));
                }
                value.clone()
            }
            args_parse_type::ARGS_PARSE_COMMANDS_OR_STRING => value.clone(),
            args_parse_type::ARGS_PARSE_COMMANDS => {
                if !matches!(value, ArgValue::Commands { .. }) {
                    let reason = format!("argument {number} must be {{ commands }}");
                    return Err(ArgsError::Cause(reason.into_bytes()));
                }
                value.clone()
            }
            _ => ArgValue::None,
        };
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
fn args_copy_value_with_template(value: &ArgValue, words: &[&CStr]) -> ArgValue {
    match value {
        ArgValue::None => ArgValue::None,
        ArgValue::String(string) => {
            let mut expanded = string
                .to_bytes()
                .to_vec();
            for (index, word) in (1..).zip(words) {
                expanded = template_replace(&expanded, word.to_bytes(), index);
            }
            ArgValue::String(CString::new(expanded).expect("template pieces hold no NUL"))
        }
        ArgValue::Commands {
            list,
            ..
        } => ArgValue::from(Rc::new(list.copy_with_template(words))),
    }
}

impl Args {
    /// A copy with `%1`, `%2`… in every value replaced by `words`.
    ///
    /// The copy is rebuilt one occurrence at a time, so an optional-value
    /// mark is not carried over and a flag with values counts only those
    /// values.
    pub(crate) fn copy_with_template(&self, words: &[&CStr]) -> Args {
        cmd_log_argv(words, c"args_copy");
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
                    let value = args_copy_value_with_template(value, words);
                    copy.set(flag, Some(value), false);
                }
            }
        }
        copy.values = self
            .values
            .iter()
            .map(|value| args_copy_value_with_template(value, words))
            .collect();
        copy
    }
}

/// The positional values as a new C argv in `*argc`/`*argv` (a command block
/// printed back); the caller frees it with `cmd_free_argv`.
pub unsafe fn args_to_vector(args: *mut Args, argc: *mut i32, argv: *mut *mut *mut ::core::ffi::c_char) {
    *argc = 0;
    *argv = ptr::null_mut();
    for value in &(*args).values {
        if !matches!(value, ArgValue::None) {
            cmd_append_argv(
                argc,
                argv,
                value
                    .as_text()
                    .as_ptr(),
            );
        }
    }
}
/// Parser input for an argv, every word a string value.
pub unsafe fn args_from_vector(argc: i32, argv: *mut *mut ::core::ffi::c_char) -> Vec<ArgValue> {
    argv_words(argc, argv)
        .into_iter()
        .map(ArgValue::from)
        .collect()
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

/// Appends one argument value: a nested command list in braces, or an escaped
/// word.
fn args_print_value(out: &mut ByteWriter, value: &ArgValue) {
    // C separated before it looked at the type, so a value with nothing to
    // print still spaces the next one away.
    if !out.is_c_string_empty() {
        out.bytes(b" ");
    }

    match value {
        ArgValue::Commands {
            list,
            ..
        } => {
            out.bytes(b"{ ");
            out.bytes(&list.print(0));
            out.bytes(b" }");
        }
        ArgValue::String(string) => out.bytes(&args_escape_bytes(string.to_bytes())),
        ArgValue::None => {}
    }
}

/// Appends the flags that carry no value at all, as one `-abc` group.
///
/// The leading `-` is written by whichever flag comes first. A flag repeated
/// `count` times is printed that many times, which is how `-vvv` survives a
/// round trip.
fn args_print_bare_flags(args: &Args, out: &mut ByteWriter) {
    for (&flag, entry) in &args.flags {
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
fn args_print_valued_flags<'a>(args: &'a Args, out: &mut ByteWriter) -> Option<&'a ArgEntry> {
    let mut last = None;
    for (&flag, entry) in &args.flags {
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
                args_print_value(out, value);
            }
            last = Some(entry);
        }
    }
    last
}

impl Args {
    /// The arguments the way the parser would accept them back.
    ///
    /// A refused allocation is fatal, as it was when this grew the string
    /// through `xrealloc`/`xvasprintf`: there is no half-printed argument list
    /// worth returning. The failure is reported under the same name so the
    /// line stays comparable with the fixed C tmux.
    pub(crate) fn print(&self) -> Vec<u8> {
        let printed = try_build_bytes(|out| {
            // Step 1: the valueless flags, then the ones that take a value.
            args_print_bare_flags(self, out);
            let last = args_print_valued_flags(self, out);

            // Step 2: an optional value left open at the end would swallow
            // the first argument, so `--` closes it.
            if last.is_some_and(|entry| entry.optional_value) {
                out.bytes(b" --");
            }

            // Step 3: the argument vector.
            for value in &self.values {
                args_print_value(out, value);
            }
        });
        let mut printed = printed.unwrap_or_else(|_| crate::fatal!(Errno::ENOMEM, "xvasprintf"));
        // Callers read the result as a C string, as `strlcat` made it.
        printed.truncate(c_string_bytes(&printed).len());
        printed
    }
}

/// [`Args::print`] as a C-heap string the caller frees.
pub unsafe fn args_print(args: *mut Args) -> *mut ::core::ffi::c_char {
    let printed = (*args).print();
    xmemdup(
        printed
            .as_ptr()
            .cast(),
        printed.len(),
    )
}

/// Bytes that make a word double-quoted when it is printed back.
const DOUBLE_QUOTED_BYTES: &[u8] = b" #';${}%";
/// Bytes that make a word single-quoted when none of the double-quoted ones
/// is present.
const SINGLE_QUOTED_BYTES: &[u8] = b" \"";

/// `word` quoted and escaped so the command parser reads it back unchanged.
pub(crate) fn args_escape_bytes(word: &[u8]) -> Vec<u8> {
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

/// [`args_escape_bytes`] for a C string, as a C-heap string the caller frees.
pub unsafe fn args_escape(word: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char {
    let escaped = args_escape_bytes(CStr::from_ptr(word).to_bytes());
    xmemdup(
        escaped
            .as_ptr()
            .cast(),
        escaped.len(),
    )
}
pub unsafe fn args_has(args: *mut Args, flag: u8) -> i32 {
    (*args).flag_count(flag) as i32
}
/// The last value of `flag`, or null when it has none.
pub unsafe fn args_get(args: *mut Args, flag: u8) -> *const ::core::ffi::c_char {
    (*args)
        .last_value(flag)
        .map_or(ptr::null(), ArgValue::string_ptr)
}
/// The flags that were given, in byte order.
pub unsafe fn args_flags<'a>(args: *mut Args) -> impl Iterator<Item = u8> + 'a {
    let args: &'a Args = &*args;
    args.flags()
}
/// The values given for `flag`, in order; empty when it has none.
pub unsafe fn args_flag_values<'a>(args: *mut Args, flag: u8) -> &'a [ArgValue] {
    let args: &'a Args = &*args;
    args.flag_values(flag)
}
pub unsafe fn args_count(args: *mut Args) -> u32 {
    (*args).count() as u32
}
/// The positional values, in order.
pub unsafe fn args_values<'a>(args: *mut Args) -> &'a [ArgValue] {
    (*args).values()
}
/// Positional value `idx`, if there are that many.
pub unsafe fn args_value<'a>(args: *mut Args, idx: u32) -> Option<&'a ArgValue> {
    let args: &'a Args = &*args;
    args.value(idx as usize)
}
/// Positional value `idx` as text (a command block printed back), or null
/// when there are not that many.
pub unsafe fn args_string(args: *mut Args, idx: u32) -> *const ::core::ffi::c_char {
    (*args)
        .value(idx as usize)
        .map_or(ptr::null(), |value| {
            value
                .as_text()
                .as_ptr()
        })
}
impl args_command_state {
    /// Reads positional argument `index` of `command`, or `default_command`
    /// when there are not that many, for turning into commands later.
    ///
    /// Text is format-expanded now when `expand` is set. With `wait`, the
    /// parsed commands run as part of `item`; the target client is held
    /// until the state is dropped.
    unsafe fn prepare(
        core: CoreHandle,
        command: *mut cmd,
        item: *mut cmdq_item,
        index: u32,
        default_command: *const ::core::ffi::c_char,
        wait: bool,
        expand: bool,
    ) -> Box<Self> {
        let mut state = Box::new(args_command_state {
            commands: None,
            command: CString::default(),
            input: cmd_parse_input::default(),
            file: None,
        });
        let arguments = &*cmd_get_args(command);
        let text = match arguments.value(index as usize) {
            Some(ArgValue::Commands {
                list,
                ..
            }) => {
                state.commands = Some(Rc::clone(list));
                return state;
            }
            Some(value) => value.text(),
            None if default_command.is_null() => crate::fatalx!("argument out of range"),
            None => BStr::new(CStr::from_ptr(default_command).to_bytes()),
        };
        state.command = if expand {
            let expanded = format_single_from_target_bytes(core, item, text);
            build_c_string_or_fatal(|output| output.bytes(&expanded))
        } else {
            build_c_string_or_fatal(|output| output.bytes(text))
        };
        crate::log_debug!(
            "args_make_commands_prepare: {}",
            LogBytes(
                state
                    .command
                    .to_bytes()
            )
        );

        if wait {
            state
                .input
                .item = item;
        }
        let command = &*command;
        state.file = command
            .file()
            .map(|file| build_c_string_or_fatal(|output| output.bytes(file)));
        state
            .input
            .file = state
            .file
            .as_ref()
            .map_or(ptr::null(), |file| file.as_ptr());
        state
            .input
            .line = command.line();
        state
            .input
            .c = cmdq_get_target_client(item);
        if !state
            .input
            .c
            .is_null()
        {
            (*state
                .input
                .c)
                .references += 1;
        }
        cmd_find_copy_state(
            &mut state
                .input
                .fs,
            cmdq_get_target(item),
        );
        state
    }

    /// The commands, with `%1`, `%2`… replaced by `words`: a copy of the
    /// block, or the text parsed after replacement.
    unsafe fn commands(&mut self, words: &[&CStr]) -> Result<Rc<CmdList>, ParseError> {
        if let Some(list) = &self.commands {
            if words.is_empty() {
                return Ok(Rc::clone(list));
            }
            return Ok(Rc::new(list.copy_with_template(words)));
        }

        crate::log_debug!(
            "args_make_commands: {}",
            LogBytes(
                self.command
                    .to_bytes()
            )
        );
        cmd_log_argv(words, c"args_make_commands");
        let mut text = self
            .command
            .to_bytes()
            .to_vec();
        for (index, word) in (1..).zip(words) {
            text = template_replace(&text, word.to_bytes(), index);
            crate::log_debug!(
                "args_make_commands: %{} {}: {}",
                index,
                LogBytes(word.to_bytes()),
                LogBytes(&text)
            );
        }
        crate::log_debug!("args_make_commands: {}", LogBytes(&text));
        let text = CString::new(text).expect("template pieces hold no NUL");
        cmd_parse_from_string(text.as_ptr(), &raw mut self.input)
    }
}

/// The commands argument `index` of `command` makes, parsed at once; a
/// parse error is reported on `item` and gives null.
pub(crate) unsafe fn args_make_commands_now(
    core: CoreHandle,
    command: *mut cmd,
    item: *mut cmdq_item,
    index: u32,
    expand: i32,
) -> *mut cmd_list {
    let mut state = args_command_state::prepare(core, command, item, index, ptr::null(), false, expand != 0);
    match state.commands(&[]) {
        Ok(list) => Rc::into_raw(list).cast_mut(),
        Err(error) => {
            cmdq_error_fmt(item, |message| {
                message.bytes(
                    error
                        .message()
                        .to_bytes(),
                )
            });
            ptr::null_mut()
        }
    }
}
/// [`args_command_state::prepare`] as the raw handle callers keep; released
/// with [`args_make_commands_free`].
pub(crate) unsafe fn args_make_commands_prepare(
    core: CoreHandle,
    command: *mut cmd,
    item: *mut cmdq_item,
    index: u32,
    default_command: *const ::core::ffi::c_char,
    wait: i32,
    expand: i32,
) -> *mut args_command_state {
    Box::into_raw(args_command_state::prepare(
        core,
        command,
        item,
        index,
        default_command,
        wait != 0,
        expand != 0,
    ))
}
/// The commands of a prepared argument with `%1`… replaced by `argv`, as an
/// owning list handle; null with a C-heap message in `*error` when the text
/// does not parse.
pub unsafe fn args_make_commands(
    state: *mut args_command_state,
    argc: i32,
    argv: *mut *mut ::core::ffi::c_char,
    error: *mut *mut ::core::ffi::c_char,
) -> *mut cmd_list {
    match (*state).commands(&argv_words(argc, argv)) {
        Ok(list) => Rc::into_raw(list).cast_mut(),
        Err(parse_error) => {
            *error = xstrdup(
                parse_error
                    .message()
                    .as_ptr(),
            );
            ptr::null_mut()
        }
    }
}
pub unsafe fn args_make_commands_free(state: *mut args_command_state) {
    drop(Box::from_raw(state));
}
/// The name of the prepared command, for the prompt: the first command of a
/// block, else the text up to the first space or comma. A C-heap string the
/// caller frees.
pub unsafe fn args_make_commands_get_command(state: *mut args_command_state) -> *mut ::core::ffi::c_char {
    let state = &*state;
    let name = match &state.commands {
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
            let text = state
                .command
                .to_bytes();
            let end = text
                .iter()
                .position(|byte| b" ,".contains(byte))
                .unwrap_or(text.len());
            &text[..end]
        }
    };
    xmemdup(
        name.as_ptr()
            .cast(),
        name.len(),
    )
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
}

/// Parses raw bytes as a number in `min_value..=max_value`.
pub(crate) fn parse_number(value: &[u8], min_value: i64, max_value: i64) -> Result<i64, &'static BStr> {
    strtonum_bytes(value, min_value, max_value).map_err(strtonum_error)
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
unsafe fn expand_for_target(core: CoreHandle, item: *mut cmdq_item, text: &[u8]) -> Vec<u8> {
    format_single_from_target_bytes(core, item, text).into()
}

/// A number parser's result in the C shape: the number, or 0 with the reason
/// as a C-heap string in `*cause` (null on success).
unsafe fn number_with_cause(parsed: Result<i64, NumberError>, cause: *mut *mut ::core::ffi::c_char) -> i64 {
    match parsed {
        Ok(number) => {
            *cause = ptr::null_mut();
            number
        }
        Err(reason) => {
            *cause = xmemdup(
                reason
                    .as_ptr()
                    .cast(),
                reason.len(),
            );
            0
        }
    }
}

pub unsafe fn args_strtonum(
    args: *mut Args,
    flag: u8,
    minval: i64,
    maxval: i64,
    cause: *mut *mut ::core::ffi::c_char,
) -> i64 {
    number_with_cause((*args).number(flag, minval, maxval), cause)
}
pub(crate) unsafe fn args_strtonum_and_expand(
    core: CoreHandle,
    args: *mut Args,
    flag: u8,
    minval: i64,
    maxval: i64,
    item: *mut cmdq_item,
    cause: *mut *mut ::core::ffi::c_char,
) -> i64 {
    let parsed = (*args)
        .number_text(flag, BStr::new(b"missing"))
        .and_then(|value| {
            let expanded = expand_for_target(core, item, value);
            parse_number(&expanded, minval, maxval)
        });
    number_with_cause(parsed, cause)
}
pub unsafe fn args_percentage(
    args: *mut Args,
    flag: u8,
    minval: i64,
    maxval: i64,
    curval: i64,
    cause: *mut *mut ::core::ffi::c_char,
) -> i64 {
    number_with_cause((*args).percentage(flag, minval, maxval, curval), cause)
}
pub unsafe fn args_string_percentage(
    value: *const ::core::ffi::c_char,
    minval: i64,
    maxval: i64,
    curval: i64,
    cause: *mut *mut ::core::ffi::c_char,
) -> i64 {
    let parsed = parse_percentage(CStr::from_ptr(value).to_bytes(), minval, maxval, curval);
    number_with_cause(parsed, cause)
}
/// [`args_percentage`] with the value format-expanded against `item`'s
/// target first (after the `%` is taken off).
///
/// C had no empty check here and read the byte before an empty value; that
/// byte is not `%`, so an empty value parses as a plain number ("invalid").
pub(crate) unsafe fn args_percentage_and_expand(
    core: CoreHandle,
    args: *mut Args,
    flag: u8,
    minval: i64,
    maxval: i64,
    curval: i64,
    item: *mut cmdq_item,
    cause: *mut *mut ::core::ffi::c_char,
) -> i64 {
    let parsed = (*args)
        .number_text(flag, BStr::new(b"empty"))
        .and_then(|value| {
            parse_number_or_percentage(value, minval, maxval, curval, |text| expand_for_target(core, item, text))
        });
    number_with_cause(parsed, cause)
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
    use crate::command::cmd::cmd_list_print;
    use crate::platform::alloc_failure_harness::{
        arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root, run_child,
    };

    use super::*;

    /// The printed arguments, as the bytes a caller reads through the returned C
    /// string. The result is released here, on the caller's side of the contract.
    fn printed(args: &mut Args) -> Vec<u8> {
        unsafe {
            let result = args_print(args);
            let bytes = CStr::from_ptr(result)
                .to_bytes()
                .to_vec();
            free(result as *mut ::core::ffi::c_void);
            bytes
        }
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

    /// A nested command list prints as the braced form the parser accepts, around
    /// exactly the bytes `cmd_list_print` produced for it.
    #[test]
    fn a_command_list_value_prints_inside_braces() {
        unsafe {
            // An empty list is the one whose inner text needs no parser to produce,
            // which leaves the braces and their separators as the whole message.
            let cmdlist = Rc::new(CmdList::new());
            let mut args = Args::default();
            args.values
                .push(ArgValue::from(Rc::clone(&cmdlist)));

            let inner = cmd_list_print(Rc::as_ptr(&cmdlist), 0);
            let mut expected = b"{ ".to_vec();
            expected.extend_from_slice(CStr::from_ptr(inner).to_bytes());
            expected.extend_from_slice(b" }");
            free(inner as *mut ::core::ffi::c_void);

            assert_eq!(expected, b"{  }");
            assert_eq!(printed(&mut args), expected);
        }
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

        let escaped = unsafe {
            let escaped = args_escape(raw.as_ptr());
            let bytes = CStr::from_ptr(escaped)
                .to_bytes()
                .to_vec();
            free(escaped as *mut ::core::ffi::c_void);
            bytes
        };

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
        unsafe {
            log_add_level();
            log_open(c"args-print-allocation".as_ptr());
        }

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
        assert!(looks_like_flag(c"-a"));
        assert!(looks_like_flag(c"--"));
        assert!(!looks_like_flag(c"-1"));
        assert!(!looks_like_flag(c"-\xe9"));
        assert!(!looks_like_flag(c"-\xc3\xa9"));

        let spec = args_parse {
            template: c"ab:",
            lower: 0,
            upper: -1,
            cb: None,
        };
        let parse = |words: &[&CStr]| unsafe {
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
            assert_eq!(args_escape_bytes(word), escaped, "{}", word.escape_ascii());
        }
    }

    /// Percentage forms kept from the differential run against the C-shaped
    /// `args_string_percentage`.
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
        use std::ffi::{CStr, CString};
        use std::fmt::Write as _;

        use super::super::*;
        use crate::command::cmd::{cmd_free_argv, cmd_list_print};
        use crate::command::cmd_parse::{CMD_PARSE_NOALIAS, cmd_parse_from_string, cmd_parse_input};

        /// Recorded from the C-shaped `args`/`args_value` implementation.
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
            _args: *mut Args,
            idx: u32,
            _cause: *mut *mut ::core::ffi::c_char,
        ) -> args_parse_type {
            if idx == 0 {
                return args_parse_type::ARGS_PARSE_COMMANDS;
            }
            args_parse_type::ARGS_PARSE_STRING
        }

        fn commands_or_string(
            _args: *mut Args,
            _idx: u32,
            _cause: *mut *mut ::core::ffi::c_char,
        ) -> args_parse_type {
            args_parse_type::ARGS_PARSE_COMMANDS_OR_STRING
        }

        unsafe fn refuse_second(
            _args: *mut Args,
            idx: u32,
            cause: *mut *mut ::core::ffi::c_char,
        ) -> args_parse_type {
            if idx == 1 {
                *cause = xstrdup(c"second refused".as_ptr());
                return args_parse_type::ARGS_PARSE_INVALID;
            }
            args_parse_type::ARGS_PARSE_STRING
        }

        unsafe fn depends_on_flag(
            args: *mut Args,
            _idx: u32,
            _cause: *mut *mut ::core::ffi::c_char,
        ) -> args_parse_type {
            if (&*args).flag_count(b'C') != 0 {
                return args_parse_type::ARGS_PARSE_COMMANDS_OR_STRING;
            }
            args_parse_type::ARGS_PARSE_STRING
        }

        fn specs() -> Vec<args_parse> {
            let spec = |template: &'static CStr, lower, upper, cb: args_parse_cb| args_parse {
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

        /// A C-heap string handed over by the code under test, released here.
        unsafe fn take(text: *mut ::core::ffi::c_char) -> String {
            if text.is_null() {
                return "(null)".to_owned();
            }
            let shown = CStr::from_ptr(text)
                .to_bytes()
                .escape_ascii()
                .to_string();
            free(text as *mut ::core::ffi::c_void);
            shown
        }

        unsafe fn borrowed(text: *const ::core::ffi::c_char) -> String {
            if text.is_null() {
                return "(null)".to_owned();
            }
            CStr::from_ptr(text)
                .to_bytes()
                .escape_ascii()
                .to_string()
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

        unsafe fn parsed_list(source: &CStr) -> Rc<CmdList> {
            let mut input: cmd_parse_input = std::mem::zeroed();
            input.flags = CMD_PARSE_NOALIAS;
            let Ok(list) = cmd_parse_from_string(source.as_ptr(), &raw mut input) else {
                panic!("the test source parses");
            };
            list
        }

        // --- the representation-specific half of the harness ---

        unsafe fn input_values(inputs: &[Input]) -> Vec<ArgValue> {
            inputs
                .iter()
                .map(|input| match input {
                    Word(bytes) => ArgValue::String(CString::new(*bytes).expect("no NUL in a word")),
                    Commands(source) => ArgValue::from(parsed_list(source)),
                })
                .collect()
        }

        /// The parsed arguments, or the refusal as the transcript shows it: the
        /// reason, or "(null)" for a usage error.
        unsafe fn parse(spec: &args_parse, inputs: &[Input]) -> Result<Box<Args>, String> {
            args_parse(spec, &input_values(inputs)).map_err(|error| match error {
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

        unsafe fn describe(out: &mut String, args: *mut Args) {
            let arguments = &*args;
            writeln!(out, "  print: {}", take(args_print(args))).unwrap();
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

            let mut argc = 0;
            let mut argv = ptr::null_mut();
            args_to_vector(args, &raw mut argc, &raw mut argv);
            let words: Vec<String> = (0..argc as usize)
                .map(|i| borrowed(*argv.add(i)))
                .collect();
            writeln!(out, "  vector: {words:?}").unwrap();
            cmd_free_argv(argc, argv);

            let mut copy = (*args).copy_with_template(&[c"X", c"Y"]);
            let copy = &raw mut copy;
            let copied_flags: Vec<String> = (*copy)
                .flags()
                .map(|flag| format!("{}x{}", flag.escape_ascii(), (*copy).flag_count(flag)))
                .collect();
            writeln!(out, "  copy: {} {copied_flags:?}", take(args_print(copy))).unwrap();
        }

        fn transcript() -> String {
            let mut out = String::new();
            unsafe {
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
                        match parse(spec, inputs) {
                            Ok(mut args) => describe(&mut out, &raw mut *args),
                            Err(cause) => writeln!(out, "  error: {cause}").unwrap(),
                        }
                    }
                }

                for source in SOURCES {
                    let mut input: cmd_parse_input = std::mem::zeroed();
                    input.flags = CMD_PARSE_NOALIAS;
                    let shown = match cmd_parse_from_string(source.as_ptr(), &raw mut input) {
                        Ok(list) => format!("ok {}", take(cmd_list_print(Rc::as_ptr(&list), 0))),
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
