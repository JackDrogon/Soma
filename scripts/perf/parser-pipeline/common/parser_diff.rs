//! Differential run of the frozen table-driven parser (`benches/parser/fixtures/cmd_parse_table.rs`)
//! against the production recursive-descent parser (`command::parser`).
//!
//! Lives only in a pin tree: `src/command/parser_diff.rs`, registered with
//! `#[cfg(test)] mod parser_diff;` in `src/command/mod.rs`.
//!
//! Each generated source goes through the text, config-buffer and config-file entry points of both parsers
//! with the same flags, file name and start line. Every result is recorded the same way: the error, or each
//! list printed plainly and escaped with every command's file, line, normalized group and parse flags, nested
//! `{ }` lists included; then the line and flags left in the input and the global environment. Records must be
//! byte-identical. Argv records retain the historical list, line and flags comparison.
//!
//! Environment: `SOMA_PARSER_DIFF_SEED` (default 1), `SOMA_PARSER_DIFF_CASES` (default 20000),
//! `SOMA_PARSER_DIFF_DEEP` (default 200), `SOMA_PARSER_DIFF_OUT` (default `_ref/tmp/parser-perf/diff`).

use std::collections::BTreeMap;
use std::ffi::CStr;
use std::fmt::Write as _;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use bstr::BString;

use crate::app::core::CoreState;
use crate::app::server::tests::message::global_options_guard;
use crate::command::arguments::{ArgString, ArgValue};
use crate::command::cmd::{CmdList, CmdListPrint};
use crate::command::parser::{CmdParseFlags, CommandParseInput};
use crate::config::options::{OPTIONS_TABLE, OptionStore};
use crate::environment::Environment;
use crate::error::Message;

// Include in place so the fixture's relative benchmark module still resolves, without editing OLD.
#[allow(dead_code)]
mod table {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/benches/parser/fixtures/cmd_parse_table.rs"));

    pub(super) fn table_parse(
        core: &CoreState,
        text: &[u8],
        input: Option<&mut CommandParseInput>,
    ) -> crate::error::Result<Rc<CmdList>> {
        TableCmdList::parse(core, text, input)
    }
}

/// SplitMix64: deterministic and dependency-free.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }

    fn pick<'a>(&mut self, items: &[&'a [u8]]) -> &'a [u8] {
        items[self.below(items.len())]
    }

    /// Mostly from `good`, now and then from `bad`.
    fn mostly<'a>(&mut self, good: &[&'a [u8]], bad: &[&'a [u8]]) -> Vec<u8> {
        let pool = if self.chance(4) { bad } else { good };
        self.pick(pool)
            .to_vec()
    }
}

/// Command names that accept any words, so commands built from them parse and build.
const NAMES: &[&[u8]] = &[b"send-keys", b"send-keys", b"send-keys -X", b"multi", b"dm", b"nest", b"bind-key x"];

/// Names whose build fails or depends on the words: unknown, ambiguous, failing aliases, bounded arguments.
const BAD_NAMES: &[&[u8]] = &[
    b"list-keys",
    b"if-shell -F 1",
    b"bad",
    b"none",
    b"no-such-command",
    b"set-environment -g A",
    b"display-message",
    b"send-keys -Q",
    b"list-c",
];

/// Words the lexer accepts.
const WORDS: &[&[u8]] = &[
    b"a",
    b"x",
    b"-F",
    b"1",
    b"0",
    b"#{d}",
    b"%1",
    b"%%",
    b"%42",
    b"'a b'",
    b"\"$FOO x\"",
    b"\\n",
    b"\\;",
    b"a\\;",
    b"\\101",
    b"\\u0041",
    b"\\U0001F600",
    b"$FOO",
    b"${FOO}",
    b"$",
    b"$1",
    b"$EMPTY.",
    b"~",
    b"~/x",
    b"x~",
    b"'~'",
    b"\"~\"",
    b"X=1",
    b"A=$FOO",
    b"a\\\nb",
    b"'a\nb'",
    b"\"a\n  # c\n  b\"",
    b"'c\n  #{d}'",
    b"\x63af\xe9",
    b"a\xffb",
    b"a\x00b",
    b"a\x80",
    b"#{a}",
    b"a\r",
    b"{}",
    b"mixed'a'\"b\"c",
];

/// Words the lexer rejects, or that end the input early.
const BAD_WORDS: &[&[u8]] = &[
    b"\\400",
    b"\\08",
    b"\\uZZZZ",
    b"\\u12",
    b"${F-O}",
    b"${FOO",
    b"~no-such-user-q7/x",
    b"\"unterminated",
    b"'unterminated",
    b"trailing\\",
    b"%if",
    b"%bogus",
];

