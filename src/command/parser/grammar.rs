//! tmux's `cmd-parse.y` grammar, read by recursive descent with one token of lookahead.
//!
//! Each construct the parser is inside is a [`Frame`] that reads tokens until it ends or needs a nested
//! construct. Nested `{ }` blocks and `%if`s are frames on a heap stack rather than calls: tmux's parser stack
//! allows thousands of nesting levels. The actions with effects (assignments, `%if` scopes) run as soon as their
//! words are taken, before the next token is read, as in tmux.
//!
//! The parser also keeps the height tmux's bison parser stack would have, so input nested too deep fails with
//! `memory exhausted` at the same token as in tmux.

use std::mem;
use std::ops::Range;

use smallvec::{SmallVec, smallvec};

use super::lexer::{CharacterSource, Lexer, Rejected, Token};
use super::tree::{ParseArgument, ParseCommand, ParseTree};
use super::{CmdParseFlags, Context};
use crate::command::arguments::{ArgString, ArgValue};
use crate::error::{CommandError, Error};
use crate::format::format_true;
use crate::platform::bytes::c_string_bytes;

/// The height tmux's bison parser stack may not reach (`YYMAXDEPTH`).
const PARSER_STACK_LIMIT: usize = 10000;

/// The longest `NAME=value` an assignment may set.
const MAX_ENVIRONMENT_LEN: usize = 16384;

/// The parse stopped at its first error, whose diagnostic is recorded.
struct ParseAbort;

/// Reads one source into the commands it holds.
pub(super) struct Parser<'a, S> {
    lexer: Lexer<'a, S>,
    context: &'a Context<'a>,
    /// The next token, once the parser has looked at it.
    lookahead: Option<Token>,
    /// The first diagnostic, once one is recorded.
    error: Option<Error>,
    /// The height tmux's parser stack would have (see [`PARSER_STACK_LIMIT`]).
    stack_height: usize,
    /// Whether each open `%if` scope is taken, innermost last.
    scopes: SmallVec<[bool; 16]>,
    tree: ParseTree,
    /// Open constructs own suffixes; children drain theirs before their parent resumes.
    /// A word lookahead owns the tail until shifted into its command or popped for a grammar action.
    pending_words: Vec<ParseArgument>,
    pending_commands: Vec<ParseCommand>,
}

impl<'a, S: CharacterSource> Parser<'a, S> {
    /// Reads `source` from the context's line on.
    pub(super) fn new(source: S, context: &'a Context<'a>) -> Self {
        // Each arena regrowth copies everything stored so far. A buffer's size predicts how many commands
        // and words it holds, so reserve from it up front; file input grows as it is read.
        let mut tree = ParseTree::default();
        if let Some(length) = source.buffer_length() {
            tree.commands
                .reserve(length / 32);
            tree.arguments
                .reserve(length / 6);
        }
        Parser {
            lexer: Lexer::new(source, context.core, context.line),
            context,
            lookahead: None,
            error: None,
            // tmux's parser stack starts with its initial state.
            stack_height: 1,
            scopes: SmallVec::new(),
            tree,
            pending_words: Vec::new(),
            pending_commands: Vec::new(),
        }
    }

    /// The line the lexer has reached.
    pub(super) fn line(&self) -> u32 {
        self.lexer
            .line()
    }

    /// The commands of the whole input, or its first diagnostic.
    pub(super) fn parse(&mut self) -> crate::error::Result<ParseTree> {
        match self.read_input() {
            Ok(root) => {
                let mut tree = mem::take(&mut self.tree);
                tree.root = root;
                Ok(tree)
            }
            // Every path that stops the parse records a diagnostic first.
            Err(ParseAbort) => Err(self
                .error
                .take()
                .expect("a stopped parse has a diagnostic")),
        }
    }

    /// Runs the innermost frame until the input frame ends.
    fn read_input(&mut self) -> Result<Range<usize>, ParseAbort> {
        // Configuration rarely nests more than a few levels.
        let input = Statements::new(StatementsKind::Input, self.stack_height, self);
        let mut frames: SmallVec<[Frame; 8]> = smallvec![Frame::Statements(input)];
        let mut ended = None;
        while let Some(frame) = frames.last_mut() {
            match frame.step(self, ended.take())? {
                Step::Enter(inner) => frames.push(inner),
                Step::Leave(commands) => {
                    frames.pop();
                    ended = Some(commands);
                }
            }
        }
        let Some(ReadCommands::Stored(root)) = ended else {
            unreachable!("the input frame stores its root list");
        };
        Ok(root)
    }
}

/// An open list's pending suffix and arena checkpoint. Discarding a branch or clearing a `;` list
/// also releases its finished words and blocks; no retained range points past this checkpoint.
#[derive(Clone, Copy)]
struct CommandScope {
    pending: usize,
    commands: usize,
    arguments: usize,
}

impl CommandScope {
    fn new(parser: &Parser<'_, impl CharacterSource>) -> Self {
        Self {
            pending: parser
                .pending_commands
                .len(),
            commands: parser
                .tree
                .commands
                .len(),
            arguments: parser
                .tree
                .arguments
                .len(),
        }
    }

    fn discard(self, parser: &mut Parser<'_, impl CharacterSource>) {
        parser
            .pending_commands
            .truncate(self.pending);
        parser
            .tree
            .commands
            .truncate(self.commands);
        parser
            .tree
            .arguments
            .truncate(self.arguments);
    }

    fn store(self, parser: &mut Parser<'_, impl CharacterSource>) -> Range<usize> {
        let start = parser
            .tree
            .commands
            .len();
        parser
            .tree
            .commands
            .extend(
                parser
                    .pending_commands
                    .drain(self.pending..),
            );
        start
            ..parser
                .tree
                .commands
                .len()
    }
}

/// Lists stay pending while grammar frames combine or select them. Only a completed block or input
/// is stored in the arena, where it will no longer be extended by its parent.
enum ReadCommands {
    Pending(CommandScope),
    Stored(Range<usize>),
}

