//! The commands the grammar reads, and their building into a [`CmdList`]: aliases expanded, `{ }` blocks built
//! into lists of their own, and commands grouped by the line they were read on.

use std::cell::RefCell;
use std::mem;
use std::ops::Range;
use std::rc::Rc;

use super::parse_tree::{ParseArgument, ParseCommand, ParseTree};
use crate::kernel::environment::Environment;
use crate::kernel::error::{CommandError, Error, Result};
use crate::language::CmdParseFlags;
use crate::language::{ArgString, ArgValue, ListGroupIssuer};
use crate::language::{CmdList, CmdListPrint, Command};
use crate::platform::bytes::c_string_bytes;
use crate::platform::log::LogBytes;
use crate::text::width::WidthTable;
use bstr::BString;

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
pub struct Builder {
    tree: ParseTree,
    frames: Vec<BuildFrame>,
    lists: Vec<ListBuilder>,
    list_depth: usize,
    commands: Vec<CommandBuilder>,
    command_depth: usize,
    resume: BuildResume,
}

/// External work returned at the original alias lookup or verbose output point.
pub enum BuildStep {
    NeedAlias(ArgString),
    EmitDiagnostic(Vec<u8>),
    Done(Result<Rc<CmdList>>),
}

/// Each suspension requires its matching reply; an alias's grammar runs before its build guard is set.
pub enum BuildReply {
    Start,
    Alias(Result<Option<ParseTree>>),
    Diagnostic,
}

/// The exact next action after external work, without replaying any completed grammar/build effects.
enum BuildResume {
    Ready,
    Command(ParseCommand),
    Alias(Range<usize>),
    FinishList,
}

impl Builder {
    /// Starts the unique root list, preserving its arena and reusable DFS slots.
    pub fn new(context: &Context<'_>, tree: ParseTree) -> Self {
        let root = tree
            .root()
            .clone();
        let mut builder = Self {
            tree,
            frames: Vec::new(),
            lists: Vec::new(),
            list_depth: 0,
            commands: Vec::new(),
            command_depth: 0,
            resume: BuildResume::Ready,
        };
        builder.enter_list(context, root);
        builder
    }

    /// Resumes until the next external effect or completion, restoring the alias guard on failure.
    // Shared by the command and hook drivers; kept inline into each driver loop like `Parser::step`.
    #[inline(always)]
    pub fn step(&mut self, context: &mut Context<'_>, reply: BuildReply) -> BuildStep {
        let result = self.run(context, reply);
        // An error bypasses the alias continuation, but must not leak its guard.
        if result.is_err()
            && self
                .frames
                .iter()
                .any(|frame| matches!(frame, BuildFrame::Alias))
        {
            context.flags &= !CmdParseFlags::NO_ALIAS;
        }
        match result {
            Ok(step) => step,
            Err(error) => BuildStep::Done(Err(error)),
        }
    }

    /// Drives lists and commands depth-first: nested blocks finish before their parent arguments,
    /// and alias guards clear before alias lists join the parent. Returns the uniquely owned root
    /// list or the first alias/command build error without using recursive native-stack frames.
    /// Port of `cmd_parse_build_commands()`/`cmd_parse_build_command()` using reusable arena frames.
    /// # Errors
    /// Propagates the first alias or command validation error, preserving the context's current line.
    /// # Panics
    /// Active frame depths and arena ranges must remain valid; completed lists must be uniquely owned.
    fn run(&mut self, context: &mut Context<'_>, reply: BuildReply) -> Result<BuildStep> {
        if let Some(step) = self.resume(context, reply)? {
            return Ok(step);
        }
        self.run_frames(context)
    }

    /// Applies one external reply before the DFS loop can advance or deliver a child.
    fn resume(&mut self, context: &mut Context<'_>, reply: BuildReply) -> Result<Option<BuildStep>> {
        match mem::replace(&mut self.resume, BuildResume::Ready) {
            BuildResume::Ready => assert!(matches!(reply, BuildReply::Start)),
            BuildResume::Command(command) => {
                assert!(matches!(reply, BuildReply::Diagnostic));
                if let Some(step) = self.start_command(context, command) {
                    return Ok(Some(step));
                }
            }
            BuildResume::Alias(words) => {
                let BuildReply::Alias(alias) = reply else {
                    unreachable!("an alias lookup requires its parsed alias reply");
                };
                match alias? {
                    Some(alias)
                        if !alias
                            .root()
                            .is_empty() =>
                    {
                        let commands = self
                            .tree
                            .splice_alias(alias, words.start + 1..words.end);
                        self.tree
                            .log(commands.clone(), b"cmd_parse_expand_alias");
                        context.flags |= CmdParseFlags::NO_ALIAS;
                        self.frames
                            .push(BuildFrame::Alias);
                        self.enter_list(context, commands);
                    }
                    Some(_) => {}
                    None => self.enter_words(words),
                }
            }
            BuildResume::FinishList => {
                assert!(matches!(reply, BuildReply::Diagnostic));
                let finished = self.finish_list(context);
                if let Some(done) = self.deliver_list(context, finished) {
                    return Ok(Some(BuildStep::Done(Ok(done))));
                }
            }
        }
        Ok(None)
    }

