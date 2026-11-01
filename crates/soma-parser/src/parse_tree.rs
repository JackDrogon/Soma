//! The flat commands and arguments read by the grammar, with alias splicing and debug traversal.

use std::io::Write as _;
use std::mem;
use std::ops::Range;
use std::rc::Rc;

use soma_language::arg_string::ArgString;
use soma_language::arg_value::ArgValue;
use soma_language::cmd_list::CmdListPrint;
use soma_platform::log::log_bytes::LogBytes;
use soma_platform::log::logger::log_enabled;

/// One parse's flat storage. Every list and command owns a disjoint range;
/// block edges are indices, so abandoning or dropping raw syntax cannot recurse.
#[derive(Default)]
pub struct ParseTree {
    commands: Vec<ParseCommand>,
    arguments: Vec<ParseArgument>,
    root: Range<usize>,
}

/// One command as the grammar read it, before its name is looked up.
#[derive(Default)]
pub struct ParseCommand {
    line: u32,
    words: Range<usize>,
}

/// One word of a [`ParseCommand`].
#[derive(Default)]
pub enum ParseArgument {
    /// A slot whose value the builder has moved out.
    #[default]
    Empty,
    /// A word or an already-built command list ([`crate::language::CmdList::from_arguments`]).
    Value(ArgValue),
    /// A `{ }` block, built into a command list along with its command.
    Commands(Range<usize>),
}

impl ParseCommand {
    /// Returns the source line at which the grammar completed this command.
    pub(crate) fn line(&self) -> u32 {
        self.line
    }

    /// Borrows the command's argument range in its owning arena.
    pub fn words(&self) -> &Range<usize> {
        &self.words
    }

    /// Transfers the argument range, leaving an empty range in the consumed command.
    pub(crate) fn take_words(&mut self) -> Range<usize> {
        mem::take(&mut self.words)
    }

    /// Records a source line and its owned arena word range before name/argument validation.
    pub(super) fn new(line: u32, words: Range<usize>) -> Self {
        ParseCommand {
            line,
            words,
        }
    }
}

impl ParseTree {
    /// Borrows commands in arena order.
    pub fn commands(&self) -> &Vec<ParseCommand> {
        &self.commands
    }

    /// Mutably borrows command storage for grammar and builder updates.
    pub(crate) fn commands_mut(&mut self) -> &mut Vec<ParseCommand> {
        &mut self.commands
    }

    /// Borrows the argument arena referenced by command ranges.
    pub fn arguments(&self) -> &Vec<ParseArgument> {
        &self.arguments
    }

    /// Mutably borrows argument storage for grammar and builder updates.
    pub(crate) fn arguments_mut(&mut self) -> &mut Vec<ParseArgument> {
        &mut self.arguments
    }

    /// Borrows the selected top-level command range.
    pub fn root(&self) -> &Range<usize> {
        &self.root
    }

    /// Selects the top-level command range after parsing or alias splicing.
    pub(crate) fn set_root(&mut self, root: Range<usize>) {
        self.root = root;
    }

    /// Splits an argv into commands, all on `line`.
    /// Port of `cmd_parse_from_arguments()`'s splitting phase; command blocks retain their original shares.
    pub fn split_arguments(values: &[ArgValue], line: u32) -> Self {
        // Step 1: split only unescaped trailing semicolons; argv words otherwise remain indivisible.
        let mut tree = Self::default();
        let mut start = 0;
        for value in values {
            let mut end = false;
            match value {
                ArgValue::String(string) => {
                    let mut word = string.to_vec();
                    end = strip_argument_separator(&mut word);
                    if !end || !word.is_empty() {
                        tree.arguments
                            .push(ParseArgument::Value(ArgValue::String(ArgString::from(word))));
                    }
                }
                ArgValue::Commands(list) => {
                    tree.arguments
                        .push(ParseArgument::Value(ArgValue::Commands(Rc::clone(list))));
                }
                ArgValue::None => soma_platform::fatalx!("unknown argument type"),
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
        // Step 2: keep a nonempty final command without inventing one after a trailing separator.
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
    pub(super) fn splice_alias(&mut self, mut alias: Self, extra: Range<usize>) -> Range<usize> {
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
    pub(super) fn log(&self, commands: Range<usize>, prefix: &[u8]) {
        // Each nested build logs its subtree; a closed log must not walk any of it.
        if !log_enabled() {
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
                    soma_platform::log_debug!(
                        "{} {command_index}:{argument_index}: {}",
                        LogBytes::new(&prefix),
                        LogBytes::new(string)
                    );
                }
                ParseArgument::Commands(block) => {
                    let prefix_len = prefix.len();
                    write!(prefix, " {command_index}:{argument_index}").expect("writing to a Vec succeeds");
                    frames.push(LogFrame::new(&self.commands[block.clone()], prefix_len));
                }
                ParseArgument::Value(ArgValue::Commands(list)) => {
                    soma_platform::log_debug!(
                        "{} {command_index}:{argument_index}: {}",
                        LogBytes::new(&prefix),
                        LogBytes::new(&list.print(CmdListPrint::empty()))
                    );
                }
                ParseArgument::Empty | ParseArgument::Value(ArgValue::None) => {
                    unreachable!("logging precedes building each list")
                }
            }
        }
    }
}

/// Normalizes `cmd_parse_from_arguments()`'s trailing `;` or `\;` in place.
/// Only an unescaped semicolon ends the command; no other bytes are interpreted as command syntax.
fn strip_argument_separator(word: &mut Vec<u8>) -> bool {
    if word.last() != Some(&b';') {
        return false;
    }
    word.pop();
    match word.last_mut() {
        Some(escape @ b'\\') => {
            *escape = b';';
            false
        }
        _ => true,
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
    /// Starts a borrowed block walk, remembering the parent prefix length to restore on completion.
    fn new(commands: &'a [ParseCommand], prefix_len: usize) -> Self {
        Self {
            commands,
            command_index: 0,
            argument_index: 0,
            prefix_len,
        }
    }

    /// Advances in command/argument order, skipping exhausted commands; `None` closes this log frame.
    /// Command word ranges must refer to the supplied arena.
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
