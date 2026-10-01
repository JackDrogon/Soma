use crate::app::core::CoreState;
use crate::app::log::LogBytes;
use crate::command::arguments::ArgValue;
use crate::command::cmd::{CmdList, Command, cmd_get_alias};
use crate::command::cmd_find::FindFlags;
pub use crate::command::cmd_find::FindState;
use crate::command::cmd_queue::{QueueItemId, QueueState, cmdq_get_command};
use crate::command::command_queues::CommandQueues;
use crate::format::{FormatTree, format_true};
use crate::platform::account;
use crate::platform::bytes::{ByteWriter, build_c_string_or_fatal, c_string_bytes};
use crate::platform::ctype;
pub use crate::platform::libc_bindings::EOF;
use std::collections::VecDeque;
use std::ffi::{CStr, CString};
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::mem;
use std::rc::Rc;

use crate::mux::model::ClientKey;
use bstr::BString;
use smallvec::SmallVec;

/// Why a parse failed: its first diagnostic, `file:line: message` when the
/// input names a file. The text ends at its first NUL, as the C string the
/// fixed tmux produced did.
pub struct ParseError(CString);

impl ParseError {
    #[inline]
    #[must_use]
    pub fn message(&self) -> &CStr {
        &self.0
    }

    /// Status-line diagnostics capitalize only the first ASCII byte, as tmux did.
    pub(crate) fn capitalized_message(&self) -> Vec<u8> {
        let mut message = self
            .0
            .as_bytes()
            .to_vec();
        if let Some(first) = message.first_mut() {
            *first = first.to_ascii_uppercase();
        }
        message
    }
}

impl From<ParseError> for CString {
    #[inline]
    fn from(error: ParseError) -> Self {
        error.0
    }
}

#[derive(Clone, Default)]
pub struct CommandParseInput {
    pub flags: i32,
    pub file: Option<BString>,
    pub line: u32,
    pub queue_item: Option<(crate::app::core::CoreHandle, QueueItemId)>,
    pub client: Option<ClientKey>,
    pub core: Option<crate::app::core::CoreHandle>,
    pub fs: FindState,
}

/// Borrowed parser context over owned source bytes and registry keys.
/// Only flags and the source line are written back to that public input.
struct ParserInput<'a> {
    flags: i32,
    file: Option<&'a [u8]>,
    line: u32,
    queue_item: Option<QueueItemId>,
    client: Option<ClientKey>,
    target: FindState,
    core: &'a CoreState,
}

impl<'a> ParserInput<'a> {
    fn new(core: &'a CoreState, input: &'a CommandParseInput) -> Self {
        let file = input
            .file
            .as_ref()
            .map(|file| c_string_bytes(file));
        Self {
            flags: input.flags,
            file,
            line: input.line,
            queue_item: input
                .queue_item
                .map(|(_, item)| item),
            client: input.client,
            target: input.fs,
            core,
        }
    }

    fn core(&self) -> &'a CoreState {
        self.core
    }
}
/// One command as the grammar read it, before its name is looked up: the
/// line it was read on and its words.
struct ParseCommand {
    line: u32,
    arguments: Vec<ParseArgument>,
}

impl ParseCommand {
    #[inline]
    fn new(line: u32, arguments: Vec<ParseArgument>) -> Self {
        ParseCommand {
            line,
            arguments,
        }
    }
}

/// One word of a [`ParseCommand`].
enum ParseArgument {
    String(BString),
    /// A `{ }` block, built into a command list along with its command.
    Commands(Vec<ParseCommand>),
    /// A command list an argv already held (`cmd_parse_from_arguments`).
    ParsedCommands(Rc<CmdList>),
}
/// A config file read the way the lexer read a `FILE` with `getc`/`ungetc`.
///
/// Bytes come out as unsigned values, unlike a buffer's signed `char`s, so a
/// 0xff byte in a file is data rather than `EOF`. End of file sticks until a
/// character is pushed back; a read error is reported as `EOF` but not kept,
/// so the next read tries again. Pushed-back characters come out first, last
/// in first out, whatever the file held at that position.
pub struct FileInput {
    reader: BufReader<File>,
    pushed_back: Vec<u8>,
    at_end: bool,
}

impl FileInput {
    fn new(file: File) -> Self {
        FileInput {
            reader: BufReader::new(file),
            pushed_back: Vec::new(),
            at_end: false,
        }
    }

    /// The next character, or `EOF`: `getc`.
    fn next_character(&mut self) -> i32 {
        if let Some(byte) = self
            .pushed_back
            .pop()
        {
            return i32::from(byte);
        }
        if self.at_end {
            return EOF;
        }
        match self
            .reader
            .fill_buf()
        {
            Ok([]) => {
                self.at_end = true;
                EOF
            }
            Ok([byte, ..]) => {
                let byte = *byte;
                self.reader
                    .consume(1);
                i32::from(byte)
            }
            Err(_) => EOF,
        }
    }

    /// Returns `character` to the input: `ungetc`, which ignores `EOF` and
    /// keeps only the low byte of anything else.
    fn push_back(&mut self, character: i32) {
        if character == EOF {
            return;
        }
        self.pushed_back
            .push(character as u8);
        self.at_end = false;
    }
}

/// Where the lexer reads from.
enum ParseSource<'a> {
    File(&'a mut FileInput),
    /// Bytes read as C's signed `char`, so 0xff reads as `EOF`.
    Buffer {
        bytes: &'a [u8],
        offset: usize,
    },
}

/// The state of one parse, owned by the call that runs it.
struct ParseContext<'a, 'input> {
    source: ParseSource<'a>,
    file: Option<&'input [u8]>,
    /// The caller's input: the lexer advances its line, the actions read the
    /// flags, client, item and target.
    input: &'a mut ParserInput<'input>,
    /// The last token was a `%` keyword, so `#{` starts a format.
    condition: bool,
    /// The last token ended a line; the line count moves on at the next.
    end_of_line: bool,
    /// The end of input has been reported once as a final newline.
    end_of_file: bool,
    /// Backslashes read ahead and not yet handed out.
    escapes: u32,
    /// The first diagnostic, once one is recorded.
    error: Option<ParseError>,
    /// The commands of `lines: statements`; `None` for empty input.
    commands: Option<Vec<ParseCommand>>,
    /// Whether each open `%if` scope is taken, innermost last.
    scopes: Vec<bool>,
}

/// Semantic value of a grammar symbol (the grammar's `%union`).
#[derive(Default)]
enum ParseValue {
    /// A symbol that carries no value.
    #[default]
    None,
    Token(BString),
    /// Built right to left: the grammar's `arguments` rule is right-recursive.
    Arguments(VecDeque<ParseArgument>),
    Argument(ParseArgument),
    /// Whether an `%if` or `%elif` condition held.
    Flag(bool),
    Elif(ElifBranch),
    Commands(Vec<ParseCommand>),
    Command(ParseCommand),
}

/// The branch an `%elif` chain chose: `taken` if any condition held.
struct ElifBranch {
    taken: bool,
    commands: Vec<ParseCommand>,
}

/// `YYABORT` from a semantic action; the diagnostic is already recorded.
struct GrammarAbort;

/// A token the lexer could not read. Any diagnostic is already recorded; the
/// parser sees an `ERROR` token.
struct RejectedToken;

/// Quoting state of the word the lexer is reading.
#[derive(Clone, Copy, PartialEq, Eq)]
enum QuoteState {
    Start,
    None,
    DoubleQuotes,
    SingleQuotes,
}

#[allow(non_camel_case_types)]
pub type yy_state_t = yytype_int8;
#[allow(non_camel_case_types)]
pub type yytype_int8 = i8;
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
#[allow(non_camel_case_types)]
pub struct yysymbol_kind_t(pub i32);
impl yysymbol_kind_t {
    pub const YYSYMBOL_YYEOF: Self = Self(0);
    pub const YYSYMBOL_YYerror: Self = Self(1);
    pub const YYSYMBOL_YYUNDEF: Self = Self(2);
}
#[allow(non_camel_case_types)]
pub type yy_state_fast_t = i32;
pub const CMD_PARSE_PARSEONLY: i32 = 0x2;
pub const CMD_PARSE_NOALIAS: i32 = 0x4;
pub const CMD_PARSE_VERBOSE: i32 = 0x8;
pub const CMD_PARSE_ONEGROUP: i32 = 0x10;
pub const FORMAT_NONE: i32 = 0;
pub const FORMAT_NOJOBS: i32 = 0x4;
pub const CMD_PARSE_MAX_ENVIRON_LEN: i32 = 16384;
pub const YYEMPTY: i32 = -2;
pub const YYEOF: i32 = 0;
pub const YYerror: i32 = 256;
pub const YYUNDEF: i32 = 257;
pub const ERROR: i32 = 258;
pub const HIDDEN: i32 = 259;
pub const IF: i32 = 260;
pub const ELSE: i32 = 261;
pub const ELIF: i32 = 262;
pub const ENDIF: i32 = 263;
pub const FORMAT: i32 = 264;
pub const TOKEN: i32 = 265;
pub const EQUALS: i32 = 266;
/// Builds one parser diagnostic: `file:line: message` with a file, otherwise
/// just `message`, the bytes the C `xasprintf` path produced (see
/// [`build_c_string_or_fatal`] for the NUL cut and the fatal allocation).
fn cmd_parse_get_error(file: Option<&[u8]>, line: u32, build: impl FnOnce(&mut ByteWriter)) -> ParseError {
    ParseError(build_c_string_or_fatal(|writer| {
        if let Some(file) = file {
            writer.bytes(c_string_bytes(file));
            write!(writer, ":{line}: ");
        }
        build(writer);
    }))
}

