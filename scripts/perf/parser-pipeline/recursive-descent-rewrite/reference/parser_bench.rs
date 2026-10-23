//! Historical Instant harness: reference text only, not compiled by this repository.
//! Retained behavior and timing boundaries; whitespace reflowed for the archive.

use std::fmt::Write as _;
use std::hint::black_box;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::app::core::CoreState;
use crate::command::cmd::CmdList;
use crate::command::cmd_parse_table as table;
use crate::command::parser::{self, CmdParseFlags, CommandParseInput};

fn default_bindings(root: &Path) -> Vec<Vec<u8>> {
    let source = std::fs::read_to_string(root.join("src/config/key_bindings.rs")).expect("key_bindings.rs");
    let start = source.find("const DEFAULT_BINDINGS").expect("the default bindings");
    let mut bindings = Vec::new();
    for line in source[start..].lines().skip(1) {
        let line = line.trim();
        if line == "];" { break; }
        let literal = line.strip_prefix("c\"").and_then(|rest| rest.strip_suffix("\","))
            .expect("one c-string per line");
        let mut binding = Vec::new();
        let mut bytes = literal.bytes();
        while let Some(byte) = bytes.next() {
            if byte == b'\\' { binding.push(bytes.next().expect("escaped byte")); }
            else { binding.push(byte); }
        }
        bindings.push(binding);
    }
    bindings
}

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
        self.0.extend_from_slice(text.as_bytes());
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum Side { Table, Descent }
enum Workload {
    Lines(Vec<Vec<u8>>),
    Config(Vec<u8>, CmdParseFlags),
    Grammar(Vec<u8>, CmdParseFlags),
}

fn input(flags: CmdParseFlags) -> CommandParseInput {
    CommandParseInput { flags, file: Some("bench.conf".into()), line: 1, ..CommandParseInput::default() }
}

fn run_once(core: &CoreState, side: Side, workload: &Workload) {
    match (workload, side) {
        (Workload::Lines(lines), Side::Table) => {
            for line in lines { let _ = black_box(table::table_parse(core, line, None)); }
        }
        (Workload::Lines(lines), Side::Descent) => {
            for line in lines { let _ = black_box(CmdList::parse(core, line, None)); }
        }
        (Workload::Config(bytes, flags), Side::Table) => {
            let _ = black_box(table::cmd_parse_from_buffer(core, bytes, &mut input(*flags)));
        }
        (Workload::Config(bytes, flags), Side::Descent) => {
            let _ = black_box(CmdList::parse_config(core, bytes, &mut input(*flags)));
        }
        (Workload::Grammar(bytes, flags), Side::Table) => {
            let _ = black_box(table::table_grammar_only(core, bytes, &mut input(*flags)));
        }
        (Workload::Grammar(bytes, flags), Side::Descent) => {
            let _ = black_box(parser::grammar_only(core, bytes, &mut input(*flags)));
        }
    }
}

fn outcome(core: &CoreState, side: Side, workload: &Workload) -> String {
    match (workload, side) {
        (Workload::Lines(lines), side) => {
            let ok = lines.iter().filter(|line| match side {
                Side::Table => table::table_parse(core, line, None).is_ok(),
                Side::Descent => CmdList::parse(core, line, None).is_ok(),
            }).count();
            format!("{ok}/{} ok", lines.len())
        }
        (Workload::Config(bytes, flags), side) => {
            let result = match side {
                Side::Table => table::cmd_parse_from_buffer(core, bytes, &mut input(*flags)),
                Side::Descent => CmdList::parse_config(core, bytes, &mut input(*flags)),
            };
            match result {
                Ok(list) => format!("{} commands", list.commands().len()),
                Err(error) => format!("error {}", String::from_utf8_lossy(&crate::error::Message::message(&error))),
            }
        }
        (Workload::Grammar(bytes, flags), side) => {
            let result = match side {
                Side::Table => table::table_grammar_only(core, bytes, &mut input(*flags)),
                Side::Descent => parser::grammar_only(core, bytes, &mut input(*flags)),
            };
            match result {
                Ok(count) => format!("{count} parsed commands"),
                Err(error) => format!("error {}", String::from_utf8_lossy(&crate::error::Message::message(&error))),
            }
        }
    }
}

