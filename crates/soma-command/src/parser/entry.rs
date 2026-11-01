//! Command-context admission for command text, configuration sources and argv.

use std::fs::File;
use std::rc::Rc;

use bstr::BString;
use soma_config::options::option_def::OptionDef;
use soma_config::options::option_store::command_alias as cmd_get_alias;
use soma_format::format_tree::{FormatFlags, FormatTree};
use soma_format::jobs::cache_identity::FormatTag;
use soma_format::syntax::format_true;
use soma_kernel::error::Result;
use soma_kernel::model_key::ClientKey;
use soma_kernel::queue_item::QueueItemId;
use soma_kernel::target::FindFlags;
use soma_language::arg_value::ArgValue;
use soma_language::cmd_list::CmdList;
use soma_language::cmd_parse_flags::CmdParseFlags;
use soma_parser::context::{BuildReply, BuildStep, Builder, Context as ParseContext};
use soma_parser::grammar::{GrammarState, GrammarStep, Parser};
use soma_parser::lexer::{CharacterSource, FileInput, Source};
use soma_parser::parse_tree::ParseTree;
use soma_platform::log::log_bytes::LogBytes;
use soma_text::c_string::c_string_bytes;

use super::command_parse_input::CommandParseInput;
use crate::command_borrow::CommandBorrow;
use crate::queue::queues::CommandQueues;
use crate::target::find_state::FindState;