/// Tokens and tmux's parser stack.
impl<S: CharacterSource> Parser<'_, S> {
    /// The next token, read the first time the parser looks at it.
    // Most looks find the token already read, so they must not pay for the lexer's stack frame.
    #[inline]
    fn peek(&mut self) -> &mut Token {
        // Repeated looks must not ask the lexer to append the same word again.
        if self
            .lookahead
            .is_none()
        {
            self.fill_lookahead();
        }
        self.lookahead
            .as_mut()
            .expect("the lookahead was filled above")
    }

    /// Lexes the next token into the empty lookahead.
    #[inline(never)]
    fn fill_lookahead(&mut self) {
        let token = self.read_token();
        self.lookahead = Some(token);
    }

    fn read_token(&mut self) -> Token {
        match self
            .lexer
            .next_token(&mut self.pending_words)
        {
            Ok(token) => token,
            Err(Rejected(diagnostic)) => {
                // The lexer's diagnostic is recorded where it was found, so the
                // syntax error that follows does not replace it.
                if let Some(kind) = diagnostic {
                    self.record(kind);
                }
                Token::Error
            }
        }
    }

    /// Takes the next token onto tmux's parser stack.
    fn shift(&mut self) -> Result<(), ParseAbort> {
        self.peek();
        self.lookahead = None;
        self.push()
    }

    /// Takes a word lookahead's payload for an action rather than retaining it as a command argument.
    fn take_word(&mut self) -> ArgString {
        let Some(ParseArgument::Value(ArgValue::String(word))) = self
            .pending_words
            .pop()
        else {
            unreachable!("a word lookahead owns the pending tail");
        };
        word
    }

    /// Takes `wanted` as the next token, or stops at the one there.
    fn expect(&mut self, wanted: Token) -> Result<(), ParseAbort> {
        if *self.peek() != wanted {
            return Err(self.syntax_error());
        }
        self.shift()
    }

    /// One more entry on tmux's parser stack: a token, or an empty rule. Only
    /// these make the stack higher, so only they can find it full.
    fn push(&mut self) -> Result<(), ParseAbort> {
        self.stack_height += 1;
        if self.stack_height < PARSER_STACK_LIMIT {
            return Ok(());
        }
        Err(self.abort(CommandError::SyntaxMemoryExhausted))
    }

    /// What was read since the stack stood at `start` becomes one entry.
    fn reduce_to(&mut self, start: usize) {
        self.stack_height = start + 1;
    }

    fn syntax_error(&mut self) -> ParseAbort {
        self.abort(CommandError::SyntaxInvalid)
    }

    /// Stops the parse with `kind` as its diagnostic, unless one is recorded already.
    fn abort(&mut self, kind: CommandError) -> ParseAbort {
        self.record(kind);
        ParseAbort
    }

    /// Records a diagnostic at the line being read. Later ones are ignored so
    /// the first error wins, matching the fixed tmux `yyerror`.
    fn record(&mut self, kind: CommandError) {
        if self
            .error
            .is_some()
        {
            return;
        }
        let error = self
            .context
            .error_at(self.line(), kind.into());
        self.error = Some(error);
    }
}

/// The grammar's actions with effects, named after its rules.
impl<S: CharacterSource> Parser<'_, S> {
    /// Whether commands read here are kept: outside any `%if`, or inside a
    /// taken one.
    fn in_taken_scope(&self) -> bool {
        self.scopes
            .last()
            .copied()
            .unwrap_or(true)
    }

    /// `%hidden NAME=value`, which sets a hidden variable.
    fn hidden_assignment(&mut self) -> Result<(), ParseAbort> {
        let start = self.stack_height;
        self.shift()?;
        let Token::Assignment = self.peek() else {
            return Err(self.syntax_error());
        };
        let variable = self.take_word();
        self.shift()?;
        self.assign(&variable, true)?;
        self.reduce_to(start);
        Ok(())
    }

    /// Sets `NAME=value` in the global environment unless parsing only or
    /// inside an `%if` that is not taken at every level.
    fn assign(&mut self, variable: &[u8], hidden: bool) -> Result<(), ParseAbort> {
        if variable.len() > MAX_ENVIRONMENT_LEN {
            return Err(self.abort(CommandError::SyntaxEnvironmentTooLong));
        }
        let parse_only = self
            .context
            .flags
            .contains(CmdParseFlags::PARSE_ONLY);
        let taken = self
            .scopes
            .iter()
            .all(|&taken| taken);
        if !parse_only && taken {
            let core = self
                .context
                .core;
            core.global_environment()
                .borrow_mut()
                .put(variable, hidden);
        }
        Ok(())
    }

    /// `%if` and its condition: opens a scope, taken if the condition held.
    fn if_open(&mut self) -> Result<bool, ParseAbort> {
        let held = self.keyword_condition()?;
        self.scopes
            .push(held);
        Ok(held)
    }

    /// `%elif` and its condition: its scope is now taken if the condition held.
    fn if_elif(&mut self) -> Result<bool, ParseAbort> {
        let held = self.keyword_condition()?;
        *self.innermost_scope() = held;
        Ok(held)
    }

    /// `%else`: its scope is taken if the one before was not.
    fn if_else(&mut self) -> Result<(), ParseAbort> {
        self.shift()?;
        let scope = self.innermost_scope();
        *scope = !*scope;
        Ok(())
    }

    /// `%endif`: closes the scope.
    fn if_close(&mut self) -> Result<(), ParseAbort> {
        self.shift()?;
        self.scopes
            .pop();
        Ok(())
    }

    fn innermost_scope(&mut self) -> &mut bool {
        self.scopes
            .last_mut()
            .expect("the keyword follows an open %if")
    }

    /// A `%if` or `%elif` and the format or word after it, expanded: whether
    /// it holds.
    fn keyword_condition(&mut self) -> Result<bool, ParseAbort> {
        let start = self.stack_height;
        self.shift()?;
        let (Token::Format | Token::Word) = self.peek() else {
            return Err(self.syntax_error());
        };
        let format = self.take_word();
        self.shift()?;
        let expanded = self
            .context
            .expand_format(&format);
        self.reduce_to(start);
        Ok(format_true(c_string_bytes(&expanded)))
    }
}

/// A construct the parser is inside, innermost last.
enum Frame {
    Statements(Statements),
    Commands(Commands),
    Condition(Condition),
}

/// What the innermost frame does next.
enum Step {
    /// Read a construct nested in it.
    Enter(Frame),
    /// It ended, with these commands.
    Leave(ReadCommands),
}

impl Frame {
    /// Reads the frame on; `ended` is the commands of the frame nested in it that just ended.
    fn step(
        &mut self,
        parser: &mut Parser<'_, impl CharacterSource>,
        ended: Option<ReadCommands>,
    ) -> Result<Step, ParseAbort> {
        match self {
            Frame::Statements(statements) => statements.step(parser, ended),
            Frame::Commands(commands) => commands.step(parser, ended),
            Frame::Condition(condition) => condition.step(parser, ended),
        }
    }
}

/// Statements, each ended by a newline: the input, a `{ }` block (whose last
/// may end with the `}` instead) or a branch of a multi-line `%if`.
struct Statements {
    kind: StatementsKind,
    /// The parser stack's height before the first statement.
    start: usize,
    /// Statements ended so far.
    ended: usize,
    commands: CommandScope,
}

/// Where a statement list ends.
#[derive(Clone, Copy, PartialEq, Eq)]
enum StatementsKind {
    /// At the end of input.
    Input,
    /// At its `}`.
    Block,
    /// At the token that ends a branch of this kind.
    Branch(Branch),
}

impl Statements {
    fn new(kind: StatementsKind, start: usize, parser: &Parser<'_, impl CharacterSource>) -> Self {
        Statements {
            kind,
            start,
            ended: 0,
            commands: CommandScope::new(parser),
        }
    }

