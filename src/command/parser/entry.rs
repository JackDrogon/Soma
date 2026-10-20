//! Command-context admission for command text, configuration sources and argv.

use std::fs::File;
use std::rc::Rc;

use super::CommandParseInput;
use crate::command::CommandBorrow;
use crate::command::queue::queues::CommandQueues;
use crate::command::table::cmd_get_alias;
use crate::command::target::{FindFlags, FindState};
use crate::config::options::OptionDef;
use crate::format::{FormatFlags, FormatTag, FormatTree, format_true};
use crate::kernel::error::Result;
use crate::kernel::model_key::ClientKey;
use crate::kernel::queue_item::QueueItemId;
use crate::language::{ArgValue, CmdList, CmdParseFlags};
use crate::parser::context::{BuildReply, BuildStep, Builder, Context as ParseContext};
use crate::parser::grammar::{GrammarState, GrammarStep, Parser};
use crate::parser::lexer::{CharacterSource, FileInput, Source};
use crate::parser::parse_tree::ParseTree;
use crate::platform::bytes::c_string_bytes;
use crate::platform::log::LogBytes;
use bstr::BString;

/// Parses command text up to its first NUL as one group, using default input when none is given.
pub(crate) fn parse(
    command: CommandBorrow<'_>,
    text: &[u8],
    input: Option<&mut CommandParseInput>,
) -> Result<Rc<CmdList>> {
    let text = crate::platform::bytes::c_string_bytes(text);
    let mut default_input = CommandParseInput::default();
    let input = input.unwrap_or(&mut default_input);
    let mut context = Context::new(command, input);
    *context
        .state
        .flags_mut() |= CmdParseFlags::ONE_GROUP;
    let result = context.parse_buffer(text);
    context.write_back(input);
    result
}

/// Compiles a scalar schema default at the caller's original admission point; invalid defaults stay unset.
pub fn parse_default(command: CommandBorrow<'_>, definition: &OptionDef) -> Option<Rc<CmdList>> {
    let bytes = definition.default_command()?;
    parse(command, bytes, None).ok()
}

/// Parses config text held in memory, a group per line.
pub(crate) fn parse_config(
    command: CommandBorrow<'_>,
    bytes: &[u8],
    input: &mut CommandParseInput,
) -> Result<Rc<CmdList>> {
    let mut context = Context::new(command, input);
    let result = context.parse_buffer(bytes);
    context.write_back(input);
    result
}

/// Parses and closes a whole config file, retaining the original per-line groups.
pub(crate) fn parse_config_file(
    command: CommandBorrow<'_>,
    file: File,
    input: &mut CommandParseInput,
) -> Result<Rc<CmdList>> {
    let mut context = Context::new(command, input);
    let result = context.parse_source(Source::file(file));
    context.write_back(input);
    result
}

/// Builds the commands an argv spells, as the client and `bind-key` pass them.
pub fn parse_arguments(
    command: CommandBorrow<'_>,
    values: &[ArgValue],
    input: Option<&mut CommandParseInput>,
) -> Result<Rc<CmdList>> {
    let mut default_input = CommandParseInput::default();
    let input = input.unwrap_or(&mut default_input);
    let mut context = Context::new(command, input);
    let commands = ParseTree::split_arguments(
        values,
        context
            .state
            .line(),
    );
    let result = context
        .build(commands)
        .map(Rc::new);
    context.write_back(input);
    result
}

/// Synchronous application driver: language continuations never retain a root or an output callback.
pub(crate) struct Context<'a> {
    command: CommandBorrow<'a>,
    state: ParseContext<'a>,
    item: Option<QueueItemId>,
    client: Option<ClientKey>,
    target: FindState,
}

impl<'a> Context<'a> {
    /// Admits pure parser data and keeps only application effects in this driver.
    pub(crate) fn new(command: CommandBorrow<'a>, input: &CommandParseInput) -> Self {
        let mux = command.mux();
        let clients = command.clients();
        let file = input
            .file
            .as_ref()
            .map(|file| Rc::from(c_string_bytes(file)));
        Self {
            command,
            state: ParseContext::new(
                mux.globals()
                    .global_environment(),
                mux.widths(),
                clients
                    .queue()
                    .list_groups(),
                input.flags,
                file,
                input.line,
                input
                    .item
                    .is_some()
                    && input
                        .flags
                        .contains(CmdParseFlags::VERBOSE),
            ),
            item: input.item,
            client: input.client,
            target: input.target,
        }
    }

    /// Writes flags and the final source/build line back even after a failed parse.
    fn write_back(self, input: &mut CommandParseInput) {
        input.flags = self
            .state
            .flags();
        input.line = self
            .state
            .line();
    }

