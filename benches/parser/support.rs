use std::fmt::Write as _;
use std::hint::black_box;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;
use std::{env, fmt, fs, ops};

use bstr::BString;
use criterion::{BatchSize, BenchmarkId, Criterion, Throughput};
use soma_client::client_targets::ClientTargets;
use soma_command::parser::command_parse_input::CommandParseInput;
use soma_format::format_tree::{FormatFlags, FormatTree};
use soma_format::jobs::cache_identity::FormatTag;
use soma_format::syntax;
use soma_kernel::error::{Message, Result};
use soma_kernel::model_key::ClientKey;
use soma_kernel::queue_item::QueueItemId;
use soma_kernel::target::ResolvedTarget;
use soma_language::arg_value::ArgValue;
use soma_language::cmd_list::CmdList;
use soma_language::cmd_parse_flags::CmdParseFlags;
use soma_mux::target_navigator::SessionChoice;
use soma_parser::context::{BuildReply, BuildStep, Builder, Context};
use soma_parser::grammar::{GrammarState, GrammarStep, Parser};
use soma_parser::lexer::Source;
use soma_parser::parse_tree::{ParseArgument, ParseTree};
use soma_text::c_string;

use crate::bench_core::BenchCore;
use crate::cmd_parse_table::benchmark as table;

#[path = "lifecycle.rs"]
mod lifecycle;

/// Exact, non-rendered AST comparison, used only by untimed preflight.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ParserNode {
    /// A command's nesting depth and number of argument words.
    Command(usize, usize),
    /// The raw bytes of a text argument, without rendering or UTF-8 conversion.
    Text(Vec<u8>),
    /// A nested block's depth and number of commands.
    Block(usize, usize),
}

/// Prepares the pure parser state outside either stage's timer.
fn parser_context<'a>(core: &'a BenchCore, input: &CommandParseInput) -> Context<'a> {
    let mux = core.mux_borrow();
    let clients = core.client_borrow();
    let file = input
        .file
        .as_ref()
        .map(|file| Rc::from(c_string::c_string_bytes(file)));
    Context::new(
        mux.globals()
            .global_environment(),
        mux.widths(),
        clients
            .queue()
            .list_groups(),
        input.flags,
        file,
        input.line,
        false,
    )
}

/// Resolves conditional formats through public model/client queries, shared by both parser drivers.
pub(crate) fn expand_format(
    core: &BenchCore,
    target: ResolvedTarget,
    client: Option<ClientKey>,
    item: Option<QueueItemId>,
    format: &[u8],
) -> BString {
    let mux = core.mux_borrow();
    let target = if mux.with_registry(|models| models.target_is_live(&target)) {
        target
    } else {
        mux.with_registry_and_pane_process(|models, processes| {
            core.client_borrow()
                .with_clients(|clients| {
                    ClientTargets::new(models, processes, clients)
                        .client_target(client, SessionChoice::MostRecent)
                })
        })
        .unwrap_or(ResolvedTarget::EMPTY)
    };
    let mut tree = match item {
        Some(item) => FormatTree::new(core.format_borrow(), client, item, FormatTag::None, FormatFlags::NO_JOBS),
        None => {
            FormatTree::new_no_jobs(core.format_borrow(), client, None, FormatTag::None, FormatFlags::NO_JOBS)
        }
    };
    tree.defaults(client, target.session, target.winlink, target.pane);
    tree.expand(format)
}

/// A prepared pure-parser input consumed by one timed parse.
pub(crate) struct ParserInput<'a> {
    context: Context<'a>,
    source: Option<Source<'a>>,
    core: &'a BenchCore,
    input: &'a CommandParseInput,
}

impl<'a> ParserInput<'a> {
    /// Prepares source and context without running lexer, grammar or build.
    pub(crate) fn new(core: &'a BenchCore, bytes: &'a [u8], input: &'a CommandParseInput) -> Self {
        Self {
            context: parser_context(core, input),
            source: Some(Source::buffer(bytes)),
            core,
            input,
        }
    }

    /// Runs the production grammar, answering conditions at their original token boundaries.
    pub(crate) fn parse(&mut self) -> Result<ParserAst> {
        let source = self
            .source
            .take()
            .expect("one parse per prepared input");
        let Source::Buffer(buffer) = source else {
            unreachable!("benchmark inputs are prepared from buffers only");
        };
        let mut parser = Parser::new(buffer, &self.context);
        let mut state = GrammarState::new(&parser);
        let mut reply = None;
        let result = loop {
            match parser.step(&mut state, reply.take()) {
                GrammarStep::NeedFormat(bytes) => {
                    // Benchmarks never supply an explicit command target.
                    let expanded = expand_format(
                        self.core,
                        ResolvedTarget::EMPTY,
                        self.input
                            .client,
                        self.input
                            .item,
                        &bytes,
                    );
                    reply = Some(syntax::format_true(&expanded));
                }
                GrammarStep::Done(result) => break result,
            }
        };
        let line = parser.line();
        self.context
            .set_line(line);
        result.map(ParserAst)
    }
}

