use crate::command::target::FindState;
use crate::kernel::model_key::ClientKey;
use crate::kernel::queue_item::QueueItemId;
use crate::language::CmdParseFlags;
use bstr::BString;

/// What a parse reads its text in: the caller's flags, where the text came
/// from, and what `%if` formats expand against. The parse leaves its flags
/// and the line it ended on here.
#[derive(Clone, Default)]
pub struct CommandParseInput {
    pub flags: CmdParseFlags,
    /// The file named in diagnostics, up to its first NUL.
    pub file: Option<BString>,
    /// The line the text starts on.
    pub line: u32,
    /// The queue item the commands are parsed for: `%if` formats expand with
    /// it, and verbose parsing prints to it.
    pub item: Option<QueueItemId>,
    pub client: Option<ClientKey>,
    /// The target `%if` formats expand against, when it is valid; otherwise
    /// the client's current one.
    pub target: FindState,
}

/// Parser adapters for the parser bench and its untimed preflight; the private parser state they read stays in
/// this file, re-exported through `command::test_support`.
#[cfg(any(test, feature = "test-support"))]
pub mod test_hooks {
    use crate::command::parser::CommandParseInput;
    use crate::command::parser::entry::Context;
    use crate::command::test_support::CommandFixture;
    use crate::kernel::error::Result;
    use crate::language::ArgValue;
    use crate::language::CmdList;
    use crate::parser::lexer::Source;
    use crate::parser::parse_tree::{ParseArgument, ParseTree};

    /// Exact, non-rendered AST comparison, used only by untimed preflight.
    #[derive(Debug, PartialEq, Eq)]
    pub enum ParserNode {
        Command(usize, usize),
        Text(Vec<u8>),
        Block(usize, usize),
    }

