//! The commands the grammar reads, and their building into a [`CmdList`]: aliases expanded, `{ }` blocks built
//! into lists of their own, and commands grouped by the line they were read on.

use std::io::Write as _;
use std::mem;
use std::ops::Range;
use std::rc::Rc;

use super::lexer::Source;
use super::{CmdParseFlags, Context};
use crate::app::log::LogBytes;
use crate::command::arguments::{ArgString, ArgValue};
use crate::command::cmd::{CmdList, CmdListPrint, Command, cmd_get_alias};
use crate::command::cmd_queue::QueueItemId;
use crate::command::command_queues::CommandQueues;
use crate::platform::bytes::c_string_bytes;

/// One parse's flat storage. Every list and command owns a disjoint range;
/// block edges are indices, so abandoning or dropping raw syntax cannot recurse.
#[derive(Default)]
pub(super) struct ParseTree {
    pub(super) commands: Vec<ParseCommand>,
    pub(super) arguments: Vec<ParseArgument>,
    pub(super) root: Range<usize>,
}

/// One command as the grammar read it, before its name is looked up.
#[derive(Default)]
pub(super) struct ParseCommand {
    line: u32,
    pub(super) words: Range<usize>,
}

/// One word of a [`ParseCommand`].
#[derive(Default)]
pub(super) enum ParseArgument {
    /// A slot whose value the builder has moved out.
    #[default]
    Empty,
    /// A word or an already-built command list ([`CmdList::from_arguments`]).
    Value(ArgValue),
    /// A `{ }` block, built into a command list along with its command.
    Commands(Range<usize>),
}

impl ParseCommand {
    pub(super) fn new(line: u32, words: Range<usize>) -> Self {
        ParseCommand {
            line,
            words,
        }
    }
}

impl ParseTree {
    /// Splits an argv into commands, all on `line`.
    pub(super) fn split_arguments(values: &[ArgValue], line: u32) -> Self {
        // A word ending in `;` ends a command; `\;` at the end is a literal `;`.
        let mut tree = Self::default();
        let mut start = 0;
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
                        tree.arguments
                            .push(ParseArgument::Value(ArgValue::String(ArgString::from(word))));
                    }
                }
                ArgValue::Commands(list) => {
                    tree.arguments
                        .push(ParseArgument::Value(ArgValue::Commands(Rc::clone(list))));
                }
                ArgValue::None => crate::fatalx!("unknown argument type"),
            }
            if end {
                let end = tree
                    .arguments
                    .len();
                tree.commands
                    .push(ParseCommand::new(line, start..end));
                start = end;
            }
        }
        let end = tree
            .arguments
            .len();
        if start != end {
            tree.commands
                .push(ParseCommand::new(line, start..end));
        }
        tree.root = 0..tree
            .commands
            .len();
        tree
    }

    /// Imports an alias's indices once, then appends the using command's extra words.
    /// Rebased block edges let both parses share the builder's arena without copying subtrees.
    fn splice_alias(&mut self, mut alias: Self, extra: Range<usize>) -> Range<usize> {
        // Step 1: rebase the alias before moving its storage; the using command's indices stay valid.
        let command_offset = self
            .commands
            .len();
        let word_offset = self
            .arguments
            .len();
        for command in &mut alias.commands {
            command
                .words
                .start += word_offset;
            command
                .words
                .end += word_offset;
        }
        for argument in &mut alias.arguments {
            if let ParseArgument::Commands(block) = argument {
                block.start += command_offset;
                block.end += command_offset;
            }
        }
        let Range {
            start,
            end,
        } = alias.root;
        let root = start + command_offset..end + command_offset;
        self.commands
            .append(&mut alias.commands);
        self.arguments
            .append(&mut alias.arguments);

        // Step 2: only the last top-level command receives extra words. Usually its words are the tail;
        // keep the splice correct even if storage after that command was not part of the selected root.
        let words = &mut self.commands[root.end - 1].words;
        let tail = self
            .arguments
            .len();
        if words.end != tail {
            for index in words.clone() {
                let word = mem::take(&mut self.arguments[index]);
                self.arguments
                    .push(word);
            }
            words.start = tail;
        }
        for index in extra {
            let word = mem::take(&mut self.arguments[index]);
            self.arguments
                .push(word);
        }
        words.end = self
            .arguments
            .len();
        root
    }

    /// Logs every word as `prefix command:argument: word`; a block's commands
    /// are logged under their own `prefix command:argument`.
    fn log(&self, commands: Range<usize>, prefix: &[u8]) {
        // Each nested build logs its subtree; a closed log must not walk any of it.
        if !crate::app::log::log_enabled() {
            return;
        }
        let mut prefix = prefix.to_vec();
        let mut frames = vec![LogFrame::new(&self.commands[commands], prefix.len())];
        while let Some(frame) = frames.last_mut() {
            let Some((command_index, argument_index, argument)) = frame.next_argument(&self.arguments) else {
                prefix.truncate(frame.prefix_len);
                frames.pop();
                continue;
            };
            match argument {
                ParseArgument::Value(ArgValue::String(string)) => {
                    crate::log_debug!(
                        "{} {command_index}:{argument_index}: {}",
                        LogBytes(&prefix),
                        LogBytes(string)
                    );
                }
                ParseArgument::Commands(block) => {
                    let prefix_len = prefix.len();
                    write!(prefix, " {command_index}:{argument_index}").expect("writing to a Vec succeeds");
                    frames.push(LogFrame::new(&self.commands[block.clone()], prefix_len));
                }
                ParseArgument::Value(ArgValue::Commands(list)) => {
                    crate::log_debug!(
                        "{} {command_index}:{argument_index}: {}",
                        LogBytes(&prefix),
                        LogBytes(&list.print(CmdListPrint::empty()))
                    );
                }
                ParseArgument::Empty | ParseArgument::Value(ArgValue::None) => {
                    unreachable!("logging precedes building each list")
                }
            }
        }
    }
}

/// One borrowed block and the prefix length to restore when its log walk ends.
struct LogFrame<'a> {
    commands: &'a [ParseCommand],
    command_index: usize,
    argument_index: usize,
    prefix_len: usize,
}

impl<'a> LogFrame<'a> {
    fn new(commands: &'a [ParseCommand], prefix_len: usize) -> Self {
        Self {
            commands,
            command_index: 0,
            argument_index: 0,
            prefix_len,
        }
    }

    fn next_argument(&mut self, arguments: &'a [ParseArgument]) -> Option<(usize, usize, &'a ParseArgument)> {
        while let Some(command) = self
            .commands
            .get(self.command_index)
        {
            let words = &arguments[command
                .words
                .clone()];
            if let Some(argument) = words.get(self.argument_index) {
                let position = (self.command_index, self.argument_index, argument);
                self.argument_index += 1;
                return Some(position);
            }
            self.command_index += 1;
            self.argument_index = 0;
        }
        None
    }
}

