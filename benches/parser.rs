//! Separate benchmark crate using public production APIs and benchmark-owned parser adapters.
#![allow(clippy::unwrap_used, reason = "benchmark harness: a failed preflight step aborts the run")]

use std::{panic, thread};

#[path = "parser/bench_core.rs"]
mod bench_core;

// The frozen OLD parser keeps its uncalled build functions and their imports unchanged (benches/README.md).
#[allow(
    dead_code,
    unused_imports,
    reason = "the frozen parser keeps its uncalled functions and imports unchanged"
)]
#[path = "parser/fixtures/cmd_parse_table.rs"]
mod cmd_parse_table;
#[path = "parser/support.rs"]
mod support;

fn main() {
    let worker = thread::Builder::new()
        .name("parser-criterion".into())
        .stack_size(32 << 20)
        .spawn(support::bench_all)
        .expect("benchmark thread starts");
    if let Err(panic) = worker.join() {
        panic::resume_unwind(panic);
    }
}
