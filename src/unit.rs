//! Root of the `unit` test target: the whole source tree compiled as one crate, so every context's unit tests
//! (and the shared `test_support` fixtures built on the composition root) reach all contexts. The binary links the
//! per-context crates instead (`src/<context>/lib.rs`).
#![feature(portable_simd)]
#![feature(gen_blocks)]

mod buffer;
mod client;
mod server;

mod deadline;
mod kernel;
mod language;
mod parser;
mod queue;
mod resource_probe;
use soma_terminfo as terminfo;
use soma_text as text;
// The runtime and the tmux transport are standalone crates with their own tests; the tree reaches them under their
// old module names.
use soma_runtime as runtime;
use soma_tmux_transport as tmux_transport;

mod app;
mod command;
mod config;
mod connection;
mod control;
mod emulator;
mod events;
mod format;
mod mux;
mod platform;
mod process;
mod tty;
mod ui;

/// The binary's entry point, kept public so the production code it reaches counts as live for dead-code checks.
pub fn run() {
    app::main::main()
}

#[cfg(test)]
mod test_support;