/// Nesting order of suspended builders; their state lives in separate stacks.
enum BuildFrame {
    List,
    Command,
    /// Restores the alias guard after its list, before the containing list resumes.
    Alias,
}

/// Builds depth first without mapping the command tree onto the native stack.
///
/// Each list or command tag owns a slot in its kind's active prefix. Completed slots
/// stay allocated for siblings to reuse, so entering and leaving frames do not move
/// builder-sized state. Tags retain the exact nesting order, including alias guards.
struct Builder<'context, 'input> {
    context: &'context mut Context<'input>,
    tree: ParseTree,
    frames: Vec<BuildFrame>,
    lists: Vec<ListBuilder>,
    list_depth: usize,
    commands: Vec<CommandBuilder>,
    command_depth: usize,
}

impl Builder<'_, '_> {
    fn build(mut self) -> crate::error::Result<CmdList> {
        self.enter_list(
            self.tree
                .root
                .clone(),
        );
        let result = self.run();
        // An error bypasses the alias continuation, but must not leak its guard.
        if result.is_err()
            && self
                .frames
                .iter()
                .any(|frame| matches!(frame, BuildFrame::Alias))
        {
            self.context
                .flags &= !CmdParseFlags::NO_ALIAS;
        }
        result
    }

    fn run(&mut self) -> crate::error::Result<CmdList> {
        loop {
            let frame = self
                .frames
                .last()
                .expect("the root list returns when it finishes");
            match frame {
                BuildFrame::List => {
                    let list = &mut self.lists[self.list_depth - 1];
                    let Some(index) = list
                        .commands
                        .next()
                    else {
                        self.frames
                            .pop();
                        self.list_depth -= 1;
                        // Closing effects precede parent delivery, including release of the alias guard.
                        let mut finished = self.lists[self.list_depth].finish(self.context);
                        match self
                            .frames
                            .last()
                        {
                            Some(BuildFrame::Command) => self.commands[self.command_depth - 1]
                                .values
                                .push(ArgValue::from(finished)),
                            Some(BuildFrame::Alias) => {
                                self.frames
                                    .pop();
                                self.context
                                    .flags &= !CmdParseFlags::NO_ALIAS;
                                let parent = &mut self.lists[self.list_depth - 1];
                                let destination = parent.result_mut();
                                let alias =
                                    Rc::get_mut(&mut finished).expect("a finished alias list was never shared");
                                destination.append_all(alias);
                            }
                            None => {
                                return Ok(Rc::into_inner(finished).expect("the root list was never shared"));
                            }
                            Some(BuildFrame::List) => {
                                unreachable!("a nested list belongs to a command or alias")
                            }
                        }
                        continue;
                    };
                    let command = mem::take(
                        &mut self
                            .tree
                            .commands[index],
                    );
                    list.start_command(self.context, command.line);
                    self.enter_command(command)?;
                }
                BuildFrame::Command => {
                    // Each block must finish before the command's collected words are parsed.
                    let command = &mut self.commands[self.command_depth - 1];
                    if let Some(block) = command.next_block(&mut self.tree) {
                        self.enter_list(block);
                    } else {
                        self.frames
                            .pop();
                        self.command_depth -= 1;
                        let command = &mut self.commands[self.command_depth];
                        let parent = &mut self.lists[self.list_depth - 1];
                        let destination = parent.result_mut();
                        command.finish(self.context, destination)?;
                    }
                }
                BuildFrame::Alias => unreachable!("an alias guard is released with its completed list"),
            }
        }
    }

    fn enter_list(&mut self, commands: Range<usize>) {
        // Initialize the slot itself, not a piecewise-written stack temporary copied by a wide load.
        if self.list_depth
            == self
                .lists
                .len()
        {
            self.lists
                .push(ListBuilder::default());
        }
        self.lists[self.list_depth].start(self.context, &self.tree, commands);
        self.list_depth += 1;
        self.frames
            .push(BuildFrame::List);
    }

    /// Alias expansion precedes argument building; only its last command receives extra words.
    fn enter_command(&mut self, command: ParseCommand) -> crate::error::Result<()> {
        let context = &mut *self.context;
        let words = command.words;
        // Step 1: expand aliases before building any of the using command's words or blocks.
        if !context
            .flags
            .contains(CmdParseFlags::NO_ALIAS)
        {
            // A command without a name word builds to nothing.
            let Some(ParseArgument::Value(ArgValue::String(name))) = self
                .tree
                .arguments[words.clone()]
            .first() else {
                return Ok(());
            };
            if let Some(alias) = cmd_get_alias(context.core, name) {
                crate::log_debug!(
                    "cmd_parse_expand_alias: {} alias {} = {}",
                    context.line,
                    LogBytes(name),
                    LogBytes(&alias)
                );
                let alias = context.parse(Source::buffer(&alias))?;
                if alias
                    .root
                    .is_empty()
                {
                    return Ok(());
                }
                let commands = self
                    .tree
                    .splice_alias(alias, words.start + 1..words.end);
                self.tree
                    .log(commands.clone(), b"cmd_parse_expand_alias");
                context.flags |= CmdParseFlags::NO_ALIAS;
                self.frames
                    .push(BuildFrame::Alias);
                self.enter_list(commands);
                return Ok(());
            }
        }
        // Step 2: siblings reuse the completed slot and its value buffer.
        if self.command_depth
            == self
                .commands
                .len()
        {
            self.commands
                .push(CommandBuilder::default());
        }
        let builder = &mut self.commands[self.command_depth];
        builder.words = words;
        builder
            .values
            .reserve(
                builder
                    .words
                    .len(),
            );
        self.command_depth += 1;
        self.frames
            .push(BuildFrame::Command);
        Ok(())
    }
}

/// A list's source-line grouping, suspended while one command is built.
#[derive(Default)]
struct ListBuilder {
    commands: Range<usize>,
    /// Empty while inactive, then unique until parent delivery.
    result: Option<Rc<CmdList>>,
    line: Option<u32>,
    group_start: usize,
}

impl ListBuilder {
    fn start(&mut self, context: &Context<'_>, tree: &ParseTree, commands: Range<usize>) {
        if !commands.is_empty() {
            tree.log(commands.clone(), b"cmd_parse_build_commands");
        }
        self.commands = commands;
        self.result = Some(Rc::new(CmdList::new(context.core)));
        self.line = None;
        self.group_start = 0;
    }