    fn step(
        &mut self,
        parser: &mut Parser<'_, impl CharacterSource>,
        ended: Option<ReadCommands>,
    ) -> Result<Step, ParseAbort> {
        // Step 1: accept the completed statement only in a taken scope.
        if let Some(ended) = ended {
            let ReadCommands::Pending(commands) = ended else {
                unreachable!("a statement leaves its commands pending");
            };
            if !parser.in_taken_scope() {
                commands.discard(parser);
            }
            if self.end_statement(parser)? {
                return Ok(self.leave(parser));
            }
        }
        // Step 2: read statements until this list's delimiter.
        while self.continues(parser) {
            let start = parser.stack_height;
            match parser.peek() {
                Token::Hidden => parser.hidden_assignment()?,
                Token::If => {
                    let held = parser.if_open()?;
                    // On its own line the `%if` is the statement; otherwise it
                    // opens the statement's `;` list.
                    let frame = if *parser.peek() == Token::Newline {
                        Frame::Condition(Condition::multi_line(held, start, parser))
                    } else {
                        Frame::Commands(Commands::opening(held, start, parser))
                    };
                    return Ok(Step::Enter(frame));
                }
                Token::Word | Token::Assignment => {
                    return Ok(Step::Enter(Frame::Commands(Commands::new(start, parser))));
                }
                // An empty statement.
                _ => parser.push()?,
            }
            if self.end_statement(parser)? {
                return Ok(self.leave(parser));
            }
        }
        // Step 3: only the input consumes EOF; blocks and branches leave their enclosing delimiter.
        if self.kind == StatementsKind::Input {
            // An empty input is an empty rule too; then the end of input.
            if self.ended == 0 {
                parser.push()?;
            }
            parser.expect(Token::End)?;
        }
        Ok(self.leave(parser))
    }

    /// Whether another statement follows. A block or branch has at least one,
    /// which may be empty.
    fn continues(&self, parser: &mut Parser<'_, impl CharacterSource>) -> bool {
        if self.ended == 0 && self.kind != StatementsKind::Input {
            return true;
        }
        let token = parser.peek();
        let starts_statement =
            matches!(token, Token::Newline | Token::Word | Token::Assignment | Token::Hidden | Token::If);
        match self.kind {
            StatementsKind::Input | StatementsKind::Branch(Branch::Elif) => starts_statement,
            StatementsKind::Block => true,
            StatementsKind::Branch(Branch::If) => !matches!(token, Token::Else | Token::Elif | Token::Endif),
            StatementsKind::Branch(Branch::Else) => *token != Token::Endif,
        }
    }

    /// Ends a statement with its newline, or a block's with the `}` that
    /// ends the block as well: whether it did.
    fn end_statement(&mut self, parser: &mut Parser<'_, impl CharacterSource>) -> Result<bool, ParseAbort> {
        let closes_block = self.kind == StatementsKind::Block && *parser.peek() == Token::CloseBrace;
        if closes_block {
            parser.shift()?;
        } else {
            parser.expect(Token::Newline)?;
        }
        self.ended += 1;
        // The statements read so far are one entry; a whole block, with the
        // `{` below its statements, is one argument.
        parser.reduce_to(if closes_block { self.start - 1 } else { self.start });
        Ok(closes_block)
    }

    fn leave(&self, parser: &mut Parser<'_, impl CharacterSource>) -> Step {
        let commands = match self.kind {
            StatementsKind::Branch(_) => ReadCommands::Pending(self.commands),
            StatementsKind::Input | StatementsKind::Block => ReadCommands::Stored(
                self.commands
                    .store(parser),
            ),
        };
        Step::Leave(commands)
    }
}

/// Commands and one-line `%if`s separated by `;`.
struct Commands {
    /// The parser stack's height before the first element.
    start: usize,
    /// Whether the first element is read.
    started: bool,
    /// Whether the condition of the one-line `%if` the list opens with held;
    /// its statement read that `%if`.
    opening: Option<bool>,
    /// Start of the command's pending words while one of its `{ }` arguments is being read.
    word_start: Option<usize>,
    commands: CommandScope,
}

impl Commands {
    fn new(start: usize, parser: &Parser<'_, impl CharacterSource>) -> Self {
        Commands {
            start,
            started: false,
            opening: None,
            word_start: None,
            commands: CommandScope::new(parser),
        }
    }

    /// A statement's list that opens with the one-line `%if` it read.
    fn opening(held: bool, start: usize, parser: &Parser<'_, impl CharacterSource>) -> Self {
        Commands {
            opening: Some(held),
            ..Self::new(start, parser)
        }
    }

    /// Reads the list's elements; `ended` is the commands of the `{ }`
    /// argument or one-line `%if` just read.
    fn step(
        &mut self,
        parser: &mut Parser<'_, impl CharacterSource>,
        ended: Option<ReadCommands>,
    ) -> Result<Step, ParseAbort> {
        // Step 1: a finished block supplies one word; a condition already left its chosen commands pending.
        if let Some(commands) = ended {
            match commands {
                ReadCommands::Stored(block) => parser
                    .pending_words
                    .push(ParseArgument::Commands(block)),
                ReadCommands::Pending(_) => self.add_condition(parser),
            }
        }
        if let Some(held) = self
            .opening
            .take()
        {
            return Ok(Step::Enter(Frame::Condition(Condition::one_line(held, self.start, parser))));
        }
        loop {
            // Step 2: collect words until the first non-word token, storing children before parent words.
            if let Some(word_start) = self.word_start {
                match parser.peek() {
                    Token::Word | Token::Assignment => {
                        parser.shift()?;
                        continue;
                    }
                    Token::OpenBrace => {
                        let start = parser.stack_height;
                        parser.shift()?;
                        let block = Statements::new(StatementsKind::Block, start + 1, parser);
                        return Ok(Step::Enter(Frame::Statements(block)));
                    }
                    _ => {
                        self.word_start = None;
                        // The command is on the line of the token after it.
                        let line = parser.line();
                        let arguments = &mut parser
                            .tree
                            .arguments;
                        let start = arguments.len();
                        arguments.extend(
                            parser
                                .pending_words
                                .drain(word_start..),
                        );
                        let command = ParseCommand::new(line, start..arguments.len());
                        self.add_command(parser, command);
                    }
                }
            }
            // Step 3: after the first element another follows a `;`, which may also end the list.
            if self.started {
                if *parser.peek() != Token::Semicolon {
                    return Ok(Step::Leave(ReadCommands::Pending(self.commands)));
                }
                parser.shift()?;
                if !matches!(parser.peek(), Token::If | Token::Word | Token::Assignment) {
                    parser.reduce_to(self.start);
                    continue;
                }
            }
            let start = parser.stack_height;
            match parser.peek() {
                Token::If => {
                    let held = parser.if_open()?;
                    return Ok(Step::Enter(Frame::Condition(Condition::one_line(held, start, parser))));
                }
                Token::Assignment => {
                    let variable = parser.take_word();
                    parser.shift()?;
                    parser.assign(&variable, false)?;
                    // An assignment followed by no command name is a command
                    // of its own, with no words.
                    if !matches!(parser.peek(), Token::Word) {
                        let end = parser
                            .tree
                            .arguments
                            .len();
                        let command = ParseCommand::new(parser.line(), end..end);
                        self.add_command(parser, command);
                        continue;
                    }
                }
                // No assignment before the command name: an empty rule.
                _ => parser.push()?,
            }
            let Token::Word = parser.peek() else {
                return Err(parser.syntax_error());
            };
            parser.shift()?;
            // The lexer already appended the command name; this command owns it and its following words.
            self.word_start = Some(
                parser
                    .pending_words
                    .len()
                    - 1,
            );
        }
    }

