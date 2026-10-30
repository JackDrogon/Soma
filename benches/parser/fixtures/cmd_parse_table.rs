use crate::command::queue::queues::CommandQueues;
use crate::command::table::cmd_get_alias;
use crate::command::target::FindFlags;
pub use crate::command::target::FindState;
use crate::command::test_support::CommandFixture as CoreState;
use crate::format::{FormatFlags, FormatTag, FormatTree, format_true};
use crate::kernel::error::{CommandError, Error, Message};
use crate::kernel::model_key::ClientKey;
use crate::kernel::queue_item::QueueItemId;
use crate::language::ArgValue;
use crate::language::{CmdList, CmdListPrint, Command};
use crate::platform::account;
use crate::platform::log::LogBytes;
use crate::queue::{QueueState, cmdq_get_command};
use crate::text::c_string_bytes;
use crate::text::utf8::Utf8Char;
use std::collections::VecDeque;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::mem;
use std::rc::Rc;

use bstr::BString;
use smallvec::SmallVec;

/// Status-line parse diagnostics capitalize only the first ASCII byte, as tmux did.
pub(crate) fn capitalized_message(error: &Error) -> Vec<u8> {
    let mut message = error.message();
    if let Some(first) = message.first_mut() {
        first.make_ascii_uppercase();
    }
    message
}

pub(crate) use crate::command::parser::CommandParseInput;
pub(crate) use crate::language::CmdParseFlags;

#[path = "../table.rs"]
pub(crate) mod benchmark;

/// Borrowed parser context over owned source bytes and registry keys.
/// Only flags and the source line are written back to that public input.
struct ParserInput<'a> {
    flags: CmdParseFlags,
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
            queue_item: input.item,
            client: input.client,
            target: input.target,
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

    /// The next byte, or end of input, with `getc`'s read-error behaviour.
    fn next_character(&mut self) -> Option<u8> {
        if let Some(byte) = self
            .pushed_back
            .pop()
        {
            return Some(byte);
        }
        if self.at_end {
            return None;
        }
        match self
            .reader
            .fill_buf()
        {
            Ok([]) => {
                self.at_end = true;
                None
            }
            Ok([byte, ..]) => {
                let byte = *byte;
                self.reader
                    .consume(1);
                Some(byte)
            }
            Err(_) => None,
        }
    }

    /// Returns a byte to the input; end of input is not pushed back.
    fn push_back(&mut self, character: Option<u8>) {
        let Some(byte) = character else { return };
        self.pushed_back
            .push(byte);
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
    error: Option<Error>,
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

/// A grammar symbol number of the generated LALR tables.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct YySymbolKind(pub i32);
impl YySymbolKind {
    pub const YYSYMBOL_YYEOF: Self = Self(0);
    pub const YYSYMBOL_YYERROR: Self = Self(1);
    pub const YYSYMBOL_YYUNDEF: Self = Self(2);
}
const MAX_ENVIRONMENT_LEN: usize = 16384;
pub const YYEMPTY: i32 = -2;
pub const YYEOF: i32 = 0;
pub const YYERROR: i32 = 256;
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
/// Both lexer and command failures carry the source location without rendering their cause.
fn cmd_parse_get_error(file: Option<&[u8]>, line: u32, cause: Error) -> Error {
    let Some(file) = file else {
        return cause;
    };
    CommandError::SyntaxAt {
        file: BString::from(c_string_bytes(file)),
        line,
        cause: Box::new(cause),
    }
    .into()
}

/// Prints each source line's commands to its queue item when verbose parsing is enabled.
impl ParserInput<'_> {
    fn print_commands(&self, list: &CmdList) {
        let Some(item) = self.queue_item else {
            return;
        };
        if (self.flags & CmdParseFlags::VERBOSE).is_empty() {
            return;
        }
        let printed = list.print(CmdListPrint::empty());
        crate::command::test_support::queues::print_item(
            self.core()
                .command_borrow(),
            item,
            |message| {
                if let Some(file) = self.file {
                    message.bytes(file);
                    message.bytes(b":");
                }
                write!(message, "{}: ", self.line);
                message.bytes(c_string_bytes(&printed));
            },
        );
    }
}
pub const YYFINAL: i32 = 20;
pub const YYLAST: i32 = 104;
pub const YYNTOKENS: i32 = 16;
pub const YYMAXUTOK: i32 = 266;
static YYTRANSLATE: [i8; 267] = [
    0, 2, 2, 2, 2, 2, 2, 2, 2, 2, 12, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2,
    2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 13, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2,
    2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2,
    2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 14, 2, 15, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2,
    2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2,
    2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2,
    2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2,
    2, 2, 2, 2, 2, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11,
];
/// Parses `source` into commands, or gives the first diagnostic.
impl<'a, 'input> ParseContext<'a, 'input> {
    fn parse(
        source: ParseSource<'a>,
        input: &'a mut ParserInput<'input>,
    ) -> crate::kernel::error::Result<Vec<ParseCommand>> {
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
static YYPACT: [i8; 75] = [
    49, 3, 14, -32, 33, 49, 29, 47, 60, -32, 4, -32, 35, -32, -32, -32, -32, -32, -32, -32, -32, 68, -32, 83,
    81, 38, 5, 17, -32, -32, -32, 81, -32, 83, 71, -32, 14, -32, 38, 38, -32, -1, -32, -32, 81, 40, -32, -32,
    76, 86, -32, -1, -32, 32, 58, 38, -32, 84, -32, 81, 81, 88, -32, -32, -32, 32, -32, 79, 62, 81, -32, -32,
    -32, 79, -32,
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
                        LogBytes::new(prefix),
                        LogBytes::new(string)
                    );
                }
                ParseArgument::Commands(block) => {
                    let position = format!(" {command_index}:{argument_index}");
                    cmd_parse_log_commands(block, &[prefix, position.as_bytes()].concat());
                }
                ParseArgument::ParsedCommands(list) => {
                    crate::log_debug!(
                        "{} {command_index}:{argument_index}: {}",
                        LogBytes::new(prefix),
                        LogBytes::new(&list.print(CmdListPrint::empty()))
                    );
                }
            }
        }
    }
}
static YYDEFACT: [i8; 75] = [
    2, 0, 0, 15, 0, 3, 0, 0, 32, 7, 13, 8, 9, 27, 31, 16, 10, 11, 12, 17, 1, 0, 4, 33, 6, 13, 0, 28, 5, 43, 44,
    6, 34, 41, 6, 18, 0, 20, 13, 13, 35, 0, 30, 29, 6, 0, 45, 42, 0, 0, 21, 0, 19, 0, 39, 13, 37, 0, 46, 6, 6,
    0, 23, 36, 40, 0, 47, 6, 25, 6, 38, 22, 26, 6, 24,
];
static YYPGOTO: [i8; 22] =
    [-32, -32, -23, -5, -32, 59, -32, -32, -32, -8, -31, -30, -9, -32, -18, -4, 74, 75, 50, 70, -32, -32];