    fn result_mut(&mut self) -> &mut CmdList {
        let result = self
            .result
            .as_mut()
            .expect("an active list slot is initialized");
        Rc::get_mut(result).expect("a list is unique until handed to its parent")
    }

    fn start_command(&mut self, context: &mut Context<'_>, line: u32) {
        if !context
            .flags
            .contains(CmdParseFlags::ONE_GROUP)
            && self
                .line
                .is_some()
            && self.line != Some(line)
        {
            if let Some(item) = context.item
                && context
                    .flags
                    .contains(CmdParseFlags::VERBOSE)
            {
                context.print_group(
                    item,
                    &self
                        .result
                        .as_ref()
                        .expect("an active list slot is initialized")
                        .commands()[self.group_start..],
                );
            }
            self.result_mut()
                .start_group(context.core);
            self.group_start = self
                .result_mut()
                .commands()
                .len();
        }
        context.line = line;
        self.line = Some(line);
    }

    fn finish(&mut self, context: &Context<'_>) -> Rc<CmdList> {
        let mut result = self
            .result
            .take()
            .expect("an active list slot is initialized");
        if self
            .line
            .is_some()
        {
            if let Some(item) = context.item
                && context
                    .flags
                    .contains(CmdParseFlags::VERBOSE)
            {
                context.print_group(item, &result.commands()[self.group_start..]);
            }
            crate::log_debug!(
                "cmd_parse_build_commands: {}",
                LogBytes(c_string_bytes(&result.print(CmdListPrint::empty())))
            );
            // As after cmd_list_move, future appends must not join any built command's group.
            Rc::get_mut(&mut result)
                .expect("a list is unique until handed to its parent")
                .start_group(context.core);
        }
        result
    }
}

/// A command's words, suspended at each raw block until its list completes.
#[derive(Default)]
struct CommandBuilder {
    words: Range<usize>,
    values: Vec<ArgValue>,
}

impl CommandBuilder {
    fn next_block(&mut self, tree: &mut ParseTree) -> Option<Range<usize>> {
        for index in self
            .words
            .by_ref()
        {
            match &mut tree.arguments[index] {
                ParseArgument::Value(value) => self
                    .values
                    .push(mem::take(value)),
                ParseArgument::Commands(block) => return Some(mem::take(block)),
                ParseArgument::Empty => unreachable!("each raw word is built once"),
            }
        }
        None
    }

    fn finish(&mut self, context: &Context<'_>, destination: &mut CmdList) -> crate::error::Result<()> {
        // Building a block moved the line on to its last command; do not restore it.
        let file = context
            .file
            .clone();
        let parsed = destination.parse_append(&mut self.values, file, context.line, context.flags);
        self.values
            .clear();
        parsed.map_err(|cause| context.error_at(context.line, cause))
    }
}

impl Context<'_> {
    /// Builds commands into one list, a group per source line unless
    /// `CmdParseFlags::ONE_GROUP` is set.
    pub(super) fn build(&mut self, tree: ParseTree) -> crate::error::Result<CmdList> {
        Builder {
            context: self,
            tree,
            frames: Vec::new(),
            lists: Vec::new(),
            list_depth: 0,
            commands: Vec::new(),
            command_depth: 0,
        }
        .build()
    }

    /// Prints a source line's commands to the queue item when parsing verbosely.
    #[cold]
    #[inline(never)]
    fn print_group(&self, item: QueueItemId, group: &[Command]) {
        // This slice is one source-line group, even when an alias contributed several commands.
        let mut printed = Vec::new();
        for (index, command) in group
            .iter()
            .enumerate()
        {
            if index != 0 {
                printed.extend_from_slice(b" ; ");
            }
            printed.extend_from_slice(
                &command.print(
                    self.core
                        .utf8(),
                ),
            );
        }
        CommandQueues::new(self.core)
            .item(item)
            .print_fmt(|message| {
                if let Some(file) = self
                    .file
                    .as_deref()
                {
                    message.bytes(file);
                    message.bytes(b":");
                }
                write!(message, "{}: ", self.line);
                message.bytes(c_string_bytes(&printed));
            });
    }
}

#[cfg(test)]
mod tests {
    use bstr::BString;

    use super::*;
    use crate::command::parser::CommandParseInput;
    use crate::error::Message;

    /// Given niche-packed words and payload-free tokens, when wrapped, then values stay 24 bytes and lookahead is one.
    #[test]
    fn value_layout() {
        eprintln!(
            "TRACE sizes ParseArgument={} ArgValue={} CommandBuilder={} ListBuilder={}",
            size_of::<ParseArgument>(),
            size_of::<ArgValue>(),
            size_of::<CommandBuilder>(),
            size_of::<ListBuilder>(),
        );
        assert_eq!(size_of::<ParseArgument>(), 24);
        assert_eq!(size_of::<ArgValue>(), 24);
        assert_eq!(size_of::<super::super::lexer::Token>(), 1);
        assert_eq!(size_of::<Option<super::super::lexer::Token>>(), 1);
    }

    /// Given arena values around a raw block, when collected in stages, then order and shared identity survive.
    #[test]
    fn word_moves() {
        let core = crate::app::core::test_support::test_core();
        let block = Rc::new(CmdList::new(&core));
        let long = ArgString::from(vec![0xff; 24]);
        let storage = long.as_ptr();
        let mut tree = ParseTree {
            arguments: vec![
                ParseArgument::Value(ArgValue::from(c"12345678901234567890123")),
                ParseArgument::Value(ArgValue::String(long)),
                ParseArgument::Value(ArgValue::Commands(Rc::clone(&block))),
                ParseArgument::Commands(7..9),
                ParseArgument::Value(ArgValue::from(c"tail")),
            ],
            ..Default::default()
        };
        let mut command = CommandBuilder {
            words: 0..5,
            values: Vec::new(),
        };
        assert_eq!(command.next_block(&mut tree), Some(7..9));
        assert_eq!(command.words, 4..5);
        assert_eq!(
            command
                .values
                .len(),
            3
        );
        assert_eq!(command.values[0].string(), Some(bstr::BStr::new(b"12345678901234567890123")));
        assert_eq!(
            command.values[1]
                .string()
                .unwrap()
                .as_ptr(),
            storage
        );
        let ArgValue::Commands(retained) = &command.values[2] else {
            panic!("already-built block retained");
        };
        assert!(Rc::ptr_eq(retained, &block));
        assert_eq!(Rc::strong_count(&block), 2);
        command
            .values
            .push(ArgValue::from(c"built"));
        assert_eq!(command.next_block(&mut tree), None);
        assert_eq!(command.values[3].string(), Some(bstr::BStr::new(b"built")));
        assert_eq!(command.values[4].string(), Some(bstr::BStr::new(b"tail")));
        assert_eq!(command.next_block(&mut tree), None);
        drop(tree);
        assert_eq!(Rc::strong_count(&block), 2);
    }