    /// Reuses active list/command slots until a source-line output or alias lookup suspends traversal.
    fn run_frames(&mut self, context: &mut Context<'_>) -> Result<BuildStep> {
        // Step 1: resume the innermost builder so child effects finish before parent delivery.
        loop {
            let frame = self
                .frames
                .last()
                .expect("the root list returns when it finishes");
            match frame {
                BuildFrame::Command => {
                    // Step 2: build blocks before validating the containing command's collected words.
                    let command = &mut self.commands[self.command_depth - 1];
                    if let Some(block) = command.next_block(&mut self.tree) {
                        self.enter_list(context, block);
                        continue;
                    }
                    self.frames
                        .pop();
                    self.command_depth -= 1;
                    let command = &mut self.commands[self.command_depth];
                    let parent = &mut self.lists[self.list_depth - 1];
                    let destination = parent.result_mut();
                    command.finish(context, destination)?;
                    continue;
                }
                BuildFrame::Alias => unreachable!("an alias guard is released with its completed list"),
                BuildFrame::List => {}
            }
            // Step 3: start the next command or deliver a closed list to its parent/caller.
            let list = &mut self.lists[self.list_depth - 1];
            if let Some(index) = list
                .commands
                .next()
            {
                let command = mem::take(
                    &mut self
                        .tree
                        .commands_mut()[index],
                );
                if list.changes_group(context, command.line()) && context.diagnostics {
                    let bytes = context.print_group(list.group());
                    self.resume = BuildResume::Command(command);
                    return Ok(BuildStep::EmitDiagnostic(bytes));
                }
                if let Some(step) = self.start_command(context, command) {
                    return Ok(step);
                }
                continue;
            }
            if list
                .line
                .is_some()
                && context.diagnostics
            {
                let bytes = context.print_group(list.group());
                self.resume = BuildResume::FinishList;
                return Ok(BuildStep::EmitDiagnostic(bytes));
            }
            let finished = self.finish_list(context);
            if let Some(done) = self.deliver_list(context, finished) {
                return Ok(BuildStep::Done(Ok(done)));
            }
        }
    }

    /// Closes a completed `cmd_parse_build_commands()` list before any parent delivery.
    /// Logging/group-closing effects precede both child argument insertion and alias guard release.
    /// # Panics
    /// Requires an active list slot with a valid range and a unique completed list.
    fn finish_list(&mut self, context: &Context<'_>) -> Rc<CmdList> {
        self.frames
            .pop();
        self.list_depth -= 1;
        self.lists[self.list_depth].finish(context)
    }

    /// Delivers only after the closed list's diagnostics and group effects have completed.
    fn deliver_list(&mut self, context: &mut Context<'_>, finished: Rc<CmdList>) -> Option<Rc<CmdList>> {
        match self
            .frames
            .last()
        {
            Some(BuildFrame::Command) => self.commands[self.command_depth - 1]
                .values
                .push(ArgValue::from(finished)),
            Some(BuildFrame::Alias) => self.append_alias(context, finished),
            None => return Some(finished),
            Some(BuildFrame::List) => unreachable!("a nested list belongs to a command or alias"),
        }
        None
    }

    /// Releases the completed alias's guard before joining its unique commands to the parent list.
    /// # Panics
    /// Requires an alias frame above an active parent list; `finished` must never have been shared.
    fn append_alias(&mut self, context: &mut Context<'_>, mut finished: Rc<CmdList>) {
        self.frames
            .pop();
        context.flags &= !CmdParseFlags::NO_ALIAS;
        let parent = &mut self.lists[self.list_depth - 1];
        let destination = parent.result_mut();
        let alias = Rc::get_mut(&mut finished).expect("a finished alias list was never shared");
        destination.append_all(alias);
    }

    /// Initializes or reuses a list slot for an arena range, then suspends its parent with a list tag.
    fn enter_list(&mut self, context: &Context<'_>, commands: Range<usize>) {
        // Initialize the slot itself, not a piecewise-written stack temporary copied by a wide load.
        if self.list_depth
            == self
                .lists
                .len()
        {
            self.lists
                .push(ListBuilder::default());
        }
        self.lists[self.list_depth].start(context, &self.tree, commands);
        self.list_depth += 1;
        self.frames
            .push(BuildFrame::List);
    }

    /// Alias expansion precedes argument building; only its last command receives extra words.
    fn start_command(&mut self, context: &mut Context<'_>, mut command: ParseCommand) -> Option<BuildStep> {
        self.lists[self.list_depth - 1].start_command(context, command.line());
        let words = command.take_words();
        // Step 1: expand aliases before building any of the using command's words or blocks.
        if !context
            .flags
            .contains(CmdParseFlags::NO_ALIAS)
        {
            // A command without a name word builds to nothing.
            let Some(ParseArgument::Value(ArgValue::String(name))) = self
                .tree
                .arguments()[words.clone()]
            .first() else {
                return None;
            };
            let name = name.clone();
            self.resume = BuildResume::Alias(words);
            return Some(BuildStep::NeedAlias(name));
        }
        self.enter_words(words);
        None
    }

