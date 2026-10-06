//! Separate crate root: reuse product modules without exposing parser internals in the library.
// Uncalled product entry points and their reexports are expected in this crate only.
#![allow(dead_code, unused_imports)]
#![feature(portable_simd)]

#[path = "../src/app/mod.rs"]
mod app;
#[path = "../src/command/mod.rs"]
mod command;
#[path = "../src/config/mod.rs"]
mod config;
#[path = "../src/control/mod.rs"]
mod control;
#[path = "../src/environment/mod.rs"]
mod environment;
#[path = "../src/error.rs"]
mod error;
#[path = "../src/events/mod.rs"]
mod events;
#[path = "../src/format/mod.rs"]
mod format;
#[path = "../src/geometry.rs"]
mod geometry;
#[path = "../src/ipc/mod.rs"]
mod ipc;
#[path = "../src/mux/mod.rs"]
mod mux;
#[path = "../src/platform/mod.rs"]
mod platform;
#[path = "../src/process/mod.rs"]
mod process;
#[path = "../src/runtime/mod.rs"]
mod runtime;
#[path = "../src/terminal/mod.rs"]
mod terminal;
#[path = "../src/ui/mod.rs"]
mod ui;

#[path = "parser/fixtures/cmd_parse_table.rs"]
mod cmd_parse_table;
#[path = "parser/support.rs"]
mod support;

fn main() {
    let worker = std::thread::Builder::new()
        .name("parser-criterion".into())
        .stack_size(32 << 20)
        .spawn(support::bench_all)
        .expect("benchmark thread starts");
    if let Err(panic) = worker.join() {
        std::panic::resume_unwind(panic);
    }
}