    /// A prepared pure-parser input: lexer source plus parse context, consumed by one `parse`.
    pub struct ParserInput<'a> {
        context: Context<'a>,
        source: Option<Source<'a>>,
    }

    impl<'a> ParserInput<'a> {
        /// Prepares `bytes` for one parse under `input`.
        pub fn new(core: &'a CommandFixture, bytes: &'a [u8], input: &'a CommandParseInput) -> Self {
            Self {
                context: Context::new(core.command_borrow(), input),
                source: Some(Source::buffer(bytes)),
            }
        }

        /// Runs lexer and grammar once, returning the owned raw AST.
        pub fn parse(&mut self) -> Result<ParserAst> {
            let source = self
                .source
                .take()
                .expect("one parse per prepared input");
            self.context
                .parse(source)
                .map(ParserAst)
        }
    }

    /// The field stays private so the pure-parser routine cannot accidentally build a CmdList.
    pub struct ParserAst(ParseTree);

    /// A fresh raw AST and build context; prepare this before starting the build timer.
    pub struct ParserBuildInput<'a> {
        context: Context<'a>,
        commands: Option<ParseTree>,
    }

    impl<'a> ParserBuildInput<'a> {
        /// Parses `bytes` outside the build timer and keeps the AST for one `build`.
        pub fn new(core: &'a CommandFixture, bytes: &'a [u8], input: &'a CommandParseInput) -> Result<Self> {
            let ast = ParserInput::new(core, bytes, input).parse()?;
            Ok(Self {
                context: Context::new(core.command_borrow(), input),
                commands: Some(ast.0),
            })
        }

        /// Builds the command list from the prepared AST once.
        pub fn build(&mut self) -> Result<CmdList> {
            let commands = self
                .commands
                .take()
                .expect("one build per prepared AST");
            self.context
                .build(commands)
        }
    }

    impl ParserAst {
        /// The AST's command/word/block shape in depth-first order.
        pub fn topology(&self) -> Vec<ParserNode> {
            let mut nodes = Vec::new();
            let tree = &self.0;
            let mut pending = vec![(
                tree.root()
                    .clone(),
                0,
            )];
            while let Some((commands, depth)) = pending.pop() {
                for command in &tree.commands()[commands] {
                    let words = command
                        .words()
                        .clone();
                    nodes.push(ParserNode::Command(depth, words.len()));
                    for argument in &tree.arguments()[words] {
                        push_argument(argument, depth, &mut nodes, &mut pending);
                    }
                }
            }
            nodes
        }
    }

    /// Records one command word; a nested block is also queued for its own walk one level deeper.
    fn push_argument(
        argument: &ParseArgument,
        depth: usize,
        nodes: &mut Vec<ParserNode>,
        pending: &mut Vec<(std::ops::Range<usize>, usize)>,
    ) {
        match argument {
            ParseArgument::Value(ArgValue::String(text)) => nodes.push(ParserNode::Text(text.to_vec())),
            ParseArgument::Commands(block) => {
                nodes.push(ParserNode::Block(depth + 1, block.len()));
                pending.push((block.clone(), depth + 1));
            }
            ParseArgument::Value(ArgValue::Commands(_)) => unreachable!("buffer parsing does not hold CmdList"),
            ParseArgument::Empty | ParseArgument::Value(ArgValue::None) => {
                unreachable!("preflight precedes building")
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    mod admission {
        use crate::events::test_support as E;
        use crate::kernel::error::Message;
        use crate::language::CmdListPrint;

        /// The old hook port used default command parse input, including the alias/condition environment boundary.
        #[test]
        fn hook_driver_matches_default_command_input_for_conditions_aliases_and_errors() {
            for bytes in [
                b"".as_slice(),
                b"display-message before\0not-a-command",
                b"HOOK_SEEN=before\n%if #{==:$HOOK_SEEN,before}\nprobe\n%else\ndisplay-message wrong\n%endif",
                b"%if 0\ndisplay-message skipped\n%elif 1\nprobe\n%endif",
                b"HOOK_SEEN=failed\nif -x {",
                b"%if 1\nnot-a-command\n%endif",
            ] {
                let hook_core = crate::command::test_support::test_core();
                let command_core = crate::command::test_support::test_core();
                for core in [&hook_core, &command_core] {
                    let globals = core
                        .mux_borrow()
                        .globals();
                    let mut options = globals
                        .global_options()
                        .borrow_mut();
                    let definition = crate::config::options::OptionDef::find(b"command-alias").unwrap();
                    options
                        .set_default(definition, None)
                        .array_set(b"100", b"probe=display-message $HOOK_SEEN", false)
                        .unwrap();
                }
                let hook = E::hooks::compile(hook_core.events_borrow(), bytes);
                let old = crate::command::parser::parse(command_core.command_borrow(), bytes, None);
                let printed = |result: crate::kernel::error::Result<std::rc::Rc<crate::language::CmdList>>| {
                    result
                        .map(|list| list.print(CmdListPrint::empty()))
                        .map_err(|error| error.message())
                };
                assert_eq!(printed(hook), printed(old), "input {bytes:?}");
                let hook_globals = hook_core
                    .mux_borrow()
                    .globals();
                let hook_environment = hook_globals
                    .global_environment()
                    .borrow();
                let command_globals = command_core
                    .mux_borrow()
                    .globals();
                let old_environment = command_globals
                    .global_environment()
                    .borrow();
                let hook_seen = hook_environment
                    .find(b"HOOK_SEEN")
                    .map(|entry| entry.value());
                let old_seen = old_environment
                    .find(b"HOOK_SEEN")
                    .map(|entry| entry.value());
                assert_eq!(hook_seen, old_seen, "environment after {bytes:?}");
            }
        }
    }

    use super::*;
    use crate::command::test_support::CommandFixture;
    use crate::kernel::error::Message;
    use crate::kernel::error::Result;
    use crate::language::ArgValue;
    use crate::language::CmdList;
    use crate::language::CmdListPrint;
    use crate::queue::{QueueState, QueueStateFlags};
    use std::fs::File;
    use std::rc::Rc;

    /// Given prepared parser adapters, when parsing then building, the raw AST and command stages stay separate.
    #[test]
    fn owned_adapters_preserve_raw_topology_and_build_rules() {
        use crate::command::test_support::{ParserAst, ParserBuildInput, ParserInput, ParserNode};

        let core = crate::command::test_support::test_core();
        let input = CommandParseInput {
            flags: CmdParseFlags::PARSE_ONLY | CmdParseFlags::NO_ALIAS,
            ..Default::default()
        };
        let source = b"confirm-before { send-keys literal }";
        let ast: ParserAst = ParserInput::new(&core, source, &input)
            .parse()
            .unwrap();
        assert_eq!(
            ast.topology(),
            vec![
                ParserNode::Command(0, 2),
                ParserNode::Text(b"confirm-before".to_vec()),
                ParserNode::Block(1, 1),
                ParserNode::Command(1, 2),
                ParserNode::Text(b"send-keys".to_vec()),
                ParserNode::Text(b"literal".to_vec()),
            ]
        );
        let list = ParserBuildInput::new(&core, source, &input)
            .unwrap()
            .build()
            .unwrap();
        assert_eq!(list.print(CmdListPrint::empty()), source);

        let unknown = b"unknown-adapter-command";
        assert!(
            ParserInput::new(&core, unknown, &input)
                .parse()
                .is_ok()
        );
        let Err(error) = ParserBuildInput::new(&core, unknown, &input)
            .unwrap()
            .build()
        else {
            panic!("unknown command must fail only at the build stage");
        };
        assert_eq!(error.message(), b"unknown command: unknown-adapter-command");
    }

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
            let core = crate::command::test_support::test_core();
            let globals = core
                .mux_borrow()
                .globals();
            globals
                .global_environment()
                .borrow_mut()
                .set(b"HOME", b"/not-the-account-home", false);
            let source = [b"send-keys ~".as_slice(), fields[0], b"/suffix"].concat();
            // When
            let list = crate::command::parser::parse(core.command_borrow(), &source, None)
                .unwrap_or_else(|error| panic!("{:?}", error.message()));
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

        /// Given an environment assignment, when parsing only, then validation runs without changing its value.
        #[test]
        fn parse_only_checks_length() {
            // Given
            let core = crate::command::test_support::test_core();
            let globals = core
                .mux_borrow()
                .globals();
            globals
                .global_environment()
                .borrow_mut()
                .set(b"PIN", b"original", false);
            let mut input = CommandParseInput {
                flags: CmdParseFlags::PARSE_ONLY,
                ..Default::default()
            };
            // When
            let valid = [b"PIN=".as_slice(), &vec![b'x'; 16380]].concat();
            assert!(crate::command::parser::parse_config(core.command_borrow(), &valid, &mut input).is_ok());
            let invalid = [valid.as_slice(), b"x"].concat();
            let Err(error) = crate::command::parser::parse_config(core.command_borrow(), &invalid, &mut input)
            else {
                panic!("oversized assignment was accepted");
            };
            // Then
            assert_eq!(error.message(), b"environment variable is too long");
            let environment = globals
                .global_environment()
                .borrow();
            let entry = environment
                .find(b"PIN")
                .unwrap();
            assert_eq!(entry.value(), Some(BString::from("original")));
        }

        /// Given a named parse input, when parsing fails, then source bytes survive and one-group is written back.
        #[test]
        fn errors_preserve_source_and_flags() {
            // Given
            let core = crate::command::test_support::test_core();
            let mut input = CommandParseInput {
                flags: CmdParseFlags::NO_ALIAS,
                file: Some(BString::from(b"raw\xff\0hidden")),
                line: 17,
                ..Default::default()
            };

            // When
            let Err(error) = crate::command::parser::parse(core.command_borrow(), b"}", Some(&mut input)) else {
                panic!("invalid command parsed successfully");
            };

            // Then
            assert_eq!(error.message(), b"raw\xff:17: syntax error");
            assert_eq!(input.flags, CmdParseFlags::NO_ALIAS | CmdParseFlags::ONE_GROUP);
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

    mod byte_input {
        use super::*;

        /// Given signed-char buffer input, when 0xff is read, then it ends input but other high bytes survive.
        #[test]
        fn buffer_end_marker_and_high_bytes_keep_their_distinction() {
            // Given
            let core = crate::command::test_support::test_core();
            for (source, expected) in
                [(b"send-keys a\xffignored".as_slice(), b"a".as_slice()), (b"send-keys a\x80b", b"a\x80b")]
            {
                // When
                let list = crate::command::parser::parse(core.command_borrow(), source, None)
                    .unwrap_or_else(|error| panic!("{:?}", error.message()));
                // Then
                assert_eq!(
                    list.commands()[0]
                        .args()
                        .string(0),
                    Some(bstr::BStr::new(expected)),
                    "{source:?}"
                );
            }
        }

        /// Given escaped backslashes and continued lines, when lexed, then only unquoted continuations disappear.
        #[test]
        fn backslashes_keep_quote_and_continuation_rules() {
            // Given
            let core = crate::command::test_support::test_core();
            let source = b"send-keys a\\\nb \\\\ 'a\\b' \"a\\\\b\"";
            // When
            let list = crate::command::parser::parse(core.command_borrow(), source, None)
                .unwrap_or_else(|error| panic!("{:?}", error.message()));
            // Then
            let args = list.commands()[0].args();
            for (index, expected) in [b"ab".as_slice(), b"\\", b"a\\b", b"a\\b"]
                .into_iter()
                .enumerate()
            {
                assert_eq!(args.string(index), Some(bstr::BStr::new(expected)), "argument {index}");
            }
        }
    }

    fn parse_error(source: &[u8], file: Option<&[u8]>, line: u32) -> Vec<u8> {
        let core = crate::command::test_support::test_core();
        let mut pi = CommandParseInput {
            file: file.map(BString::from),
            line,
            ..CommandParseInput::default()
        };
        let Err(error) = crate::command::parser::parse(core.command_borrow(), source, Some(&mut pi)) else {
            panic!("parser did not fail");
        };
        error.message()
    }

    mod command_names {
        use super::*;

        /// Given an invalid flag, when parsed at the maximum line, then both diagnostic prefixes survive.
        #[test]
        fn argument_location_preserved() {
            assert_eq!(
                parse_error(b"list-keys -Z", Some(b"raw-\xff.conf"), u32::MAX),
                b"raw-\xff.conf:4294967295: command list-keys: unknown flag -Z"
            );
        }

        /// Given a lexer refusal, when a later syntax error follows, then the located first error wins.
        #[test]
        fn located_lexer_error_wins() {
            assert_eq!(
                parse_error(br"\400 }", Some(b"raw-\xfe.conf\0ignored"), 7),
                b"raw-\xfe.conf:7: invalid octal escape"
            );
        }

        /// Given invalid command names, when parsed, then diagnostics keep raw bytes and table order.
        #[test]
        fn diagnostics_keep_name_bytes() {
            // Given
            let cases: [(&[u8], &[u8]); 2] = [
                (b"missing-\xfe", b"unknown command: missing-\xfe"),
                (b"list-c", b"ambiguous command: list-c, could be: list-clients, list-commands"),
            ];
            for (source, expected) in cases {
                // When / Then
                assert_eq!(parse_error(source, None, 1), expected, "source {source:?}");
                let mut located = b"raw-\xff.conf:7: ".to_vec();
                located.extend_from_slice(expected);
                assert_eq!(parse_error(source, Some(b"raw-\xff.conf\0ignored"), 7), located);
            }
        }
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
    fn location_ends_at_nul() {
        assert_eq!(parse_error(b"}", Some(b"head\0tail.conf\0"), u32::MAX), b"head:4294967295: syntax error");
    }

    #[test]
    fn nul_input_cuts_diagnostic() {
        assert_eq!(parse_error(b"bad\0hidden", None, 0), b"unknown command: bad");
    }

    /// Parser behaviour pinned across the change of the parser's semantic
    /// values, syntax tree and state.
    ///
    /// Every source goes through the string, buffer and file entry points and
    /// through the buffer again with `CmdParseFlags::PARSE_ONLY | CmdParseFlags::NO_ALIAS`;
    /// argvs go through [`CmdList::from_arguments`]. Each result is written
    /// down (the error, or the list printed plainly and escaped with every
    /// command's source line), followed by the global environment the parse
    /// left. Each case starts from the same environment and alias set. The
    /// transcript is long, so only its hash is kept; a mismatch prints it.
    mod snapshot {
        use std::fmt::Write as _;
        use std::path::{Path, PathBuf};

        use super::*;
        use crate::command::queue::queues::CommandQueues;
        use crate::config::options::{OPTIONS_TABLE, OptionStore};
        use crate::kernel::environment::Environment;
        use crate::language::ArgString;

        /// Recorded from the union/TAILQ parser with its global state, under the UTF-8 `LC_CTYPE` tmux selects;
        /// the end lines and `GRAMMAR_SOURCES` were added from the table-driven parser that still matched it.
        /// Assignment chains retain earlier commands and only the first matching branch assigns variables.
        const SNAPSHOT_HASH: u64 = 7_431_618_879_193_535_806;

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

        /// The grammar's corners: when an assignment takes effect against the
        /// words after it, which commands a list keeps, every `%if` and `{ }`
        /// shape with its errors, and the line each command and diagnostic
        /// carries across continuations, quoted newlines and comments.
        const GRAMMAR_SOURCES: &[&[u8]] = &[
            // Assignments, as each word is read.
            b"A=1 B=2",
            b"X=A=1\n$X send-keys $A",
            b"X=A=1\n\"$X\" send-keys $A",
            b"FOO=x$FOO$FOO",
            b"A=1 send-keys $A ; send-keys $A",
            b"send-keys $FOO ; FOO=2 ; send-keys $FOO",
            b"FOO=2 ; send-keys $FOO",
            b"bind-key x { FOO=inner } ; send-keys $FOO",
            b"bind-key x { A=1 B=2 }",
            b"%hidden A=1 send-keys",
            b"%hidden A=1\nsend-keys $A",
            b"%if 0 A=1 %else B=1 %endif",
            b"%if 1 A=1 %elif 1 B=1 %endif",
            b"%if 0\nA=1\n%elif 1\nB=1\n%else\nC=1\n%endif",
            b"%if 1\n%if 0\nX=1\n%else\nY=1\n%endif\n%endif",
            b"send-keys \\400 ; A=1",
            b"A=1 send-keys \\400",
            // Commands a list keeps.
            b"send-keys a ; A=1 ; send-keys b",
            b"send-keys a ; A=1",
            b"%if 0 send-keys a ; send-keys b %endif ; send-keys c",
            b"send-keys a ; %if 0 send-keys b %else send-keys c %endif ; send-keys d",
            b"send-keys a ; %if 0 send-keys b %endif",
            b"%if 1 send-keys a %endif ; send-keys b",
            b"%if 0\nsend-keys a ; send-keys b\n%endif",
            // One-line `%if`.
            b"%if 1 ;",
            b"%if 1 %endif",
            b"%if 1 send-keys a %endif send-keys",
            b"%if 1 send-keys a ; %endif",
            b"%if 1 send-keys a ; ; send-keys b %endif",
            b"%if 0 send-keys a %elif 0 send-keys b %elif 1 send-keys c %else send-keys d %endif",
            b"%if 1 send-keys a %else %endif",
            b"%if 1 send-keys a %else send-keys b %elif 1 send-keys c %endif",
            b"%if 1 send-keys a %elif",
            b"%if 1 %if 0 send-keys a %else send-keys b %endif %endif",
            b"%if 1 send-keys a\n%endif",
            b"%if 1 send-keys a %endif\n%endif",
            b"%if 1 #{a}\nsend-keys a\n%endif",
            b"%if 1 send-keys #{a} %endif",
            b"%if 1\nsend-keys a\n%else #{x}\nsend-keys b\n%endif",
            b"send-keys %if",
            b"send-keys %bogus",
            b"send-keys %1 %%",
            // Multi-line `%if`.
            b"%if 1\n%endif",
            b"%if 1\n\n%endif",
            b"%if 0\n\n%else\n\n%endif",
            b"%if 1\nsend-keys a\n%else\n%else\n%endif",
            b"%if 1\nsend-keys a\n%else\nsend-keys b\n%elif 1\nsend-keys c\n%endif",
            b"%if 0\nsend-keys a\n%elif 0\n%endif",
            b"%if 0\nsend-keys a\n%elif 1\nsend-keys b\n%elif 1\n\n%else\nsend-keys d\n%endif",
            b"%if 0\nsend-keys a\n%elif 0\nsend-keys b\n%elif 0\nsend-keys c\n%else\nsend-keys d\n%endif",
            b"%if 1\nsend-keys a\n%endif extra",
            b"%if 1\nsend-keys a\n%endif ; send-keys b",
            b"%if 1 \n send-keys a \n %endif \n",
            b"%if 1\nsend-keys a ;\n%endif",
            b"%if 1\nsend-keys a\n%elif\n%endif",
            b"%if 1\n%elif 1\nsend-keys a\n%endif",
            b"%if 1\nsend-keys a\n%else send-keys b\n%endif",
            b"%if 1\nsend-keys a\n%endif\n%endif",
            b"%if 1\nsend-keys a\n%elif 1\nsend-keys b\n%else\nsend-keys c\n%elif 1\n%endif",
            b"%if 0\n%hidden H=1\n%endif",
            b"%if 1\r\nsend-keys a\r\n%endif\r\n",
            b"%if 1\nbind-key x {\nsend-keys a\n}\n%endif",
            b"bind-key x {\n%if 1\nsend-keys a\n%endif\n}",
            // `{ }` arguments.
            b"bind-key x { send-keys a } send-keys b",
            b"bind-key x { send-keys a } { send-keys b }",
            b"bind-key x { ; }",
            b"bind-key x { send-keys a ; }",
            b"bind-key x { send-keys a\n\n}",
            b"bind-key x {\n# comment\nsend-keys a\n}",
            b"bind-key x { %if 1 send-keys a %endif }",
            b"bind-key x { send-keys a }}",
            b"bind-key x { send-keys a } ; send-keys b",
            b"bind-key x {\nsend-keys a\n",
            b"bind-key x { %else }",
            b"bind-key x {}{}",
            b"bind-key x { {",
            b"send-keys {} a",
            b"bind-key x { send-keys a \\; send-keys b }",
            // Lines of commands and diagnostics.
            b"send-keys a \\\n  b }",
            b"send-keys \"a\nb\" }",
            b"send-keys a # c\nsend-keys b # d\n",
            b"\n\n\nsend-keys a\n\n",
            b"send-keys a\n\n# c\n\nsend-keys b }",
            b"send-keys a ;\\\n send-keys b",
            b"bind-key x {\nsend-keys a\n} ; send-keys b\nsend-keys c",
            b"%if 1\nsend-keys a\n%endif\nsend-keys b }",
            b"send-keys a\r\n\r\nsend-keys b }",
            b"send-keys \\\n",
            b"send-keys a # c \\\n still comment\nsend-keys b",
            b"send-keys 'a\n# comment line\nb' }",
            b"send-keys a\nsend-keys \\400\nsend-keys b",
            b"%if 1\nsend-keys ${A\n%endif",
            b"bind-key x {\nsend-keys \\uZZZZ\n}",
            // Ends of input.
            b"send-keys a\\",
            b"%if 1 send-keys a",
            b"%if 1\n",
            b"bind-key x {",
            b"A=1",
            b"%hidden",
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
            Commands(&'static str),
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
            &[Commands("send-keys in-block"), Text(b"x")],
            &[
                Text(b"bind-key"),
                Text(b"x"),
                Commands("send-keys '%1' ; list-keys"),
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
        fn alias_options(options: &mut OptionStore) {
            let table = OPTIONS_TABLE
                .iter()
                .find(|entry| entry.name == "command-alias")
                .expect("command-alias is in the options table");
            let aliases = options.set_default(table, None);
            let added = [
                ("100", "multi=send-keys m1 ; send-keys m2"),
                ("101", "dm=send-keys -X"),
                ("102", "bad=send-keys {"),
                ("103", "none="),
                ("104", "nest=bind-key x { multi }"),
            ];
            for (index, alias) in added {
                aliases
                    .array_set(index.as_bytes(), alias.as_bytes(), false)
                    .expect("the test alias is accepted");
            }
        }

        /// The environment every case starts from. The borrow ends before parsing.
        fn prepare_environment(core: &CommandFixture) {
            let globals = core
                .mux_borrow()
                .globals();
            let mut environment = globals
                .global_environment()
                .borrow_mut();
            *environment = Environment::default();
            environment.set(b"HOME", b"/home/tester", false);
            environment.set(b"FOO", b"bar", false);
            environment.set(b"EMPTY", b"", false);
        }

        fn record_environment(core: &CommandFixture, out: &mut String) {
            let globals = core
                .mux_borrow()
                .globals();
            let environment = globals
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

        fn record_result(out: &mut String, result: Result<Rc<CmdList>>) {
            let list = match result {
                Ok(list) => list,
                Err(error) => {
                    writeln!(out, " error: {}", shown(&error.message())).unwrap();
                    return;
                }
            };
            writeln!(out, " list: {}", shown(&list.print(CmdListPrint::empty()))).unwrap();
            writeln!(out, " escaped: {}", shown(&list.print(CmdListPrint::ESCAPED))).unwrap();
            for command in list.commands() {
                let file = command
                    .file()
                    .map_or_else(|| "(null)".to_owned(), |file| shown(file));
                writeln!(out, "  command at {file}:{}", command.line()).unwrap();
            }
        }

        fn scratch_file() -> PathBuf {
            let directory = soma_test_harness::repo_root()
                .join("_ref/tmp")
                .join(format!("cmd-parse-snapshot-{}", std::process::id()));
            std::fs::create_dir_all(&directory).expect("failed to create scratch directory");
            directory.join("input.conf")
        }

        /// Runs one parse against a fresh environment and records it.
        fn record_case(
            core: &CommandFixture,
            out: &mut String,
            label: &str,
            parse: impl FnOnce() -> Result<Rc<CmdList>>,
        ) {
            prepare_environment(core);
            writeln!(out, "{label}").unwrap();
            record_result(out, parse());
            record_environment(core, out);
            let globals = core
                .mux_borrow()
                .globals();
            *globals
                .global_environment()
                .borrow_mut() = Environment::default();
        }

        fn input(flags: CmdParseFlags, file: Option<&str>, line: u32) -> CommandParseInput {
            CommandParseInput {
                flags,
                file: file.map(BString::from),
                line,
                ..CommandParseInput::default()
            }
        }

        /// The located entry points also record the line they leave in their input.
        fn record_source(core: &CommandFixture, out: &mut String, source: &[u8], scratch: &Path) {
            let text = shown(source);
            let end_line = std::cell::Cell::new(0);
            record_case(core, out, &format!("string {text}"), || {
                let mut pi = input(CmdParseFlags::empty(), None, 0);
                crate::command::parser::parse(core.command_borrow(), source, Some(&mut pi))
            });
            record_case(core, out, &format!("buffer {text}"), || {
                let mut pi = input(CmdParseFlags::empty(), Some("b.conf"), 10);
                let result = crate::command::parser::parse_config(core.command_borrow(), source, &mut pi);
                end_line.set(pi.line);
                result
            });
            writeln!(out, " end line: {}", end_line.get()).unwrap();
            record_case(core, out, &format!("parse-only buffer {text}"), || {
                let mut pi = input(CmdParseFlags::PARSE_ONLY | CmdParseFlags::NO_ALIAS, None, 5);
                crate::command::parser::parse_config(core.command_borrow(), source, &mut pi)
            });
            std::fs::write(scratch, source).expect("failed to write scratch file");
            record_case(core, out, &format!("file {text}"), || {
                let mut pi = input(CmdParseFlags::empty(), Some("f.conf"), 0);
                let file = File::open(scratch).expect("failed to open scratch file");
                let result = crate::command::parser::parse_config_file(core.command_borrow(), file, &mut pi);
                end_line.set(pi.line);
                result
            });
            writeln!(out, " end line: {}", end_line.get()).unwrap();
        }

        fn record_argv(core: &CommandFixture, out: &mut String, argv: &[Word]) {
            let mut words = Vec::new();
            let mut values = Vec::new();
            for word in argv {
                match word {
                    Text(bytes) => {
                        words.push(shown(bytes));
                        values.push(ArgValue::String(ArgString::from(*bytes)));
                    }
                    Commands(source) => {
                        words.push(format!("{{ {source} }}"));
                        let Ok(list) =
                            crate::command::parser::parse(core.command_borrow(), source.as_bytes(), None)
                        else {
                            panic!("the block parses");
                        };
                        values.push(ArgValue::from(list));
                    }
                }
            }
            record_case(core, out, &format!("argv {words:?}"), || {
                let mut pi = input(CmdParseFlags::empty(), Some("a.conf"), 3);
                crate::command::parser::parse_arguments(core.command_borrow(), &values, Some(&mut pi))
            });
        }

        /// A queueing result as the transcript first recorded it: the C
        /// status number (0 error, 1 success) and the error text.
        fn queueing_outcome(result: Result<()>) -> String {
            match result {
                Ok(()) => "1 (null)".to_owned(),
                Err(error) => format!("0 {}", shown(&error.message())),
            }
        }

        /// Parsing and the production queueing entry point report the same diagnostics.
        fn record_queueing_errors(core: &CommandFixture, out: &mut String) {
            let state = Rc::new(
                core.mux_borrow()
                    .with_registry(|_registry| QueueState::new(None, None, QueueStateFlags::empty())),
            );
            let result = CommandQueues::new(core.command_borrow()).parse_and_append(b"send-keys {", None, state);
            writeln!(out, "append: {}", queueing_outcome(result)).unwrap();
            // Keep the original transcript labels for byte-for-byte diagnostic comparison.
            let result = crate::command::parser::parse(core.command_borrow(), b"}", None).map(|_| ());
            writeln!(out, "insert: {}", queueing_outcome(result)).unwrap();
            // Recorded when the error could be dropped with a null out-parameter.
            let result = crate::command::parser::parse(core.command_borrow(), b"'", None);
            writeln!(out, "insert without error: {}", u8::from(result.is_ok())).unwrap();
        }

        fn transcript() -> String {
            let core = crate::command::test_support::test_core();
            let mut out = String::new();
            let scratch = scratch_file();
            {
                let globals = core
                    .mux_borrow()
                    .globals();
                let mut options = globals
                    .global_options()
                    .borrow_mut();
                alias_options(&mut options);
            }
            for source in SOURCES {
                record_source(&core, &mut out, source, &scratch);
            }
            for source in generated_sources() {
                record_source(&core, &mut out, &source, &scratch);
            }
            for source in GRAMMAR_SOURCES {
                record_source(&core, &mut out, source, &scratch);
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