    /// Adds a command. One that is empty (an assignment) or outside a taken
    /// scope is dropped, and drops the commands before it in the list.
    fn add_command(&mut self, parser: &mut Parser<'_, impl CharacterSource>, command: ParseCommand) {
        parser.reduce_to(self.start);
        self.started = true;
        if command
            .words
            .is_empty()
            || !parser.in_taken_scope()
        {
            self.commands
                .discard(parser);
            return;
        }
        parser
            .pending_commands
            .push(command);
    }

    /// Adds a one-line `%if`'s commands as they are.
    fn add_condition(&mut self, parser: &mut Parser<'_, impl CharacterSource>) {
        parser.reduce_to(self.start);
        self.started = true;
    }
}

/// An `%if` and its branches so far.
struct Condition {
    /// Its branches are statements on their own lines, not `;` lists.
    multi_line: bool,
    /// The parser stack's height before the `%if`.
    start: usize,
    /// The branch being read, and whether its condition held (`%else` always does).
    branch: Branch,
    held: bool,
    /// The parser stack's height before the first `%elif`, once there is one.
    elif_start: Option<usize>,
    /// Whether a branch has been chosen, including an empty one.
    chosen: bool,
    commands: CommandScope,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Branch {
    If,
    Elif,
    Else,
}

impl Condition {
    /// An `%if` on its own line, whose branches are statements.
    fn multi_line(held: bool, start: usize, parser: &Parser<'_, impl CharacterSource>) -> Self {
        Condition {
            multi_line: true,
            ..Self::one_line(held, start, parser)
        }
    }

    /// An `%if` in a `;` list, whose branches are `;` lists.
    fn one_line(held: bool, start: usize, parser: &Parser<'_, impl CharacterSource>) -> Self {
        Condition {
            multi_line: false,
            start,
            branch: Branch::If,
            held,
            elif_start: None,
            chosen: false,
            commands: CommandScope::new(parser),
        }
    }

    /// Reads the branches; `ended` is the commands of the branch just read.
    fn step(
        &mut self,
        parser: &mut Parser<'_, impl CharacterSource>,
        ended: Option<ReadCommands>,
    ) -> Result<Step, ParseAbort> {
        let Some(commands) = ended else {
            return self.enter_branch(parser);
        };
        let ReadCommands::Pending(commands) = commands else {
            unreachable!("a condition's branch leaves its commands pending");
        };
        // Step 1: keep the first branch that held, even if empty; reclaim every other branch's suffix.
        if self.held && !self.chosen {
            self.chosen = true;
        } else {
            commands.discard(parser);
        }
        // Step 2: take the next branch or close the scope, preserving tmux's stack reductions.
        if self.branch == Branch::Elif {
            if *parser.peek() == Token::Elif {
                return self.enter_elif(parser);
            }
            // The `%elif` branches end and become one entry.
            if let Some(start) = self.elif_start {
                parser.reduce_to(start);
            }
        }
        match parser.peek() {
            Token::Elif if self.branch == Branch::If => self.enter_elif(parser),
            Token::Else if self.branch != Branch::Else => {
                parser.if_else()?;
                self.branch = Branch::Else;
                self.held = true;
                self.enter_branch(parser)
            }
            Token::Endif => {
                parser.if_close()?;
                parser.reduce_to(self.start);
                Ok(Step::Leave(ReadCommands::Pending(self.commands)))
            }
            _ => Err(parser.syntax_error()),
        }
    }

    fn enter_elif(&mut self, parser: &mut Parser<'_, impl CharacterSource>) -> Result<Step, ParseAbort> {
        self.elif_start
            .get_or_insert(parser.stack_height);
        self.held = parser.if_elif()?;
        self.branch = Branch::Elif;
        self.enter_branch(parser)
    }

    /// Starts the branch being read: statements from the next line on, or a
    /// `;` list.
    fn enter_branch(&self, parser: &mut Parser<'_, impl CharacterSource>) -> Result<Step, ParseAbort> {
        if !self.multi_line {
            return Ok(Step::Enter(Frame::Commands(Commands::new(parser.stack_height, parser))));
        }
        parser.expect(Token::Newline)?;
        let statements = Statements::new(StatementsKind::Branch(self.branch), parser.stack_height, parser);
        Ok(Step::Enter(Frame::Statements(statements)))
    }
}

#[cfg(test)]
mod tests {
    use bstr::BString;

    use super::super::lexer::{BufferInput, FileInput};
    use super::*;
    use crate::app::core::CoreState;
    use crate::command::cmd::{CmdList, CmdListPrint};
    use crate::command::parser::CommandParseInput;
    use crate::environment::Environment;
    use crate::error::Message;

    /// Given plain statements and blocks at every argument position, when lists suspend and resume,
    /// then child storage precedes each contiguous parent range and empty or assignment statements add nothing.
    #[test]
    fn mixed() {
        let core = crate::app::core::test_support::test_core();
        let input = CommandParseInput {
            flags: CmdParseFlags::PARSE_ONLY,
            ..Default::default()
        };
        let context = Context::new(&core, &input);
        let mut parser = Parser::new(
            BufferInput::new(
                b"plain a; next b\ncmd { head h } before { mid { leaf l } } after { end e }\ntail z\n\n%hidden H=1\nA=1\n",
            ),
            &context,
        );
        let tree = parser
            .parse()
            .unwrap();
        assert_eq!(tree.root, 4..8);
        let ranges: Vec<_> = tree
            .commands
            .iter()
            .map(|command| {
                command
                    .words
                    .clone()
            })
            .collect();
        assert_eq!(ranges, [4..6, 6..8, 8..10, 10..12, 0..2, 2..4, 12..18, 18..20]);
        for (index, expected) in [(9, 1..2), (13, 0..1), (15, 2..3), (17, 3..4)] {
            let ParseArgument::Commands(block) = &tree.arguments[index] else {
                panic!("block retained")
            };
            assert_eq!(*block, expected);
        }
        let words: Vec<_> = tree
            .arguments
            .iter()
            .filter_map(|argument| match argument {
                ParseArgument::Value(ArgValue::String(word)) => Some(word.as_slice()),
                _ => None,
            })
            .collect();
        assert_eq!(
            words,
            [
                b"plain".as_slice(),
                b"a",
                b"next",
                b"b",
                b"head",
                b"h",
                b"leaf",
                b"l",
                b"mid",
                b"end",
                b"e",
                b"cmd",
                b"before",
                b"after",
                b"tail",
                b"z"
            ]
        );
        assert!(
            parser
                .pending_words
                .is_empty()
        );
        assert!(
            parser
                .pending_commands
                .is_empty()
        );
    }

