//! Separate command-tree stages; setup and validation never execute commands.

use std::fmt::Write as _;
use std::fs;
use std::hint::black_box;
use std::path::Path;
use std::rc::Rc;

use bstr::BString;
use criterion::{BatchSize, BenchmarkId, Criterion, Throughput};
use soma_command::parser;
use soma_command::parser::command_parse_input::CommandParseInput;
use soma_kernel::error::Message;
use soma_language::arg_value::ArgValue;
use soma_language::catalogue::registration;
use soma_language::cmd_list::{CmdList, CmdListPrint};
use soma_language::cmd_parse_flags::CmdParseFlags;

use crate::bench_core::BenchCore as CoreState;
use crate::support::ParserBuildInput as BuildInput;

const DEPTHS: [(&str, usize); 3] = [("shallow64", 64), ("medium512", 512), ("deep2499", 2499)];
const PRINT_MODES: [(&str, CmdListPrint); 4] = [
    ("plain", CmdListPrint::empty()),
    ("escaped", CmdListPrint::ESCAPED),
    ("no-groups", CmdListPrint::NO_GROUPS),
    ("escaped-no-groups", CmdListPrint::ESCAPED.union(CmdListPrint::NO_GROUPS)),
];

fn command(list: &mut CmdList, values: &mut [ArgValue]) {
    // One name per command, as every command's own allocation was in the BEFORE workload.
    let file = Some(Rc::from(b"bench.conf".as_slice()));
    registration::append_parsed(list, values, file, 1, CmdParseFlags::PARSE_ONLY | CmdParseFlags::NO_ALIAS)
        .unwrap_or_else(|error| panic!("bottom-up command: {:?}", error.message()))
}

// Each level only parses an argv holding the already-built child, not recursive source text.
fn tree(core: &CoreState, depth: usize, leaf: &[u8]) -> Rc<CmdList> {
    let clients = core.client_borrow();
    let mut list = CmdList::new(
        clients
            .queue()
            .list_groups(),
        core.mux_borrow()
            .widths(),
    );
    command(&mut list, &mut [ArgValue::from("send-keys"), ArgValue::String(leaf.into())]);
    for _ in 0..depth {
        let mut parent = CmdList::new(
            clients
                .queue()
                .list_groups(),
            core.mux_borrow()
                .widths(),
        );
        command(&mut parent, &mut [ArgValue::from("confirm-before"), ArgValue::from(Rc::new(list))]);
        list = parent;
    }
    command(&mut list, &mut [ArgValue::from("send-keys"), ArgValue::from("tail")]);
    list.start_group(
        clients
            .queue()
            .list_groups(),
    );
    command(&mut list, &mut [ArgValue::from("send-keys"), ArgValue::from("end")]);
    Rc::new(list)
}

fn source(depth: usize) -> Vec<u8> {
    [
        b"confirm-before { ".repeat(depth),
        b"send-keys literal".to_vec(),
        b" }".repeat(depth),
        b" ; send-keys tail\nsend-keys end".to_vec(),
    ]
    .concat()
}

fn expected_print(depth: usize, printed_leaf: &[u8], flags: CmdListPrint) -> Vec<u8> {
    let (same_group, next_group): (&[u8], &[u8]) =
        match (flags.contains(CmdListPrint::ESCAPED), flags.contains(CmdListPrint::NO_GROUPS)) {
            (false, false) => (b" ; ", b" ;; "),
            (false, true) => (b" ; ", b" ; "),
            (true, false) => (b" \\; ", b" \\;\\; "),
            (true, true) => (b" \\; ", b" \\; "),
        };
    [
        b"confirm-before { ".repeat(depth),
        b"send-keys ".to_vec(),
        printed_leaf.to_vec(),
        b" }".repeat(depth),
        same_group.to_vec(),
        b"send-keys tail".to_vec(),
        next_group.to_vec(),
        b"send-keys end".to_vec(),
    ]
    .concat()
}

fn assert_shape(root: &Rc<CmdList>, depth: usize, leaf: &[u8]) {
    let commands = root.commands();
    assert_eq!(commands.len(), 3);
    assert_eq!(commands[0].group(), commands[1].group());
    assert_ne!(commands[1].group(), commands[2].group());
    let mut current = root;
    for level in 0..=depth {
        assert_eq!(Rc::strong_count(current), 1, "unique ownership at level {level}");
        let command = &current.commands()[0];
        assert_eq!(
            current
                .commands()
                .len(),
            if level == 0 { 3 } else { 1 }
        );
        assert_eq!(
            command
                .args()
                .flags()
                .count(),
            0
        );
        if level == depth {
            assert_eq!(
                command
                    .entry()
                    .name
                    .as_bytes(),
                b"send-keys"
            );
            let value = command
                .args()
                .value(0)
                .unwrap();
            assert!(
                value
                    .string()
                    .unwrap()
                    == leaf
            );
            break;
        }
        assert_eq!(
            command
                .entry()
                .name
                .as_bytes(),
            b"confirm-before"
        );
        let Some(ArgValue::Commands(list)) = command
            .args()
            .value(0)
        else {
            panic!("missing block at level {level}");
        };
        current = list;
    }
}