    /// Given sibling commands with blocks, when built, then completed slots reuse storage without stale state.
    #[test]
    fn slots() {
        let core = crate::app::core::test_support::test_core();
        let input = CommandParseInput::default();
        let mut context = Context::new(&core, &input);
        let tree = context
            .parse(Source::buffer(
                b"bind-key x { send-keys first }\nbind-key y { send-keys second }\nsend-keys tail",
            ))
            .unwrap();
        let root = tree
            .root
            .clone();
        let mut builder = Builder {
            context: &mut context,
            tree,
            frames: Vec::new(),
            lists: Vec::new(),
            list_depth: 0,
            commands: Vec::new(),
            command_depth: 0,
        };

        builder.enter_list(root);
        let list = builder
            .run()
            .unwrap();

        assert_eq!(builder.list_depth, 0);
        assert_eq!(builder.command_depth, 0);
        assert_eq!(
            builder
                .lists
                .len(),
            2
        );
        assert_eq!(
            builder
                .commands
                .len(),
            2
        );
        assert!(
            builder
                .lists
                .iter()
                .all(|list| list
                    .result
                    .is_none())
        );
        assert!(
            builder
                .commands
                .iter()
                .all(|command| command
                    .values
                    .is_empty())
        );
        assert_eq!(
            list.print(CmdListPrint::empty()),
            b"bind-key x { send-keys first } ;; bind-key y { send-keys second } ;; send-keys tail",
        );
    }

    mod arena {
        use super::*;
        use crate::app::core::CoreState;

        fn set_alias(core: &CoreState, alias: &[u8]) {
            let definition = crate::config::options::OptionDef::find(b"command-alias").unwrap();
            let mut options = core
                .global_options()
                .borrow_mut();
            options
                .set_default(core, definition)
                .array_set(core, b"100", alias, false)
                .unwrap();
        }

        /// Given alias and caller blocks, when spliced at the tail or relocated, then both keep their own edges.
        #[test]
        fn splice() {
            let core = crate::app::core::test_support::test_core();
            let input = CommandParseInput {
                flags: CmdParseFlags::NO_ALIAS,
                line: 7,
                ..Default::default()
            };
            for relocate in [false, true] {
                let mut context = Context::new(&core, &input);
                let mut tree = context
                    .parse(Source::buffer(b"pin { bind-key y { send-keys using } }"))
                    .unwrap();
                let command = mem::take(
                    &mut tree.commands[tree
                        .root
                        .start],
                );
                let mut alias = context
                    .parse(Source::buffer(b"if-shell -F 1 { bind-key x { send-keys alias } }"))
                    .unwrap();
                let last = &alias.commands[alias
                    .root
                    .end
                    - 1];
                assert_eq!(
                    last.words
                        .end,
                    alias
                        .arguments
                        .len(),
                    "the parser flushes the last command last"
                );
                if relocate {
                    // Exercise the fallback with valid, unreferenced storage after the last command.
                    alias
                        .arguments
                        .push(ParseArgument::Value(ArgValue::String(ArgString::from(b"unused"))));
                }
                tree.root = tree.splice_alias(
                    alias,
                    command
                        .words
                        .start
                        + 1
                        ..command
                            .words
                            .end,
                );
                let list = context
                    .build(tree)
                    .unwrap();
                assert_eq!(
                    list.print(CmdListPrint::empty()),
                    b"if-shell -F 1 { bind-key x { send-keys alias } } { bind-key y { send-keys using } }"
                );
            }
        }

        /// Given repeated aliases with their own blocks, when caller blocks are added, then no tree indices mix.
        #[test]
        fn alias_blocks() {
            let core = crate::app::core::test_support::test_core();
            set_alias(&core, b"pin=send-keys first ; if-shell -F 1 { bind-key x { send-keys alias } }");
            let mut input = CommandParseInput {
                line: 7,
                ..Default::default()
            };
            let list = CmdList::parse_config(
                &core,
                b"pin { bind-key y { send-keys using } }\npin { send-keys next }",
                &mut input,
            )
            .unwrap();
            assert_eq!(
                list.print(CmdListPrint::empty()),
                b"send-keys first ; if-shell -F 1 { bind-key x { send-keys alias } } { bind-key y { send-keys using } } ;; send-keys first ; if-shell -F 1 { bind-key x { send-keys alias } } { send-keys next }"
            );
            assert_eq!(input.flags, CmdParseFlags::empty());
            assert_eq!(input.line, 8);
            assert_eq!(list.commands()[1].line(), 7);
            assert_eq!(list.commands()[3].line(), 8);
        }

        /// Given an alias before an assignment, when loading config, then all parse effects precede alias build.
        #[test]
        fn parse_order() {
            let core = crate::app::core::test_support::test_core();
            set_alias(&core, b"pin=send-keys $PIN");
            core.global_environment()
                .borrow_mut()
                .set(b"PIN", b"before", false);
            let mut input = CommandParseInput {
                line: 7,
                ..Default::default()
            };
            let list = CmdList::parse_config(&core, b"pin\nPIN=changed\nsend-keys $PIN", &mut input).unwrap();
            assert_eq!(list.print(CmdListPrint::empty()), b"send-keys changed ;; send-keys changed");
            assert_eq!(input.flags, CmdParseFlags::empty());
            assert_eq!(input.line, 9);
        }
    }

    mod debug_log {
        use super::*;
        use crate::app::log::{log_add_level, log_close, log_open};