    /// Given taken and rejected inline or multiline branches with nested blocks, when statements finish,
    /// then only the chosen words and commands survive and rejected assignments have no effects.
    #[test]
    fn branches() {
        for branch in [
            b"%if 1 cmd { child x } tail %elif 1 cmd { bad { leaf x } } %else cmd { bad x } %endif".as_slice(),
            b"%if 0 cmd { bad { leaf x } } %elif 1 cmd { child x } tail %else cmd { bad x } %endif",
            b"%if 0 cmd { bad { leaf x } } %elif 0 cmd bad %else cmd { child x } tail %endif",
            b"%if 1\ncmd { child x } tail\n%elif 1\ncmd { bad { leaf x } }\n%else\ncmd { bad x }\n%endif",
            b"%if 0\n%hidden H=bad\nA=bad\ncmd { bad { leaf x } }\n%elif 1\ncmd { child x } tail\n%else\ncmd { bad x }\n%endif",
            b"%if 0\ncmd { bad { leaf x } }\n%elif 0\ncmd bad\n%else\ncmd { child x } tail\n%endif",
        ] {
            let core = crate::app::core::test_support::test_core();
            let input = CommandParseInput::default();
            let context = Context::new(&core, &input);
            let source = [b"before p\n".as_slice(), branch, b"\nafter z"].concat();
            let mut parser = Parser::new(BufferInput::new(&source), &context);
            let tree = parser
                .parse()
                .unwrap();
            assert_eq!(tree.root, 1..4);
            let ranges: Vec<_> = tree
                .commands
                .iter()
                .map(|command| {
                    command
                        .words
                        .clone()
                })
                .collect();
            assert_eq!(ranges, [2..4, 0..2, 4..7, 7..9]);
            assert_eq!(
                tree.arguments
                    .len(),
                9
            );
            let ParseArgument::Commands(block) = &tree.arguments[5] else {
                panic!("chosen block retained")
            };
            assert_eq!(*block, 0..1);
            assert!(
                parser
                    .pending_words
                    .is_empty()
            );
            assert!(
                parser
                    .scopes
                    .is_empty()
            );
            let environment = core
                .global_environment()
                .borrow();
            assert!(
                environment
                    .find(b"H")
                    .is_none()
            );
            assert!(
                environment
                    .find(b"A")
                    .is_none()
            );
        }
    }

    /// Given invalid delimiters after a plain or suspended statement, when parsing stops,
    /// then the offending lookahead and its located line remain unchanged.
    #[test]
    fn delimiters() {
        let core = crate::app::core::test_support::test_core();
        let input = CommandParseInput {
            file: Some(BString::from("f.conf")),
            line: 17,
            ..Default::default()
        };
        let context = Context::new(&core, &input);
        for (source, line, close) in [
            (b"cmd a\n}".as_slice(), 18, true),
            (b"cmd { child x }\n}", 18, true),
            (b"cmd a \\\n b }", 18, true),
            (b"{ child x }", 17, false),
        ] {
            let mut parser = Parser::new(BufferInput::new(source), &context);
            let error = parser
                .parse()
                .err()
                .expect("invalid delimiter");
            assert_eq!(error.message(), format!("f.conf:{line}: syntax error").as_bytes());
            assert_eq!(parser.line(), line);
            assert!(matches!(parser.lookahead, Some(Token::CloseBrace)) == close);
            if !close {
                assert!(matches!(parser.lookahead, Some(Token::OpenBrace)));
            }
        }
    }