/// An owned raw AST kept separate from command-list building.
pub(crate) struct ParserAst(ParseTree);

/// A fresh raw AST and build context prepared before the build timer starts.
pub(crate) struct ParserBuildInput<'a> {
    context: Context<'a>,
    commands: Option<ParseTree>,
}

impl<'a> ParserBuildInput<'a> {
    /// Parses outside the build timer, retaining the resulting AST for one build.
    pub(crate) fn new(core: &'a BenchCore, bytes: &'a [u8], input: &'a CommandParseInput) -> Result<Self> {
        let ast = ParserInput::new(core, bytes, input).parse()?;
        Ok(Self {
            context: parser_context(core, input),
            commands: Some(ast.0),
        })
    }

    /// Builds one owned command list without alias lookup or verbose diagnostics.
    pub(crate) fn build(&mut self) -> Result<CmdList> {
        let commands = self
            .commands
            .take()
            .expect("one build per prepared AST");
        let mut builder = Builder::new(&self.context, commands);
        match builder.step(&mut self.context, BuildReply::Start) {
            BuildStep::NeedAlias(_) => unreachable!("benchmark inputs use NO_ALIAS"),
            BuildStep::EmitDiagnostic(_) => unreachable!("benchmark contexts disable diagnostics"),
            BuildStep::Done(result) => {
                result.map(|list| Rc::into_inner(list).expect("the root list was never shared"))
            }
        }
    }
}

impl ParserAst {
    /// The AST's command/word/block shape in the frozen adapter's traversal order.
    pub(crate) fn topology(&self) -> Vec<ParserNode> {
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

/// Records one word and queues a nested block for traversal one level deeper.
fn push_argument(
    argument: &ParseArgument,
    depth: usize,
    nodes: &mut Vec<ParserNode>,
    pending: &mut Vec<(ops::Range<usize>, usize)>,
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

fn default_bindings() -> Vec<Vec<u8>> {
    let source = include_str!("../../crates/soma-config/src/key_bindings/key_bindings.rs");
    let start = source
        .find("const DEFAULT_BINDINGS")
        .expect("default bindings");
    let mut bindings = Vec::new();
    for line in source[start..]
        .lines()
        .skip(1)
    {
        let line = line.trim();
        if line == "];" {
            break;
        }
        let literal = line
            .strip_prefix('"')
            .and_then(|rest| rest.strip_suffix("\","))
            .expect("one string literal per line");
        let mut binding = Vec::new();
        let mut bytes = literal.bytes();
        while let Some(byte) = bytes.next() {
            if byte == b'\\' {
                binding.push(
                    bytes
                        .next()
                        .expect("escaped byte"),
                );
            } else {
                binding.push(byte);
            }
        }
        bindings.push(binding);
    }
    assert_eq!(bindings.len(), 312, "actual default binding count");
    bindings
}

// Preserve the historical workload's assignments, comments, continuations and condition distribution.
fn synthetic_config(bindings: &[Vec<u8>], lines: usize) -> Vec<u8> {
    let mut config = Vec::new();
    let mut count = 0;
    let mut index = 0;
    while count < lines {
        let binding = &bindings[index % bindings.len()];
        match index % 40 {
            0 => {
                config.extend_from_slice(b"%if #{==:a,a}\n");
                config.extend_from_slice(binding);
                config.extend_from_slice(b"\n%else\nset -g status off\n%endif\n");
                count += 5;
            }
            10 => {
                writeln!(VecWriter(&mut config), "VAR{index}=value-$HOME-{index}").unwrap();
                count += 1;
            }
            20 => {
                config.extend_from_slice(b"# a comment line\n");
                config.extend_from_slice(binding);
                config.extend_from_slice(b" \\\n  ; set -g @x 1\n");
                count += 3;
            }
            _ => {
                config.extend_from_slice(binding);
                config.push(b'\n');
                count += 1;
            }
        }
        index += 1;
    }
    config
}

struct VecWriter<'a>(&'a mut Vec<u8>);

impl fmt::Write for VecWriter<'_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.0
            .extend_from_slice(text.as_bytes());
        Ok(())
    }
}