const CONDITIONS: &[&[u8]] = &[
    b"1",
    b"0",
    b"#{==:a,a}",
    b"#{!=:a,a}",
    b"\"#{==:#{FOO},bar}\"",
    b"#{FOO}",
    b"#{EMPTY}",
    b"''",
    b"#{unterminated",
    b"x",
    b"$FOO",
];

const ASSIGNMENTS: &[&[u8]] =
    &[b"A=1", b"B=2", b"FOO=changed", b"X=A=1", b"NEW=$FOO$FOO", b"1A=x", b"=x", b"A-B=x", b"E=", b"A='a b'"];

const NASTY: &[&[u8]] = &[
    b"%endif",
    b"%else",
    b"%elif 1",
    b"%elif 0",
    b"%if 1",
    b"%if 0",
    b"{",
    b"}",
    b";",
    b"\n",
    b"\r\n",
    b"%bogus",
    b"%hidden",
    b"%hidden H=1",
    b"\\",
    b"\"",
    b"'",
    b"\r",
    b"\0",
    b"\xff",
    b"#{",
    b"A=1 B=2",
    b"# comment\n",
    b"\\\n",
    b"$X",
    b"%endif\r",
];

const SEPARATORS: &[&[u8]] = &[b"\n", b"\n", b"\n", b"\r\n", b" # note\n", b"\n\n", b" \\\n", b"\n  "];

/// Statements, each followed by a line separator.
fn statements(rng: &mut Rng, out: &mut Vec<Vec<u8>>, depth: usize) {
    for _ in 0..rng.below(4) {
        statement(rng, out, depth);
        out.push(
            rng.pick(SEPARATORS)
                .to_vec(),
        );
    }
}

fn statement(rng: &mut Rng, out: &mut Vec<Vec<u8>>, depth: usize) {
    match rng.below(10) {
        0 => {}
        1 => out.push([b"%hidden ".as_slice(), rng.pick(ASSIGNMENTS)].concat()),
        2 | 3 if depth > 0 => multi_line_if(rng, out, depth - 1),
        _ => commands(rng, out, depth),
    }
}

fn commands(rng: &mut Rng, out: &mut Vec<Vec<u8>>, depth: usize) {
    for index in 0..1 + rng.below(3) {
        if index > 0 {
            out.push(b";".to_vec());
        }
        if depth > 0 && rng.chance(15) {
            one_line_if(rng, out, depth - 1);
        } else {
            command(rng, out, depth);
        }
    }
    if rng.chance(10) {
        out.push(b";".to_vec());
    }
}

fn command(rng: &mut Rng, out: &mut Vec<Vec<u8>>, depth: usize) {
    if rng.chance(15) {
        out.push(
            rng.pick(ASSIGNMENTS)
                .to_vec(),
        );
        if rng.chance(30) {
            return;
        }
    }
    let name = if rng.chance(15) {
        rng.mostly(BAD_NAMES, NAMES)
    } else {
        rng.mostly(NAMES, BAD_NAMES)
    };
    out.push(name);
    for _ in 0..rng.below(4) {
        let word = rng.mostly(WORDS, BAD_WORDS);
        out.push(word);
    }
    if depth > 0 && rng.chance(25) {
        block(rng, out, depth - 1);
        if rng.chance(30) {
            let word = rng.mostly(WORDS, BAD_WORDS);
            out.push(word);
        }
    }
}

fn block(rng: &mut Rng, out: &mut Vec<Vec<u8>>, depth: usize) {
    out.push(b"{".to_vec());
    if rng.chance(50) {
        commands(rng, out, depth);
    } else {
        out.push(b"\n".to_vec());
        statements(rng, out, depth);
    }
    out.push(b"}".to_vec());
}

fn one_line_if(rng: &mut Rng, out: &mut Vec<Vec<u8>>, depth: usize) {
    out.push([b"%if ".as_slice(), rng.pick(CONDITIONS)].concat());
    commands(rng, out, depth);
    for _ in 0..rng.below(3) {
        out.push([b"%elif ".as_slice(), rng.pick(CONDITIONS)].concat());
        commands(rng, out, depth);
    }
    if rng.chance(40) {
        out.push(b"%else".to_vec());
        commands(rng, out, depth);
    }
    out.push(b"%endif".to_vec());
}