    /// Initializes or reuses a command slot after alias admission, without another lookup.
    fn enter_words(&mut self, words: Range<usize>) {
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
    /// Reinitializes an inactive slot with a unique empty list and source-line grouping state.
    /// Logs nonempty raw syntax before any argument values are moved out of the tree.
    fn start(&mut self, context: &Context<'_>, tree: &ParseTree, commands: Range<usize>) {
        if !commands.is_empty() {
            tree.log(commands.clone(), b"cmd_parse_build_commands");
        }
        self.commands = commands;
        self.result = Some(Rc::new(CmdList::new(context.groups, context.widths)));
        self.line = None;
        self.group_start = 0;
    }

    /// Mutably borrows an active list that has not yet been shared with its parent.
    fn result_mut(&mut self) -> &mut CmdList {
        let result = self
            .result
            .as_mut()
            .expect("an active list slot is initialized");
        Rc::get_mut(result).expect("a list is unique until handed to its parent")
    }

    /// Borrows the completed source-line group before advancing its group number.
    fn group(&self) -> &[Command] {
        let result = self
            .result
            .as_ref()
            .expect("an active list slot is initialized");
        &result.commands()[self.group_start..]
    }

    /// A line change closes the preceding group unless the caller requested a single group.
    fn changes_group(&self, context: &Context<'_>, line: u32) -> bool {
        !context
            .flags
            .contains(CmdParseFlags::ONE_GROUP)
            && self
                .line
                .is_some()
            && self.line != Some(line)
    }

    /// Begins a source-line group when the line changes unless `ONE_GROUP` is set, printing the previous
    /// group for verbose queue parsing before updating the context's current line.
    fn start_command(&mut self, context: &mut Context<'_>, line: u32) {
        if self.changes_group(context, line) {
            self.result_mut()
                .start_group(context.groups);
            self.group_start = self
                .result_mut()
                .commands()
                .len();
        }
        context.line = line;
        self.line = Some(line);
    }

    /// Transfers the unique list out of its active slot, printing/logging its final group and starting
    /// a fresh group ID so later parent appends cannot merge into an already built source-line group.
    fn finish(&mut self, context: &Context<'_>) -> Rc<CmdList> {
        let mut result = self
            .result
            .take()
            .expect("an active list slot is initialized");
        if self
            .line
            .is_some()
        {
            crate::log_debug!(
                "cmd_parse_build_commands: {}",
                LogBytes::new(c_string_bytes(&result.print(CmdListPrint::empty())))
            );
            // As after cmd_list_move, future appends must not join any built command's group.
            let destination = Rc::get_mut(&mut result).expect("a list is unique until handed to its parent");
            destination.start_group(context.groups);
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
    /// Moves ordinary words into the value buffer until a nested block suspends this command.
    /// Returns that block's arena range, or `None` once all words have been consumed exactly once.
    fn next_block(&mut self, tree: &mut ParseTree) -> Option<Range<usize>> {
        for index in self
            .words
            .by_ref()
        {
            match &mut tree.arguments_mut()[index] {
                ParseArgument::Value(value) => self
                    .values
                    .push(mem::take(value)),
                ParseArgument::Commands(block) => return Some(mem::take(block)),
                ParseArgument::Empty => unreachable!("each raw word is built once"),
            }
        }
        None
    }

    /// Validates/appends collected values to the parent list and clears the reusable buffer on either result.
    /// Build errors are located at the context line left by the last nested block, not the original line.
    fn finish(&mut self, context: &Context<'_>, destination: &mut CmdList) -> Result<()> {
        // Building a block moved the line on to its last command; do not restore it.
        let file = context
            .file
            .clone();
        let parsed = crate::language::catalogue::registration::append_parsed(
            destination,
            &mut self.values,
            file,
            context.line,
            context.flags,
        );
        self.values
            .clear();
        parsed.map_err(|cause| context.error_at(context.line, cause))
    }
}

/// Pure input state shared by grammar, alias parsing and building. Only flags and the line change.
pub struct Context<'a> {
    /// Borrow cells, not their contents: assignments and later option changes must remain visible.
    environment: &'a RefCell<Environment>,
    widths: &'a Rc<WidthTable>,
    groups: &'a ListGroupIssuer,
    flags: CmdParseFlags,
    /// Cut at its first NUL once, then shared by every command built from this input.
    file: Option<Rc<[u8]>>,
    /// The line being read or built.
    line: u32,
    diagnostics: bool,
}

impl<'a> Context<'a> {
    /// Captures parser inputs while retaining live environment and width-table borrows.
    pub fn new(
        environment: &'a RefCell<Environment>,
        widths: &'a Rc<WidthTable>,
        groups: &'a ListGroupIssuer,
        flags: CmdParseFlags,
        file: Option<Rc<[u8]>>,
        line: u32,
        diagnostics: bool,
    ) -> Self {
        Self {
            environment,
            widths,
            groups,
            flags,
            file,
            line,
            diagnostics,
        }
    }

    /// Returns the live environment cell borrowed for this input.
    pub(crate) fn environment(&self) -> &'a RefCell<Environment> {
        self.environment
    }

    /// Returns the width table borrowed for this input.
    pub fn widths(&self) -> &'a Rc<WidthTable> {
        self.widths
    }

