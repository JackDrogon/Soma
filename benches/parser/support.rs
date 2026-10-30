use std::fmt::Write as _;
use std::hint::black_box;
use std::path::{Path, PathBuf};
use std::time::Duration;

use criterion::{BatchSize, BenchmarkId, Criterion, Throughput};

use crate::cmd_parse_table::benchmark as table;
use crate::command::parser::CommandParseInput;
use crate::command::test_support::{ParserAst, ParserInput, ParserNode as Node};
use crate::kernel::error::Message;
use crate::language::CmdParseFlags;

#[path = "lifecycle.rs"]
mod lifecycle;

fn default_bindings() -> Vec<Vec<u8>> {
    let source = include_str!("../../src/config/key_bindings/key_bindings.rs");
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

impl std::fmt::Write for VecWriter<'_> {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        self.0
            .extend_from_slice(text.as_bytes());
        Ok(())
    }
}

pub(crate) fn bench_all() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let out = match std::env::var_os("SOMA_CRITERION_OUT") {
        Some(path) => PathBuf::from(path),
        None => root.join("_ref/tmp/parser-criterion"),
    };
    assert!(out.is_absolute(), "output directory must be absolute");
    std::fs::create_dir_all(&out).expect("Criterion output directory");
    // Pure parsing creates no role tasks, event registrations or command lists requiring owner cleanup.
    let core = crate::command::test_support::CommandFixture::new();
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

    let affinity = std::fs::read_to_string("/proc/thread-self/status").expect("thread status");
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
            .filter(|node| matches!(node, Node::Command(..)))
            .count();
        let blocks = new_nodes
            .iter()
            .filter(|node| matches!(node, Node::Block(..)))
            .count();
        let max_depth = new_nodes
            .iter()
            .filter_map(|node| match node {
                Node::Block(depth, _) => Some(*depth),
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
    std::fs::write(out.join("preflight.txt"), report).expect("preflight evidence");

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
