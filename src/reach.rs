//! Root of the whole-tree dead-code check (`soma-reach`, `tests/reach/`): every context compiled as one crate whose
//! only public item is the binary's entry point. rustc's dead-code analysis stops at a crate boundary, where every
//! `pub` item counts as used, so only here does a `pub` item no other context reaches warn as dead
//! (docs/test-placement-design.md §6). It is checked, never built into anything or tested; the binary links the
//! per-context crates (`src/<context>/lib.rs`).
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
// The runtime, terminfo, text and tmux transport are standalone crates; the tree reaches them under their old module
// names.
use soma_runtime as runtime;
use soma_terminfo as terminfo;
use soma_text as text;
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

/// The binary's entry point: whatever it does not reach is dead.
pub fn run() {
    app::main::main()
}