fn multi_line_if(rng: &mut Rng, out: &mut Vec<Vec<u8>>, depth: usize) {
    out.push([b"%if ".as_slice(), rng.pick(CONDITIONS), b"\n"].concat());
    statements(rng, out, depth);
    for _ in 0..rng.below(3) {
        out.push([b"%elif ".as_slice(), rng.pick(CONDITIONS), b"\n"].concat());
        statements(rng, out, depth);
    }
    if rng.chance(40) {
        out.push(b"%else\n".to_vec());
        statements(rng, out, depth);
    }
    out.push(b"%endif".to_vec());
}

/// Deletes, inserts, duplicates or swaps fragments, so most sources leave the grammar somewhere.
fn mutate(rng: &mut Rng, fragments: &mut Vec<Vec<u8>>) {
    for _ in 0..1 + rng.below(3) {
        let len = fragments.len();
        match rng.below(4) {
            0 if len > 0 => {
                fragments.remove(rng.below(len));
            }
            1 if len > 0 => {
                let copy = fragments[rng.below(len)].clone();
                fragments.insert(rng.below(len + 1), copy);
            }
            2 if len > 1 => {
                let (a, b) = (rng.below(len), rng.below(len));
                fragments.swap(a, b);
            }
            _ => {
                let nasty = rng
                    .pick(NASTY)
                    .to_vec();
                fragments.insert(rng.below(len + 1), nasty);
            }
        }
    }
}

/// A random sequence from every pool, with no structure.
fn soup(rng: &mut Rng) -> Vec<Vec<u8>> {
    let pools: [&[&[u8]]; 7] = [NAMES, BAD_NAMES, WORDS, BAD_WORDS, NASTY, CONDITIONS, ASSIGNMENTS];
    (0..1 + rng.below(25))
        .map(|_| {
            let pool = pools[rng.below(pools.len())];
            rng.pick(pool)
                .to_vec()
        })
        .collect()
}

fn join(rng: &mut Rng, fragments: &[Vec<u8>]) -> Vec<u8> {
    let mut source = Vec::new();
    for (index, fragment) in fragments
        .iter()
        .enumerate()
    {
        if index > 0 {
            let gap: &[u8] = match rng.below(20) {
                0 => b"",
                1 => b"\t",
                2 => b"  ",
                _ => b" ",
            };
            source.extend_from_slice(gap);
        }
        source.extend_from_slice(fragment);
    }
    source
}

fn generate(rng: &mut Rng) -> Vec<u8> {
    let mut fragments = if rng.chance(10) {
        soup(rng)
    } else {
        let mut fragments = Vec::new();
        statements(rng, &mut fragments, 3);
        if fragments.is_empty() {
            commands(rng, &mut fragments, 3);
        }
        fragments
    };
    if rng.chance(35) {
        mutate(rng, &mut fragments);
    }
    let mut source = join(rng, &fragments);
    if rng.chance(30) {
        source.push(b'\n');
    }
    source
}

/// Nesting thousands of levels deep in one shape, with its depth near where tmux's parser stack fills, so the
/// limit falls at varied tokens; now and then another shape is mixed in at a random level.
fn deep_source(rng: &mut Rng) -> Vec<u8> {
    // Opening and closing text, and roughly the deepest level that still parses.
    let shapes: [(&[u8], &[u8], usize); 7] = [
        (b"%if 1 ", b" %endif", 9996),
        (b"bind-key x { ", b" }", 2499),
        (b"%if 1\n", b"\n%endif", 4998),
        (b"bind-key x {\n", b"\n}", 1999),
        (b"%if 0 send-keys ; %elif 1 ", b" %endif", 2499),
        (b"send-keys a ; bind-key x y { ", b" } ; list-keys", 1666),
        (b"A=1 bind-key x { ", b" }", 2499),
    ];
    let preferred = rng.below(shapes.len());
    let limit = shapes[preferred].2;
    let depth = limit - limit / 10 + rng.below(limit / 5);
    let mixed = rng.chance(20);
    let mut open = Vec::new();
    let mut close = Vec::new();
    for _ in 0..depth {
        let shape = if mixed && rng.chance(1) {
            rng.below(shapes.len())
        } else {
            preferred
        };
        open.extend_from_slice(shapes[shape].0);
        close.push(shapes[shape].1);
    }
    close.reverse();
    let words = b" x".repeat(rng.below(3));
    [open, b"send-keys".to_vec(), words, close.concat()].concat()
}

fn shown(bytes: &[u8]) -> String {
    bytes
        .escape_ascii()
        .to_string()
}