        /// Given nested blocks and an alias, when building, then debug records keep their exact DFS order.
        #[test]
        fn order() {
            const CHILD_ENV: &str = "SOMA_CMD_PARSE_LOG_CHILD";
            if std::env::var_os(CHILD_ENV).is_some() {
                let core = crate::app::core::test_support::test_core();
                let definition = crate::config::options::OptionDef::find(b"command-alias").unwrap();
                let mut options = core
                    .global_options()
                    .borrow_mut();
                options
                    .set_default(&core, definition)
                    .array_set(&core, b"100", b"pin=send-keys first ; bind-key x", false)
                    .unwrap();
                drop(options);
                log_add_level();
                log_open(b"cmd-parse-order");
                let mut input = CommandParseInput {
                    line: 7,
                    ..Default::default()
                };
                let list = CmdList::parse_config(
                    &core,
                    b"pin { bind-key y { send-keys deep } ; send-keys right }\nsend-keys after",
                    &mut input,
                )
                .unwrap_or_else(|error| panic!("{:?}", error.message()));
                log_close();
                let commands = list.commands();
                assert_eq!(commands.len(), 3);
                let outer_group = commands[0].group();
                let after_group = commands[2].group();
                assert_eq!(commands[1].group(), outer_group);
                assert_ne!(after_group, outer_group);
                let Some(ArgValue::Commands(block)) = commands[1]
                    .args()
                    .value(1)
                else {
                    panic!("alias retained its block");
                };
                let commands = block.commands();
                let block_group = commands[0].group();
                assert_eq!(commands[1].group(), block_group);
                assert_ne!(block_group, outer_group);
                assert_ne!(block_group, after_group);
                let Some(ArgValue::Commands(inner)) = commands[0]
                    .args()
                    .value(1)
                else {
                    panic!("nested block retained");
                };
                let inner_group = inner.commands()[0].group();
                for group in [outer_group, after_group, block_group] {
                    assert_ne!(inner_group, group);
                }
                return;
            }

            // Given: isolate the process-global logger just as cmd_log_argv's capture does.
            let run_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("_ref/tmp")
                .join(format!("cmd-parse-log-{}", std::process::id()));
            std::fs::create_dir_all(&run_root).expect("create parser log capture directory");
            let executable = std::env::current_exe().expect("unit-test executable");
            let test = concat!(module_path!(), "::order");
            let (_, filter) = test
                .split_once("::")
                .expect("test path includes crate");
            // When
            let output = std::process::Command::new("/usr/bin/timeout")
                .args(["--signal=TERM", "--kill-after=1s", "5s"])
                .arg(executable)
                .args(["--exact", filter, "--nocapture", "--test-threads=1"])
                .env(CHILD_ENV, "1")
                .env("LC_ALL", "C")
                .current_dir(&run_root)
                .output()
                .expect("launch parser log capture child");
            assert!(
                output
                    .status
                    .success(),
                "capture failed: {}\nstdout:\n{}\nstderr:\n{}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            let files: Vec<_> = std::fs::read_dir(&run_root)
                .expect("inspect parser log capture directory")
                .collect();
            assert_eq!(files.len(), 1, "one child logfile");
            let path = files[0]
                .as_ref()
                .expect("child logfile")
                .path();
            let log = std::fs::read(path).expect("read parser log capture");
            let messages: Vec<_> = log
                .split(|&byte| byte == b'\n')
                .filter_map(|line| {
                    let space = line
                        .iter()
                        .position(|&byte| byte == b' ')?;
                    let message = &line[space + 1..];
                    message
                        .starts_with(b"cmd_parse_")
                        .then_some(message)
                })
                .collect();
            // Then: only timestamps and unrelated lexer/argument records are excluded.
            let expected: &[&[u8]] = &[
                b"cmd_parse_build_commands 0:0: pin",
                b"cmd_parse_build_commands 0:1 0:0: bind-key",
                b"cmd_parse_build_commands 0:1 0:1: y",
                b"cmd_parse_build_commands 0:1 0:2 0:0: send-keys",
                b"cmd_parse_build_commands 0:1 0:2 0:1: deep",
                b"cmd_parse_build_commands 0:1 1:0: send-keys",
                b"cmd_parse_build_commands 0:1 1:1: right",
                b"cmd_parse_build_commands 1:0: send-keys",
                b"cmd_parse_build_commands 1:1: after",
                b"cmd_parse_expand_alias: 7 alias pin = send-keys first ; bind-key x",
                b"cmd_parse_expand_alias 0:0: send-keys",
                b"cmd_parse_expand_alias 0:1: first",
                b"cmd_parse_expand_alias 1:0: bind-key",
                b"cmd_parse_expand_alias 1:1: x",
                b"cmd_parse_expand_alias 1:2 0:0: bind-key",
                b"cmd_parse_expand_alias 1:2 0:1: y",
                b"cmd_parse_expand_alias 1:2 0:2 0:0: send-keys",
                b"cmd_parse_expand_alias 1:2 0:2 0:1: deep",
                b"cmd_parse_expand_alias 1:2 1:0: send-keys",
                b"cmd_parse_expand_alias 1:2 1:1: right",
                b"cmd_parse_build_commands 0:0: send-keys",
                b"cmd_parse_build_commands 0:1: first",
                b"cmd_parse_build_commands 1:0: bind-key",
                b"cmd_parse_build_commands 1:1: x",
                b"cmd_parse_build_commands 1:2 0:0: bind-key",
                b"cmd_parse_build_commands 1:2 0:1: y",
                b"cmd_parse_build_commands 1:2 0:2 0:0: send-keys",
                b"cmd_parse_build_commands 1:2 0:2 0:1: deep",
                b"cmd_parse_build_commands 1:2 1:0: send-keys",
                b"cmd_parse_build_commands 1:2 1:1: right",
                b"cmd_parse_build_commands 0:0: bind-key",
                b"cmd_parse_build_commands 0:1: y",
                b"cmd_parse_build_commands 0:2 0:0: send-keys",
                b"cmd_parse_build_commands 0:2 0:1: deep",
                b"cmd_parse_build_commands 1:0: send-keys",
                b"cmd_parse_build_commands 1:1: right",
                b"cmd_parse_build_commands 0:0: send-keys",
                b"cmd_parse_build_commands 0:1: deep",
                b"cmd_parse_build_commands: send-keys deep",
                b"cmd_parse_build_commands: bind-key y { send-keys deep } ; send-keys right",
                b"cmd_parse_build_commands: send-keys first ; bind-key x { bind-key y { send-keys deep } ; send-keys right }",
                b"cmd_parse_build_commands: send-keys first ; bind-key x { bind-key y { send-keys deep } ; send-keys right } ;; send-keys after",
            ];
            assert_eq!(messages, expected);
            std::fs::remove_dir_all(run_root).expect("clean parser log capture directory");
        }
    }

    mod deep_stack {
        use super::*;

        include!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/command/deep_process_tests.rs"));

        const PARSER_DEPTH: usize = 2499;

        fn source(depth: usize, leaf: &[u8]) -> Vec<u8> {
            [b"bind-key x { ".repeat(depth), leaf.to_vec(), b" }".repeat(depth)].concat()
        }

        fn input() -> CommandParseInput {
            CommandParseInput {
                file: Some(BString::from(b"deep.conf")),
                line: 7,
                ..Default::default()
            }
        }

