//! Root of the `unit` test target: the whole source tree compiled as one crate, so every context's unit tests
//! (and the shared `test_support` fixtures built on the composition root) reach all contexts. The binary links the
//! per-context crates instead (`src/<context>/lib.rs`).
#![feature(portable_simd)]
#![feature(gen_blocks)]

mod buffer;
mod client;
mod server;

mod kernel;
mod language;
mod parser;
mod queue;
mod runtime;
mod text;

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
mod tmux_transport;
mod tty;
mod ui;

/// The binary's entry point, kept public so the production code it reaches counts as live for dead-code checks.
pub fn run() {
    app::main::main()
}

#[cfg(test)]
mod test_support;