/// Builds `command` through its alias, if its name has one, into `pr`.
/// The commands `command` expands to as an alias, or `None` when there is no
/// alias to expand.
///
/// The alias is parsed on its own; the command's other words are added to
/// its last command, and aliases are not expanded again inside it.
impl ParseCommand {
    fn expand_alias(&mut self, input: &mut ParserInput<'_>) -> Option<crate::kernel::error::Result<CmdList>> {
        if !(input.flags & CmdParseFlags::NO_ALIAS).is_empty() {
            return None;
        }
        let mux = input
            .core()
            .mux_borrow();
        // A command without a name word builds to nothing.
        let Some(ParseArgument::String(name)) = self
            .arguments
            .first()
        else {
            let clients = input
                .core()
                .client_borrow();
            return Some(Ok(CmdList::new(
                clients
                    .queue()
                    .list_groups(),
                mux.widths(),
            )));
        };
        let globals = mux.globals();
        let aliases = globals
            .global_options()
            .borrow()
            .array_items(b"command-alias");
        let alias_text = cmd_get_alias(aliases, name)?;
        crate::log_debug!(
            "cmd_parse_expand_alias: {} alias {} = {}",
            input.line,
            LogBytes::new(name),
            LogBytes::new(&alias_text)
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
            let clients = input
                .core()
                .client_borrow();
            return Some(Ok(CmdList::new(
                clients
                    .queue()
                    .list_groups(),
                mux.widths(),
            )));
        };
        last.arguments
            .extend(
                self.arguments
                    .drain(1..),
            );
        cmd_parse_log_commands(&commands, b"cmd_parse_expand_alias");
        input.flags |= CmdParseFlags::NO_ALIAS;
        let built = input.build_commands(commands);
        input.flags &= !CmdParseFlags::NO_ALIAS;
        Some(built)
    }
}
static YYDEFGOTO: [i8; 22] = [0, 4, 5, 6, 18, 19, 7, 8, 9, 10, 38, 39, 40, 11, 51, 12, 13, 14, 41, 32, 33, 46];
static YYTABLE: [i8; 105] = [
    21, 34, 25, 48, 49, 35, 26, 37, 44, 2, 55, 35, 36, 37, 15, 3, 24, 25, 27, 25, 61, 26, 2, 16, 17, 50, 45,
    -13, 3, 21, 25, 25, 56, 20, 53, 54, 67, 68, 49, 57, 37, 22, 62, 2, 63, 27, 73, 25, 27, 3, 72, 65, 22, 1, 2,
    58, 70, 23, 71, -13, 3, -6, 21, 21, 74, 36, 1, 2, 21, 36, -14, 27, -13, 3, -6, 1, 2, 35, 36, 37, 28, -13, 3,
    1, 2, 1, 2, 37, 59, -13, 3, -13, 3, 29, 30, 52, 28, 31, 60, 66, 69, 42, 43, 47, 64,
];
static YYCHECK: [i8; 105] = [
    5, 24, 10, 34, 34, 6, 10, 8, 31, 5, 41, 6, 7, 8, 11, 11, 12, 25, 13, 27, 51, 25, 5, 9, 10, 34, 31, 10, 11,
    34, 38, 39, 41, 0, 38, 39, 59, 60, 68, 44, 8, 12, 51, 5, 53, 13, 69, 55, 13, 11, 68, 55, 12, 4, 5, 15, 65,
    10, 67, 10, 11, 12, 67, 68, 73, 7, 4, 5, 73, 7, 10, 13, 10, 11, 12, 4, 5, 6, 7, 8, 12, 10, 11, 4, 5, 4, 5,
    8, 12, 10, 11, 10, 11, 10, 11, 36, 12, 14, 12, 15, 12, 27, 27, 33, 54,
];
static YYR1: [i8; 48] = [
    0, 16, 17, 17, 18, 18, 19, 19, 19, 19, 20, 20, 21, 22, 22, 23, 24, 25, 26, 27, 28, 29, 29, 29, 29, 30, 30,
    31, 31, 31, 31, 31, 32, 32, 32, 33, 33, 33, 33, 34, 34, 35, 35, 36, 36, 36, 37, 37,
];
/// The list holding `command` (or what its alias expands to), with each
/// `{ }` argument built into a list of its own.
impl ParseCommand {
    fn build(mut self, input: &mut ParserInput<'_>) -> crate::kernel::error::Result<CmdList> {
        if let Some(expanded) = self.expand_alias(input) {
            return expanded;
        }
        let mut values = Vec::with_capacity(
            self.arguments
                .len(),
        );
        for argument in self.arguments {
            values.push(match argument {
                ParseArgument::String(string) => ArgValue::String(string.into()),
                ParseArgument::Commands(block) => ArgValue::from(Rc::new(input.build_commands(block)?)),
                ParseArgument::ParsedCommands(list) => ArgValue::from(list),
            });
        }
        let file = input.file;
        let shared_file = file.map(|file| Rc::from(c_string_bytes(file)));
        let parsed =
            match crate::command::test_support::parse_command(&mut values, shared_file, input.line, input.flags)
            {
                Ok(parsed) => parsed,
                Err(cause) => {
                    return Err(cmd_parse_get_error(file, input.line, cause));
                }
            };
        let clients = input
            .core()
            .client_borrow();
        let mut list = CmdList::new(
            clients
                .queue()
                .list_groups(),
            input
                .core()
                .mux_borrow()
                .widths(),
        );
        list.append(parsed);
        Ok(list)
    }
}
static YYR2: [i8; 48] = [
    0, 2, 0, 1, 2, 3, 0, 1, 1, 1, 1, 1, 1, 0, 1, 1, 2, 2, 1, 2, 1, 4, 7, 5, 8, 3, 4, 1, 2, 3, 3, 1, 1, 2, 3, 3,
    5, 4, 6, 2, 3, 1, 2, 1, 1, 2, 2, 3,
];
/// Builds one list, grouping by source line unless `CmdParseFlags::ONE_GROUP` is set.
impl ParserInput<'_> {
    fn build_commands(&mut self, commands: Vec<ParseCommand>) -> crate::kernel::error::Result<CmdList> {
        let clients = self
            .core()
            .client_borrow();
        let mux = self
            .core()
            .mux_borrow();
        if commands.is_empty() {
            return Ok(CmdList::new(
                clients
                    .queue()
                    .list_groups(),
                mux.widths(),
            ));
        }
        cmd_parse_log_commands(&commands, b"cmd_parse_build_commands");
        let mut result = CmdList::new(
            clients
                .queue()
                .list_groups(),
            mux.widths(),
        );
        // The line being built and the commands read from it so far.
        let mut line = None;
        let mut current: Option<CmdList> = None;
        for command in commands {
            if (self.flags & CmdParseFlags::ONE_GROUP).is_empty()
                && line != Some(command.line)
                && let Some(mut finished) = current.take()
            {
                self.print_commands(&finished);
                result.append_all(&mut finished);
                result.start_group(
                    clients
                        .queue()
                        .list_groups(),
                );
            }
            let group = current.get_or_insert_with(|| {
                CmdList::new(
                    clients
                        .queue()
                        .list_groups(),
                    mux.widths(),
                )
            });
            self.line = command.line;
            line = Some(command.line);
            group.append_all(&mut command.build(self)?);
        }
        if let Some(mut finished) = current {
            self.print_commands(&finished);
            result.append_all(&mut finished);
            result.start_group(
                clients
                    .queue()
                    .list_groups(),
            );
        }
        crate::log_debug!(
            "cmd_parse_build_commands: {}",
            LogBytes::new(c_string_bytes(&result.print(CmdListPrint::empty())))
        );
        Ok(result)
    }
}
/// Parses a whole config file, reading it as `getc` read a `FILE` (see
/// [`FileInput`]). The file is closed when the parse is done.
pub(crate) fn cmd_parse_from_file(
    core: &CoreState,
    file: File,
    input: &mut CommandParseInput,
) -> crate::kernel::error::Result<Rc<CmdList>> {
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

struct TableCmdList;

impl TableCmdList {
    /// Parses command text as one group, using a default input when none is supplied.
    pub(crate) fn parse(
        core: &CoreState,
        text: &[u8],
        input: Option<&mut CommandParseInput>,
    ) -> crate::kernel::error::Result<Rc<CmdList>> {
        let text = c_string_bytes(text);
        with_input(core, input, |input| {
            input.flags |= CmdParseFlags::ONE_GROUP;
            input.parse_buffer(text)
        })
    }
}

pub const YYINITDEPTH: i32 = 200;

/// Parses `s` and queues its commands at the end of `c`'s queue.
pub(crate) fn cmd_parse_and_append(
    core: &CoreState,
    text: &[u8],
    input: Option<&mut CommandParseInput>,
    client: Option<ClientKey>,
    state: Option<Rc<QueueState>>,
) -> crate::kernel::error::Result<()> {
    let text = c_string_bytes(text);
    with_input(core, input, |input| {
        input.flags |= CmdParseFlags::ONE_GROUP;
        let list = input.parse_buffer(text)?;
        let clients = input
            .core()
            .client_borrow();
        clients
            .admission()
            .append(client, cmdq_get_command(list, state));
        Ok(())
    })
}
pub const YYMAXDEPTH: i32 = 10000;

/// Parses config text held in memory.
pub(crate) fn cmd_parse_from_buffer(
    core: &CoreState,
    bytes: &[u8],
    input: &mut CommandParseInput,
) -> crate::kernel::error::Result<Rc<CmdList>> {
    with_input(core, Some(input), |input| input.parse_buffer(bytes))
}

impl ParserInput<'_> {
    fn parse_buffer(&mut self, bytes: &[u8]) -> crate::kernel::error::Result<Rc<CmdList>> {
        if bytes.is_empty() {
            let clients = self
                .core()
                .client_borrow();
            return Ok(Rc::new(CmdList::new(
                clients
                    .queue()
                    .list_groups(),
                self.core()
                    .mux_borrow()
                    .widths(),
            )));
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
    Shift(i32),
    Reduce(usize),
    SyntaxError,
    /// The lexer reported `YYERROR`: recover without a new diagnostic.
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
    assert_eq!(right_hand_side.len(), N, "the rule length comes from YYR2");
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
    fn record_error(&mut self, kind: CommandError) {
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
            kind.into(),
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

    /// The `yyparse` skeleton bison generated, driven by its tables.
    /// Returns whether the input was accepted; if not, the diagnostic is in
    /// `self.error`.
    fn parse_tokens(&mut self) -> bool {
        // The state stack and, in step with it, the semantic values; state 0
        // has no symbol, so its value slot is empty.
        let mut states: Vec<i8> = Vec::with_capacity(YYINITDEPTH as usize);
        let mut values: Vec<ParseValue> = Vec::with_capacity(YYINITDEPTH as usize);
        values.push(ParseValue::None);
        // The size bison's stack would have: it starts at YYINITDEPTH and
        // doubles up to YYMAXDEPTH; needing more is "memory exhausted".
        let mut stack_size = YYINITDEPTH as usize;
        let mut state: i32 = 0;
        // Tokens still to shift before another syntax error is reported.
        let mut error_status: i32 = 0;
        let mut lookahead: i32 = YYEMPTY;
        let mut lookahead_value = ParseValue::None;
        loop {
            // Step 1: enter the state.
            states.push(state as i8);
            if states.len() >= stack_size {
                if stack_size >= YYMAXDEPTH as usize {
                    self.record_error(CommandError::SyntaxMemoryExhausted);
                    return false;
                }
                stack_size = (stack_size * 2).min(YYMAXDEPTH as usize);
            }
            if state == YYFINAL {
                return true;
            }

            // Step 2: pick the action, reading a lookahead if the state needs one.
            let action = 'decide: {
                let base = YYPACT[state as usize] as i32;
                if base != YYPACT_NINF {
                    if lookahead == YYEMPTY {
                        (lookahead, lookahead_value) = self.next_token();
                    }
                    let token = if lookahead <= YYEOF {
                        lookahead = YYEOF;
                        YySymbolKind::YYSYMBOL_YYEOF
                    } else if lookahead == YYERROR {
                        lookahead = YYUNDEF;
                        break 'decide ParserAction::Recover;
                    } else {
                        grammar_symbol(lookahead)
                    };
                    let index = base + token.0;
                    if (0..=YYLAST).contains(&index) && YYCHECK[index as usize] as i32 == token.0 {
                        let entry = YYTABLE[index as usize] as i32;
                        break 'decide if entry <= 0 {
                            ParserAction::Reduce(-entry as usize)
                        } else {
                            ParserAction::Shift(entry)
                        };
                    }
                }
                match YYDEFACT[state as usize] {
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
                    let length = YYR2[rule] as usize;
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
                    let left_hand_side = (YYR1[rule] as i32 - YYNTOKENS) as usize;
                    let top = *states
                        .last()
                        .expect("state 0 is never popped") as i32;
                    let index = YYPGOTO[left_hand_side] as i32 + top;
                    state = if (0..=YYLAST).contains(&index) && YYCHECK[index as usize] as i32 == top {
                        YYTABLE[index as usize] as i32
                    } else {
                        YYDEFGOTO[left_hand_side] as i32
                    };
                    continue;
                }
                ParserAction::SyntaxError => {
                    if error_status == 0 {
                        self.record_error(CommandError::SyntaxInvalid);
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
                let base = YYPACT[state as usize] as i32;
                if base != YYPACT_NINF {
                    let index = base + YySymbolKind::YYSYMBOL_YYERROR.0;
                    if (0..=YYLAST).contains(&index)
                        && YYCHECK[index as usize] as i32 == YySymbolKind::YYSYMBOL_YYERROR.0
                    {
                        let entry = YYTABLE[index as usize] as i32;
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
                    .expect("state 0 is never popped") as i32;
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
        let target = if crate::command::test_support::find_state::is_valid(input_target, core.command_borrow()) {
            input_target
        } else {
            core.mux_borrow()
                .with_registry_and_pane_process(|models, processes| {
                    core.client_borrow()
                        .with_clients(|clients| {
                            crate::command::test_support::find_state::fill_from_client(
                                &mut found,
                                models,
                                processes,
                                clients,
                                client,
                                FindFlags::empty(),
                            )
                        })
                });
            &found
        };
        let mut tree = match self
            .input
            .queue_item
        {
            Some(item) => {
                FormatTree::new(core.format_borrow(), client, item, FormatTag::None, FormatFlags::NO_JOBS)
            }
            None => FormatTree::new_no_jobs(
                core.format_borrow(),
                client,
                None,
                FormatTag::None,
                FormatFlags::NO_JOBS,
            ),
        };
        let target = crate::command::test_support::find_state::snapshot(target);
        tree.defaults(client, target.session, target.winlink, target.pane);
        let expanded = tree.expand(format);
        token_from_bytes(expanded.into())
    }

    /// Sets `NAME=value` in the global environment unless parsing only or
    /// inside an `%if` that is not taken at every level.
    fn assign(&mut self, variable: BString, hidden: bool) -> Result<(), GrammarAbort> {
        if variable.len() > MAX_ENVIRONMENT_LEN {
            self.record_error(CommandError::SyntaxEnvironmentTooLong);
            return Err(GrammarAbort);
        }
        let input = &self.input;
        let parse_only = !(input.flags & CmdParseFlags::PARSE_ONLY).is_empty();
        if !parse_only
            && self
                .scopes
                .iter()
                .all(|&taken| taken)
        {
            let state = self
                .input
                .core();
            let globals = state
                .mux_borrow()
                .globals();
            globals
                .global_environment()
                .borrow_mut()
                .put(&variable, hidden);
        }
        Ok(())
    }
}

/// The grammar symbol of a lexer token code.
fn grammar_symbol(code: i32) -> YySymbolKind {
    if (0..=YYMAXUTOK).contains(&code) {
        YySymbolKind(YYTRANSLATE[code as usize] as i32)
    } else {
        YySymbolKind::YYSYMBOL_YYUNDEF
    }
}
/// Builds the commands an argv spells, as the client and `bind-key` pass them.
pub(crate) fn cmd_parse_from_arguments(
    core: &CoreState,
    values: &[ArgValue],
    input: Option<&mut CommandParseInput>,
) -> crate::kernel::error::Result<Rc<CmdList>> {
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
            ArgValue::Commands(list) => {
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
fn is_delimiter(set: &[u8], byte: u8) -> bool {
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

/// The longest variable or user name after `$` or `~`: C's 1024-byte buffer
/// less the terminator and one spare byte.
const NAME_LIMIT: usize = 1024 - 2;

impl ParseContext<'_, '_> {
    /// The next byte, or end of input. Buffer 0xff keeps the signed-char EOF contract.
    fn read_character(&mut self) -> Option<u8> {
        match &mut self.source {
            ParseSource::File(file) => file.next_character(),
            ParseSource::Buffer {
                bytes,
                offset,
            } => {
                let &byte = bytes.get(*offset)?;
                *offset += 1;
                (byte != 0xff).then_some(byte)
            }
        }
    }

    /// Returns `character` to the input. A buffer steps back over whatever
    /// byte was there, but not before its start or for end of input.
    fn push_back(&mut self, character: Option<u8>) {
        match &mut self.source {
            ParseSource::File(file) => file.push_back(character),
            ParseSource::Buffer {
                offset,
                ..
            } => {
                if *offset > 0 && character.is_some() {
                    *offset -= 1;
                }
            }
        }
    }

    /// The next character with line continuations removed: a newline after
    /// an odd run of backslashes is dropped with one of them, and still
    /// counts as a line.
    fn read_continued_character(&mut self) -> Option<u8> {
        if self.escapes != 0 {
            self.escapes -= 1;
            return Some(b'\\');
        }
        loop {
            let character = self.read_character();
            if character == Some(b'\\') {
                self.escapes += 1;
            } else if character == Some(b'\n') && self.escapes % 2 == 1 {
                self.input
                    .line += 1;
                self.escapes -= 1;
            } else {
                if self.escapes != 0 {
                    self.push_back(character);
                    self.escapes -= 1;
                    return Some(b'\\');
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
            let Some(mut character) = self.read_continued_character() else {
                // The end of input is first reported as a newline.
                if self.end_of_file {
                    return (YYEOF, ParseValue::None);
                }
                self.end_of_file = true;
                return (i32::from(b'\n'), ParseValue::None);
            };
            if character == b' ' || character == b'\t' {
                continue;
            }
            if character == b'\r' {
                let next = self.read_continued_character();
                if next == Some(b'\n') {
                    character = b'\n';
                } else {
                    self.push_back(next);
                }
            }
            if character == b'\n' {
                self.end_of_line = true;
                return (i32::from(b'\n'), ParseValue::None);
            }
            if matches!(character, b';' | b'{' | b'}') {
                return (i32::from(character), ParseValue::None);
            }
            if character == b'#' {
                // A comment, unless it starts a `%if` format.
                let mut next = self.read_continued_character();
                if condition && next == Some(b'{') {
                    return match self.read_format() {
                        Ok(format) => (FORMAT, ParseValue::Token(format)),
                        Err(RejectedToken) => (ERROR, ParseValue::None),
                    };
                }
                while next.is_some() && next != Some(b'\n') {
                    next = self.read_continued_character();
                }
                if next == Some(b'\n') {
                    self.input
                        .line += 1;
                    return (i32::from(b'\n'), ParseValue::None);
                }
                continue;
            }
            if character == b'%' {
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
    fn read_keyword(&mut self, first: u8) -> BString {
        let mut word = Vec::new();
        word.push(first);
        let mut character = self.read_continued_character();
        while let Some(byte) = character {
            if is_delimiter(b" \t\n", byte) {
                break;
            }
            word.push(byte);
            character = self.read_continued_character();
        }
        self.push_back(character);
        let word = token_from_bytes(word);
        crate::log_debug!("yylex_get_word: {}", LogBytes::new(&word));
        word
    }

    /// The rest of a `#{` format, braces balanced; it may not span lines.
    fn read_format(&mut self) -> Result<BString, RejectedToken> {
        let mut format = b"#{".to_vec();
        let mut brackets = 1;
        loop {
            let mut character = self
                .read_continued_character()
                .ok_or(RejectedToken)?;
            if character == b'\n' {
                return Err(RejectedToken);
            }
            if character == b'#' {
                character = self
                    .read_continued_character()
                    .ok_or(RejectedToken)?;
                if character == b'\n' {
                    return Err(RejectedToken);
                }
                if character == b'{' {
                    brackets += 1;
                }
                format.push(b'#');
            } else if character == b'}' {
                brackets -= 1;
                if brackets == 0 {
                    format.push(b'}');
                    break;
                }
            }
            format.push(character);
        }
        let format = token_from_bytes(format);
        crate::log_debug!("yylex_format: {}", LogBytes::new(&format));
        Ok(format)
    }

    /// The character after a `\` in a word, appended to `token`.
    fn read_escape(&mut self, token: &mut Vec<u8>) -> Result<(), RejectedToken> {
        let character = self
            .read_continued_character()
            .ok_or(RejectedToken)?;
        if (b'0'..=b'7').contains(&character) {
            // Octal: exactly three digits, at most \377.
            if character <= b'3'
                && let Some(second) = self.read_continued_character()
                && (b'0'..=b'7').contains(&second)
                && let Some(third) = self.read_continued_character()
                && (b'0'..=b'7').contains(&third)
            {
                let value = 64 * (character - b'0') + 8 * (second - b'0') + (third - b'0');
                token.push(value);
                return Ok(());
            }
            self.record_error(CommandError::SyntaxOctalEscapeInvalid);
            return Err(RejectedToken);
        }
        let (kind, size) = match character {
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

        // \uXXXX or \UXXXXXXXX: the code point, written as UTF-8.
        let invalid_argument = |context: &mut Self| {
            context.record_error(CommandError::SyntaxUnicodeEscapeInvalid {
                escape: kind,
            });
            Err(RejectedToken)
        };
        // C checked each digit with `isxdigit` (ASCII only in the locales tmux
        // runs in) and read them with `sscanf("%4x")`/`"%8x"`, which cannot
        // fail on such digits. Eight digits at most, so the value fits.
        let mut code_point: u32 = 0;
        for _ in 0..size {
            let character = self
                .read_continued_character()
                .ok_or(RejectedToken)?;
            if character == b'\n' {
                return Err(RejectedToken);
            }
            let Some(digit) = char::from(character).to_digit(16) else {
                return invalid_argument(self);
            };
            code_point = code_point << 4 | digit;
        }
        let Some(character) = Utf8Char::from_codepoint(code_point) else {
            return invalid_argument(self);
        };
        token.extend_from_slice(character.as_bytes());
        Ok(())
    }

    /// A `$NAME` or `${NAME}` in a word: the variable's value from the
    /// global environment is appended to `token`, or nothing if it is unset.
    /// A `$` not followed by a name stays as it is.
    fn read_variable(&mut self, token: &mut Vec<u8>) -> Result<(), RejectedToken> {
        let first = self
            .read_continued_character()
            .ok_or(RejectedToken)?;
        let braced = first == b'{';
        let mut name = SmallVec::<[u8; 64]>::new();
        if !braced {
            if !is_variable_byte(first, true) {
                token.push(b'$');
                self.push_back(Some(first));
                return Ok(());
            }
            name.push(first);
        }
        loop {
            let character = self.read_continued_character();
            if braced && character == Some(b'}') {
                break;
            }
            let Some(byte) = character.filter(|&byte| is_variable_byte(byte, false)) else {
                if !braced {
                    self.push_back(character);
                    break;
                }
                self.record_error(CommandError::SyntaxEnvironmentInvalid);
                return Err(RejectedToken);
            };
            if name.len() == NAME_LIMIT {
                self.record_error(CommandError::SyntaxEnvironmentTooLong);
                return Err(RejectedToken);
            }
            name.push(byte);
        }
        let value = {
            let state = self
                .input
                .core();
            let globals = state
                .mux_borrow()
                .globals();
            let environment = globals
                .global_environment()
                .borrow();
            environment
                .find(&name)
                .and_then(|entry| entry.value())
        };
        if let Some(value) = value {
            crate::log_debug!("yylex_token_variable: {} -> {}", LogBytes::new(&name), LogBytes::new(&value));
            token.extend_from_slice(&value);
        }
        Ok(())
    }

    /// A `~` or `~user` at the start of a word: the home directory is
    /// appended to `token`. `~` alone takes `HOME` from the global
    /// environment, then the password entry.
    fn read_home(&mut self, token: &mut Vec<u8>) -> Result<(), RejectedToken> {
        let mut name = SmallVec::<[u8; 64]>::new();
        while let Some(character) = self.read_continued_character() {
            if is_delimiter(b"/ \t\n\"'", character) {
                self.push_back(Some(character));
                break;
            }
            if name.len() == NAME_LIMIT {
                self.record_error(CommandError::SyntaxUserTooLong);
                return Err(RejectedToken);
            }
            name.push(character);
        }
        let home = if name.is_empty() {
            let core = self
                .input
                .core();
            let globals = core
                .mux_borrow()
                .globals();
            let environment = globals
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
                    account::user_home(rustix::process::getuid())
                } else {
                    account::user_home_by_name(&name)
                };
                let Some(home) = home else { return Err(RejectedToken) };
                home
            }
        };
        crate::log_debug!("yylex_token_tilde: ~{} -> {}", LogBytes::new(&name), LogBytes::new(&home));
        token.extend_from_slice(&home);
        Ok(())
    }

    /// One word starting with `first`, with its quotes removed and its
    /// escapes, `~` and `$` expanded. An unquoted blank, newline, `;` or `}`
    /// ends it; inside quotes a newline is kept and a following comment line
    /// is skipped.
    fn read_word(&mut self, first: u8) -> Result<BString, RejectedToken> {
        let mut token = Vec::new();
        let mut state = QuoteState::None;
        // The state when the last character was taken: `~` expands only at
        // the start of the word or of a quoted part.
        let mut last = QuoteState::Start;
        let mut character = Some(first);
        loop {
            let Some(mut byte) = character else {
                crate::log_debug!("yylex_token: end at EOF");
                break;
            };
            if state == QuoteState::None && byte == b'\r' {
                character = self.read_continued_character();
                if character == Some(b'\n') {
                    byte = b'\n';
                } else {
                    self.push_back(character);
                    character = Some(b'\r');
                }
            }
            if byte == b'\n' {
                if state == QuoteState::None {
                    crate::log_debug!("yylex_token: end at EOL");
                    break;
                }
                self.input
                    .line += 1;
            }
            if state == QuoteState::None && matches!(byte, b' ' | b'\t') {
                crate::log_debug!("yylex_token: end at WS");
                break;
            }
            if state == QuoteState::None && matches!(byte, b';' | b'}') {
                crate::log_debug!("yylex_token: end at {}", LogBytes::new(&[byte]));
                break;
            }
            if byte == b'\n' {
                // A newline inside quotes: keep it, then skip the next line's
                // indent and, if it is a comment rather than a format, the line.
                token.push(b'\n');
                loop {
                    character = self.read_continued_character();
                    if !matches!(character, Some(b' ' | b'\t')) {
                        break;
                    }
                }
                if character != Some(b'#') {
                    continue;
                }
                character = self.read_continued_character();
                if character.is_some_and(|byte| is_delimiter(b",#{}:", byte)) {
                    self.push_back(character);
                    character = Some(b'#');
                } else {
                    loop {
                        character = self.read_continued_character();
                        if character == Some(b'\n') || character.is_none() {
                            break;
                        }
                    }
                }
                continue;
            }
            'next: {
                let unquoted_or_double = state != QuoteState::SingleQuotes;
                if byte == b'\\' && unquoted_or_double {
                    self.read_escape(&mut token)?;
                } else if byte == b'~' && last != state && unquoted_or_double {
                    self.read_home(&mut token)?;
                } else if byte == b'$' && unquoted_or_double {
                    self.read_variable(&mut token)?;
                } else {
                    // A quote that opens or closes is dropped, and does not
                    // count as the last character taken.
                    let toggled = match (byte, state) {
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
                    token.push(byte);
                }
                last = state;
            }
            character = self.read_continued_character();
        }
        self.push_back(character);
        let token = token_from_bytes(token);
        crate::log_debug!("yylex_token: {}", LogBytes::new(&token));
        Ok(token)
    }
}