/// Under `CMD_PARSE_VERBOSE`, prints one line's commands to the item that
/// asked for the parse.
impl ParserInput<'_> {
    fn print_commands(&self, list: &CmdList) {
        let Some(item) = self.queue_item else {
            return;
        };
        if self.flags & CMD_PARSE_VERBOSE == 0 {
            return;
        }
        let printed = list.print(0);
        CommandQueues::new(self.core())
            .item(item)
            .print_fmt(|message| {
                if let Some(file) = self.file {
                    message.bytes(file);
                    message.bytes(b":");
                }
                write!(message, "{}: ", self.line);
                message.bytes(c_string_bytes(&printed));
            });
    }
}
pub const YYFINAL: i32 = 20;
pub const YYLAST: i32 = 104;
pub const YYNTOKENS: i32 = 16;
pub const YYMAXUTOK: i32 = 266;
static yytranslate: [yytype_int8; 267] = [
    0 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    12 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    13 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    14 as yytype_int8,
    2 as yytype_int8,
    15 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    1 as yytype_int8,
    2 as yytype_int8,
    3 as yytype_int8,
    4 as yytype_int8,
    5 as yytype_int8,
    6 as yytype_int8,
    7 as yytype_int8,
    8 as yytype_int8,
    9 as yytype_int8,
    10 as yytype_int8,
    11 as yytype_int8,
];
/// Parses `source` into commands, or gives the first diagnostic.
impl<'a, 'input> ParseContext<'a, 'input> {
    fn parse(
        source: ParseSource<'a>,
        input: &'a mut ParserInput<'input>,
    ) -> Result<Vec<ParseCommand>, ParseError> {
        let mut context = Self::new(source, input);
        if !context.parse_tokens() {
            // Every path that rejects the input records a diagnostic first.
            return Err(context
                .error
                .expect("a rejected parse has a diagnostic"));
        }
        Ok(context
            .commands
            .unwrap_or_default())
    }
}
pub const YYPACT_NINF: i32 = -32;
static yypact: [yytype_int8; 75] = [
    49 as yytype_int8,
    3 as yytype_int8,
    14 as yytype_int8,
    -32 as yytype_int8,
    33 as yytype_int8,
    49 as yytype_int8,
    29 as yytype_int8,
    47 as yytype_int8,
    60 as yytype_int8,
    -32 as yytype_int8,
    4 as yytype_int8,
    -32 as yytype_int8,
    35 as yytype_int8,
    -32 as yytype_int8,
    -32 as yytype_int8,
    -32 as yytype_int8,
    -32 as yytype_int8,
    -32 as yytype_int8,
    -32 as yytype_int8,
    -32 as yytype_int8,
    -32 as yytype_int8,
    68 as yytype_int8,
    -32 as yytype_int8,
    83 as yytype_int8,
    81 as yytype_int8,
    38 as yytype_int8,
    5 as yytype_int8,
    17 as yytype_int8,
    -32 as yytype_int8,
    -32 as yytype_int8,
    -32 as yytype_int8,
    81 as yytype_int8,
    -32 as yytype_int8,
    83 as yytype_int8,
    71 as yytype_int8,
    -32 as yytype_int8,
    14 as yytype_int8,
    -32 as yytype_int8,
    38 as yytype_int8,
    38 as yytype_int8,
    -32 as yytype_int8,
    -1 as yytype_int8,
    -32 as yytype_int8,
    -32 as yytype_int8,
    81 as yytype_int8,
    40 as yytype_int8,
    -32 as yytype_int8,
    -32 as yytype_int8,
    76 as yytype_int8,
    86 as yytype_int8,
    -32 as yytype_int8,
    -1 as yytype_int8,
    -32 as yytype_int8,
    32 as yytype_int8,
    58 as yytype_int8,
    38 as yytype_int8,
    -32 as yytype_int8,
    84 as yytype_int8,
    -32 as yytype_int8,
    81 as yytype_int8,
    81 as yytype_int8,
    88 as yytype_int8,
    -32 as yytype_int8,
    -32 as yytype_int8,
    -32 as yytype_int8,
    32 as yytype_int8,
    -32 as yytype_int8,
    79 as yytype_int8,
    62 as yytype_int8,
    81 as yytype_int8,
    -32 as yytype_int8,
    -32 as yytype_int8,
    -32 as yytype_int8,
    79 as yytype_int8,
    -32 as yytype_int8,
];
/// Logs every word as `prefix command:argument: word`; a block's commands
/// are logged under their own `prefix command:argument`.
fn cmd_parse_log_commands(commands: &[ParseCommand], prefix: &[u8]) {
    for (command_index, command) in commands
        .iter()
        .enumerate()
    {
        for (argument_index, argument) in command
            .arguments
            .iter()
            .enumerate()
        {
            match argument {
                ParseArgument::String(string) => {
                    crate::log_debug!(
                        "{} {command_index}:{argument_index}: {}",
                        LogBytes(prefix),
                        LogBytes(string)
                    );
                }
                ParseArgument::Commands(block) => {
                    let position = format!(" {command_index}:{argument_index}");
                    cmd_parse_log_commands(block, &[prefix, position.as_bytes()].concat());
                }
                ParseArgument::ParsedCommands(list) => {
                    crate::log_debug!(
                        "{} {command_index}:{argument_index}: {}",
                        LogBytes(prefix),
                        LogBytes(&list.print(0))
                    );
                }
            }
        }
    }
}
static yydefact: [yytype_int8; 75] = [
    2 as yytype_int8,
    0 as yytype_int8,
    0 as yytype_int8,
    15 as yytype_int8,
    0 as yytype_int8,
    3 as yytype_int8,
    0 as yytype_int8,
    0 as yytype_int8,
    32 as yytype_int8,
    7 as yytype_int8,
    13 as yytype_int8,
    8 as yytype_int8,
    9 as yytype_int8,
    27 as yytype_int8,
    31 as yytype_int8,
    16 as yytype_int8,
    10 as yytype_int8,
    11 as yytype_int8,
    12 as yytype_int8,
    17 as yytype_int8,
    1 as yytype_int8,
    0 as yytype_int8,
    4 as yytype_int8,
    33 as yytype_int8,
    6 as yytype_int8,
    13 as yytype_int8,
    0 as yytype_int8,
    28 as yytype_int8,
    5 as yytype_int8,
    43 as yytype_int8,
    44 as yytype_int8,
    6 as yytype_int8,
    34 as yytype_int8,
    41 as yytype_int8,
    6 as yytype_int8,
    18 as yytype_int8,
    0 as yytype_int8,
    20 as yytype_int8,
    13 as yytype_int8,
    13 as yytype_int8,
    35 as yytype_int8,
    0 as yytype_int8,
    30 as yytype_int8,
    29 as yytype_int8,
    6 as yytype_int8,
    0 as yytype_int8,
    45 as yytype_int8,
    42 as yytype_int8,
    0 as yytype_int8,
    0 as yytype_int8,
    21 as yytype_int8,
    0 as yytype_int8,
    19 as yytype_int8,
    0 as yytype_int8,
    39 as yytype_int8,
    13 as yytype_int8,
    37 as yytype_int8,
    0 as yytype_int8,
    46 as yytype_int8,
    6 as yytype_int8,
    6 as yytype_int8,
    0 as yytype_int8,
    23 as yytype_int8,
    36 as yytype_int8,
    40 as yytype_int8,
    0 as yytype_int8,
    47 as yytype_int8,
    6 as yytype_int8,
    25 as yytype_int8,
    6 as yytype_int8,
    38 as yytype_int8,
    22 as yytype_int8,
    26 as yytype_int8,
    6 as yytype_int8,
    24 as yytype_int8,
];
static yypgoto: [yytype_int8; 22] = [
    -32 as yytype_int8,
    -32 as yytype_int8,
    -23 as yytype_int8,
    -5 as yytype_int8,
    -32 as yytype_int8,
    59 as yytype_int8,
    -32 as yytype_int8,
    -32 as yytype_int8,
    -32 as yytype_int8,
    -8 as yytype_int8,
    -31 as yytype_int8,
    -30 as yytype_int8,
    -9 as yytype_int8,
    -32 as yytype_int8,
    -18 as yytype_int8,
    -4 as yytype_int8,
    74 as yytype_int8,
    75 as yytype_int8,
    50 as yytype_int8,
    70 as yytype_int8,
    -32 as yytype_int8,
    -32 as yytype_int8,
];
/// Builds `command` through its alias, if its name has one, into `pr`.
/// The commands `command` expands to as an alias, or `None` when there is no
/// alias to expand.
///
/// The alias is parsed on its own; the command's other words are added to
/// its last command, and aliases are not expanded again inside it.
impl ParseCommand {
    fn expand_alias(&mut self, input: &mut ParserInput<'_>) -> Option<Result<CmdList, ParseError>> {
        if input.flags & CMD_PARSE_NOALIAS != 0 {
            return None;
        }
        // A command without a name word builds to nothing.
        let Some(ParseArgument::String(name)) = self
            .arguments
            .first()
        else {
            return Some(Ok(CmdList::new(input.core())));
        };
        let alias_text = cmd_get_alias(input.core(), name)?;
        crate::log_debug!(
            "cmd_parse_expand_alias: {} alias {} = {}",
            input.line,
            LogBytes(name),
            LogBytes(&alias_text)
        );
        let parsed = ParseContext::parse(
            ParseSource::Buffer {
                bytes: &alias_text,
                offset: 0,
            },
            input,
        );
        let mut commands = match parsed {
            Ok(commands) => commands,
            Err(error) => return Some(Err(error)),
        };
        let Some(last) = commands.last_mut() else {
            return Some(Ok(CmdList::new(input.core())));
        };
        last.arguments
            .extend(
                self.arguments
                    .drain(1..),
            );
        cmd_parse_log_commands(&commands, b"cmd_parse_expand_alias");
        input.flags |= CMD_PARSE_NOALIAS;
        let built = input.build_commands(commands);
        input.flags &= !CMD_PARSE_NOALIAS;
        Some(built)
    }
}
static yydefgoto: [yytype_int8; 22] = [
    0 as yytype_int8,
    4 as yytype_int8,
    5 as yytype_int8,
    6 as yytype_int8,
    18 as yytype_int8,
    19 as yytype_int8,
    7 as yytype_int8,
    8 as yytype_int8,
    9 as yytype_int8,
    10 as yytype_int8,
    38 as yytype_int8,
    39 as yytype_int8,
    40 as yytype_int8,
    11 as yytype_int8,
    51 as yytype_int8,
    12 as yytype_int8,
    13 as yytype_int8,
    14 as yytype_int8,
    41 as yytype_int8,
    32 as yytype_int8,
    33 as yytype_int8,
    46 as yytype_int8,
];
static yytable: [yytype_int8; 105] = [
    21 as yytype_int8,
    34 as yytype_int8,
    25 as yytype_int8,
    48 as yytype_int8,
    49 as yytype_int8,
    35 as yytype_int8,
    26 as yytype_int8,
    37 as yytype_int8,
    44 as yytype_int8,
    2 as yytype_int8,
    55 as yytype_int8,
    35 as yytype_int8,
    36 as yytype_int8,
    37 as yytype_int8,
    15 as yytype_int8,
    3 as yytype_int8,
    24 as yytype_int8,
    25 as yytype_int8,
    27 as yytype_int8,
    25 as yytype_int8,
    61 as yytype_int8,
    26 as yytype_int8,
    2 as yytype_int8,
    16 as yytype_int8,
    17 as yytype_int8,
    50 as yytype_int8,
    45 as yytype_int8,
    -13 as yytype_int8,
    3 as yytype_int8,
    21 as yytype_int8,
    25 as yytype_int8,
    25 as yytype_int8,
    56 as yytype_int8,
    20 as yytype_int8,
    53 as yytype_int8,
    54 as yytype_int8,
    67 as yytype_int8,
    68 as yytype_int8,
    49 as yytype_int8,
    57 as yytype_int8,
    37 as yytype_int8,
    22 as yytype_int8,
    62 as yytype_int8,
    2 as yytype_int8,
    63 as yytype_int8,
    27 as yytype_int8,
    73 as yytype_int8,
    25 as yytype_int8,
    27 as yytype_int8,
    3 as yytype_int8,
    72 as yytype_int8,
    65 as yytype_int8,
    22 as yytype_int8,
    1 as yytype_int8,
    2 as yytype_int8,
    58 as yytype_int8,
    70 as yytype_int8,
    23 as yytype_int8,
    71 as yytype_int8,
    -13 as yytype_int8,
    3 as yytype_int8,
    -6 as yytype_int8,
    21 as yytype_int8,
    21 as yytype_int8,
    74 as yytype_int8,
    36 as yytype_int8,
    1 as yytype_int8,
    2 as yytype_int8,
    21 as yytype_int8,
    36 as yytype_int8,
    -14 as yytype_int8,
    27 as yytype_int8,
    -13 as yytype_int8,
    3 as yytype_int8,
    -6 as yytype_int8,
    1 as yytype_int8,
    2 as yytype_int8,
    35 as yytype_int8,
    36 as yytype_int8,
    37 as yytype_int8,
    28 as yytype_int8,
    -13 as yytype_int8,
    3 as yytype_int8,
    1 as yytype_int8,
    2 as yytype_int8,
    1 as yytype_int8,
    2 as yytype_int8,
    37 as yytype_int8,
    59 as yytype_int8,
    -13 as yytype_int8,
    3 as yytype_int8,
    -13 as yytype_int8,
    3 as yytype_int8,
    29 as yytype_int8,
    30 as yytype_int8,
    52 as yytype_int8,
    28 as yytype_int8,
    31 as yytype_int8,
    60 as yytype_int8,
    66 as yytype_int8,
    69 as yytype_int8,
    42 as yytype_int8,
    43 as yytype_int8,
    47 as yytype_int8,
    64 as yytype_int8,
];
static yycheck: [yytype_int8; 105] = [
    5 as yytype_int8,
    24 as yytype_int8,
    10 as yytype_int8,
    34 as yytype_int8,
    34 as yytype_int8,
    6 as yytype_int8,
    10 as yytype_int8,
    8 as yytype_int8,
    31 as yytype_int8,
    5 as yytype_int8,
    41 as yytype_int8,
    6 as yytype_int8,
    7 as yytype_int8,
    8 as yytype_int8,
    11 as yytype_int8,
    11 as yytype_int8,
    12 as yytype_int8,
    25 as yytype_int8,
    13 as yytype_int8,
    27 as yytype_int8,
    51 as yytype_int8,
    25 as yytype_int8,
    5 as yytype_int8,
    9 as yytype_int8,
    10 as yytype_int8,
    34 as yytype_int8,
    31 as yytype_int8,
    10 as yytype_int8,
    11 as yytype_int8,
    34 as yytype_int8,
    38 as yytype_int8,
    39 as yytype_int8,
    41 as yytype_int8,
    0 as yytype_int8,
    38 as yytype_int8,
    39 as yytype_int8,
    59 as yytype_int8,
    60 as yytype_int8,
    68 as yytype_int8,
    44 as yytype_int8,
    8 as yytype_int8,
    12 as yytype_int8,
    51 as yytype_int8,
    5 as yytype_int8,
    53 as yytype_int8,
    13 as yytype_int8,
    69 as yytype_int8,
    55 as yytype_int8,
    13 as yytype_int8,
    11 as yytype_int8,
    68 as yytype_int8,
    55 as yytype_int8,
    12 as yytype_int8,
    4 as yytype_int8,
    5 as yytype_int8,
    15 as yytype_int8,
    65 as yytype_int8,
    10 as yytype_int8,
    67 as yytype_int8,
    10 as yytype_int8,
    11 as yytype_int8,
    12 as yytype_int8,
    67 as yytype_int8,
    68 as yytype_int8,
    73 as yytype_int8,
    7 as yytype_int8,
    4 as yytype_int8,
    5 as yytype_int8,
    73 as yytype_int8,
    7 as yytype_int8,
    10 as yytype_int8,
    13 as yytype_int8,
    10 as yytype_int8,
    11 as yytype_int8,
    12 as yytype_int8,
    4 as yytype_int8,
    5 as yytype_int8,
    6 as yytype_int8,
    7 as yytype_int8,
    8 as yytype_int8,
    12 as yytype_int8,
    10 as yytype_int8,
    11 as yytype_int8,
    4 as yytype_int8,
    5 as yytype_int8,
    4 as yytype_int8,
    5 as yytype_int8,
    8 as yytype_int8,
    12 as yytype_int8,
    10 as yytype_int8,
    11 as yytype_int8,
    10 as yytype_int8,
    11 as yytype_int8,
    10 as yytype_int8,
    11 as yytype_int8,
    36 as yytype_int8,
    12 as yytype_int8,
    14 as yytype_int8,
    12 as yytype_int8,
    15 as yytype_int8,
    12 as yytype_int8,
    27 as yytype_int8,
    27 as yytype_int8,
    33 as yytype_int8,
    54 as yytype_int8,
];
static yyr1: [yytype_int8; 48] = [
    0 as yytype_int8,
    16 as yytype_int8,
    17 as yytype_int8,
    17 as yytype_int8,
    18 as yytype_int8,
    18 as yytype_int8,
    19 as yytype_int8,
    19 as yytype_int8,
    19 as yytype_int8,
    19 as yytype_int8,
    20 as yytype_int8,
    20 as yytype_int8,
    21 as yytype_int8,
    22 as yytype_int8,
    22 as yytype_int8,
    23 as yytype_int8,
    24 as yytype_int8,
    25 as yytype_int8,
    26 as yytype_int8,
    27 as yytype_int8,
    28 as yytype_int8,
    29 as yytype_int8,
    29 as yytype_int8,
    29 as yytype_int8,
    29 as yytype_int8,
    30 as yytype_int8,
    30 as yytype_int8,
    31 as yytype_int8,
    31 as yytype_int8,
    31 as yytype_int8,
    31 as yytype_int8,
    31 as yytype_int8,
    32 as yytype_int8,
    32 as yytype_int8,
    32 as yytype_int8,
    33 as yytype_int8,
    33 as yytype_int8,
    33 as yytype_int8,
    33 as yytype_int8,
    34 as yytype_int8,
    34 as yytype_int8,
    35 as yytype_int8,
    35 as yytype_int8,
    36 as yytype_int8,
    36 as yytype_int8,
    36 as yytype_int8,
    37 as yytype_int8,
    37 as yytype_int8,
];
/// The list holding `command` (or what its alias expands to), with each
/// `{ }` argument built into a list of its own.
impl ParseCommand {
    fn build(mut self, input: &mut ParserInput<'_>) -> Result<CmdList, ParseError> {
        if let Some(expanded) = self.expand_alias(input) {
            return expanded;
        }
        let mut values = Vec::with_capacity(
            self.arguments
                .len(),
        );
        for argument in self.arguments {
            values.push(match argument {
                ParseArgument::String(string) => ArgValue::String(string),
                ParseArgument::Commands(block) => ArgValue::from(Rc::new(input.build_commands(block)?)),
                ParseArgument::ParsedCommands(list) => ArgValue::from(list),
            });
        }
        let file = input.file;
        let parsed = match Command::parse(&values, file, input.line, input.flags) {
            Ok(parsed) => parsed,
            Err(cause) => {
                return Err(cmd_parse_get_error(file, input.line, |message| message.bytes(&cause)));
            }
        };
        let mut list = CmdList::new(input.core());
        list.append(parsed);
        Ok(list)
    }
}
static yyr2: [yytype_int8; 48] = [
    0 as yytype_int8,
    2 as yytype_int8,
    0 as yytype_int8,
    1 as yytype_int8,
    2 as yytype_int8,
    3 as yytype_int8,
    0 as yytype_int8,
    1 as yytype_int8,
    1 as yytype_int8,
    1 as yytype_int8,
    1 as yytype_int8,
    1 as yytype_int8,
    1 as yytype_int8,
    0 as yytype_int8,
    1 as yytype_int8,
    1 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    1 as yytype_int8,
    2 as yytype_int8,
    1 as yytype_int8,
    4 as yytype_int8,
    7 as yytype_int8,
    5 as yytype_int8,
    8 as yytype_int8,
    3 as yytype_int8,
    4 as yytype_int8,
    1 as yytype_int8,
    2 as yytype_int8,
    3 as yytype_int8,
    3 as yytype_int8,
    1 as yytype_int8,
    1 as yytype_int8,
    2 as yytype_int8,
    3 as yytype_int8,
    3 as yytype_int8,
    5 as yytype_int8,
    4 as yytype_int8,
    6 as yytype_int8,
    2 as yytype_int8,
    3 as yytype_int8,
    1 as yytype_int8,
    2 as yytype_int8,
    1 as yytype_int8,
    1 as yytype_int8,
    2 as yytype_int8,
    2 as yytype_int8,
    3 as yytype_int8,
];
/// Builds the parsed commands into one list. Unless `CMD_PARSE_ONEGROUP` is
/// set, each source line's commands form a group of their own.
impl ParserInput<'_> {
    fn build_commands(&mut self, commands: Vec<ParseCommand>) -> Result<CmdList, ParseError> {
        if commands.is_empty() {
            return Ok(CmdList::new(self.core()));
        }
        cmd_parse_log_commands(&commands, b"cmd_parse_build_commands");
        let mut result = CmdList::new(self.core());
        // The line being built and the commands read from it so far.
        let mut line = None;
        let mut current: Option<CmdList> = None;
        for command in commands {
            if self.flags & CMD_PARSE_ONEGROUP == 0
                && line != Some(command.line)
                && let Some(mut finished) = current.take()
            {
                self.print_commands(&finished);
                result.move_from(self.core(), &mut finished);
            }
            let group = current.get_or_insert_with(|| CmdList::new(self.core()));
            self.line = command.line;
            line = Some(command.line);
            group.append_all(&mut command.build(self)?);
        }
        if let Some(mut finished) = current {
            self.print_commands(&finished);
            result.move_from(self.core(), &mut finished);
        }
        crate::log_debug!("cmd_parse_build_commands: {}", LogBytes(c_string_bytes(&result.print(0))));
        Ok(result)
    }
}
/// Parses a whole config file, reading it as `getc` read a `FILE` (see
/// [`FileInput`]). The file is closed when the parse is done.
pub fn cmd_parse_from_file(
    core: &CoreState,
    file: File,
    input: &mut CommandParseInput,
) -> Result<Rc<CmdList>, ParseError> {
    with_input(core, Some(input), |input| {
        let commands = ParseContext::parse(ParseSource::File(&mut FileInput::new(file)), input)?;
        Ok(Rc::new(input.build_commands(commands)?))
    })
}