/// The same aliases as the parser snapshot.
fn alias_options(core: &CoreState, options: &mut OptionStore) {
    let table = OPTIONS_TABLE
        .iter()
        .find(|entry| entry.name == "command-alias")
        .expect("command-alias is in the options table");
    let aliases = options.set_default(core, table);
    let added: [(&CStr, &CStr); 5] = [
        (c"100", c"multi=send-keys m1 ; send-keys m2"),
        (c"101", c"dm=send-keys -X"),
        (c"102", c"bad=send-keys {"),
        (c"103", c"none="),
        (c"104", c"nest=bind-key x { multi }"),
    ];
    for (index, alias) in added {
        aliases
            .array_set(core, index.to_bytes(), alias.to_bytes(), false)
            .expect("the test alias is accepted");
    }
}

fn prepare_environment(core: &CoreState) {
    let mut environment = core
        .global_environment()
        .borrow_mut();
    *environment = Environment::default();
    environment.set(b"HOME", b"/home/tester", false);
    environment.set(b"FOO", b"bar", false);
    environment.set(b"EMPTY", b"", false);
}

fn record_environment(core: &CoreState, out: &mut String) {
    let environment = core
        .global_environment()
        .borrow();
    out.push_str("environment:");
    for entry in environment.entries() {
        let value = match entry.value() {
            Some(value) => shown(&value),
            None => "(cleared)".to_owned(),
        };
        let hidden = if entry.is_hidden() { " hidden" } else { "" };
        write!(out, " {}={value}{hidden}", shown(entry.name())).unwrap();
    }
    out.push('\n');
}

/// Group numbers may differ in value and issue order, so each is recorded in first-appearance order.
///
/// Without `nested`, only the top list is printed, plainly: printing every level of thousands of nested
/// blocks, or escaping them (each level escapes the one inside again), grows far faster than the input.
fn record_list(out: &mut String, list: &CmdList, indent: usize, groups: &mut Vec<u32>, nested: bool) {
    let pad = " ".repeat(indent);
    writeln!(out, "{pad}list: {}", shown(&list.print(CmdListPrint::empty()))).unwrap();
    if nested {
        writeln!(out, "{pad}escaped: {}", shown(&list.print(CmdListPrint::ESCAPED))).unwrap();
    }
    for command in list.commands() {
        let file = command
            .file()
            .map_or_else(|| "(null)".to_owned(), |file| shown(file));
        let group = match groups
            .iter()
            .position(|&seen| seen == command.group())
        {
            Some(position) => position,
            None => {
                groups.push(command.group());
                groups.len() - 1
            }
        };
        writeln!(
            out,
            "{pad} command at {file}:{} group {group} flags {:?}",
            command.line(),
            command.parse_flags()
        )
        .unwrap();
        if !nested {
            continue;
        }
        for value in command
            .args()
            .values()
        {
            if let ArgValue::Commands(list) = value {
                record_list(out, list, indent + 2, groups, nested);
            }
        }
    }
}

fn record_result(out: &mut String, result: crate::error::Result<Rc<CmdList>>, nested: bool) {
    match result {
        Ok(list) => record_list(out, &list, 0, &mut Vec::new(), nested),
        Err(error) => writeln!(out, "error: {}", shown(&error.message())).unwrap(),
    }
}

#[derive(Clone, Copy, Debug)]
enum Entry {
    Text,
    Config,
    File,
}

#[derive(Clone, Copy, Debug)]
enum Side {
    Table,
    Descent,
}

struct Case<'a> {
    source: &'a [u8],
    flags: CmdParseFlags,
    file: Option<&'a [u8]>,
    line: u32,
    /// Record nested lists too (see [`record_list`]).
    nested: bool,
}

/// One parse through `entry` on `side`, from a fresh environment, recorded.
fn run(core: &CoreState, side: Side, entry: Entry, case: &Case<'_>, scratch: &Path) -> String {
    prepare_environment(core);
    let mut input = CommandParseInput {
        flags: case.flags,
        file: case
            .file
            .map(BString::from),
        line: case.line,
        ..CommandParseInput::default()
    };
    let source = case.source;
    let result = match (side, entry) {
        (Side::Table, Entry::Text) => table::table_parse(core, source, Some(&mut input)),
        (Side::Descent, Entry::Text) => CmdList::parse(core, source, Some(&mut input)),
        (Side::Table, Entry::Config) => table::cmd_parse_from_buffer(core, source, &mut input),
        (Side::Descent, Entry::Config) => CmdList::parse_config(core, source, &mut input),
        (Side::Table, Entry::File) => {
            table::cmd_parse_from_file(core, File::open(scratch).expect("scratch opens"), &mut input)
        }
        (Side::Descent, Entry::File) => {
            CmdList::parse_config_file(core, File::open(scratch).expect("scratch opens"), &mut input)
        }
    };
    let mut out = String::new();
    record_result(&mut out, result, case.nested);
    writeln!(out, "left line {} flags {:?}", input.line, input.flags).unwrap();
    record_environment(core, &mut out);
    out
}

