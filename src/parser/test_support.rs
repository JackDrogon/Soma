//! The parser's own test driver: it answers the grammar's and the builder's suspensions from values a test chose
//! (scripted condition answers and an alias table), where an application driver answers them from live state.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use bstr::{BString, ByteSlice};

use crate::kernel::environment::Environment;
use crate::kernel::error::Result;
use crate::language::test_support::LanguageFixture;
use crate::language::{CmdList, CmdParseFlags};
use crate::parser::context::{BuildReply, BuildStep, Builder, Context};
use crate::parser::grammar::{GrammarState, GrammarStep, Parser};
use crate::parser::lexer::{CharacterSource, Source};
use crate::parser::parse_tree::ParseTree;

/// The role state a parse reads (environment, list groups, widths) and the answers an application would give.
pub(crate) struct ParserFixture {
    language: LanguageFixture,
    environment: RefCell<Environment>,
    /// Exact condition bytes and their truth; a condition without an answer is a test error, not a guess.
    conditions: RefCell<BTreeMap<BString, bool>>,
    aliases: RefCell<BTreeMap<BString, BString>>,
}

impl ParserFixture {
    /// An empty environment and alias table, with the conditions `0` false and `1` true.
    pub(crate) fn new() -> Self {
        Self {
            language: LanguageFixture::new(),
            environment: RefCell::new(Environment::default()),
            conditions: RefCell::new(BTreeMap::from([(BString::from("0"), false), (BString::from("1"), true)])),
            aliases: RefCell::new(BTreeMap::new()),
        }
    }

    /// The environment cell every context built here reads and assigns.
    pub(crate) fn environment(&self) -> &RefCell<Environment> {
        &self.environment
    }

    /// Makes `condition` (the expanded `%if` bytes as the grammar asks for them) evaluate to `value`.
    pub(crate) fn answer_condition(&self, condition: &[u8], value: bool) {
        self.conditions
            .borrow_mut()
            .insert(BString::from(condition), value);
    }

    /// Makes `name` an alias for `text`, as one `command-alias` entry `name=text` would.
    pub(crate) fn set_alias(&self, name: &[u8], text: &[u8]) {
        self.aliases
            .borrow_mut()
            .insert(BString::from(name), BString::from(text));
    }

    /// Parse input over this fixture's state; diagnostics stay off, as for input without a queue item.
    pub(crate) fn context(&self, flags: CmdParseFlags, file: Option<&[u8]>, line: u32) -> Context<'_> {
        Context::new(
            &self.environment,
            self.language
                .widths(),
            self.language
                .groups(),
            flags,
            file.map(Rc::from),
            line,
            false,
        )
    }

    /// Runs the grammar to the end, answering each condition from the table at its token boundary.
    pub(crate) fn parse_characters(&self, parser: &mut Parser<'_, impl CharacterSource>) -> Result<ParseTree> {
        let mut state = GrammarState::new(parser);
        let mut reply = None;
        loop {
            match parser.step(&mut state, reply.take()) {
                GrammarStep::NeedFormat(condition) => reply = Some(self.condition(&condition)),
                GrammarStep::Done(result) => return result,
            }
        }
    }

    /// The scripted truth of `condition`.
    fn condition(&self, condition: &[u8]) -> bool {
        let answer = self
            .conditions
            .borrow()
            .get(condition.as_bstr())
            .copied();
        answer.unwrap_or_else(|| panic!("no scripted answer for condition {:?}", condition.as_bstr()))
    }

    /// Parses `source`, then records the line it reached in `context`, as the application drivers do.
    pub(crate) fn parse(&self, context: &mut Context<'_>, source: Source<'_>) -> Result<ParseTree> {
        let (result, line) = match source {
            Source::Buffer(buffer) => self.parse_input(context, buffer),
            Source::File(file) => self.parse_input(context, file),
        };
        context.set_line(line);
        result
    }

    /// The grammar's result for `input` and the line it reached.
    fn parse_input(&self, context: &Context<'_>, input: impl CharacterSource) -> (Result<ParseTree>, u32) {
        let mut parser = Parser::new(input, context);
        let result = self.parse_characters(&mut parser);
        (result, parser.line())
    }

    /// Builds `tree`; the caller holds the only share of the list.
    pub(crate) fn build(&self, context: &mut Context<'_>, tree: ParseTree) -> Result<CmdList> {
        let mut builder = Builder::new(context, tree);
        let list = self.build_with(context, &mut builder)?;
        Ok(Rc::into_inner(list).expect("the root list was never shared"))
    }

    /// Runs `builder` to the end, answering each alias request from the table.
    pub(crate) fn build_with(&self, context: &mut Context<'_>, builder: &mut Builder) -> Result<Rc<CmdList>> {
        let mut reply = BuildReply::Start;
        loop {
            reply = match builder.step(context, reply) {
                BuildStep::NeedAlias(name) => BuildReply::Alias(self.alias(context, &name)),
                BuildStep::EmitDiagnostic(_) => unreachable!("fixture contexts are built without diagnostics"),
                BuildStep::Done(result) => return result,
            };
        }
    }

    /// The parsed text of `name`'s alias, if it has one; the table borrow ends before the grammar runs.
    fn alias(&self, context: &mut Context<'_>, name: &[u8]) -> Result<Option<ParseTree>> {
        let text = self
            .aliases
            .borrow()
            .get(name.as_bstr())
            .cloned();
        let Some(text) = text else {
            return Ok(None);
        };
        self.parse(context, Source::buffer(&text))
            .map(Some)
    }

    /// Parses and builds `bytes` as one source.
    pub(crate) fn parse_buffer(&self, context: &mut Context<'_>, bytes: &[u8]) -> Result<Rc<CmdList>> {
        let tree = self.parse(context, Source::buffer(bytes))?;
        self.build(context, tree)
            .map(Rc::new)
    }
}