/// Runs `parse` on the caller's input, or on a default one when there is none.
fn with_input<T>(
    core: &CoreState,
    input: Option<&mut CommandParseInput>,
    parse: impl FnOnce(&mut ParserInput<'_>) -> T,
) -> T {
    let mut default_input = CommandParseInput::default();
    let input = input.unwrap_or(&mut default_input);
    let (result, flags, line) = {
        let mut parser_input = ParserInput::new(core, input);
        let result = parse(&mut parser_input);
        (result, parser_input.flags, parser_input.line)
    };
    input.flags = flags;
    input.line = line;
    result
}

impl CmdList {
    /// Parses command text as one group, using a default input when none is supplied.
    pub fn parse(
        core: &CoreState,
        text: &[u8],
        input: Option<&mut CommandParseInput>,
    ) -> Result<Rc<Self>, ParseError> {
        let text = c_string_bytes(text);
        with_input(core, input, |input| {
            input.flags |= CMD_PARSE_ONEGROUP;
            input.parse_buffer(text)
        })
    }
}

pub const YYINITDEPTH: i32 = 200;

/// Parses `s` and queues its commands at the end of `c`'s queue.
pub fn cmd_parse_and_append(
    core: &CoreState,
    text: &[u8],
    input: Option<&mut CommandParseInput>,
    client: Option<ClientKey>,
    state: Option<Rc<QueueState>>,
) -> Result<(), ParseError> {
    let text = c_string_bytes(text);
    with_input(core, input, |input| {
        input.flags |= CMD_PARSE_ONEGROUP;
        let list = input.parse_buffer(text)?;
        CommandQueues::new(input.core()).append(client, cmdq_get_command(list, state));
        Ok(())
    })
}
pub const YYMAXDEPTH: i32 = 10000;

/// Parses config text held in memory.
pub fn cmd_parse_from_buffer(
    core: &CoreState,
    bytes: &[u8],
    input: &mut CommandParseInput,
) -> Result<Rc<CmdList>, ParseError> {
    with_input(core, Some(input), |input| input.parse_buffer(bytes))
}

impl ParserInput<'_> {
    fn parse_buffer(&mut self, bytes: &[u8]) -> Result<Rc<CmdList>, ParseError> {
        if bytes.is_empty() {
            return Ok(Rc::new(CmdList::new(self.core())));
        }
        let commands = ParseContext::parse(
            ParseSource::Buffer {
                bytes,
                offset: 0,
            },
            self,
        )?;
        Ok(Rc::new(self.build_commands(commands)?))
    }
}
/// What the parser does in a state with the current lookahead.
enum ParserAction {
    Shift(yy_state_fast_t),
    Reduce(usize),
    SyntaxError,
    /// The lexer reported `YYerror`: recover without a new diagnostic.
    Recover,
}

impl ParseValue {
    #[cold]
    fn wrong_kind(wanted: &str) -> ! {
        unreachable!("the grammar gives this symbol a {wanted} value")
    }

    fn into_token(self) -> BString {
        match self {
            Self::Token(token) => token,
            _ => Self::wrong_kind("token"),
        }
    }

    fn into_arguments(self) -> VecDeque<ParseArgument> {
        match self {
            Self::Arguments(arguments) => arguments,
            _ => Self::wrong_kind("arguments"),
        }
    }

    fn into_argument(self) -> ParseArgument {
        match self {
            Self::Argument(argument) => argument,
            _ => Self::wrong_kind("argument"),
        }
    }

    fn into_flag(self) -> bool {
        match self {
            Self::Flag(flag) => flag,
            _ => Self::wrong_kind("flag"),
        }
    }

    fn into_elif(self) -> ElifBranch {
        match self {
            Self::Elif(branch) => branch,
            _ => Self::wrong_kind("elif"),
        }
    }

    fn into_commands(self) -> Vec<ParseCommand> {
        match self {
            Self::Commands(commands) => commands,
            _ => Self::wrong_kind("commands"),
        }
    }

    fn into_command(self) -> ParseCommand {
        match self {
            Self::Command(command) => command,
            _ => Self::wrong_kind("command"),
        }
    }
}

/// The right-hand side values of a rule of length `N`, in grammar order.
fn symbols<const N: usize>(right_hand_side: SmallVec<[ParseValue; 8]>) -> [ParseValue; N] {
    assert_eq!(right_hand_side.len(), N, "the rule length comes from yyr2");
    let mut values = right_hand_side.into_iter();
    std::array::from_fn(|_| {
        values
            .next()
            .expect("grammar rule has N symbols")
    })
}

/// The commands of an `%if` chain: the `%if` branch if it held, else the
/// branch its `%elif`s chose, else the `%else` branch, else nothing.
fn choose_condition(
    if_taken: bool,
    if_commands: Vec<ParseCommand>,
    elif: Option<ElifBranch>,
    else_commands: Option<Vec<ParseCommand>>,
) -> Vec<ParseCommand> {
    if if_taken {
        return if_commands;
    }
    match elif {
        Some(elif) if elif.taken => elif.commands,
        _ => else_commands.unwrap_or_default(),
    }
}

impl ElifBranch {
    /// One `%elif` and the chain after it: this branch if it held, else
    /// the branch the rest of the chain chose.
    fn choose(taken: bool, commands: Vec<ParseCommand>, rest: Option<ElifBranch>) -> Self {
        if taken {
            return ElifBranch {
                taken,
                commands,
            };
        }
        match rest {
            Some(rest) if rest.taken => rest,
            _ => ElifBranch {
                taken: false,
                commands: Vec::new(),
            },
        }
    }
}

impl<'a, 'input> ParseContext<'a, 'input> {
    fn new(source: ParseSource<'a>, input: &'a mut ParserInput<'input>) -> Self {
        let file = input.file;
        ParseContext {
            source,
            file,
            input,
            condition: false,
            end_of_line: false,
            end_of_file: false,
            escapes: 0,
            error: None,
            commands: None,
            scopes: Vec::new(),
        }
    }