        /// Given the deepest accepted blocks, when building config, then the list and its cleanup fit 2 MiB.
        #[test]
        fn deep_config_build() {
            run(concat!(module_path!(), "::deep_config_build"), || {
                let core = crate::app::core::test_support::test_core();
                let source = source(PARSER_DEPTH, b"send-keys");
                let mut input = input();
                eprintln!("TRACE config build before depth={PARSER_DEPTH}");
                let list = CmdList::parse_config(&core, &source, &mut input)
                    .unwrap_or_else(|error| panic!("{:?}", error.message()));
                eprintln!("TRACE config build after");
                let mut node = list.as_ref();
                for _ in 0..PARSER_DEPTH {
                    assert_eq!(
                        node.commands()
                            .len(),
                        1
                    );
                    let command = &node.commands()[0];
                    assert_eq!(
                        command
                            .entry()
                            .name,
                        c"bind-key"
                    );
                    assert_eq!(command.file(), Some(bstr::BStr::new(b"deep.conf")));
                    assert_eq!(command.line(), 7);
                    let Some(ArgValue::Commands(list)) = command
                        .args()
                        .value(1)
                    else {
                        panic!("nested command argument retained");
                    };
                    node = list;
                }
                assert_eq!(
                    node.commands()[0]
                        .entry()
                        .name,
                    c"send-keys"
                );
                eprintln!("TRACE config drop before");
                drop(list);
                eprintln!("TRACE config drop after");
            });
        }

        /// Given deep valid syntax with an unknown leaf, when building, then the located error returns safely.
        #[test]
        fn deep_build_error() {
            run(concat!(module_path!(), "::deep_build_error"), || {
                let core = crate::app::core::test_support::test_core();
                let source = source(PARSER_DEPTH, b"missing-deep-command");
                let mut input = input();
                eprintln!("TRACE build error before depth={PARSER_DEPTH}");
                let Err(error) = CmdList::parse_config(&core, &source, &mut input) else {
                    panic!("unknown leaf must fail");
                };
                eprintln!("TRACE build error after");
                assert_eq!(error.message(), b"deep.conf:7: unknown command: missing-deep-command");
                assert_eq!(input.flags, CmdParseFlags::empty());
            });
        }

        /// Given a complete deep subtree before an unmatched delimiter, when parsing, then AST cleanup is safe.
        #[test]
        fn deep_syntax_cleanup() {
            run(concat!(module_path!(), "::deep_syntax_cleanup"), || {
                let core = crate::app::core::test_support::test_core();
                let mut source = source(PARSER_DEPTH, b"send-keys");
                source.extend_from_slice(b"\n}");
                let mut input = input();
                eprintln!("TRACE syntax cleanup before depth={PARSER_DEPTH}");
                let Err(error) = CmdList::parse_config(&core, &source, &mut input) else {
                    panic!("unmatched delimiter must fail");
                };
                eprintln!("TRACE syntax cleanup after");
                assert_eq!(error.message(), b"deep.conf:8: syntax error");
            });
        }

        /// Given blocks beyond the fixed parser limit, when parsing, then memory exhaustion remains an error.
        #[test]
        fn deep_limit_error() {
            run(concat!(module_path!(), "::deep_limit_error"), || {
                let core = crate::app::core::test_support::test_core();
                let source = source(10_000, b"send-keys");
                let mut input = input();
                eprintln!("TRACE limit error before depth=10000");
                let Err(error) = CmdList::parse_config(&core, &source, &mut input) else {
                    panic!("fixed parser limit must reject input");
                };
                eprintln!("TRACE limit error after");
                assert_eq!(error.message(), b"deep.conf:7: memory exhausted");
            });
        }

        fn raw_tree() -> ParseTree {
            let mut tree = ParseTree {
                commands: vec![ParseCommand::new(1, 0..1)],
                arguments: vec![ParseArgument::Value(ArgValue::String(ArgString::from(b"send-keys")))],
                root: 0..1,
            };
            for _ in 0..10_000 {
                let start = tree
                    .arguments
                    .len();
                tree.arguments
                    .extend([
                        ParseArgument::Value(ArgValue::String(ArgString::from(b"bind-key"))),
                        ParseArgument::Value(ArgValue::String(ArgString::from(b"x"))),
                        ParseArgument::Commands(
                            tree.root
                                .clone(),
                        ),
                    ]);
                let index = tree
                    .commands
                    .len();
                tree.commands
                    .push(ParseCommand::new(
                        1,
                        start
                            ..tree
                                .arguments
                                .len(),
                    ));
                tree.root = index..index + 1;
            }
            tree
        }

        /// Given a bottom-up raw AST, when its last owner drops, then 10000 blocks do not overflow.
        #[test]
        fn raw_ast_drop() {
            run(concat!(module_path!(), "::raw_ast_drop"), || {
                eprintln!("TRACE raw construct before depth=10000");
                let commands = raw_tree();
                assert_eq!(
                    commands
                        .commands
                        .len(),
                    10_001
                );
                assert_eq!(
                    commands
                        .arguments
                        .len(),
                    30_001
                );
                let mut range = commands
                    .root
                    .clone();
                for _ in 0..10_000 {
                    assert_eq!(range.len(), 1);
                    let command = &commands.commands[range.start];
                    let ParseArgument::Commands(block) = &commands.arguments[command
                        .words
                        .end
                        - 1]
                    else {
                        panic!("each raw parent retains its block");
                    };
                    range = block.clone();
                }
                assert_eq!(commands.commands[range.start].words, 0..1);
                eprintln!("TRACE raw construct after");
                eprintln!("TRACE raw drop before");
                drop(commands);
                eprintln!("TRACE raw drop after");
            });
        }

        /// Given a deep raw AST in a failing scope, when returning an error, then implicit cleanup is safe.
        #[test]
        fn raw_error_cleanup() {
            run(concat!(module_path!(), "::raw_error_cleanup"), || {
                let fail = || -> Result<(), &'static str> {
                    let _commands = raw_tree();
                    eprintln!("TRACE raw error cleanup before depth=10000");
                    Err("fixture rejection")
                };
                let result = fail();
                eprintln!("TRACE raw error cleanup after");
                assert_eq!(result, Err("fixture rejection"));
            });
        }
    }

    mod grouping {
        use super::*;
        use crate::command::cmd::test_support::parse_command;

        /// Given semicolons and newlines, when building, then only ONE_GROUP joins different source lines.
        #[test]
        fn lines() {
            let core = crate::app::core::test_support::test_core();
            for flags in [CmdParseFlags::empty(), CmdParseFlags::ONE_GROUP] {
                let mut input = CommandParseInput {
                    flags,
                    line: 7,
                    ..Default::default()
                };
                let list = CmdList::parse_config(
                    &core,
                    b"send-keys first ; send-keys second\nsend-keys third",
                    &mut input,
                )
                .unwrap();
                let commands = list.commands();
                assert_eq!(commands.len(), 3);
                assert_eq!(commands[0].group(), commands[1].group());
                assert_eq!(commands[1].group() == commands[2].group(), flags.contains(CmdParseFlags::ONE_GROUP));
                let expected: &[u8] = if flags.is_empty() {
                    b"send-keys first ; send-keys second ;; send-keys third"
                } else {
                    b"send-keys first ; send-keys second ; send-keys third"
                };
                assert_eq!(list.print(CmdListPrint::empty()), expected);
            }
        }