pub(super) fn bench_all(criterion: &mut Criterion, core: &CoreState, input: &CommandParseInput, out: &Path) {
    let clients = core.client_borrow();
    let words = [BString::from(b"replacement")];
    let mut report = String::from(
        "stack_bytes=33554432\nsamples_default=30\nwarmup_seconds_default=1\nmeasurement_seconds_default=2\nlogging=production disabled-log checks, no logfile\nroot=two commands in first group, one in second; nested print flags=empty\n",
    );
    for (name, depth) in DEPTHS {
        eprintln!("TRACE lifecycle preflight start {name}");
        let bytes = source(depth);
        let built = Rc::new(
            BuildInput::new(core, &bytes, input)
                .and_then(|mut prepared| prepared.build())
                .unwrap_or_else(|error| panic!("{name}/build: {:?}", error.message())),
        );
        let plain = tree(core, depth, b"literal");
        let template = tree(core, depth, b"template%1");
        assert_shape(&built, depth, b"literal");
        assert_shape(&plain, depth, b"literal");
        assert_shape(&template, depth, b"template%1");
        for (mode, flags) in PRINT_MODES {
            let expected = expected_print(depth, b"literal", flags);
            assert!(built.print(flags) == expected, "{name}/{mode}: built print mismatch");
            assert!(plain.print(flags) == expected, "{name}/{mode}: bottom-up print mismatch");
        }
        let copied = Rc::new(
            template.copy_with_template(
                clients
                    .queue()
                    .list_groups(),
                core.mux_borrow()
                    .widths(),
                &words,
            ),
        );
        assert_shape(&copied, depth, b"templatereplacement");
        assert!(
            copied.print(CmdListPrint::empty())
                == expected_print(depth, b"templatereplacement", CmdListPrint::empty())
        );
        assert!(
            template.print(CmdListPrint::empty())
                == expected_print(depth, b"\"template%1\"", CmdListPrint::empty())
        );
        // Check that the final-release workload really destroys the entire uniquely owned tree.
        let fresh = tree(core, depth, b"literal");
        assert_shape(&fresh, depth, b"literal");
        let weak = Rc::downgrade(&fresh);
        drop(fresh);
        assert!(
            weak.upgrade()
                .is_none()
        );
        let line = format!(
            "TRACE lifecycle preflight {name} source_bytes={} commands={} blocks={depth} max_depth={depth} print_modes=4 template_replaced=true source_unchanged=true unique_final_release=true",
            bytes.len(),
            depth + 3,
        );
        eprintln!("{line}");
        writeln!(report, "{line}").unwrap();
    }
    fs::write(out.join("lifecycle-preflight.txt"), report).expect("lifecycle preflight evidence");

    let mut group = criterion.benchmark_group("build-current");
    for (name, depth) in DEPTHS {
        let bytes = source(depth);
        group.throughput(Throughput::Elements((depth + 3) as u64));
        group.bench_function(name, |b| {
            b.iter_batched_ref(
                || {
                    BuildInput::new(core, &bytes, input)
                        .unwrap_or_else(|error| panic!("AST setup: {:?}", error.message()))
                },
                |prepared| {
                    prepared
                        .build()
                        .unwrap_or_else(|error| panic!("build failed: {:?}", error.message()))
                },
                BatchSize::PerIteration,
            );
        });
    }
    group.finish();

    let mut group = criterion.benchmark_group("print-current");
    for (name, depth) in DEPTHS {
        let list = tree(core, depth, b"literal");
        for (mode, flags) in PRINT_MODES {
            group.bench_function(BenchmarkId::new(name, mode), |b| {
                b.iter_batched(|| (), |()| black_box(&list).print(flags), BatchSize::PerIteration);
            });
        }
    }
    group.finish();

    let mut group = criterion.benchmark_group("copy-current");
    for (name, depth) in DEPTHS {
        let list = tree(core, depth, b"template%1");
        group.throughput(Throughput::Elements((depth + 3) as u64));
        group.bench_function(name, |b| {
            b.iter_batched(
                || (),
                |()| {
                    black_box(&list).copy_with_template(
                        clients
                            .queue()
                            .list_groups(),
                        core.mux_borrow()
                            .widths(),
                        &words,
                    )
                },
                BatchSize::PerIteration,
            );
        });
    }
    group.finish();

    let mut group = criterion.benchmark_group("drop-current");
    for (name, depth) in DEPTHS {
        group.throughput(Throughput::Elements((depth + 3) as u64));
        group.bench_function(name, |b| {
            b.iter_batched(
                || tree(core, depth, b"literal"),
                |root| drop(black_box(root)),
                BatchSize::PerIteration,
            );
        });
    }
    group.finish();
}