    /// Records the first diagnostic. Later calls are ignored so the first
    /// error wins, matching the fixed tmux `yyerror`.
    fn record_error(&mut self, build: impl FnOnce(&mut ByteWriter)) {
        if self
            .error
            .is_some()
        {
            return;
        }
        self.error = Some(cmd_parse_get_error(
            self.file,
            self.input
                .line,
            build,
        ));
    }

    /// Whether commands read here are kept: outside any `%if`, or inside a
    /// taken one.
    fn in_taken_scope(&self) -> bool {
        self.scopes
            .last()
            .copied()
            .unwrap_or(true)
    }

    /// The `yyparse` skeleton bison generated, driven by its tables (D3).
    /// Returns whether the input was accepted; if not, the diagnostic is in
    /// `self.error`.
    fn parse_tokens(&mut self) -> bool {
        // The state stack and, in step with it, the semantic values; state 0
        // has no symbol, so its value slot is empty.
        let mut states: Vec<yy_state_t> = Vec::with_capacity(YYINITDEPTH as usize);
        let mut values: Vec<ParseValue> = Vec::with_capacity(YYINITDEPTH as usize);
        values.push(ParseValue::None);
        // The size bison's stack would have: it starts at YYINITDEPTH and
        // doubles up to YYMAXDEPTH; needing more is "memory exhausted".
        let mut stack_size = YYINITDEPTH as usize;
        let mut state: yy_state_fast_t = 0;
        // Tokens still to shift before another syntax error is reported.
        let mut error_status: i32 = 0;
        let mut lookahead: i32 = YYEMPTY;
        let mut lookahead_value = ParseValue::None;
        loop {
            // Step 1: enter the state.
            states.push(state as yy_state_t);
            if states.len() >= stack_size {
                if stack_size >= YYMAXDEPTH as usize {
                    self.record_error(|message| message.bytes(b"memory exhausted"));
                    return false;
                }
                stack_size = (stack_size * 2).min(YYMAXDEPTH as usize);
            }
            if state == YYFINAL {
                return true;
            }

            // Step 2: pick the action, reading a lookahead if the state needs one.
            let action = 'decide: {
                let base = yypact[state as usize] as i32;
                if base != YYPACT_NINF {
                    if lookahead == YYEMPTY {
                        (lookahead, lookahead_value) = self.next_token();
                    }
                    let token = if lookahead <= YYEOF {
                        lookahead = YYEOF;
                        yysymbol_kind_t::YYSYMBOL_YYEOF
                    } else if lookahead == YYerror {
                        lookahead = YYUNDEF;
                        break 'decide ParserAction::Recover;
                    } else {
                        grammar_symbol(lookahead)
                    };
                    let index = base + token.0;
                    if (0..=YYLAST).contains(&index) && yycheck[index as usize] as i32 == token.0 {
                        let entry = yytable[index as usize] as i32;
                        break 'decide if entry <= 0 {
                            ParserAction::Reduce(-entry as usize)
                        } else {
                            ParserAction::Shift(entry)
                        };
                    }
                }
                match yydefact[state as usize] {
                    0 => ParserAction::SyntaxError,
                    rule => ParserAction::Reduce(rule as usize),
                }
            };

            // Step 3: carry it out.
            match action {
                ParserAction::Shift(next) => {
                    if error_status != 0 {
                        error_status -= 1;
                    }
                    state = next;
                    values.push(mem::take(&mut lookahead_value));
                    lookahead = YYEMPTY;
                    continue;
                }
                ParserAction::Reduce(rule) => {
                    let length = yyr2[rule] as usize;
                    // Grammar rules have at most eight symbols. Draining keeps the
                    // semantic stack's allocation instead of splitting off a new Vec.
                    let right_hand_side = values
                        .drain(values.len() - length..)
                        .collect();
                    states.truncate(states.len() - length);
                    let Ok(value) = self.reduce(rule, right_hand_side) else {
                        return false;
                    };
                    values.push(value);
                    let left_hand_side = (yyr1[rule] as i32 - YYNTOKENS) as usize;
                    let top = *states
                        .last()
                        .expect("state 0 is never popped") as i32;
                    let index = yypgoto[left_hand_side] as i32 + top;
                    state = if (0..=YYLAST).contains(&index) && yycheck[index as usize] as i32 == top {
                        yytable[index as usize] as yy_state_fast_t
                    } else {
                        yydefgoto[left_hand_side] as yy_state_fast_t
                    };
                    continue;
                }
                ParserAction::SyntaxError => {
                    if error_status == 0 {
                        self.record_error(|message| message.bytes(b"syntax error"));
                    }
                    if error_status == 3 {
                        // The lookahead after an error could not be used either.
                        if lookahead == YYEOF {
                            return false;
                        }
                        if lookahead > YYEOF {
                            lookahead_value = ParseValue::None;
                            lookahead = YYEMPTY;
                        }
                    }
                }
                ParserAction::Recover => {}
            }

            // Step 4: pop states until one can shift the error token.
            error_status = 3;
            let next = loop {
                let base = yypact[state as usize] as i32;
                if base != YYPACT_NINF {
                    let index = base + yysymbol_kind_t::YYSYMBOL_YYerror.0;
                    if (0..=YYLAST).contains(&index)
                        && yycheck[index as usize] as i32 == yysymbol_kind_t::YYSYMBOL_YYerror.0
                    {
                        let entry = yytable[index as usize] as i32;
                        if entry > 0 {
                            break entry;
                        }
                    }
                }
                if states.len() == 1 {
                    return false;
                }
                states.pop();
                values.pop();
                state = *states
                    .last()
                    .expect("state 0 is never popped") as yy_state_fast_t;
            };
            // The error token carries no value.
            values.push(ParseValue::None);
            state = next;
        }
    }

    /// Runs the semantic action of `rule` on its right-hand side, giving the
    /// value of its left-hand side. `Err` is the action's `YYABORT`.
    fn reduce(
        &mut self,
        rule: usize,
        right_hand_side: SmallVec<[ParseValue; 8]>,
    ) -> Result<ParseValue, GrammarAbort> {
        use ParseValue::{Argument, Arguments, Command, Commands, Elif, Flag, Token};
        let value = match rule {
            // lines: statements
            3 => {
                let [statements] = symbols(right_hand_side);
                self.commands = Some(statements.into_commands());
                ParseValue::None
            }
            // statements: statement '\n' | commands: commands ';'
            // | argument_statements: statement '}'
            4 | 28 | 46 => {
                let [first, _] = symbols(right_hand_side);
                first
            }
            // statements: statements statement '\n'
            // | argument_statements: statements statement '}'
            5 | 47 => {
                let [statements, statement, _] = symbols(right_hand_side);
                let mut commands = statements.into_commands();
                commands.extend(statement.into_commands());
                Commands(commands)
            }
            // statement: /* empty */ | hidden_assignment
            6 | 7 => Commands(Vec::new()),
            // statement: condition | commands
            8 | 9 => {
                let [commands] = symbols(right_hand_side);
                Commands(if self.in_taken_scope() {
                    commands.into_commands()
                } else {
                    Vec::new()
                })
            }
            // format: FORMAT | TOKEN | commands: condition1
            10 | 11 | 31 => {
                let [only] = symbols(right_hand_side);
                only
            }
            // expanded: format
            12 => {
                let [format] = symbols(right_hand_side);
                Token(self.expand_format(&format.into_token()))
            }
            // assignment: EQUALS
            15 => {
                let [variable] = symbols(right_hand_side);
                self.assign(variable.into_token(), false)?;
                ParseValue::None
            }
            // hidden_assignment: HIDDEN EQUALS
            16 => {
                let [_, variable] = symbols(right_hand_side);
                self.assign(variable.into_token(), true)?;
                ParseValue::None
            }
            // if_open: IF expanded
            17 => {
                let [_, expanded] = symbols(right_hand_side);
                let expanded = expanded.into_token();
                let flag = format_true(&expanded);
                self.scopes
                    .push(flag);
                Flag(flag)
            }
            // if_else: ELSE
            18 => {
                let scope = self
                    .scopes
                    .last_mut()
                    .expect("%else follows an open %if");
                *scope = !*scope;
                ParseValue::None
            }
            // if_elif: ELIF expanded
            19 => {
                let [_, expanded] = symbols(right_hand_side);
                let expanded = expanded.into_token();
                let flag = format_true(&expanded);
                *self
                    .scopes
                    .last_mut()
                    .expect("%elif follows an open %if") = flag;
                Flag(flag)
            }
            // if_close: ENDIF
            20 => {
                self.scopes
                    .pop();
                ParseValue::None
            }
            // condition: if_open '\n' statements if_close
            21 => {
                let [if_open, _, statements, _] = symbols(right_hand_side);
                Commands(choose_condition(if_open.into_flag(), statements.into_commands(), None, None))
            }
            // condition: if_open '\n' statements if_else '\n' statements if_close
            22 => {
                let [if_open, _, statements, _, _, else_statements, _] = symbols(right_hand_side);
                Commands(choose_condition(
                    if_open.into_flag(),
                    statements.into_commands(),
                    None,
                    Some(else_statements.into_commands()),
                ))
            }
            // condition: if_open '\n' statements elif if_close
            23 => {
                let [if_open, _, statements, elif, _] = symbols(right_hand_side);
                Commands(choose_condition(
                    if_open.into_flag(),
                    statements.into_commands(),
                    Some(elif.into_elif()),
                    None,
                ))
            }
            // condition: if_open '\n' statements elif if_else '\n' statements if_close
            24 => {
                let [if_open, _, statements, elif, _, _, else_statements, _] = symbols(right_hand_side);
                Commands(choose_condition(
                    if_open.into_flag(),
                    statements.into_commands(),
                    Some(elif.into_elif()),
                    Some(else_statements.into_commands()),
                ))
            }
            // elif: if_elif '\n' statements
            25 => {
                let [if_elif, _, statements] = symbols(right_hand_side);
                Elif(ElifBranch::choose(if_elif.into_flag(), statements.into_commands(), None))
            }
            // elif: if_elif '\n' statements elif
            26 => {
                let [if_elif, _, statements, elif] = symbols(right_hand_side);
                Elif(ElifBranch::choose(if_elif.into_flag(), statements.into_commands(), Some(elif.into_elif())))
            }
            // commands: command
            27 => {
                let [command] = symbols(right_hand_side);
                let command = command.into_command();
                Commands(
                    if !command
                        .arguments
                        .is_empty()
                        && self.in_taken_scope()
                    {
                        vec![command]
                    } else {
                        Vec::new()
                    },
                )
            }
            // commands: commands ';' condition1
            29 => {
                let [commands, _, condition] = symbols(right_hand_side);
                let mut commands = commands.into_commands();
                commands.extend(condition.into_commands());
                Commands(commands)
            }
            // commands: commands ';' command
            30 => {
                let [commands, _, command] = symbols(right_hand_side);
                let command = command.into_command();
                // A dropped command drops the ones before it too.
                Commands(
                    if !command
                        .arguments
                        .is_empty()
                        && self.in_taken_scope()
                    {
                        let mut commands = commands.into_commands();
                        commands.push(command);
                        commands
                    } else {
                        Vec::new()
                    },
                )
            }
            // command: assignment
            32 => Command(ParseCommand::new(
                self.input
                    .line,
                Vec::new(),
            )),
            // command: optional_assignment TOKEN
            33 => {
                let [_, name] = symbols(right_hand_side);
                let arguments = vec![ParseArgument::String(name.into_token())];
                Command(ParseCommand::new(
                    self.input
                        .line,
                    arguments,
                ))
            }
            // command: optional_assignment TOKEN arguments
            34 => {
                let [_, name, arguments] = symbols(right_hand_side);
                let mut arguments = arguments.into_arguments();
                arguments.push_front(ParseArgument::String(name.into_token()));
                Command(ParseCommand::new(
                    self.input
                        .line,
                    arguments.into(),
                ))
            }
            // condition1: if_open commands if_close
            35 => {
                let [if_open, commands, _] = symbols(right_hand_side);
                Commands(choose_condition(if_open.into_flag(), commands.into_commands(), None, None))
            }
            // condition1: if_open commands if_else commands if_close
            36 => {
                let [if_open, commands, _, else_commands, _] = symbols(right_hand_side);
                Commands(choose_condition(
                    if_open.into_flag(),
                    commands.into_commands(),
                    None,
                    Some(else_commands.into_commands()),
                ))
            }
            // condition1: if_open commands elif1 if_close
            37 => {
                let [if_open, commands, elif, _] = symbols(right_hand_side);
                Commands(choose_condition(
                    if_open.into_flag(),
                    commands.into_commands(),
                    Some(elif.into_elif()),
                    None,
                ))
            }
            // condition1: if_open commands elif1 if_else commands if_close
            38 => {
                let [if_open, commands, elif, _, else_commands, _] = symbols(right_hand_side);
                Commands(choose_condition(
                    if_open.into_flag(),
                    commands.into_commands(),
                    Some(elif.into_elif()),
                    Some(else_commands.into_commands()),
                ))
            }
            // elif1: if_elif commands
            39 => {
                let [if_elif, commands] = symbols(right_hand_side);
                Elif(ElifBranch::choose(if_elif.into_flag(), commands.into_commands(), None))
            }
            // elif1: if_elif commands elif1
            40 => {
                let [if_elif, commands, elif] = symbols(right_hand_side);
                Elif(ElifBranch::choose(if_elif.into_flag(), commands.into_commands(), Some(elif.into_elif())))
            }
            // arguments: argument
            41 => {
                let [argument] = symbols(right_hand_side);
                Arguments(VecDeque::from([argument.into_argument()]))
            }
            // arguments: argument arguments
            42 => {
                let [argument, arguments] = symbols(right_hand_side);
                let mut arguments = arguments.into_arguments();
                arguments.push_front(argument.into_argument());
                Arguments(arguments)
            }
            // argument: TOKEN | EQUALS
            43 | 44 => {
                let [token] = symbols(right_hand_side);
                Argument(ParseArgument::String(token.into_token()))
            }
            // argument: '{' argument_statements
            45 => {
                let [_, statements] = symbols(right_hand_side);
                Argument(ParseArgument::Commands(statements.into_commands()))
            }
            // The rules without an action have no value: `$accept`, `lines`
            // when empty, and `optional_assignment`.
            _ => ParseValue::None,
        };
        Ok(value)
    }

    /// Expands an `%if`/`%elif` format against the input's target, or the
    /// client's current one.
    fn expand_format(&mut self, format: &[u8]) -> BString {
        let core = self
            .input
            .core();
        let client = self
            .input
            .client;
        let mut found = FindState::default();
        let input_target = &self
            .input
            .target;
        let target = if input_target.is_valid(core) {
            input_target
        } else {
            found.fill_from_client(
                core,
                self.input
                    .client,
                FindFlags::empty(),
            );
            &found
        };
        let mut tree = match self
            .input
            .queue_item
        {
            Some(item) => FormatTree::new(core, client, item, FORMAT_NONE, FORMAT_NOJOBS),
            None => FormatTree::new_no_jobs(core, client, None, FORMAT_NONE, FORMAT_NOJOBS),
        };
        tree.defaults(client, target.session_key(), target.winlink_key(), target.pane_key());
        let expanded = tree.expand(format);
        token_from_bytes(expanded.into())
    }

    /// Sets `NAME=value` in the global environment unless parsing only or
    /// inside an `%if` that is not taken at every level.
    fn assign(&mut self, variable: BString, hidden: bool) -> Result<(), GrammarAbort> {
        if variable.len() > CMD_PARSE_MAX_ENVIRON_LEN as usize {
            self.record_error(|message| message.bytes(b"environment variable is too long"));
            return Err(GrammarAbort);
        }
        let parse_only = self
            .input
            .flags
            & CMD_PARSE_PARSEONLY
            != 0;
        if !parse_only
            && self
                .scopes
                .iter()
                .all(|&taken| taken)
        {
            let state = self
                .input
                .core();
            state
                .global_environment()
                .borrow_mut()
                .put(&variable, hidden);
        }
        Ok(())
    }
}