        /// Given a multiline alias, when expanded twice, then its commands join each using line's group.
        #[test]
        fn alias_lines() {
            let core = crate::app::core::test_support::test_core();
            let definition = crate::config::options::OptionDef::find(b"command-alias").unwrap();
            let mut options = core
                .global_options()
                .borrow_mut();
            options
                .set_default(&core, definition)
                .array_set(&core, b"100", b"pin=send-keys first\nsend-keys second", false)
                .unwrap();
            drop(options);
            let mut input = CommandParseInput {
                line: 7,
                ..Default::default()
            };
            let list = CmdList::parse_config(
                &core,
                b"send-keys before ; pin last ; send-keys tail\npin end",
                &mut input,
            )
            .unwrap();
            let commands = list.commands();
            assert_eq!(commands.len(), 6);
            for command in &commands[..4] {
                assert_eq!(command.group(), commands[0].group());
            }
            assert_eq!(commands[4].group(), commands[5].group());
            assert_ne!(commands[3].group(), commands[4].group());
            assert_eq!(input.flags, CmdParseFlags::empty());
            assert_eq!(input.line, 9);
            assert_eq!(commands[3].parse_flags(), CmdParseFlags::empty());
            assert_eq!(
                list.print(CmdListPrint::empty()),
                b"send-keys before ; send-keys first ; send-keys second last ; send-keys tail ;; send-keys first ; send-keys second end"
            );
        }

        /// Given a multiline block, when built, then its groups are independent and its last line reaches the parent.
        #[test]
        fn blocks() {
            let core = crate::app::core::test_support::test_core();
            let mut input = CommandParseInput {
                line: 7,
                ..Default::default()
            };
            let list = CmdList::parse_config(
                &core,
                b"bind-key x {\nsend-keys first ; send-keys second\nsend-keys third\n}\nsend-keys after",
                &mut input,
            )
            .unwrap();
            let commands = list.commands();
            assert_eq!(commands.len(), 2);
            assert_eq!(commands[0].line(), 9);
            assert_eq!(commands[1].line(), 11);
            assert_ne!(commands[0].group(), commands[1].group());
            let Some(ArgValue::Commands(block)) = commands[0]
                .args()
                .value(1)
            else {
                panic!("block retained");
            };
            let child = block.commands();
            assert_eq!(child.len(), 3);
            assert_eq!(child[0].group(), child[1].group());
            assert_ne!(child[1].group(), child[2].group());
            for command in child {
                assert_ne!(command.group(), commands[0].group());
                assert_ne!(command.group(), commands[1].group());
            }
            assert_eq!(
                list.print(CmdListPrint::empty()),
                b"bind-key x { send-keys first ; send-keys second ;; send-keys third } ;; send-keys after"
            );
        }

        /// Given a nested failure before other invalid commands, when built, then the first error has its own line.
        #[test]
        fn block_error() {
            let core = crate::app::core::test_support::test_core();
            let mut input = CommandParseInput {
                file: Some(BString::from(b"block.conf")),
                line: 7,
                ..Default::default()
            };
            let Err(error) = CmdList::parse_config(
                &core,
                b"bind-key x {\nsend-keys before\nmissing-inner\nmissing-later\n}\nmissing-outer",
                &mut input,
            ) else {
                panic!("unknown nested command must fail");
            };
            assert_eq!(error.message(), b"block.conf:9: unknown command: missing-inner");
            assert_eq!(input.line, 9);
        }

        /// Given built lists sharing a core, when appended to, then each future group is fresh across lists.
        #[test]
        fn fresh_append() {
            let core = crate::app::core::test_support::test_core();
            let mut groups = Vec::new();
            for flags in [CmdParseFlags::empty(), CmdParseFlags::ONE_GROUP] {
                let mut input = CommandParseInput {
                    flags,
                    ..Default::default()
                };
                let mut list =
                    CmdList::parse_config(&core, b"send-keys first\nsend-keys second", &mut input).unwrap();
                for command in list.commands() {
                    assert!(!groups.contains(&command.group()));
                }
                groups.extend(
                    list.commands()
                        .iter()
                        .map(Command::group),
                );
                let list = Rc::get_mut(&mut list).unwrap();
                let printed = list.print(CmdListPrint::empty());
                list.append(parse_command(&mut [ArgValue::from(c"kill-server")], None, 0, flags).unwrap());
                assert_eq!(list.print(CmdListPrint::empty()), [printed.as_slice(), b" ;; kill-server"].concat());
                let appended = list
                    .commands()
                    .last()
                    .unwrap()
                    .group();
                assert!(!groups.contains(&appended));
                groups.push(appended);
            }
        }
    }