    /// Returns the issuer shared by lists built from this input.
    pub fn groups(&self) -> &'a ListGroupIssuer {
        self.groups
    }

    /// Returns the current parse flags, including active alias guards.
    pub fn flags(&self) -> CmdParseFlags {
        self.flags
    }

    /// Mutably borrows parse flags for caller admission changes.
    pub fn flags_mut(&mut self) -> &mut CmdParseFlags {
        &mut self.flags
    }

    /// Returns the source line currently being read or built.
    pub fn line(&self) -> u32 {
        self.line
    }

    /// Records the source line reached by grammar parsing.
    pub fn set_line(&mut self, line: u32) {
        self.line = line;
    }

    /// `cause` located at `line` of the input's file; without a file name, the
    /// cause alone.
    pub(crate) fn error_at(&self, line: u32, cause: Error) -> Error {
        let Some(file) = self
            .file
            .as_deref()
        else {
            return cause;
        };
        CommandError::SyntaxAt {
            file: BString::from(file),
            line,
            cause: Box::new(cause),
        }
        .into()
    }

    /// Renders a source-line diagnostic before the caller emits it and resumes the next build action.
    #[cold]
    #[inline(never)]
    fn print_group(&self, group: &[Command]) -> Vec<u8> {
        // This slice is one source-line group, even when an alias contributed several commands.
        let mut printed = Vec::new();
        for (index, command) in group
            .iter()
            .enumerate()
        {
            if index != 0 {
                printed.extend_from_slice(b" ; ");
            }
            printed.extend_from_slice(&command.print(self.widths));
        }
        let mut message = Vec::new();
        if let Some(file) = self
            .file
            .as_deref()
        {
            message.extend_from_slice(file);
            message.push(b':');
        }
        use std::io::Write as _;
        write!(message, "{}: ", self.line).expect("writing to a Vec succeeds");
        message.extend_from_slice(c_string_bytes(&printed));
        message
    }
}

#[cfg(test)]
mod tests {
    use crate::command::parser::entry::Context;
    use crate::command::target::{FindFlags, FindState};
    use crate::language::ArgString;
    use crate::parser::lexer::Source;
    use bstr::BString;

    use super::*;
    use crate::command::parser::CommandParseInput;
    use crate::command::test_support::drain_global_queue;
    use crate::kernel::error::Message;