fn measure(core: &CoreState, workload: &Workload, rounds: usize, per_round: usize) -> (Duration, Duration) {
    let mut table_times = Vec::with_capacity(rounds);
    let mut descent_times = Vec::with_capacity(rounds);
    for round in 0..rounds {
        let order = if round % 2 == 0 { [Side::Table, Side::Descent] } else { [Side::Descent, Side::Table] };
        for side in order {
            run_once(core, side, workload);
            let started = Instant::now();
            for _ in 0..per_round { run_once(core, side, workload); }
            let each = started.elapsed() / per_round as u32;
            match side {
                Side::Table => table_times.push(each),
                Side::Descent => descent_times.push(each),
            }
        }
    }
    table_times.sort();
    descent_times.sort();
    (table_times[rounds / 2], descent_times[rounds / 2])
}

fn micros(duration: Duration) -> f64 { duration.as_secs_f64() * 1e6 }

fn bench_all() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let out = match std::env::var_os("SOMA_PARSER_BENCH_OUT") {
        Some(out) => PathBuf::from(out),
        None => root.join("_ref/tmp/cmd-parse-rd/bench"),
    };
    std::fs::create_dir_all(&out).expect("output directory");
    let core = crate::app::core::test_support::test_core();
    core.global_environment().borrow_mut().set(b"HOME", b"/home/bench", false);
    let bindings = default_bindings(root);
    let example = std::fs::read(root.join("_ref/code/tmux/example_tmux.conf")).expect("example_tmux.conf");
    let config = synthetic_config(&bindings, 10_000);
    let joined = bindings.join(&b'\n');
    let quiet = CmdParseFlags::PARSE_ONLY | CmdParseFlags::NO_ALIAS;
    let deep_if = [b"%if 1 ".repeat(9996), b"send-keys".to_vec(), b" %endif".repeat(9996)].concat();
    let deep_lines = [b"%if 1\n".repeat(4998), b"send-keys\n".to_vec(), b"%endif\n".repeat(4998)].concat();
    let deep_blocks = [b"bind-key x { ".repeat(2499), b"send-keys".to_vec(), b" }".repeat(2499)].concat();
    let long_args = [b"send-keys".to_vec(), b" x".repeat(9996)].concat();
    let workloads: Vec<(&str, Workload, usize, usize)> = vec![
        ("default bindings, 319 x CmdList::parse", Workload::Lines(bindings.clone()), 21, 20),
        ("example_tmux.conf, parse_config", Workload::Config(example.clone(), CmdParseFlags::empty()), 21, 400),
        ("default bindings as one config, parse_config", Workload::Config(joined.clone(), CmdParseFlags::empty()), 21, 20),
        ("default bindings as one config, grammar only", Workload::Grammar(joined, CmdParseFlags::empty()), 21, 40),
        ("synthetic 10k-line config, parse_config", Workload::Config(config.clone(), CmdParseFlags::empty()), 15, 3),
        ("synthetic 10k-line config, grammar only", Workload::Grammar(config, CmdParseFlags::empty()), 15, 5),
        ("one-line %if x9996, grammar only", Workload::Grammar(deep_if.clone(), quiet), 15, 10),
        ("one-line %if x9996, parse_config", Workload::Config(deep_if, quiet), 15, 10),
        ("multi-line %if x4998, parse_config", Workload::Config(deep_lines, quiet), 15, 10),
        ("{ } x2499, grammar only", Workload::Grammar(deep_blocks.clone(), quiet), 15, 10),
        ("{ } x2499, parse_config", Workload::Config(deep_blocks, quiet), 15, 3),
        ("9996 arguments, parse_config", Workload::Config(long_args, quiet), 15, 10),
    ];
    let mut report = String::new();
    writeln!(report, "{:<48} {:>12} {:>12} {:>8}  outcome", "workload", "table us", "descent us", "ratio").unwrap();
    for (name, workload, rounds, per_round) in &workloads {
        let table_outcome = outcome(&core, Side::Table, workload);
        let descent_outcome = outcome(&core, Side::Descent, workload);
        assert_eq!(table_outcome, descent_outcome, "{name}");
        let (table_time, descent_time) = measure(&core, workload, *rounds, *per_round);
        let line = format!("{name:<48} {:>12.1} {:>12.1} {:>8.3}  {descent_outcome}",
            micros(table_time), micros(descent_time), descent_time.as_secs_f64() / table_time.as_secs_f64());
        eprintln!("{line}");
        writeln!(report, "{line}").unwrap();
    }
    std::fs::write(out.join("results.txt"), &report).expect("results are written");
}

#[test]
fn bench() {
    if std::env::var_os("SOMA_PARSER_BENCH").is_none() { return; }
    let thread = std::thread::Builder::new().stack_size(256 << 20).spawn(bench_all).expect("bench thread starts");
    if let Err(panic) = thread.join() { std::panic::resume_unwind(panic); }
}