    /// Given a verbose queue item, when groups end or building fails, then the sink receives exact lines and bytes.
    #[test]
    fn verbose_queue() {
        use crate::app::log::{log_add_level, log_close, log_open};
        use crate::app::test_support::{child_log, new_run_root, run_child};
        use crate::command::cmd::CmdFlow;
        use crate::command::cmd_queue::QueueItemBatch;

        const CHILD_ENV: &str = "SOMA_PARSE_VERBOSE_CHILD";
        if std::env::var_os(CHILD_ENV).is_some() {
            let core = crate::app::core::test_support::test_core();
            let definition = crate::config::options::OptionDef::find(b"command-alias").unwrap();
            let mut options = core
                .global_options()
                .borrow_mut();
            let aliases = options.set_default(&core, definition);
            aliases
                .array_set(&core, b"100", b"pin=send-keys first\nsend-keys second", false)
                .unwrap();
            aliases
                .array_set(&core, b"101", b"none=", false)
                .unwrap();
            drop(options);
            let item = CommandQueues::new(&core)
                .append(None, QueueItemBatch::callback(b"verbose", |_, _| Ok(CmdFlow::Normal)));
            log_add_level();
            log_open(b"parse-verbose");
            let cases: &[(&[u8], CmdParseFlags, bool)] = &[
                (
                    b"bind-key x {\nsend-keys first ; send-keys second\nsend-keys third\n}\nsend-keys after",
                    CmdParseFlags::empty(),
                    true,
                ),
                (b"send-keys before ; pin last ; send-keys tail\nsend-keys end", CmdParseFlags::empty(), true),
                (b"send-keys first\nsend-keys second", CmdParseFlags::ONE_GROUP, true),
                (b"none\nsend-keys after", CmdParseFlags::empty(), true),
                (b"send-keys before\nmissing-command", CmdParseFlags::empty(), false),
            ];
            for &(source, flags, success) in cases {
                let mut input = CommandParseInput {
                    flags: flags | CmdParseFlags::VERBOSE,
                    file: Some(BString::from(b"verbose.conf\0ignored")),
                    line: 7,
                    item: Some(item),
                    ..Default::default()
                };
                assert_eq!(CmdList::parse_config(&core, source, &mut input).is_ok(), success);
            }
            let mut input = CommandParseInput {
                flags: CmdParseFlags::VERBOSE,
                line: 7,
                item: Some(item),
                ..Default::default()
            };
            CmdList::parse_config(&core, b"send-keys raw\\376", &mut input).unwrap();
            input.flags = CmdParseFlags::empty();
            CmdList::parse_config(&core, b"send-keys quiet", &mut input).unwrap();
            log_close();
            crate::command::cmd_queue::test_support::drain_global_queue(core);
            return;
        }

        let root = new_run_root("parse-verbose");
        let test = concat!(module_path!(), "::verbose_queue");
        let (_, filter) = test
            .split_once("::")
            .unwrap();
        let output = run_child(&root, CHILD_ENV, filter);
        let log = child_log(&root, "tmux-parse-verbose-");
        assert!(
            output
                .status
                .success(),
            "verbose child failed: {output:?}\n{log}"
        );
        let messages: Vec<_> = log
            .lines()
            .filter_map(|line| {
                line.split_once("server_client_print: ")
                    .map(|(_, text)| text)
            })
            .collect();
        assert_eq!(
            messages,
            [
                "verbose.conf:8: send-keys first ; send-keys second",
                "verbose.conf:9: send-keys third",
                "verbose.conf:9: bind-key x { send-keys first ; send-keys second ;; send-keys third }",
                "verbose.conf:11: send-keys after",
                "verbose.conf:7: send-keys first",
                "verbose.conf:8: send-keys second last",
                "verbose.conf:7: send-keys before ; send-keys first ; send-keys second last ; send-keys tail",
                "verbose.conf:8: send-keys end",
                "verbose.conf:8: send-keys first ; send-keys second",
                "verbose.conf:7: ",
                "verbose.conf:8: send-keys after",
                "verbose.conf:7: send-keys before",
                // The logger escapes the command printer's backslash once more.
                "7: send-keys raw\\\\376",
            ]
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    /// Given an alias rejected while parsing or building, when it fails, then its guard leaves caller flags intact.
    #[test]
    fn alias_errors_restore_flags() {
        // Given
        let core = crate::app::core::test_support::test_core();
        let definition = crate::config::options::OptionDef::find(b"command-alias").unwrap();
        let cases: [(&[u8], &[u8]); 2] = [
            (b"pin=send-keys {", b"alias.conf:7: syntax error"),
            (b"pin=bind-key x { missing-command }", b"alias.conf:7: unknown command: missing-command"),
        ];
        for (alias, expected) in cases {
            let mut options = core
                .global_options()
                .borrow_mut();
            options
                .set_default(&core, definition)
                .array_set(&core, b"100", alias, false)
                .unwrap();
            drop(options);
            let flags = CmdParseFlags::VERBOSE | CmdParseFlags::PARSE_ONLY;
            let mut input = CommandParseInput {
                flags,
                file: Some(BString::from(b"alias.conf")),
                line: 7,
                ..Default::default()
            };
            // When
            let Err(error) = CmdList::parse_config(&core, b"pin", &mut input) else {
                panic!("invalid alias must fail");
            };
            // Then
            assert_eq!(error.message(), expected);
            assert_eq!(input.flags, flags);
            assert_eq!(input.line, 7);
        }
    }

    /// Given a multi-command alias, when expanded, then only its last command receives the extra words.
    #[test]
    fn aliases_preserve_outer_flags() {
        // Given
        let core = crate::app::core::test_support::test_core();
        let definition = crate::config::options::OptionDef::find(b"command-alias").unwrap();
        core.global_options()
            .borrow_mut()
            .set_default(&core, definition)
            .array_set(&core, b"100", b"pin=send-keys first ; send-keys", false)
            .unwrap();
        for flags in [CmdParseFlags::VERBOSE, CmdParseFlags::VERBOSE | CmdParseFlags::NO_ALIAS] {
            let mut input = CommandParseInput {
                flags,
                line: 7,
                ..Default::default()
            };

            // When
            let result = CmdList::parse_config(&core, b"pin last", &mut input);

            // Then
            assert_eq!(input.flags, flags, "alias expansion leaked its no-alias guard");
            if flags.contains(CmdParseFlags::NO_ALIAS) {
                let Err(error) = result else {
                    panic!("no-alias input expanded an alias")
                };
                assert_eq!(error.message(), b"unknown command: pin");
                continue;
            }
            let list = result.unwrap_or_else(|error| panic!("{:?}", error.message()));
            assert_eq!(list.print(CmdListPrint::empty()), b"send-keys first ; send-keys last");
            for command in list.commands() {
                assert_eq!(command.parse_flags(), flags | CmdParseFlags::NO_ALIAS);
            }
        }
        core.global_options()
            .borrow_mut()
            .set_default(&core, definition)
            .array_set(&core, b"100", b"pin=pin", false)
            .unwrap();
        let Err(error) = CmdList::parse(&core, b"pin", None) else {
            panic!("recursive alias unexpectedly resolved");
        };
        assert_eq!(error.message(), b"unknown command: pin");
    }

    /// Given several source lines, when one-group is set, then commands share a group and retain flags.
    #[test]
    fn combined_flags_preserve_commands_and_grouping() {
        // Given
        let core = crate::app::core::test_support::test_core();
        let source = b"send-keys first\nsend-keys second";
        for flags in [
            CmdParseFlags::empty(),
            CmdParseFlags::PARSE_ONLY
                | CmdParseFlags::NO_ALIAS
                | CmdParseFlags::VERBOSE
                | CmdParseFlags::ONE_GROUP,
        ] {
            let mut input = CommandParseInput {
                flags,
                line: 1,
                ..Default::default()
            };
            // When
            let list = CmdList::parse_config(&core, source, &mut input)
                .unwrap_or_else(|error| panic!("{:?}", error.message()));
            // Then
            let commands = list.commands();
            assert_eq!(commands.len(), 2);
            assert_eq!(commands[0].parse_flags(), flags);
            assert_eq!(commands[1].parse_flags(), flags);
            assert_eq!(commands[0].group() == commands[1].group(), flags.contains(CmdParseFlags::ONE_GROUP));
            assert_eq!(input.flags, flags);
            assert_eq!(input.line, 2);
        }
    }
}