    /// Verbose output suspends before the next alias query, including a line whose alias expands to nothing.
    #[test]
    fn diagnostics_suspend_before_the_next_alias() {
        let core = crate::app::core::test_support::test_core();
        let mux = core.mux_borrow();
        let mut context = super::Context::new(
            mux.globals()
                .global_environment(),
            mux.widths(),
            core.client_borrow()
                .queue()
                .list_groups(),
            CmdParseFlags::VERBOSE,
            None,
            7,
            true,
        );
        let mut tree = ParseTree::split_arguments(
            &[ArgValue::from(c"send-keys"), ArgValue::from(c"first;"), ArgValue::from(c"pin")],
            7,
        );
        let words = tree.commands()[1]
            .words()
            .clone();
        tree.commands_mut()[1] = ParseCommand::new(8, words);
        let mut builder = Builder::new(&context, tree);
        let BuildStep::NeedAlias(name) = builder.step(&mut context, BuildReply::Start) else {
            panic!("first command requests its live alias");
        };
        assert_eq!(name.as_slice(), b"send-keys");
        let BuildStep::EmitDiagnostic(first) = builder.step(&mut context, BuildReply::Alias(Ok(None))) else {
            panic!("the first group suspends for output");
        };
        assert_eq!(first, b"7: send-keys first");
        assert_eq!(context.line, 7);
        let BuildStep::NeedAlias(name) = builder.step(&mut context, BuildReply::Diagnostic) else {
            panic!("only after output does the next alias get queried");
        };
        assert_eq!(name.as_slice(), b"pin");
        let reply = BuildReply::Alias(Ok(Some(ParseTree::default())));
        let BuildStep::EmitDiagnostic(last) = builder.step(&mut context, reply) else {
            panic!("the empty alias still closes its source line");
        };
        assert_eq!(last, b"8: ");
        let BuildStep::Done(Ok(list)) = builder.step(&mut context, BuildReply::Diagnostic) else {
            panic!("the final output reply completes the list");
        };
        assert_eq!(list.print(CmdListPrint::empty()), b"send-keys first");
        assert_eq!(context.flags, CmdParseFlags::VERBOSE);
        assert_eq!(context.line, 8);
    }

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
        let block = Rc::new(CmdList::new(
            core.client_borrow()
                .queue()
                .list_groups(),
            core.mux_borrow()
                .widths(),
        ));
        let long = ArgString::from(vec![0xff; 24]);
        let storage = long.as_ptr();
        let mut tree = ParseTree::default();
        tree.arguments_mut()
            .extend([
                ParseArgument::Value(ArgValue::from(c"12345678901234567890123")),
                ParseArgument::Value(ArgValue::String(long)),
                ParseArgument::Value(ArgValue::Commands(Rc::clone(&block))),
                ParseArgument::Commands(7..9),
                ParseArgument::Value(ArgValue::from(c"tail")),
            ]);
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
        let mut context = Context::new(core.command_borrow(), &input);
        let tree = context
            .parse(Source::buffer(
                b"bind-key x { send-keys first }\nbind-key y { send-keys second }\nsend-keys tail",
            ))
            .unwrap();
        let root = tree
            .root()
            .clone();
        assert_eq!(&root, tree.root());
        let mux = core.mux_borrow();
        let state = super::Context::new(
            mux.globals()
                .global_environment(),
            mux.widths(),
            core.client_borrow()
                .queue()
                .list_groups(),
            input.flags,
            None,
            input.line,
            false,
        );
        let mut builder = Builder::new(&state, tree);
        let list = context
            .build_with(&mut builder)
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
            let globals = core
                .mux_borrow()
                .globals();
            let mut options = globals
                .global_options()
                .borrow_mut();
            options
                .set_default(definition, None)
                .array_set(b"100", alias, false)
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
                let mut context = Context::new(core.command_borrow(), &input);
                let mut tree = context
                    .parse(Source::buffer(b"pin { bind-key y { send-keys using } }"))
                    .unwrap();
                let first = tree
                    .root()
                    .start;
                let command = mem::take(&mut tree.commands_mut()[first]);
                let mut alias = context
                    .parse(Source::buffer(b"if-shell -F 1 { bind-key x { send-keys alias } }"))
                    .unwrap();
                let last = &alias.commands()[alias
                    .root()
                    .end
                    - 1];
                assert_eq!(
                    last.words()
                        .end,
                    alias
                        .arguments()
                        .len(),
                    "the parser flushes the last command last"
                );
                if relocate {
                    // Exercise the fallback with valid, unreferenced storage after the last command.
                    alias
                        .arguments_mut()
                        .push(ParseArgument::Value(ArgValue::String(ArgString::from(b"unused"))));
                }
                let root = tree.splice_alias(
                    alias,
                    command
                        .words()
                        .start
                        + 1
                        ..command
                            .words()
                            .end,
                );
                tree.set_root(root);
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
            let list = crate::command::parser::parse_config(
                core.command_borrow(),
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
            let globals = core
                .mux_borrow()
                .globals();
            globals
                .global_environment()
                .borrow_mut()
                .set(b"PIN", b"before", false);
            let mut input = CommandParseInput {
                line: 7,
                ..Default::default()
            };
            let list = crate::command::parser::parse_config(
                core.command_borrow(),
                b"pin\nPIN=changed\nsend-keys $PIN",
                &mut input,
            )
            .unwrap();
            assert_eq!(list.print(CmdListPrint::empty()), b"send-keys changed ;; send-keys changed");
            assert_eq!(input.flags, CmdParseFlags::empty());
            assert_eq!(input.line, 9);
        }

        /// Given an admitted context, later environment and alias edits are read from the same cells.
        #[test]
        fn cells_remain_live_after_admission() {
            let core = crate::app::core::test_support::test_core();
            let mux = core.mux_borrow();
            let globals = mux.globals();
            globals
                .global_environment()
                .borrow_mut()
                .set(b"PIN", b"before", false);
            set_alias(&core, b"pin=send-keys before");
            let input = CommandParseInput::default();
            let shares = Rc::strong_count(mux.widths());
            let mut context = Context::new(core.command_borrow(), &input);
            assert_eq!(Rc::strong_count(mux.widths()), shares, "admission must only borrow widths");

            globals
                .global_environment()
                .borrow_mut()
                .set(b"PIN", b"after", false);
            set_alias(&core, b"pin=send-keys $PIN");
            let list = context
                .parse_buffer(b"pin")
                .unwrap();
            assert_eq!(list.print(CmdListPrint::empty()), b"send-keys after");
            assert_eq!(Rc::strong_count(mux.widths()), shares + 1);
            drop(list);
            assert_eq!(Rc::strong_count(mux.widths()), shares);
        }

