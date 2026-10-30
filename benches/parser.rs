//! Separate crate root: reuse product modules without exposing parser internals in the library.
// Uncalled product entry points and their reexports are expected in this crate only.
#![allow(dead_code, unused_imports)]
#![feature(portable_simd)]
#![feature(gen_blocks)]

#[path = "../src/app/mod.rs"]
mod app;
#[path = "../src/buffer/mod.rs"]
mod buffer;
#[path = "../src/client/mod.rs"]
mod client;
#[path = "../src/command/mod.rs"]
mod command;
#[path = "../src/config/mod.rs"]
mod config;
#[path = "../src/connection/mod.rs"]
mod connection;
#[path = "../src/control/mod.rs"]
mod control;
#[path = "../src/deadline/mod.rs"]
mod deadline;
#[path = "../src/emulator/mod.rs"]
mod emulator;
#[path = "../src/events/mod.rs"]
mod events;
#[path = "../src/format/mod.rs"]
mod format;
#[path = "../src/kernel/mod.rs"]
mod kernel;
#[path = "../src/language/mod.rs"]
mod language;
#[path = "../src/mux/mod.rs"]
mod mux;
#[path = "../src/parser/mod.rs"]
mod parser;
#[path = "../src/platform/mod.rs"]
mod platform;
#[path = "../src/process/mod.rs"]
mod process;
#[path = "../src/queue/mod.rs"]
mod queue;
#[path = "../src/resource_probe/mod.rs"]
mod resource_probe;
use soma_runtime as runtime;
#[path = "../src/server/mod.rs"]
mod server;
use soma_terminfo as terminfo;
use soma_text as text;
use soma_tmux_transport as tmux_transport;
#[path = "../src/tty/mod.rs"]
mod tty;
#[path = "../src/ui/mod.rs"]
mod ui;

#[cfg(test)]
#[path = "../src/test_support.rs"]
mod test_support;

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