    /// Answers each condition at its original token boundary, before the next lexer read.
    pub(crate) fn parse_characters(&self, parser: &mut Parser<'_, impl CharacterSource>) -> Result<ParseTree> {
        let mut state = GrammarState::new(parser);
        let mut reply = None;
        loop {
            match parser.step(&mut state, reply.take()) {
                GrammarStep::NeedFormat(bytes) => reply = Some(format_true(&self.expand_format(&bytes))),
                GrammarStep::Done(result) => return result,
            }
        }
    }

    /// Selects source specialization before token loops; no environment borrow guard crosses a suspension.
    pub(crate) fn parse(&mut self, source: Source<'_>) -> Result<ParseTree> {
        let (result, line) = match source {
            Source::Buffer(buffer) => {
                let mut parser = Parser::new(buffer, &self.state);
                let result = self.parse_characters(&mut parser);
                (result, parser.line())
            }
            Source::File(file) => self.parse_file(file),
        };
        self.state
            .set_line(line);
        result
    }

    // Keep the file grammar's instantiation out of the buffer parser's hot code window.
    #[cold]
    #[inline(never)]
    fn parse_file(&self, file: FileInput) -> (Result<ParseTree>, u32) {
        let mut parser = Parser::new(file, &self.state);
        let result = self.parse_characters(&mut parser);
        (result, parser.line())
    }

    /// Parses and builds without retaining a file or source beyond this synchronous call.
    fn parse_source(&mut self, source: Source<'_>) -> Result<Rc<CmdList>> {
        let commands = self.parse(source)?;
        self.build(commands)
            .map(Rc::new)
    }

    /// Empty buffers bypass grammar as before and still consume one list group.
    pub(crate) fn parse_buffer(&mut self, bytes: &[u8]) -> Result<Rc<CmdList>> {
        if bytes.is_empty() {
            return Ok(Rc::new(CmdList::new(
                self.state
                    .groups(),
                self.state
                    .widths(),
            )));
        }
        self.parse_source(Source::buffer(bytes))
    }

    /// Builds language values while answering only alias and diagnostic requests.
    pub(crate) fn build(&mut self, tree: ParseTree) -> Result<CmdList> {
        let mut builder = Builder::new(&self.state, tree);
        let result = self.build_with(&mut builder)?;
        Ok(Rc::into_inner(result).expect("the root list was never shared"))
    }

    /// Effects happen before the continuation that advances a source line or delivers a nested list.
    pub(crate) fn build_with(&mut self, builder: &mut Builder) -> Result<Rc<CmdList>> {
        let mut reply = BuildReply::Start;
        loop {
            reply = match builder.step(&mut self.state, reply) {
                BuildStep::NeedAlias(name) => BuildReply::Alias(self.parse_alias(&name)),
                BuildStep::EmitDiagnostic(bytes) => {
                    let item = self
                        .item
                        .expect("diagnostics were enabled only for a queue item");
                    CommandQueues::new(self.command)
                        .item(item)
                        .print_fmt(|message| message.bytes(&bytes));
                    BuildReply::Diagnostic
                }
                BuildStep::Done(result) => return result,
            };
        }
    }

    /// Reads live aliases only at command entry, releasing options before alias grammar effects.
    fn parse_alias(&mut self, name: &[u8]) -> Result<Option<ParseTree>> {
        let mux = self
            .command
            .mux();
        let options = mux
            .globals()
            .global_options();
        let aliases = options
            .borrow()
            .array_items(b"command-alias");
        let Some(alias) = cmd_get_alias(aliases, name) else {
            return Ok(None);
        };
        crate::log_debug!(
            "cmd_parse_expand_alias: {} alias {} = {}",
            self.state
                .line(),
            LogBytes::new(name),
            LogBytes::new(&alias)
        );
        self.parse(Source::buffer(&alias))
            .map(Some)
    }

    /// Evaluates against the explicit target while valid, otherwise the invoking client's current target.
    pub(crate) fn expand_format(&self, format: &[u8]) -> BString {
        let command = self.command;
        let clients = command.clients();
        let mut found = FindState::default();
        let target = if self
            .target
            .is_valid(command)
        {
            &self.target
        } else {
            command
                .mux()
                .with_registry_and_pane_process(|models, processes| {
                    clients.with_clients(|clients| {
                        found.fill_from_client(models, processes, clients, self.client, FindFlags::empty())
                    })
                });
            &found
        };
        let mut tree = match self.item {
            Some(item) => {
                FormatTree::new(command.formats(), self.client, item, FormatTag::None, FormatFlags::NO_JOBS)
            }
            None => FormatTree::new_no_jobs(
                command.formats(),
                self.client,
                None,
                FormatTag::None,
                FormatFlags::NO_JOBS,
            ),
        };
        tree.defaults(self.client, target.session_key(), target.winlink_key(), target.pane_key());
        tree.expand(format)
    }
}