/// Parses command text up to its first NUL as one group, using default input when none is given.
pub fn parse(
    command: CommandBorrow<'_>,
    text: &[u8],
    input: Option<&mut CommandParseInput>,
) -> Result<Rc<CmdList>> {
    let text = c_string_bytes(text);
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
pub fn parse_config(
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
        soma_platform::log_debug!(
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

#[cfg(test)]
mod tests {
    // Language behaviour seen through the command parse entry: these cases build their input from command text.
    mod args_refusals {
        use soma_kernel::error::Message;

        /// Given invalid command arguments, when parsed, then the reported bytes retain their command context.
        #[test]
        fn messages() {
            use crate::{parser, test_fixtures};
            let core = test_fixtures::test_core();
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
                let error = parser::entry::parse(core.command_borrow(), source, None)
                    .err()
                    .expect("arguments are refused");
                assert_eq!(error.message(), expected, "{}", source.escape_ascii());
            }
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
    mod args_snapshot {
        use std::fmt::Write as _;
        use std::rc::Rc;
        use std::result;

        use bstr::{BStr, BString};
        use soma_kernel::error::{Code, CommandError, Message, NumberRefusal, Result};
        use soma_language::arg_string::ArgString;
        use soma_language::arg_value::ArgValue;
        use soma_language::args::Args;
        use soma_language::argument_parse_spec::{ArgumentParseKind, ArgumentParseSpec};
        use soma_language::cmd_list::{CmdList, CmdListPrint};
        use soma_language::cmd_parse_flags::CmdParseFlags;
        use soma_text::c_string::c_string_bytes;

        use crate::parser::command_parse_input::CommandParseInput;
        use crate::test_fixtures::CommandFixture;
        use crate::{parser, test_fixtures};

        fn positional_words(args: &Args) -> Vec<&BStr> {
            args.values()
                .iter()
                .filter_map(|value| match value {
                    ArgValue::None => None,
                    _ => Some(BStr::new(c_string_bytes(value.text()))),
                })
                .collect()
        }

        /// Recorded from the old C-shaped argument representation.
        const SNAPSHOT_HASH: u64 = 15_248_573_545_854_796_605;

        enum Input {
            Word(&'static [u8]),
            Commands(&'static str),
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
            &[Word(b"cmd"), Word(b"-c"), Commands("display-message hi")],
            &[Word(b"cmd"), Commands("display-message hi ; list-keys")],
            &[Word(b"cmd"), Word(b"-C"), Commands("kill-server")],
            &[Word(b"cmd"), Word(b"a"), Word(b"b c"), Word(b"~")],
            &[Word(b"cmd"), Word(b"%1-%2"), Commands("display-message '%1'")],
            &[Word(b"cmd"), Word(b""), Word(b"\"q\"")],
            &[Word(b"cmd"), Word(b"-p"), Word(b"-C"), Word(b"x")],
            &[Word(b"cmd"), Word(b"-bC"), Word(b"x"), Word(b"y")],
        ];

        fn commands_at_zero(_args: &Args, index: usize, _cursor: &mut usize) -> Result<ArgumentParseKind> {
            if index == 0 {
                return Ok(ArgumentParseKind::ARGS_PARSE_COMMANDS);
            }
            Ok(ArgumentParseKind::ARGS_PARSE_STRING)
        }

        fn commands_or_string(_args: &Args, _index: usize, _cursor: &mut usize) -> Result<ArgumentParseKind> {
            Ok(ArgumentParseKind::ARGS_PARSE_COMMANDS_OR_STRING)
        }

        fn refuse_second(_args: &Args, index: usize, _cursor: &mut usize) -> Result<ArgumentParseKind> {
            if index == 1 {
                return Err(CommandError::ArgumentsAboveMaximum {
                    maximum: 1,
                }
                .into());
            }
            Ok(ArgumentParseKind::ARGS_PARSE_STRING)
        }

        fn depends_on_flag(args: &Args, _index: usize, _cursor: &mut usize) -> Result<ArgumentParseKind> {
            if args.flag_count(b'C') != 0 {
                return Ok(ArgumentParseKind::ARGS_PARSE_COMMANDS_OR_STRING);
            }
            Ok(ArgumentParseKind::ARGS_PARSE_STRING)
        }

        /// The type of `ArgumentParseSpec::cb`, whose language alias is crate-private.
        type PositionCallback = Option<fn(&Args, usize, &mut usize) -> Result<ArgumentParseKind>>;

        fn specs() -> Vec<ArgumentParseSpec> {
            let spec = |template: &'static str, lower, upper, cb: PositionCallback| ArgumentParseSpec {
                template,
                lower,
                upper,
                cb,
            };
            vec![
                spec("abc:d::vt:", 0, u32::MAX, None),
                spec("nrN:T:", 1, u32::MAX, Some(commands_or_string)),
                spec("", 0, 2, None),
                spec("Cp::t:", 1, 3, Some(commands_at_zero)),
                spec("x:", 0, u32::MAX, Some(refuse_second)),
                spec("Cbt:", 0, u32::MAX, Some(depends_on_flag)),
            ]
        }

        const SOURCES: &[&str] = &[
            "bind-key -n x { display-message hi ; list-keys }",
            "bind-key -T copy-mode -N note x send-keys -X cancel",
            "bind -r C-a send-prefix",
            "if-shell -F 1 { display-message yes } { display-message no }",
            "new-window -e A=1 -e B=2 -n name 'echo hi'",
            "display-message -p '#{session_name}'",
            "display-message -Q",
            "display-message -?",
            "run-shell -C { display-message x }",
            "run-shell { display-message x }",
            "set-option -g status-left '~'",
            "confirm-before -p 'ok?' kill-server",
            "split-window -l 50% -e X=y",
            "send-keys -t0 a b c",
            "unknown-command",
            "s",
            "list-keys -T",
            "kill-server extra",
            "resize-pane -Z -x 10",
            "command-prompt -p a,b { rename-window '%1' }",
            "display-menu -T title a b { display-message a } '' c d { kill-server }",
            "set-option -g @x \"a b\" ; set-option -g @y 'it''s'",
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

        fn shown_number(result: result::Result<i64, NumberRefusal>) -> (i64, String) {
            match result {
                Ok(number) => (number, "(null)".to_owned()),
                Err(refusal) => (0, shown(&refusal.message())),
            }
        }

        fn parsed_list(core: &CommandFixture, source: &str) -> Rc<CmdList> {
            let mut input = CommandParseInput {
                flags: CmdParseFlags::NO_ALIAS,
                ..Default::default()
            };
            let Ok(list) = parser::entry::parse(core.command_borrow(), source.as_bytes(), Some(&mut input))
            else {
                panic!("the test source parses");
            };
            list
        }

        // --- the representation-specific half of the harness ---

        fn input_values(core: &CommandFixture, inputs: &[Input]) -> Vec<ArgValue> {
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
        fn parse(
            core: &CommandFixture,
            spec: &ArgumentParseSpec,
            inputs: &[Input],
        ) -> result::Result<Args, String> {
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

        fn describe(core: &CommandFixture, out: &mut String, arguments: &Args) {
            let mux = core.mux_borrow();
            writeln!(out, "  print: {}", shown(&arguments.print(mux.widths()))).unwrap();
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

            let words: Vec<String> = positional_words(arguments)
                .into_iter()
                .map(|word| shown(word))
                .collect();
            writeln!(out, "  vector: {words:?}").unwrap();

            let copy = arguments.copy_with_template(
                core.client_borrow()
                    .queue()
                    .list_groups(),
                mux.widths(),
                &[BString::from(b"X"), BString::from(b"Y")],
            );
            let copied_flags: Vec<String> = copy
                .flags()
                .map(|flag| format!("{}x{}", flag.escape_ascii(), copy.flag_count(flag)))
                .collect();
            writeln!(out, "  copy: {} {copied_flags:?}", shown(&copy.print(mux.widths()))).unwrap();
        }

        fn transcript() -> String {
            let _core = test_fixtures::test_core();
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
                            Commands(source) => format!("{{ {source} }}"),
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
                let shown =
                    match parser::entry::parse(_core.command_borrow(), source.as_bytes(), Some(&mut input)) {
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
                writeln!(out, "source {}: {shown}", source).unwrap();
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

    mod args_copy {
        use bstr::{BStr, BString};
        use soma_language::arg_value::ArgValue;
        use soma_language::cmd_list::CmdListPrint;

        use crate::parser::command_parse_input::CommandParseInput;

        /// Given nested blocks and split groups, when template copied, then every edge and group split is preserved.
        #[test]
        fn copy_groups() {
            use crate::{parser, test_fixtures};
            let core = test_fixtures::test_core();
            let source = parser::entry::parse_config(
                core.command_borrow(),
                b"if-shell true { if-shell true { display-message -t '%1' '%1' }; display-message '%%' }\ndisplay-message '%1%'",
                &mut CommandParseInput::default(),
            ).unwrap();
            let before = source.print(CmdListPrint::empty());
            let copy = source.copy_with_template(
                core.client_borrow()
                    .queue()
                    .list_groups(),
                core.mux_borrow()
                    .widths(),
                &[BString::from(b"done")],
            );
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

    mod cmd_list_stored_lists {
        use soma_language::cmd_list::CmdListPrint;

        use crate::parser::command_parse_input::CommandParseInput;
        use crate::test_fixtures::test_core;

        #[test]
        fn print_modes_preserve_separator_and_group_bytes() {
            use crate::parser;
            let core = test_core();
            let list = parser::entry::parse_config(
                core.command_borrow(),
                b"bind-key x { send-keys 'one;two' }; send-keys second\nsend-keys third",
                &mut CommandParseInput::default(),
            )
            .unwrap();
            assert_eq!(
                list.print(CmdListPrint::empty()),
                b"bind-key x { send-keys \"one;two\" } ; send-keys second ;; send-keys third"
            );
            assert_eq!(
                list.print(CmdListPrint::ESCAPED),
                b"bind-key x { send-keys \"one;two\" } \\; send-keys second \\;\\; send-keys third"
            );
            assert_eq!(
                list.print(CmdListPrint::NO_GROUPS),
                b"bind-key x { send-keys \"one;two\" } ; send-keys second ; send-keys third"
            );
            assert_eq!(
                list.print(CmdListPrint::ESCAPED | CmdListPrint::NO_GROUPS),
                b"bind-key x { send-keys \"one;two\" } \\; send-keys second \\; send-keys third"
            );
        }
    }

    mod cmd_list_sources {
        use bstr::{BStr, BString};
        use soma_kernel::error::Message;

        /// Given a raw source name with a NUL, when its text is parsed, then each command keeps the name up to the NUL.
        #[test]
        fn raw_source_and_nul_cut() {
            use crate::{parser, test_fixtures};
            let core = test_fixtures::test_core();
            let mut input = parser::command_parse_input::CommandParseInput {
                file: Some(BString::from(b"file-\xff\0ignored")),
                line: 17,
                ..Default::default()
            };
            let list = parser::entry::parse_config(core.command_borrow(), b"list-keys ; list-keys", &mut input)
                .unwrap_or_else(|cause| {
                    panic!(
                        "command was rejected: {}",
                        cause
                            .message()
                            .escape_ascii()
                    )
                });
            for command in list.commands() {
                assert_eq!(command.file(), Some(BStr::new(b"file-\xff")));
                assert_eq!(command.line(), 17);
            }
        }
    }

    /// Behaviour pinned across the change of the command and command-list
    /// representation.
    ///
    /// Command strings and argvs go through the real parser (aliases, `;`,
    /// newlines, nested `{ }` blocks, argv `\;`), and every result is written
    /// down: each print form, every command's name, group, source, parse flags
    /// and printed text, the flag queries, and a template copy. Direct
    /// parser errors and the append / append-all / move operations follow.
    /// Group numbers come from a process-wide counter, so they are recorded as
    /// the order in which each group was first seen. The transcript is long, so
    /// only its hash is kept; a mismatch prints it.
    mod cmd_list_snapshot {
        use std::collections::HashMap;
        use std::fmt::Write as _;
        use std::rc::Rc;
        use std::result;

        use bstr::BString;
        use soma_config::options::option_store::OptionStore;
        use soma_config::options::table::OPTIONS_TABLE;
        use soma_kernel::error::{Message, Result};
        use soma_language::arg_string::ArgString;
        use soma_language::arg_value::ArgValue;
        use soma_language::catalogue::registration;
        use soma_language::cmd_list::{CmdList, CmdListPrint};
        use soma_language::cmd_parse_flags::CmdParseFlags;
        use soma_language::command_spec::CmdEntryFlags;
        use soma_text::width::width_table::WidthTable;

        use crate::parser::command_parse_input::CommandParseInput;
        use crate::test_fixtures::CommandFixture;
        use crate::{parser, test_fixtures};

        /// Recorded from the TAILQ-based `Command`/`CmdList` implementation.
        const SNAPSHOT_HASH: u64 = 7_502_695_116_266_572_114;

        const SOURCES: &[&str] = &[
            "",
            "display-message hi",
            "display-message a ; display-message b",
            "display-message a\ndisplay-message b ; list-keys\n\nkill-server",
            "bind-key -n x { display-message hi ; list-keys }",
            "bind x { if-shell -F 1 { display-message a ; display-message b } { run-shell -C { list-keys } } }",
            "if-shell -F 1 { display-message yes } { display-message no } ; list-keys",
            "new-window -n name 'echo hi' ; select-window -t0",
            "splitp -h",
            "info",
            "choose-window -Z ; server-info",
            "multi ; kill-server",
            "multi\nmulti",
            "lsk -T root",
            "list-k",
            "s",
            "unknown-command",
            "display-message -Q",
            "kill-server extra",
            "confirm-before -p 'ok?' 'kill-server'",
            "set-option -g @x \"a b\" ; set-option -g @y 'it''s'",
            "display-message '%1' %2 \"%%\" '%%%'",
            "display-message {",
            "start-server ; lock-server ; list-keys",
            "attach-session ; detach-client",
        ];

        /// Parse input variants: file and line, one group, and no aliases.
        const INPUTS: &[(CmdParseFlags, Option<&str>, u32)] = &[
            (CmdParseFlags::empty(), Some("test.conf"), 7),
            (CmdParseFlags::ONE_GROUP, None, 0),
            (CmdParseFlags::NO_ALIAS, None, 3),
        ];

        enum Word {
            Text(&'static [u8]),
            Commands(&'static str),
        }
        use Word::{Commands, Text};

        const ARGVS: &[&[Word]] = &[
            &[Text(b"display-message"), Text(b"a;"), Text(b"list-keys")],
            &[Text(b"display-message"), Text(b"a\\;"), Text(b"b")],
            &[Text(b"display-message"), Text(b"a"), Text(b";"), Text(b"kill-server")],
            &[Text(b"new-window"), Text(b";"), Text(b";")],
            &[Text(b"splitp"), Text(b";"), Text(b"multi")],
            &[Text(b"if-shell"), Text(b"-F"), Text(b"1"), Commands("display-message x ; list-keys")],
            &[Text(b"bind-key"), Text(b"x"), Commands("display-message '%1'"), Text(b";"), Text(b"list-keys")],
        ];

        /// Every command-entry flag the queue and client ask lists about.
        const FLAGS: &[CmdEntryFlags] = &[
            CmdEntryFlags::START_SERVER,
            CmdEntryFlags::READ_ONLY,
            CmdEntryFlags::AFTER_HOOK,
            CmdEntryFlags::CLIENT_C_FLAG,
            CmdEntryFlags::CLIENT_T_FLAG,
            CmdEntryFlags::CLIENT_CAN_FAIL,
        ];

        /// FNV-1a: a fixed, dependency-free digest of the transcript.
        fn digest(bytes: &[u8]) -> u64 {
            bytes
                .iter()
                .fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
                    // Wraps like C: FNV-1a multiplies modulo 2^64.
                    (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
                })
        }

        fn shown(text: &[u8]) -> String {
            text.escape_ascii()
                .to_string()
        }

        /// Group numbers in the order they were first seen.
        #[derive(Default)]
        struct Groups(HashMap<u32, usize>);

        impl Groups {
            fn name(&mut self, group: u32) -> usize {
                let next = self
                    .0
                    .len();
                *self
                    .0
                    .entry(group)
                    .or_insert(next)
            }
        }

        /// Server options holding the default `command-alias` plus one alias
        /// that expands to two commands.
        fn alias_options(options: &mut OptionStore) {
            let table = OPTIONS_TABLE
                .iter()
                .find(|entry| entry.name == "command-alias")
                .expect("command-alias is in the options table");
            options
                .set_default(table, None)
                .array_set(b"100", b"multi=display-message m1 ; display-message m2", false)
                .expect("the test alias is accepted");
        }

        // --- the representation-specific half of the harness ---

        /// A single parsed command, or the parse error.
        fn parse_one(core: &CommandFixture, words: &[&str]) -> result::Result<CmdList, String> {
            let mut values: Vec<ArgValue> = words
                .iter()
                .map(|word| ArgValue::from(*word))
                .collect();
            let file = Some(Rc::from(b"one.conf".as_slice()));
            let mut list = CmdList::new(
                core.client_borrow()
                    .queue()
                    .list_groups(),
                core.mux_borrow()
                    .widths(),
            );
            registration::append_parsed(&mut list, &mut values, file, 11, CmdParseFlags::empty()).map_err(
                |cause| {
                    cause
                        .message()
                        .escape_ascii()
                        .to_string()
                },
            )?;
            Ok(list)
        }

        // --- end of the representation-specific half ---

        fn describe(widths: &WidthTable, out: &mut String, list: &CmdList, groups: &mut Groups) {
            for flags in [
                CmdListPrint::empty(),
                CmdListPrint::ESCAPED,
                CmdListPrint::NO_GROUPS,
                CmdListPrint::ESCAPED | CmdListPrint::NO_GROUPS,
            ] {
                // The transcript digest keeps the numeric flag values.
                writeln!(out, "  print {}: {}", flags.bits(), shown(&list.print(flags))).unwrap();
            }
            for command in list.commands() {
                let file = command
                    .file()
                    .map_or_else(|| "(null)".to_owned(), |file| shown(file));
                writeln!(
                    out,
                    "  command {} group {} source {}:{} flags {}: {}",
                    shown(
                        command
                            .entry()
                            .name
                            .as_bytes()
                    ),
                    groups.name(command.group()),
                    file,
                    command.line(),
                    command
                        .parse_flags()
                        .bits(),
                    shown(&command.print(widths)),
                )
                .unwrap();
            }
            let all: Vec<_> = FLAGS
                .iter()
                .map(|&flag| i32::from(list.all_have(flag)))
                .collect();
            let any: Vec<_> = FLAGS
                .iter()
                .map(|&flag| i32::from(list.any_have(flag)))
                .collect();
            writeln!(out, "  all {all:?} any {any:?}").unwrap();
        }

        /// The list, then its template copy, then the list again to show the
        /// copy left it alone.
        fn describe_with_copy(core: &CommandFixture, out: &mut String, list: &CmdList) {
            let mut groups = Groups::default();
            describe(
                core.mux_borrow()
                    .widths(),
                out,
                list,
                &mut groups,
            );
            let template = [BString::from(b"X"), BString::from(b"Y'")];
            let copy = list.copy_with_template(
                core.client_borrow()
                    .queue()
                    .list_groups(),
                core.mux_borrow()
                    .widths(),
                &template,
            );
            writeln!(out, " copy:").unwrap();
            describe(
                core.mux_borrow()
                    .widths(),
                out,
                &copy,
                &mut groups,
            );
            writeln!(out, " after copy:").unwrap();
            describe(
                core.mux_borrow()
                    .widths(),
                out,
                list,
                &mut groups,
            );
        }

        fn record_result(core: &CommandFixture, out: &mut String, result: Result<Rc<CmdList>>) {
            match result {
                Ok(list) => describe_with_copy(core, out, &list),
                Err(error) => writeln!(
                    out,
                    " error: {}",
                    error
                        .message()
                        .escape_ascii()
                )
                .unwrap(),
            }
        }

        fn record_sources(core: &CommandFixture, out: &mut String) {
            for &(flags, file, line) in INPUTS {
                for source in SOURCES {
                    let mut input = CommandParseInput {
                        flags,
                        file: file.map(|file| BString::from(file.as_bytes())),
                        line,
                        ..Default::default()
                    };
                    let result =
                        parser::entry::parse(core.command_borrow(), source.as_bytes(), Some(&mut input));
                    // The recorded transcript quotes sources the way `CStr`'s Debug did (byte escapes, `'` escaped).
                    writeln!(
                        out,
                        "source {} \"{}\":",
                        flags.bits(),
                        source
                            .as_bytes()
                            .escape_ascii()
                    )
                    .unwrap();
                    record_result(core, out, result);
                }
            }
        }

        fn record_argvs(core: &CommandFixture, out: &mut String) {
            for argv in ARGVS {
                let mut shown = Vec::new();
                let mut values = Vec::new();
                for word in *argv {
                    match word {
                        Text(bytes) => {
                            shown.push(
                                bytes
                                    .escape_ascii()
                                    .to_string(),
                            );
                            values.push(ArgValue::String(ArgString::from(*bytes)));
                        }
                        Commands(source) => {
                            shown.push(format!("{{ {source} }}"));
                            values.push(ArgValue::from(parsed(core, source)));
                        }
                    }
                }
                writeln!(out, "argv {shown:?}:").unwrap();
                let result = parser::entry::parse_arguments(core.command_borrow(), &values, None);
                drop(values);
                record_result(core, out, result);
            }
        }

        fn record_single_commands(core: &CommandFixture, out: &mut String) {
            let cases: &[&[&str]] = &[
                &[],
                &["s"],
                &["nothing-like-this"],
                &["display-message", "-Q"],
                &["kill-server", "extra"],
                &["bind-key", "-T"],
                &["list-keys", "-T", "root"],
                &["splitp", "-h"],
            ];
            for words in cases {
                match parse_one(core, words) {
                    Err(cause) => writeln!(out, "one {words:?}: error {cause}").unwrap(),
                    Ok(list) => {
                        writeln!(out, "one {words:?}:").unwrap();
                        describe_with_copy(core, out, &list);
                    }
                }
            }
        }

        fn parsed(core: &CommandFixture, source: &str) -> Rc<CmdList> {
            let Ok(list) = parser::entry::parse(core.command_borrow(), source.as_bytes(), None) else {
                panic!("the test source parses");
            };
            list
        }

        fn parsed_owned(core: &CommandFixture, source: &str) -> CmdList {
            match Rc::try_unwrap(parsed(core, source)) {
                Ok(list) => list,
                Err(_) => panic!("the parsed list has no other owner"),
            }
        }

        fn record_list_operations(core: &CommandFixture, out: &mut String) {
            let mut groups = Groups::default();
            let clients = core.client_borrow();

            // append-all takes the commands into the target's group.
            let mut target = parsed_owned(core, "display-message t1\ndisplay-message t2");
            let mut from = parsed_owned(core, "list-keys\nkill-server ; lock-server");
            target.append_all(&mut from);
            writeln!(out, "append-all target:").unwrap();
            describe(
                core.mux_borrow()
                    .widths(),
                out,
                &target,
                &mut groups,
            );
            writeln!(out, "append-all source:").unwrap();
            describe(
                core.mux_borrow()
                    .widths(),
                out,
                &from,
                &mut groups,
            );

            // A move of a one-group list: its commands get a group of their own, then
            // the target starts another for whatever is appended next.
            let mut moved = parsed_owned(core, "display-message m1\ndisplay-message m2");
            target.start_group(
                clients
                    .queue()
                    .list_groups(),
            );
            target.append_all(&mut moved);
            target.start_group(
                clients
                    .queue()
                    .list_groups(),
            );
            target.append_all(&mut parse_one(core, &["list-buffers"]).unwrap());
            writeln!(out, "move target:").unwrap();
            describe(
                core.mux_borrow()
                    .widths(),
                out,
                &target,
                &mut groups,
            );
            writeln!(out, "move source:").unwrap();
            describe(
                core.mux_borrow()
                    .widths(),
                out,
                &moved,
                &mut groups,
            );

            // Appending to an emptied source uses the source's own group.
            let mut emptied = parsed_owned(core, "display-message e");
            target.start_group(
                clients
                    .queue()
                    .list_groups(),
            );
            target.append_all(&mut emptied);
            target.start_group(
                clients
                    .queue()
                    .list_groups(),
            );
            emptied.append_all(&mut parse_one(core, &["list-sessions"]).unwrap());
            emptied.append_all(&mut parse_one(core, &["list-windows"]).unwrap());
            writeln!(out, "emptied source:").unwrap();
            describe(
                core.mux_borrow()
                    .widths(),
                out,
                &emptied,
                &mut groups,
            );

            writeln!(out, "final target:").unwrap();
            describe_with_copy(core, out, &target);
        }

        fn transcript() -> String {
            let core = test_fixtures::test_core();
            let mut out = String::new();
            {
                let globals = core
                    .mux_borrow()
                    .globals();
                let mut options = globals
                    .global_options()
                    .borrow_mut();
                alias_options(&mut options);
            }
            record_sources(&core, &mut out);
            record_argvs(&core, &mut out);
            record_single_commands(&core, &mut out);
            record_list_operations(&core, &mut out);
            out
        }

        #[test]
        fn parse_print_copy_and_list_operations_match_the_recorded_transcript() {
            let transcript = transcript();
            assert_eq!(
                digest(transcript.as_bytes()),
                SNAPSHOT_HASH,
                "command transcript changed:\n{transcript}"
            );
        }
    }

    mod cmd_list_copy_log {
        use std::path::{Path, PathBuf};
        use std::time::Duration;
        use std::{fs, process};

        use bstr::BString;
        use soma_language::cmd_list::CmdListPrint;
        use soma_platform::log::logger::{log_add_level, log_close, log_open};
        use soma_test_harness::child_test;
        use soma_test_harness::child_test::ChildTest;
        use soma_text::vis::{VisFlags, strvisx_into};

        const LOG_PREFIX: &str = "tmux-cmd-log-argv-";

        fn new_run_root() -> PathBuf {
            let run_root = child_test::repo_root()
                .join("_ref/tmp")
                .join(format!("cmd-log-argv-{}", process::id()));
            fs::create_dir_all(&run_root).expect("failed to create cmd_log_argv capture directory");
            run_root
        }

        fn child_log_bytes(run_root: &Path) -> Vec<u8> {
            fs::read_dir(run_root)
                .expect("failed to inspect cmd_log_argv capture directory")
                .map(|entry| {
                    entry
                        .expect("failed to inspect cmd_log_argv capture artifact")
                        .path()
                })
                .find(|path| {
                    path.file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| name.starts_with(LOG_PREFIX))
                })
                .map(|path| fs::read(path).expect("failed to read cmd_log_argv capture log"))
                .unwrap_or_default()
        }

        fn log_messages(log: &[u8]) -> Vec<Vec<u8>> {
            log.split(|&byte| byte == b'\n')
                .filter(|line| !line.is_empty())
                .map(|line| {
                    let space = line
                        .iter()
                        .position(|&byte| byte == b' ')
                        .expect("log line has no timestamp");
                    line[space + 1..].to_vec()
                })
                .collect()
        }

        fn vis_bytes(src: &[u8]) -> Vec<u8> {
            assert!(!src.contains(&0), "fixture bytes must not contain NUL");
            let mut encoded = Vec::with_capacity(src.len());
            strvisx_into(&mut encoded, src, VisFlags::OCTAL | VisFlags::CSTYLE | VisFlags::TAB | VisFlags::NL);
            encoded
        }

        /// Given enabled logging, when nested templates copy, then list entry and exit logs bracket Args logs.
        #[test]
        fn log_order() {
            use std::fs;
            let run_root = new_run_root();
            let output = ChildTest::new("parser::entry::tests::cmd_list_copy_log::log_child")
                .env("SOMA_CMD_COPY_LOG_CHILD", "1")
                .env("LC_ALL", "C")
                .current_dir(&run_root)
                .timeout(Duration::from_secs(5))
                .output();
            assert!(
                output
                    .status
                    .success(),
                "copy log child failed: {output:?}"
            );
            let log = child_log_bytes(&run_root);
            let expected: &[&[u8]] = &[
                b"cmd_list_copy: bind-key x { display-message \"%1\" ; kill-server }",
                b"args_copy: argv[0]=changed",
                b"cmd_list_copy: display-message \"%1\" ; kill-server",
                b"args_copy: argv[0]=changed",
                b"cmd_template_replace: %1 -> changed",
                b"args_copy: argv[0]=changed",
                b"cmd_list_copy: display-message changed ; kill-server",
                b"cmd_list_copy: bind-key x { display-message changed ; kill-server }",
            ];
            let expected: Vec<_> = expected
                .iter()
                .map(|line| vis_bytes(line))
                .collect();
            assert_eq!(log_messages(&log), expected);
            fs::remove_dir_all(run_root).unwrap();
        }

        /// Given the isolated logging child, when invoked, then only template-copy logs are captured.
        #[test]
        fn log_child() {
            use std::env;

            use crate::{parser, test_fixtures};
            if env::var_os("SOMA_CMD_COPY_LOG_CHILD").is_none() {
                return;
            }
            let core = test_fixtures::test_core();
            let source = parser::entry::parse(
                core.command_borrow(),
                b"bind-key x { display-message '%1' ; kill-server }",
                None,
            )
            .unwrap();
            log_add_level();
            log_open(b"cmd-log-argv");
            let copy = source.copy_with_template(
                core.client_borrow()
                    .queue()
                    .list_groups(),
                core.mux_borrow()
                    .widths(),
                &[BString::from(b"changed")],
            );
            log_close();
            assert_eq!(
                copy.print(CmdListPrint::empty()),
                b"bind-key x { display-message changed ; kill-server }"
            );
        }
    }

    mod admission {
        use soma_language::cmd_list::CmdListPrint;

        use super::super::*;
        use crate::test_fixtures::{CommandFixture, drain_global_queue};

        fn set_alias(core: &CommandFixture, alias: &[u8]) {
            let definition = OptionDef::find(b"command-alias").unwrap();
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

        /// Given an admitted context, later environment and alias edits are read from the same cells.
        #[test]
        fn cells_remain_live_after_admission() {
            use crate::test_fixtures;
            let core = test_fixtures::test_core();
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
            use soma_queue::queue_item_batch::cmdq_get_command;
            use soma_server::session_links;
            use soma_test_harness::local_runtime::run_local as run_role;

            use crate::queue::queues::cmdq_next;
            use crate::test_fixtures;
            use crate::test_fixtures::root::clients::{register_test_client_with_session, session};
            use crate::test_fixtures::{IoFixture, root};

            run_role(|| async {
                let owner = test_fixtures::test_core();
                let core = owner.shared_state();
                let server = core.server_borrow();
                test_fixtures::initialize_options(core.mux_borrow());
                let (window, pane, _) = root::split_window(&core, 240, 24);
                let session = session(&core, b"parse-output");
                let link = session_links::attach(server, session, window, 0).unwrap();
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
                // The queued item only anchors the parse; the core test table runs `wait-for` as a recorder.
                let queued = parse(core.command_borrow(), b"wait-for anchor", None).unwrap();
                let item = core
                    .client_borrow()
                    .admission()
                    .append(Some(client), cmdq_get_command(queued, None));
                let mut driver = IoFixture::start(owner).unwrap();
                let mut input = CommandParseInput {
                    client: Some(client),
                    item: Some(item),
                    line: 1,
                    ..Default::default()
                };
                let source = b"send-keys before\nobserve-mode\nsend-keys after";

                let quiet = parse_config(core.command_borrow(), source, &mut input).unwrap();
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
                let verbose = parse_config(core.command_borrow(), source, &mut input).unwrap();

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
                assert_eq!(first_line.as_slice(), expected);
                assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 1);
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// C cmd-parse.y expanded uses the valid input target, otherwise the client's current target, for if/elif.
        #[test]
        fn conditional_formats_fall_back_to_the_client_only_when_the_input_target_is_invalid() {
            use soma_server::session_links;

            use crate::test_fixtures;
            use crate::test_fixtures::root;
            use crate::test_fixtures::root::clients::{register_test_client_with_session, session};

            let core = test_fixtures::test_core();
            let (window, pane, _) = root::split_window(&core, 80, 24);
            let client_session = session(&core, b"client");
            let explicit_session = session(&core, b"explicit");
            let client_link = session_links::attach(core.server_borrow(), client_session, window, 0).unwrap();
            let explicit_link =
                session_links::attach(core.server_borrow(), explicit_session, window, 1).unwrap();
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
            let explicit = parse_config(core.command_borrow(), source, &mut input).unwrap();
            assert_eq!(explicit.print(CmdListPrint::empty()), b"send-keys explicit ;; send-keys after");

            core.mux_borrow()
                .with_registry_mut(|registry| registry.detach_session_indices(explicit_session));
            assert!(
                !input
                    .target
                    .is_valid(core.command_borrow())
            );
            input.line = 1;
            let fallback = parse_config(core.command_borrow(), source, &mut input).unwrap();
            assert_eq!(fallback.print(CmdListPrint::empty()), b"send-keys client ;; send-keys after");
            assert_eq!(fallback.commands()[0].line(), 4);
            assert_eq!(fallback.commands()[1].line(), 8);
        }

        /// Given a verbose queue item, when groups end or building fails, then the sink receives exact lines and bytes.
        #[test]
        fn verbose_queue() {
            use std::{env, fs};

            use soma_platform::log::logger::{log_add_level, log_close, log_open};
            use soma_test_harness::child_run::{child_log, new_run_root, run_child};

            use crate::test_fixtures;

            const CHILD_ENV: &str = "SOMA_PARSE_VERBOSE_CHILD";
            if env::var_os(CHILD_ENV).is_some() {
                let core = test_fixtures::test_core();
                let definition = OptionDef::find(b"command-alias").unwrap();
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
                    .append(None, test_fixtures::empty_command(core.client_borrow()));
                log_add_level();
                log_open(b"parse-verbose");
                let cases: &[(&[u8], CmdParseFlags, bool)] = &[
                    (
                        b"bind-key x {\nsend-keys first ; send-keys second\nsend-keys third\n}\nsend-keys after",
                        CmdParseFlags::empty(),
                        true,
                    ),
                    (
                        b"send-keys before ; pin last ; send-keys tail\nsend-keys end",
                        CmdParseFlags::empty(),
                        true,
                    ),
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
                    assert_eq!(parse_config(core.command_borrow(), source, &mut input).is_ok(), success);
                }
                let mut input = CommandParseInput {
                    flags: CmdParseFlags::VERBOSE,
                    line: 7,
                    item: Some(item),
                    ..Default::default()
                };
                parse_config(core.command_borrow(), b"send-keys raw\\376", &mut input).unwrap();
                input.flags = CmdParseFlags::empty();
                parse_config(core.command_borrow(), b"send-keys quiet", &mut input).unwrap();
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
            fs::remove_dir_all(root).unwrap();
        }
    }

    mod debug_log {
        use std::time::Duration;

        use soma_kernel::error::Message;
        use soma_platform::log::logger::{log_add_level, log_close, log_open};
        use soma_test_harness::child_test::ChildTest;

        use super::super::*;

        /// Given nested blocks and an alias, when building, then debug records keep their exact DFS order.
        #[test]
        fn order() {
            use std::{env, fs, process};

            use soma_test_harness::child_test;

            use crate::test_fixtures;
            const CHILD_ENV: &str = "SOMA_CMD_PARSE_LOG_CHILD";
            if env::var_os(CHILD_ENV).is_some() {
                let core = test_fixtures::test_core();
                let definition = OptionDef::find(b"command-alias").unwrap();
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
                let list = parse_config(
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
            let run_root = child_test::repo_root()
                .join("_ref/tmp")
                .join(format!("cmd-parse-log-{}", process::id()));
            fs::create_dir_all(&run_root).expect("create parser log capture directory");
            let test = concat!(module_path!(), "::order");
            let (_, filter) = test
                .split_once("::")
                .expect("test path includes crate");
            // When
            let output = ChildTest::new(filter)
                .env(CHILD_ENV, "1")
                .env("LC_ALL", "C")
                .current_dir(&run_root)
                .timeout(Duration::from_secs(5))
                .output();
            assert!(
                output
                    .status
                    .success(),
                "capture failed: {}\nstdout:\n{}\nstderr:\n{}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            let files: Vec<_> = fs::read_dir(&run_root)
                .expect("inspect parser log capture directory")
                .collect();
            assert_eq!(files.len(), 1, "one child logfile");
            let path = files[0]
                .as_ref()
                .expect("child logfile")
                .path();
            let log = fs::read(path).expect("read parser log capture");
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
            fs::remove_dir_all(run_root).expect("clean parser log capture directory");
        }
    }
}