/// The grammar symbol of a lexer token code.
fn grammar_symbol(code: i32) -> yysymbol_kind_t {
    if (0..=YYMAXUTOK).contains(&code) {
        yysymbol_kind_t(yytranslate[code as usize] as i32)
    } else {
        yysymbol_kind_t::YYSYMBOL_YYUNDEF
    }
}
/// Builds the commands an argv spells, as the client and `bind-key` pass them.
pub fn cmd_parse_from_arguments(
    core: &CoreState,
    values: &[ArgValue],
    input: Option<&mut CommandParseInput>,
) -> Result<Rc<CmdList>, ParseError> {
    with_input(core, input, |input| {
        let commands = cmd_parse_split_arguments(values, input.line);
        Ok(Rc::new(input.build_commands(commands)?))
    })
}

/// Splits an argv into commands, all on `line`.
fn cmd_parse_split_arguments(values: &[ArgValue], line: u32) -> Vec<ParseCommand> {
    // A word ending in `;` ends a command; `\;` at the end is a literal `;`.
    let mut commands = Vec::new();
    let mut command = ParseCommand::new(line, Vec::new());
    for value in values {
        let mut end = false;
        match value {
            ArgValue::String(string) => {
                let mut word = string.to_vec();
                if word.last() == Some(&b';') {
                    word.pop();
                    match word.last_mut() {
                        Some(escape @ b'\\') => *escape = b';',
                        _ => end = true,
                    }
                }
                if !end || !word.is_empty() {
                    let word = BString::from(word);
                    command
                        .arguments
                        .push(ParseArgument::String(word));
                }
            }
            ArgValue::Commands {
                list,
                ..
            } => {
                command
                    .arguments
                    .push(ParseArgument::ParsedCommands(Rc::clone(list)));
            }
            ArgValue::None => crate::fatalx!("unknown argument type"),
        }
        if end {
            let next = ParseCommand::new(line, Vec::new());
            commands.push(mem::replace(&mut command, next));
        }
    }
    if !command
        .arguments
        .is_empty()
    {
        commands.push(command);
    }
    commands
}
/// Whether `byte` may appear in an environment variable name; the first
/// byte may not be a digit.
///
/// C asked `isdigit`/`isalnum`, which in the C locale and the UTF-8 locales
/// tmux requires hold for ASCII bytes only.
fn is_variable_byte(byte: u8, first: bool) -> bool {
    if first && byte.is_ascii_digit() {
        return false;
    }
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// Whether `character` ends a word delimited by `set`, as `strchr` on the
/// set's C string: its terminating NUL matches too.
fn is_delimiter(set: &[u8], character: i32) -> bool {
    let byte = character as u8;
    byte == 0 || set.contains(&byte)
}

/// A lexed word as the C string the parser keeps: its bytes up to the first NUL.
fn token_from_bytes(mut bytes: Vec<u8>) -> BString {
    let length = c_string_bytes(&bytes).len();
    bytes.truncate(length);
    BString::from(bytes)
}

/// Whether a word is `NAME=value` with a valid variable name.
fn is_assignment(word: &[u8]) -> bool {
    let Some(equals) = word
        .iter()
        .position(|&byte| byte == b'=')
    else {
        return false;
    };
    is_variable_byte(word[0], true)
        && word[1..equals]
            .iter()
            .all(|&byte| is_variable_byte(byte, false))
}

const BACKSLASH: i32 = b'\\' as i32;
const NEWLINE: i32 = b'\n' as i32;
const CARRIAGE_RETURN: i32 = b'\r' as i32;
const SPACE: i32 = b' ' as i32;
const TAB: i32 = b'\t' as i32;
const HASH: i32 = b'#' as i32;
const OPEN_BRACE: i32 = b'{' as i32;
const CLOSE_BRACE: i32 = b'}' as i32;
const SEMICOLON: i32 = b';' as i32;

/// The longest variable or user name after `$` or `~`: C's 1024-byte buffer
/// less the terminator and one spare byte.
const NAME_LIMIT: usize = 1024 - 2;

impl ParseContext<'_, '_> {
    /// The next input character, or `EOF`.
    fn read_character(&mut self) -> i32 {
        match &mut self.source {
            ParseSource::File(file) => file.next_character(),
            ParseSource::Buffer {
                bytes,
                offset,
            } => {
                let Some(&byte) = bytes.get(*offset) else {
                    return EOF;
                };
                *offset += 1;
                i32::from(byte as i8)
            }
        }
    }

    /// Returns `character` to the input. A buffer steps back over whatever
    /// byte was there, but not before its start or for `EOF`.
    fn push_back(&mut self, character: i32) {
        match &mut self.source {
            ParseSource::File(file) => file.push_back(character),
            ParseSource::Buffer {
                offset,
                ..
            } => {
                if *offset > 0 && character != EOF {
                    *offset -= 1;
                }
            }
        }
    }

    /// The next character with line continuations removed: a newline after
    /// an odd run of backslashes is dropped with one of them, and still
    /// counts as a line.
    fn read_continued_character(&mut self) -> i32 {
        if self.escapes != 0 {
            self.escapes -= 1;
            return BACKSLASH;
        }
        loop {
            let character = self.read_character();
            if character == BACKSLASH {
                self.escapes += 1;
            } else if character == NEWLINE && self.escapes % 2 == 1 {
                self.input
                    .line += 1;
                self.escapes -= 1;
            } else {
                if self.escapes != 0 {
                    self.push_back(character);
                    self.escapes -= 1;
                    return BACKSLASH;
                }
                return character;
            }
        }
    }

    /// The next token's code and, for `FORMAT`, `TOKEN` and `EQUALS`, its text.
    fn next_token(&mut self) -> (i32, ParseValue) {
        if self.end_of_line {
            self.input
                .line += 1;
        }
        self.end_of_line = false;
        let condition = mem::take(&mut self.condition);
        loop {
            let mut character = self.read_continued_character();
            if character == EOF {
                // The end of input is first reported as a newline.
                if self.end_of_file {
                    return (YYEOF, ParseValue::None);
                }
                self.end_of_file = true;
                return (NEWLINE, ParseValue::None);
            }
            if character == SPACE || character == TAB {
                continue;
            }
            if character == CARRIAGE_RETURN {
                character = self.read_continued_character();
                if character != NEWLINE {
                    self.push_back(character);
                    character = CARRIAGE_RETURN;
                }
            }
            if character == NEWLINE {
                self.end_of_line = true;
                return (NEWLINE, ParseValue::None);
            }
            if character == SEMICOLON || character == OPEN_BRACE || character == CLOSE_BRACE {
                return (character, ParseValue::None);
            }
            if character == HASH {
                // A comment, unless it starts a `%if` format.
                let mut next = self.read_continued_character();
                if condition && next == OPEN_BRACE {
                    return match self.read_format() {
                        Ok(format) => (FORMAT, ParseValue::Token(format)),
                        Err(RejectedToken) => (ERROR, ParseValue::None),
                    };
                }
                while next != NEWLINE && next != EOF {
                    next = self.read_continued_character();
                }
                if next == NEWLINE {
                    self.input
                        .line += 1;
                    return (NEWLINE, ParseValue::None);
                }
                continue;
            }
            if character == b'%' as i32 {
                let word = self.read_keyword(character);
                let is_number = word
                    .iter()
                    .all(|&byte| byte == b'%' || byte.is_ascii_digit());
                if is_number {
                    return (TOKEN, ParseValue::Token(word));
                }
                self.condition = true;
                let keyword = match word.as_slice() {
                    b"%hidden" => HIDDEN,
                    b"%if" => IF,
                    b"%else" => ELSE,
                    b"%elif" => ELIF,
                    b"%endif" => ENDIF,
                    _ => ERROR,
                };
                return (keyword, ParseValue::None);
            }
            let Ok(token) = self.read_word(character) else {
                return (ERROR, ParseValue::None);
            };
            let code = if is_assignment(&token) { EQUALS } else { TOKEN };
            return (code, ParseValue::Token(token));
        }
    }

    /// A `%` word: everything up to whitespace.
    fn read_keyword(&mut self, first: i32) -> BString {
        let mut word = Vec::new();
        let mut character = first;
        loop {
            word.push(character as u8);
            character = self.read_continued_character();
            if character == EOF || is_delimiter(b" \t\n", character) {
                break;
            }
        }
        self.push_back(character);
        let word = token_from_bytes(word);
        crate::log_debug!("yylex_get_word: {}", LogBytes(&word));
        word
    }

    /// The rest of a `#{` format, braces balanced; it may not span lines.
    fn read_format(&mut self) -> Result<BString, RejectedToken> {
        let mut format = b"#{".to_vec();
        let mut brackets = 1;
        loop {
            let mut character = self.read_continued_character();
            if character == EOF || character == NEWLINE {
                return Err(RejectedToken);
            }
            if character == HASH {
                character = self.read_continued_character();
                if character == EOF || character == NEWLINE {
                    return Err(RejectedToken);
                }
                if character == OPEN_BRACE {
                    brackets += 1;
                }
                format.push(b'#');
            } else if character == CLOSE_BRACE {
                brackets -= 1;
                if brackets == 0 {
                    format.push(b'}');
                    break;
                }
            }
            format.push(character as u8);
        }
        let format = token_from_bytes(format);
        crate::log_debug!("yylex_format: {}", LogBytes(&format));
        Ok(format)
    }

    /// The character after a `\` in a word, appended to `token`.
    fn read_escape(&mut self, token: &mut Vec<u8>) -> Result<(), RejectedToken> {
        let character = self.read_continued_character();
        let digit = |character: i32, highest: u8| (b'0' as i32..=highest as i32).contains(&character);
        if digit(character, b'7') {
            // Octal: exactly three digits, at most \377.
            if digit(character, b'3') {
                let second = self.read_continued_character();
                if digit(second, b'7') {
                    let third = self.read_continued_character();
                    if digit(third, b'7') {
                        let zero = b'0' as i32;
                        let value = 64 * (character - zero) + 8 * (second - zero) + (third - zero);
                        token.push(value as u8);
                        return Ok(());
                    }
                }
            }
            self.record_error(|message| message.bytes(b"invalid octal escape"));
            return Err(RejectedToken);
        }
        if character == EOF {
            return Err(RejectedToken);
        }
        let (kind, size) = match character as u8 {
            b'u' => (b'u', 4),
            b'U' => (b'U', 8),
            escaped => {
                token.push(match escaped {
                    b'a' => 0x07,
                    b'b' => 0x08,
                    b'e' => 0x1b,
                    b'f' => 0x0c,
                    b's' => b' ',
                    b'v' => 0x0b,
                    b'r' => b'\r',
                    b'n' => b'\n',
                    b't' => b'\t',
                    other => other,
                });
                return Ok(());
            }
        };

        // \uXXXX or \UXXXXXXXX: the code point, written in the locale's encoding.
        let invalid_argument = |context: &mut Self| {
            context.record_error(|message| {
                message.bytes(b"invalid \\");
                message.bytes(&[kind]);
                message.bytes(b" argument");
            });
            Err(RejectedToken)
        };
        // C checked each digit with `isxdigit` (ASCII only in the locales tmux
        // runs in) and read them with `sscanf("%4x")`/`"%8x"`, which cannot
        // fail on such digits. Eight digits at most, so the value fits.
        let mut code_point: u32 = 0;
        for _ in 0..size {
            let character = self.read_continued_character();
            if character == EOF || character == NEWLINE {
                return Err(RejectedToken);
            }
            let Some(digit) = char::from(character as u8).to_digit(16) else {
                return invalid_argument(self);
            };
            code_point = code_point << 4 | digit;
        }
        // The encoding depends on the locale, so the conversion stays with libc.
        let mut encoded = [0; 16];
        // Eight hexadecimal digits are reinterpreted as signed wchar_t, as in C; errors retain conversion state.
        let Ok(length) = ctype::encode(code_point as i32, &mut encoded, false) else {
            return invalid_argument(self);
        };
        token.extend_from_slice(&encoded[..length]);
        Ok(())
    }

    /// A `$NAME` or `${NAME}` in a word: the variable's value from the
    /// global environment is appended to `token`, or nothing if it is unset.
    /// A `$` not followed by a name stays as it is.
    fn read_variable(&mut self, token: &mut Vec<u8>) -> Result<(), RejectedToken> {
        let first = self.read_continued_character();
        if first == EOF {
            return Err(RejectedToken);
        }
        let braced = first == OPEN_BRACE;
        let mut name = SmallVec::<[u8; 64]>::new();
        if !braced {
            if !is_variable_byte(first as u8, true) {
                token.push(b'$');
                self.push_back(first);
                return Ok(());
            }
            name.push(first as u8);
        }
        loop {
            let character = self.read_continued_character();
            if braced && character == CLOSE_BRACE {
                break;
            }
            if character == EOF || !is_variable_byte(character as u8, false) {
                if !braced {
                    self.push_back(character);
                    break;
                }
                self.record_error(|message| message.bytes(b"invalid environment variable"));
                return Err(RejectedToken);
            }
            if name.len() == NAME_LIMIT {
                self.record_error(|message| message.bytes(b"environment variable is too long"));
                return Err(RejectedToken);
            }
            name.push(character as u8);
        }
        let value = {
            let state = self
                .input
                .core();
            let environment = state
                .global_environment()
                .borrow();
            environment
                .find(&name)
                .and_then(|entry| entry.value())
        };
        if let Some(value) = value {
            crate::log_debug!("yylex_token_variable: {} -> {}", LogBytes(&name), LogBytes(&value));
            token.extend_from_slice(&value);
        }
        Ok(())
    }

    /// A `~` or `~user` at the start of a word: the home directory is
    /// appended to `token`. `~` alone takes `HOME` from the global
    /// environment, then the password entry.
    fn read_home(&mut self, token: &mut Vec<u8>) -> Result<(), RejectedToken> {
        let mut name = SmallVec::<[u8; 64]>::new();
        loop {
            let character = self.read_continued_character();
            if character == EOF || is_delimiter(b"/ \t\n\"'", character) {
                self.push_back(character);
                break;
            }
            if name.len() == NAME_LIMIT {
                self.record_error(|message| message.bytes(b"user name is too long"));
                return Err(RejectedToken);
            }
            name.push(character as u8);
        }
        let home = if name.is_empty() {
            let core = self
                .input
                .core();
            let environment = core
                .global_environment()
                .borrow();
            environment
                .find(b"HOME")
                .and_then(|entry| entry.value())
        } else {
            None
        };
        let home = match home {
            Some(home) if !home.is_empty() => home,
            _ => {
                let home = if name.is_empty() {
                    account::user_home(nix::unistd::getuid())
                } else {
                    account::user_home_by_name(&name)
                };
                let Some(home) = home else { return Err(RejectedToken) };
                home
            }
        };
        crate::log_debug!("yylex_token_tilde: ~{} -> {}", LogBytes(&name), LogBytes(&home));
        token.extend_from_slice(&home);
        Ok(())
    }

    /// One word starting with `first`, with its quotes removed and its
    /// escapes, `~` and `$` expanded. An unquoted blank, newline, `;` or `}`
    /// ends it; inside quotes a newline is kept and a following comment line
    /// is skipped.
    fn read_word(&mut self, first: i32) -> Result<BString, RejectedToken> {
        let mut token = Vec::new();
        let mut state = QuoteState::None;
        // The state when the last character was taken: `~` expands only at
        // the start of the word or of a quoted part.
        let mut last = QuoteState::Start;
        let mut character = first;
        loop {
            if character == EOF {
                crate::log_debug!("yylex_token: end at EOF");
                break;
            }
            if state == QuoteState::None && character == CARRIAGE_RETURN {
                character = self.read_continued_character();
                if character != NEWLINE {
                    self.push_back(character);
                    character = CARRIAGE_RETURN;
                }
            }
            if character == NEWLINE {
                if state == QuoteState::None {
                    crate::log_debug!("yylex_token: end at EOL");
                    break;
                }
                self.input
                    .line += 1;
            }
            if state == QuoteState::None && (character == SPACE || character == TAB) {
                crate::log_debug!("yylex_token: end at WS");
                break;
            }
            if state == QuoteState::None && (character == SEMICOLON || character == CLOSE_BRACE) {
                crate::log_debug!("yylex_token: end at {}", LogBytes(&[character as u8]));
                break;
            }
            if character == NEWLINE {
                // A newline inside quotes: keep it, then skip the next line's
                // indent and, if it is a comment rather than a format, the line.
                token.push(b'\n');
                loop {
                    character = self.read_continued_character();
                    if character != SPACE && character != TAB {
                        break;
                    }
                }
                if character != HASH {
                    continue;
                }
                character = self.read_continued_character();
                if is_delimiter(b",#{}:", character) {
                    self.push_back(character);
                    character = HASH;
                } else {
                    loop {
                        character = self.read_continued_character();
                        if character == NEWLINE || character == EOF {
                            break;
                        }
                    }
                }
                continue;
            }
            'next: {
                let unquoted_or_double = state != QuoteState::SingleQuotes;
                if character == BACKSLASH && unquoted_or_double {
                    self.read_escape(&mut token)?;
                } else if character == b'~' as i32 && last != state && unquoted_or_double {
                    self.read_home(&mut token)?;
                } else if character == b'$' as i32 && unquoted_or_double {
                    self.read_variable(&mut token)?;
                } else {
                    // A quote that opens or closes is dropped, and does not
                    // count as the last character taken.
                    let toggled = match (character as u8, state) {
                        (b'\'', QuoteState::None) => Some(QuoteState::SingleQuotes),
                        (b'\'', QuoteState::SingleQuotes) => Some(QuoteState::None),
                        (b'"', QuoteState::None) => Some(QuoteState::DoubleQuotes),
                        (b'"', QuoteState::DoubleQuotes) => Some(QuoteState::None),
                        _ => None,
                    };
                    if let Some(toggled) = toggled {
                        state = toggled;
                        break 'next;
                    }
                    token.push(character as u8);
                }
                last = state;
            }
            character = self.read_continued_character();
        }
        self.push_back(character);
        let token = token_from_bytes(token);
        crate::log_debug!("yylex_token: {}", LogBytes(&token));
        Ok(token)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod account_homes {
        use super::*;

        /// Given a real named account, when tilde expands, then its directory ignores HOME and keeps NSS bytes.
        #[test]
        fn named_home_matches_the_password_database() {
            // Given
            let output = std::process::Command::new("/usr/bin/timeout")
                .args(["2", "/usr/bin/getent", "passwd", "0"])
                .output()
                .expect("password database oracle starts");
            assert!(
                output
                    .status
                    .success(),
                "{output:?}"
            );
            let fields: Vec<_> = output
                .stdout
                .split(|byte| *byte == b':')
                .collect();
            let core = crate::app::core::test_core();
            core.global_environment()
                .borrow_mut()
                .set(b"HOME", b"/not-the-account-home", false);
            let source = [b"send-keys ~".as_slice(), fields[0], b"/suffix"].concat();
            // When
            let list =
                CmdList::parse(&core, &source, None).unwrap_or_else(|error| panic!("{:?}", error.message()));
            // Then
            let expected = [fields[5], b"/suffix"].concat();
            assert_eq!(
                list.commands()[0]
                    .args()
                    .string(0)
                    .expect("expanded argument"),
                expected.as_slice()
            );
        }

        /// Given absent or non-UTF-8 account names, when tilde expands, then both are rejected as syntax errors.
        #[test]
        fn unknown_raw_names_are_rejected() {
            // Given
            for source in [b"send-keys ~soma-no-such-account-libc-str/x".as_slice(), b"send-keys ~\xfe/x"] {
                // When / Then
                assert_eq!(parse_error(source, None, 0), b"syntax error", "{source:?}");
            }
        }
    }

    mod input_contract {
        use super::*;

        /// Given a named parse input, when parsing fails, then source bytes survive and one-group is written back.
        #[test]
        fn errors_keep_owned_source_and_write_back_flags() {
            // Given
            let core = crate::app::core::test_core();
            let mut input = CommandParseInput {
                flags: CMD_PARSE_NOALIAS,
                file: Some(BString::from(b"raw\xff\0hidden")),
                line: 17,
                ..Default::default()
            };

            // When
            let Err(error) = CmdList::parse(&core, b"}", Some(&mut input)) else {
                panic!("invalid command parsed successfully");
            };

            // Then
            assert_eq!(
                error
                    .message()
                    .to_bytes(),
                b"raw\xff:17: syntax error"
            );
            assert_eq!(input.flags, CMD_PARSE_NOALIAS | CMD_PARSE_ONEGROUP);
            assert_eq!(input.line, 17);
            assert_eq!(
                input
                    .file
                    .as_ref()
                    .map(|file| file.as_slice()),
                Some(b"raw\xff\0hidden".as_slice())
            );
        }
    }

    fn parse_error(source: &[u8], file: Option<&[u8]>, line: u32) -> Vec<u8> {
        let core = crate::app::core::test_core();
        let mut pi = CommandParseInput {
            file: file.map(BString::from),
            line,
            ..CommandParseInput::default()
        };
        let Err(error) = CmdList::parse(&core, source, Some(&mut pi)) else {
            panic!("parser did not fail");
        };
        error
            .message()
            .to_bytes()
            .to_vec()
    }

    #[test]
    fn first_error_is_kept_and_later_errors_are_ignored() {
        let core = crate::app::core::test_core();
        let input = CommandParseInput {
            line: 4,
            ..CommandParseInput::default()
        };
        let source = ParseSource::Buffer {
            bytes: b"",
            offset: 0,
        };
        let mut parser_input = ParserInput::new(&core, &input);
        let mut context = ParseContext::new(source, &mut parser_input);

        context.record_error(|message| {
            message.bytes(b"invalid octal escape");
        });
        context.record_error(|message| {
            message.bytes(b"syntax error");
        });

        let error = context
            .error
            .expect("the first error is recorded");
        assert_eq!(
            error
                .message()
                .to_bytes(),
            b"invalid octal escape"
        );
    }

    #[test]
    fn first_lexer_error_wins_over_the_later_syntax_error() {
        assert_eq!(parse_error(br"\400", None, 0), b"invalid octal escape");
    }

    #[test]
    fn missing_file_omits_the_location_prefix() {
        assert_eq!(parse_error(b"}", None, 99), b"syntax error");
    }

    #[test]
    fn location_prefix_keeps_raw_file_bytes() {
        let file = b"caf\xe9.conf\0";
        assert_eq!(parse_error(b"}", Some(file), 17), b"caf\xe9.conf:17: syntax error");
    }

    #[test]
    fn unicode_escape_narrows_the_type_character() {
        assert_eq!(parse_error(br"\uGGGG", None, 0), b"invalid \\u argument");
        assert_eq!(parse_error(br"\UGGGGGGGG", None, 0), b"invalid \\U argument");
    }

    #[test]
    fn located_error_ends_the_file_name_at_embedded_nul() {
        let file = b"head\0tail.conf\0";
        let error = cmd_parse_get_error(Some(file), u32::MAX, |message| {
            message.bytes(b"syntax error");
        });
        assert_eq!(
            error
                .message()
                .to_bytes(),
            b"head:4294967295: syntax error"
        );
    }

    #[test]
    fn diagnostic_ends_at_an_embedded_nul() {
        let error = cmd_parse_get_error(None, 0, |message| {
            message.bytes(b"bad\0hidden");
        });
        assert_eq!(
            error
                .message()
                .to_bytes(),
            b"bad"
        );
    }

    /// [`FileInput`] keeps the `getc`/`ungetc` behaviour the lexer relied on.
    /// These cases come from a differential run against glibc's `FILE`.
    mod file_input {
        use super::*;
        use std::path::{Path, PathBuf};

        #[derive(Clone, Copy, Debug)]
        enum Step {
            Read,
            PushBack(i32),
        }

        fn scratch_file(case: &str, contents: &[u8]) -> PathBuf {
            let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("_ref/tmp")
                .join(format!("cmd-parse-file-input-{case}-{}", std::process::id()));
            std::fs::create_dir_all(&directory).expect("failed to create scratch directory");
            let path = directory.join("input.conf");
            std::fs::write(&path, contents).expect("failed to write scratch file");
            path
        }

        /// What each read returned.
        fn reads(path: &Path, steps: &[Step]) -> Vec<i32> {
            let mut input = FileInput::new(File::open(path).expect("failed to open scratch file"));
            let mut reads = Vec::new();
            for step in steps {
                match *step {
                    Step::Read => reads.push(input.next_character()),
                    Step::PushBack(character) => input.push_back(character),
                }
            }
            reads
        }

        fn remove_scratch(path: &Path) {
            std::fs::remove_dir_all(
                path.parent()
                    .expect("scratch directory"),
            )
            .expect("failed to clean scratch directory");
        }

        /// Every byte is a character of its own, 0xff included; a buffer's
        /// signed `char` turned that one into `EOF`.
        #[test]
        fn bytes_read_as_unsigned_characters() {
            let path = scratch_file("unsigned", b"\xff\x80a\0\r\n");
            assert_eq!(reads(&path, &[Step::Read; 7]), [0xff, 0x80, 0x61, 0, 0x0d, 0x0a, EOF]);
            remove_scratch(&path);
        }

        /// Pushed-back characters come out last in first out, even ones the file
        /// never held there; only their low byte is kept, and `EOF` is ignored.
        #[test]
        fn push_back_is_a_stack_of_low_bytes() {
            let path = scratch_file("push-back", b"ab");
            let steps = [
                Step::Read,
                Step::PushBack(EOF),
                Step::PushBack(b'x'.into()),
                Step::PushBack(0x1ff),
                Step::PushBack(-5),
                Step::Read,
                Step::Read,
                Step::Read,
                Step::Read,
                Step::Read,
            ];
            assert_eq!(reads(&path, &steps), [b'a'.into(), 0xfb, 0xff, b'x'.into(), b'b'.into(), EOF]);
            remove_scratch(&path);
        }

        /// End of file stays until a character is pushed back past it.
        #[test]
        fn end_of_file_sticks_until_a_push_back() {
            let path = scratch_file("end", b"a");
            let steps =
                [Step::Read, Step::Read, Step::Read, Step::PushBack(b'z'.into()), Step::Read, Step::Read];
            assert_eq!(reads(&path, &steps), [b'a'.into(), EOF, EOF, b'z'.into(), EOF]);
            remove_scratch(&path);
        }

        /// A read error reads as `EOF`, the way `getc` reported it.
        #[test]
        fn a_read_error_reads_as_end_of_file() {
            let path = scratch_file("directory", b"");
            let directory = path
                .parent()
                .expect("scratch directory");
            let steps = [Step::Read, Step::PushBack(b'q'.into()), Step::Read, Step::Read];
            assert_eq!(reads(directory, &steps), [EOF, b'q'.into(), EOF]);
            remove_scratch(&path);
        }

        /// Reads past the reader's first block, so refills keep every byte.
        #[test]
        fn long_files_read_in_order() {
            let contents: Vec<u8> = (0..=255)
                .cycle()
                .take(20000)
                .collect();
            let path = scratch_file("long", &contents);
            let mut expected: Vec<i32> = contents
                .iter()
                .copied()
                .map(Into::into)
                .collect();
            expected.push(EOF);
            assert_eq!(reads(&path, &vec![Step::Read; contents.len() + 1]), expected);
            remove_scratch(&path);
        }
    }

    /// The lexer's ASCII classes and hex reading, which replaced libc's
    /// `ctype` table and `sscanf`. These cases come from a differential run
    /// against glibc in the C and UTF-8 locales.
    mod lexer_character_classes {
        use super::*;

        #[test]
        fn variable_names_are_ascii_letters_digits_and_underscores() {
            for byte in *b"Az_" {
                assert!(is_variable_byte(byte, true), "{byte:#x}");
            }
            assert!(!is_variable_byte(b'7', true));
            assert!(is_variable_byte(b'7', false));
            for byte in [b'=', b'-', b'.', b'$', 0x80, 0xe9, 0xff] {
                assert!(!is_variable_byte(byte, false), "{byte:#x}");
            }
            assert!(is_assignment(b"A_1=x"));
            for word in [&b"1A=x"[..], b"=x", b"A-B=x", b"caf\xe9=x", b"NAME"] {
                assert!(!is_assignment(word), "{}", word.escape_ascii());
            }
        }

        /// The digits after `\u` or `\U`, read by the lexer; `Err` when it
        /// rejects them.
        fn unicode_escape(core: &CoreState, source: &[u8]) -> Result<Vec<u8>, Vec<u8>> {
            let input = CommandParseInput::default();
            let source = ParseSource::Buffer {
                bytes: source,
                offset: 0,
            };
            let mut parser_input = ParserInput::new(core, &input);
            let mut context = ParseContext::new(source, &mut parser_input);
            let mut token = Vec::new();
            match context.read_escape(&mut token) {
                Ok(()) => Ok(token),
                Err(RejectedToken) => Err(context
                    .error
                    .map(|error| {
                        error
                            .message()
                            .to_bytes()
                            .to_vec()
                    })
                    .unwrap_or_default()),
            }
        }

        /// Given a UTF-8 role locale, Unicode escapes keep glibc's extended encodings and invalid arguments.
        #[test]
        fn unicode_escapes_keep_locale_encoding_beyond_unicode() {
            // Given
            let _ctype = crate::terminal::utf8::tests::utf8_ctype();
            let cases: &[(&[u8], &[u8])] = &[
                (b"u0000", b"\0"),
                (b"u00e9", b"\xc3\xa9"),
                (b"u0301", b"\xcc\x81"),
                (b"u4e16", b"\xe4\xb8\x96"),
                (b"U0001F600", b"\xf0\x9f\x98\x80"),
                (b"U0010FFFF", b"\xf4\x8f\xbf\xbf"),
                (b"U00110000", b"\xf4\x90\x80\x80"),
                (b"U00200000", b"\xf8\x88\x80\x80\x80"),
                (b"U04000000", b"\xfc\x84\x80\x80\x80\x80"),
                (b"U7FFFFFFF", b"\xfd\xbf\xbf\xbf\xbf\xbf"),
            ];
            for &(source, expected) in cases {
                // When / Then
                assert_eq!(unicode_escape(_ctype.core(), source), Ok(expected.to_vec()), "{source:?}");
            }
            for source in [b"uD800".as_slice(), b"uDFFF", b"U0000D800", b"U80000000", b"UFFFFFFFF"] {
                // When / Then
                let kind = source[0];
                let expected = [b"invalid \\".as_slice(), &[kind], b" argument"].concat();
                assert_eq!(unicode_escape(_ctype.core(), source), Err(expected), "{source:?}");
                assert_eq!(unicode_escape(_ctype.core(), b"u0041"), Ok(b"A".to_vec()), "after {source:?}");
            }
        }

        #[test]
        fn unicode_escapes_take_hex_digits_in_either_case() {
            let core = crate::app::core::test_core();
            assert_eq!(unicode_escape(&core, b"u0041"), Ok(b"A".to_vec()));
            assert_eq!(unicode_escape(&core, b"u004a"), Ok(b"J".to_vec()));
            assert_eq!(unicode_escape(&core, b"U0000004B"), Ok(b"K".to_vec()));
            assert_eq!(unicode_escape(&core, b"u004G"), Err(b"invalid \\u argument".to_vec()));
            assert_eq!(unicode_escape(&core, b"U0000\xe941"), Err(b"invalid \\U argument".to_vec()));
            // A newline or the end of input rejects the word silently.
            assert_eq!(unicode_escape(&core, b"u00\n1"), Err(Vec::new()));
            assert_eq!(unicode_escape(&core, b"u00"), Err(Vec::new()));
        }
    }

    /// Parser behaviour pinned across the change of the parser's semantic
    /// values, syntax tree and state.
    ///
    /// Every source goes through the string, buffer and file entry points and
    /// through the buffer again with `CMD_PARSE_PARSEONLY | CMD_PARSE_NOALIAS`;
    /// argvs go through `cmd_parse_from_arguments`. Each result is written
    /// down (the error, or the list printed plainly and escaped with every
    /// command's source line), followed by the global environment the parse
    /// left. Each case starts from the same environment and alias set. The
    /// transcript is long, so only its hash is kept; a mismatch prints it.
    mod snapshot {
        use std::ffi::CStr;
        use std::fmt::Write as _;
        use std::path::{Path, PathBuf};

        use super::*;
        use crate::app::server::tests::message::global_options_guard;
        use crate::command::cmd::CMD_LIST_PRINT_ESCAPED;
        use crate::config::options::{OPTIONS_TABLE, OptionStore};
        use crate::environment::Environment;

        /// Recorded from the union/TAILQ parser with its global state.
        const SNAPSHOT_HASH: u64 = 18_000_823_724_087_814_064;

        const SOURCES: &[&[u8]] = &[
            b"",
            b"send-keys hi",
            b"  \t send-keys   spaced\t args  ",
            b"send-keys 'single $FOO \\n' \"double $FOO \\t\" mixed'a'\"b\"c",
            b"send-keys \\a\\b\\e\\f\\s\\v\\r\\n\\t\\\\ \\x \\101 \\0101 \\377",
            b"send-keys \\400",
            b"send-keys \\08",
            b"send-keys \\u0041 \\U00000042",
            b"send-keys \\u00e9",
            b"send-keys \\U0001F600",
            b"send-keys \\uZZZZ",
            b"send-keys \\u12",
            b"send-keys \\U1234567",
            b"send-keys trailing\\",
            b"send-keys ~ ~/x a~ '~' \"~\" x\"~\"",
            b"send-keys ~nosuchuser-b5t4/x",
            b"send-keys $FOO ${FOO} \"$FOO\" '$FOO' $NOPE ${NOPE} $EMPTY. $1 $ a$ $-",
            b"send-keys ${FOO",
            b"send-keys ${F-O}",
            b"send-keys $FOO_BAR ${FOO}_x $FOO-x",
            b"# only a comment",
            b"send-keys a # trailing comment\n# comment \\\ncontinued\nsend-keys b",
            b"send-keys a \\\n  continued\nsend-keys b",
            b"send-keys a\r\nsend-keys b\rc",
            b"send-keys \"a\n  # skipped comment\n  b\" 'c\n  #{d}'",
            b"send-keys a ; send-keys b ; ; list-keys ;",
            b"send-keys a\\; b \\; c ;send-keys d;list-keys",
            b";",
            b"send-keys a ;; list-keys",
            b"bind-key x { send-keys a ; send-keys b }",
            b"bind-key x { send-keys a\n send-keys b\n}",
            b"bind-key x { bind-key y { send-keys deep ; list-keys } ; list-keys }",
            b"bind-key x {\n}",
            b"bind-key x {}",
            b"if-shell -F 1 { send-keys yes } { send-keys no }",
            b"%if 1\nsend-keys yes\n%endif",
            b"%if 0\nsend-keys no\n%endif\nsend-keys after",
            b"%if 0\nsend-keys a\n%elif 1\nsend-keys b\n%elif 1\nsend-keys c\n%else\nsend-keys d\n%endif",
            b"%if 0\nsend-keys a\n%elif 0\nsend-keys b\n%else\nsend-keys c\n%endif",
            b"%if 1\nsend-keys a\n%elif 1\nsend-keys b\n%else\nsend-keys c\n%endif",
            b"%if 1\n%if 0\nsend-keys a\n%else\nsend-keys b\n%endif\nsend-keys c\n%endif",
            b"%if 0\n%if 1\nNESTED=yes\n%endif\n%endif",
            b"%if 1\n%if 0\n%endif\nOUTER=yes\n%endif",
            b"%if 1\n%if 0\n\n%endif\nOUTER=yes\n%endif",
            b"%if #{==:a,a}\nsend-keys fmt\n%endif",
            b"%if \"#{!=:a,a}\"\nsend-keys fmt\n%else\nsend-keys other\n%endif",
            b"%if #{==:#{FOO},}\nsend-keys nested-braces\n%endif",
            b"%if 1 send-keys inline %endif",
            b"%if 0 send-keys a %elif 1 send-keys b %else send-keys c %endif",
            b"%if 0 send-keys a %elif 0 send-keys b %endif",
            b"send-keys x ; %if 1 send-keys y %endif",
            b"bind-key x { %if 0\nsend-keys a\n%else\nsend-keys b\n%endif\n}",
            b"FOO=changed\nNEW=value\nsend-keys $NEW",
            b"%hidden SECRET=hidden-value",
            b"%hidden NOTASSIGN",
            b"A=1 send-keys $A",
            b"1A=x",
            b"=x",
            b"A-B=x",
            b"send-keys X=1",
            b"%if 0\nSKIPPED=1\n%hidden SKIPPEDH=1\n%endif",
            b"multi",
            b"multi ; list-keys",
            b"dm hello world",
            b"bad",
            b"none",
            b"none extra",
            b"nest",
            b"send-keys \"unterminated",
            b"send-keys 'unterminated",
            b"send-keys { send-keys a",
            b"}",
            b"send-keys a }",
            b"{ send-keys a }",
            b"%if 1\nsend-keys a",
            b"%else",
            b"%endif",
            b"%elif 1",
            b"%bogus",
            b"%if",
            b"%if #{unterminated\nsend-keys a\n%endif",
            b"%42 x",
            b"send-keys a\n}\nsend-keys b",
            b"send-keys a\xffb",
            b"send-keys a\x00b ; list-keys",
            b"send-keys caf\xe9",
            b"unknown-command",
            b"send-keys -Q",
        ];

        /// Sources too long to write out: variable, name and nesting limits.
        fn generated_sources() -> Vec<Vec<u8>> {
            let repeat = |bytes: &[u8], count: usize| bytes.repeat(count);
            vec![
                // The limit covers the whole `NAME=value` word.
                [b"LONG=".as_slice(), &repeat(b"x", 16379)].concat(),
                [b"LONG=".as_slice(), &repeat(b"x", 16380)].concat(),
                [b"%hidden LONG=".as_slice(), &repeat(b"x", 16380)].concat(),
                [b"send-keys ${".as_slice(), &repeat(b"x", 1100), b"}"].concat(),
                [b"send-keys $".as_slice(), &repeat(b"x", 1022)].concat(),
                [b"send-keys $".as_slice(), &repeat(b"x", 1023)].concat(),
                [b"send-keys ~".as_slice(), &repeat(b"x", 1100)].concat(),
                // Past the initial parser stack, then past its limit.
                [repeat(b"bind-key x { ", 300), b"send-keys".to_vec(), repeat(b" }", 300)].concat(),
                [repeat(b"bind-key x { ", 4000), b"send-keys".to_vec(), repeat(b" }", 4000)].concat(),
            ]
        }

        enum Word {
            Text(&'static [u8]),
            Commands(&'static CStr),
        }
        use Word::{Commands, Text};

        const ARGVS: &[&[Word]] = &[
            &[],
            &[Text(b"send-keys"), Text(b"a;"), Text(b"list-keys")],
            &[Text(b"send-keys"), Text(b"a\\;"), Text(b"b")],
            &[Text(b"send-keys"), Text(b";"), Text(b";"), Text(b"list-keys")],
            &[Text(b";")],
            &[Text(b"")],
            &[Text(b"send-keys"), Text(b"caf\xe9"), Text(b"x\xff;")],
            &[Text(b"multi"), Text(b"extra")],
            &[Commands(c"send-keys in-block"), Text(b"x")],
            &[
                Text(b"bind-key"),
                Text(b"x"),
                Commands(c"send-keys '%1' ; list-keys"),
                Text(b";"),
                Text(b"list-keys"),
            ],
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

        fn shown(bytes: &[u8]) -> String {
            bytes
                .escape_ascii()
                .to_string()
        }

        /// Server options holding the default `command-alias` plus aliases
        /// that expand to several commands, add arguments, fail to parse,
        /// expand to nothing and nest another alias in a block.
        fn alias_options(core: &CoreState, options: &mut OptionStore) {
            let table = OPTIONS_TABLE
                .iter()
                .find(|entry| entry.name == "command-alias")
                .expect("command-alias is in the options table");
            let aliases = options.set_default(core, table);
            let added: [(&CStr, &CStr); 5] = [
                (c"100", c"multi=send-keys m1 ; send-keys m2"),
                (c"101", c"dm=send-keys -X"),
                (c"102", c"bad=send-keys {"),
                (c"103", c"none="),
                (c"104", c"nest=bind-key x { multi }"),
            ];
            for (index, alias) in added {
                aliases
                    .array_set(core, index.to_bytes(), alias.to_bytes(), false)
                    .expect("the test alias is accepted");
            }
        }

        /// The environment every case starts from. The borrow ends before parsing.
        fn prepare_environment(core: &CoreState) {
            let mut environment = core
                .global_environment()
                .borrow_mut();
            *environment = Environment::default();
            environment.set(b"HOME", b"/home/tester", false);
            environment.set(b"FOO", b"bar", false);
            environment.set(b"EMPTY", b"", false);
        }

        fn record_environment(core: &CoreState, out: &mut String) {
            let environment = core
                .global_environment()
                .borrow();
            let mut line = String::from(" environment:");
            for entry in environment.entries() {
                let value = match entry.value() {
                    Some(value) => shown(&value),
                    None => "(cleared)".to_owned(),
                };
                let hidden = if entry.is_hidden() { " hidden" } else { "" };
                write!(line, " {}={value}{hidden}", shown(entry.name())).unwrap();
            }
            writeln!(out, "{line}").unwrap();
        }

        fn record_result(out: &mut String, result: Result<Rc<CmdList>, ParseError>) {
            let list = match result {
                Ok(list) => list,
                Err(error) => {
                    writeln!(
                        out,
                        " error: {}",
                        shown(
                            error
                                .message()
                                .to_bytes()
                        )
                    )
                    .unwrap();
                    return;
                }
            };
            writeln!(out, " list: {}", shown(&list.print(0))).unwrap();
            writeln!(out, " escaped: {}", shown(&list.print(CMD_LIST_PRINT_ESCAPED))).unwrap();
            for command in list.commands() {
                let file = command
                    .file()
                    .map_or_else(|| "(null)".to_owned(), |file| shown(file));
                writeln!(out, "  command at {file}:{}", command.line()).unwrap();
            }
        }

        fn scratch_file() -> PathBuf {
            let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("_ref/tmp")
                .join(format!("cmd-parse-snapshot-{}", std::process::id()));
            std::fs::create_dir_all(&directory).expect("failed to create scratch directory");
            directory.join("input.conf")
        }

        /// Runs one parse against a fresh environment and records it.
        fn record_case(
            core: &CoreState,
            out: &mut String,
            label: &str,
            parse: impl FnOnce() -> Result<Rc<CmdList>, ParseError>,
        ) {
            prepare_environment(core);
            writeln!(out, "{label}").unwrap();
            record_result(out, parse());
            record_environment(core, out);
            *core
                .global_environment()
                .borrow_mut() = Environment::default();
        }

        fn input(flags: i32, file: Option<&CStr>, line: u32) -> CommandParseInput {
            CommandParseInput {
                flags,
                file: file.map(|file| BString::from(file.to_bytes())),
                line,
                ..CommandParseInput::default()
            }
        }

        fn record_source(core: &CoreState, out: &mut String, source: &[u8], scratch: &Path) {
            let text = shown(source);
            record_case(core, out, &format!("string {text}"), || {
                let mut pi = input(0, None, 0);
                CmdList::parse(core, source, Some(&mut pi))
            });
            record_case(core, out, &format!("buffer {text}"), || {
                let mut pi = input(0, Some(c"b.conf"), 10);
                cmd_parse_from_buffer(core, source, &mut pi)
            });
            record_case(core, out, &format!("parse-only buffer {text}"), || {
                let mut pi = input(CMD_PARSE_PARSEONLY | CMD_PARSE_NOALIAS, None, 5);
                cmd_parse_from_buffer(core, source, &mut pi)
            });
            std::fs::write(scratch, source).expect("failed to write scratch file");
            record_case(core, out, &format!("file {text}"), || {
                let mut pi = input(0, Some(c"f.conf"), 0);
                let file = File::open(scratch).expect("failed to open scratch file");
                cmd_parse_from_file(core, file, &mut pi)
            });
        }

        fn record_argv(core: &CoreState, out: &mut String, argv: &[Word]) {
            let mut words = Vec::new();
            let mut values = Vec::new();
            for word in argv {
                match word {
                    Text(bytes) => {
                        words.push(shown(bytes));
                        values.push(ArgValue::String(BString::from(*bytes)));
                    }
                    Commands(source) => {
                        words.push(format!(
                            "{{ {} }}",
                            source
                                .to_str()
                                .unwrap()
                        ));
                        let Ok(list) = CmdList::parse(core, source.to_bytes(), None) else {
                            panic!("the block parses");
                        };
                        values.push(ArgValue::from(list));
                    }
                }
            }
            record_case(core, out, &format!("argv {words:?}"), || {
                let mut pi = input(0, Some(c"a.conf"), 3);
                cmd_parse_from_arguments(core, &values, Some(&mut pi))
            });
        }

        /// A queueing result as the transcript first recorded it: the C
        /// status number (0 error, 1 success) and the error text.
        fn queueing_outcome(result: Result<(), ParseError>) -> String {
            match result {
                Ok(()) => "1 (null)".to_owned(),
                Err(error) => format!(
                    "0 {}",
                    shown(
                        error
                            .message()
                            .to_bytes()
                    )
                ),
            }
        }

        /// Parsing and the production queueing entry point report the same diagnostics.
        fn record_queueing_errors(core: &CoreState, out: &mut String) {
            let result = cmd_parse_and_append(core, b"send-keys {", None, None, None);
            writeln!(out, "append: {}", queueing_outcome(result)).unwrap();
            // Keep the original transcript labels for byte-for-byte diagnostic comparison.
            let result = CmdList::parse(core, b"}", None).map(|_| ());
            writeln!(out, "insert: {}", queueing_outcome(result)).unwrap();
            // Recorded when the error could be dropped with a null out-parameter.
            let result = CmdList::parse(core, b"'", None);
            writeln!(out, "insert without error: {}", u8::from(result.is_ok())).unwrap();
        }

        fn transcript() -> String {
            let _options_guard = global_options_guard();
            let core = crate::app::core::test_core();
            let mut out = String::new();
            let scratch = scratch_file();
            {
                let mut options = core
                    .global_options()
                    .borrow_mut();
                alias_options(&core, &mut options);
            }
            for source in SOURCES {
                record_source(&core, &mut out, source, &scratch);
            }
            for source in generated_sources() {
                record_source(&core, &mut out, &source, &scratch);
            }
            for argv in ARGVS {
                record_argv(&core, &mut out, argv);
            }
            record_queueing_errors(&core, &mut out);
            std::fs::remove_dir_all(
                scratch
                    .parent()
                    .expect("scratch directory"),
            )
            .expect("failed to clean scratch directory");
            out
        }

        #[test]
        fn parses_match_the_recorded_transcript() {
            let transcript = transcript();
            if let Some(path) = std::env::var_os("SOMA_CMD_PARSE_TRANSCRIPT") {
                std::fs::write(path, &transcript).expect("failed to save the transcript");
            }
            assert_eq!(digest(transcript.as_bytes()), SNAPSHOT_HASH, "parser transcript changed:\n{transcript}");
        }
    }
}