/// The real parser's tree for a whole configuration, as `source-file` builds it.
fn load(core: &CoreState, bytes: &[u8], input: &CommandParseInput) -> Rc<CmdList> {
    let mut input = input.clone();
    parser::entry::parse_config(core.command_borrow(), bytes, &mut input)
        .unwrap_or_else(|error| panic!("load: {:?}", error.message()))
}

/// Every command in `root` and its nested blocks.
fn command_count(root: &CmdList) -> usize {
    let mut pending = vec![root];
    let mut count = 0;
    while let Some(list) = pending.pop() {
        count += list
            .commands()
            .len();
        for command in list.commands() {
            let args = command.args();
            let flag_values = args
                .flags()
                .flat_map(|flag| args.flag_values(flag));
            for value in args
                .values()
                .iter()
                .chain(flag_values)
            {
                if let ArgValue::Commands(list) = value {
                    pending.push(list);
                }
            }
        }
    }
    count
}

/// Wide, shallow configurations built by the real parser: per-command and per-word costs dominate here,
/// unlike the deep chains above.
pub(super) fn bench_real(
    criterion: &mut Criterion,
    core: &CoreState,
    input: &CommandParseInput,
    out: &Path,
    workloads: &[(&str, &[u8])],
) {
    let clients = core.client_borrow();
    let words = [BString::from(b"replacement")];
    let mut report =
        String::from("logging=production disabled-log checks, no logfile\nflags=PARSE_ONLY|NO_ALIAS\n");
    for &(name, bytes) in workloads {
        eprintln!("TRACE real preflight start {name}");
        let root = load(core, bytes, input);
        let commands = command_count(&root);
        let printed = root.print(CmdListPrint::empty());
        let copied = root.copy_with_template(
            clients
                .queue()
                .list_groups(),
            core.mux_borrow()
                .widths(),
            &words,
        );
        assert!(commands > 0, "{name}: no commands built");
        assert!(!printed.is_empty(), "{name}: empty print");
        assert_eq!(command_count(&copied), commands, "{name}: copy lost commands");
        let weak = Rc::downgrade(&root);
        drop(root);
        assert!(
            weak.upgrade()
                .is_none(),
            "{name}: tree outlived its last owner"
        );
        let line = format!(
            "TRACE real preflight {name} source_bytes={} commands={commands} print_bytes={} copy_commands={commands} unique_final_release=true",
            bytes.len(),
            printed.len()
        );
        eprintln!("{line}");
        writeln!(report, "{line}").unwrap();
    }
    fs::write(out.join("lifecycle-real-preflight.txt"), report).expect("real preflight evidence");

    // Source text to tree, the cost a configuration load pays. The bundle is assembled outside the timed routine.
    let command = core.command_borrow();
    let mut group = criterion.benchmark_group("load-real");
    for &(name, bytes) in workloads {
        group.throughput(Throughput::Bytes(bytes.len() as u64));
        group.bench_function(name, |b| {
            b.iter_batched_ref(
                || input.clone(),
                |input| {
                    parser::entry::parse_config(command, bytes, input)
                        .unwrap_or_else(|error| panic!("load failed: {:?}", error.message()))
                },
                BatchSize::PerIteration,
            );
        });
    }
    group.finish();

    let mut group = criterion.benchmark_group("build-real");
    for &(name, bytes) in workloads {
        group.bench_function(name, |b| {
            b.iter_batched_ref(
                || {
                    BuildInput::new(core, bytes, input)
                        .unwrap_or_else(|error| panic!("AST setup: {:?}", error.message()))
                },
                |prepared| {
                    prepared
                        .build()
                        .unwrap_or_else(|error| panic!("build failed: {:?}", error.message()))
                },
                BatchSize::PerIteration,
            );
        });
    }
    group.finish();

    let mut group = criterion.benchmark_group("print-real");
    for &(name, bytes) in workloads {
        let root = load(core, bytes, input);
        group.bench_function(name, |b| {
            b.iter_batched(|| (), |()| black_box(&root).print(CmdListPrint::empty()), BatchSize::PerIteration);
        });
    }
    group.finish();

    let mut group = criterion.benchmark_group("copy-real");
    for &(name, bytes) in workloads {
        let root = load(core, bytes, input);
        group.bench_function(name, |b| {
            b.iter_batched(
                || (),
                |()| {
                    black_box(&root).copy_with_template(
                        clients
                            .queue()
                            .list_groups(),
                        core.mux_borrow()
                            .widths(),
                        &words,
                    )
                },
                BatchSize::PerIteration,
            );
        });
    }
    group.finish();

    let mut group = criterion.benchmark_group("drop-real");
    for &(name, bytes) in workloads {
        group.bench_function(name, |b| {
            b.iter_batched(|| load(core, bytes, input), |root| drop(black_box(root)), BatchSize::PerIteration);
        });
    }
    group.finish();
}