fn argv(core: &CoreState, rng: &mut Rng) -> Vec<ArgValue> {
    let mut values = Vec::new();
    for _ in 0..1 + rng.below(6) {
        match rng.below(10) {
            0 => values.push(ArgValue::String(ArgString::from(b";"))),
            1 => {
                let mut fragments = Vec::new();
                commands(rng, &mut fragments, 1);
                let text = join(rng, &fragments);
                if let Ok(list) = CmdList::parse(core, &text, None) {
                    values.push(ArgValue::from(list));
                }
            }
            _ => {
                let mut word = if values.is_empty() || rng.chance(30) {
                    rng.mostly(NAMES, BAD_NAMES)
                } else {
                    rng.mostly(WORDS, BAD_WORDS)
                };
                match rng.below(5) {
                    0 => word.push(b';'),
                    1 => word.extend_from_slice(b"\\;"),
                    _ => {}
                }
                values.push(ArgValue::String(ArgString::from(word)));
            }
        }
    }
    values
}

fn run_argv(core: &CoreState, side: Side, values: &[ArgValue], flags: CmdParseFlags) -> String {
    prepare_environment(core);
    let mut input = CommandParseInput {
        flags,
        file: Some(BString::from("a.conf")),
        line: 3,
        ..CommandParseInput::default()
    };
    let result = match side {
        Side::Table => table::cmd_parse_from_arguments(core, values, Some(&mut input)),
        Side::Descent => CmdList::from_arguments(core, values, Some(&mut input)),
    };
    let mut out = String::new();
    record_result(&mut out, result, true);
    writeln!(out, "left line {} flags {:?}", input.line, input.flags).unwrap();
    out
}

const FLAGS: [CmdParseFlags; 6] = [
    CmdParseFlags::empty(),
    CmdParseFlags::NO_ALIAS,
    CmdParseFlags::PARSE_ONLY,
    CmdParseFlags::PARSE_ONLY.union(CmdParseFlags::NO_ALIAS),
    CmdParseFlags::ONE_GROUP,
    CmdParseFlags::ONE_GROUP.union(CmdParseFlags::NO_ALIAS),
];

struct Report {
    out: PathBuf,
    compared: usize,
    mismatches: usize,
    outcomes: BTreeMap<String, usize>,
}

impl Report {
    fn compare(&mut self, label: &str, source: &[u8], table: &str, descent: &str) {
        self.compared += 1;
        let outcome = match descent
            .lines()
            .next()
            .and_then(|line| line.strip_prefix("error: "))
        {
            // The diagnostic's kind: without its location and up to its first variable part.
            Some(mut message) => {
                for location in ["c\\xff.conf:", "d.conf:", "a.conf:"] {
                    if let Some((_, rest)) = message
                        .strip_prefix(location)
                        .and_then(|rest| rest.split_once(": "))
                    {
                        message = rest;
                    }
                }
                let kind = message
                    .split(": ")
                    .next()
                    .unwrap_or(message);
                format!("error {kind}")
            }
            None => "ok".to_owned(),
        };
        *self
            .outcomes
            .entry(outcome)
            .or_default() += 1;
        if table == descent {
            return;
        }
        self.mismatches += 1;
        if self.mismatches <= 20 {
            let path = self
                .out
                .join(format!("mismatch-{}.txt", self.mismatches));
            let text = format!("{label}\nsource: {}\n--- table\n{table}--- descent\n{descent}", shown(source));
            std::fs::write(path, text).expect("mismatch is written");
        }
    }
}

fn env_number(name: &str, default: u64) -> u64 {
    match std::env::var(name) {
        Ok(value) => value
            .parse()
            .expect("a number"),
        Err(_) => default,
    }
}