    /// Given plain and fallback words around block and stack boundaries, when parsed from buffers or
    /// differently chunked files, then raw trees, diagnostics, final lines and stack heights are identical.
    #[test]
    fn sources_equal() {
        use std::fs::File;
        use std::io::BufReader;
        use std::path::Path;

        let core = crate::app::core::test_support::test_core();
        core.global_environment()
            .borrow_mut()
            .set(b"HOME", b"/grammar-home", false);
        core.global_environment()
            .borrow_mut()
            .set(b"VAR", b"value", false);
        let input = CommandParseInput {
            file: Some(BString::from("f.conf")),
            line: 17,
            flags: CmdParseFlags::PARSE_ONLY | CmdParseFlags::NO_ALIAS,
            ..Default::default()
        };
        let context = Context::new(&core, &input);
        let mut corpus: Vec<Vec<u8>> = [
            b"A=1 cmd B=2 C\0=3 D=4\0tail".as_slice(),
            b"cmd a'joined' b\"joined\" c$VAR d~literal e\\x ~/home $VAR",
            b"cmd plain \\400",
            b"cmd a;next b ; last c;",
            b"cmd { child a} tail { child b } last",
            b"cmd a{b # comment\ncmd a#b #comment",
            b"cmd a}tail\ncmd a } tail",
            b"cmd a {b}\ncmd a { b }",
            b"cmd a\r\nb\rc\ncmd a \\\n b # continued\ncmd tail",
            b"%if #{1}\ncmd a b\n%else\ncmd c d\n%endif\ncmd tail",
            b"%if 1 cmd a b %elif 0 cmd c %else cmd d %endif",
            b"cmd a %if 1\ncmd tail",
            b"cmd a { child b { leaf c d } e } f\ncmd tail",
            b"cmd a\0hidden b\0hidden \0tail",
            b"cmd a 'unfinished",
            b"cmd a ${bad-name}",
            b"",
        ]
        .into_iter()
        .map(<[u8]>::to_vec)
        .collect();
        for length in [1, 22, 23, 24, 62, 63, 64, 65, 127, 128, 4097, 8193] {
            let word = vec![b'x'; length];
            corpus.push([b"cmd ".as_slice(), &b" a".repeat(40), b" ", &word].concat());
            corpus.push([b"cmd a ".as_slice(), &word, b"\0hidden b;next c"].concat());
            corpus.push([b"cmd a ".as_slice(), &word, b"'joined' b\r\n"].concat());
        }
        for count in [9995, 9996, 9997] {
            corpus.push([b"cmd".as_slice(), &b" x".repeat(count)].concat());
            corpus.push([b"cmd".as_slice(), &b" x".repeat(count), b" \\\n overflow\nnext"].concat());
        }
        for count in [2498, 2499, 2500] {
            corpus.push(
                [
                    b"bind-key x { "
                        .repeat(count)
                        .as_slice(),
                    b"cmd a b",
                    &b" }".repeat(count),
                ]
                .concat(),
            );
        }

        let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("_ref/tmp")
            .join(format!("grammar-sources-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("scratch directory");
        let path = directory.join("input.conf");
        for (index, bytes) in corpus
            .iter()
            .enumerate()
        {
            std::fs::write(&path, bytes).expect("scratch file");
            let mut buffer = Parser::new(BufferInput::new(bytes), &context);
            let expected = buffer.parse();
            for capacity in [Some(1), Some(2), Some(3), Some(7), None] {
                let file = File::open(&path).expect("scratch file");
                let source = match capacity {
                    Some(capacity) => FileInput::from_reader(BufReader::with_capacity(capacity, file)),
                    None => FileInput::new(file),
                };
                let mut parser = Parser::new(source, &context);
                let actual = parser.parse();
                let case = format!("corpus {index}, capacity {capacity:?}");
                assert_eq!(parser.line(), buffer.line(), "{case}");
                assert_eq!(parser.stack_height, buffer.stack_height, "{case}");
                match (&expected, &actual) {
                    (Err(left), Err(right)) => assert_eq!(left.message(), right.message(), "{case}"),
                    (Ok(left), Ok(right)) => {
                        assert_eq!(left.root, right.root, "{case}");
                        assert_eq!(
                            left.commands
                                .len(),
                            right
                                .commands
                                .len(),
                            "{case}"
                        );
                        for (left, right) in left
                            .commands
                            .iter()
                            .zip(&right.commands)
                        {
                            assert_eq!(left.words, right.words, "{case}");
                        }
                        assert_eq!(
                            left.arguments
                                .len(),
                            right
                                .arguments
                                .len(),
                            "{case}"
                        );
                        for (left, right) in left
                            .arguments
                            .iter()
                            .zip(&right.arguments)
                        {
                            match (left, right) {
                                (
                                    ParseArgument::Value(ArgValue::String(left)),
                                    ParseArgument::Value(ArgValue::String(right)),
                                ) => {
                                    assert_eq!(left, right, "{case}");
                                }
                                (ParseArgument::Commands(left), ParseArgument::Commands(right)) => {
                                    assert_eq!(left, right, "{case}");
                                }
                                _ => panic!("{case}: different argument kinds"),
                            }
                        }
                    }
                    _ => panic!("{case}: only one source rejected the input"),
                }
            }
        }
        std::fs::remove_dir_all(directory).expect("clean scratch directory");
    }

    /// Given Buffer EOF markers inside or after arguments, when collected, then marker consumption
    /// remains non-sticky and does not advance the line or merge the words on either side.
    #[test]
    fn markers() {
        let core = crate::app::core::test_support::test_core();
        let input = CommandParseInput {
            line: 17,
            ..Default::default()
        };
        let context = Context::new(&core, &input);
        for (bytes, words, commands, line) in [
            (b"cmd plain arg\xff".as_slice(), vec![b"cmd".as_slice(), b"plain", b"arg"], 1, 17),
            (b"cmd plain arg\xfftail", vec![b"cmd".as_slice(), b"plain", b"arg", b"tail"], 1, 17),
            (b"cmd plain \xffnext\n", vec![b"cmd".as_slice(), b"plain", b"next"], 2, 18),
        ] {
            let mut parser = Parser::new(BufferInput::new(bytes), &context);
            let tree = parser
                .parse()
                .expect("marker does not reject input");
            assert_eq!(parser.line(), line);
            assert_eq!(
                tree.commands
                    .len(),
                commands
            );
            assert_eq!(
                tree.arguments
                    .len(),
                words.len()
            );
            for (argument, expected) in tree
                .arguments
                .iter()
                .zip(words)
            {
                let ParseArgument::Value(ArgValue::String(word)) = argument else {
                    panic!("word retained");
                };
                assert_eq!(word.as_slice(), expected);
            }
        }
    }

    /// Given name and argument assignments, when words are collected, then only the leading assignment applies.
    #[test]
    fn word_roles() {
        let core = crate::app::core::test_support::test_core();
        let input = CommandParseInput {
            line: 17,
            ..Default::default()
        };
        let context = Context::new(&core, &input);
        let mut parser = Parser::new(BufferInput::new(b"A=1 cmd B=2 C\0=3 D=4\0tail a'joined'"), &context);
        let tree = parser
            .parse()
            .unwrap();
        assert_eq!(parser.line(), 17);
        assert_eq!(tree.root, 0..1);
        assert_eq!(tree.commands[0].words, 0..5);
        for (argument, expected) in tree
            .arguments
            .iter()
            .zip([b"cmd".as_slice(), b"B=2", b"C", b"D=4", b"ajoined"])
        {
            let ParseArgument::Value(ArgValue::String(word)) = argument else {
                panic!("word retained")
            };
            assert_eq!(word.as_slice(), expected);
        }
        let environment = core
            .global_environment()
            .borrow();
        assert_eq!(
            environment
                .find(b"A")
                .unwrap()
                .value()
                .unwrap()
                .as_slice(),
            b"1"
        );
        assert!(
            environment
                .find(b"B")
                .is_none()
        );
        assert!(
            environment
                .find(b"D")
                .is_none()
        );
    }

    /// Given a stack filled by words or blocks, when it exhausts, then the next token has not been read.
    #[test]
    fn limit_token() {
        let core = crate::app::core::test_support::test_core();
        let input = CommandParseInput {
            line: 17,
            flags: CmdParseFlags::PARSE_ONLY,
            ..Default::default()
        };
        let context = Context::new(&core, &input);
        for source in [
            [b"cmd".as_slice(), &b" x".repeat(9996), b" overflow\nnext"].concat(),
            [
                b"bind-key x { "
                    .repeat(2499)
                    .as_slice(),
                b"cmd overflow\nnext",
            ]
            .concat(),
        ] {
            let mut parser = Parser::new(BufferInput::new(&source), &context);
            let error = parser
                .parse()
                .err()
                .expect("stack exhausted on overflow");
            assert_eq!(error.message(), b"memory exhausted");
            assert_eq!(parser.stack_height, PARSER_STACK_LIMIT);
            assert_eq!(parser.line(), 17);
            assert!(
                parser
                    .lookahead
                    .is_none()
            );
            assert!(
                parser
                    .lexer
                    .next_token(&mut parser.pending_words)
                    .is_ok_and(|token| token == Token::Newline)
            );
            assert_eq!(parser.line(), 17);
            assert!(
                parser
                    .lexer
                    .next_token(&mut parser.pending_words)
                    .is_ok_and(|token| token == Token::Word)
            );
            assert_eq!(
                parser
                    .take_word()
                    .as_slice(),
                b"next"
            );
            assert_eq!(parser.line(), 18);
        }
    }

    /// Given a continuation followed by a rejected escape, when collected as an argument, then its diagnostic wins.
    #[test]
    fn word_error() {
        let core = crate::app::core::test_support::test_core();
        let input = CommandParseInput {
            file: Some(BString::from("f.conf")),
            line: 17,
            ..Default::default()
        };
        let context = Context::new(&core, &input);
        let mut parser = Parser::new(BufferInput::new(b"cmd plain \\\n\\400"), &context);
        let error = parser
            .parse()
            .err()
            .expect("invalid escape rejected");
        assert_eq!(error.message(), b"f.conf:18: invalid octal escape");
        assert!(matches!(parser.lookahead, Some(Token::Error)));
        assert_eq!(parser.line(), 18);
    }

    mod arena {
        use super::*;

        fn parse(core: &CoreState, source: &[u8]) -> ParseTree {
            let input = CommandParseInput {
                flags: CmdParseFlags::PARSE_ONLY | CmdParseFlags::NO_ALIAS,
                ..Default::default()
            };
            let context = Context::new(core, &input);
            Parser::new(BufferInput::new(source), &context)
                .parse()
                .unwrap()
        }

        /// Given sibling and nested blocks, when parsed, then every list and command has contiguous storage.
        #[test]
        fn ranges() {
            let core = crate::app::core::test_support::test_core();
            let tree = parse(
                &core,
                b"if-shell -F 1 { send-keys left ; bind-key x { send-keys deep } ; send-keys right } { send-keys other }\nsend-keys tail",
            );
            assert_eq!(
                tree.commands
                    .len(),
                7
            );
            assert_eq!(
                tree.arguments
                    .len(),
                18
            );
            assert_eq!(tree.root, 5..7);
            assert_eq!(tree.commands[5].words, 11..16);
            assert_eq!(tree.commands[6].words, 16..18);
            let ParseArgument::Commands(first) = &tree.arguments[14] else {
                panic!("first block retained");
            };
            let ParseArgument::Commands(second) = &tree.arguments[15] else {
                panic!("second block retained");
            };
            assert_eq!(*first, 1..4);
            assert_eq!(*second, 4..5);
            let ParseArgument::Commands(inner) = &tree.arguments[6] else {
                panic!("nested block retained");
            };
            assert_eq!(*inner, 0..1);
            assert_eq!(tree.commands[0].words, 2..4);
        }

        /// Given discarded nested commands, when lists clear or branches end, then only retained arenas remain.
        #[test]
        fn discard() {
            let core = crate::app::core::test_support::test_core();
            let prefix = b"bind-key x { send-keys retained }\n";
            let suffixes: &[&[u8]] = &[
                b"bind-key y { bind-key z { send-keys discarded } } ; A=1\nsend-keys after",
                b"%if 0\n%if 1\nbind-key y { bind-key z { send-keys discarded } }\n%endif\n%endif\nsend-keys after",
                b"%if 1\nsend-keys after\n%elif 1\nbind-key y { bind-key z { send-keys discarded } }\n%else\nbind-key y { send-keys discarded }\n%endif",
            ];
            for suffix in suffixes {
                let tree = parse(&core, &[prefix.as_slice(), suffix].concat());
                assert_eq!(
                    tree.commands
                        .len(),
                    3
                );
                assert_eq!(
                    tree.arguments
                        .len(),
                    7
                );
                assert_eq!(tree.root, 1..3);
                assert_eq!(
                    tree.commands[2].words,
                    5..7,
                    "rejected branches do not leave storage after the tail"
                );
                let ParseArgument::Value(ArgValue::String(last)) = &tree.arguments[6] else {
                    panic!("last word retained");
                };
                assert_eq!(last.as_slice(), b"after");
            }
        }

        /// Given an empty first branch that held, when a later branch also holds, then the empty choice wins.
        #[test]
        fn empty_branch() {
            let core = crate::app::core::test_support::test_core();
            let tree = parse(
                &core,
                b"send-keys before ; %if 1 A=1 %elif 1 bind-key y { send-keys discarded } %endif ; send-keys after",
            );
            assert_eq!(
                tree.commands
                    .len(),
                2
            );
            assert_eq!(
                tree.arguments
                    .len(),
                4
            );
            assert_eq!(tree.root, 0..2);
            for (index, expected) in [(1, b"before".as_slice()), (3, b"after")] {
                let ParseArgument::Value(ArgValue::String(word)) = &tree.arguments[index] else {
                    panic!("only commands surrounding the condition remain");
                };
                assert_eq!(word.as_slice(), expected);
            }
        }
    }

    /// Given a lexer diagnostic recorded first, when a syntax error follows, then the first one is kept.
    #[test]
    fn first_error_kept() {
        // Given
        let core = crate::app::core::test_support::test_core();
        let input = CommandParseInput {
            line: 4,
            ..CommandParseInput::default()
        };
        let context = Context::new(&core, &input);
        let mut parser = Parser::new(BufferInput::new(b""), &context);
        // When
        parser.record(CommandError::SyntaxOctalEscapeInvalid);
        parser.record(CommandError::SyntaxInvalid);
        // Then
        let error = parser
            .error
            .expect("the first error is recorded");
        assert_eq!(error.message(), b"invalid octal escape");
    }

    /// Grammar rules of tmux's bison parser written out where the transcript
    /// keeps only a hash. Expected values come from the table-driven parser.
    mod rules {
        use super::*;

        /// Parses `source` as config file `f.conf` from line 1: the line the
        /// parse ends on, or its diagnostic.
        fn parse_at(core: &CoreState, source: &[u8], flags: CmdParseFlags) -> Result<u32, Vec<u8>> {
            let mut input = CommandParseInput {
                flags,
                file: Some(BString::from("f.conf")),
                line: 1,
                ..Default::default()
            };
            match CmdList::parse_config(core, source, &mut input) {
                Ok(_) => Ok(input.line),
                Err(error) => Err(error.message()),
            }
        }

        /// Parses `source` as one command string: the commands printed, or the diagnostic.
        fn parse_text(core: &CoreState, source: &[u8]) -> Result<Vec<u8>, Vec<u8>> {
            match CmdList::parse(core, source, None) {
                Ok(list) => Ok(list.print(CmdListPrint::empty())),
                Err(error) => Err(error.message()),
            }
        }

        fn reset_environment(core: &CoreState) {
            *core
                .global_environment()
                .borrow_mut() = Environment::default();
        }

        /// Every variable the global environment holds, with its value.
        fn variables(core: &CoreState) -> Vec<(Vec<u8>, Vec<u8>)> {
            let environment = core
                .global_environment()
                .borrow();
            environment
                .entries()
                .map(|entry| {
                    let value = entry
                        .value()
                        .unwrap_or_default();
                    (
                        entry
                            .name()
                            .to_vec(),
                        value.to_vec(),
                    )
                })
                .collect()
        }

        /// `bind-key x {` holds four parser stack entries; `extra` more words
        /// on the first one leave 9997 + `extra` entries before `rest`.
        fn blocks_near_limit(extra: usize, rest: &[u8]) -> Vec<u8> {
            [
                b"bind-key x".to_vec(),
                b" y".repeat(extra),
                b" { ".to_vec(),
                b"bind-key x { ".repeat(2498),
                rest.to_vec(),
            ]
            .concat()
        }

        fn shown(bytes: &[u8]) -> String {
            bytes
                .escape_ascii()
                .to_string()
        }

        /// Given each nesting shape at the deepest level tmux's parser stack
        /// holds, when one more level is added, then the parse fails with
        /// `memory exhausted` at the line it reached.
        #[test]
        fn stack_limit_per_shape() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let flags = CmdParseFlags::PARSE_ONLY | CmdParseFlags::NO_ALIAS;
            type Shape = fn(usize) -> Vec<u8>;
            let shapes: [(&str, Shape, usize, u32, &[u8]); 7] = [
                (
                    "one-line %if",
                    |n| [b"%if 1 ".repeat(n), b"send-keys".to_vec(), b" %endif".repeat(n)].concat(),
                    9996,
                    1,
                    b"f.conf:1: memory exhausted",
                ),
                (
                    "multi-line %if",
                    |n| [b"%if 1\n".repeat(n), b"send-keys\n".to_vec(), b"%endif\n".repeat(n)].concat(),
                    4998,
                    4999,
                    b"f.conf:5000: memory exhausted",
                ),
                (
                    "{ }",
                    |n| [b"bind-key x { ".repeat(n), b"send-keys".to_vec(), b" }".repeat(n)].concat(),
                    2499,
                    1,
                    b"f.conf:1: memory exhausted",
                ),
                (
                    "{ } over lines",
                    |n| [b"bind-key x {\n".repeat(n), b"send-keys\n".to_vec(), b"}\n".repeat(n)].concat(),
                    1999,
                    2000,
                    b"f.conf:2000: memory exhausted",
                ),
                (
                    "arguments",
                    |n| [b"send-keys".to_vec(), b" x".repeat(n)].concat(),
                    9996,
                    1,
                    b"f.conf:1: memory exhausted",
                ),
                (
                    "multi-line %elif",
                    |n| {
                        [b"%if 0\nsend-keys\n".to_vec(), b"%elif 0\nsend-keys\n".repeat(n), b"%endif".to_vec()]
                            .concat()
                    },
                    3331,
                    6665,
                    b"f.conf:6666: memory exhausted",
                ),
                (
                    "one-line %elif",
                    |n| {
                        [b"%if 0 send-keys".to_vec(), b" %elif 0 send-keys".repeat(n), b" %endif".to_vec()]
                            .concat()
                    },
                    4997,
                    1,
                    b"f.conf:1: memory exhausted",
                ),
            ];
            for (shape, source, deepest, end_line, error) in shapes {
                // When / Then
                assert_eq!(parse_at(&core, &source(deepest), flags), Ok(end_line), "{shape} x{deepest}");
                assert_eq!(parse_at(&core, &source(deepest + 1), flags), Err(error.to_vec()), "{shape} deeper");
            }
        }

        /// Given a parser stack one or two entries short of the limit, when the
        /// next step is an empty rule or an assignment word, then the limit is
        /// checked before the syntax error that follows and before the
        /// assignment applies.
        #[test]
        fn limit_counts_every_step() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let cases: [(usize, &[u8], &[u8], bool); 5] = [
                (1, b";", b"f.conf:1: syntax error", false),
                (2, b";", b"f.conf:1: memory exhausted", false),
                (0, b"PIN=1 send-keys", b"f.conf:1: syntax error", true),
                (1, b"PIN=1 send-keys", b"f.conf:1: memory exhausted", true),
                (2, b"PIN=1 send-keys", b"f.conf:1: memory exhausted", false),
            ];
            for (extra, rest, error, assigned) in cases {
                reset_environment(&core);
                // When
                let result = parse_at(&core, &blocks_near_limit(extra, rest), CmdParseFlags::NO_ALIAS);
                // Then
                let case = format!("extra {extra} then {}", shown(rest));
                assert_eq!(result, Err(error.to_vec()), "{case}");
                let expected = if assigned {
                    vec![(b"PIN".to_vec(), b"1".to_vec())]
                } else {
                    Vec::new()
                };
                assert_eq!(variables(&core), expected, "{case}");
            }
        }

        /// Given assignments among commands, when parsed, then each applies as
        /// soon as its word is read: later words see the new value, a word
        /// that expands to `NAME=value` assigns, and a syntax error keeps the
        /// assignments made before it.
        #[test]
        fn assignments_apply_as_read() {
            // Given
            let core = crate::app::core::test_support::test_core();
            /// A source, its printed commands or diagnostic, and the variables it leaves.
            type Case =
                (&'static [u8], Result<&'static [u8], &'static [u8]>, &'static [(&'static [u8], &'static [u8])]);
            let cases: [Case; 5] = [
                (b"A=1 send-keys $A ; send-keys $A", Ok(b"send-keys 1 ; send-keys 1"), &[(b"A", b"1")]),
                (b"A=1 B=2", Err(b"syntax error"), &[(b"A", b"1")]),
                (b"X=A=1\n$X send-keys $A", Ok(b"send-keys 1"), &[(b"A", b"1"), (b"X", b"A=1")]),
                (
                    b"if-shell -F 1 { A=2 } ; send-keys $A",
                    Ok(b"if-shell -F 1 {  } ; send-keys 2"),
                    &[(b"A", b"2")],
                ),
                (b"%if 0 A=1 %else B=1 %endif", Ok(b""), &[(b"B", b"1")]),
            ];
            for (source, expected, assigned) in cases {
                reset_environment(&core);
                // When
                let result = parse_text(&core, source);
                // Then
                let case = shown(source);
                assert_eq!(
                    result,
                    expected
                        .map(<[u8]>::to_vec)
                        .map_err(<[u8]>::to_vec),
                    "{case}"
                );
                let expected: Vec<_> = assigned
                    .iter()
                    .map(|(name, value)| (name.to_vec(), value.to_vec()))
                    .collect();
                assert_eq!(variables(&core), expected, "{case}");
            }
        }

        /// Given a `;` list, when one of its commands is empty (an assignment)
        /// or in a `%if` branch not taken, then the commands before it are
        /// dropped as well; a one-line `%if` in the list drops nothing.
        #[test]
        fn empty_command_drops_list() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let cases: [(&[u8], &[u8]); 4] = [
                (b"send-keys a ; A=1 ; send-keys b", b"send-keys b"),
                (b"send-keys a ; A=1", b""),
                (b"%if 0 send-keys a ; send-keys b %endif ; send-keys c", b"send-keys c"),
                (
                    b"send-keys a ; %if 0 send-keys b %else send-keys c %endif ; send-keys d",
                    b"send-keys a ; send-keys c ; send-keys d",
                ),
            ];
            for (source, expected) in cases {
                // When / Then
                assert_eq!(parse_text(&core, source), Ok(expected.to_vec()), "{}", shown(source));
            }
        }
    }