        /// C cmd_parse_print_commands enters view mode before the next alias's expanded condition reads it.
        #[test]
        fn verbose_output_precedes_the_next_alias_format_observation() {
            use crate::app::driver::{RoleDriver, run_role};
            use crate::client::test_support::{register_test_client_with_session, session};
            use crate::command::queue::cmdq_next;
            use crate::queue::cmdq_get_command;

            run_role(|| async {
                let owner = crate::app::core::test_support::test_core();
                let core = owner.shared_state();
                let server = core.server_borrow();
                crate::config::test_support::install_non_command_defaults(&core);
                let (window, pane, _) = crate::mux::layout::test_support::split_window(&core, 240, 24);
                let session = session(&core, b"parse-output");
                let link = crate::server::session_links::attach(server, session, window, 0).unwrap();
                core.mux_borrow()
                    .with_registry_mut(|registry| {
                        registry
                            .session_mut(session)
                            .unwrap()
                            .set_current_key(Some(link));
                    });
                let client = register_test_client_with_session(&core, b"parse-output", session);
                set_alias(
                    &core,
                    b"observe-mode=%if #{pane_in_mode}\nsend-keys saw-view\n%else\nsend-keys no-view\n%endif",
                );
                let queued = crate::command::parser::parse(core.command_borrow(), b"send-keys", None).unwrap();
                let item = core
                    .client_borrow()
                    .admission()
                    .append(Some(client), cmdq_get_command(queued, None));
                let mut driver = RoleDriver::start(owner).unwrap();
                let mut input = CommandParseInput {
                    client: Some(client),
                    item: Some(item),
                    line: 1,
                    ..Default::default()
                };
                let source = b"send-keys before\nobserve-mode\nsend-keys after";

                let quiet =
                    crate::command::parser::parse_config(core.command_borrow(), source, &mut input).unwrap();
                assert_eq!(
                    quiet.print(CmdListPrint::empty()),
                    b"send-keys before ;; send-keys no-view ;; send-keys after"
                );
                assert_eq!(
                    Context::new(core.command_borrow(), &input).expand_format(b"#{pane_in_mode}:#{pane_mode}"),
                    b"0:"
                );

                input.flags = CmdParseFlags::VERBOSE;
                input.line = 1;
                let verbose =
                    crate::command::parser::parse_config(core.command_borrow(), source, &mut input).unwrap();

                assert_eq!(
                    verbose.print(CmdListPrint::empty()),
                    b"send-keys before ;; send-keys saw-view ;; send-keys after"
                );
                assert_eq!(
                    Context::new(core.command_borrow(), &input).expand_format(b"#{pane_in_mode}:#{pane_mode}"),
                    b"1:view-mode"
                );
                let (first_line, width) = server
                    .visible_screens()
                    .read(pane, |screen| {
                        let grid = screen.grid();
                        (
                            grid.line_text(0)
                                .unwrap(),
                            grid.width(),
                        )
                    })
                    .unwrap();
                // View mode draws its position header at the right edge of the output row.
                let mut expected = b"1: send-keys before".to_vec();
                expected.resize(width as usize - b"[0/0]".len(), b' ');
                expected.extend_from_slice(b"[0/0]");
                assert_eq!(first_line.to_bytes(), expected);
                assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 1);
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }

    mod debug_log {
        use super::*;
        use crate::platform::log::{log_add_level, log_close, log_open};

        /// Given nested blocks and an alias, when building, then debug records keep their exact DFS order.
        #[test]
        fn order() {
            const CHILD_ENV: &str = "SOMA_CMD_PARSE_LOG_CHILD";
            if std::env::var_os(CHILD_ENV).is_some() {
                let core = crate::app::core::test_support::test_core();
                let definition = crate::config::options::OptionDef::find(b"command-alias").unwrap();
                let globals = core
                    .mux_borrow()
                    .globals();
                let mut options = globals
                    .global_options()
                    .borrow_mut();
                options
                    .set_default(definition, None)
                    .array_set(b"100", b"pin=send-keys first ; bind-key x", false)
                    .unwrap();
                drop(options);
                log_add_level();
                log_open(b"cmd-parse-order");
                let mut input = CommandParseInput {
                    line: 7,
                    ..Default::default()
                };
                let list = crate::command::parser::parse_config(
                    core.command_borrow(),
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
            let run_root = std::path::Path::new(env!("SOMA_REPO_ROOT"))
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

        use crate::command::test_support::run_deep_stack;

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
            run_deep_stack(concat!(module_path!(), "::deep_config_build"), || {
                let core = crate::app::core::test_support::test_core();
                let source = source(PARSER_DEPTH, b"send-keys");
                let mut input = input();
                eprintln!("TRACE config build before depth={PARSER_DEPTH}");
                let list = crate::command::parser::parse_config(core.command_borrow(), &source, &mut input)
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
            run_deep_stack(concat!(module_path!(), "::deep_build_error"), || {
                let core = crate::app::core::test_support::test_core();
                let source = source(PARSER_DEPTH, b"missing-deep-command");
                let mut input = input();
                eprintln!("TRACE build error before depth={PARSER_DEPTH}");
                let Err(error) =
                    crate::command::parser::parse_config(core.command_borrow(), &source, &mut input)
                else {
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
            run_deep_stack(concat!(module_path!(), "::deep_syntax_cleanup"), || {
                let core = crate::app::core::test_support::test_core();
                let mut source = source(PARSER_DEPTH, b"send-keys");
                source.extend_from_slice(b"\n}");
                let mut input = input();
                eprintln!("TRACE syntax cleanup before depth={PARSER_DEPTH}");
                let Err(error) =
                    crate::command::parser::parse_config(core.command_borrow(), &source, &mut input)
                else {
                    panic!("unmatched delimiter must fail");
                };
                eprintln!("TRACE syntax cleanup after");
                assert_eq!(error.message(), b"deep.conf:8: syntax error");
            });
        }

        /// Given blocks beyond the fixed parser limit, when parsing, then memory exhaustion remains an error.
        #[test]
        fn deep_limit_error() {
            run_deep_stack(concat!(module_path!(), "::deep_limit_error"), || {
                let core = crate::app::core::test_support::test_core();
                let source = source(10_000, b"send-keys");
                let mut input = input();
                eprintln!("TRACE limit error before depth=10000");
                let Err(error) =
                    crate::command::parser::parse_config(core.command_borrow(), &source, &mut input)
                else {
                    panic!("fixed parser limit must reject input");
                };
                eprintln!("TRACE limit error after");
                assert_eq!(error.message(), b"deep.conf:7: memory exhausted");
            });
        }

        fn raw_tree() -> ParseTree {
            let mut tree = ParseTree::split_arguments(&[ArgValue::from(c"send-keys")], 1);
            for _ in 0..10_000 {
                let start = tree
                    .arguments()
                    .len();
                let root = tree
                    .root()
                    .clone();
                tree.arguments_mut()
                    .extend([
                        ParseArgument::Value(ArgValue::String(ArgString::from(b"bind-key"))),
                        ParseArgument::Value(ArgValue::String(ArgString::from(b"x"))),
                        ParseArgument::Commands(root),
                    ]);
                let index = tree
                    .commands()
                    .len();
                let end = tree
                    .arguments()
                    .len();
                tree.commands_mut()
                    .push(ParseCommand::new(1, start..end));
                tree.set_root(index..index + 1);
            }
            tree
        }

        /// Given a bottom-up raw AST, when its last owner drops, then 10000 blocks do not overflow.
        #[test]
        fn raw_ast_drop() {
            run_deep_stack(concat!(module_path!(), "::raw_ast_drop"), || {
                eprintln!("TRACE raw construct before depth=10000");
                let commands = raw_tree();
                assert_eq!(
                    commands
                        .commands()
                        .len(),
                    10_001
                );
                assert_eq!(
                    commands
                        .arguments()
                        .len(),
                    30_001
                );
                let mut range = commands
                    .root()
                    .clone();
                for _ in 0..10_000 {
                    assert_eq!(range.len(), 1);
                    let command = &commands.commands()[range.start];
                    let ParseArgument::Commands(block) = &commands.arguments()[command
                        .words()
                        .end
                        - 1]
                    else {
                        panic!("each raw parent retains its block");
                    };
                    range = block.clone();
                }
                assert_eq!(commands.commands()[range.start].words(), &(0..1));
                eprintln!("TRACE raw construct after");
                eprintln!("TRACE raw drop before");
                drop(commands);
                eprintln!("TRACE raw drop after");
            });
        }

        /// Given a deep raw AST in a failing scope, when returning an error, then implicit cleanup is safe.
        #[test]
        fn raw_error_cleanup() {
            run_deep_stack(concat!(module_path!(), "::raw_error_cleanup"), || {
                let fail = || -> std::result::Result<(), &'static str> {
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
        use crate::command::test_support::parse_command;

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
                let list = crate::command::parser::parse_config(
                    core.command_borrow(),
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
            let globals = core
                .mux_borrow()
                .globals();
            let mut options = globals
                .global_options()
                .borrow_mut();
            options
                .set_default(definition, None)
                .array_set(b"100", b"pin=send-keys first\nsend-keys second", false)
                .unwrap();
            drop(options);
            let mut input = CommandParseInput {
                line: 7,
                ..Default::default()
            };
            let list = crate::command::parser::parse_config(
                core.command_borrow(),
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
            let list = crate::command::parser::parse_config(
                core.command_borrow(),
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
            let Err(error) = crate::command::parser::parse_config(
                core.command_borrow(),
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
                let mut list = crate::command::parser::parse_config(
                    core.command_borrow(),
                    b"send-keys first\nsend-keys second",
                    &mut input,
                )
                .unwrap();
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

    /// C cmd-parse.y expanded uses the valid input target, otherwise the client's current target, for if/elif.
    #[test]
    fn conditional_formats_fall_back_to_the_client_only_when_the_input_target_is_invalid() {
        use crate::client::test_support::{register_test_client_with_session, session};

        let core = crate::app::core::test_support::test_core();
        let (window, pane, _) = crate::mux::layout::test_support::split_window(&core, 80, 24);
        let client_session = session(&core, b"client");
        let explicit_session = session(&core, b"explicit");
        let client_link =
            crate::server::session_links::attach(core.server_borrow(), client_session, window, 0).unwrap();
        let explicit_link =
            crate::server::session_links::attach(core.server_borrow(), explicit_session, window, 1).unwrap();
        let client = register_test_client_with_session(&core, b"conditional", client_session);
        let mut target = FindState::default();
        core.mux_borrow()
            .with_registry_mut(|registry| {
                registry
                    .session_mut(client_session)
                    .unwrap()
                    .set_current_key(Some(client_link));
                target.fill_from_winlink_pane(registry, explicit_link, pane, FindFlags::empty());
            });
        let mut input = CommandParseInput {
            client: Some(client),
            target,
            line: 1,
            ..Default::default()
        };
        let source = b"%if #{==:#{session_name},explicit}\nsend-keys explicit\n%elif #{==:#{session_name},client}\nsend-keys client\n%else\nsend-keys missing\n%endif\nsend-keys after";

        assert!(
            input
                .target
                .is_valid(core.command_borrow())
        );
        let explicit = crate::command::parser::parse_config(core.command_borrow(), source, &mut input).unwrap();
        assert_eq!(explicit.print(CmdListPrint::empty()), b"send-keys explicit ;; send-keys after");

        core.mux_borrow()
            .with_registry_mut(|registry| registry.detach_session_indices(explicit_session));
        assert!(
            !input
                .target
                .is_valid(core.command_borrow())
        );
        input.line = 1;
        let fallback = crate::command::parser::parse_config(core.command_borrow(), source, &mut input).unwrap();
        assert_eq!(fallback.print(CmdListPrint::empty()), b"send-keys client ;; send-keys after");
        assert_eq!(fallback.commands()[0].line(), 4);
        assert_eq!(fallback.commands()[1].line(), 8);
    }

    /// Given a verbose queue item, when groups end or building fails, then the sink receives exact lines and bytes.
    #[test]
    fn verbose_queue() {
        use crate::app::test_support::{child_log, new_run_root, run_child};
        use crate::platform::log::{log_add_level, log_close, log_open};

        const CHILD_ENV: &str = "SOMA_PARSE_VERBOSE_CHILD";
        if std::env::var_os(CHILD_ENV).is_some() {
            let core = crate::app::core::test_support::test_core();
            let definition = crate::config::options::OptionDef::find(b"command-alias").unwrap();
            let globals = core
                .mux_borrow()
                .globals();
            let mut options = globals
                .global_options()
                .borrow_mut();
            let aliases = options.set_default(definition, None);
            aliases
                .array_set(b"100", b"pin=send-keys first\nsend-keys second", false)
                .unwrap();
            aliases
                .array_set(b"101", b"none=", false)
                .unwrap();
            drop(options);
            let item = core
                .client_borrow()
                .admission()
                .append(None, crate::command::test_support::empty_command(&core));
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
                assert_eq!(
                    crate::command::parser::parse_config(core.command_borrow(), source, &mut input).is_ok(),
                    success
                );
            }
            let mut input = CommandParseInput {
                flags: CmdParseFlags::VERBOSE,
                line: 7,
                item: Some(item),
                ..Default::default()
            };
            crate::command::parser::parse_config(core.command_borrow(), b"send-keys raw\\376", &mut input)
                .unwrap();
            input.flags = CmdParseFlags::empty();
            crate::command::parser::parse_config(core.command_borrow(), b"send-keys quiet", &mut input).unwrap();
            log_close();
            drain_global_queue(core);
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
            let globals = core
                .mux_borrow()
                .globals();
            let mut options = globals
                .global_options()
                .borrow_mut();
            options
                .set_default(definition, None)
                .array_set(b"100", alias, false)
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
            let Err(error) = crate::command::parser::parse_config(core.command_borrow(), b"pin", &mut input)
            else {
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
        let globals = core
            .mux_borrow()
            .globals();
        {
            let mut options = globals
                .global_options()
                .borrow_mut();
            options
                .set_default(definition, None)
                .array_set(b"100", b"pin=send-keys first ; send-keys", false)
                .unwrap();
        }
        for flags in [CmdParseFlags::VERBOSE, CmdParseFlags::VERBOSE | CmdParseFlags::NO_ALIAS] {
            let mut input = CommandParseInput {
                flags,
                line: 7,
                ..Default::default()
            };

            // When
            let result = crate::command::parser::parse_config(core.command_borrow(), b"pin last", &mut input);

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
        {
            let mut options = globals
                .global_options()
                .borrow_mut();
            options
                .set_default(definition, None)
                .array_set(b"100", b"pin=pin", false)
                .unwrap();
        }
        let Err(error) = crate::command::parser::parse(core.command_borrow(), b"pin", None) else {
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
            let list = crate::command::parser::parse_config(core.command_borrow(), source, &mut input)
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