fn differential() {
    let seed = env_number("SOMA_PARSER_DIFF_SEED", 1);
    let cases = env_number("SOMA_PARSER_DIFF_CASES", 20000);
    let deep = env_number("SOMA_PARSER_DIFF_DEEP", 200);
    let out = match std::env::var_os("SOMA_PARSER_DIFF_OUT") {
        Some(out) => PathBuf::from(out),
        None => Path::new(env!("CARGO_MANIFEST_DIR")).join("_ref/tmp/parser-perf/diff"),
    };
    let out = out.join(format!("seed-{seed}"));
    std::fs::create_dir_all(&out).expect("output directory");
    let scratch = out.join("input.conf");
    eprintln!("TRACE parser-diff seed={seed} cases={cases} deep={deep} out={}", out.display());

    let _options_guard = global_options_guard();
    let core = crate::app::core::test_support::test_core();
    {
        let mut options = core
            .global_options()
            .borrow_mut();
        alias_options(&core, &mut options);
    }
    let mut report = Report {
        out: out.clone(),
        compared: 0,
        mismatches: 0,
        outcomes: BTreeMap::new(),
    };
    let mut rng = Rng(seed);
    let started = std::time::Instant::now();

    for index in 0..cases {
        let source = generate(&mut rng);
        let file: Option<&[u8]> = if rng.chance(50) { Some(b"c\xff.conf\0x") } else { None };
        let case = Case {
            source: &source,
            flags: FLAGS[rng.below(FLAGS.len())],
            file,
            line: rng.below(3) as u32,
            nested: true,
        };
        let mut entries = vec![Entry::Text, Entry::Config];
        if index % 8 == 0 {
            std::fs::write(&scratch, &source).expect("scratch is written");
            entries.push(Entry::File);
        }
        for entry in entries {
            let table = run(&core, Side::Table, entry, &case, &scratch);
            let descent = run(&core, Side::Descent, entry, &case, &scratch);
            report.compare(
                &format!("case {index} {entry:?} {:?} line {}", case.flags, case.line),
                &source,
                &table,
                &descent,
            );
        }
        if index % 4 == 0 {
            let values = argv(&core, &mut rng);
            let flags = FLAGS[rng.below(FLAGS.len())];
            let table = run_argv(&core, Side::Table, &values, flags);
            let descent = run_argv(&core, Side::Descent, &values, flags);
            let shown_values: Vec<String> = values
                .iter()
                .map(|value| match value {
                    ArgValue::String(word) => shown(word),
                    ArgValue::Commands(list) => format!("{{ {} }}", shown(&list.print(CmdListPrint::empty()))),
                    ArgValue::None => "(none)".to_owned(),
                })
                .collect();
            report.compare(
                &format!("case {index} argv {flags:?}"),
                format!("{shown_values:?}").as_bytes(),
                &table,
                &descent,
            );
        }
    }

    for index in 0..deep {
        let source = deep_source(&mut rng);
        let flags = if rng.chance(50) {
            CmdParseFlags::NO_ALIAS
        } else {
            CmdParseFlags::PARSE_ONLY
        };
        let case = Case {
            source: &source,
            flags,
            file: Some(b"d.conf"),
            line: 1,
            nested: false,
        };
        let deep_started = std::time::Instant::now();
        let table = run(&core, Side::Table, Entry::Config, &case, &scratch);
        let descent = run(&core, Side::Descent, Entry::Config, &case, &scratch);
        eprintln!(
            "TRACE deep {index} bytes={} seconds={:.2} result={}",
            source.len(),
            deep_started
                .elapsed()
                .as_secs_f64(),
            descent
                .lines()
                .next()
                .unwrap_or("")
                .chars()
                .take(60)
                .collect::<String>()
        );
        report.compare(
            &format!("deep {index} {flags:?}"),
            &source[..source
                .len()
                .min(200)],
            &table,
            &descent,
        );
    }

    let mut summary = format!(
        "seed {seed} cases {cases} deep {deep} compared {} mismatches {} seconds {:.1}\n",
        report.compared,
        report.mismatches,
        started
            .elapsed()
            .as_secs_f64()
    );
    for (outcome, count) in &report.outcomes {
        writeln!(summary, "{count:8} {outcome}").unwrap();
    }
    std::fs::write(out.join("summary.txt"), &summary).expect("summary is written");
    let _ = std::fs::remove_file(&scratch);
    assert_eq!(report.mismatches, 0, "{summary}");
}

/// Given generated sources, when both parsers read them, then their records are identical.
#[test]
fn parsers_agree() {
    // Deep `{ }` nesting builds and drops recursively.
    let thread = std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(differential)
        .expect("test thread starts");
    if let Err(panic) = thread.join() {
        std::panic::resume_unwind(panic);
    }
}