    /// Given a word lookahead, when peeked repeatedly or command storage is discarded, then its tail stays intact.
    #[test]
    fn lookahead_tail() {
        let core = crate::app::core::test_support::test_core();
        let input = CommandParseInput::default();
        let context = Context::new(&core, &input);
        let mut parser = Parser::new(BufferInput::new(b"cmd A=1"), &context);
        let scope = CommandScope::new(&parser);
        for _ in 0..3 {
            assert!(matches!(parser.peek(), Token::Word));
            assert_eq!(
                parser
                    .pending_words
                    .len(),
                1
            );
        }
        parser
            .shift()
            .ok()
            .expect("name shifted");
        assert!(matches!(parser.peek(), Token::Assignment));
        scope.discard(&mut parser);
        assert_eq!(
            parser
                .pending_words
                .len(),
            2
        );
        assert_eq!(
            parser
                .take_word()
                .as_slice(),
            b"A=1"
        );
        parser
            .shift()
            .ok()
            .expect("assignment shifted");
        assert!(matches!(parser.peek(), Token::Newline));
        assert_eq!(
            parser
                .pending_words
                .len(),
            1
        );
        let ParseArgument::Value(ArgValue::String(name)) = &parser.pending_words[0] else {
            panic!("command name retained");
        };
        assert_eq!(name.as_slice(), b"cmd");
    }

    /// Given a word rejected after a keyword or assignment, when parsing aborts, then its payload remains at the tail.
    #[test]
    fn rejected_tail() {
        let core = crate::app::core::test_support::test_core();
        let input = CommandParseInput::default();
        let context = Context::new(&core, &input);
        for (source, token, expected) in [
            (b"%hidden word".as_slice(), Token::Word, b"word".as_slice()),
            (b"%if A=1", Token::Assignment, b"A=1"),
            (b"A=1 B=2", Token::Assignment, b"B=2"),
            (b"%if 1 cmd %else #{1}", Token::Format, b"#{1}"),
        ] {
            let mut parser = Parser::new(BufferInput::new(source), &context);
            assert_eq!(
                parser
                    .parse()
                    .err()
                    .expect("syntax error")
                    .message(),
                b"syntax error"
            );
            assert!(
                parser
                    .lookahead
                    .as_ref()
                    .is_some_and(|lookahead| *lookahead == token)
            );
            assert_eq!(
                parser
                    .pending_words
                    .len(),
                1
            );
            assert_eq!(
                parser
                    .take_word()
                    .as_slice(),
                expected
            );
        }
    }
}