/// Validates the input corpus before running the independently timed parser and lifecycle stages.
pub(crate) fn bench_all() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let out = match env::var_os("SOMA_CRITERION_OUT") {
        Some(path) => PathBuf::from(path),
        None => root.join("_ref/tmp/parser-criterion"),
    };
    assert!(out.is_absolute(), "output directory must be absolute");
    fs::create_dir_all(&out).expect("Criterion output directory");
    // Pure parsing creates no role tasks, event registrations or command lists requiring owner cleanup.
    let core = BenchCore::new();
    core.mux_borrow()
        .globals()
        .global_environment()
        .borrow_mut()
        .set(b"HOME", b"/home/bench", false);
    let input = CommandParseInput {
        flags: CmdParseFlags::PARSE_ONLY | CmdParseFlags::NO_ALIAS,
        file: Some("bench.conf".into()),
        line: 1,
        ..Default::default()
    };
    let bindings = default_bindings();
    let workloads = [
        ("default-bindings308", bindings.join(&b'\n')),
        ("example_tmux.conf", include_bytes!("fixtures/example_tmux.conf").to_vec()),
        ("synthetic10k", synthetic_config(&bindings, 10_000)),
        ("blocks2499", [b"bind-key x { ".repeat(2499), b"send-keys".to_vec(), b" }".repeat(2499)].concat()),
        ("inline-if9996", [b"%if 1 ".repeat(9996), b"send-keys".to_vec(), b" %endif".repeat(9996)].concat()),
        (
            "multiline-if4998",
            [b"%if 1\n".repeat(4998), b"send-keys\n".to_vec(), b"%endif\n".repeat(4998)].concat(),
        ),
        ("long-args9996", [b"send-keys".to_vec(), b" x".repeat(9996)].concat()),
    ];

    let affinity = fs::read_to_string("/proc/thread-self/status").expect("thread status");
    let affinity = affinity
        .lines()
        .find(|line| line.starts_with("Cpus_allowed_list:"))
        .expect("CPU affinity");
    let mut report = format!(
        "criterion=0.8.2\nprofile=bench opt-level=3 lto=thin codegen-units=1\nstack_bytes={}\n{affinity}\nflags=PARSE_ONLY|NO_ALIAS\nsetup=core,input,source,environment outside timer\nmeasured=lexer+grammar+owned AST allocation/formation+ordinary disabled-log checks\nexcluded=CmdList build,alias expansion,AST destruction\nlogging=production implementation, no logfile opened\n",
        32 << 20
    );
    for (name, bytes) in &workloads {
        let old = table::Input::new(&core, bytes, &input)
            .parse()
            .unwrap_or_else(|error| panic!("{name}/table: {:?}", error.message()));
        let new: ParserAst = ParserInput::new(&core, bytes, &input)
            .parse()
            .unwrap_or_else(|error| panic!("{name}/descent: {:?}", error.message()));
        let old_nodes = old.topology();
        let new_nodes = new.topology();
        // Never print a deep tree, including on a mismatch.
        assert!(old_nodes == new_nodes, "{name}: AST topology/text mismatch");
        let commands = new_nodes
            .iter()
            .filter(|node| matches!(node, ParserNode::Command(..)))
            .count();
        let blocks = new_nodes
            .iter()
            .filter(|node| matches!(node, ParserNode::Block(..)))
            .count();
        let max_depth = new_nodes
            .iter()
            .filter_map(|node| match node {
                ParserNode::Block(depth, _) => Some(*depth),
                _ => None,
            })
            .max()
            .unwrap_or(0);
        assert!(commands > 0, "{name}: no commands produced");
        if *name == "blocks2499" {
            assert_eq!((commands, blocks, max_depth), (2500, 2499, 2499));
        }
        let line = format!(
            "TRACE preflight {name} bytes={} commands={commands} blocks={blocks} max_depth={max_depth} topology_and_text_equal=true",
            bytes.len()
        );
        eprintln!("{line}");
        writeln!(report, "{line}").unwrap();
    }
    fs::write(out.join("preflight.txt"), report).expect("preflight evidence");

    let mut criterion = Criterion::default()
        .sample_size(30)
        .warm_up_time(Duration::from_secs(1))
        .measurement_time(Duration::from_secs(2))
        .confidence_level(0.95)
        .output_directory(&out)
        .configure_from_args();
    let mut group = criterion.benchmark_group("lex-grammar-ast");
    for (name, bytes) in &workloads {
        group.throughput(Throughput::Bytes(bytes.len() as u64));
        group.bench_function(BenchmarkId::new(*name, "table"), |b| {
            b.iter_batched_ref(
                || table::Input::new(&core, bytes, &input),
                |prepared| {
                    prepared
                        .parse()
                        .unwrap_or_else(|error| panic!("parse failed: {:?}", error.message()))
                },
                BatchSize::PerIteration,
            );
        });
        group.bench_function(BenchmarkId::new(*name, "descent"), |b| {
            b.iter_batched_ref(
                || ParserInput::new(&core, bytes, &input),
                |prepared| {
                    prepared
                        .parse()
                        .unwrap_or_else(|error| panic!("parse failed: {:?}", error.message()))
                },
                BatchSize::PerIteration,
            );
        });
        black_box(bytes);
    }
    group.finish();
    lifecycle::bench_all(&mut criterion, &core, &input, &out);
    let real: Vec<(&str, &[u8])> = workloads
        .iter()
        .filter(|(name, _)| matches!(*name, "default-bindings308" | "synthetic10k"))
        .map(|(name, bytes)| (*name, bytes.as_slice()))
        .collect();
    lifecycle::bench_real(&mut criterion, &core, &input, &out, &real);
    criterion.final_summary();
}
